//! Which apps were busy, minute by minute, kept on disk beside the readings.
//!
//! Each minute keeps the few apps that mattered most in it (the busiest by processor, memory,
//! power and disk), so a question like "what was running at 3 am?" has an answer for as long as
//! the readings are kept. The record file is a 16-byte header (`VELM_A1\n`, then the slots per
//! record) followed by fixed-size records, so any minute is found by binary search; names live
//! in a text file beside it, one `id<TAB>name` a line, referred to by line number.

use crate::models::AppGroup;
use crate::sys::{self, Date, DISTANT_PAST};
use std::collections::{HashMap, HashSet};
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Mutex;

/// One app's part of one saved minute.
#[derive(Clone, Debug, PartialEq)]
pub struct AppMinute {
    /// The same id an `AppGroup` has: its bundle, or its program when it has none.
    pub id: String,
    pub name: String,
    /// Percent of one core, averaged over the minute.
    pub cpu: f64,
    /// Bytes: the most it held during the minute.
    pub memory: f64,
    /// Watts, averaged over the minute. NaN when macOS would not let Velm measure it.
    pub power: f64,
    /// Bytes read and written per second, averaged over the minute. NaN when unknown.
    pub disk: f64,
}

/// What one app added up to over a stretch of saved minutes.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct AppUsage {
    pub id: String,
    pub name: String,
    /// Processor time, in seconds of one core.
    pub cpu_seconds: f64,
    /// Joules, from the minutes its power could be measured.
    pub energy: f64,
    /// Bytes read and written.
    pub disk_bytes: f64,
    pub peak_memory: f64,
    /// How many saved minutes it was among the busiest in.
    pub minutes: i64,
    pub memory_sum: f64,
    /// True when at least one minute had a power figure.
    pub has_energy: bool,
}

impl AppUsage {
    pub fn new(id: &str, name: &str) -> AppUsage {
        AppUsage { id: id.into(), name: name.into(), ..Default::default() }
    }
    /// Its memory, averaged over the minutes it was recorded in.
    pub fn average_memory(&self) -> f64 {
        if self.minutes > 0 { self.memory_sum / self.minutes as f64 } else { 0.0 }
    }
}

pub const SLOTS: usize = 6;
/// The id of the entry [`AppHistoryStore::usage_awake`] adds for the apps not saved.
pub const OTHER_APPS: &str = "velm.other-apps";
const MAGIC: &[u8] = b"VELM_A1\n";
const HEADER_SIZE: usize = 16;
/// Per slot: name index, CPU, memory, power, disk.
const SLOT_SIZE: usize = 4 + 4 * 4;
pub const RECORD_SIZE: usize = 8 + SLOTS * SLOT_SIZE;
const EMPTY: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
pub struct Values {
    pub cpu: f32,
    pub memory: f32,
    pub power: f32,
    pub disk: f32,
}

#[derive(Default, Clone)]
struct Running {
    name: String,
    cpu: f64,
    memory: f64,
    power: f64,
    power_samples: u32,
    disk: f64,
    disk_samples: u32,
}

#[derive(Default, Clone)]
struct HourTotal {
    name: u32,
    cpu: f64,
    energy: f64,
    has_energy: bool,
    disk: f64,
    peak: f64,
    memory: f64,
    minutes: i64,
}

enum Mapped {
    None,
    Map(memmap2::Mmap),
    Bytes(Vec<u8>),
}

impl Mapped {
    fn bytes(&self) -> &[u8] {
        match self {
            Mapped::None => &[],
            Mapped::Map(m) => m,
            Mapped::Bytes(b) => b,
        }
    }
}

struct Inner {
    names: Vec<(String, String)>,
    index_by_id: HashMap<String, u32>,
    /// The saved records, read straight from the file. Mapped, so a year of minutes costs memory
    /// only for the stretch being looked at.
    mapped: Mapped,
    mapped_size: i64,
    /// Minutes not yet on disk: everything, for a store with no file or one it may not write.
    pending: Vec<Vec<u8>>,
    retention: f64,
    bucket_start: f64,
    samples: u32,
    running: HashMap<String, Running>,
    last_minute: f64,
    /// When a store that doesn't write the file last looked to see whether it had grown.
    last_checked: Date,
    /// Each finished hour's totals, worked out once. A long range is then added up an hour at a
    /// time instead of a minute at a time: a year is 8,760 hours, not 525,600 minutes.
    hours: HashMap<i64, Vec<HourTotal>>,
    scratch: Vec<HourTotal>,
}

pub struct AppHistoryStore {
    inner: Mutex<Inner>,
    records_path: Option<PathBuf>,
    names_path: Option<PathBuf>,
    pub is_writable: bool,
    _lock: Option<sys::FileLock>,
}

pub fn default_directory() -> Option<PathBuf> {
    crate::history::HistoryStore::default_path().and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_bits(u32::from_le_bytes(b[at..at + 4].try_into().unwrap()))
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn ts_at(b: &[u8], at: usize) -> f64 {
    f64::from_bits(u64::from_le_bytes(b[at..at + 8].try_into().unwrap()))
}

/// Each filled slot of the record that starts at `start`, read in place.
fn for_each_entry(raw: &[u8], start: usize, body: &mut dyn FnMut(u32, Values)) {
    for slot in 0..SLOTS {
        let base = start + 8 + slot * SLOT_SIZE;
        let index = u32_at(raw, base);
        if index == EMPTY {
            continue;
        }
        body(
            index,
            Values {
                cpu: f32_at(raw, base + 4),
                memory: f32_at(raw, base + 8),
                power: f32_at(raw, base + 12),
                disk: f32_at(raw, base + 16),
            },
        );
    }
}

pub fn entries(record: &[u8]) -> Vec<(u32, Values)> {
    let mut v = Vec::new();
    for_each_entry(record, 0, &mut |i, x| v.push((i, x)));
    v
}

pub fn encode(timestamp: f64, entries: &[(u32, AppMinute)]) -> Vec<u8> {
    let mut d = Vec::with_capacity(RECORD_SIZE);
    d.extend_from_slice(&timestamp.to_bits().to_le_bytes());
    for slot in 0..SLOTS {
        if let Some((index, m)) = entries.get(slot) {
            d.extend_from_slice(&index.to_le_bytes());
            for v in [m.cpu, m.memory, m.power, m.disk] {
                d.extend_from_slice(&(v as f32).to_bits().to_le_bytes());
            }
        } else {
            d.extend_from_slice(&EMPTY.to_le_bytes());
            d.extend_from_slice(&[0u8; 16]);
        }
    }
    d
}

fn renumbered(record: &[u8], map: &HashMap<u32, u32>) -> Vec<u8> {
    let mut copy = record.to_vec();
    for slot in 0..SLOTS {
        let base = 8 + slot * SLOT_SIZE;
        let index = u32_at(&copy, base);
        if index == EMPTY {
            continue;
        }
        let new = map.get(&index).copied().unwrap_or(EMPTY);
        copy[base..base + 4].copy_from_slice(&new.to_le_bytes());
    }
    copy
}

pub fn header() -> Vec<u8> {
    let mut d = MAGIC.to_vec();
    d.extend_from_slice(&(SLOTS as u32).to_le_bytes());
    d.extend_from_slice(&[0, 0, 0, 0]);
    d
}

fn clean(text: &str) -> String {
    text.replace(['\t', '\n'], " ")
}

fn names_text(list: &[(String, String)]) -> String {
    list.iter().map(|(id, name)| format!("{}\t{}\n", clean(id), clean(name))).collect()
}

fn is_active(app: &AppGroup) -> bool {
    app.cpu >= 0.1 || (!app.is_restricted() && (app.power >= 0.01 || app.disk_rate >= 4096.0))
}

/// The apps worth keeping from one minute: the busiest few by processor, then by memory,
/// power and disk, up to `SLOTS`, busiest first.
pub fn select(minutes: &[AppMinute]) -> Vec<AppMinute> {
    let mut chosen: Vec<AppMinute> = Vec::new();
    let take = |list: &[&AppMinute], count: usize, chosen: &mut Vec<AppMinute>| {
        for m in list.iter().take(count) {
            if chosen.iter().any(|c| c.id == m.id) {
                continue;
            }
            if chosen.len() >= SLOTS {
                return;
            }
            chosen.push((*m).clone());
        }
    };
    let desc = |a: f64, b: f64| b.partial_cmp(&a).unwrap_or(std::cmp::Ordering::Equal);
    let mut by_cpu: Vec<&AppMinute> = minutes.iter().filter(|m| m.cpu >= 0.5).collect();
    by_cpu.sort_by(|a, b| desc(a.cpu, b.cpu));
    let mut by_memory: Vec<&AppMinute> = minutes.iter().collect();
    by_memory.sort_by(|a, b| desc(a.memory, b.memory));
    let mut by_power: Vec<&AppMinute> = minutes.iter().filter(|m| m.power.is_finite() && m.power >= 0.05).collect();
    by_power.sort_by(|a, b| desc(a.power, b.power));
    let mut by_disk: Vec<&AppMinute> = minutes.iter().filter(|m| m.disk.is_finite() && m.disk >= 64.0 * 1024.0).collect();
    by_disk.sort_by(|a, b| desc(a.disk, b.disk));
    take(&by_cpu, 3, &mut chosen);
    take(&by_memory, 1, &mut chosen);
    take(&by_power, 1, &mut chosen);
    take(&by_disk, 1, &mut chosen);
    take(&by_cpu, SLOTS, &mut chosen);
    take(&by_memory, SLOTS, &mut chosen);
    chosen.sort_by(|a, b| desc(a.cpu, b.cpu).then(desc(a.memory, b.memory)));
    chosen
}

impl Inner {
    fn saved_count(&self) -> usize {
        let b = self.mapped.bytes();
        if b.is_empty() { 0 } else { (b.len() - HEADER_SIZE) / RECORD_SIZE }
    }
    fn record_count(&self) -> usize {
        self.saved_count() + self.pending.len()
    }
    fn record(&self, index: usize) -> Vec<u8> {
        let saved = self.saved_count();
        if index < saved {
            let s = HEADER_SIZE + index * RECORD_SIZE;
            return self.mapped.bytes()[s..s + RECORD_SIZE].to_vec();
        }
        self.pending[index - saved].clone()
    }
    fn timestamp(&self, index: usize) -> f64 {
        let saved = self.saved_count();
        if index < saved {
            return ts_at(self.mapped.bytes(), HEADER_SIZE + index * RECORD_SIZE);
        }
        ts_at(&self.pending[index - saved], 0)
    }
    fn first_index(&self, time: f64) -> usize {
        let (mut low, mut high) = (0, self.record_count());
        while low < high {
            let mid = (low + high) / 2;
            if self.timestamp(mid) < time {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low
    }

    /// Calls `body` with every saved slot from `from` up to (not including) `to`, read in place.
    fn for_each_minute(&self, from: f64, to: f64, body: &mut dyn FnMut(u32, Values)) {
        self.for_each_minute_at(from, to, &mut |_, i, v| body(i, v));
    }

    /// As `for_each_minute`, with each slot's minute.
    fn for_each_minute_at(&self, from: f64, to: f64, body: &mut dyn FnMut(f64, u32, Values)) {
        let mut index = self.first_index(from);
        let saved = self.saved_count();
        let raw = self.mapped.bytes();
        while index < saved {
            let base = HEADER_SIZE + index * RECORD_SIZE;
            let ts = ts_at(raw, base);
            if ts >= to {
                return;
            }
            for_each_entry(raw, base, &mut |i, v| body(ts, i, v));
            index += 1;
        }
        while index < self.record_count() {
            let r = &self.pending[index - saved];
            let ts = ts_at(r, 0);
            if ts >= to {
                break;
            }
            for_each_entry(r, 0, &mut |i, v| body(ts, i, v));
            index += 1;
        }
    }

    fn minutes_of(&self, record: &[u8]) -> Vec<AppMinute> {
        entries(record)
            .into_iter()
            .filter_map(|(i, v)| {
                let (id, name) = self.names.get(i as usize)?;
                Some(AppMinute {
                    id: id.clone(),
                    name: name.clone(),
                    cpu: v.cpu as f64,
                    memory: v.memory as f64,
                    power: v.power as f64,
                    disk: v.disk as f64,
                })
            })
            .collect()
    }

    fn accumulate(&mut self, app: &AppGroup) {
        let e = self.running.entry(app.id.clone()).or_insert_with(|| Running { name: app.name.clone(), ..Default::default() });
        e.cpu += app.cpu;
        e.memory = e.memory.max(app.memory as f64);
        if !app.is_restricted() {
            e.power += app.power;
            e.power_samples += 1;
            e.disk += app.disk_rate;
            e.disk_samples += 1;
        }
    }

    /// One finished hour's totals, worked out the first time they are asked for.
    fn hour_totals(&mut self, hour: i64) -> Vec<HourTotal> {
        if let Some(k) = self.hours.get(&hour) {
            return k.clone();
        }
        // A scratch row per name, reused hour after hour: no map in the inner loop.
        let mut rows = std::mem::take(&mut self.scratch);
        if rows.len() < self.names.len() {
            rows = (0..self.names.len()).map(|i| HourTotal { name: i as u32, ..Default::default() }).collect();
        }
        let mut touched: Vec<usize> = Vec::new();
        let start = hour as f64 * 3600.0;
        self.for_each_minute(start, start + 3600.0, &mut |ni, v| {
            let slot = ni as usize;
            let Some(row) = rows.get_mut(slot) else { return };
            if row.minutes == 0 {
                touched.push(slot);
            }
            row.cpu += v.cpu as f64;
            if v.power.is_finite() {
                row.energy += v.power as f64 * 60.0;
                row.has_energy = true;
            }
            if v.disk.is_finite() {
                row.disk += v.disk as f64 * 60.0;
            }
            row.peak = row.peak.max(v.memory as f64);
            row.memory += v.memory as f64;
            row.minutes += 1;
        });
        let result: Vec<HourTotal> = touched.iter().map(|&s| rows[s].clone()).collect();
        for &s in &touched {
            rows[s] = HourTotal { name: s as u32, ..Default::default() };
        }
        self.scratch = rows;
        self.hours.insert(hour, result.clone());
        result
    }
}

impl AppHistoryStore {
    pub fn new(directory: Option<PathBuf>, retention_days: i64, read_only: bool) -> AppHistoryStore {
        let records_path = directory.as_ref().map(|d| d.join("apps.velm"));
        let names_path = directory.as_ref().map(|d| d.join("apps-names.txt"));
        let lock = records_path.as_ref().filter(|_| !read_only).and_then(|p| sys::FileLock::take(p));
        let store = AppHistoryStore {
            inner: Mutex::new(Inner {
                names: Vec::new(),
                index_by_id: HashMap::new(),
                mapped: Mapped::None,
                mapped_size: -1,
                pending: Vec::new(),
                retention: retention_days.max(1) as f64 * 86400.0,
                bucket_start: 0.0,
                samples: 0,
                running: HashMap::new(),
                last_minute: 0.0,
                last_checked: DISTANT_PAST,
                hours: HashMap::new(),
                scratch: Vec::new(),
            }),
            records_path,
            names_path,
            is_writable: lock.is_some(),
            _lock: lock,
        };
        {
            let mut inner = store.inner.lock().unwrap();
            store.load_names(&mut inner);
            inner.last_checked = sys::now();
            store.remap(&mut inner);
            let cutoff = sys::now() - inner.retention;
            if inner.record_count() > 0 && inner.timestamp(0) < cutoff {
                store.prune(&mut inner, cutoff);
            }
            if inner.record_count() > 0 {
                inner.last_minute = inner.timestamp(inner.record_count() - 1);
            }
        }
        store
    }

    fn load_names(&self, inner: &mut Inner) {
        inner.names.clear();
        inner.index_by_id.clear();
        let Some(p) = &self.names_path else { return };
        let Ok(text) = std::fs::read_to_string(p) else { return };
        for line in text.split('\n').filter(|l| !l.is_empty()) {
            let (id, name) = match line.split_once('\t') {
                Some((i, n)) => (i.to_string(), n.to_string()),
                None => (line.to_string(), line.to_string()),
            };
            inner.index_by_id.insert(id.clone(), inner.names.len() as u32);
            inner.names.push((id, name));
        }
    }

    /// Brings a reading up to date. The copy that writes the file maps it again as it writes, so
    /// it never needs to look; any other (a second copy of Velm) checks at most
    /// every half minute whether the file has grown.
    fn refresh(&self, inner: &mut Inner) {
        if self.is_writable || sys::now() - inner.last_checked <= 30.0 {
            return;
        }
        inner.last_checked = sys::now();
        let before = inner.mapped.bytes().len();
        self.remap(inner);
        let after = inner.mapped.bytes().len();
        if after == before {
            return;
        }
        // Grown, or rewritten after old minutes were dropped: names may have been added or
        // renumbered, and a shorter file means every saved hour may have moved. The minutes this
        // copy kept to itself are dropped: the copy that writes has recorded the same ones, and
        // keeping both would count them twice and put them out of time order.
        self.load_names(inner);
        inner.pending.clear();
        inner.hours.clear();
    }

    /// Reads the file afresh when it has grown, or for the first time.
    fn remap(&self, inner: &mut Inner) {
        let Some(p) = &self.records_path else { return };
        let size = std::fs::metadata(p).map(|m| m.len() as i64).unwrap_or(0);
        if size == inner.mapped_size {
            return;
        }
        inner.mapped_size = size;
        inner.mapped = Mapped::None;
        if size < HEADER_SIZE as i64 {
            return;
        }
        let Ok(file) = std::fs::File::open(p) else { return };
        let mapped = match unsafe { memmap2::Mmap::map(&file) } {
            Ok(m) => Mapped::Map(m),
            Err(_) => match std::fs::read(p) {
                Ok(b) => Mapped::Bytes(b),
                Err(_) => return,
            },
        };
        let b = mapped.bytes();
        // A file from a build with a different layout is not read; it is replaced on the next write.
        if b.len() < HEADER_SIZE || !b.starts_with(MAGIC) || u32_at(b, 8) as usize != SLOTS {
            return;
        }
        inner.mapped = mapped;
    }

    /// Drops minutes older than `cutoff`, and the names only they used.
    fn prune(&self, inner: &mut Inner, cutoff: f64) {
        let first = inner.first_index(cutoff);
        let mut kept = Vec::with_capacity(inner.record_count() - first);
        let mut used = HashSet::new();
        for i in first..inner.record_count() {
            let r = inner.record(i);
            for (ni, _) in entries(&r) {
                used.insert(ni);
            }
            kept.push(r);
        }
        // Names are renumbered so the table never grows without bound.
        let mut renumber = HashMap::new();
        let mut new_names = Vec::new();
        for (i, e) in inner.names.iter().enumerate() {
            if used.contains(&(i as u32)) {
                renumber.insert(i as u32, new_names.len() as u32);
                new_names.push(e.clone());
            }
        }
        let rewritten: Vec<Vec<u8>> = kept.iter().map(|r| renumbered(r, &renumber)).collect();
        inner.hours.clear();
        inner.index_by_id = new_names.iter().enumerate().map(|(i, (id, _))| (id.clone(), i as u32)).collect();
        inner.names = new_names;
        match (self.is_writable, &self.records_path, &self.names_path) {
            (true, Some(rp), Some(np)) => {
                let mut data = header();
                for r in &rewritten {
                    data.extend_from_slice(r);
                }
                inner.mapped = Mapped::None;
                sys::write_atomic(rp, &data);
                sys::write_atomic(np, names_text(&inner.names).as_bytes());
                inner.pending.clear();
                inner.mapped_size = -1;
                self.remap(inner);
            }
            _ => {
                inner.mapped = Mapped::None;
                inner.mapped_size = -1;
                inner.pending = rewritten;
            }
        }
    }

    /// Changes how long minutes are kept. A shorter period drops the older ones now.
    pub fn set_retention(&self, days: i64) {
        let mut inner = self.inner.lock().unwrap();
        inner.retention = days.max(1) as f64 * 86400.0;
        let cutoff = sys::now() - inner.retention;
        if inner.record_count() > 0 && inner.timestamp(0) < cutoff {
            self.prune(&mut inner, cutoff);
        }
    }

    /// Deletes every saved minute, here and on disk.
    pub fn clear(&self) {
        let mut inner = self.inner.lock().unwrap();
        if inner.record_count() > 0 {
            self.prune(&mut inner, f64::INFINITY);
        }
    }

    /// Feeds one sample of the running apps. A finished minute is saved.
    pub fn add(&self, date: Date, apps: &[AppGroup]) {
        let mut inner = self.inner.lock().unwrap();
        let minute = (date / 60.0).floor() * 60.0;
        // A clock set back must not put an older minute after a newer one.
        if minute <= inner.last_minute && inner.samples == 0 {
            return;
        }
        if inner.samples > 0 && minute != inner.bucket_start {
            self.flush_locked(&mut inner);
        }
        if minute <= inner.last_minute {
            return;
        }
        inner.bucket_start = minute;
        // Of the hundreds of groups, only the few doing something are added up, along with the
        // three holding the most memory; the idle rest could never be among a minute's busiest.
        let mut top: [Option<usize>; 3] = [None; 3];
        let mut top_memory = [0u64; 3];
        for (i, app) in apps.iter().enumerate() {
            if is_active(app) {
                inner.accumulate(app);
                continue;
            }
            let m = app.memory;
            if m > top_memory[2] {
                if m > top_memory[0] {
                    top = [Some(i), top[0], top[1]];
                    top_memory = [m, top_memory[0], top_memory[1]];
                } else if m > top_memory[1] {
                    top = [top[0], Some(i), top[1]];
                    top_memory = [top_memory[0], m, top_memory[1]];
                } else {
                    top[2] = Some(i);
                    top_memory[2] = m;
                }
            }
        }
        for i in top.into_iter().flatten() {
            inner.accumulate(&apps[i]);
        }
        inner.samples += 1;
    }

    fn flush_locked(&self, inner: &mut Inner) {
        if inner.samples == 0 {
            return;
        }
        let count = inner.samples as f64;
        let minutes: Vec<AppMinute> = inner
            .running
            .iter()
            .map(|(id, e)| AppMinute {
                id: id.clone(),
                name: e.name.clone(),
                cpu: e.cpu / count,
                memory: e.memory,
                power: if e.power_samples > 0 { e.power / count } else { f64::NAN },
                disk: if e.disk_samples > 0 { e.disk / count } else { f64::NAN },
            })
            .collect();
        inner.running.clear();
        inner.samples = 0;
        let chosen = select(&minutes);
        if chosen.is_empty() {
            return;
        }
        let mut new_names = Vec::new();
        let mut renamed = false;
        let entries: Vec<(u32, AppMinute)> = chosen
            .into_iter()
            .map(|m| {
                if let Some(&i) = inner.index_by_id.get(&m.id) {
                    // An app renamed by an update keeps its line; the newest name is used from now on.
                    if inner.names[i as usize].1 != m.name {
                        inner.names[i as usize].1 = m.name.clone();
                        renamed = true;
                    }
                    return (i, m);
                }
                let i = inner.names.len() as u32;
                inner.names.push((m.id.clone(), m.name.clone()));
                inner.index_by_id.insert(m.id.clone(), i);
                new_names.push((m.id.clone(), m.name.clone()));
                (i, m)
            })
            .collect();
        let record = encode(inner.bucket_start, &entries);
        inner.last_minute = inner.bucket_start;

        let cutoff = inner.bucket_start - inner.retention;
        if inner.record_count() > 0 && inner.timestamp(0) < cutoff - 86400.0 {
            inner.pending.push(record);
            self.prune(inner, cutoff);
            return;
        }
        let (true, Some(rp), Some(np)) = (self.is_writable, &self.records_path, &self.names_path) else {
            inner.pending.push(record);
            return;
        };
        // Names first, so a record never refers to a line that is not on disk. A rename changes a
        // line in place, so the file is written whole.
        if renamed {
            sys::write_atomic(np, names_text(&inner.names).as_bytes());
        } else if !new_names.is_empty() {
            let appended = std::fs::OpenOptions::new()
                .append(true)
                .open(np)
                .and_then(|mut f| f.write_all(names_text(&new_names).as_bytes()))
                .is_ok();
            if !appended {
                sys::write_atomic(np, names_text(&inner.names).as_bytes());
            }
        }
        // Appended when the file is whole and holds everything so far; otherwise (no file yet, one
        // cut short, or minutes that never reached it) written whole.
        let mapped_len = inner.mapped.bytes().len();
        let appended = inner.pending.is_empty()
            && mapped_len > 0
            && (|| -> Option<()> {
                let mut f = std::fs::OpenOptions::new().write(true).open(rp).ok()?;
                let end = f.seek(SeekFrom::End(0)).ok()? as usize;
                if end != mapped_len {
                    return None;
                }
                f.write_all(&record).ok()
            })()
            .is_some();
        if !appended {
            let mut data = header();
            for i in 0..inner.record_count() {
                data.extend_from_slice(&inner.record(i));
            }
            data.extend_from_slice(&record);
            inner.mapped = Mapped::None;
            if sys::write_atomic(rp, &data) {
                inner.pending.clear();
            } else {
                inner.pending.push(record);
            }
        }
        inner.mapped_size = -1;
        self.remap(inner);
    }

    pub fn flush(&self) {
        let mut inner = self.inner.lock().unwrap();
        self.flush_locked(&mut inner);
    }

    /// The apps saved for the minute nearest `date`, within a minute and a half of it.
    pub fn apps_at(&self, date: Date) -> Vec<AppMinute> {
        let mut inner = self.inner.lock().unwrap();
        self.refresh(&mut inner);
        let target = date - 30.0;
        let index = inner.first_index(target);
        let count = inner.record_count();
        let best = [index.wrapping_sub(1), index]
            .into_iter()
            .filter(|&i| i < count)
            .min_by(|&a, &b| (inner.timestamp(a) - target).abs().total_cmp(&(inner.timestamp(b) - target).abs()));
        match best {
            Some(b) if (inner.timestamp(b) - target).abs() <= 90.0 => {
                let r = inner.record(b);
                inner.minutes_of(&r)
            }
            _ => Vec::new(),
        }
    }

    /// Every app's totals between two moments, busiest by processor time first.
    pub fn usage(&self, start: Date, end: Date) -> Vec<AppUsage> {
        let mut inner = self.inner.lock().unwrap();
        self.refresh(&mut inner);
        let names = inner.names.clone();
        // Indexed by name line, so a long range is added up without a map lookup each.
        let mut totals: Vec<Option<AppUsage>> = vec![None; names.len()];
        let add_minute = |totals: &mut Vec<Option<AppUsage>>, ni: u32, v: Values| {
            let slot = ni as usize;
            if slot >= totals.len() {
                return;
            }
            let t = totals[slot].get_or_insert_with(|| AppUsage::new(&names[slot].0, &names[slot].1));
            t.cpu_seconds += v.cpu as f64 / 100.0 * 60.0;
            if v.power.is_finite() {
                t.energy += v.power as f64 * 60.0;
                t.has_energy = true;
            }
            if v.disk.is_finite() {
                t.disk_bytes += v.disk as f64 * 60.0;
            }
            t.peak_memory = t.peak_memory.max(v.memory as f64);
            t.memory_sum += v.memory as f64;
            t.minutes += 1;
        };
        let count = inner.record_count();
        // Hours before the newest minute's are finished: no minute can be added to them again.
        let newest = if count > 0 { inner.timestamp(count - 1) } else { 0.0 };
        let first_ts = if count > 0 { inner.timestamp(0) } else { start };
        let first_hour = (start.max(first_ts) / 3600.0).ceil() as i64;
        let last_hour = (end.min(newest) / 3600.0).floor() as i64;
        if last_hour - first_hour >= 3 {
            inner.for_each_minute(start, first_hour as f64 * 3600.0, &mut |ni, v| add_minute(&mut totals, ni, v));
            for hour in first_hour..last_hour {
                for h in inner.hour_totals(hour) {
                    let slot = h.name as usize;
                    if slot >= totals.len() {
                        continue;
                    }
                    let t = totals[slot].get_or_insert_with(|| AppUsage::new(&names[slot].0, &names[slot].1));
                    t.cpu_seconds += h.cpu / 100.0 * 60.0;
                    t.energy += h.energy;
                    t.has_energy = t.has_energy || h.has_energy;
                    t.disk_bytes += h.disk;
                    t.peak_memory = t.peak_memory.max(h.peak);
                    t.memory_sum += h.memory;
                    t.minutes += h.minutes;
                }
            }
            inner.for_each_minute(last_hour as f64 * 3600.0, end, &mut |ni, v| add_minute(&mut totals, ni, v));
        } else {
            inner.for_each_minute(start, end, &mut |ni, v| add_minute(&mut totals, ni, v));
        }
        let mut result: Vec<AppUsage> = totals.into_iter().flatten().collect();
        result.sort_by(|a, b| b.cpu_seconds.total_cmp(&a.cpu_seconds).then(a.name.cmp(&b.name)));
        result
    }

    /// Every app's totals between two moments, each minute counted for only the seconds of it
    /// the Mac was awake (from `sleep::awake_seconds` over `asleep`). A dark wake of a few
    /// seconds saves a whole minute; summed as one, the daemons it ran would be charged for a
    /// minute of power each time. Busiest by processor time first.
    ///
    /// `all_apps` gives the watts of every measured app in the minute starting at its argument
    /// (NaN when not known). What the saved apps leave of it is added up as one more entry,
    /// [`OTHER_APPS`]: the apps outside each minute's few saved.
    pub fn usage_awake(&self, start: Date, end: Date, asleep: &[(Date, Date)], all_apps: &dyn Fn(Date) -> f64) -> Vec<AppUsage> {
        let mut inner = self.inner.lock().unwrap();
        self.refresh(&mut inner);
        let names = inner.names.clone();
        let mut totals: Vec<Option<AppUsage>> = vec![None; names.len()];
        let mut other = AppUsage::new(OTHER_APPS, "Other apps");
        // The minute being read: its start, its awake share, and its saved apps' watts.
        let mut minute = f64::NAN;
        let mut share = 1.0;
        let mut saved = 0.0;
        let close = |minute: f64, share: f64, saved: f64, other: &mut AppUsage| {
            if minute.is_nan() {
                return;
            }
            let all = all_apps(minute);
            if all.is_finite() {
                other.energy += (all - saved).max(0.0) * 60.0 * share;
                other.has_energy = true;
                other.minutes += 1;
            }
        };
        inner.for_each_minute_at(start, end, &mut |ts, ni, v| {
            if ts != minute {
                close(minute, share, saved, &mut other);
                minute = ts;
                share = crate::sleep::awake_seconds(asleep, ts) / 60.0;
                saved = 0.0;
            }
            let slot = ni as usize;
            if slot >= totals.len() {
                return;
            }
            let t = totals[slot].get_or_insert_with(|| AppUsage::new(&names[slot].0, &names[slot].1));
            t.cpu_seconds += v.cpu as f64 / 100.0 * 60.0 * share;
            if v.power.is_finite() {
                t.energy += v.power as f64 * 60.0 * share;
                t.has_energy = true;
                saved += v.power as f64;
            }
            if v.disk.is_finite() {
                t.disk_bytes += v.disk as f64 * 60.0 * share;
            }
            t.peak_memory = t.peak_memory.max(v.memory as f64);
            t.memory_sum += v.memory as f64;
            t.minutes += 1;
        });
        close(minute, share, saved, &mut other);
        let mut result: Vec<AppUsage> = totals.into_iter().flatten().collect();
        result.sort_by(|a, b| b.cpu_seconds.total_cmp(&a.cpu_seconds).then(a.name.cmp(&b.name)));
        if other.energy > 0.0 {
            result.push(other);
        }
        result
    }

    /// How far back the saved minutes reach. None before the first.
    pub fn first_minute(&self) -> Option<Date> {
        let mut inner = self.inner.lock().unwrap();
        self.refresh(&mut inner);
        if inner.record_count() > 0 { Some(inner.timestamp(0)) } else { None }
    }
}

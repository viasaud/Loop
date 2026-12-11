//! Which apps were busy, minute by minute, kept on disk beside the readings.
//!
//! Each minute keeps the few apps that mattered most in it (the busiest by processor, memory,
//! power and disk), so a question like "what was running at 3 am?" has an answer for as long as
//! the readings are kept. The record file is a 16-byte header (`PALM_A1\n`, then the slots per
//! record) followed by fixed-size records, so any minute is found by binary search; names live
//! in a text file beside it, one `id<TAB>name` a line, referred to by line number.

use crate::models::AppGroup;
use crate::sys::{self, Date, DISTANT_PAST};
use std::collections::{HashMap, HashSet};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

mod record;

use record::{for_each_entry, is_ours, names_text, offset, renumbered, ts_at, HEADER_SIZE};
pub use record::{encode, entries, header, SLOTS};
pub use record::Values;
pub(crate) use record::RECORD_SIZE;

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
    /// Watts, averaged over the minute. NaN when macOS would not let Palm measure it.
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

    /// Adds one saved minute, of which `share` (0 to 1) counts: the part the Mac was awake.
    fn add_minute(&mut self, v: Values, share: f64) {
        self.cpu_seconds += f64::from(v.cpu) / 100.0 * 60.0 * share;
        if v.power.is_finite() {
            self.energy += f64::from(v.power) * 60.0 * share;
            self.has_energy = true;
        }
        if v.disk.is_finite() {
            self.disk_bytes += f64::from(v.disk) * 60.0 * share;
        }
        self.peak_memory = self.peak_memory.max(f64::from(v.memory));
        self.memory_sum += f64::from(v.memory);
        self.minutes += 1;
    }
}

/// The id of the entry [`AppHistoryStore::usage_awake`] adds for the apps not saved.
/// Kept as Loop named it: saved files hold this id.
pub const OTHER_APPS: &str = "loop.other-apps";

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
    crate::history::HistoryStore::default_path().parent().map(std::path::Path::to_path_buf)
}

/// Adds one finished hour's per-app totals into `totals`.
fn add_hour(totals: &mut [Option<AppUsage>], names: &[(String, String)], hour: &[HourTotal]) {
    for h in hour {
        let Some(t) = entry(totals, names, h.name) else { continue };
        t.cpu_seconds += h.cpu / 100.0 * 60.0;
        t.energy += h.energy;
        t.has_energy = t.has_energy || h.has_energy;
        t.disk_bytes += h.disk;
        t.peak_memory = t.peak_memory.max(h.peak);
        t.memory_sum += h.memory;
        t.minutes += h.minutes;
    }
}

/// The running totals for the app on name line `ni`, started the first time it is met.
fn entry<'a>(totals: &'a mut [Option<AppUsage>], names: &[(String, String)], ni: u32) -> Option<&'a mut AppUsage> {
    let (id, name) = names.get(ni as usize)?;
    Some(totals.get_mut(ni as usize)?.get_or_insert_with(|| AppUsage::new(id, name)))
}

fn is_active(app: &AppGroup) -> bool {
    app.cpu >= 0.1 || (!app.is_restricted() && (app.power >= 0.01 || app.disk_rate >= 4096.0))
}

/// Whether `path` holds one of our files that can't be read at the moment (permissions, a
/// failing disk). A missing, cut-short or foreign file is not: those are replaced.
fn is_unreadable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if meta.len() < HEADER_SIZE as u64 {
        return false;
    }
    let mut head = vec![0u8; HEADER_SIZE];
    match std::fs::File::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)) {
        Ok(()) => is_ours(&head),
        Err(_) => true,
    }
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

/// How the names file changes with a minute: not at all, by new lines at its end, or by a line
/// rewritten in place for an app renamed by an update, which takes writing it whole.
enum NameChange {
    None,
    Added(Vec<(String, String)>),
    Renamed,
}

/// Brings the names file up to date: new lines appended, or the whole file written when a line
/// changed or appending fails.
fn save_names(path: &Path, all: &[(String, String)], change: NameChange) {
    let append = |added: &[(String, String)]| std::fs::OpenOptions::new().append(true).open(path).and_then(|mut f| f.write_all(names_text(added).as_bytes())).is_ok();
    match change {
        NameChange::None => {}
        NameChange::Added(added) if append(&added) => {}
        NameChange::Added(_) | NameChange::Renamed => {
            sys::write_atomic(path, names_text(all).as_bytes());
        }
    }
}

impl Inner {
    /// The minute's averages of every app seen in it, and a fresh start for the next.
    fn finish_minute(&mut self) -> Vec<AppMinute> {
        if self.samples == 0 {
            return Vec::new();
        }
        let count = f64::from(self.samples);
        self.samples = 0;
        self.running
            .drain()
            .map(|(id, e)| AppMinute {
                id,
                cpu: e.cpu / count,
                memory: e.memory,
                power: if e.power_samples > 0 { e.power / count } else { f64::NAN },
                disk: if e.disk_samples > 0 { e.disk / count } else { f64::NAN },
                name: e.name,
            })
            .collect()
    }

    /// Each app's line in the names file, a new line for an app not seen before. An app renamed
    /// by an update keeps its line; the newest name is used from now on.
    fn number(&mut self, minutes: Vec<AppMinute>) -> (Vec<(u32, AppMinute)>, NameChange) {
        let mut change = NameChange::None;
        let entries = minutes
            .into_iter()
            .map(|m| {
                // As the names file will read them back, so a reload finds the same lines.
                let (id, name) = (record::clean(&m.id), record::clean(&m.name));
                if let Some(&i) = self.index_by_id.get(&id) {
                    let line = &mut self.names[i as usize].1;
                    if *line != name {
                        line.clone_from(&name);
                        change = NameChange::Renamed;
                    }
                    return (i, m);
                }
                let i = self.names.len() as u32;
                self.names.push((id.clone(), name.clone()));
                self.index_by_id.insert(id.clone(), i);
                match &mut change {
                    NameChange::None => change = NameChange::Added(vec![(id, name)]),
                    NameChange::Added(added) => added.push((id, name)),
                    NameChange::Renamed => {}
                }
                (i, m)
            })
            .collect();
        (entries, change)
    }

    /// A copy of just the minutes from `from` up to `to`, to be read after the lock is let go.
    fn view(&self, from: f64, to: f64) -> Inner {
        let saved = self.saved_count();
        let (first, last) = (self.first_index(from).min(saved), self.first_index(to).min(saved));
        let mapped = if first < last {
            let mut bytes = header();
            bytes.extend_from_slice(&self.mapped.bytes()[offset(first)..offset(last)]);
            Mapped::Bytes(bytes)
        } else {
            Mapped::None
        };
        Inner {
            names: self.names.clone(),
            index_by_id: HashMap::new(),
            mapped,
            mapped_size: -1,
            pending: self.pending.clone(),
            retention: self.retention,
            bucket_start: 0.0,
            samples: 0,
            running: HashMap::new(),
            last_minute: 0.0,
            last_checked: DISTANT_PAST,
            hours: HashMap::new(),
            scratch: Vec::new(),
        }
    }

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
            let s = offset(index);
            return self.mapped.bytes()[s..s + RECORD_SIZE].to_vec();
        }
        self.pending[index - saved].clone()
    }
    fn timestamp(&self, index: usize) -> f64 {
        let saved = self.saved_count();
        if index < saved {
            return ts_at(self.mapped.bytes(), offset(index));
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
            let base = offset(index);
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
                    cpu: f64::from(v.cpu),
                    memory: f64::from(v.memory),
                    power: f64::from(v.power),
                    disk: f64::from(v.disk),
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
            row.cpu += f64::from(v.cpu);
            if v.power.is_finite() {
                row.energy += f64::from(v.power) * 60.0;
                row.has_energy = true;
            }
            if v.disk.is_finite() {
                row.disk += f64::from(v.disk) * 60.0;
            }
            row.peak = row.peak.max(f64::from(v.memory));
            row.memory += f64::from(v.memory);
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
    pub fn new(directory: Option<&Path>, retention_days: i64, read_only: bool) -> AppHistoryStore {
        let records_path = directory.map(|d| d.join("apps.palm"));
        let names_path = directory.map(|d| d.join("apps-names.txt"));
        let lock = records_path.as_ref().filter(|_| !read_only).and_then(|p| sys::FileLock::take(p));
        let store = AppHistoryStore {
            inner: Mutex::new(Inner {
                names: Vec::new(),
                index_by_id: HashMap::new(),
                mapped: Mapped::None,
                mapped_size: -1,
                pending: Vec::new(),
                retention: crate::history::seconds(retention_days),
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
            let mut inner = crate::sys::lock(&store.inner);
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
    /// it never needs to look; any other (a second copy of Palm) checks at most
    /// every half minute whether the file has grown.
    fn refresh(&self, inner: &mut Inner) {
        if self.is_writable || !crate::time::due(sys::now(), inner.last_checked, 30.0) {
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
        let size = std::fs::metadata(p).map_or(0, |m| m.len() as i64);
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
        if !is_ours(b) {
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
        if let (true, Some(rp), Some(np)) = (self.is_writable, &self.records_path, &self.names_path) {
            let mut data = header();
            for r in &rewritten {
                data.extend_from_slice(r);
            }
            // Nothing in memory changes until both files are down: a failed write leaves the old
            // minutes and names as they were. The names go first, and a records failure puts the
            // old names back, so the two files never disagree for longer than the second write.
            let old_names = names_text(&inner.names);
            if !sys::write_atomic(np, names_text(&new_names).as_bytes()) {
                return;
            }
            if !sys::write_atomic(rp, &data) {
                sys::write_atomic(np, old_names.as_bytes());
                return;
            }
            inner.mapped = Mapped::None;
            inner.pending.clear();
            inner.mapped_size = -1;
            inner.hours.clear();
            inner.index_by_id = new_names.iter().enumerate().map(|(i, (id, _))| (id.clone(), i as u32)).collect();
            inner.names = new_names;
            self.remap(inner);
        } else {
            inner.hours.clear();
            inner.index_by_id = new_names.iter().enumerate().map(|(i, (id, _))| (id.clone(), i as u32)).collect();
            inner.names = new_names;
            inner.mapped = Mapped::None;
            inner.mapped_size = -1;
            inner.pending = rewritten;
        }
    }

    /// Changes how long minutes are kept. A shorter period drops the older ones now.
    pub fn set_retention(&self, days: i64) {
        let mut inner = crate::sys::lock(&self.inner);
        inner.retention = crate::history::seconds(days);
        let cutoff = sys::now() - inner.retention;
        if inner.record_count() > 0 && inner.timestamp(0) < cutoff {
            self.prune(&mut inner, cutoff);
        }
    }

    /// Deletes every saved minute, here and on disk.
    pub fn clear(&self) {
        let mut inner = crate::sys::lock(&self.inner);
        if inner.record_count() > 0 {
            self.prune(&mut inner, f64::INFINITY);
        }
    }

    /// Feeds one sample of the running apps. A finished minute is saved.
    pub fn add(&self, date: Date, apps: &[AppGroup]) {
        let mut inner = crate::sys::lock(&self.inner);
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
        let chosen = select(&inner.finish_minute());
        if chosen.is_empty() {
            return;
        }
        let (entries, names) = inner.number(chosen);
        let record = encode(inner.bucket_start, &entries);
        inner.last_minute = inner.bucket_start;

        let cutoff = inner.bucket_start - inner.retention;
        if inner.record_count() > 0 && inner.timestamp(0) < cutoff - 86400.0 {
            inner.pending.push(record);
            self.prune(inner, cutoff);
            return;
        }
        let (true, Some(records_path), Some(names_path)) = (self.is_writable, &self.records_path, &self.names_path) else {
            inner.pending.push(record);
            return;
        };
        // Names first, so a record never refers to a line that is not on disk.
        save_names(names_path, &inner.names, names);
        self.save_record(inner, records_path, record);
    }

    /// Appends a minute's record when the file is whole and holds everything so far; otherwise
    /// (no file yet, one cut short, or minutes that never reached it) writes the file whole.
    fn save_record(&self, inner: &mut Inner, path: &Path, record: Vec<u8>) {
        let mapped_len = inner.mapped.bytes().len();
        let append = || -> Option<()> {
            let mut f = std::fs::OpenOptions::new().write(true).open(path).ok()?;
            let end = f.seek(SeekFrom::End(0)).ok()? as usize;
            (end == mapped_len).then_some(())?;
            f.write_all(&record).ok()
        };
        let appended = inner.pending.is_empty() && mapped_len > 0 && append().is_some();
        if !appended && mapped_len == 0 && is_unreadable(path) {
            // A history that can't be read right now is not ours to replace: the minute waits.
            inner.pending.push(record);
            inner.mapped_size = -1;
            self.remap(inner);
            return;
        }
        if !appended {
            let mut data = header();
            for i in 0..inner.record_count() {
                data.extend_from_slice(&inner.record(i));
            }
            data.extend_from_slice(&record);
            inner.mapped = Mapped::None;
            if sys::write_atomic(path, &data) {
                inner.pending.clear();
            } else {
                inner.pending.push(record);
            }
        }
        inner.mapped_size = -1;
        self.remap(inner);
    }

    pub fn flush(&self) {
        let mut inner = crate::sys::lock(&self.inner);
        self.flush_locked(&mut inner);
    }

    /// The apps saved for the minute nearest `date`, within a minute and a half of it.
    pub fn apps_at(&self, date: Date) -> Vec<AppMinute> {
        let mut inner = crate::sys::lock(&self.inner);
        self.refresh(&mut inner);
        let target = date - 30.0;
        let index = inner.first_index(target);
        let count = inner.record_count();
        let best = [index.wrapping_sub(1), index] // wraps: index 0 has no record before it, and usize::MAX is out of range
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
        let mut inner = crate::sys::lock(&self.inner);
        self.refresh(&mut inner);
        let names = inner.names.clone();
        // Indexed by name line, so a long range is added up without a map lookup each.
        let mut totals: Vec<Option<AppUsage>> = vec![None; names.len()];
        let add_minute = |totals: &mut Vec<Option<AppUsage>>, ni: u32, v: Values| {
            if let Some(t) = entry(totals, &names, ni) {
                t.add_minute(v, 1.0);
            }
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
                add_hour(&mut totals, &names, &inner.hour_totals(hour));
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
        // Only the range asked for is copied under the lock; adding it up can take a while.
        let inner = {
            let mut inner = crate::sys::lock(&self.inner);
            self.refresh(&mut inner);
            inner.view(start, end)
        };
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
            let Some(t) = entry(&mut totals, &names, ni) else { return };
            t.add_minute(v, share);
            if v.power.is_finite() {
                saved += f64::from(v.power);
            }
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
        let mut inner = crate::sys::lock(&self.inner);
        self.refresh(&mut inner);
        if inner.record_count() > 0 { Some(inner.timestamp(0)) } else { None }
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn an_id_with_a_tab_keeps_one_line() {
        let store = AppHistoryStore::new(None, 1, true);
        let mut inner = crate::sys::lock(&store.inner);
        let app = AppMinute { id: "a\tb".into(), name: "A\nB".into(), cpu: 0.0, memory: 0.0, power: 0.0, disk: 0.0 };
        inner.number(vec![app.clone()]);
        let (entries, change) = inner.number(vec![app]);
        assert_eq!(inner.names, vec![("a b".to_string(), "A B".to_string())]);
        assert_eq!(entries[0].0, 0);
        assert!(matches!(change, NameChange::None));
    }
}

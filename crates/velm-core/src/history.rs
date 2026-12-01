//! One reading a minute, kept on disk, and the arithmetic for drawing it.

use crate::models::Snapshot;
use crate::sys::{self, Date};
use std::collections::HashMap;
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Fixed-capacity buffer that overwrites its oldest element.
#[derive(Clone, Debug)]
pub struct RingBuffer<T: Clone> {
    storage: Vec<T>,
    head: usize,
    pub capacity: usize,
}

impl<T: Clone> RingBuffer<T> {
    pub fn new(capacity: usize) -> RingBuffer<T> {
        let capacity = capacity.max(1);
        RingBuffer { storage: Vec::with_capacity(capacity), head: 0, capacity }
    }
    pub fn push(&mut self, element: T) {
        if self.storage.len() < self.capacity {
            self.storage.push(element);
        } else {
            self.storage[self.head] = element;
            self.head = (self.head + 1) % self.capacity;
        }
    }
    /// Elements from oldest to newest.
    pub fn elements(&self) -> Vec<T> {
        if self.storage.len() != self.capacity || self.head == 0 {
            return self.storage.clone();
        }
        let mut v = self.storage[self.head..].to_vec();
        v.extend_from_slice(&self.storage[..self.head]);
        v
    }
    pub fn last(&self) -> Option<&T> {
        if self.storage.is_empty() {
            return None;
        }
        Some(&self.storage[(self.head + self.storage.len() - 1) % self.storage.len()])
    }
    /// The elements from the first that passes `keep` onwards, oldest first, read in place.
    /// `keep` must hold for every element after the first that passes it (a time cutoff, say), so
    /// the start is found by binary search.
    pub fn since(&self, keep: impl Fn(&T) -> bool) -> Vec<T> {
        let len = self.storage.len();
        let first = if len == self.capacity { self.head } else { 0 };
        let at = |i: usize| &self.storage[(first + i) % len];
        let (mut low, mut high) = (0, len);
        while low < high {
            let mid = (low + high) / 2;
            if keep(at(mid)) { high = mid } else { low = mid + 1 }
        }
        (low..len).map(|i| at(i).clone()).collect()
    }

    /// The newest `n` elements, oldest first, read in place.
    pub fn suffix(&self, n: usize) -> Vec<T> {
        let len = self.storage.len();
        let take = n.min(len);
        let first = if len == self.capacity { self.head } else { 0 };
        (len - take..len).map(|i| self.storage[(first + i) % len].clone()).collect()
    }
}

/// The metrics Velm keeps a timeline for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MetricKey {
    Cpu,
    CpuUser,
    CpuSystem,
    Memory,
    MemoryPressure,
    Swap,
    Gpu,
    NetDown,
    NetUp,
    DiskRead,
    DiskWrite,
    Temperature,
    Power,
    Battery,
    Fan,
    /// Watts of processor energy of every app macOS lets Velm measure, together: the app
    /// history keeps only a minute's busiest few, so the rest are known only in this total.
    AppsPower,
}

impl MetricKey {
    pub const ALL: [MetricKey; 16] = [
        MetricKey::Cpu,
        MetricKey::CpuUser,
        MetricKey::CpuSystem,
        MetricKey::Memory,
        MetricKey::MemoryPressure,
        MetricKey::Swap,
        MetricKey::Gpu,
        MetricKey::NetDown,
        MetricKey::NetUp,
        MetricKey::DiskRead,
        MetricKey::DiskWrite,
        MetricKey::Temperature,
        MetricKey::Power,
        MetricKey::Battery,
        MetricKey::Fan,
        MetricKey::AppsPower,
    ];

    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedValue {
    pub date: Date,
    pub value: f64,
}

/// One averaged minute of readings. Fixed-size, so a year of history is a single block of
/// memory and stays small on disk.
#[derive(Clone, Copy, Debug)]
pub struct MinuteRecord {
    pub timestamp: f64,
    /// Room for every metric, with a little to spare. Unused slots hold NaN.
    slots: [f32; 16],
}

impl MinuteRecord {
    /// How many readings a record can hold. `MetricKey` must never outgrow it.
    pub const CAPACITY: usize = 16;
    pub const FIELD_COUNT: usize = MetricKey::ALL.len();
    pub const BYTE_SIZE: usize = Self::byte_size(Self::FIELD_COUNT);

    pub const fn byte_size(field_count: usize) -> usize {
        8 + field_count * 4
    }

    /// Readings beyond `values.len()` are recorded as missing.
    pub fn new(timestamp: f64, values: &[f32]) -> MinuteRecord {
        let mut slots = [f32::NAN; 16];
        for (i, v) in values.iter().take(Self::CAPACITY).enumerate() {
            slots[i] = *v;
        }
        MinuteRecord { timestamp, slots }
    }

    /// The minute's average, or NaN when that reading was not available during the minute.
    pub fn value(&self, key: MetricKey) -> f64 {
        self.slots[key.index()] as f64
    }

    pub fn encoded(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(Self::BYTE_SIZE);
        data.extend_from_slice(&self.timestamp.to_bits().to_le_bytes());
        for v in &self.slots[..Self::FIELD_COUNT] {
            data.extend_from_slice(&v.to_bits().to_le_bytes());
        }
        data
    }

    /// Decodes records written with `stored_fields` readings each. A file from a build that
    /// tracked fewer metrics reads back with the newer ones missing; extra ones are ignored.
    pub fn decode(data: &[u8], stored_fields: usize) -> Vec<MinuteRecord> {
        if stored_fields == 0 {
            return Vec::new();
        }
        let size = Self::byte_size(stored_fields);
        let count = data.len() / size;
        let mut records = Vec::with_capacity(count);
        for i in 0..count {
            let base = i * size;
            let ts = f64::from_bits(u64::from_le_bytes(data[base..base + 8].try_into().unwrap()));
            if !(ts.is_finite() && ts > 0.0) {
                continue;
            }
            let mut values = vec![f32::NAN; Self::FIELD_COUNT];
            for (field, v) in values.iter_mut().enumerate().take(stored_fields.min(Self::FIELD_COUNT)) {
                let o = base + 8 + field * 4;
                *v = f32::from_bits(u32::from_le_bytes(data[o..o + 4].try_into().unwrap()));
            }
            records.push(MinuteRecord::new(ts, &values));
        }
        records
    }
}

/// Missing readings compare equal to each other, unlike NaN itself.
impl PartialEq for MinuteRecord {
    fn eq(&self, other: &Self) -> bool {
        if self.timestamp != other.timestamp {
            return false;
        }
        (0..Self::CAPACITY).all(|i| {
            self.slots[i].to_bits() == other.slots[i].to_bits() || (self.slots[i].is_nan() && other.slots[i].is_nan())
        })
    }
}

pub const MAGIC: &[u8] = b"VELM_H2\n";
/// The first format: no field count, always fifteen readings per record.
pub const LEGACY_MAGIC: &[u8] = b"VELM_H1\n";
pub const LEGACY_FIELD_COUNT: usize = 15;
pub const HEADER_SIZE: usize = 16;

pub fn header(field_count: usize) -> Vec<u8> {
    let mut d = MAGIC.to_vec();
    d.extend_from_slice(&(field_count as u32).to_le_bytes());
    d.extend_from_slice(&[0, 0, 0, 0]);
    d
}

/// Reads a history file of either format: the records, and whether the file is current.
/// None when it is not one.
pub fn parse(data: &[u8]) -> Option<(Vec<MinuteRecord>, bool)> {
    if data.starts_with(MAGIC) && data.len() >= HEADER_SIZE {
        let stored = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        if stored == 0 || stored > 4096 {
            return None;
        }
        // A file that ends part-way through a record (a full disk, a power cut) is not current:
        // it is rewritten whole, so nothing is ever appended after the stray bytes.
        let whole = (data.len() - HEADER_SIZE).is_multiple_of(MinuteRecord::byte_size(stored));
        return Some((
            MinuteRecord::decode(&data[HEADER_SIZE..], stored),
            stored == MinuteRecord::FIELD_COUNT && whole,
        ));
    }
    if data.starts_with(LEGACY_MAGIC) {
        return Some((MinuteRecord::decode(&data[LEGACY_MAGIC.len()..], LEGACY_FIELD_COUNT), false));
    }
    None
}

struct Inner {
    records: Arc<Vec<MinuteRecord>>,
    bucket_start: f64,
    sums: Vec<f64>,
    /// How many samples reported each reading this minute. Some, like power, come and go.
    counts: Vec<u32>,
    bucket_count: u32,
    retention: f64,
    days: i64,
}

/// Averages live samples into one record per minute and persists them.
///
/// The file is a 16-byte header (`VELM_H2\n`, then how many readings each record holds) followed
/// by fixed-size records. Only one process writes it: a second copy of Velm reads the history
/// but leaves the file alone.
pub struct HistoryStore {
    inner: Mutex<Inner>,
    file: Option<PathBuf>,
    /// False when another copy of Velm already owns the file, or there is no file.
    pub is_writable: bool,
    _lock: Option<sys::FileLock>,
}

impl HistoryStore {
    /// `read_only` opens the history without ever writing to it, whoever else has it open.
    pub fn new(file: Option<PathBuf>, retention_days: i64, read_only: bool) -> HistoryStore {
        let days = retention_days.max(1);
        let lock = file.as_ref().filter(|_| !read_only).and_then(|f| sys::FileLock::take(f));
        let store = HistoryStore {
            inner: Mutex::new(Inner {
                records: Arc::new(Vec::new()),
                bucket_start: 0.0,
                sums: vec![0.0; MinuteRecord::FIELD_COUNT],
                counts: vec![0; MinuteRecord::FIELD_COUNT],
                bucket_count: 0,
                retention: days as f64 * 86400.0,
                days,
            }),
            file,
            is_writable: lock.is_some(),
            _lock: lock,
        };
        store.load();
        store
    }

    pub fn default_path() -> Option<PathBuf> {
        let dir = PathBuf::from(sys::home_dir()).join("Library/Application Support/Velm");
        let _ = std::fs::create_dir_all(&dir);
        Some(dir.join("history.velm"))
    }

    /// How many days of history this store keeps.
    pub fn retention_days(&self) -> i64 {
        self.inner.lock().unwrap().days
    }

    /// Changes how long history is kept, at once. A shorter period drops the older records now.
    pub fn set_retention(&self, days: i64) {
        let mut inner = self.inner.lock().unwrap();
        inner.days = days.max(1);
        inner.retention = inner.days as f64 * 86400.0;
        let cutoff = sys::now() - inner.retention;
        if inner.records.first().is_some_and(|r| r.timestamp < cutoff) {
            Arc::make_mut(&mut inner.records).retain(|r| r.timestamp >= cutoff);
            self.rewrite(&inner.records);
        }
    }

    /// Deletes every saved minute, here and on disk.
    pub fn clear(&self) {
        let mut inner = self.inner.lock().unwrap();
        Arc::make_mut(&mut inner.records).clear();
        self.rewrite(&inner.records);
    }

    fn load(&self) {
        let Some(file) = &self.file else { return };
        let Ok(data) = std::fs::read(file) else { return };
        let Some((parsed, current)) = parse(&data) else { return };
        let mut inner = self.inner.lock().unwrap();
        let cutoff = sys::now() - inner.retention;
        let mut records: Vec<MinuteRecord> = parsed.iter().filter(|r| r.timestamp >= cutoff).copied().collect();
        records.sort_by(|a, b| a.timestamp.total_cmp(&b.timestamp));
        // Rewrite when old records were dropped, so the file never grows without bound, and when
        // the file came from an older format, so appending to it stays valid.
        let rewrite = records.len() < parsed.len() || !current;
        inner.records = Arc::new(records);
        if rewrite {
            self.rewrite(&inner.records);
        }
    }

    fn rewrite(&self, records: &[MinuteRecord]) {
        let (true, Some(file)) = (self.is_writable, &self.file) else { return };
        let mut data = header(MinuteRecord::FIELD_COUNT);
        data.reserve(records.len() * MinuteRecord::BYTE_SIZE);
        for r in records {
            data.extend_from_slice(&r.encoded());
        }
        crate::sys::write_atomic(file, &data);
    }

    /// Feeds one live sample. Returns the minute record it completed, if any.
    pub fn add(&self, date: Date, values: &HashMap<MetricKey, f64>) -> Option<MinuteRecord> {
        let mut inner = self.inner.lock().unwrap();
        let minute = (date / 60.0).floor() * 60.0;
        // A clock set back must not put an older minute after a newer one: the records are
        // searched in time order.
        if inner.records.last().is_some_and(|l| minute <= l.timestamp) {
            return None;
        }
        let mut finished = None;
        if inner.bucket_count > 0 && minute != inner.bucket_start {
            finished = self.flush_locked(&mut inner);
        }
        inner.bucket_start = minute;
        for key in MetricKey::ALL {
            if let Some(&v) = values.get(&key) && v.is_finite() {
                inner.sums[key.index()] += v;
                inner.counts[key.index()] += 1;
            }
        }
        inner.bucket_count += 1;
        finished
    }

    fn flush_locked(&self, inner: &mut Inner) -> Option<MinuteRecord> {
        if inner.bucket_count == 0 {
            return None;
        }
        // A reading nobody reported is recorded as missing, never as a zero that would draw a dip.
        let values: Vec<f32> = inner
            .sums
            .iter()
            .zip(&inner.counts)
            .map(|(&s, &c)| if c > 0 { (s / c as f64) as f32 } else { f32::NAN })
            .collect();
        let record = MinuteRecord::new(inner.bucket_start, &values);
        inner.sums = vec![0.0; MinuteRecord::FIELD_COUNT];
        inner.counts = vec![0; MinuteRecord::FIELD_COUNT];
        inner.bucket_count = 0;
        Arc::make_mut(&mut inner.records).push(record);

        let cutoff = record.timestamp - inner.retention;
        if inner.records.first().is_some_and(|f| f.timestamp < cutoff - 86400.0) {
            Arc::make_mut(&mut inner.records).retain(|r| r.timestamp >= cutoff);
            self.rewrite(&inner.records);
        } else if let (true, Some(file)) = (self.is_writable, &self.file) {
            let appended = (|| -> Option<()> {
                let mut f = std::fs::OpenOptions::new().write(true).open(file).ok()?;
                let end = f.seek(SeekFrom::End(0)).ok()? as usize;
                if end < HEADER_SIZE || !(end - HEADER_SIZE).is_multiple_of(MinuteRecord::BYTE_SIZE) {
                    return None;
                }
                f.write_all(&record.encoded()).ok()
            })();
            if appended.is_none() {
                self.rewrite(&inner.records);
            }
        }
        Some(record)
    }

    pub fn flush(&self) {
        let mut inner = self.inner.lock().unwrap();
        self.flush_locked(&mut inner);
    }

    /// Every record kept, oldest first. Taking it is free: the vector is shared, and copied once
    /// the next time a minute is added while the caller still holds it.
    pub fn snapshot(&self) -> Arc<Vec<MinuteRecord>> {
        self.inner.lock().unwrap().records.clone()
    }
}

/// The index of the first record at or after `timestamp`, by binary search: records are in
/// time order, so a window never needs a pass over the whole history.
pub fn first_index(records: &[MinuteRecord], timestamp: f64) -> usize {
    records.partition_point(|r| r.timestamp < timestamp)
}

/// One metric over a time window, thinned to about `max_points`. Each point is the highest
/// minute in its stretch of time, at the moment it happened, so a spike is never averaged away
/// and the tallest point is always the window's peak.
pub fn series(records: &[MinuteRecord], key: MetricKey, since: Date, max_points: usize, keep_lowest: bool) -> Vec<TimedValue> {
    let first = first_index(records, since);
    if first >= records.len() {
        return Vec::new();
    }
    let span = (records[records.len() - 1].timestamp - since).max(60.0);
    // Whole minutes, anchored to the clock, so a point does not change as the window slides.
    let step = ((span / max_points.max(1) as f64 / 60.0).ceil() * 60.0).max(60.0);
    let mut result = Vec::with_capacity((records.len() - first).min(max_points.saturating_add(2)));
    let mut bucket = f64::NEG_INFINITY;
    let mut best: Option<TimedValue> = None;
    for r in &records[first..] {
        let value = r.value(key);
        // Minutes with no reading leave a gap in the line rather than a point.
        if !value.is_finite() {
            continue;
        }
        let current = (r.timestamp / step).floor();
        if current != bucket {
            if let Some(b) = best.take() {
                result.push(b);
            }
            bucket = current;
        }
        let better = match best {
            None => true,
            Some(b) => {
                if keep_lowest {
                    value < b.value
                } else {
                    value > b.value
                }
            }
        };
        if better {
            best = Some(TimedValue { date: r.timestamp + 30.0, value });
        }
    }
    if let Some(b) = best {
        result.push(b);
    }
    result
}

/// The highest minute of one metric in a window, with when it happened.
pub fn peak(records: &[MinuteRecord], key: MetricKey, since: Date) -> Option<TimedValue> {
    let mut best: Option<TimedValue> = None;
    for r in &records[first_index(records, since)..] {
        let v = r.value(key);
        if !v.is_finite() || best.is_some_and(|b| v <= b.value) {
            continue;
        }
        best = Some(TimedValue { date: r.timestamp + 30.0, value: v });
    }
    best
}

impl Snapshot {
    /// The value of each tracked metric at this instant.
    pub fn metric_values(&self) -> HashMap<MetricKey, f64> {
        let mut v = HashMap::from([
            (MetricKey::Cpu, self.cpu.total()),
            (MetricKey::CpuUser, self.cpu.user),
            (MetricKey::CpuSystem, self.cpu.system),
            (MetricKey::Memory, self.memory.used_fraction()),
            (MetricKey::MemoryPressure, (100 - self.memory.available_percent) as f64 / 100.0),
            (MetricKey::Swap, self.memory.swap_used as f64),
            (MetricKey::Gpu, self.gpu.utilization),
            (MetricKey::NetDown, self.network.down_rate),
            (MetricKey::NetUp, self.network.up_rate),
            (MetricKey::DiskRead, self.disk.read_rate),
            (MetricKey::DiskWrite, self.disk.write_rate),
        ]);
        if let Some(h) = self.sensors.hottest() {
            v.insert(MetricKey::Temperature, h.celsius);
        }
        if let Some(p) = self.battery.system_power {
            v.insert(MetricKey::Power, p);
        }
        if self.battery.present {
            v.insert(MetricKey::Battery, self.battery.percent as f64 / 100.0);
        }
        if let Some(f) = self.sensors.fans.iter().map(|f| f.rpm).reduce(f64::max) {
            v.insert(MetricKey::Fan, f);
        }
        // Only once the processes have been read with a measured app: before, the total is unknown.
        let measured = self.processes.apps.iter().filter(|a| !a.is_restricted() && a.power.is_finite());
        let mut any = false;
        let total: f64 = measured.inspect(|_| any = true).map(|a| a.power).sum();
        if any {
            v.insert(MetricKey::AppsPower, total);
        }
        v
    }
}

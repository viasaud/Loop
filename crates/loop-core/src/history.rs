//! One reading a minute, kept on disk, and the arithmetic for drawing it.

use crate::models::Snapshot;
use crate::sys::{self, Date};
use std::collections::{HashMap, VecDeque};
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Fixed-capacity buffer that overwrites its oldest element.
#[derive(Clone, Debug)]
pub struct RingBuffer<T> {
    items: VecDeque<T>,
    capacity: usize,
}

impl<T: Clone> RingBuffer<T> {
    pub fn new(capacity: usize) -> RingBuffer<T> {
        let capacity = capacity.max(1);
        RingBuffer { items: VecDeque::with_capacity(capacity), capacity }
    }

    pub fn push(&mut self, element: T) {
        if self.items.len() == self.capacity {
            self.items.pop_front();
        }
        self.items.push_back(element);
    }

    /// Elements from oldest to newest.
    pub fn elements(&self) -> Vec<T> {
        self.items.iter().cloned().collect()
    }

    pub fn last(&self) -> Option<&T> {
        self.items.back()
    }

    /// The elements from the first that passes `keep` onwards, oldest first. `keep` must hold for
    /// every element after the first that passes it (a time cutoff, say), so the start is found
    /// by binary search.
    pub fn since(&self, keep: impl Fn(&T) -> bool) -> Vec<T> {
        self.items.range(self.items.partition_point(|e| !keep(e))..).cloned().collect()
    }
}

/// The metrics Loop keeps a timeline for.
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
    /// Watts of processor energy of every app macOS lets Loop measure, together: the app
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
    /// A reading per metric; one not available during the minute is NaN.
    slots: [f32; MinuteRecord::FIELD_COUNT],
}

impl MinuteRecord {
    pub const FIELD_COUNT: usize = MetricKey::ALL.len();
    pub const BYTE_SIZE: usize = Self::byte_size(Self::FIELD_COUNT);

    pub const fn byte_size(field_count: usize) -> usize {
        8 + field_count * 4
    }

    /// Readings beyond `values.len()` are recorded as missing.
    pub fn new(timestamp: f64, values: &[f32]) -> MinuteRecord {
        let mut slots = [f32::NAN; Self::FIELD_COUNT];
        for (slot, v) in slots.iter_mut().zip(values) {
            *slot = *v;
        }
        MinuteRecord { timestamp, slots }
    }

    /// The minute's average, or NaN when that reading was not available during the minute.
    pub fn value(&self, key: MetricKey) -> f64 {
        self.slots.get(key.index()).copied().map_or(f64::NAN, f64::from)
    }

    pub fn encoded(&self) -> Vec<u8> {
        let mut data = self.timestamp.to_bits().to_le_bytes().to_vec();
        data.extend(self.slots.iter().flat_map(|v| v.to_bits().to_le_bytes()));
        data
    }

    /// Decodes records written with `stored_fields` readings each. A file from a build that
    /// tracked fewer metrics reads back with the newer ones missing; extra ones are ignored.
    pub fn decode(data: &[u8], stored_fields: usize) -> Vec<MinuteRecord> {
        if stored_fields == 0 {
            return Vec::new();
        }
        data.chunks_exact(Self::byte_size(stored_fields))
            .filter_map(|chunk| {
                let (time, fields) = chunk.split_first_chunk::<8>()?;
                let timestamp = f64::from_bits(u64::from_le_bytes(*time));
                let values: Vec<f32> = fields.as_chunks::<4>().0.iter().map(|b| f32::from_bits(u32::from_le_bytes(*b))).collect();
                (timestamp.is_finite() && timestamp > 0.0).then(|| MinuteRecord::new(timestamp, &values))
            })
            .collect()
    }
}

/// Missing readings compare equal to each other, unlike NaN itself.
impl PartialEq for MinuteRecord {
    fn eq(&self, other: &Self) -> bool {
        self.timestamp.to_bits() == other.timestamp.to_bits()
            && self.slots.iter().zip(&other.slots).all(|(a, b)| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()))
    }
}

pub const MAGIC: &[u8] = b"LOOP_H2\n";
/// The magic Velm, this app's earlier name, wrote: files carried over from it still load.
const OLD_MAGIC: &[u8] = b"VELM_H2\n";
pub const HEADER_SIZE: usize = 16;

pub fn header(field_count: usize) -> Vec<u8> {
    let mut d = MAGIC.to_vec();
    d.extend_from_slice(&u32::try_from(field_count).unwrap_or_default().to_le_bytes());
    d.extend_from_slice(&[0; 4]);
    d
}

/// Reads a history file: the records, and whether the file is current (whole, and with as many
/// readings a record as this build keeps). None when it is not one.
pub fn parse(data: &[u8]) -> Option<(Vec<MinuteRecord>, bool)> {
    let body = data.strip_prefix(MAGIC).or_else(|| data.strip_prefix(OLD_MAGIC))?;
    let stored = usize::try_from(u32::from_le_bytes(body.get(..4)?.try_into().ok()?)).ok().filter(|n| (1..=4096).contains(n))?;
    let records = data.get(HEADER_SIZE..)?;
    // A file that ends part-way through a record (a full disk, a power cut) is not current:
    // it is rewritten whole, so nothing is ever appended after the stray bytes.
    let whole = records.len().is_multiple_of(MinuteRecord::byte_size(stored));
    Some((MinuteRecord::decode(records, stored), stored == MinuteRecord::FIELD_COUNT && whole))
}

/// One minute being averaged: its start, and each metric's sum and how many samples reported
/// it. Some, like power, come and go.
struct Bucket {
    start: f64,
    sums: [(f64, u32); MinuteRecord::FIELD_COUNT],
}

struct Inner {
    records: Arc<Vec<MinuteRecord>>,
    bucket: Option<Bucket>,
    retention: f64,
}

impl Inner {
    fn lock(mutex: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps only the records no older than `cutoff`.
    fn retain_since(&mut self, cutoff: f64) {
        Arc::make_mut(&mut self.records).retain(|r| r.timestamp >= cutoff);
    }
}

pub(crate) fn seconds(days: i64) -> f64 {
    days.max(1) as f64 * 86400.0
}

/// Averages live samples into one record per minute and persists them.
///
/// The file is a 16-byte header (`LOOP_H2\n`, then how many readings each record holds) followed
/// by fixed-size records. Only one process writes it: a second copy of Loop reads the history
/// but leaves the file alone.
pub struct HistoryStore {
    inner: Mutex<Inner>,
    file: Option<PathBuf>,
    /// Held while this copy of Loop owns the file.
    lock: Option<sys::FileLock>,
}

impl HistoryStore {
    /// `read_only` opens the history without ever writing to it, whoever else has it open.
    pub fn new(file: Option<PathBuf>, retention_days: i64, read_only: bool) -> HistoryStore {
        let lock = file.as_ref().filter(|_| !read_only).and_then(|f| sys::FileLock::take(f));
        let store = HistoryStore {
            inner: Mutex::new(Inner { records: Arc::new(Vec::new()), bucket: None, retention: seconds(retention_days) }),
            file,
            lock,
        };
        store.load();
        store
    }

    pub fn default_path() -> PathBuf {
        let dir = PathBuf::from(sys::home_dir()).join("Library/Application Support/Loop");
        std::fs::create_dir_all(&dir).ok();
        dir.join("history.loop")
    }

    /// False when another copy of Loop already owns the file, or there is no file.
    pub fn is_writable(&self) -> bool {
        self.lock.is_some()
    }

    /// Changes how long history is kept, at once. A shorter period drops the older records now.
    pub fn set_retention(&self, days: i64) {
        let mut inner = Inner::lock(&self.inner);
        inner.retention = seconds(days);
        let cutoff = sys::now() - inner.retention;
        if inner.records.first().is_some_and(|r| r.timestamp < cutoff) {
            inner.retain_since(cutoff);
            self.rewrite(&inner.records);
        }
    }

    /// Deletes every saved minute, here and on disk.
    pub fn clear(&self) {
        let mut inner = Inner::lock(&self.inner);
        Arc::make_mut(&mut inner.records).clear();
        self.rewrite(&inner.records);
    }

    fn load(&self) {
        let Some(file) = &self.file else { return };
        let Ok(data) = std::fs::read(file) else { return };
        let Some((parsed, current)) = parse(&data) else {
            // Not a history of ours: kept aside, so the next minute starts a file that can be
            // read instead of being appended to one that can't.
            if self.lock.is_some() && !data.is_empty() {
                let mut aside = file.as_os_str().to_owned();
                aside.push(".corrupt");
                let _ = std::fs::rename(file, aside);
            }
            return;
        };
        let mut inner = Inner::lock(&self.inner);
        let cutoff = sys::now() - inner.retention;
        let mut records: Vec<MinuteRecord> = parsed.iter().filter(|r| r.timestamp >= cutoff).copied().collect();
        records.sort_by(|a, b| a.timestamp.total_cmp(&b.timestamp));
        // Rewrite when old records were dropped, so the file never grows without bound, and when
        // the file is not current, so appending to it stays valid.
        let rewrite = records.len() < parsed.len() || !current;
        inner.records = Arc::new(records);
        if rewrite {
            self.rewrite(&inner.records);
        }
    }

    fn rewrite(&self, records: &[MinuteRecord]) {
        let (Some(_), Some(file)) = (&self.lock, &self.file) else { return };
        let mut data = header(MinuteRecord::FIELD_COUNT);
        data.extend(records.iter().flat_map(MinuteRecord::encoded));
        sys::write_atomic(file, &data);
    }

    /// Feeds one live sample. Returns the minute record it completed, if any.
    pub fn add(&self, date: Date, values: &HashMap<MetricKey, f64>) -> Option<MinuteRecord> {
        let mut inner = Inner::lock(&self.inner);
        let minute = (date / 60.0).floor() * 60.0;
        // A clock set back must not put an older minute after a newer one: the records are
        // searched in time order.
        if inner.records.last().is_some_and(|l| minute <= l.timestamp) {
            return None;
        }
        // Nor may it start a bucket before the one still open, which would be flushed after it.
        if inner.bucket.as_ref().is_some_and(|b| minute < b.start) {
            return None;
        }
        let finished = if inner.bucket.as_ref().is_some_and(|b| b.start != minute) { self.flush_locked(&mut inner) } else { None };
        let bucket = inner.bucket.get_or_insert(Bucket { start: minute, sums: [(0.0, 0); MinuteRecord::FIELD_COUNT] });
        for (key, (sum, count)) in MetricKey::ALL.iter().zip(&mut bucket.sums) {
            if let Some(&v) = values.get(key).filter(|v| v.is_finite()) {
                *sum += v;
                *count += 1;
            }
        }
        finished
    }

    fn flush_locked(&self, inner: &mut Inner) -> Option<MinuteRecord> {
        let bucket = inner.bucket.take()?;
        // A reading nobody reported is recorded as missing, never as a zero that would draw a dip.
        let values = bucket.sums.map(|(sum, count)| if count > 0 { (sum / f64::from(count)) as f32 } else { f32::NAN });
        let record = MinuteRecord::new(bucket.start, &values);
        Arc::make_mut(&mut inner.records).push(record);

        let cutoff = record.timestamp - inner.retention;
        if inner.records.first().is_some_and(|f| f.timestamp < cutoff - 86400.0) {
            inner.retain_since(cutoff);
            self.rewrite(&inner.records);
        } else if let (Some(_), Some(file)) = (&self.lock, &self.file) {
            let appended = (|| -> Option<()> {
                let mut f = std::fs::OpenOptions::new().write(true).open(file).ok()?;
                let end = usize::try_from(f.seek(SeekFrom::End(0)).ok()?).ok()?;
                end.checked_sub(HEADER_SIZE).filter(|n| n.is_multiple_of(MinuteRecord::BYTE_SIZE))?;
                f.write_all(&record.encoded()).ok()
            })();
            if appended.is_none() {
                self.rewrite(&inner.records);
            }
        }
        Some(record)
    }

    pub fn flush(&self) {
        self.flush_locked(&mut Inner::lock(&self.inner));
    }

    /// Every record kept, oldest first. Taking it is free: the vector is shared, and copied once
    /// the next time a minute is added while the caller still holds it.
    pub fn snapshot(&self) -> Arc<Vec<MinuteRecord>> {
        Inner::lock(&self.inner).records.clone()
    }
}

/// The index of the first record at or after `timestamp`, by binary search: records are in
/// time order, so a window never needs a pass over the whole history.
pub fn first_index(records: &[MinuteRecord], timestamp: f64) -> usize {
    records.partition_point(|r| r.timestamp < timestamp)
}

/// Which minute of a stretch a thinned point keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Highest,
    Lowest,
}

/// One metric over a time window, thinned to about `max_points`. Each point is the `keep`
/// minute in its stretch of time, at the moment it happened, so a spike is never averaged away
/// and the tallest point is always the window's peak.
pub fn series(records: &[MinuteRecord], key: MetricKey, since: Date, max_points: usize, keep: Keep) -> Vec<TimedValue> {
    let Some(newest) = records.last() else { return Vec::new() };
    let span = (newest.timestamp - since).max(60.0);
    // Whole minutes, anchored to the clock, so a point does not change as the window slides.
    let step = ((span / max_points.max(1) as f64 / 60.0).ceil() * 60.0).max(60.0);
    let mut result: Vec<TimedValue> = Vec::new();
    let mut bucket = f64::NEG_INFINITY;
    for r in records.iter().skip(first_index(records, since)) {
        let value = r.value(key);
        // Minutes with no reading leave a gap in the line rather than a point.
        if !value.is_finite() {
            continue;
        }
        let current = (r.timestamp / step).floor();
        let point = TimedValue { date: r.timestamp + 30.0, value };
        match result.last_mut() {
            Some(best) if current == bucket => {
                if (keep == Keep::Lowest && value < best.value) || (keep == Keep::Highest && value > best.value) {
                    *best = point;
                }
            }
            _ => result.push(point),
        }
        bucket = current;
    }
    result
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

#[cfg(test)]
mod order_tests {
    use super::*;

    #[test]
    fn a_clock_set_back_inside_the_open_minute_adds_nothing() {
        let store = HistoryStore::new(None, 1, false);
        let values = HashMap::new();
        assert!(store.add(600.0, &values).is_none());
        assert!(store.add(480.0, &values).is_none());
        let done = store.add(660.0, &values).unwrap();
        assert_eq!(done.timestamp, 600.0);
        assert!(store.add(540.0, &values).is_none());
        assert_eq!(store.snapshot().len(), 1);
    }
}

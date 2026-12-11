//! The energy each app used over the last seven days, added up exactly.
//!
//! Every process's `ri_billed_energy` counter (nanojoules, from `proc_pid_rusage`) only grows, so
//! each reading of the process list yields a whole number of nanojoules per app: the change in the
//! counters since the reading before (`AppGroup::energy_nj`). This store adds those integers up,
//! in chunks of ten minutes, and nothing is averaged, multiplied by a time or left out: the week's
//! figure for an app is the sum of what the kernel billed its processes between our readings.
//! (App history, `apphistory`, keeps the busiest six apps a minute as watts, which is the wrong
//! thing to add up.)
//!
//! What is not counted: processes of other users (system daemons), which macOS won't share
//! accounting for; a process that exits between two readings, which loses that last stretch's
//! energy; and time Palm wasn't running. A reading's whole change goes to the chunk its time falls
//! in, so up to one reading interval of energy can land in the chunk before or after its true one.
//!
//! The file, `apps-energy.txt`, is text and append-only. A header `palm-energy 1`, then for each
//! chunk written: `n <index>\t<id>\t<name>` lines (when an index is first used, or its app's name
//! changes; an index can be bound again later in the file), a `c <start> <covered seconds>` line,
//! and `<index> <nanojoules>` lines. A chunk flushed part way (at quit) and carried on later is
//! written as two chunks with one start, which loading adds together. A line that doesn't end in a
//! newline (the write was cut short) is ignored, and the file is written whole again before any
//! more is added. A file with another header is ignored and replaced.
//!
//! One copy of Palm writes (the one holding the lock); another keeps its own readings in memory
//! and looks at the file at most every 30 s, dropping its own chunks once the file has them.

use crate::models::AppGroup;
use crate::sys::{self, Date, DISTANT_PAST};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Seconds in one chunk.
pub const CHUNK: f64 = 600.0;
/// How far back `week` counts.
pub const WINDOW: f64 = 7.0 * 86400.0;
const HEADER: &str = "palm-energy 1";
/// The headers Loop and Velm, this app's earlier names, wrote: files carried over from them still load.
const OLD_HEADERS: [&str; 2] = ["loop-energy 1", "velm-energy 1"];
/// A chunk this much older than the window's edge is dropped from the file.
const KEEP_EXTRA: f64 = 86400.0;

/// One app's energy over the week.
#[derive(Clone, Debug, PartialEq)]
pub struct AppEnergy {
    pub id: String,
    pub name: String,
    pub nanojoules: u64,
}

/// Every app's energy over the last seven days.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WeekEnergy {
    /// Most energy first, then by name.
    pub apps: Vec<AppEnergy>,
    pub total_nj: u64,
    /// The start of the oldest chunk counted, or now when none is.
    pub since: Date,
    /// Seconds between readings that were counted: how long the week was measured for.
    pub covered: f64,
}

/// Nanojoules in a joule.
pub const NJ_PER_J: f64 = 1e9;

#[derive(Clone, Debug, Default, PartialEq)]
struct Chunk {
    start: i64,
    covered: f64,
    /// (app index, nanojoules), by index.
    energy: Vec<(u32, u64)>,
}

impl Chunk {
    fn merge(&mut self, other: &Chunk) {
        self.covered += other.covered;
        let mut by: HashMap<u32, u64> = self.energy.iter().copied().collect();
        for &(i, nj) in &other.energy {
            let e = by.entry(i).or_insert(0);
            *e = e.saturating_add(nj);
        }
        self.energy = sorted(by);
    }
}

fn sorted(map: HashMap<u32, u64>) -> Vec<(u32, u64)> {
    let mut v: Vec<(u32, u64)> = map.into_iter().collect();
    v.sort_unstable();
    v
}

/// The chunk being filled.
struct Open {
    start: i64,
    covered: f64,
    energy: HashMap<u32, u64>,
    /// What is not in the file yet.
    pending: HashMap<u32, u64>,
    pending_covered: f64,
}

impl Open {
    fn new(start: i64) -> Open {
        Open { start, covered: 0.0, energy: HashMap::new(), pending: HashMap::new(), pending_covered: 0.0 }
    }
    fn is_empty(&self) -> bool {
        self.covered == 0.0 && self.energy.is_empty()
    }
}

/// Closed chunks' sums over the window, worked out once.
struct Cache {
    built_for: Date,
    oldest: Option<i64>,
    sums: HashMap<u32, u64>,
    covered: f64,
}

struct Inner {
    names: Vec<(String, String)>,
    index_by_id: HashMap<String, u32>,
    /// The name each index has in the file, once it has been written there.
    names_written: Vec<Option<String>>,
    /// Chunks read from the file, or (for the copy that writes) closed here and written.
    closed: Vec<Chunk>,
    /// A copy that doesn't write keeps its own closed chunks here.
    local: Vec<Chunk>,
    open: Option<Open>,
    last_read: Date,
    /// The file must be written whole before anything is appended: it is new, has another
    /// header, ended in half a line, or an append failed.
    needs_rewrite: bool,
    /// The file exists but could not be read. Nothing is written over it until a read succeeds.
    read_failed: bool,
    file_size: i64,
    last_checked: Date,
    cache: Option<Cache>,
}

/// What one write puts in the file.
enum Job {
    /// The file whole.
    Whole(String),
    /// Lines added at its end.
    Append(String),
}

pub struct AppEnergyStore {
    inner: Mutex<Inner>,
    /// Held while the file is written, so two writes never interleave. Taken before `inner` is
    /// let go, so the file is not touched while `inner` is held and a reader never waits on it.
    io: Mutex<()>,
    path: Option<PathBuf>,
    pub is_writable: bool,
    _lock: Option<sys::FileLock>,
}

fn clean(text: &str) -> String {
    text.replace(['\t', '\n', '\r'], " ")
}

/// The chunk a time falls in.
fn chunk_start(date: Date) -> i64 {
    ((date / CHUNK).floor() * CHUNK) as i64
}

impl Inner {
    fn index_of(&mut self, id: &str, name: &str) -> u32 {
        if let Some(&i) = self.index_by_id.get(id) {
            let n = &mut self.names[i as usize].1;
            if n != name {
                *n = name.to_string();
            }
            return i;
        }
        let i = self.names.len() as u32;
        self.names.push((id.to_string(), name.to_string()));
        self.names_written.push(None);
        self.index_by_id.insert(id.to_string(), i);
        i
    }

    /// Adds a chunk (from the file, or closed here) in order, merging one with the same start;
    /// false when it is older than the newest and so dropped.
    fn push_chunk(list: &mut Vec<Chunk>, chunk: Chunk) -> bool {
        match list.last_mut() {
            Some(last) if last.start == chunk.start => last.merge(&chunk),
            Some(last) if last.start > chunk.start => return false,
            _ => list.push(chunk),
        }
        true
    }

    fn newest_closed(&self) -> Option<i64> {
        [self.closed.last(), self.local.last()].into_iter().flatten().map(|c| c.start).max()
    }

    /// Reads the file's chunks into `closed`, replacing what was there. Returns whether the
    /// file ended in a whole line and had our header.
    fn load(&mut self, path: &Path) -> bool {
        self.closed.clear();
        self.cache = None;
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.read_failed = e.kind() != std::io::ErrorKind::NotFound;
                return false;
            }
        };
        self.read_failed = false;
        self.file_size = bytes.len() as i64;
        let text = String::from_utf8_lossy(&bytes);
        let complete = text.ends_with('\n');
        let mut lines = text.split('\n');
        if !lines.next().is_some_and(|first| first == HEADER || OLD_HEADERS.contains(&first)) {
            return false;
        }
        // Only lines that ended in a newline: the last piece of a text that doesn't is cut short.
        let mut lines: Vec<&str> = lines.collect();
        lines.pop();
        let mut bound: HashMap<u32, u32> = HashMap::new();
        let mut current: Option<Chunk> = None;
        let mut skipping = false;
        let mut totals: Vec<Chunk> = Vec::new();
        let finish = |c: Option<Chunk>, list: &mut Vec<Chunk>| {
            if let Some(c) = c {
                Inner::push_chunk(list, c);
            }
        };
        for line in lines {
            if let Some(rest) = line.strip_prefix("n ") {
                let mut parts = rest.splitn(3, '\t');
                let (Some(file_index), Some(id), Some(name)) = (parts.next().and_then(|i| i.parse::<u32>().ok()), parts.next(), parts.next()) else { continue };
                let internal = self.index_of(id, name);
                bound.insert(file_index, internal);
            } else if let Some(rest) = line.strip_prefix("c ") {
                finish(current.take(), &mut totals);
                let mut parts = rest.split(' ');
                let start = parts.next().and_then(|s| s.parse::<i64>().ok());
                let covered = parts.next().and_then(|s| s.parse::<f64>().ok()).filter(|c| c.is_finite() && *c >= 0.0);
                match (start, covered) {
                    (Some(start), Some(covered)) if totals.last().is_none_or(|l| l.start <= start) => {
                        skipping = false;
                        current = Some(Chunk { start, covered, energy: Vec::new() });
                    }
                    _ => skipping = true,
                }
            } else if !skipping && let Some(chunk) = current.as_mut() {
                let mut parts = line.split(' ');
                let (Some(i), Some(nj)) = (parts.next().and_then(|i| i.parse::<u32>().ok()), parts.next().and_then(|n| n.parse::<u64>().ok())) else { continue };
                if let Some(&internal) = bound.get(&i) {
                    chunk.energy.push((internal, nj));
                }
            }
        }
        finish(current.take(), &mut totals);
        for c in &mut totals {
            c.energy = sorted(c.energy.iter().fold(HashMap::new(), |mut m: HashMap<u32, u64>, &(i, nj)| {
                let e = m.entry(i).or_insert(0);
                *e = e.saturating_add(nj);
                m
            }));
        }
        self.closed = totals;
        complete
    }

    fn invalidate(&mut self) {
        self.cache = None;
    }

    fn chunk_text(&mut self, start: i64, covered: f64, energy: &[(u32, u64)]) -> String {
        let mut out = String::new();
        for &(i, _) in energy {
            let (id, name) = &self.names[i as usize];
            if self.names_written[i as usize].as_deref() != Some(name.as_str()) {
                out.push_str(&format!("n {i}\t{id}\t{name}\n"));
                self.names_written[i as usize] = Some(name.clone());
            }
        }
        out.push_str(&format!("c {start} {covered}\n"));
        for &(i, nj) in energy {
            out.push_str(&format!("{i} {nj}\n"));
        }
        out
    }

    /// The whole file: names, every closed chunk, and what the open chunk holds so far.
    fn whole_text(&mut self) -> String {
        self.names_written.iter_mut().for_each(|n| *n = None);
        let mut out = format!("{HEADER}\n");
        let mut used: Vec<u32> = self.closed.iter().flat_map(|c| c.energy.iter().map(|e| e.0)).collect();
        if let Some(o) = &self.open {
            used.extend(o.energy.keys());
        }
        used.sort_unstable();
        used.dedup();
        for i in used {
            let (id, name) = &self.names[i as usize];
            out.push_str(&format!("n {i}\t{id}\t{name}\n"));
            self.names_written[i as usize] = Some(name.clone());
        }
        for c in &self.closed {
            out.push_str(&format!("c {} {}\n", c.start, c.covered));
            for &(i, nj) in &c.energy {
                out.push_str(&format!("{i} {nj}\n"));
            }
        }
        if let Some(o) = &mut self.open
            && !o.is_empty()
        {
            out.push_str(&format!("c {} {}\n", o.start, o.covered));
            for (i, nj) in sorted(o.energy.clone()) {
                out.push_str(&format!("{i} {nj}\n"));
            }
            o.pending.clear();
            o.pending_covered = 0.0;
        }
        out
    }

    /// Drops chunks that began before `from`, and renumbers the names to those still used.
    fn compact(&mut self, from: f64) {
        self.closed.retain(|c| c.start as f64 >= from);
        self.local.retain(|c| c.start as f64 >= from);
        let mut used: Vec<u32> = self.closed.iter().chain(&self.local).flat_map(|c| c.energy.iter().map(|e| e.0)).collect();
        if let Some(o) = &self.open {
            used.extend(o.energy.keys());
        }
        used.sort_unstable();
        used.dedup();
        let map: HashMap<u32, u32> = used.iter().enumerate().map(|(n, &old)| (old, n as u32)).collect();
        let names: Vec<(String, String)> = used.iter().map(|&i| self.names[i as usize].clone()).collect();
        for c in self.closed.iter_mut().chain(self.local.iter_mut()) {
            for e in &mut c.energy {
                e.0 = map[&e.0];
            }
        }
        if let Some(o) = &mut self.open {
            let remap = |m: &HashMap<u32, u64>| -> HashMap<u32, u64> { m.iter().filter_map(|(i, nj)| map.get(i).map(|n| (*n, *nj))).collect() };
            o.energy = remap(&o.energy);
            o.pending = remap(&o.pending);
        }
        self.index_by_id = names.iter().enumerate().map(|(i, (id, _))| (id.clone(), i as u32)).collect();
        self.names_written = vec![None; names.len()];
        self.names = names;
        self.invalidate();
    }
}

impl AppEnergyStore {
    /// The store in `directory` (`apps-energy.txt`), or in memory alone when it has none. A copy
    /// that is `read_only`, or can't take the lock, never writes.
    pub fn new(directory: Option<PathBuf>, read_only: bool) -> AppEnergyStore {
        Self::new_at(directory, read_only, sys::now())
    }

    /// As `new`, taking `now` as the time to prune old chunks against.
    pub fn new_at(directory: Option<PathBuf>, read_only: bool, now: Date) -> AppEnergyStore {
        let path = directory.map(|d| d.join("apps-energy.txt"));
        let lock = path.as_ref().filter(|_| !read_only).and_then(|p| sys::FileLock::take(p));
        let store = AppEnergyStore {
            inner: Mutex::new(Inner {
                names: Vec::new(),
                index_by_id: HashMap::new(),
                names_written: Vec::new(),
                closed: Vec::new(),
                local: Vec::new(),
                open: None,
                last_read: DISTANT_PAST,
                needs_rewrite: false,
                read_failed: false,
                file_size: -1,
                last_checked: DISTANT_PAST,
                cache: None,
            }),
            io: Mutex::new(()),
            path,
            is_writable: lock.is_some(),
            _lock: lock,
        };
        {
            let mut inner = crate::sys::lock(&store.inner);
            if let Some(p) = &store.path {
                let complete = inner.load(p);
                inner.needs_rewrite = !complete || inner.file_size <= 0;
            }
            store.prune_if_old(&mut inner, now);
            store.write(inner, None);
        }
        store
    }

    fn prune_if_old(&self, inner: &mut Inner, now: Date) {
        let oldest = inner.closed.first().map(|c| c.start as f64);
        if oldest.is_some_and(|o| o < now - WINDOW - CHUNK - KEEP_EXTRA) {
            inner.compact(now - WINDOW - CHUNK);
            if self.is_writable {
                inner.needs_rewrite = true;
            }
        }
    }

    /// What the file lacks: all of it when it must be written whole, else the open chunk's new
    /// lines. Nothing for a copy that doesn't write, or while the file can't be read.
    fn prepare(&self, inner: &mut Inner) -> Option<Job> {
        if !self.is_writable || self.path.is_none() || inner.read_failed {
            return None;
        }
        if inner.needs_rewrite {
            return Some(Job::Whole(inner.whole_text()));
        }
        let open = inner.open.as_mut()?;
        if open.pending.is_empty() && open.pending_covered == 0.0 {
            return None;
        }
        let (start, covered) = (open.start, open.pending_covered);
        let energy = sorted(std::mem::take(&mut open.pending));
        open.pending_covered = 0.0;
        Some(Job::Append(inner.chunk_text(start, covered, &energy)))
    }

    /// Writes what the file lacks, without holding `inner` while the disk works. `early` is a job
    /// made before the chunk it covers was closed; a file that has since come to need writing
    /// whole is written whole instead.
    fn write(&self, mut inner: MutexGuard<'_, Inner>, early: Option<Job>) {
        let job = if early.is_none() || inner.needs_rewrite { self.prepare(&mut inner) } else { early };
        let (Some(job), Some(path)) = (job, &self.path) else { return };
        let turn = sys::lock(&self.io);
        drop(inner);
        let ok = match &job {
            Job::Whole(text) => sys::write_atomic(path, text.as_bytes()),
            Job::Append(text) => std::fs::OpenOptions::new().append(true).open(path).and_then(|mut f| f.write_all(text.as_bytes())).is_ok(),
        };
        drop(turn);
        let mut inner = crate::sys::lock(&self.inner);
        match (job, ok) {
            (Job::Whole(text), true) => {
                inner.needs_rewrite = false;
                inner.file_size = text.len() as i64;
            }
            (Job::Append(text), true) => inner.file_size += text.len() as i64,
            // The whole file is written next time, with what was lost to this write in it.
            (Job::Whole(_), false) => inner.needs_rewrite = true,
            (Job::Append(_), false) => {
                inner.needs_rewrite = true;
                if let Some(o) = inner.open.as_mut() {
                    o.pending.clear();
                }
            }
        }
    }

    /// Closes the open chunk: it joins the closed ones. What it had not yet put in the file is
    /// returned for `write`.
    fn close_open(&self, inner: &mut Inner, now: Date) -> Option<Job> {
        let job = self.prepare(inner);
        let open = inner.open.take()?;
        if !open.is_empty() {
            let chunk = Chunk { start: open.start, covered: open.covered, energy: sorted(open.energy) };
            let list = if self.is_writable { &mut inner.closed } else { &mut inner.local };
            Inner::push_chunk(list, chunk);
        }
        inner.invalidate();
        self.prune_if_old(inner, now);
        job
    }

    /// Feeds one reading of the process list: `interval` seconds since the one before it, taken
    /// at `read_at`. A reading no newer than the last (a snapshot carried between readings, or a
    /// clock set back) is ignored.
    pub fn add(&self, read_at: Date, interval: f64, apps: &[AppGroup]) {
        self.add_amounts(read_at, interval, apps.iter().filter(|a| a.energy_nj > 0).map(|a| (a.id.as_str(), a.name.as_str(), a.energy_nj)));
    }

    /// As `add`, from (id, name, nanojoules).
    pub fn add_amounts<'a>(&self, read_at: Date, interval: f64, apps: impl Iterator<Item = (&'a str, &'a str, u64)>) {
        let mut inner = crate::sys::lock(&self.inner);
        if read_at <= inner.last_read || !read_at.is_finite() {
            return;
        }
        let start = chunk_start(read_at);
        // A clock set back past the newest chunk saved must not put an older one after it.
        if inner.newest_closed().is_some_and(|n| start < n) || inner.open.as_ref().is_some_and(|o| start < o.start) {
            return;
        }
        inner.last_read = read_at;
        let closed = inner.open.as_ref().is_some_and(|o| o.start != start);
        let early = if closed { self.close_open(&mut inner, read_at) } else { None };
        let mut amounts: Vec<(u32, u64)> = Vec::new();
        for (id, name, nj) in apps {
            if nj == 0 {
                continue;
            }
            let (id, name) = (clean(id), clean(name));
            let i = inner.index_of(&id, &name);
            amounts.push((i, nj));
        }
        let open = inner.open.get_or_insert_with(|| Open::new(start));
        let interval = if interval.is_finite() { interval.max(0.0) } else { 0.0 };
        open.covered += interval;
        open.pending_covered += interval;
        for (i, nj) in amounts {
            let e = open.energy.entry(i).or_insert(0);
            *e = e.saturating_add(nj);
            let p = open.pending.entry(i).or_insert(0);
            *p = p.saturating_add(nj);
        }
        if closed {
            self.write(inner, early);
        }
    }

    /// Looks at the file again, for a copy that doesn't write: at most every 30 s, when it grew
    /// or was rewritten.
    fn refresh(&self, inner: &mut Inner, now: Date) {
        let Some(path) = &self.path else { return };
        if self.is_writable || !crate::time::due(now, inner.last_checked, 30.0) {
            return;
        }
        inner.last_checked = now;
        let size = std::fs::metadata(path).map_or(-1, |m| m.len() as i64);
        if size == inner.file_size {
            return;
        }
        inner.load(path);
        // The copy that writes has recorded the stretches this copy kept to itself.
        if let Some(newest) = inner.closed.last().map(|c| c.start) {
            inner.local.retain(|c| c.start > newest);
            if let Some(o) = inner.open.as_mut()
                && o.start <= newest
            {
                o.energy.clear();
                o.covered = 0.0;
            }
        }
        inner.invalidate();
    }

    /// The last seven days up to `now`: the chunks that began at or after `now - 7 days`, and the
    /// one being filled.
    pub fn week(&self, now: Date) -> WeekEnergy {
        let mut inner = crate::sys::lock(&self.inner);
        self.refresh(&mut inner, now);
        let edge = now - WINDOW;
        let stale = inner.cache.as_ref().is_none_or(|c| now < c.built_for || c.oldest.is_some_and(|o| (o as f64) < edge));
        if stale {
            inner.cache = Some(Self::build_cache(&inner, now));
        }
        let Some(cache) = inner.cache.as_ref() else { return WeekEnergy::default() };
        let mut sums = cache.sums.clone();
        let (mut covered, mut oldest) = (cache.covered, cache.oldest);
        if let Some(o) = &inner.open {
            covered += o.covered;
            oldest = Some(oldest.map_or(o.start, |c| c.min(o.start)));
            add_energy(&mut sums, o.energy.iter().map(|(&i, &nj)| (i, nj)));
        }
        let mut apps: Vec<AppEnergy> = sums
            .into_iter()
            .filter(|&(_, nj)| nj > 0)
            .map(|(i, nj)| {
                let (id, name) = &inner.names[i as usize];
                AppEnergy { id: id.clone(), name: name.clone(), nanojoules: nj }
            })
            .collect();
        apps.sort_by(|a, b| b.nanojoules.cmp(&a.nanojoules).then_with(|| a.name.cmp(&b.name)).then_with(|| a.id.cmp(&b.id)));
        let total_nj = apps.iter().fold(0u64, |t, a| t.saturating_add(a.nanojoules));
        WeekEnergy { apps, total_nj, since: oldest.map_or(now, |o| o as f64), covered }
    }

    /// The sums of every closed chunk that began inside the week ending at `now`.
    fn build_cache(inner: &Inner, now: Date) -> Cache {
        let edge = now - WINDOW;
        let mut sums: HashMap<u32, u64> = HashMap::new();
        let (mut covered, mut oldest) = (0.0, None);
        for c in inner.closed.iter().chain(&inner.local).filter(|c| c.start as f64 >= edge) {
            oldest = Some(oldest.map_or(c.start, |o: i64| o.min(c.start)));
            covered += c.covered;
            add_energy(&mut sums, c.energy.iter().copied());
        }
        Cache { built_for: now, oldest, sums, covered }
    }

    /// Writes what the file lacks (the open chunk so far), keeping the chunk open.
    pub fn flush(&self) {
        self.write(crate::sys::lock(&self.inner), None);
    }

    /// Forgets everything, here and in the file.
    pub fn clear(&self) {
        let mut inner = crate::sys::lock(&self.inner);
        inner.closed.clear();
        inner.local.clear();
        inner.open = None;
        inner.names.clear();
        inner.names_written.clear();
        inner.index_by_id.clear();
        inner.invalidate();
        // Clearing is asked for: a file that couldn't be read is replaced too.
        inner.read_failed = false;
        if self.is_writable {
            inner.needs_rewrite = true;
            self.write(inner, None);
        }
    }
}

/// Adds each app's nanojoules into `sums`, never past the largest count.
fn add_energy(sums: &mut HashMap<u32, u64>, energy: impl Iterator<Item = (u32, u64)>) {
    for (i, nj) in energy {
        let e = sums.entry(i).or_insert(0);
        *e = e.saturating_add(nj);
    }
}

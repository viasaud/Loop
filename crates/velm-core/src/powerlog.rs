//! Reads macOS's power log store (`/var/log/powermanagement`, one file a day, readable by
//! everyone) without `pmset`, and remembers what each finished day held.
//!
//! `pmset -g log` spends seconds of processor time printing hundreds of thousands of assertion
//! lines. The store underneath is the old Apple System Log format, which has not changed since
//! it was retired: fixed records that point at their strings. Velm walks the records, looks only
//! at each one's domain, and decodes the few that are sleeps, wakes or wake requests.

use crate::sleep::{Parser, PowerEvent, WakeRequest};
use crate::sys::{Date, DISTANT_PAST};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const DIRECTORY: &str = "/private/var/log/powermanagement";
pub const DOMAINS: &[&str] = &["Sleep", "Wake", "DarkWake", "ClientWakeRequests"];

/// What one day's file held, and how big it was when it was read.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub size: i64,
    pub modified: f64,
    pub events: Vec<PowerEvent>,
    /// The wake request still waiting when the file ended, for the first wake of the next.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailing: Option<WakeRequest>,
}

#[derive(Serialize, Deserialize)]
struct CacheFile {
    version: i64,
    files: HashMap<String, Entry>,
}

struct State {
    entries: HashMap<String, Entry>,
    loaded_cache: bool,
}

pub struct PowerLogStore {
    state: Mutex<State>,
    cache: Option<PathBuf>,
}

pub fn shared() -> &'static PowerLogStore {
    static S: OnceLock<PowerLogStore> = OnceLock::new();
    S.get_or_init(|| PowerLogStore::new(crate::apphistory::default_directory().map(|d| d.join("power-log.json"))))
}

impl PowerLogStore {
    #[must_use]
    pub fn new(cache: Option<PathBuf>) -> PowerLogStore {
        PowerLogStore { state: Mutex::new(State { entries: HashMap::new(), loaded_cache: false }), cache }
    }

    /// Sleeps and wakes at or after `since`, oldest first. None when the store can't be read.
    pub fn events(&self, since: Date, directory: &str) -> Option<Vec<PowerEvent>> {
        let mut st = self.state.lock().unwrap();
        if !st.loaded_cache {
            st.loaded_cache = true;
            if let Some(c) = &self.cache
                && let Ok(data) = std::fs::read(c)
                && let Ok(file) = serde_json::from_slice::<CacheFile>(&data)
                && file.version == 1
            {
                st.entries = file.files;
            }
        }
        let names: Vec<String> =
            std::fs::read_dir(directory).ok()?.filter_map(std::result::Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        // Files are named for their day ("2026.11.30.asl"), so the name sorts by date. The day
        // before the window is read too, for the sleep that the window's first wake ends.
        let first_day = day_name(since - 86400.0);
        let mut files: Vec<String> = names.into_iter().filter(|n| n.ends_with(".asl") && *n >= first_day).collect();
        files.sort();
        if files.is_empty() {
            return None;
        }
        let mut result = Vec::new();
        let mut carried: Option<WakeRequest> = None;
        let (mut changed, mut read_any) = (false, false);
        for name in &files {
            let path = Path::new(directory).join(name);
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let size = meta.len() as i64;
            let modified = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0.0, |d| d.as_secs_f64());
            if let Some(e) = st.entries.get(name) && e.size == size && e.modified == modified {
                result.extend(e.events.iter().cloned());
                carried = e.trailing.clone();
                read_any = true;
                continue;
            }
            // Mapped, not read: a day's file runs to tens of megabytes, and mapped pages are the
            // file's own, never counted against Velm and gone once parsed.
            let Ok(file) = std::fs::File::open(&path) else { continue };
            let Ok(data) = (unsafe { memmap2::Mmap::map(&file) }) else { continue };
            let Some(entry) = parse(&data, carried.clone(), size, modified) else { continue };
            result.extend(entry.events.iter().cloned());
            carried = entry.trailing.clone();
            st.entries.insert(name.clone(), entry);
            changed = true;
            read_any = true;
        }
        if !read_any {
            return None;
        }
        // Days that have left the store are forgotten.
        let present: HashSet<&String> = files.iter().collect();
        let stale: Vec<String> = st.entries.keys().filter(|k| !present.contains(k) && **k < first_day).cloned().collect();
        if !stale.is_empty() {
            for k in stale {
                st.entries.remove(&k);
            }
            changed = true;
        }
        if changed && let Some(c) = &self.cache {
            let file = CacheFile { version: 1, files: st.entries.clone() };
            if let Ok(data) = serde_json::to_vec(&file) {
                crate::sys::write_atomic(c, &data);
            }
        }
        Some(result.into_iter().filter(|e| e.date >= since).collect())
    }
}

#[must_use]
pub fn day_name(date: Date) -> String {
    crate::time::format(date, "%Y.%m.%d")
}

/// The sleeps and wakes in one store file. None when it isn't one.
#[must_use]
pub fn parse(data: &[u8], carried: Option<WakeRequest>, size: i64, modified: f64) -> Option<Entry> {
    let mut parser = Parser::new(DISTANT_PAST);
    parser.next_request = carried;
    let ok = for_each_message(data, DOMAINS, |time, domain, message, fields| {
        parser.record_fields(domain, time, message, fields);
    });
    if !ok {
        return None;
    }
    Some(Entry { size, modified, events: parser.events, trailing: parser.next_request })
}

fn be_u16(raw: &[u8], at: usize) -> usize {
    u16::from_be_bytes(crate::sys::rd(raw, at)) as usize
}

fn be_u32(raw: &[u8], at: usize) -> usize {
    u32::from_be_bytes(crate::sys::rd(raw, at)) as usize
}

fn be_u64(raw: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(crate::sys::rd(raw, at))
}

fn clamp(v: u64) -> usize {
    v.min(usize::MAX as u64) as usize
}

/// A store file's strings by reference. They are shared between records, so each is decoded at
/// most once.
struct Strings<'a> {
    raw: &'a [u8],
    cache: HashMap<u64, Option<String>>,
}

impl Strings<'_> {
    fn get(&mut self, reference: u64) -> Option<String> {
        if reference == 0 {
            return None;
        }
        if let Some(k) = self.cache.get(&reference) {
            return k.clone();
        }
        let text = if reference & (1 << 63) != 0 {
            let length = ((reference >> 56) & 0x7f) as usize;
            if length > 7 {
                return None;
            }
            let bytes: Vec<u8> = (0..length).map(|i| (reference >> (48 - 8 * i as u64)) as u8).collect();
            Some(String::from_utf8_lossy(&bytes).into_owned())
        } else {
            let (raw, count) = (self.raw, self.raw.len());
            let offset = clamp(reference);
            if offset < 80 || offset + 6 > count {
                return None;
            }
            let length = be_u32(raw, offset + 2);
            if length > count - offset - 6 {
                return None;
            }
            let mut end = offset + 6 + length;
            while end > offset + 6 && raw[end - 1] == 0 {
                end -= 1;
            }
            Some(String::from_utf8_lossy(&raw[offset + 6..end]).into_owned())
        };
        self.cache.insert(reference, text.clone());
        text
    }
}

/// Calls `body` with each message whose `com.apple.iokit.domain` is one of `domains`, in the
/// order written. Every other message is skipped without decoding its strings. False when
/// `data` is not a store file.
///
/// A file is an 80-byte header (`ASL DB`, a version, the offset of the first record) and then
/// records, each a 2-byte type and 4-byte length before its data, all numbers big-endian. A
/// message record links to the next and lists its keys and values as references: a reference
/// with its top bit set holds a short string itself (its length in the rest of the first byte);
/// any other is the offset of a string record.
pub fn for_each_message(
    raw: &[u8],
    domains: &[&str],
    mut body: impl FnMut(f64, &str, Option<&str>, &HashMap<String, String>),
) -> bool {
    let count = raw.len();
    if count < 80 || !raw.starts_with(b"ASL DB") {
        return false;
    }
    let (u16_at, u32_at, u64_at) = (|at| be_u16(raw, at), |at| be_u32(raw, at), |at| be_u64(raw, at));
    let mut strings = Strings { raw, cache: HashMap::new() };
    let mut string = |reference: u64| strings.get(reference);

    // The key's references, once found, are recognised without decoding again.
    let mut domain_keys: HashSet<u64> = HashSet::new();
    let mut other_keys: HashSet<u64> = HashSet::new();
    let domain_key = "com.apple.iokit.domain";
    let mut offset = clamp(u64_at(16));
    let mut visited = 0;
    while offset >= 80 && offset + 6 + 108 <= count && visited < 5_000_000 {
        visited += 1;
        let payload = offset + 6;
        let length = u32_at(offset + 2);
        let next = clamp(u64_at(payload));
        let pairs = u32_at(payload + 56);
        let kv = payload + 108;
        // A record that would run past its own length or the file is the end of what can be trusted.
        if u16_at(offset) > 5 || pairs > 4096 || kv + pairs * 8 > count.min(payload.saturating_add(length)) {
            break;
        }
        let mut domain: Option<String> = None;
        let mut i = 0;
        while i + 1 < pairs {
            let key = u64_at(kv + i * 8);
            if domain_keys.contains(&key) {
                domain = string(u64_at(kv + i * 8 + 8));
                break;
            }
            if !other_keys.contains(&key) {
                if string(key).as_deref() == Some(domain_key) {
                    domain_keys.insert(key);
                    domain = string(u64_at(kv + i * 8 + 8));
                    break;
                }
                other_keys.insert(key);
            }
            i += 2;
        }
        if let Some(d) = domain.filter(|d| domains.contains(&d.as_str())) {
            let mut fields = HashMap::new();
            let mut p = 0;
            while p + 1 < pairs {
                if let (Some(k), Some(v)) = (string(u64_at(kv + p * 8)), string(u64_at(kv + p * 8 + 8))) {
                    fields.insert(k, v);
                }
                p += 2;
            }
            let time = u64_at(payload + 16) as f64;
            let message = string(u64_at(payload + 84));
            body(time, &d, message.as_deref(), &fields);
        }
        // Records only ever point forward; anything else is damage, and the walk stops.
        if next <= offset {
            break;
        }
        offset = next;
    }
    true
}

//! The app history's files. The record file is a 16-byte header (`PALM_A1\n`, then the slots
//! per record, then four zero bytes) followed by fixed-size records: a minute's timestamp, then
//! `SLOTS` slots of a name index (`EMPTY` when unused) and four `f32` figures, all little-endian.
//! The names file holds one `id<TAB>name` a line; a slot's name index is its line number.

use super::AppMinute;
use std::collections::HashMap;

pub const SLOTS: usize = 6;
const MAGIC: &[u8] = b"PALM_A1\n";
/// The magics Loop and Velm, this app's earlier names, wrote: files carried over from them still load.
const OLD_MAGICS: [&[u8]; 2] = [b"LOOP_A1\n", b"VELM_A1\n"];
pub(super) const HEADER_SIZE: usize = 16;
/// Per slot: name index, CPU, memory, power, disk.
const SLOT_SIZE: usize = 4 + 4 * 4;
pub(crate) const RECORD_SIZE: usize = 8 + SLOTS * SLOT_SIZE;
pub(super) const EMPTY: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
pub struct Values {
    pub cpu: f32,
    pub memory: f32,
    pub power: f32,
    pub disk: f32,
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_bits(u32::from_le_bytes(crate::sys::rd(b, at)))
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(crate::sys::rd(b, at))
}
pub(super) fn ts_at(b: &[u8], at: usize) -> f64 {
    f64::from_bits(u64::from_le_bytes(crate::sys::rd(b, at)))
}

/// Each filled slot of the record that starts at `start`, read in place.
pub(super) fn for_each_entry(raw: &[u8], start: usize, body: &mut dyn FnMut(u32, Values)) {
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

pub(super) fn renumbered(record: &[u8], map: &HashMap<u32, u32>) -> Vec<u8> {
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

/// Whether a record file was written with this layout. One from a build with a different
/// layout is not read.
pub(super) fn is_ours(file: &[u8]) -> bool {
    file.len() >= HEADER_SIZE && (file.starts_with(MAGIC) || OLD_MAGICS.iter().any(|m| file.starts_with(m))) && u32_at(file, 8) as usize == SLOTS
}

/// Where the record at `index` starts in the file.
pub(super) fn offset(index: usize) -> usize {
    HEADER_SIZE + index * RECORD_SIZE
}

pub fn header() -> Vec<u8> {
    let mut d = MAGIC.to_vec();
    d.extend_from_slice(&(SLOTS as u32).to_le_bytes());
    d.extend_from_slice(&[0, 0, 0, 0]);
    d
}

pub(super) fn clean(text: &str) -> String {
    text.replace(['\t', '\n'], " ")
}

pub(super) fn names_text(list: &[(String, String)]) -> String {
    list.iter().map(|(id, name)| format!("{}\t{}\n", clean(id), clean(name))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_an_earlier_names_magic_is_still_ours() {
        let mut old = header();
        assert!(is_ours(&old));
        for magic in OLD_MAGICS {
            old[..8].copy_from_slice(magic);
            assert!(is_ours(&old));
        }
        old[..8].copy_from_slice(b"XXXX_A1\n");
        assert!(!is_ours(&old));
    }
}

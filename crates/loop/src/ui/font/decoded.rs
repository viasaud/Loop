//! A WOFF2 face's TrueType copy, made once in Loop's caches and registered in its place.
//!
//! Core Text reads WOFF2 directly, but holds a face registered that way unpacked in Loop's own
//! memory: about 5 MB a face, measured as the menu bar item alone at 27 MB against 21 MB for the
//! same face from a TrueType file, and 58 MB against 44 with the window open. A TrueType file
//! it maps from disk instead, pages macOS can drop and read back. The TrueType files themselves
//! are five times the size of the WOFF2 ones (106 MB for all 90 styles), so the app ships WOFF2
//! and writes out only the styles drawn, from the tables Core Text unpacks (identical to the
//! TrueType release's, `head`'s checksum aside, which is worked out again here).
//!
//! The copy also gains a `meta` table naming the scripts the face is drawn for. Without one,
//! Core Text works them out the first time it draws the face's glyphs, by building a character
//! set for each of hundreds of languages and testing the face's characters against it, and keeps
//! all of them: 3.4 MB in every Loop process, the menu bar item's included.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use loop_core::cf::{self, CFArrayGetCount, CFArrayGetValueAtIndex, CFTypeRef, Owned, Value};

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontManagerCreateFontDescriptorsFromURL(url: CFTypeRef) -> CFTypeRef;
    fn CTFontCreateWithFontDescriptor(descriptor: CFTypeRef, size: f64, matrix: *const c_void) -> CFTypeRef;
    fn CTFontCopyAvailableTables(font: CFTypeRef, options: u32) -> CFTypeRef;
    fn CTFontCopyTable(font: CFTypeRef, tag: u32, options: u32) -> CFTypeRef;
}

/// The TrueType copy of `woff2`, written the first time it is asked for; None if it can't be
/// read or written, and the WOFF2 file is registered as it is. The copy is named for the
/// WOFF2 file's size as well as its face, so a newer release of the font is copied afresh.
pub fn truetype(name: &str, woff2: &Path) -> Option<PathBuf> {
    let len = std::fs::metadata(woff2).ok()?.len();
    let dir = PathBuf::from(loop_core::sys::home_dir()).join("Library/Caches/Loop/Fonts");
    let file_name = format!("{name}-{len}m.ttf");
    let path = dir.join(&file_name);
    if path.exists() {
        return Some(path);
    }
    let mut tables = tables(woff2)?;
    if !tables.iter().any(|t| t.0 == META) {
        tables.push((META, meta(SCRIPTS)));
    }
    let file = sfnt(tables);
    std::fs::create_dir_all(&dir).ok()?;
    // Written beside it and moved into place, so a copy cut short is never registered.
    let part = path.with_extension("part");
    std::fs::write(&part, file).ok()?;
    std::fs::rename(&part, &path).ok()?;
    remove_other_copies(&dir, name, &file_name);
    Some(path)
}

/// Deletes the copies of the face `name` that are not `keep`: ones made for an older release of
/// the font, or before copies had a `meta` table.
fn remove_other_copies(dir: &Path, name: &str, keep: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(file) = file.to_str().filter(|f| *f != keep) else { continue };
        let is_copy = file.strip_prefix(name).and_then(|r| r.strip_prefix('-')).and_then(|r| r.strip_suffix(".ttf")).is_some_and(|r| {
            let digits = r.strip_suffix('m').unwrap_or(r);
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        });
        if is_copy {
            std::fs::remove_file(entry.path()).ok();
        }
    }
}

const META: u32 = u32::from_be_bytes(*b"meta");

/// The scripts `OpenMono` is drawn for, every family and style alike: what its characters cover,
/// less the ones shared between scripts (punctuation, figures, marks).
const SCRIPTS: &str = "Latn,Grek,Cyrl,Armn";

/// An OpenType `meta` table giving `scripts` as both the face's design languages (`dlng`) and
/// the ones it supports (`slng`).
fn meta(scripts: &str) -> Vec<u8> {
    let len = word(scripts.len());
    let mut out = Vec::new();
    // Version 1, no flags, a reserved field, then two maps (`dlng`, `slng`), each its tag, where its
    // text starts (after these 40 bytes) and how long it is; both texts are the scripts.
    for field in [1, 0, 0, 2] {
        out.extend(u32::to_be_bytes(field));
    }
    for (tag, start) in [(b"dlng", 40), (b"slng", 40 + len)] {
        out.extend(tag);
        out.extend(u32::to_be_bytes(start));
        out.extend(len.to_be_bytes());
    }
    out.extend(scripts.as_bytes());
    out.extend(scripts.as_bytes());
    out
}

/// A length as a word of a font file.
fn word(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Every table of the first face in a font file, as Core Text unpacks it: (tag, bytes).
fn tables(file: &Path) -> Option<Vec<(u32, Vec<u8>)>> {
    let url = cf::file_url(&file.to_string_lossy(), false)?;
    unsafe {
        let descriptors = Owned::new(CTFontManagerCreateFontDescriptorsFromURL(url.0))?;
        if CFArrayGetCount(descriptors.0) == 0 {
            return None;
        }
        let font = Owned::new(CTFontCreateWithFontDescriptor(CFArrayGetValueAtIndex(descriptors.0, 0), 12.0, std::ptr::null()))?;
        let tags = Owned::new(CTFontCopyAvailableTables(font.0, 0))?;
        // The array holds each tag itself, not an object.
        (0..CFArrayGetCount(tags.0))
            .map(|i| {
                let tag = u32::try_from(CFArrayGetValueAtIndex(tags.0, i).addr()).unwrap_or(0);
                let Value::Data(bytes) = Owned::new(CTFontCopyTable(font.0, tag, 0))?.value() else { return None };
                Some((tag, bytes))
            })
            .collect()
    }
}

const HEAD: u32 = u32::from_be_bytes(*b"head");

/// A font file from its tables, laid out as OpenType lays one out: a header, a directory of the
/// tables sorted by tag, then each table on a four-byte boundary, with `head`'s whole-file
/// checksum adjustment set last.
fn sfnt(mut tables: Vec<(u32, Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|t| t.0);
    let count = u16::try_from(tables.len()).unwrap_or(u16::MAX);
    let entry_selector = u16::try_from(count.max(1).ilog2()).unwrap_or(0);
    let search_range = (1u16 << entry_selector) * 16;
    let outlines = if tables.iter().any(|t| &t.0.to_be_bytes() == b"CFF ") { u32::from_be_bytes(*b"OTTO") } else { 0x0001_0000 };
    let mut out = Vec::new();
    out.extend(outlines.to_be_bytes());
    for field in [count, search_range, entry_selector, count * 16 - search_range] {
        out.extend(field.to_be_bytes());
    }
    let mut offset = out.len() + tables.len() * 16;
    let mut head_at = None;
    for (tag, bytes) in &mut tables {
        if let Some(adjustment) = bytes.get_mut(8..12).filter(|_| *tag == HEAD) {
            adjustment.fill(0);
            head_at = Some(offset);
        }
        for field in [*tag, checksum(bytes), word(offset), word(bytes.len())] {
            out.extend(field.to_be_bytes());
        }
        offset += bytes.len().next_multiple_of(4);
    }
    for (_, bytes) in &tables {
        out.extend_from_slice(bytes);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    if let Some(at) = head_at {
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out)); // wraps: TrueType's checksum is modulo 2^32
        if let Some(field) = out.get_mut(at + 8..at + 12) {
            field.copy_from_slice(&adjustment.to_be_bytes());
        }
    }
    out
}

/// OpenType's checksum: the sum of the bytes read as big-endian 32-bit words, the last padded.
fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, word| {
        let mut padded = [0u8; 4];
        padded.iter_mut().zip(word).for_each(|(to, from)| *to = *from);
        sum.wrapping_add(u32::from_be_bytes(padded))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_reads_back_as_the_same_face() -> Result<(), Box<dyn std::error::Error>> {
        let woff2 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Resources/Fonts/OpenMono-Regular.woff2");
        let mut original = tables(&woff2).ok_or("the WOFF2 face reads")?;
        original.sort_by_key(|t| t.0);
        let dir = std::env::temp_dir().join(format!("loop-font-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let copy = dir.join("OpenMono-Regular.ttf");
        let file = sfnt(original.clone());
        assert_eq!(checksum(&file), 0xB1B0_AFBA, "the whole file sums to OpenType's constant");
        std::fs::write(&copy, file)?;
        let mut read_back = tables(&copy).ok_or("the copy reads")?;
        read_back.sort_by_key(|t| t.0);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(read_back.len(), original.len());
        for ((tag, a), (_, b)) in original.iter().zip(&read_back) {
            if *tag != HEAD {
                assert_eq!(a, b, "table {:?} differs", tag.to_be_bytes().map(char::from));
            }
        }
        Ok(())
    }

    #[test]
    fn a_meta_table_names_the_scripts_for_both_maps() {
        let table = meta("Latn,Grek");
        assert_eq!(table, [&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2][..], b"dlng", &[0, 0, 0, 40, 0, 0, 0, 9], b"slng", &[0, 0, 0, 49, 0, 0, 0, 9], b"Latn,GrekLatn,Grek"].concat());
    }

    #[test]
    fn a_directory_is_sized_as_opentype_asks() {
        let file = sfnt((0..5).map(|i| (u32::from_be_bytes(*b"aaaa") + i, vec![1, 2, 3])).collect());
        // Five tables: the largest power of two not above it is 4, so 64, 2 and 16.
        assert_eq!(file.get(4..12), Some(&[0, 5, 0, 64, 0, 2, 0, 16][..]));
        assert_eq!(file.len(), 12 + 5 * 16 + 5 * 4);
    }
}

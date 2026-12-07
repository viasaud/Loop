//! Development aid, debug builds only: the Memory page drawn from a made-up reading, so states this
//! Mac is rarely in can be checked. `--snapshot <folder> --only memory --memory-case
//! <swapping|critical|older|empty>`.

use std::sync::Mutex;
use loop_core::memory::add_kinds;
use loop_core::models::{MemoryDetail, MemoryPressure, MemorySnapshot, VmEvents, VmPages};

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *loop_core::sys::lock(&CASE) = Some(name.to_string());
}

/// The made-up reading asked for, in a debug build.
pub fn memory() -> Option<MemorySnapshot> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let name = loop_core::sys::lock(&CASE).clone()?;
    match name.as_str() {
        "swapping" => Some(swapping(MemoryPressure::Warning, 41)),
        "critical" => Some(swapping(MemoryPressure::Critical, 9)),
        "older" => Some(older()),
        "empty" => Some(MemorySnapshot::default()),
        _ => None,
    }
}

const PAGE: u64 = 16384;

/// A 16 GB Mac short of memory on macOS 27: a full compressor, swap in use and pages moving.
fn swapping(pressure: MemoryPressure, available: i64) -> MemorySnapshot {
    let mut m = MemorySnapshot { total: 16 << 30, page_size: PAGE, pressure, available_percent: available, ..Default::default() };
    m.pages = VmPages {
        revision: 6,
        free: 6_100,
        speculative: 400,
        active: 420_000,
        inactive: 260_000,
        active_internal: 380_000,
        inactive_internal: 150_000,
        active_external: 40_000,
        inactive_external: 110_000,
        wired: 160_000,
        compressor: 150_000,
        purgeable: 4_000,
        internal: 530_000,
        external: 150_000,
        in_compressor: 610_000,
        swapped: 420_000,
        in_swap_files: 190_000,
        firmware: 40_000,
        ..Default::default()
    };
    let p = m.pages.clone();
    add_kinds(&mut m, &p);
    m.swap_used = 3_221_225_472;
    m.swap_total = 4 << 30;
    m.rates = Some(VmEvents { compressions: 2_400.0, decompressions: 1_900.0, swapins: 310.0, swapouts: 640.0, pageins: 820.0, pageouts: 35.0, ..Default::default() });
    m.detail = Some(MemoryDetail { swap_peak: Some(5_368_709_120) });
    m
}

/// An 8 GB Mac on a macOS whose kernel counts little: no split lists, no swap counts, no peak.
fn older() -> MemorySnapshot {
    let mut m = MemorySnapshot { total: 8 << 30, page_size: PAGE, available_percent: 64, ..Default::default() };
    m.pages = VmPages { revision: 1, free: 40_000, active: 200_000, inactive: 150_000, wired: 90_000, compressor: 20_000, internal: 230_000, external: 120_000, in_compressor: 50_000, ..Default::default() };
    let p = m.pages.clone();
    add_kinds(&mut m, &p);
    m
}

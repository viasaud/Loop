//! The memory page: each of the kernel's counts lands in its own field, and the kinds and rates
//! are worked out from fixed counts.

use velm_core::history::MetricKey;
use velm_core::memory::{add_kinds, vm_pages, PageRates};
use velm_core::models::*;
use velm_core::sys;

const PAGE: u64 = 16384;

// MARK: - The kernel's struct

#[test]
fn the_kernels_page_counts_are_laid_out_as_the_sdk_declares_them() {
    use std::mem::{offset_of, size_of};
    // Offsets from macOS 27's <mach/vm_statistics.h>, compiled with clang: a field out of place
    // would read another field's count without any error.
    assert_eq!(size_of::<sys::vm_statistics64>(), 416);
    macro_rules! at {
        ($($field:ident = $offset:expr),*) => { $(assert_eq!(offset_of!(sys::vm_statistics64, $field), $offset, stringify!($field));)* };
    }
    at!(zero_fill_count = 16, purgeable_count = 88, decompressions = 96, compressor_page_count = 128, total_uncompressed_pages_in_compressor = 144, swapped_count = 152);
    at!(total_tag_storage_pages = 160, speculative_pages_created = 248, swap_count = 264, executable_count = 280, boot_stolen_count = 296, phantom_ghosts_added = 408);
}

#[test]
fn the_kernels_page_counts_name_their_revision() {
    // Each revision's count of 32-bit words (`HOST_VM_INFO64_REV*_COUNT`), and one short of it.
    for (words, revision) in [(104, 6), (103, 5), (70, 5), (69, 4), (66, 4), (65, 3), (62, 3), (61, 2), (40, 2), (39, 1), (38, 1), (37, 0), (24, 0), (0, 0)] {
        assert_eq!(sys::vm_revision(words), revision, "{words} words");
    }
}

#[test]
fn every_kernel_count_lands_in_its_own_field() {
    // Every field a different number, so a count read into the wrong field shows.
    let s = sys::vm_statistics64 {
        free_count: 1001, active_count: 1002, inactive_count: 1003, wire_count: 1004, zero_fill_count: 2001, reactivations: 2002, pageins: 2003,
        pageouts: 2004, faults: 2005, cow_faults: 2006, lookups: 2007, hits: 2008, purges: 2009, purgeable_count: 1005, speculative_count: 106,
        decompressions: 2010, compressions: 2011, swapins: 2012, swapouts: 2013, compressor_page_count: 1007, throttled_count: 1008,
        external_page_count: 1009, internal_page_count: 1010, total_uncompressed_pages_in_compressor: 2014, swapped_count: 2015,
        total_tag_storage_pages: 3001, nontag_pageable_tag_storage_pages: 3002, nontag_wired_tag_storage_pages: 3003, free_tag_storage_pages: 3004,
        tag_storing_tag_storage_pages: 3005, total_tagged_pages: 3006, resident_tagged_pages: 3007, compressed_tagged_pages: 3008, tagged_compressions: 3009,
        tagged_decompressions: 3010, compressed_tag_storage_bytes: 3011, speculative_pages_created: 4001, speculative_pages_activated: 4002, swap_count: 4003,
        empty_tag_storing_tag_storage_pages: 5001, executable_count: 5002, shared_region_count: 5003, boot_stolen_count: 5004, secluded_count: 5005,
        active_internal_count: 5006, inactive_internal_count: 5007, active_external_count: 5008, inactive_external_count: 5009,
        purgeable_pageable_count: 5010, purgeable_wired_count: 5011, background_internal_count: 5012, background_external_count: 5013, donated_count: 5014,
        realtime_count: 5015, max_mem_count: 5016, phantom_ghosts_found: 5017, phantom_ghosts_added: 5018,
    };
    let p = vm_pages(&s, 6);
    assert_eq!(p.revision, 6);
    // The kernel's free count includes the read-ahead pages, which are file-backed too.
    assert_eq!((p.free, (p.active, p.inactive, p.speculative, p.throttled, p.wired)), (1001 - 106, (1002, 1003, 106, 1008, 1004)));
    assert_eq!((p.purgeable, p.compressor, p.internal, p.external), (1005, 1007, 1010, 1009));
    assert_eq!(((p.in_compressor, p.swapped, p.in_swap_files, p.tag_storage), p.firmware), ((2014, 2015, 4003, 3001), 5004));
    assert_eq!((p.active_internal, p.inactive_internal, p.active_external, p.inactive_external), (5006, 5007, 5008, 5009));
    let e = &p.events;
    assert_eq!((e.pageins, e.pageouts, e.compressions, e.decompressions, e.swapins, e.swapouts, e.faults), (2003, 2004, 2011, 2010, 2012, 2013, 2005));
}

#[test]
fn free_never_goes_below_zero_when_read_ahead_outruns_it() {
    let p = vm_pages(&sys::vm_statistics64 { free_count: 10, speculative_count: 30, ..Default::default() }, 6);
    assert_eq!(p.free, 0);
}

// MARK: - The six kinds

/// A Mac whose page lists add up: internal + external = active + inactive + read-ahead +
/// throttled, and every installed page on a list or the booter's.
fn pages(revision: u8) -> VmPages {
    VmPages {
        revision, free: 20, speculative: 10, active: 500, inactive: 386, throttled: 4, wired: 100, compressor: 40, purgeable: 50, internal: 600,
        external: 300, firmware: 30, ..Default::default()
    }
}

fn kinds(p: &VmPages, total_pages: u64) -> MemorySnapshot {
    let mut s = MemorySnapshot { total: total_pages * PAGE, page_size: PAGE, ..Default::default() };
    add_kinds(&mut s, p);
    s
}

#[test]
fn the_kinds_follow_activity_monitors_arithmetic() {
    let s = kinds(&pages(6), 1090);
    assert_eq!((s.app, s.wired, s.compressed, s.cached, s.free, s.firmware), (550 * PAGE, 100 * PAGE, 40 * PAGE, 350 * PAGE, 20 * PAGE, 30 * PAGE));
    assert_eq!((s.used(), s.app + s.wired + s.compressed + s.cached + s.free + s.firmware), (s.app + s.wired + s.compressed, s.total));
    assert_eq!(s.used_fraction(), f64::from(550 + 100 + 40) / 1090.0);
    // An older kernel doesn't count the booter's pages: what is installed and on no list is theirs, never a wrapped figure.
    let mut p = pages(5);
    p.firmware = 999;
    let s = kinds(&p, 1090);
    assert_eq!(((s.firmware, s.app + s.wired + s.compressed + s.cached + s.free + s.firmware), kinds(&p, 1000).firmware), ((30 * PAGE, s.total), 0));
    // Purgeable pages beyond the app pages leave no app memory.
    let mut p = pages(6);
    p.purgeable = 700;
    let s = kinds(&p, 1090);
    assert_eq!((s.app, s.cached), (0, 1000 * PAGE));
    let none = MemorySnapshot::default();
    assert_eq!((none.used_fraction(), none.bytes(3)), (0.0, 3 * PAGE));
}

#[test]
fn pressure_levels_are_the_kernels_three_and_the_history_keeps_use_swap_and_level() {
    for (raw, want) in [(1, Some(MemoryPressure::Normal)), (2, Some(MemoryPressure::Warning)), (4, Some(MemoryPressure::Critical)), (0, None), (3, None), (5, None), (8, None), (-1, None)] {
        assert_eq!(MemoryPressure::from_raw(raw), want, "{raw}");
    }
    assert_eq!([MemoryPressure::Normal, MemoryPressure::Warning, MemoryPressure::Critical].map(MemoryPressure::label), ["Normal", "Warning", "Critical"]);
    let mut s = Snapshot { memory: kinds(&pages(6), 1090), ..Default::default() };
    s.memory.swap_used = 123 << 20;
    s.memory.available_percent = 82;
    let v = s.metric_values();
    assert_eq!((v[&MetricKey::Memory], v[&MetricKey::Swap]), (s.memory.used_fraction(), (123u64 << 20) as f64));
    assert!((v[&MetricKey::MemoryPressure] - 0.18).abs() < 1e-12);
}

fn events(base: u64) -> VmEvents<u64> {
    VmEvents { pageins: base, pageouts: base + 1, compressions: base + 2, decompressions: base + 3, swapins: base + 4, swapouts: base + 5, faults: base + 6 }
}

#[test]
fn every_rate_is_its_own_counts_change_a_second_and_a_count_going_back_gives_none() {
    let before = events(1000);
    let after = VmEvents {
        pageins: before.pageins + 4, pageouts: before.pageouts + 8, compressions: before.compressions + 12, decompressions: before.decompressions + 16,
        swapins: before.swapins + 20, swapouts: before.swapouts + 24, faults: before.faults + 28,
    };
    let r = after.per_second(&before, 4.0).unwrap();
    assert_eq!([r.pageins, r.pageouts, r.compressions, r.decompressions, r.swapins, r.swapouts, r.faults], [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
    let (a, b) = (events(1000), events(2000));
    for seconds in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(b.per_second(&a, seconds).is_none(), "{seconds} s");
    }
    assert!(a.per_second(&b, 1.0).is_none());
    let mut one_back = b;
    one_back.swapouts = 0;
    assert!(one_back.per_second(&a, 1.0).is_none());
}

#[test]
fn rates_start_at_the_second_reading_hold_through_a_copy_and_start_again_after_a_count_went_back() {
    let mut rates = PageRates::default();
    assert!(rates.advance(100.0, &events(1000)).is_none());
    let first = rates.advance(101.0, &events(1100)).unwrap();
    assert_eq!(first.faults, 100.0);
    assert_eq!(rates.advance(101.5, &events(1100)), Some(first), "the kernel's copy of its last answer gives the same rates");
    assert_eq!(rates.advance(103.0, &events(1300)).unwrap().faults, 100.0);
    let mut rates = PageRates::default();
    rates.advance(0.0, &events(5000));
    assert!(rates.advance(1.0, &events(10)).is_none());
    assert_eq!(rates.advance(2.0, &events(60)).unwrap().pageins, 50.0);
}

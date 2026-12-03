//! The memory page's readings. Each of the kernel's counts lands in its own field, the kinds,
//! rates and copies are worked out rightly from fixed counts, and every live reading is held to
//! what macOS's own tools (`vm_stat`, `sysctl`) report at the same moment.

use std::collections::HashMap;
use std::time::Duration;
use velm_core::history::MetricKey;
use velm_core::memory::{add_kinds, memory_detail, vm_pages, MemorySampler, PageRates};
use velm_core::models::*;
use velm_core::sampler::{Sampler, SamplerOptions};
use velm_core::sys;

/// How long a test waits for the kernel to answer `host_statistics64` afresh: it hands an app a
/// copy of its last answer for the rest of about a second after a few calls.
const KERNEL_RATION: Duration = Duration::from_millis(1100);

const PAGE: u64 = 16384;

// MARK: - The kernel's struct

#[test]
fn the_kernels_page_counts_are_laid_out_as_the_sdk_declares_them() {
    use std::mem::{offset_of, size_of};
    // Offsets from macOS 27's <mach/vm_statistics.h>, compiled with clang: a field out of place
    // would read another field's count without any error.
    assert_eq!(size_of::<sys::vm_statistics64>(), 416);
    assert_eq!(offset_of!(sys::vm_statistics64, zero_fill_count), 16);
    assert_eq!(offset_of!(sys::vm_statistics64, purgeable_count), 88);
    assert_eq!(offset_of!(sys::vm_statistics64, decompressions), 96);
    assert_eq!(offset_of!(sys::vm_statistics64, compressor_page_count), 128);
    assert_eq!(offset_of!(sys::vm_statistics64, total_uncompressed_pages_in_compressor), 144);
    assert_eq!(offset_of!(sys::vm_statistics64, swapped_count), 152);
    assert_eq!(offset_of!(sys::vm_statistics64, total_tag_storage_pages), 160);
    assert_eq!(offset_of!(sys::vm_statistics64, speculative_pages_created), 248);
    assert_eq!(offset_of!(sys::vm_statistics64, swap_count), 264);
    assert_eq!(offset_of!(sys::vm_statistics64, executable_count), 280);
    assert_eq!(offset_of!(sys::vm_statistics64, boot_stolen_count), 296);
    assert_eq!(offset_of!(sys::vm_statistics64, phantom_ghosts_added), 408);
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
        free_count: 1001,
        active_count: 1002,
        inactive_count: 1003,
        wire_count: 1004,
        zero_fill_count: 2001,
        reactivations: 2002,
        pageins: 2003,
        pageouts: 2004,
        faults: 2005,
        cow_faults: 2006,
        lookups: 2007,
        hits: 2008,
        purges: 2009,
        purgeable_count: 1005,
        speculative_count: 106,
        decompressions: 2010,
        compressions: 2011,
        swapins: 2012,
        swapouts: 2013,
        compressor_page_count: 1007,
        throttled_count: 1008,
        external_page_count: 1009,
        internal_page_count: 1010,
        total_uncompressed_pages_in_compressor: 2014,
        swapped_count: 2015,
        total_tag_storage_pages: 3001,
        nontag_pageable_tag_storage_pages: 3002,
        nontag_wired_tag_storage_pages: 3003,
        free_tag_storage_pages: 3004,
        tag_storing_tag_storage_pages: 3005,
        total_tagged_pages: 3006,
        resident_tagged_pages: 3007,
        compressed_tagged_pages: 3008,
        tagged_compressions: 3009,
        tagged_decompressions: 3010,
        compressed_tag_storage_bytes: 3011,
        speculative_pages_created: 4001,
        speculative_pages_activated: 4002,
        swap_count: 4003,
        empty_tag_storing_tag_storage_pages: 5001,
        executable_count: 5002,
        shared_region_count: 5003,
        boot_stolen_count: 5004,
        secluded_count: 5005,
        active_internal_count: 5006,
        inactive_internal_count: 5007,
        active_external_count: 5008,
        inactive_external_count: 5009,
        purgeable_pageable_count: 5010,
        purgeable_wired_count: 5011,
        background_internal_count: 5012,
        background_external_count: 5013,
        donated_count: 5014,
        realtime_count: 5015,
        max_mem_count: 5016,
        phantom_ghosts_found: 5017,
        phantom_ghosts_added: 5018,
    };
    let p = vm_pages(&s, 6);
    assert_eq!(p.revision, 6);
    // The kernel's free count includes the read-ahead pages, which are file-backed too.
    assert_eq!(p.free, 1001 - 106);
    assert_eq!((p.active, p.inactive, p.speculative, p.throttled, p.wired), (1002, 1003, 106, 1008, 1004));
    assert_eq!((p.purgeable, p.compressor, p.internal, p.external), (1005, 1007, 1010, 1009));
    assert_eq!((p.in_compressor, p.swapped, p.in_swap_files, p.tag_storage), (2014, 2015, 4003, 3001));
    assert_eq!(p.firmware, 5004);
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
        revision,
        free: 20,
        speculative: 10,
        active: 500,
        inactive: 386,
        throttled: 4,
        wired: 100,
        compressor: 40,
        purgeable: 50,
        internal: 600,
        external: 300,
        firmware: 30,
        ..Default::default()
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
    assert_eq!(s.app, (600 - 50) * PAGE);
    assert_eq!(s.wired, 100 * PAGE);
    assert_eq!(s.compressed, 40 * PAGE);
    assert_eq!(s.cached, (300 + 50) * PAGE);
    assert_eq!(s.free, 20 * PAGE);
    assert_eq!(s.firmware, 30 * PAGE);
    assert_eq!(s.used(), s.app + s.wired + s.compressed);
    // Exactly what is installed, to the byte.
    assert_eq!(s.app + s.wired + s.compressed + s.cached + s.free + s.firmware, s.total);
    assert_eq!(s.used_fraction(), (550 + 100 + 40) as f64 / 1090.0);
}

#[test]
fn before_macos_27_the_booters_pages_are_what_no_list_holds() {
    // An older kernel doesn't count them: what is installed and on no list is the booter's.
    let mut p = pages(5);
    p.firmware = 999;
    let s = kinds(&p, 1090);
    assert_eq!(s.firmware, 30 * PAGE);
    assert_eq!(s.app + s.wired + s.compressed + s.cached + s.free + s.firmware, s.total);
    // Lists that, read a moment apart, come to more than is installed leave none, never a
    // wrapped-around figure.
    assert_eq!(kinds(&p, 1000).firmware, 0);
}

#[test]
fn purgeable_pages_beyond_the_app_pages_leave_no_app_memory_not_a_wrapped_figure() {
    let mut p = pages(6);
    p.purgeable = 700;
    let s = kinds(&p, 1090);
    assert_eq!(s.app, 0);
    assert_eq!(s.cached, (300 + 700) * PAGE);
}

#[test]
fn a_mac_with_no_reading_shows_nothing_used() {
    let s = MemorySnapshot::default();
    assert_eq!(s.used_fraction(), 0.0);
    assert_eq!(s.bytes(3), 3 * PAGE);
}

#[test]
fn pressure_levels_are_the_kernels_three() {
    assert_eq!(MemoryPressure::from_raw(1), Some(MemoryPressure::Normal));
    assert_eq!(MemoryPressure::from_raw(2), Some(MemoryPressure::Warning));
    assert_eq!(MemoryPressure::from_raw(4), Some(MemoryPressure::Critical));
    for other in [0, 3, 5, 8, -1] {
        assert_eq!(MemoryPressure::from_raw(other), None, "{other}");
    }
    assert_eq!([MemoryPressure::Normal, MemoryPressure::Warning, MemoryPressure::Critical].map(MemoryPressure::label), ["Normal", "Warning", "Critical"]);
}

#[test]
fn the_history_keeps_use_swap_and_the_kernels_level() {
    let mut s = Snapshot { memory: kinds(&pages(6), 1090), ..Default::default() };
    s.memory.swap_used = 123 << 20;
    s.memory.available_percent = 82;
    let v = s.metric_values();
    assert_eq!(v[&MetricKey::Memory], s.memory.used_fraction());
    assert_eq!(v[&MetricKey::Swap], (123u64 << 20) as f64);
    // The page turns this back into "82% available" for a moment pointed at on the line.
    assert!((v[&MetricKey::MemoryPressure] - 0.18).abs() < 1e-12);
}

// MARK: - Rates

fn events(base: u64) -> VmEvents<u64> {
    VmEvents { pageins: base, pageouts: base + 1, compressions: base + 2, decompressions: base + 3, swapins: base + 4, swapouts: base + 5, faults: base + 6 }
}

#[test]
fn every_rate_is_its_own_counts_change_a_second() {
    let before = events(1000);
    // Each count moved by a different amount: field k by (k + 1) * 4.
    let after = VmEvents {
        pageins: before.pageins + 4,
        pageouts: before.pageouts + 8,
        compressions: before.compressions + 12,
        decompressions: before.decompressions + 16,
        swapins: before.swapins + 20,
        swapouts: before.swapouts + 24,
        faults: before.faults + 28,
    };
    let r = after.per_second(&before, 4.0).unwrap();
    assert_eq!([r.pageins, r.pageouts, r.compressions, r.decompressions, r.swapins, r.swapouts, r.faults], [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
}

#[test]
fn no_rate_without_time_between_readings_or_with_a_count_going_back() {
    let (a, b) = (events(1000), events(2000));
    for seconds in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(b.per_second(&a, seconds).is_none(), "{seconds} s");
    }
    assert!(a.per_second(&b, 1.0).is_none());
    // One count back is enough: a rate from the rest would be half a reading.
    let mut one_back = b;
    one_back.swapouts = 0;
    assert!(one_back.per_second(&a, 1.0).is_none());
}

#[test]
fn rates_start_at_the_second_reading_and_hold_through_a_copy() {
    let mut rates = PageRates::default();
    assert!(rates.advance(100.0, &events(1000)).is_none());
    let first = rates.advance(101.0, &events(1100)).unwrap();
    assert_eq!(first.faults, 100.0);
    // The kernel's copy of its last answer, half a second on: the same rates, not zeros.
    assert_eq!(rates.advance(101.5, &events(1100)), Some(first));
    // The next fresh answer is measured from the last fresh one, not from the copy.
    let next = rates.advance(103.0, &events(1300)).unwrap();
    assert_eq!(next.faults, 100.0);
}

#[test]
fn rates_after_a_count_went_back_start_again_from_there() {
    let mut rates = PageRates::default();
    rates.advance(0.0, &events(5000));
    assert!(rates.advance(1.0, &events(10)).is_none());
    assert_eq!(rates.advance(2.0, &events(60)).unwrap().pageins, 50.0);
}

// MARK: - Live, against macOS's own tools

/// `vm_stat`'s counts by its own names, and its page size.
fn vm_stat() -> (HashMap<String, u64>, u64) {
    let text = sys::run_text("/usr/bin/vm_stat", &[]).expect("vm_stat runs");
    let page = text.split("page size of ").nth(1).and_then(|r| r.split(' ').next()).and_then(|n| n.parse().ok()).expect("vm_stat names its page size");
    let counts = text
        .lines()
        .skip(1)
        .filter_map(|l| {
            let (name, value) = l.rsplit_once(':')?;
            Some((name.trim().trim_matches('"').to_string(), value.trim().trim_end_matches('.').parse().ok()?))
        })
        .collect();
    (counts, page)
}

/// `sysctl -n <name>` as a number.
fn sysctl_n(name: &str) -> Option<u64> {
    sys::run_text("/usr/sbin/sysctl", &["-n", name])?.trim().parse().ok()
}

/// Whether `seen` lies between two readings taken either side of it, give or take `slack`.
fn between(seen: u64, a: u64, b: u64, slack: u64) -> bool {
    seen + slack >= a.min(b) && seen <= a.max(b) + slack
}

#[test]
fn memory_counts_agree_with_vm_stat() {
    let mut sampler = MemorySampler::new();
    // Pages keep moving, so Velm reads before and after `vm_stat`, and `vm_stat` must fall
    // between. Each of Velm's readings waits out the kernel's ration, so neither is a copy of
    // an older answer. A few tries, for the odd burst of paging that outruns the slack.
    let mut last = String::new();
    for _ in 0..3 {
        std::thread::sleep(KERNEL_RATION);
        let ma = sampler.sample(sys::now(), false);
        let (v, page) = vm_stat();
        std::thread::sleep(KERNEL_RATION);
        let mb = sampler.sample(sys::now(), false);
        assert_eq!(page, ma.page_size, "vm_stat's page size");
        let (a, b) = (&ma.pages, &mb.pages);
        let mut wrong = Vec::new();
        // Counts since startup only grow: `vm_stat`'s lies exactly between Velm's two readings.
        let (ea, eb) = (&a.events, &b.events);
        for (name, before, after) in [
            ("Translation faults", ea.faults, eb.faults),
            ("Decompressions", ea.decompressions, eb.decompressions),
            ("Compressions", ea.compressions, eb.compressions),
            ("Pageins", ea.pageins, eb.pageins),
            ("Pageouts", ea.pageouts, eb.pageouts),
            ("Swapins", ea.swapins, eb.swapins),
            ("Swapouts", ea.swapouts, eb.swapouts),
        ] {
            assert!(before <= after, "{name} went backwards");
            if !(before..=after).contains(&v[name]) {
                wrong.push(format!("{name}: vm_stat {}, Velm {before}..{after}", v[name]));
            }
        }
        // Counts now: `vm_stat`'s within how far Velm's moved, and a little more.
        let mut now = vec![
            ("Pages free", a.free, b.free),
            ("Pages active", a.active, b.active),
            ("Pages inactive", a.inactive, b.inactive),
            ("Pages speculative", a.speculative, b.speculative),
            ("Pages throttled", a.throttled, b.throttled),
            ("Pages wired down", a.wired, b.wired),
            ("Pages purgeable", a.purgeable, b.purgeable),
            ("File-backed pages", a.external, b.external),
            ("Anonymous pages", a.internal, b.internal),
            ("Pages stored in compressor", a.in_compressor, b.in_compressor),
            ("Pages occupied by compressor", a.compressor, b.compressor),
        ];
        // On a Mac with memory tagging, `vm_stat` lists its storage too.
        if v.contains_key("Pages tag-storage") {
            now.push(("Pages tag-storage", a.tag_storage, b.tag_storage));
        }
        for (name, before, after) in now {
            let seen = v[name];
            if !between(seen, before, after, before.abs_diff(after) + 64) {
                wrong.push(format!("{name}: vm_stat {seen}, Velm {before}..{after}"));
            }
        }
        if wrong.is_empty() {
            return;
        }
        last = wrong.join("\n");
    }
    panic!("Velm and vm_stat disagree:\n{last}");
}

#[test]
fn installed_memory_and_page_size_are_the_systems() {
    let m = MemorySampler::new().sample(sys::now(), false);
    assert_eq!(Some(m.total), sysctl_n("hw.memsize"));
    assert_eq!(Some(m.page_size), sysctl_n("hw.pagesize"));
}

/// `sysctl vm.swapusage`'s text: total and used in bytes, to its hundredth of a megabyte.
fn swapusage() -> (f64, f64) {
    let text = sys::run_text("/usr/sbin/sysctl", &["-n", "vm.swapusage"]).expect("sysctl runs");
    let field = |key: &str| -> f64 {
        let after = text.split(&format!("{key} = ")).nth(1).expect(key);
        let number = after.split_whitespace().next().unwrap();
        let (value, unit) = number.split_at(number.len() - 1);
        let scale = match unit {
            "K" => 1024.0,
            "M" => 1024.0 * 1024.0,
            "G" => 1024.0 * 1024.0 * 1024.0,
            other => panic!("unit {other}"),
        };
        value.parse::<f64>().unwrap() * scale
    };
    (field("total"), field("used"))
}

#[test]
fn swap_agrees_with_sysctl() {
    let mut sampler = MemorySampler::new();
    for attempt in 0..3 {
        let a = sampler.sample(sys::now(), false);
        let (total, used) = swapusage();
        let b = sampler.sample(sys::now(), false);
        // `sysctl` prints a hundredth of a megabyte; swap moves rarely within a moment.
        let hundredth = 0.01 * 1024.0 * 1024.0;
        let near = |seen: f64, x: u64, y: u64| seen + hundredth >= x.min(y) as f64 && seen <= x.max(y) as f64 + hundredth;
        if near(total, a.swap_total, b.swap_total) && near(used, a.swap_used, b.swap_used) {
            return;
        }
        assert!(attempt < 2, "sysctl swap {used} of {total}, Velm {} of {}", a.swap_used, a.swap_total);
    }
}

#[test]
fn pressure_and_the_available_level_agree_with_sysctl() {
    let mut sampler = MemorySampler::new();
    for attempt in 0..3 {
        let a = sampler.sample(sys::now(), false);
        let level = sysctl_n("kern.memorystatus_level").expect("kern.memorystatus_level");
        let pressure = sysctl_n("kern.memorystatus_vm_pressure_level").expect("kern.memorystatus_vm_pressure_level");
        let b = sampler.sample(sys::now(), false);
        let levels = [a.available_percent as u64, b.available_percent as u64];
        if levels.contains(&level) && [a.pressure as u64, b.pressure as u64].contains(&pressure) {
            return;
        }
        assert!(attempt < 2, "sysctl level {level} pressure {pressure}, Velm {levels:?} {:?}", [a.pressure, b.pressure]);
    }
}

#[test]
fn the_memory_pages_own_facts_agree_with_sysctl() {
    type Field = fn(&MemoryDetail) -> Option<u64>;
    let names: [(&str, Field); 2] = [
        ("vm.compressor.swapper.used_bytes_hwm", |d| d.swap_peak),
        ("iogpu.wired_limit_mb", |d| d.gpu_wire_limit_mb),
    ];
    let a = memory_detail();
    let seen: Vec<Option<u64>> = names.iter().map(|(name, _)| sysctl_n(name)).collect();
    let b = memory_detail();
    for ((name, field), seen) in names.iter().zip(seen) {
        match (field(&a), seen, field(&b)) {
            // Present: `sysctl`'s between Velm's two reads (the swap's peak only grows, the
            // GPU's limit stands still).
            (Some(x), Some(v), Some(y)) => assert!(between(v, x, y, 0), "{name}: sysctl {v}, Velm {x}..{y}"),
            // A macOS that doesn't have it: Velm leaves it out too.
            (None, None, None) => {}
            other => panic!("{name}: Velm and sysctl disagree on whether it exists: {other:?}"),
        }
    }
}

#[test]
fn the_memory_breakdown_adds_up_to_what_is_installed() {
    let mut sampler = MemorySampler::new();
    let first = sampler.sample(sys::now(), true);
    // A second apart, as Velm reads: sooner, the kernel may hand back a copy of the first.
    std::thread::sleep(KERNEL_RATION);
    let m = sampler.sample(sys::now(), true);
    assert!(first.rates.is_none() && m.rates.is_some());
    // A running Mac always faults pages in.
    assert!(m.rates.unwrap().faults > 0.0);
    let sum = m.app + m.wired + m.compressed + m.cached + m.free + m.firmware;
    // Pages move while the kernel counts them, a few at most.
    let off = sum.abs_diff(m.total);
    assert!(off < 512 * m.page_size, "kinds add up to {sum} of {} installed", m.total);
    if m.pages.revision >= 6 {
        assert!(m.firmware > 0);
    }
}

#[test]
fn reserved_memory_is_what_no_page_list_holds() {
    let m = MemorySampler::new().sample(sys::now(), false);
    let p = &m.pages;
    if p.revision < 6 {
        return;
    }
    let listed = p.free + p.speculative + p.active + p.inactive + p.throttled + p.wired + p.compressor;
    let unlisted = m.total / m.page_size - listed;
    // The kernel's own count of the booter's pages, against installed memory less every page on
    // a list: the same pages, up to those that moved while the kernel counted.
    assert!(p.firmware.abs_diff(unlisted) < 512, "boot_stolen_count {} against {unlisted} unlisted", p.firmware);
    assert_eq!(m.firmware, p.firmware * m.page_size);
}

#[test]
fn app_and_file_pages_on_the_lists_are_the_app_and_file_pages() {
    let m = MemorySampler::new().sample(sys::now(), false);
    let p = &m.pages;
    if p.revision < 6 {
        return;
    }
    // Two ways the kernel counts the same pages: by list and kind, and by kind alone.
    let listed = p.active_internal + p.inactive_internal + p.active_external + p.inactive_external + p.speculative + p.throttled;
    assert!(listed.abs_diff(p.internal + p.external) < 512, "{listed} on the lists, {} by kind", p.internal + p.external);
    assert!((p.active_internal + p.active_external).abs_diff(p.active) < 512);
    assert!((p.inactive_internal + p.inactive_external).abs_diff(p.inactive) < 512);
}

#[test]
fn only_the_memory_page_reads_its_own_facts() {
    let mut sampler = Sampler::new();
    let closed = sampler.sample(&SamplerOptions::default());
    assert!(closed.memory.detail.is_none());
    let open = sampler.sample(&SamplerOptions { memory_detail: true, ..SamplerOptions::default() });
    assert!(open.memory.detail.is_some());
}

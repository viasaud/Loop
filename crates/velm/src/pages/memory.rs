//! The memory page: how much is in use now and over the range, where it has gone beside the apps
//! holding the most, then what says whether the Mac is short of memory: what macOS will reclaim
//! next, what compression saves, how much is in swap and how fast pages move to and from the disk.
//!
//! Every figure is the kernel's own count (`host_statistics64`, `sysctl`), in bytes from whole
//! pages; each row's tip gives its exact count.

use super::common::{kind_table, tables_below, Fact, Kind};
use super::hardware::{breakdown, exact_bytes, nearest, Space};
use super::lead::{beside_top_apps, lead, share_read, share_text, Stat};
use super::text;
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::chart::{time_label, Scale, Series, TimeChart};
use crate::ui::ctx::Ui;
use crate::ui::theme::{kind, pressure_color, subject, Color};
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::link::PageId as Page;
use velm_core::models::{MemorySnapshot, VmEvents};

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Memory);
    let m = &st.snapshot.memory;
    let total = m.total.max(1) as f64;
    // The line and the figure say the pressure: memory's hue while it is normal, amber or red
    // under it.
    let pressure = pressure_color(m.pressure);
    let points = st.series_steps(MetricKey::Memory, range, 360);
    let mut chart = TimeChart::new("memory.chart", vec![Series::new("Memory", pressure, points)], range.seconds(), st.snapshot.date);
    // Against the whole of memory: use barely moves, and a scale fitted to it would make a
    // still line look like a wall.
    chart.scale = Scale::Fixed(1.0);
    let swap_tip = swap_use(m);
    let [peak, average] = Stat::peak_average(st, MetricKey::Memory, range, share_text);
    let stats = [peak, average, Stat::new("Swap", fmt::bytes(m.swap_used), swap_tip)];
    let read = share_read(
        |_| pressure,
        |date, used| {
            // What else the history kept for that moment: the swap and the kernel's level.
            let swap = nearest(&st.series(MetricKey::Swap, range, 360), date);
            let level = nearest(&st.series(MetricKey::MemoryPressure, range, 360), date);
            moment_caption(&time_label(date, range.seconds()), used, total, swap, level)
        },
        m.used_fraction(),
        || now_caption(m),
    );
    let (lead_h, moment) = lead(ui, st, Page::Memory, chart, &stats, read, x, y, w);
    let mut cy = y + lead_h;
    cy += beside_top_apps(app, ui, AppMetric::Memory, "Memory", range, moment, x, cy, w, |ui, x, y, w| composition(ui, m, x, y, w));

    let lists = lists(m);
    let sections = [
        ("memory.compressor", "Compressor", compressor(m)),
        ("memory.swap", "Swap", swap(m)),
        ("memory.files", "File paging", file_paging(m)),
        ("memory.mac", "This Mac", this_mac(m)),
    ];
    let lists_block = |ui: &mut Ui, x: f64, y: f64, w: f64| kind_table(ui, "memory.lists", "Active and inactive memory", Some("% of RAM"), "", &lists, None, x, y, w);
    cy += tables_below(ui, x, cy, w, Some(&lists_block), &sections);
    cy - y
}

/// Where the memory has gone: one bar of the kinds in proportion, then each kind as the Apps
/// page lists an app, its tick meter and share in the bar's colour. The six kinds add up to the
/// memory installed.
fn composition(ui: &mut Ui, m: &MemorySnapshot, x: f64, y: f64, w: f64) -> f64 {
    let (kinds, parts) = composition_kinds(m);
    kind_table(ui, "memory.kind", "Breakdown", Some("% of RAM"), "", &kinds, Some(&parts), x, y, w)
}

/// The breakdown's rows, and its strip's parts: each kind but the free memory, in order.
fn composition_kinds(m: &MemorySnapshot) -> (Vec<Kind>, Vec<(f64, Color)>) {
    let p = &m.pages;
    // Before macOS 27 the kernel doesn't count the booter's pages: they are what no list holds.
    let reserved = if p.revision >= 6 { "macOS counts this figure itself" } else { "Velm works this out as what's left after everything macOS counts" };
    let kinds = [
        Space::used("App memory", m.app, subject::MEMORY.parts[0], format!("Memory apps are using, not counting data macOS can discard: {}", pages(m, p.internal.saturating_sub(p.purgeable)))),
        Space::used("Wired", m.wired, subject::MEMORY.parts[1], format!("Memory the system has locked in RAM, which can't be compressed or swapped out: {}", pages(m, p.wired))),
        Space::used("Compressed", m.compressed, subject::MEMORY.parts[2], format!("RAM used to store compressed memory: {}", pages(m, p.compressor))),
        Space::used("Cached files", m.cached, kind::RECLAIMABLE, format!("Files cached in memory and app data macOS may discard, freed whenever memory is needed: {}", pages(m, p.external + p.purgeable))),
        Space::used("Reserved", m.firmware, kind::RESERVED, format!("Memory set aside at startup, before macOS starts managing memory, and never available to apps: {}. {reserved}", pages(m, m.firmware / m.page_size.max(1)))),
        Space::free(m.free, format!("Memory not being used for anything: {}", pages(m, p.free))),
    ];
    breakdown(kinds, m.total.max(1) as f64, fmt::bytes)
}

/// The line under the figure, for the memory now.
fn now_caption(m: &MemorySnapshot) -> String {
    format!("{} of {} used · {}% available · pressure: {}", fmt::bytes(m.used()), fmt::capacity(m.total), m.available_percent, m.pressure.label().to_lowercase())
}

/// The line under the figure for a moment pointed at on the line: when, how much was used of
/// `total` bytes, and the swap and the kernel's level (the history keeps 1 − available) the
/// history kept for it, where it kept them.
fn moment_caption(when: &str, used: f64, total: f64, swap: Option<f64>, level: Option<f64>) -> String {
    let swap = swap.map(|s| format!(" · {} in swap", fmt::bytes(s as u64))).unwrap_or_default();
    let level = level.map(|p| format!(" · {:.0}% available", (1.0 - p) * 100.0)).unwrap_or_default();
    format!("{when} · {} used{swap}{level}", fmt::bytes((used * total) as u64))
}

/// The kernel's lists of pages it can reclaim, by whether they were used lately and whether they
/// hold app data or files: inactive app pages are the next compressed, inactive file pages the
/// next dropped.
fn lists(m: &MemorySnapshot) -> Vec<Kind> {
    let p = &m.pages;
    let total = m.total.max(1) as f64;
    let row = |name: &str, n: u64, color, what: &str| Kind::share(name, fmt::bytes(m.bytes(n)), format!("{what}: {}", pages(m, n)), color, m.bytes(n) as f64, total);
    if p.revision >= 6 {
        vec![
            row("Active app data", p.active_internal, subject::MEMORY.parts[0], "App data used recently"),
            row("Inactive app data", p.inactive_internal, subject::MEMORY.parts[2], "App data not used recently, first in line to be compressed"),
            row("Active files", p.active_external, kind::RECLAIMABLE, "Cached files used recently"),
            row("Inactive files", p.inactive_external, kind::RECLAIMABLE, "Cached files not used recently, first in line to be dropped"),
        ]
    } else {
        vec![
            row("Active", p.active, subject::MEMORY.parts[0], "Memory used recently"),
            row("Inactive", p.inactive, subject::MEMORY.parts[2], "Memory not used recently, first in line to be freed"),
        ]
    }
}

/// What the compressor holds, the room it takes, and how fast it works.
fn compressor(m: &MemorySnapshot) -> Vec<Fact> {
    let p = &m.pages;
    let mut f = Vec::new();
    if p.revision >= 1 {
        f.push(Fact::new("Memory compressed", fmt::bytes(m.bytes(p.in_compressor)), format!("App memory stored in compressed form, measured at its original size: {}", pages(m, p.in_compressor))));
    }
    f.push(Fact::new("RAM used", fmt::bytes(m.compressed), format!("Space the compressed memory takes up: {}", pages(m, p.compressor))));
    if p.revision >= 1 && p.compressor > 0 {
        f.push(Fact::new("Compression ratio", ratio(p.in_compressor as f64, p.compressor as f64), format!("{} compressed into {}", text::counted(p.in_compressor, "page"), fmt::count(p.compressor as i64))));
        f.push(Fact::new("RAM saved", fmt::bytes(m.bytes(p.in_compressor.saturating_sub(p.compressor))), "How much RAM compression frees up"));
    }
    f.push(per_second(m, "Compressing", |e| e.compressions, |e| e.compressions, "compressed"));
    f.push(per_second(m, "Decompressing", |e| e.decompressions, |e| e.decompressions, "decompressed"));
    f
}

/// The swap: how much is in it, how much app memory that is, and how fast pages go to and from
/// it, the surest sign memory is slowing the Mac down.
fn swap(m: &MemorySnapshot) -> Vec<Fact> {
    let p = &m.pages;
    let used = if m.swap_total == 0 { "None".to_string() } else { format!("{} of {}", fmt::bytes(m.swap_used), fmt::bytes(m.swap_total)) };
    let mut f = vec![Fact::new("In use", used, swap_use(m))];
    if p.revision >= 2 {
        let into = if p.revision >= 5 { format!(", compressed to {} on disk ({})", fmt::bytes(m.bytes(p.in_swap_files)), text::counted(p.in_swap_files, "page")) } else { String::new() };
        f.push(Fact::new("App memory in swap", fmt::bytes(m.bytes(p.swapped)), format!("App memory moved to swap, at its original size: {}{into}", pages(m, p.swapped))));
    }
    if let Some(peak) = m.detail.as_ref().and_then(|d| d.swap_peak) {
        f.push(Fact::new("Peak since startup", fmt::bytes(peak), exact_bytes(peak)));
    }
    f.push(per_second(m, "Swapping in", |e| e.swapins, |e| e.swapins, "swapped in"));
    f.push(per_second(m, "Swapping out", |e| e.swapouts, |e| e.swapouts, "swapped out"));
    f
}

/// Pages read in from files and written back to them, a second: apps' files being loaded, and
/// what macOS had to drop from the cache coming back.
fn file_paging(m: &MemorySnapshot) -> Vec<Fact> {
    vec![
        per_second(m, "Read from files", |e| e.pageins, |e| e.pageins, "read"),
        per_second(m, "Written to files", |e| e.pageouts, |e| e.pageouts, "written"),
    ]
}

/// What this Mac allows: how much memory the GPU may hold, which caps a model run on it, and
/// whether memory tagging guards it.
fn this_mac(m: &MemorySnapshot) -> Vec<Fact> {
    let mut f = Vec::new();
    if let Some(mb) = m.detail.as_ref().and_then(|d| d.gpu_wire_limit_mb) {
        let value = if mb == 0 { "Set by macOS".to_string() } else { fmt::bytes(mb << 20) };
        let tip = if mb == 0 { "The most memory the GPU can use, which limits how large a model it can run".to_string() } else { format!("{} MB: the most memory the GPU can use, which limits how large a model it can run", fmt::count(mb as i64)) };
        f.push(Fact::new("GPU memory limit", value, tip));
    }
    if m.pages.revision >= 3 && m.pages.tag_storage > 0 {
        let tip = format!("{} is set aside for tags that catch memory-safety bugs", fmt::bytes(m.bytes(m.pages.tag_storage)));
        f.push(Fact::new("Memory tagging", "On", tip));
    }
    f
}

/// A count of pages a second as bytes a second, with the exact pages and the total since
/// startup on hover, `done` saying what happened to them ("read in").
fn per_second(m: &MemorySnapshot, name: &str, rate: fn(&VmEvents<f64>) -> f64, count: fn(&VmEvents<u64>) -> u64, done: &str) -> Fact {
    let since = count(&m.pages.events);
    match m.rates.as_ref().map(rate) {
        Some(r) => Fact::new(name, fmt::rate(r * m.page_size as f64), format!("{} per second. {} {done} since startup", if r == 1.0 { "1 page".to_string() } else { format!("{} pages", fmt::trimmed(r)) }, pages(m, since))),
        None => Fact::new(name, "—", format!("{} {done} since startup", pages(m, since))),
    }
}

/// A count of pages, then what it comes to in bytes, exactly.
fn pages(m: &MemorySnapshot, n: u64) -> String {
    format!("{} of {} ({})", text::counted(n, "page"), fmt::bytes(m.page_size), exact_bytes(m.bytes(n)))
}

/// The swap in use out of what is allocated, to the byte.
fn swap_use(m: &MemorySnapshot) -> String {
    format!("{} in use, out of {} allocated", exact_bytes(m.swap_used), exact_bytes(m.swap_total))
}

/// How many times larger `a` is than `b`.
fn ratio(a: f64, b: f64) -> String {
    format!("{:.2}×", a / b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::common::percent_text;
    use velm_core::memory::add_kinds;
    use velm_core::models::{MemoryDetail, MemoryPressure, VmPages};

    const PAGE: u64 = 16384;

    /// A 24 GB Mac with no reading in yet.
    fn mac() -> MemorySnapshot {
        MemorySnapshot { total: 24 << 30, page_size: PAGE, ..Default::default() }
    }

    /// This Mac as it was read once on macOS 27: its page lists add up to what is installed.
    fn read() -> MemorySnapshot {
        let mut m = mac();
        m.pages = VmPages {
            revision: 6,
            free: 27_277,
            speculative: 865,
            active: 609_871,
            inactive: 609_709,
            wired: 212_920,
            compressor: 53_509,
            purgeable: 18_374,
            internal: 536_785,
            external: 683_660,
            in_compressor: 141_574,
            firmware: 58_713,
            ..Default::default()
        };
        let p = m.pages.clone();
        add_kinds(&mut m, &p);
        m
    }

    fn names(facts: &[Fact]) -> Vec<&str> {
        facts.iter().map(|f| f.name.as_str()).collect()
    }

    fn value<'a>(facts: &'a [Fact], name: &str) -> &'a str {
        &facts.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no row {name}")).value
    }

    fn tip<'a>(facts: &'a [Fact], name: &str) -> &'a str {
        &facts.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no row {name}")).tip
    }

    // MARK: Words and numbers

    #[test]
    fn page_counts_are_written_to_the_byte() {
        let m = mac();
        assert_eq!(pages(&m, 140_968), "140,968 pages of 16 KB (2,309,619,712 bytes)");
        assert_eq!(pages(&m, 0), "0 pages of 16 KB (0 bytes)");
        assert_eq!(pages(&m, 1), "1 page of 16 KB (16,384 bytes)");
        assert_eq!(ratio(2_309_619_712.0, 874_119_168.0), "2.64×");
        assert_eq!(ratio(1.0, 1.0), "1.00×");
    }

    #[test]
    fn rates_are_pages_a_second_in_bytes() {
        let mut m = mac();
        m.pages.events.pageins = 1000;
        // Before a second reading there is no rate, never a zero standing in for one.
        let none = per_second(&m, "In", |r| r.pageins, |c| c.pageins, "read in");
        assert_eq!((none.value.as_str(), none.tip.as_str()), ("—", "1,000 pages of 16 KB (16,384,000 bytes) read in since startup"));
        m.rates = Some(VmEvents { pageins: 2.0, ..Default::default() });
        let f = per_second(&m, "In", |r| r.pageins, |c| c.pageins, "read in");
        assert_eq!(f.value, "32 KB/s");
        assert_eq!(f.tip, "2 pages per second. 1,000 pages of 16 KB (16,384,000 bytes) read in since startup");
        m.rates = Some(VmEvents { pageins: 1.0, ..Default::default() });
        assert!(per_second(&m, "In", |r| r.pageins, |c| c.pageins, "read in").tip.starts_with("1 page per second. "));
        // Half a page a second is said as what it is, not rounded to a page.
        m.rates = Some(VmEvents { pageins: 0.5, ..Default::default() });
        assert_eq!(per_second(&m, "In", |r| r.pageins, |c| c.pageins, "read in").value, "8 KB/s");
    }

    #[test]
    fn the_caption_says_use_pressure_and_the_kernels_level() {
        let mut m = read();
        m.available_percent = 82;
        m.pressure = MemoryPressure::Warning;
        assert_eq!(now_caption(&m), format!("{} of 24 GB used · 82% available · pressure: warning", fmt::bytes(m.used())));
    }

    #[test]
    fn a_moment_on_the_line_says_what_the_history_kept_for_it() {
        let total = (24u64 << 30) as f64;
        assert_eq!(moment_caption("14:02", 0.5, total, Some((960u64 << 20) as f64), Some(0.18)), "14:02 · 12.00 GB used · 960.0 MB in swap · 82% available");
        // A moment the history kept neither for says only what it has.
        assert_eq!(moment_caption("14:02", 0.25, total, None, None), "14:02 · 6.00 GB used");
    }

    // MARK: Breakdown and lists

    #[test]
    fn the_breakdown_lists_the_six_kinds_and_adds_up() {
        let m = read();
        let (kinds, parts) = composition_kinds(&m);
        let names: Vec<&str> = kinds.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(names, ["App memory", "Wired", "Compressed", "Cached files", "Reserved", "Free"]);
        let bytes = [m.app, m.wired, m.compressed, m.cached, m.firmware, m.free];
        assert_eq!(bytes.iter().sum::<u64>(), m.total, "the kinds are all of memory");
        assert_eq!(bytes, [518_411 * PAGE, 212_920 * PAGE, 53_509 * PAGE, 702_034 * PAGE, 58_713 * PAGE, 27_277 * PAGE]);
        for (k, b) in kinds.iter().zip(bytes) {
            assert_eq!(k.amount, fmt::bytes(b), "{}", k.name);
            assert_eq!(k.figure.text, percent_text(b as f64 / m.total as f64 * 100.0), "{}", k.name);
            assert!(k.tip.contains(&exact_bytes(b)), "{} names its exact bytes: {}", k.name, k.tip);
        }
        let shares: f64 = kinds.iter().map(|k| k.figure.fraction).sum();
        assert!((shares - 1.0).abs() < 1e-12);
        // The strip lights every kind but the free memory, in the rows' order.
        assert_eq!(parts.len(), 5);
        assert!((parts.iter().map(|p| p.0).sum::<f64>() - (1.0 - m.free as f64 / m.total as f64)).abs() < 1e-12);
        assert_eq!(parts.iter().map(|p| p.1).collect::<Vec<_>>(), [subject::MEMORY.parts[0], subject::MEMORY.parts[1], subject::MEMORY.parts[2], kind::RECLAIMABLE, kind::RESERVED]);
    }

    #[test]
    fn reserved_memory_says_where_its_figure_comes_from() {
        let mut m = read();
        assert!(composition_kinds(&m).0[4].tip.ends_with(" bytes). macOS counts this figure itself"));
        // Before macOS 27 it is worked out, not counted.
        m.pages.revision = 5;
        assert!(composition_kinds(&m).0[4].tip.ends_with(" bytes). Velm works this out as what's left after everything macOS counts"));
    }

    #[test]
    fn the_page_lists_split_by_kind_on_macos_27() {
        let mut m = mac();
        m.pages.revision = 6;
        m.pages.active_internal = 65_536;
        m.pages.inactive_internal = 32_768;
        m.pages.active_external = 16_384;
        m.pages.inactive_external = 8_192;
        let rows = lists(&m);
        let names: Vec<&str> = rows.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(names, ["Active app data", "Inactive app data", "Active files", "Inactive files"]);
        let amounts: Vec<&str> = rows.iter().map(|k| k.amount.as_str()).collect();
        assert_eq!(amounts, ["1.00 GB", "512.0 MB", "256.0 MB", "128.0 MB"]);
        assert_eq!(rows[0].figure.text, percent_text(100.0 / 24.0));
        assert!(rows[1].tip.starts_with("App data not used recently, first in line to be compressed: ") && rows[1].tip.ends_with(&pages(&m, 32_768)));
        // Read-ahead pages are counted, but not listed: no one acts on them.
        assert!(!names.contains(&"Read ahead"));
        // An older macOS only says active and inactive.
        m.pages.revision = 5;
        let older: Vec<String> = lists(&m).into_iter().map(|k| k.name).collect();
        assert_eq!(older, ["Active", "Inactive"]);
    }

    // MARK: Sections

    #[test]
    fn the_compressor_says_what_it_holds_in_what_room() {
        let mut m = read();
        let f = compressor(&m);
        assert_eq!(names(&f), ["Memory compressed", "RAM used", "Compression ratio", "RAM saved", "Compressing", "Decompressing"]);
        assert_eq!(value(&f, "Memory compressed"), fmt::bytes(141_574 * PAGE));
        assert_eq!(value(&f, "RAM used"), fmt::bytes(53_509 * PAGE));
        assert_eq!(value(&f, "Compression ratio"), "2.65×");
        assert_eq!(value(&f, "RAM saved"), fmt::bytes((141_574 - 53_509) * PAGE));
        assert_eq!(value(&f, "Compressing"), "—");
        // An empty compressor has no ratio rather than a division by nothing.
        m.pages.compressor = 0;
        assert_eq!(names(&compressor(&m)), ["Memory compressed", "RAM used", "Compressing", "Decompressing"]);
        // A kernel too old to count what it holds says only the room it takes.
        m.pages.revision = 0;
        m.pages.compressor = 53_509;
        assert_eq!(names(&compressor(&m)), ["RAM used", "Compressing", "Decompressing"]);
    }

    #[test]
    fn swap_says_none_when_there_is_none() {
        assert_eq!(value(&swap(&mac()), "In use"), "None");
    }

    #[test]
    fn swap_says_its_use_what_of_app_memory_it_holds_and_how_fast_it_moves() {
        let mut m = read();
        m.swap_used = 1_006_764_032;
        m.swap_total = 2 << 30;
        m.pages.swapped = 123_197;
        m.pages.in_swap_files = 60_824;
        m.detail = Some(MemoryDetail { swap_peak: Some(1_015_152_640), ..Default::default() });
        let f = swap(&m);
        assert_eq!(names(&f), ["In use", "App memory in swap", "Peak since startup", "Swapping in", "Swapping out"]);
        assert_eq!(value(&f, "In use"), format!("{} of 2.00 GB", fmt::bytes(1_006_764_032)));
        assert_eq!(value(&f, "App memory in swap"), fmt::bytes(123_197 * PAGE));
        assert!(tip(&f, "App memory in swap").contains(&format!("compressed to {} on disk (60,824 pages)", fmt::bytes(60_824 * PAGE))));
        assert_eq!(value(&f, "Peak since startup"), fmt::bytes(1_015_152_640));
        assert_eq!([value(&f, "Swapping in"), value(&f, "Swapping out")], ["—", "—"]);
        m.rates = Some(VmEvents { swapins: 3.0, swapouts: 64.0, ..Default::default() });
        let f = swap(&m);
        assert_eq!([value(&f, "Swapping in"), value(&f, "Swapping out")], ["48 KB/s", "1.0 MB/s"]);
        // Without the memory page's own reading, no peak.
        m.detail = None;
        assert!(!names(&swap(&m)).contains(&"Peak since startup"));
        // Revision 2 counts app memory in swap but not the swap it takes; revision 1 neither.
        m.pages.revision = 2;
        assert!(!tip(&swap(&m), "App memory in swap").contains("compressed to"));
        m.pages.revision = 1;
        assert!(!names(&swap(&m)).contains(&"App memory in swap"));
    }

    #[test]
    fn file_paging_is_pages_read_in_and_written_out_a_second() {
        let mut m = read();
        let f = file_paging(&m);
        assert_eq!(names(&f), ["Read from files", "Written to files"]);
        assert!(f.iter().all(|r| r.value == "—"), "no rates before a second reading");
        m.rates = Some(VmEvents { pageins: 1.0, pageouts: 2.0, ..Default::default() });
        let values: Vec<String> = file_paging(&m).into_iter().map(|r| r.value).collect();
        assert_eq!(values, ["16 KB/s", "32 KB/s"]);
    }

    #[test]
    fn this_mac_says_the_gpus_limit_and_whether_memory_is_tagged() {
        let mut m = read();
        assert!(this_mac(&m).is_empty(), "nothing read for it and no tag storage");
        m.detail = Some(MemoryDetail { gpu_wire_limit_mb: Some(0), ..Default::default() });
        assert_eq!(value(&this_mac(&m), "GPU memory limit"), "Set by macOS");
        m.detail = Some(MemoryDetail { gpu_wire_limit_mb: Some(8192), ..Default::default() });
        assert_eq!(value(&this_mac(&m), "GPU memory limit"), "8.00 GB");
        m.pages.tag_storage = 49_152;
        let f = this_mac(&m);
        assert_eq!(names(&f), ["GPU memory limit", "Memory tagging"]);
        assert_eq!(value(&f, "Memory tagging"), "On");
        assert!(tip(&f, "Memory tagging").contains(&fmt::bytes(49_152 * PAGE)));
        // A kernel too old to count tag storage says nothing of it.
        m.pages.revision = 2;
        assert_eq!(names(&this_mac(&m)), ["GPU memory limit"]);
    }
}

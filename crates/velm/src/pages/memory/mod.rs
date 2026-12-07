//! The memory page, in the shared kit's cards. Top to bottom:
//!
//! - the usage: how much is used, how much macOS says is available, and the swap, as a sheet of
//!   figures, then a chart of ticks over the range, the range's average and peak in the foot.
//!   Pointed at, the chart's moment fills the figures and the apps;
//! - where the memory has gone: the six kinds as one strip in proportion, then each kind's size;
//! - the kernel's lists of pages it can reclaim, active and inactive, with how fast files are read
//!   in and written back;
//! - the compressor and the swap side by side: what each holds and how fast pages move through;
//! - the apps holding the most, now, over the range, or in the minute pointed at.
//!
//! Every figure is the kernel's own count (`host_statistics64`, `sysctl`), in bytes from whole
//! pages; each figure's tip gives its exact count.

use crate::kit::{breakdown, buckets, card, even_columns, exact_bytes, foot_ends, nearest, page_title, pair, past, range_tabs, row_columns, sheet, share_text, split_unit, stack, tick_chart, tick_count, words, Card, Fact, Half, Kind, Mark, Row, SheetCell, Space, Stat, GUTTER, MAX_W, TICK_H, TRACK};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::chart::time_label;
use crate::ui::ctx::Ui;
use crate::ui::theme::palette::PARTS;
use crate::ui::theme::{pressure_color, text, Color};
use std::cell::Cell as Slot;
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::models::{MemorySnapshot, VmEvents};
use crate::pages::page::{Group, Page, Reads};
use velm_core::link::PageId;

pub mod fake;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    figure: |st| velm_core::format::percent(st.snapshot.memory.used_fraction()),
    reads: Reads { memory_detail: true, ..Reads::NONE },
    explains: |alert| alert.starts_with("growth.") || alert.starts_with("memory"),
    ..Page::new(PageId::Memory, "Memory", "memorychip", Group::Hardware, render)
};

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let made_up = fake::memory();
    let m = made_up.as_ref().unwrap_or(&st.snapshot.memory);
    let w = w.min(MAX_W);
    let mut cy = y + page_title(ui, PAGE.title, x, y, w) + GUTTER;
    let (use_h, moment) = use_card(app, ui, m, x, cy, w);
    cy += use_h + GUTTER;
    // Before the first reading there is nothing to break down.
    if m.total > 0 {
        cy += breakdown_card(ui, m, x, cy, w) + GUTTER;
        cy += lists_card(ui, m, x, cy, w) + GUTTER;
        let halves: [Half; 2] = [
            Box::new(|ui: &mut Ui, x, y, w, h| facts_card(ui, "Compressor", &compressor(m), x, y, w, h)),
            Box::new(|ui: &mut Ui, x, y, w, h| facts_card(ui, "Swap", &swap(m), x, y, w, h)),
        ];
        cy += pair(ui, &halves, x, cy, w) + GUTTER;
    }
    cy += past::apps_card(app, ui, "memory", AppMetric::Memory, st.chart_range(PageId::Memory), moment, x, cy, w);
    cy - y
}

// MARK: Usage

/// The chart's height, the row for its top's figure included.
const CHART_H: f64 = 96.0;
/// The narrowest a figure's cell gets before a sheet takes another row.
const CELL_MIN: f64 = 128.0;

/// The usage card: its figures, the chart and the foot. Returns its height and the moment pointed
/// at on the chart.
fn use_card(app: &App, ui: &mut Ui, m: &MemorySnapshot, x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    let st = &app.store;
    let range = st.chart_range(PageId::Memory);
    let ranges = st.page_ranges(PageId::Memory);
    let (window, end) = (range.seconds(), st.snapshot.date);
    let [peak, average] = Stat::peak_average(st, MetricKey::Memory, range, share_text);
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        range_tabs(ui, PageId::Memory, &ranges, right, mid - 16.0, range);
    };
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        foot_ends(ui, [("memory.average", "Average", &average.value, average.tip.as_deref()), ("memory.peak", "Peak", &peak.value, peak.tip.as_deref())], x, y, w);
    };
    let mut head = Card::new("memorychip", "Usage").badge().foot(&foot);
    if ranges.len() > 1 {
        head = head.control(&control);
    }
    let ink = pressure_color(m.pressure);
    let moment = Slot::new(None);
    let h = card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let n = tick_count(w);
        let start = end - window;
        let points = st.series_steps(MetricKey::Memory, range, n * 4);
        let used = buckets(&points, start, end, n);
        // Against the whole of memory: use barely moves, and a scale fitted to it would make a
        // still line look like a wall.
        let columns: Vec<_> = used.iter().map(|u| u.map(|u| vec![(u, ink)])).collect();

        // The figures' height is the same at any moment, so the chart under them is drawn first
        // and they can show the moment it is pointed at.
        let now = Reading::now(m);
        let cols = even_columns(3, w, CELL_MIN);
        let chart_y = y + ui.measure(|ui| sheet(ui, &use_cells(m, &now), cols, x, y, w)) + 16.0;
        let pointed = tick_chart(ui, "memory.chart", &columns, "100%", x, chart_y, w, CHART_H);
        // The moment a column stands for is its last reading, so the apps of that minute are found.
        let at = pointed.and_then(|i| {
            let column_end = start + (i + 1) as f64 * window / n as f64;
            points.iter().rev().find(|p| p.date < column_end).map(|p| p.date)
        });
        if !ui.dry() {
            moment.set(at);
        }
        past::axis(ui, window, end, x, chart_y + CHART_H, w);
        let shown = match (pointed, at) {
            (Some(i), Some(date)) => Reading {
                when: Some(time_label(date, window)),
                used: used[i],
                available: nearest(&st.series(MetricKey::MemoryPressure, range, 360), date).map(|p| 1.0 - p),
                swap: nearest(&st.series(MetricKey::Swap, range, 360), date),
            },
            _ => now,
        };
        sheet(ui, &use_cells(m, &shown), cols, x, y, w);
        chart_y + CHART_H + 26.0 - y
    });
    (h, moment.get())
}

/// What the use card's figures show: now, or a moment the history kept.
struct Reading {
    /// When the moment was, for one pointed at on the chart.
    when: Option<String>,
    /// The share of memory used (0 to 1), where it was read.
    used: Option<f64>,
    /// The share macOS said was available (0 to 1), where it was kept.
    available: Option<f64>,
    /// The bytes in swap, where they were kept.
    swap: Option<f64>,
}

impl Reading {
    fn now(m: &MemorySnapshot) -> Reading {
        let read = m.total > 0;
        Reading { when: None, used: read.then(|| m.used_fraction()), available: read.then_some(m.available_percent as f64 / 100.0), swap: read.then_some(m.swap_used as f64) }
    }
}

/// The use card's figures: what is used (its label saying when, at a moment pointed at), what
/// macOS says is available, in the pressure's colour, and the swap. Tips only for now: the
/// history keeps no more of a moment than its figures.
fn use_cells(m: &MemorySnapshot, r: &Reading) -> Vec<SheetCell> {
    let ink = pressure_color(m.pressure);
    let total = m.total.max(1) as f64;
    let live = r.when.is_none();
    let mut used = SheetCell::new(r.when.as_deref().unwrap_or("Used"), vec![reading(&r.used.map_or("—".into(), |u| fmt::bytes((u * total) as u64)))]);
    used.meter = Some(vec![(r.used.unwrap_or(0.0) * 100.0, ink)]);
    used.tip = r.used.map(|u| if live { format!("{} of {}: app memory, wired and compressed. {}", share_text(u), fmt::capacity(m.total), exact_bytes(m.used())) } else { format!("{} of RAM", share_text(u)) });
    let mut available = SheetCell::new("Available", vec![reading(&r.available.map_or("—".into(), |a| format!("{:.0}%", a * 100.0)))]);
    available.ink = if live { ink } else { available.ink };
    available.meter = Some(vec![(r.available.unwrap_or(0.0) * 100.0, crate::ui::theme::palette::GRAY_8)]);
    available.tip = (live && r.available.is_some()).then(|| format!("How much memory macOS says it can hand out without slowing down. Memory pressure is {}", m.pressure.label().to_lowercase()));
    let mut swap = SheetCell::new("Swap", vec![reading(&r.swap.map_or("—".into(), |s| fmt::bytes(s as u64)))]);
    swap.tip = (live && r.swap.is_some()).then(|| swap_use(m));
    vec![used, available, swap]
}

/// A reading as a cell's figure: its number and its unit, or words alone, set as a number.
fn reading(text: &str) -> (String, String) {
    match split_unit(text) {
        (n, _) if n.is_empty() => (text.to_string(), String::new()),
        split => split,
    }
}

// MARK: Where it has gone

/// The breakdown: the six kinds in one strip, in proportion, then each kind's size beside its
/// colour, in two columns. The kinds add up to the memory installed.
fn breakdown_card(ui: &mut Ui, m: &MemorySnapshot, x: f64, y: f64, w: f64) -> f64 {
    let (kinds, parts) = composition_kinds(m);
    let total = fmt::capacity(m.total);
    let control = |ui: &mut Ui, right: f64, mid: f64| crate::kit::aside(ui, text::MUTED, &total, right, mid);
    let head = Card::plain("Breakdown").control(&control);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let strip: Vec<(f64, Color)> = parts.iter().map(|(f, c)| (f * 100.0, *c)).collect();
        stack(ui, x, y + 16.0, w, TICK_H, &strip);
        let rows_y = y + 16.0 + TICK_H + 10.0;
        let rows = kinds
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let mut row = Row::new(format!("memory.kind.{}", k.name), &k.name, k.amount.clone()).tip(format!("{} of RAM. {}", k.figure.text, k.tip));
                row.mark = Mark::Swatch(parts.get(i).map_or(TRACK, |p| p.1));
                row
            })
            .collect();
        rows_y + row_columns(ui, rows, x, rows_y, w) - y
    })
}

/// The breakdown's rows, and its strip's parts: each kind but the free memory, in order.
fn composition_kinds(m: &MemorySnapshot) -> (Vec<Kind>, Vec<(f64, Color)>) {
    let p = &m.pages;
    // Before macOS 27 the kernel doesn't count the booter's pages: they are what no list holds.
    let reserved = if p.revision >= 6 { "macOS counts this figure itself" } else { "Velm works this out as what's left after everything macOS counts" };
    let kinds = [
        Space::used("App memory", m.app, PARTS[0], format!("Memory apps are using, not counting data macOS can discard: {}", pages(m, p.internal.saturating_sub(p.purgeable)))),
        Space::used("Wired", m.wired, PARTS[1], format!("Memory the system has locked in RAM, which can't be compressed or swapped out: {}", pages(m, p.wired))),
        Space::used("Compressed", m.compressed, PARTS[2], format!("RAM used to store compressed memory: {}", pages(m, p.compressor))),
        Space::used("Cached files", m.cached, PARTS[3], format!("Files cached in memory and app data macOS may discard, freed whenever memory is needed: {}", pages(m, p.external + p.purgeable))),
        Space::used("Reserved", m.firmware, PARTS[4], format!("Memory set aside at startup, before macOS starts managing memory, and never available to apps: {}. {reserved}", pages(m, m.firmware / m.page_size.max(1)))),
        Space::free(m.free, format!("Memory not being used for anything: {}", pages(m, p.free))),
    ];
    breakdown(kinds, m.total.max(1) as f64, fmt::bytes)
}

// MARK: Lists

/// The lists of pages the kernel can reclaim, each its size and its share of RAM in its kind's
/// colour, and in the foot how fast pages are read in from files and written back to them.
fn lists_card(ui: &mut Ui, m: &MemorySnapshot, x: f64, y: f64, w: f64) -> f64 {
    let [read, written] = file_paging(m);
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        foot_ends(ui, [("memory.read", &read.name, &read.value, Some(&read.tip)), ("memory.written", &written.name, &written.value, Some(&written.tip))], x, y, w);
    };
    let head = Card::plain("Active and inactive").foot(&foot);
    let cells: Vec<SheetCell> = lists(m)
        .into_iter()
        .map(|k| {
            let mut c = SheetCell::new(k.name, vec![split_unit(&k.amount)]);
            c.meter = Some(vec![(k.figure.fraction * 100.0, k.figure.color)]);
            c.tip = Some(format!("{} of RAM. {}", k.figure.text, k.tip));
            c
        })
        .collect();
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| sheet(ui, &cells, even_columns(cells.len(), w, CELL_MIN), x, y, w))
}

/// A card of figures under its name, in two columns, at least `min_h` tall to match its pair.
fn facts_card(ui: &mut Ui, name: &str, facts: &[Fact], x: f64, y: f64, w: f64, min_h: f64) -> f64 {
    let cells: Vec<SheetCell> = facts
        .iter()
        .map(|f| {
            let mut c = SheetCell::new(&f.name, vec![reading(&f.value)]);
            c.tip = Some(f.tip.clone());
            c
        })
        .collect();
    card(ui, &Card::plain(name), x, y, w, min_h, |ui, x, y, w| sheet(ui, &cells, 2, x, y, w))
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
            row("Active app data", p.active_internal, PARTS[0], "App data used recently"),
            row("Inactive app data", p.inactive_internal, PARTS[0], "App data not used recently, first in line to be compressed"),
            row("Active files", p.active_external, PARTS[3], "Cached files used recently"),
            row("Inactive files", p.inactive_external, PARTS[3], "Cached files not used recently, first in line to be dropped"),
        ]
    } else {
        vec![
            row("Active", p.active, PARTS[0], "Memory used recently"),
            row("Inactive", p.inactive, PARTS[0], "Memory not used recently, first in line to be freed"),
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
        f.push(Fact::new("Compression ratio", ratio(p.in_compressor as f64, p.compressor as f64), format!("{} compressed into {}", words::counted(p.in_compressor, "page"), fmt::count(p.compressor as i64))));
        f.push(Fact::new("RAM saved", fmt::bytes(m.bytes(p.in_compressor.saturating_sub(p.compressor))), "How much RAM compression frees up"));
    }
    f.push(page_rate(m, "Compressing", |e| e.compressions, |e| e.compressions, "compressed"));
    f.push(page_rate(m, "Decompressing", |e| e.decompressions, |e| e.decompressions, "decompressed"));
    f
}

/// The swap: how much is in it, how much app memory that is, and how fast pages go to and from
/// it, the surest sign memory is slowing the Mac down.
fn swap(m: &MemorySnapshot) -> Vec<Fact> {
    let p = &m.pages;
    let mut f = vec![Fact::new("In use", fmt::bytes(m.swap_used), exact_bytes(m.swap_used)), Fact::new("Allocated", fmt::bytes(m.swap_total), format!("Swap files on the startup disk, which macOS adds and removes as needed: {}", exact_bytes(m.swap_total)))];
    if p.revision >= 2 {
        let into = if p.revision >= 5 { format!(", compressed to {} on disk ({})", fmt::bytes(m.bytes(p.in_swap_files)), words::counted(p.in_swap_files, "page")) } else { String::new() };
        f.push(Fact::new("App memory in swap", fmt::bytes(m.bytes(p.swapped)), format!("App memory moved to swap, at its original size: {}{into}", pages(m, p.swapped))));
    }
    // Read only while this page is open, so it may not be in yet: a dash holds its place.
    f.push(match m.detail.as_ref().and_then(|d| d.swap_peak) {
        Some(peak) => Fact::new("Peak since startup", fmt::bytes(peak), exact_bytes(peak)),
        None => Fact::new("Peak since startup", "—", "Not read yet"),
    });
    f.push(page_rate(m, "Swapping in", |e| e.swapins, |e| e.swapins, "swapped in"));
    f.push(page_rate(m, "Swapping out", |e| e.swapouts, |e| e.swapouts, "swapped out"));
    f
}

/// Pages read in from files and written back to them, a second: apps' files being loaded, and
/// what macOS had to drop from the cache coming back.
fn file_paging(m: &MemorySnapshot) -> [Fact; 2] {
    [
        page_rate(m, "Read from files", |e| e.pageins, |e| e.pageins, "read"),
        page_rate(m, "Written to files", |e| e.pageouts, |e| e.pageouts, "written"),
    ]
}

/// A count of pages a second as bytes a second, with the exact pages and the total since
/// startup on hover, `done` saying what happened to them ("read in").
fn page_rate(m: &MemorySnapshot, name: &str, rate: fn(&VmEvents<f64>) -> f64, count: fn(&VmEvents<u64>) -> u64, done: &str) -> Fact {
    let since = count(&m.pages.events);
    match m.rates.as_ref().map(rate) {
        Some(r) => Fact::new(name, fmt::rate(r * m.page_size as f64), format!("{} per second. {} {done} since startup", if r == 1.0 { "1 page".to_string() } else { format!("{} pages", fmt::trimmed(r)) }, pages(m, since))),
        None => Fact::new(name, "—", format!("{} {done} since startup", pages(m, since))),
    }
}

/// A count of pages, then what it comes to in bytes, exactly.
fn pages(m: &MemorySnapshot, n: u64) -> String {
    format!("{} of {} ({})", words::counted(n, "page"), fmt::bytes(m.page_size), exact_bytes(m.bytes(n)))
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
    use crate::kit::percent_text;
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
        let none = page_rate(&m, "In", |r| r.pageins, |c| c.pageins, "read in");
        assert_eq!((none.value.as_str(), none.tip.as_str()), ("—", "1,000 pages of 16 KB (16,384,000 bytes) read in since startup"));
        m.rates = Some(VmEvents { pageins: 2.0, ..Default::default() });
        let f = page_rate(&m, "In", |r| r.pageins, |c| c.pageins, "read in");
        assert_eq!(f.value, "32 KB/s");
        assert_eq!(f.tip, "2 pages per second. 1,000 pages of 16 KB (16,384,000 bytes) read in since startup");
        m.rates = Some(VmEvents { pageins: 1.0, ..Default::default() });
        assert!(page_rate(&m, "In", |r| r.pageins, |c| c.pageins, "read in").tip.starts_with("1 page per second. "));
        // Half a page a second is said as what it is, not rounded to a page.
        m.rates = Some(VmEvents { pageins: 0.5, ..Default::default() });
        assert_eq!(page_rate(&m, "In", |r| r.pageins, |c| c.pageins, "read in").value, "8 KB/s");
    }

    #[test]
    fn a_reading_with_no_number_is_set_whole() {
        assert_eq!(reading("12.72 GB"), ("12.72".to_string(), "GB".to_string()));
        assert_eq!(reading("2.52×"), ("2.52".to_string(), "×".to_string()));
        assert_eq!(reading("—"), ("—".to_string(), String::new()));
    }

    fn figures(cells: &[SheetCell]) -> Vec<String> {
        cells.iter().map(|c| c.figure.iter().map(|(n, u)| format!("{n}{u}")).collect()).collect()
    }

    #[test]
    fn the_use_figures_say_used_available_and_swap_now() {
        let mut m = read();
        m.available_percent = 82;
        m.pressure = MemoryPressure::Warning;
        m.swap_used = 1 << 30;
        let cells = use_cells(&m, &Reading::now(&m));
        assert_eq!(cells.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Used", "Available", "Swap"]);
        assert_eq!(figures(&cells), [fmt::bytes(m.used()).replace(' ', ""), "82%".into(), "1.00GB".into()]);
        // The pressure colours what is available, and its tip names it.
        assert_eq!(cells[1].ink, pressure_color(MemoryPressure::Warning));
        assert!(cells[1].tip.as_deref().unwrap().ends_with("Memory pressure is warning"));
    }

    #[test]
    fn a_moment_shows_what_the_history_kept_and_no_more() {
        let m = read();
        let at = Reading { when: Some("14:02".into()), used: Some(0.5), available: Some(0.82), swap: None };
        let cells = use_cells(&m, &at);
        assert_eq!(cells[0].label, "14:02");
        assert_eq!(figures(&cells), ["12.00GB", "82%", "—"]);
        assert_eq!(cells[0].tip.as_deref(), Some("50.00% of RAM"));
        // Tips speak for now only: the swap the history didn't keep has none.
        assert!(cells[1].tip.is_none() && cells[2].tip.is_none());
    }

    #[test]
    fn before_the_first_reading_the_figures_are_dashes() {
        let m = MemorySnapshot::default();
        let cells = use_cells(&m, &Reading::now(&m));
        assert_eq!(figures(&cells), ["—", "—", "—"]);
        assert!(cells.iter().all(|c| c.tip.is_none()));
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
        assert_eq!(parts.iter().map(|p| p.1).collect::<Vec<_>>(), [PARTS[0], PARTS[1], PARTS[2], PARTS[3], PARTS[4]]);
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
    fn swap_says_nothing_is_in_use_when_there_is_none() {
        let f = swap(&mac());
        assert_eq!([value(&f, "In use"), value(&f, "Allocated")], ["0 B", "0 B"]);
    }

    #[test]
    fn swap_says_its_use_what_of_app_memory_it_holds_and_how_fast_it_moves() {
        let mut m = read();
        m.swap_used = 1_006_764_032;
        m.swap_total = 2 << 30;
        m.pages.swapped = 123_197;
        m.pages.in_swap_files = 60_824;
        m.detail = Some(MemoryDetail { swap_peak: Some(1_015_152_640) });
        let f = swap(&m);
        assert_eq!(names(&f), ["In use", "Allocated", "App memory in swap", "Peak since startup", "Swapping in", "Swapping out"]);
        assert_eq!([value(&f, "In use"), value(&f, "Allocated")], [fmt::bytes(1_006_764_032).as_str(), "2.00 GB"]);
        assert_eq!(value(&f, "App memory in swap"), fmt::bytes(123_197 * PAGE));
        assert!(tip(&f, "App memory in swap").contains(&format!("compressed to {} on disk (60,824 pages)", fmt::bytes(60_824 * PAGE))));
        assert_eq!(value(&f, "Peak since startup"), fmt::bytes(1_015_152_640));
        assert_eq!([value(&f, "Swapping in"), value(&f, "Swapping out")], ["—", "—"]);
        m.rates = Some(VmEvents { swapins: 3.0, swapouts: 64.0, ..Default::default() });
        let f = swap(&m);
        assert_eq!([value(&f, "Swapping in"), value(&f, "Swapping out")], ["48 KB/s", "1.0 MB/s"]);
        // Before the memory page's own reading, a dash keeps the peak's place.
        m.detail = None;
        assert_eq!(value(&swap(&m), "Peak since startup"), "—");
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
}

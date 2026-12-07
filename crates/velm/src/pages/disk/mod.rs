//! The disk page, in the shared kit's cards. Top to bottom:
//!
//! - the activity: how fast the drives are reading and writing and how long their requests take,
//!   as a sheet of figures, then the range as a chart of ticks with reads climbing from its middle
//!   and writes hanging from it, and in the foot what has moved since Velm opened and the range's
//!   peak. Pointed at, the chart's moment fills the figures and the apps;
//! - where the startup disk's space has gone: its kinds as one strip in proportion, then each
//!   kind's size;
//! - any other volumes mounted, each its free space and how full it is;
//! - with more than one drive attached, what is moving through each;
//! - the startup drive's own health log: how warm and how worn it is and its lifetime counts,
//!   then any trouble it reports, only when there is some;
//! - the apps reading and writing the most, now, over the range, or in the minute pointed at.
//!
//! Every figure is a count the system keeps: the block drivers' "Statistics" (bytes, requests,
//! the time they took, errors and retries), the SSD's NVMe health log and the volumes' own
//! resource values. Disk images are never added to a figure: what they read and write reaches the
//! drive holding their file, and is counted there. What the drive is (its model, connection,
//! format) is on the Specs page.

mod drive;
pub mod fake;

use crate::kit::{
    aside, breakdown, exact_bytes, buckets, card, even_columns, foot_ends, held_peak, mirror_chart, nothing, hairline, page_title, past, range_tabs, sheet, split_unit, stack, sum_series, tick_count, Card,
    SheetCell, Space, TickColumn, GUTTER, MAX_W, TICK_H, TRACK,
};
use crate::app::App;
use crate::pages::page::{Group, Page, Reads};
use crate::store::AppMetric;
use crate::ui::chart::{nice_ceiling, time_label};
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::theme::palette::PARTS;

/// What a disk reads, in the colour Network gives what comes in.
const READ: Color = crate::ui::theme::palette::SKY;
/// What it writes, in the colour Network gives what goes out.
const WRITE: Color = crate::ui::theme::palette::VIOLET;
use crate::ui::theme::{role, text, Color};
use std::cell::Cell as Slot;
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::link::PageId;
use velm_core::models::{DiskSnapshot, IoRates, StartupLayout, VolumeInfo};

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    fake: fake::enable,
    figure: |st| st.snapshot.disk.boot().map(|b| format!("{} free", velm_core::format::storage(b.available))).unwrap_or_default(),
    reads: Reads { drive_health: true, ..Reads::NONE },
    explains: |alert| alert == "disk.low",
    ..Page::new(PageId::Disk, "Disk", "internaldrive", Group::Hardware, render)
};

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let made_up = fake::disk();
    let d = made_up.as_ref().unwrap_or(&st.snapshot.disk);
    let w = w.min(MAX_W);
    let mut cy = y + page_title(ui, PAGE.title, x, y, w) + GUTTER;
    let (activity_h, moment) = activity_card(app, ui, d, x, cy, w);
    cy += activity_h + GUTTER;
    cy += storage_card(ui, d, x, cy, w) + GUTTER;
    let others = other_volumes(d);
    if !others.is_empty() {
        cy += volumes_card(ui, &others, x, cy, w) + GUTTER;
    }
    let drives = drive::drives(d);
    if !drives.is_empty() {
        cy += drive::drives_card(ui, &drives, x, cy, w) + GUTTER;
    }
    cy += drive::health_card(ui, d, st.settings.fahrenheit, st.snapshot.date, x, cy, w);
    cy += past::apps_card(app, ui, "disk", AppMetric::Disk, st.chart_range(PageId::Disk), moment, x, cy, w);
    cy - y
}

// MARK: Activity

/// The chart's height, the row for its top's figure included.
const CHART_H: f64 = 112.0;
/// The narrowest a figure's cell gets before the sheet takes another row.
const CELL_MIN: f64 = 128.0;
/// The least a half of the chart stands for, so a drive at rest doesn't fill it with noise.
const CHART_FLOOR: f64 = 256.0 * 1024.0;

/// The chart's top: what a full half stands for, a round binary figure over the busiest
/// direction's busiest column.
fn chart_top(busiest: f64) -> f64 {
    nice_ceiling(busiest.max(CHART_FLOOR), 1024.0)
}

/// The activity card: its figures, the chart and the foot. Returns its height and the moment
/// pointed at on the chart.
fn activity_card(app: &App, ui: &mut Ui, d: &DiskSnapshot, x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    let st = &app.store;
    let range = st.chart_range(PageId::Disk);
    let ranges = st.page_ranges(PageId::Disk);
    let (window, end) = (range.seconds(), st.snapshot.date);
    let start = end - window;
    let n = tick_count(w - crate::kit::CARD_PAD * 2.0);
    let read_points = st.series_steps(MetricKey::DiskRead, range, n * 4);
    let write_points = st.series_steps(MetricKey::DiskWrite, range, n * 4);
    // Of the line as kept, so the peak is the busiest step either way.
    let peak = held_peak(&sum_series(&read_points, &write_points), start);
    let peak_value = peak.map_or("—".into(), |p| fmt::rate(p.value));
    let peak_tip = format!(
        "Highest combined read and write rate {}{}",
        st.span_label(range),
        peak.map(|p| format!(": {} bytes per second at {}", fmt::count(fmt::whole(p.value)), fmt::when(p.date, end))).unwrap_or_default()
    );
    let s = &d.session;
    let moved = fmt::bytes(s.bytes_read.saturating_add(s.bytes_written));
    let moved_tip = format!("{} read and {} written since Velm opened at {}", fmt::bytes(s.bytes_read), fmt::bytes(s.bytes_written), fmt::when(st.started, end));
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        range_tabs(ui, PageId::Disk, &ranges, right, mid - 16.0, range);
    };
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        foot_ends(ui, [("disk.moved", "Since Velm opened", &moved, Some(&moved_tip)), ("disk.peak", "Peak", &peak_value, Some(&peak_tip))], x, y, w);
    };
    let mut head = Card::new("internaldrive", "Activity").badge().foot(&foot);
    if ranges.len() > 1 {
        head = head.control(&control);
    }
    let moment = Slot::new(None);
    let h = card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let reads = buckets(&read_points, start, end, n);
        let writes = buckets(&write_points, start, end, n);
        let top = chart_top(reads.iter().chain(&writes).flatten().copied().fold(0.0, f64::max));
        let half = |v: &[Option<f64>], ink: Color| -> Vec<TickColumn> { v.iter().map(|r| r.map(|r| vec![(r / top, ink)])).collect() };

        // The figures' height is the same at any moment, so the chart under them is drawn first
        // and they can show the moment it is pointed at.
        let now = Moment { when: None, read: d.read_rate, write: d.write_rate, rates: d.rates, live: true };
        let cols = even_columns(4, w, CELL_MIN);
        let chart_y = y + ui.measure(|ui| sheet(ui, &activity_cells(&now, top), cols, x, y, w)) + 16.0;
        let pointed = mirror_chart(ui, "disk.chart", &half(&reads, READ), &half(&writes, WRITE), ["Read", &fmt::rate(top), ""], Rect::new(x, chart_y, w, CHART_H));
        // The moment a column stands for is its last reading, so the apps of that minute are found.
        let at = pointed.and_then(|i| {
            let column_end = start + (i + 1) as f64 * window / n as f64;
            read_points.iter().rev().find(|p| p.date < column_end).map(|p| p.date)
        });
        if !ui.dry() {
            moment.set(at);
        }
        past::axis_named(ui, "Write", window, end, x, chart_y + CHART_H, w);
        let shown = match (pointed, at) {
            (Some(i), Some(date)) => Moment { when: Some(time_label(date, window)), read: reads[i].unwrap_or(0.0), write: writes[i].unwrap_or(0.0), rates: None, live: false },
            _ => now,
        };
        sheet(ui, &activity_cells(&shown, top), cols, x, y, w);
        chart_y + CHART_H + 26.0 - y
    });
    (h, moment.get())
}

/// What the activity card's figures show: now, or a moment the history kept.
struct Moment {
    /// When the moment was, for one pointed at on the chart.
    when: Option<String>,
    /// Bytes a second read and written.
    read: f64,
    write: f64,
    /// The requests behind them, where they were read: the history keeps only the rates.
    rates: Option<IoRates>,
    live: bool,
}

/// The activity's figures: the read and write rates, each with a meter against the chart's top
/// (the read's label saying when, at a moment pointed at), then how long each direction's
/// requests took.
fn activity_cells(m: &Moment, top: f64) -> Vec<SheetCell> {
    let rate = |label: &str, v: f64, ink: Color| {
        let mut c = SheetCell::new(label, vec![split_unit(&fmt::rate(v))]);
        c.meter = Some(vec![((v / top).min(1.0) * 100.0, ink)]);
        c
    };
    let mut read = rate(m.when.as_deref().unwrap_or("Read"), m.read, READ);
    let mut write = rate("Write", m.write, WRITE);
    if m.live {
        read.tip = m.rates.filter(|r| r.reads > 0.0).map(|r| format!("{} read requests per second averaging {}", crate::kit::per_second(r.reads), fmt::bytes_f(r.read_bytes / r.reads)));
        write.tip = m.rates.filter(|r| r.writes > 0.0).map(|r| format!("{} write requests per second averaging {}", crate::kit::per_second(r.writes), fmt::bytes_f(r.write_bytes / r.writes)));
    }
    let took = |label: &str, dir: Direction| {
        let (value, tip) = if m.live { takes(m.rates, dir) } else { ("—".to_string(), None) };
        let mut c = SheetCell::new(label, vec![reading(&value)]);
        c.tip = tip;
        c
    };
    vec![read, write, took("Read latency", Direction::Read), took("Write latency", Direction::Write)]
}

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    Read,
    Write,
}

/// How long one direction's requests took over the last reading, on average, and what that is
/// made of on hover.
fn takes(rates: Option<IoRates>, dir: Direction) -> (String, Option<String>) {
    let Some(r) = rates else { return ("—".into(), Some("Waiting for the next reading".into())) };
    let (ops, queue, what) = match dir {
        Direction::Read => (r.reads, r.read_queue, "reads"),
        Direction::Write => (r.writes, r.write_queue, "writes"),
    };
    if ops <= 0.0 {
        return ("Idle".into(), Some(format!("No {what} since the previous reading")));
    }
    (latency(queue / ops), Some("Average time from a request reaching the drive until it completes, since the previous reading".into()))
}

/// A reading as a cell's figure: its number and its unit, or words alone, set as a number.
fn reading(text: &str) -> (String, String) {
    match split_unit(text) {
        (n, _) if n.is_empty() => (text.to_string(), String::new()),
        split => split,
    }
}

/// How long a request took: in microseconds below a millisecond, with as many decimals as a
/// three-figure reading needs.
fn latency(seconds: f64) -> String {
    let us = seconds * 1e6;
    match us {
        u if u < 10.0 => format!("{u:.1} µs"),
        u if u < 1000.0 => format!("{u:.0} µs"),
        u if u < 10_000.0 => format!("{:.2} ms", u / 1000.0),
        u if u < 100_000.0 => format!("{:.1} ms", u / 1000.0),
        u => format!("{:.0} ms", u / 1000.0),
    }
}

// MARK: Storage

/// The narrowest a kind's cell gets: the five kinds share a row at the window's width.
const KIND_CELL_MIN: f64 = 112.0;

/// The startup disk's space: its kinds in one strip, in proportion, then each kind's size beside
/// its colour, in two columns, the disk's size in the head. The kinds add up to the disk.
fn storage_card(ui: &mut Ui, d: &DiskSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let Some(boot) = d.boot() else {
        return nothing(ui, "disk.none", "No volumes mounted", None, x, y, w);
    };
    let (kinds, parts) = breakdown(space_kinds(boot, d.startup.as_ref()), boot.total.max(1) as f64, fmt::storage);
    let total = fmt::storage(boot.total);
    let control = |ui: &mut Ui, right: f64, mid: f64| aside(ui, text::MUTED, &total, right, mid);
    let room = w - crate::kit::CARD_PAD * 2.0 - crate::ui::widgets::write_width(ui, text::MUTED, &total) - 16.0;
    let head = Card::plain(&boot.name).fitted(ui, room).control(&control);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let strip: Vec<(f64, Color)> = parts.iter().map(|(f, c)| (f * 100.0, *c)).collect();
        stack(ui, x, y + 16.0, w, TICK_H, &strip);
        let sheet_y = y + 16.0 + TICK_H + 16.0;
        hairline(ui, x, sheet_y, w);
        let cells: Vec<SheetCell> = kinds
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let mut c = SheetCell::new(&k.name, vec![split_unit(&k.amount)]);
                c.swatch = Some(parts.get(i).map_or(TRACK, |p| p.1));
                c.tip = Some(format!("{} of the disk. {}", k.figure.text, k.tip));
                c
            })
            .collect();
        sheet_y + sheet(ui, &cells, even_columns(cells.len(), w, KIND_CELL_MIN), x, sheet_y, w) - y
    })
}

/// The startup disk's space by kind, in bytes, adding up to the whole disk. Without the APFS
/// layout (an older macOS, another file system) the used space is one kind.
fn space_kinds(v: &VolumeInfo, layout: Option<&StartupLayout>) -> Vec<Space> {
    let purgeable = v.purgeable();
    // Free outright; purgeable space is shown on its own.
    let free = v.available - purgeable;
    let mut kinds: Vec<Space> = match layout {
        Some(l) => {
            let support = l.support(v.total, free);
            // What can be purged comes out of the Data volume; any more than it holds is in
            // snapshots, counted with macOS's share, so it comes out of that instead.
            let apps = l.data.saturating_sub(purgeable);
            let beyond = purgeable - (l.data - apps);
            vec![
                Space::used("Apps & data", apps, PARTS[0], format!("Everything on the Data volume, {}, except what macOS can purge", exact_bytes(l.data))),
                Space::used(
                    "macOS",
                    l.system + support.saturating_sub(beyond),
                    PARTS[1],
                    format!("The sealed system volume, {}, and {} more in Preboot, Recovery, Update and snapshots", exact_bytes(l.system), exact_bytes(support)),
                ),
                Space::used("Swap", l.swap, PARTS[2], "The VM volume, which holds swap files and the sleep image"),
            ]
        }
        None => vec![Space::used("Used", v.total.saturating_sub(v.available), PARTS[0], "Space in use, as Finder counts it")],
    };
    if purgeable > 0 {
        kinds.push(Space::used("Purgeable", purgeable, PARTS[3], "Caches, iCloud copies and old updates that macOS removes when it needs space. Finder counts this as available"));
    }
    kinds.push(Space::free(free, format!("{} including purgeable space, as Finder counts it", exact_bytes(v.available))));
    kinds
}

// MARK: Other volumes

/// The volumes mounted besides the startup disk.
fn other_volumes(d: &DiskSnapshot) -> Vec<&VolumeInfo> {
    let boot = d.boot();
    d.volumes.iter().filter(|v| !boot.is_some_and(|b| std::ptr::eq(*v, b))).collect()
}

/// A card of the other volumes, each a cell of its free space over a meter of how full it is.
fn volumes_card(ui: &mut Ui, volumes: &[&VolumeInfo], x: f64, y: f64, w: f64) -> f64 {
    let cells: Vec<SheetCell> = volumes.iter().map(|v| volume_cell(v)).collect();
    card(ui, &Card::plain("Volumes"), x, y, w, 0.0, |ui, x, y, w| sheet(ui, &cells, even_columns(cells.len(), w, CELL_MIN * 1.25), x, y, w))
}

/// A volume besides the startup disk as a cell: its free space, and how full it is as a meter
/// that turns yellow, then red, as it fills (gray when it is read-only), with what it is and where it is mounted on hover.
fn volume_cell(v: &VolumeInfo) -> SheetCell {
    let used = v.used_fraction();
    let (n, unit) = split_unit(&fmt::storage(v.available));
    let mut c = SheetCell::new(&v.name, vec![(n, format!("{unit} free"))]);
    // Nothing can be written to a read-only volume, so how full it is is no warning.
    let ink = if v.read_only { crate::ui::theme::palette::GRAY_8 } else { crate::ui::chart::load_color(role::HEALTHY, used) };
    c.meter = Some(vec![(used * 100.0, ink)]);
    let mut traits = vec![if v.internal { "Internal" } else { "External" }];
    if v.ejectable {
        traits.push("ejectable");
    }
    if v.read_only {
        traits.push("read-only");
    }
    if v.encrypted == Some(true) {
        traits.push("encrypted");
    }
    c.tip = Some(format!("{} of {} used · {} · {}\nMounted at {}", fmt::storage(v.used()), fmt::storage(v.total), v.file_system, traits.join(", "), v.mount_point));
    c
}

#[cfg(test)]
mod tests;

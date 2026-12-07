//! The drives: what is moving through each when there is more than one, and the startup drive's
//! own health log as a sheet of gauges, with any trouble it reports under it.

use super::latency;
use crate::kit::{card, count, count128, even_columns, flow_parts, flow_total, hairline, per_second, sheet, split_unit, status_note, words, Card, Fact, SheetCell};
use crate::ui::chart::load_color;
use crate::ui::ctx::Ui;
use crate::ui::theme::{role, Color};
use velm_core::format as fmt;
use velm_core::models::{BlockDevice, DeviceKind, DiskSnapshot};
use velm_core::nvme::DriveHealth;

/// The narrowest a cell gets before a sheet takes another row.
const CELL_MIN: f64 = 128.0;

// MARK: Drives

/// Each drive and how much is moving through it, when there is more than one to tell apart.
/// Disk images are left out, as from every figure.
pub(super) fn drives(d: &DiskSnapshot) -> Vec<Fact> {
    let physical: Vec<&BlockDevice> = d.devices.iter().filter(|dev| dev.kind != DeviceKind::Image).collect();
    if physical.len() < 2 {
        return Vec::new();
    }
    physical.into_iter().map(device).collect()
}

/// A card of the drives, each a cell of what is moving through it now.
pub(super) fn drives_card(ui: &mut Ui, drives: &[Fact], x: f64, y: f64, w: f64) -> f64 {
    let cells: Vec<SheetCell> = drives.iter().map(|f| cell(f, None, None)).collect();
    card(ui, &Card::plain("Drives"), x, y, w, 0.0, |ui, x, y, w| sheet(ui, &cells, even_columns(cells.len(), w, CELL_MIN * 1.25), x, y, w))
}

pub(super) fn device(dev: &BlockDevice) -> Fact {
    let name = if dev.name.is_empty() { dev.bsd.clone() } else { dev.name.clone() };
    let value = match dev.rates {
        Some(r) if !words::flow_idle(r.read_bytes, r.write_bytes) => flow_total(r.read_bytes, r.write_bytes),
        Some(_) => "Idle".to_string(),
        None => "—".to_string(),
    };
    let mut what = vec![dev.kind.label().to_string()];
    if !dev.interconnect.is_empty() {
        what.push(dev.interconnect.clone());
    }
    if dev.size > 0 {
        what.push(fmt::storage(dev.size));
    }
    if dev.startup {
        what.push("startup disk".into());
    }
    let mut lines = vec![what.join(", ")];
    if let Some(r) = dev.rates {
        let (read, write) = flow_parts(r.read_bytes, r.write_bytes);
        let each = r.latency().map(|l| format!(" averaging {}", latency(l))).unwrap_or_default();
        lines.push(format!("Now: reading {read}, writing {write}, {} requests per second{each}", per_second(r.ops())));
    }
    let c = &dev.counters;
    lines.push(format!("Since it was connected: {} read, {} written", fmt::bytes(c.bytes_read), fmt::bytes(c.bytes_written)));
    Fact::new(name, value, lines.join("\n"))
}

// MARK: Health

/// A figure of the health log, with a gauge of ten steps beside it where it has one.
pub(super) struct Gauge {
    pub fact: Fact,
    pub ladder: Option<(usize, Color)>,
}

/// The startup drive's card: its model in the head, its health log's critical warning on a line
/// of its own when it has one, its gauges, then a row of the trouble it reports, only when there
/// is some. No card without a health log or trouble to show. Returns the height, the gutter
/// after it included.
pub(super) fn health_card(ui: &mut Ui, d: &DiskSnapshot, fahrenheit: bool, now: f64, x: f64, y: f64, w: f64) -> f64 {
    let gauges = d.health.as_ref().map(|h| life(h, fahrenheit)).unwrap_or_default();
    let trouble = trouble(d, now);
    if gauges.is_empty() && trouble.is_empty() {
        return 0.0;
    }
    let warning = d.health.as_ref().map(|h| h.warnings()).filter(|w| !w.is_empty()).map(|w| words::capitalized(&w.join(", ")));
    let title = d.drive.as_ref().map_or("Drive", |dr| dr.model.as_str());
    let life_cells: Vec<SheetCell> = gauges.iter().map(|g| cell(&g.fact, g.ladder, None)).collect();
    let trouble_cells: Vec<SheetCell> = trouble.iter().map(|(f, ink)| cell(f, None, Some(*ink))).collect();
    let h = card(ui, &Card::plain(title).fitted(ui, w - crate::kit::CARD_PAD * 2.0), x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y;
        if let Some(warning) = &warning {
            cy += 12.0;
            cy += status_note(ui, "disk.warning", role::ERROR, warning, "The critical warning in the drive's health log", x, cy, w);
            cy += 12.0;
        }
        for cells in [&life_cells, &trouble_cells] {
            if cells.is_empty() {
                continue;
            }
            if cy > y {
                hairline(ui, x, cy, w);
            }
            cy += sheet(ui, cells, even_columns(cells.len(), w, CELL_MIN), x, cy, w);
        }
        cy - y
    });
    h + crate::kit::GUTTER
}

/// A fact as a cell of a sheet: its figure split from its unit, its tip, a gauge and an ink.
fn cell(f: &Fact, ladder: Option<(usize, Color)>, ink: Option<Color>) -> SheetCell {
    let figure = match split_unit(&f.value) {
        (n, _) if n.is_empty() => (f.value.clone(), String::new()),
        split => split,
    };
    let mut c = SheetCell::new(&f.name, vec![figure]);
    c.tip = Some(f.tip.clone());
    c.ladder = ladder;
    if let Some(ink) = ink {
        c.ink = ink;
    }
    c
}

/// The health log's figures: how warm the drive is, how worn (a gauge of its rated life used,
/// turning yellow, then red, as it wears), its spare blocks (a gauge, red below the drive's own
/// threshold), then its lifetime counts.
pub(super) fn life(h: &DriveHealth, fahrenheit: bool) -> Vec<Gauge> {
    let plain = |fact| Gauge { fact, ladder: None };
    let mut g = Vec::new();
    if let Some(t) = h.temperature {
        g.push(plain(Fact::new("Temperature", fmt::temperature(t, fahrenheit), format!("Reported by the SSD as {:.0} K in its health log, updated every 30 seconds", t + 273.15))));
    }
    let worn = (h.percent_used as f64 / 100.0).min(1.0);
    g.push(Gauge {
        fact: Fact::new("Wear", format!("{}%", h.percent_used), "The drive's own estimate of how much of its rated endurance is used"),
        ladder: Some(((worn * 10.0).ceil() as usize, load_color(role::HEALTHY, worn))),
    });
    let low = h.available_spare < h.spare_threshold;
    g.push(Gauge {
        fact: Fact::new("Spare", format!("{}%", h.available_spare), format!("Blocks held in reserve to replace worn ones. The drive warns when fewer than {}% are left", h.spare_threshold)),
        ladder: Some(((h.available_spare.min(100) as f64 / 10.0).round() as usize, if low { role::ERROR } else { role::HEALTHY })),
    });
    g.push(plain(Fact::new("Unsafe shutdowns", count128(h.unsafe_shutdowns), "Times the drive lost power without being told to shut down first")));
    g.push(plain(Fact::new("Written", words::big(h.bytes_written), "Everything written to the drive over its life")));
    g.push(plain(Fact::new("Read", words::big(h.bytes_read), "Everything read from the drive over its life")));
    g.push(plain(Fact::new("Powered on", format!("{} h", count128(h.power_on_hours)), "Hours the drive has been powered over its life")));
    g.push(plain(Fact::new("Power cycles", count128(h.power_cycles), "How many times the drive has been powered on over its life")));
    g
}

/// The trouble the startup drive reports, each with its state's colour: time spent too hot,
/// data it couldn't recover, and requests that failed or were retried since the Mac started.
pub(super) fn trouble(d: &DiskSnapshot, now: f64) -> Vec<(Fact, Color)> {
    let mut f = Vec::new();
    if let Some(h) = d.health.as_ref() {
        if h.warning_minutes > 0 || h.critical_minutes > 0 {
            f.push((
                Fact::new(
                    "Time overheating",
                    format!("{} min", count(h.warning_minutes as u64 + h.critical_minutes as u64)),
                    format!("Over its life: {} of them at or above its warning temperature and {} at or above its critical temperature", count(h.warning_minutes as u64), count(h.critical_minutes as u64)),
                ),
                role::WARNING,
            ));
        }
        if h.media_errors > 0 {
            f.push((Fact::new("Media errors", count128(h.media_errors), "How many times in its life the drive couldn't recover stored data"), role::ERROR));
        }
    }
    if let Some(dev) = d.devices.iter().find(|dev| dev.startup) {
        let c = &dev.counters;
        if c.errors() > 0 {
            f.push((
                Fact::new(
                    "Failed requests",
                    count(c.errors()),
                    format!("Since the Mac started at {}: {} and {}", fmt::when(d.booted, now), words::counted(c.read_errors, "read"), words::counted(c.write_errors, "write")),
                ),
                role::ERROR,
            ));
        }
        if c.retries() > 0 {
            f.push((
                Fact::new(
                    "Retried requests",
                    count(c.retries()),
                    format!("Since the Mac started at {}: {} and {}", fmt::when(d.booted, now), words::counted(c.read_retries, "read"), words::counted(c.write_retries, "write")),
                ),
                role::WARNING,
            ));
        }
    }
    f
}

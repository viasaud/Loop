//! The Power page (the Battery page; on a Mac without a battery, the Mac's draw), built of Velm's
//! own pieces: the header with the state in a line, four tiles of readings, then cards in the
//! Settings material. Top to bottom:
//!
//! - four tiles: the charge, the time left or to full, what the Mac draws or what flows into the
//!   battery, and the temperature;
//! - the charge over the range (`TimeChart`, with its range tabs in the card's head);
//! - a pair of cards: where the charge went since the Mac was unplugged (or the power flowing now),
//!   and sleep, with the day in half hours;
//! - the apps (`energy`), over the week or since unplugged;
//! - a pair: the battery's own figures, and what keeps the Mac awake;
//! - a tile for each USB-C port.
//!
//! The pieces are in `parts` and the cards in `cards`. Without a battery the tiles are the draw,
//! its average, peak and energy, the chart is of the draw, and there is no battery card.

mod cards;
mod energy;
mod parts;

use crate::kit::{self, Fact, header, GUTTER, MAX_W, Stat, past, capitalized, plural, pair, split_unit, Figure, Half};
use crate::app::App;
use crate::store::ChartRange;
use crate::ui::chart::{time_label, time_weighted, Scale, Series, TimeChart};
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::palette::PARTS;
use crate::ui::theme::{palette, role, text, Color, HEALTHY_HUE};
use crate::ui::widgets::{write};
use parts::{Port, Readout};
use std::cell::RefCell;
use velm_core::apphistory::{OTHER_APPS, SLOTS};
use velm_core::discharge::{DischargeSession, DrainBreakdown};
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::models::{BatterySnapshot, PortReading};
use velm_core::sleep::{self, BlockerKind, SleepBlocker, SleepSummary};
use crate::pages::page::{Group, Page, Reads};
use velm_core::link::PageId;

/// What the page reads for itself while it is on show.
#[derive(Default)]
pub struct PowerState {
    /// What is keeping the Mac awake, read every few seconds.
    pub blockers: crate::fetch::Fetch<Vec<velm_core::sleep::SleepBlocker>>,
}

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    opened: |app| app.store.refresh_sleep_log(false),
    // Without a battery the page is still worth having for the power draw.
    available: |st| st.snapshot.battery.present || st.snapshot.battery.system_power.is_some(),
    figure: |st| {
        let b = &st.snapshot.battery;
        if b.present { format!("{}%", b.percent) } else { b.system_power.map(velm_core::format::power).unwrap_or_default() }
    },
    // The USB-C ports are listed, which only a full reading takes.
    reads: Reads { all_sensors: true, battery_detail: true, ..Reads::NONE },
    explains: |alert| alert.starts_with("battery"),
    // A battery's charge moves too slowly for the shortest ranges.
    live_ranges: |st| if st.snapshot.battery.present { &[ChartRange::Hour] } else { &ChartRange::LIVE },
    ..Page::new(PageId::Battery, "Power", "powerplug", Group::Hardware, render)
};

/// The colours of where the charge went, as the memory page colours its kinds.
const APPS: Color = PARTS[0];
const SYSTEM: Color = PARTS[1];
const UNTRACKED: Color = PARTS[2];
const ASLEEP: Color = PARTS[3];

fn charge_ranges(app: &App) -> Vec<ChartRange> {
    app.store.page_ranges(PageId::Battery)
}

fn charge_range(app: &App) -> ChartRange {
    let ranges = charge_ranges(app);
    let chosen = app.store.ranges.get(&PageId::Battery).copied().unwrap_or(if app.store.recorded_span() > 3600.0 { ChartRange::Day } else { ChartRange::Hour });
    if ranges.contains(&chosen) { chosen } else { *ranges.last().unwrap_or(&ChartRange::Hour) }
}

fn condition_is_good(b: &BatterySnapshot) -> bool {
    b.condition.as_deref().is_none_or(|c| {
        let l = c.to_lowercase();
        l.contains("normal") || l.contains("good")
    })
}

/// What the Mac is using, as far as the readings say.
fn mac_draw(b: &BatterySnapshot) -> Option<f64> {
    b.detail.as_deref().and_then(|d| d.mac_watts).or(b.system_power).or_else(|| (!b.on_ac).then(|| battery_flow(b).abs()).filter(|w| *w >= 0.1))
}

/// The battery's icon for a charge.
fn battery_symbol(percent: i64) -> &'static str {
    match percent {
        88.. => "battery.100percent",
        63..=87 => "battery.75percent",
        38..=62 => "battery.50percent",
        13..=37 => "battery.25percent",
        _ => "battery.0percent",
    }
}

/// A time of minutes as a figure: "7h 59m", or "59m".
fn minutes_figure(minutes: i64) -> Figure {
    let (h, m) = (minutes / 60, minutes % 60);
    if h > 0 { vec![(h.to_string(), "h".into()), (m.to_string(), "m".into())] } else { vec![(m.to_string(), "m".into())] }
}

/// A formatted reading such as "12.0 W" as a figure.
fn reading_figure(reading: &str) -> Figure {
    vec![split_unit(reading)]
}

/// The four tiles of a Mac with a battery. `hover` is the charge at a moment on the chart and
/// when it was, shown in place of now.
fn battery_tiles(app: &App, b: &BatterySnapshot, hover: Option<(f64, String)>) -> Vec<Readout> {
    let st = &app.store;
    let quiet = palette::GRAY_9;
    let none = || vec![("\u{2014}".to_string(), String::new())];
    let (percent, label) = hover.map_or((b.percent as f64, "Charge".to_string()), |h| (h.0, h.1));
    let charge = Readout {
        key: "power.charge",
        label,
        symbol: battery_symbol(percent.round() as i64),
        icon_ink: palette::MINT,
        figure: vec![((percent.round() as i64).to_string(), "%".into())],
        figure_ink: palette::MINT,
        meter: percent / 100.0,
        meter_ink: palette::MINT,
        tip: None,
    };
    let tile = |key, label: &str, symbol, figure, meter: f64, tip: Option<String>| Readout { key, label: label.into(), symbol, icon_ink: palette::GRAY_8, figure, figure_ink: palette::GRAY_10, meter, meter_ink: quiet, tip };
    let elapsed = st.discharge.as_ref().filter(|s| !s.ended()).map(|s| s.duration());
    let second = if b.on_ac && b.fully_charged {
        tile("power.time", "Until full", "clock", vec![("Full".into(), String::new())], 0.0, None)
    } else if b.on_ac && !b.is_charging {
        tile("power.time", "Until full", "clock", none(), 0.0, Some("Not charging".into()))
    } else {
        let label = if b.on_ac { "Until full" } else { "Time left" };
        let share = match (b.on_ac, elapsed, b.minutes_remaining) {
            (false, Some(d), Some(m)) => d / (d + m as f64 * 60.0),
            _ => 0.0,
        };
        tile("power.time", label, "clock", b.minutes_remaining.map_or_else(none, minutes_figure), share, None)
    };
    let third = if b.on_ac {
        let flow = battery_flow(b);
        let adapter = b.detail.as_deref().and_then(|d| d.adapter.as_ref()).and_then(|a| a.watts).or(b.adapter_watts);
        let tip = "The share of incoming power that goes into the battery. Negative when the battery is helping the adapter keep up";
        let meter = adapter.map_or(0.0, |w| flow.abs() / w as f64);
        tile("power.flow", if b.is_charging { "Charging" } else { "Into the battery" }, "bolt", reading_figure(&signed_watts_short(flow)), meter, Some(tip.into()))
    } else {
        let draw = mac_draw(b);
        tile("power.using", "Using", "bolt", draw.map_or_else(none, |w| reading_figure(&fmt::power(w))), draw.map_or(0.0, |w| w / 30.0), Some("What the Mac is using right now".into()))
    };
    let t = b.temperature;
    let fourth = tile("power.temperature", "Temperature", "thermometer.medium", t.map_or_else(none, |t| reading_figure(&fmt::temperature(t, st.settings.fahrenheit))), t.map_or(0.0, |t| t / 90.0), Some(temperature_tip(b, st.settings.fahrenheit)));
    vec![charge, second, third, fourth]
}

/// Watts into (+) or out of (\u{2212}) the battery, to a tenth, for a tile.
fn signed_watts_short(w: f64) -> String {
    format!("{}{}", if w < 0.0 { "\u{2212}" } else if w > 0.0 { "+" } else { "" }, fmt::power(w.abs()))
}

/// The four tiles of a Mac without a battery: its draw now, on average, at most, and the energy.
fn power_tiles(app: &App, b: &BatterySnapshot, range: ChartRange) -> Vec<Readout> {
    let st = &app.store;
    let all = st.series(MetricKey::Power, range, usize::MAX);
    let peak_w = all.iter().map(|p| p.value).fold(0.0, f64::max);
    let average_w = time_weighted(&all).map_or(0.0, |t| t.0);
    let share = |w: f64| if peak_w > 0.0 { w / peak_w } else { 0.0 };
    let none = || vec![("\u{2014}".to_string(), String::new())];
    let figure = |w: Option<f64>| w.map_or_else(none, |w| reading_figure(&fmt::power(w)));
    let tile = |key, label: &str, symbol, figure, meter, tip: Option<String>| Readout { key, label: label.into(), symbol, icon_ink: palette::GRAY_8, figure, figure_ink: palette::GRAY_10, meter, meter_ink: palette::GRAY_9, tip };
    let joules = match time_weighted(&all) {
        Some((_, j)) if all.len() > 1 => reading_figure(&fmt::energy(j)),
        _ => none(),
    };
    vec![
        tile("power.using", "Using", "bolt", figure(b.system_power), share(b.system_power.unwrap_or(0.0)), Some("What the Mac is using right now".into())),
        tile("power.average", "Average", "equal", figure((!all.is_empty()).then_some(average_w)), share(average_w), None),
        tile("power.peak", "Peak", "arrow.up", figure((peak_w > 0.0).then_some(peak_w)), share(peak_w), None),
        tile("power.energy", "Energy", "bolt.fill", joules, 0.0, Some(format!("Total energy the Mac used {}", st.span_label(range)))),
    ]
}

/// The Power page: the header, the tiles, then the cards.
pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    refresh_blockers(app);
    let app = &*app;
    let w = w.min(MAX_W);
    let st = &app.store;
    let b = st.snapshot.battery.clone();
    let end = st.snapshot.date;
    let has_battery = b.present;

    // The header: the name, and under it a condition macOS isn't happy with.
    let mut cy = y + header(ui, PAGE.title, "", x, y, w, 0.0) - crate::kit::SUMMARY_H;
    if let Some(c) = b.condition.as_ref().filter(|_| has_battery && !condition_is_good(&b)) {
        let l = c.to_lowercase();
        let color = if l.contains("now") || l.contains("check") { role::ERROR } else { role::WARNING };
        write(ui, text::META.ink(color), &capitalized(&l), Rect::new(x, cy, w, 16.0), Align::Left);
        cy += crate::kit::SUMMARY_H;
    }
    cy += GUTTER + 4.0;

    // The chart card is drawn before the tiles above it, so they can show the moment under the pointer.
    let range = if has_battery { charge_range(app) } else { st.chart_range(PageId::Battery) };
    let ranges = st.page_ranges(PageId::Battery);
    let session = st.discharge.clone().filter(|s| has_battery && is_shown(s, end));
    let tiles_y = cy;
    let chart_y = tiles_y + parts::READOUT_H + GUTTER;
    let reading = RefCell::new(None);
    let chart_h = chart_card(app, ui, &b, range, &ranges, session.as_ref(), &reading, x, chart_y, w);
    let hover = reading.into_inner().map(|(date, v): (f64, Vec<f64>)| (v[0] * 100.0, tile_time(date, range.seconds())));
    let tiles = if has_battery { battery_tiles(app, &b, hover) } else { power_tiles(app, &b, range) };
    parts::readouts(ui, &tiles, x, tiles_y, w);
    cy = chart_y + chart_h + GUTTER;

    // Where the charge went and sleep, then the apps.
    let stretch = session.as_ref().map(|s| stretch_view(app, s));
    let flow = if session.is_none() { power_facts(&b) } else { Vec::new() };
    let sleep = sleep_view(app);
    let mut halves: Vec<Half> = Vec::new();
    if let Some((u, _)) = &stretch {
        halves.push(Box::new(move |ui, x, y, w, h| cards::since_unplugged(ui, u, x, y, w, h)));
    } else if !flow.is_empty() {
        halves.push(Box::new(|ui, x, y, w, h| cards::power_now(ui, &flow, x, y, w, h)));
    }
    if let Some(s) = &sleep {
        halves.push(Box::new(|ui, x, y, w, h| cards::sleep(ui, s, x, y, w, h)));
    }
    cy += pair(ui, &halves, x, cy, w);
    if !halves.is_empty() {
        cy += GUTTER;
    }
    cy += energy::apps_card(app, ui, stretch.as_ref().map(|s| &s.1), x, cy, w) + GUTTER;

    // The battery's figures and what keeps the Mac awake.
    let held = app.page_state.power.blockers.get().map(|l| holders(l)).unwrap_or_default();
    let view = has_battery.then(|| battery_view(&b, st.settings.fahrenheit));
    let mut halves: Vec<Half> = Vec::new();
    if let Some(v) = &view {
        halves.push(Box::new(|ui, x, y, w, h| cards::battery(ui, v, x, y, w, h)));
    }
    halves.push(Box::new(|ui, x, y, w, h| cards::awake(app, ui, &held, x, y, w, h)));
    cy += pair(ui, &halves, x, cy, w);

    // One card for the USB-C ports.
    let ports = port_tiles(&st.snapshot.sensors.ports);
    if !ports.is_empty() {
        cy += GUTTER;
        cy += parts::ports_card(ui, &ports, port_foot(&b, &st.snapshot.sensors.ports).as_ref(), x, cy, w);
    }
    cy - y
}

/// The chart's plot is this tall, and the badges for the moments it was unplugged and plugged in
/// sit in the room above it.
const PLOT_H: f64 = 128.0;

/// The charge (or the draw) over the range as a card: the range tabs in its head, a line on what
/// the Mac drew, the chart in an inset panel with the moments the Mac was unplugged or plugged in
/// and, for the charge, a foot with its average and net change. `reading` takes the point under
/// the pointer. Returns the card's height.
#[allow(clippy::too_many_arguments)]
fn chart_card(app: &App, ui: &mut Ui, b: &BatterySnapshot, range: ChartRange, ranges: &[ChartRange], session: Option<&DischargeSession>, reading: &RefCell<Option<(f64, Vec<f64>)>>, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let end = st.snapshot.date;
    let has_battery = b.present;
    let window = range.seconds();
    let (key, color) = if has_battery { (MetricKey::Battery, palette::MINT) } else { (MetricKey::Power, HEALTHY_HUE.main) };
    let pts = st.series_steps(key, range, 360);
    let mut chart = TimeChart::new(if has_battery { "battery.chart" } else { "power.chart" }, vec![Series::new(if has_battery { "Charge" } else { "System power" }, color, pts)], window, end);
    let top_pad = crate::ui::paint::line_height(crate::ui::chart::AXIS) + 6.0;
    chart.height = top_pad + PLOT_H;
    chart.flat_wash = Some(0.06);
    if has_battery {
        chart.scale = Scale::Fixed(1.0);
    } else {
        chart.scale = Scale::Auto { floor: 10.0, cap: f64::INFINITY };
        chart.format = &fmt::power;
        if st.has_data && b.system_power.is_none() {
            chart.empty_text = "This Mac doesn't report how much power it uses";
        }
    }
    let [peak, average] = Stat::peak_average(st, MetricKey::Power, range, fmt::power);
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        crate::kit::range_tabs(ui, PageId::Battery, ranges, right, mid - 16.0, range);
    };
    // The moments in view the Mac was unplugged, and plugged in again.
    let start = end - window;
    let mut events: Vec<(f64, bool)> = Vec::new();
    if let Some(s) = session {
        events.push((s.start, true));
        if s.ended() {
            events.push((s.last_seen, false));
        }
    }
    events.retain(|(t, _)| *t > start && *t < end);
    // The foot: what the Mac drew over the range, on average and at most.
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        let ends = [("power.average", "Average", average.value.as_str(), average.tip.as_deref()), ("power.peak", "Peak", peak.value.as_str(), peak.tip.as_deref())];
        kit::foot_ends(ui, ends, x, y, w);
    };
    let (symbol, name) = ("bolt", if has_battery { "Charge" } else { "Power" });
    let mut head = kit::Card::new(symbol, name).badge();
    if ranges.len() > 1 {
        head = head.control(&control);
    }
    if has_battery {
        head = head.foot(&foot);
    }
    kit::card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let cy = y + 16.0;
        let (px, pw) = (x + 12.0, w - 24.0);
        let chart_y = cy + 12.0;
        let plot_top = chart_y + top_pad;
        let plot_bottom = plot_top + PLOT_H;
        let inset = Rect::new(x, cy, w, 12.0 + chart.height + 32.0);
        ui.p.fill_round(inset, 10.0, palette::GRAY_2);
        ui.p.stroke_round(inset.inset(0.5, 0.5), 9.5, palette::GRAY_4, 1.0);
        let (_, point) = chart.render(ui, px, chart_y, pw);
        if !ui.dry() {
            *reading.borrow_mut() = point;
        }
        past::axis(ui, window, end, px, plot_bottom - 2.0, pw);
        // The moments of unplugging and plugging in: a line down the plot and a badge above it.
        let mut taken = px - 8.0;
        for (t, unplugged) in &events {
            let ex = px + (t - start) / window * pw;
            ui.p.vline(ex.round(), cy + 30.0, plot_bottom - (cy + 30.0), palette::GRAY_5);
            // Kept clear of the top figure at the plot's right end.
            let gx = (ex - 10.0).clamp(px, (px + pw - 20.0 - 48.0).max(px));
            if gx < taken + 8.0 {
                continue;
            }
            taken = gx + 20.0;
            let dot = Rect::new(gx, cy + 8.0, 20.0, 20.0);
            ui.p.fill_round(dot, 10.0, palette::GRAY_4);
            ui.p.stroke_round(dot.inset(0.5, 0.5), 9.5, palette::GRAY_5, 1.0);
            ui.p.symbol(if *unplugged { "battery.50percent" } else { "powerplug" }, 10.0, palette::GRAY_9, crate::ui::geom::Point::new(gx + 10.0, cy + 18.0));
            ui.hit(crate::ui::ctx::id(if *unplugged { "power.unplugged" } else { "power.pluggedin" }), dot, None);
            ui.tip(&format!("{} at {}", if *unplugged { "Unplugged" } else { "Plugged in" }, velm_core::time::format(*t, "%H:%M")));
        }
        inset.max_y() + 16.0 - y
    })
}

/// The stretch on battery as its card and the apps card show it.
fn stretch_view(app: &App, session: &DischargeSession) -> (cards::Unplugged, energy::Since) {
    let st = &app.store;
    let usage = st.discharge_usage(session);
    let apps_since = usage.as_ref().and_then(|u| u.1).filter(|s| *s > session.start);
    let b = DrainBreakdown::new(session, &st.power_minutes(session.start, session.last_seen), usage.as_ref().map_or(&[][..], |u| &u.0), apps_since, st.sleep_events());
    let ready = b.measured >= 60.0 && usage.is_some();
    let pending = if session.duration() < 120.0 && !session.ended() {
        "Nothing to show until the Mac has been on battery for 2 minutes"
    } else if usage.is_none() {
        "Adding up each app's usage"
    } else {
        "No usage was recorded while on battery"
    };
    let used = session.used();
    let unplugged = cards::Unplugged {
        time: minutes_figure((session.duration() / 60.0).round() as i64),
        used: vec![(if used > 0 { format!("\u{2212}{used}") } else { "0".to_string() }, "%".to_string())],
        parts: charge_parts(&b),
        pending: (!ready).then_some(pending),
    };
    let since = energy::Since { rows: if ready { charge_apps(&b, 10) } else { Vec::new() } };
    (unplugged, since)
}

/// Each quarter hour of the day ending at `now`: whether the Mac was asleep for more than half of it.
fn sleep_slots(asleep: &[(f64, f64)], now: f64) -> Vec<bool> {
    const CELLS: usize = 96;
    let start = now - 86400.0;
    (0..CELLS)
        .map(|i| {
            let (from, to) = (start + i as f64 * 900.0, start + (i + 1) as f64 * 900.0);
            let slept: f64 = asleep.iter().map(|&(s, e)| (e.min(to) - s.max(from)).max(0.0)).sum();
            slept > 450.0
        })
        .collect()
}

/// What the last day's sleep says; none until the power log has been read, or when the Mac hasn't slept.
fn sleep_view(app: &App) -> Option<cards::Sleep> {
    let st = &app.store;
    let now = st.sleep_log.read_at()?;
    // Every event is passed, so a sleep already going on at `since` counts from then.
    let s = SleepSummary::new(st.sleep_events(), now - 86400.0);
    if s.sleeps == 0 && s.wakes_by_person + s.wakes_on_its_own == 0 {
        return None;
    }
    Some(cards::Sleep {
        asleep_slots: sleep_slots(&sleep::asleep_intervals(st.sleep_events()), now),
        asleep: fmt::duration(s.asleep),
        awake: fmt::duration((86400.0 - s.asleep).max(0.0)),
        by_you: s.wakes_by_person,
        by_itself: s.wakes_on_its_own,
        tip: s.causes.first().map(|(cause, n)| format!("Mostly {cause}, {}", plural(n.max(&0).to_owned() as usize, "time"))),
        now,
    })
}

/// The battery's own figures: its health, and four readings each with a ladder. A reading the
/// gauge leaves out is left out.
fn battery_view(b: &BatterySnapshot, fahrenheit: bool) -> cards::Battery {
    let ladder = |fraction: f64| ((fraction * 10.0).ceil().max(1.0) as usize).min(10);
    let mut readings = Vec::new();
    if let Some(n) = b.cycle_count {
        let design = b.design_cycles.unwrap_or(1000).max(1);
        let value = format!("{} of {}", fmt::count(n), fmt::count(design));
        readings.push(cards::Reading { name: "Cycles", value, steps: ladder(n as f64 / design as f64), tip: "Full charges the battery has been through, against what it is designed for".into() });
    }
    if let Some(d) = b.detail.as_deref() {
        if let (Some(left), Some(full)) = (d.remaining_mah, d.full_mah) {
            let tip = format!("Out of {} mAh, what the battery can hold when full today, as it measures itself", fmt::count(full));
            readings.push(cards::Reading { name: "Charge left", value: format!("{} mAh", fmt::count(left)), steps: ladder(left as f64 / full.max(1) as f64), tip });
        }
        if d.cell_volts.len() > 1 {
            let (lo, hi) = d.cell_volts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| (lo.min(v), hi.max(v)));
            let mv = (hi - lo) * 1000.0;
            let tip = "The voltage gap between the fullest and emptiest groups of cells. A healthy battery keeps it within a few tens of millivolts; a growing gap means one group is wearing out faster";
            readings.push(cards::Reading { name: "Cell balance", value: format!("{mv:.0} mV apart"), steps: ladder(1.0 - mv / 50.0), tip: tip.into() });
        }
        if let (Some(lo), Some(hi)) = (d.coldest, d.hottest) {
            let t = |c: f64| fmt::temperature(c, fahrenheit);
            let tip = "The coldest and hottest the battery has been since it was made. Heat wears batteries out faster than anything else";
            readings.push(cards::Reading { name: "Lifetime range", value: format!("{} to {}", t(lo), t(hi)), steps: ladder((hi - lo) / 60.0), tip: tip.into() });
        }
    }
    cards::Battery { health: b.health_percent, readings }
}

/// A column for each port: its number, and what it carries.
fn port_tiles(ports: &[PortReading]) -> Vec<Port> {
    ports
        .iter()
        .map(|p| {
            let live = p.is_live();
            let state = if live { format!("{} {}", fmt::power(p.watts()), if p.partner.as_deref().is_none_or(|n| n.contains("charger")) { "in" } else { "out" }) } else { String::new() };
            let tip = live.then(|| format!("{:.3} V at {:.3} A", p.volts, p.amps));
            Port { key: format!("power.port.{}", p.id), name: format!("Port {}", p.id), state, live, tip }
        })
        .collect()
}

/// What stands under the ports: the first live one, and what it is plugged into.
fn port_foot(b: &BatterySnapshot, ports: &[PortReading]) -> Option<parts::PortFoot> {
    let p = ports.iter().find(|p| p.is_live())?;
    let adapter = b.detail.as_deref().and_then(|d| d.adapter.as_ref()).and_then(|a| a.description.clone());
    let charger = p.partner.as_deref().is_none_or(|n| n.contains("charger"));
    let partner = match (&adapter, charger, p.partner.as_deref()) {
        (Some(name), true, _) => name.clone(),
        (_, _, Some(name)) => partner_name(name),
        _ => "Connected".into(),
    };
    Some(parts::PortFoot { name: format!("Port {}", p.id), watts: fmt::power(p.watts()), partner })
}

/// What a port's power-delivery controller calls its partner, as a person would write it:
/// "pd charger" is a PD charger.
fn partner_name(raw: &str) -> String {
    match raw.strip_prefix("pd ") {
        Some(rest) => format!("PD {rest}"),
        None => raw.to_string(),
    }
}

// MARK: The gauge's figures

/// The temperature figure's note: the reading to a tenth, and where it comes from.
fn temperature_tip(b: &BatterySnapshot, fahrenheit: bool) -> String {
    match (b.detail.as_ref().and_then(|d| d.pack_temperature), b.temperature) {
        (Some(t), _) => format!("From the battery's own sensor: {}", fine_temperature(t, fahrenheit)),
        (None, Some(t)) => format!("From the Mac's sensor next to the battery: {}", fine_temperature(t, fahrenheit)),
        _ => "This Mac's battery doesn't report its temperature".into(),
    }
}

/// A temperature to a tenth of a degree, in the unit chosen in Settings.
fn fine_temperature(celsius: f64, fahrenheit: bool) -> String {
    if fahrenheit { format!("{:.1}°F", celsius * 9.0 / 5.0 + 32.0) } else { format!("{celsius:.1}°C") }
}

/// Watts to the hundredth, as the gauge reports them to the milliwatt.
fn watts(w: f64) -> String {
    format!("{:.2} W", w.max(0.0))
}

/// The same, signed: what flows into the battery is positive.
fn signed_watts(w: f64) -> String {
    format!("{}{}", if w < 0.0 { "−" } else if w > 0.0 { "+" } else { "" }, watts(w.abs()))
}

/// Watts into (+) or out of (−) the battery. On the adapter, the gauge's own share of what comes
/// in, so it adds up with what the Mac uses; else volts × amps at the pack.
fn battery_flow(b: &BatterySnapshot) -> f64 {
    let telemetry = b.detail.as_deref().filter(|d| b.on_ac && d.input_watts.is_some()).and_then(|d| d.battery_watts);
    telemetry.unwrap_or_else(|| b.battery_power())
}

/// The power flowing on the adapter: what comes in, the Mac's share and the battery's, and the
/// adapter. Nothing on battery, where the caption already says what the Mac draws.
fn power_facts(b: &BatterySnapshot) -> Vec<Fact> {
    let mut f = Vec::new();
    if !b.on_ac {
        return f;
    }
    let d = b.detail.as_deref();
    let input = d.and_then(|d| d.input_watts);
    if let Some(w) = input {
        f.push(Fact::new("From the adapter", watts(w), "All the power coming in, before it's split between the Mac and the battery"));
    }
    if let Some(mac) = d.and_then(|d| d.mac_watts).or(b.system_power) {
        f.push(Fact::new("Used by the Mac", watts(mac), "What the Mac itself is using, not counting charging"));
    }
    let tip = if input.is_some() { "The share of incoming power that goes into the battery. Negative when the battery is helping the adapter keep up" } else { "The battery's voltage times its current. Positive while charging" };
    f.push(Fact::new("Into the battery", signed_watts(battery_flow(b)), tip));
    let adapter = d.and_then(|d| d.adapter.as_ref());
    let name = match (adapter.and_then(|a| a.watts).or(b.adapter_watts), adapter.and_then(|a| a.description.as_deref())) {
        (Some(w), Some(n)) => format!("{w} W · {n}"),
        (Some(w), None) => format!("{w} W"),
        (None, _) => "Wattage not reported".into(),
    };
    f.push(Fact::new("Adapter", name, "The most power the adapter says it can supply, and its name"));
    if let Some(t) = d.and_then(|d| d.thermally_limited).filter(|&t| t > 0) {
        f.push(Fact::new("Slowed by heat", fmt::duration(t as f64), "How long charging has been slowed because the battery was warm"));
    }
    f
}

// MARK: Since unplugged

fn is_shown(s: &DischargeSession, now: f64) -> bool {
    !s.ended() || (s.duration() >= 300.0 && now - s.last_seen < 86400.0)
}

/// Points of charge, always to one decimal, so the rows can be added up against the total.
fn points_text(v: f64) -> String {
    if v < 0.05 {
        "under 0.1%".into()
    } else {
        format!("{v:.1}%")
    }
}

/// One part of where the charge went: its name, colour and points, what it adds up to besides
/// (its energy, or the time asleep), and what it means on hover.
struct ChargePart {
    name: &'static str,
    color: Color,
    points: f64,
    sub: String,
    tip: &'static str,
}

/// The parts of a stretch's charge: the rest of the Mac, the apps, what was used before app
/// tracking began (when any), and sleep (when there was any).
fn charge_parts(b: &DrainBreakdown) -> Vec<ChargePart> {
    let app_points: f64 = b.apps.iter().map(|a| a.points).sum();
    let app_energy: f64 = b.apps.iter().map(|a| a.energy).sum();
    let part = |name, color, points, sub, tip| ChargePart { name, color, points, sub, tip };
    let mut parts = vec![
        part("The Mac", SYSTEM, b.rest_points, fmt::energy(b.rest_energy), "Power not measured for any app: the display, GPU, memory, wireless radios, and processes run by the system or other users, such as WindowServer and kernel_task"),
        part("Apps", APPS, app_points, fmt::energy(app_energy), "Processor energy used by all the apps macOS lets Velm measure, while the Mac was awake"),
    ];
    if b.untracked_points > 0.0 {
        parts.push(part("Untracked", UNTRACKED, b.untracked_points, fmt::energy(b.untracked_energy), "Used before Velm started tracking apps, so no app can be named"));
    }
    // Shown even when sleep cost nothing, so the time on battery adds up.
    if b.asleep >= 60.0 {
        parts.push(part("Asleep", ASLEEP, b.asleep_points as f64, fmt::duration(b.asleep), "Charge lost while the Mac was asleep, timed from the sleep and wake times macOS logs"));
    }
    parts
}

/// A row of the apps that used the charge: the app (None for the rest as one row), its points, and
/// what it adds up to on hover.
struct ChargeApp {
    id: Option<String>,
    name: String,
    points: f64,
    tip: String,
}

/// The apps that used the charge, most first; past `count`, the rest as one row. Copies of one
/// app (a second build, say) are one row; the apps no minute saved go last, as "Other apps".
fn charge_apps(b: &DrainBreakdown, count: usize) -> Vec<ChargeApp> {
    let other = b.apps.iter().find(|a| a.id == OTHER_APPS);
    let mut apps: Vec<velm_core::discharge::DrainItem> = Vec::new();
    for a in b.apps.iter().filter(|a| a.id != OTHER_APPS) {
        match apps.iter_mut().find(|m| m.name == a.name) {
            Some(m) => {
                m.points += a.points;
                m.energy += a.energy;
            }
            None => apps.push(a.clone()),
        }
    }
    apps.sort_by(|a, b| b.points.total_cmp(&a.points));
    let shown = if apps.len() > count || (other.is_some() && apps.len() >= count) { count.saturating_sub(1) } else { apps.len() };
    let mut rows: Vec<ChargeApp> = apps.iter().take(shown).map(|a| ChargeApp { id: Some(a.id.clone()), name: a.name.clone(), points: a.points, tip: fmt::energy(a.energy) }).collect();
    if shown < apps.len() || other.is_some() {
        let rest = &apps[shown..];
        let points = rest.iter().map(|a| a.points).sum::<f64>() + other.map_or(0.0, |o| o.points);
        let energy = rest.iter().map(|a| a.energy).sum::<f64>() + other.map_or(0.0, |o| o.energy);
        let tip = match other {
            Some(o) if rest.is_empty() => format!("Apps too small to make each minute's top {SLOTS}: {}", fmt::energy(o.energy)),
            Some(o) => format!("{}: {}\nApps too small to make each minute's top {SLOTS}: {}", plural(rest.len(), "smaller app"), fmt::energy(energy - o.energy), fmt::energy(o.energy)),
            None => format!("{} in total", fmt::energy(energy)),
        };
        let name = if other.is_some() { "Other apps".to_string() } else { plural(rest.len(), "more app") };
        rows.push(ChargeApp { id: None, name, points, tip });
    }
    rows
}

// MARK: Keeping the Mac awake

fn refresh_blockers(app: &mut App) {
    let Some(ticket) = app.page_state.power.blockers.begin_if_due(5.0) else { return };
    crate::app::job_then(sleep::current_blockers, move |app, current| {
        app.page_state.power.blockers.finish(ticket, current);
    });
}

/// The assertion's name exactly as the process gave it (AssertName).
fn blocker_reason(b: &SleepBlocker) -> String {
    if b.reason.is_empty() { "No reason given".into() } else { b.reason.clone() }
}

/// Whether a reason reads as words rather than an identifier such as a bundle id.
fn reads_as_words(reason: &str) -> bool {
    reason.contains(' ') && !reason.contains('<')
}

/// One app holding off sleep, however many assertions it holds.
struct Holder<'a> {
    first: &'a SleepBlocker,
    reasons: Vec<String>,
    stops_sleep: bool,
    since: Option<f64>,
}

/// The blockers, one per app: the longest hold, and the plainest of its reasons first.
fn holders(list: &[SleepBlocker]) -> Vec<Holder<'_>> {
    let key = |x: &SleepBlocker| x.bundle_path.clone().unwrap_or_else(|| x.name.clone());
    let mut out: Vec<Holder> = Vec::new();
    for b in list {
        let reason = blocker_reason(b);
        let i = match out.iter().position(|h| key(h.first) == key(b)) {
            Some(i) => i,
            None => {
                out.push(Holder { first: b, reasons: Vec::new(), stops_sleep: false, since: None });
                out.len() - 1
            }
        };
        let h = &mut out[i];
        if !h.reasons.contains(&reason) {
            h.reasons.push(reason);
        }
        h.stops_sleep |= b.kind == BlockerKind::System;
        h.since = match (h.since, b.since) {
            (Some(a), Some(c)) => Some(a.min(c)),
            (a, c) => a.or(c),
        };
    }
    for h in &mut out {
        h.reasons.sort_by_key(|r| !reads_as_words(r));
    }
    out
}


impl Holder<'_> {
    /// What the hold means on hover: what it stops, who holds it, since when, and its reasons,
    /// the first only when it was not drawn in the row (`first`).
    fn tip(&self, now: f64, first: Option<&str>) -> String {
        let b = self.first;
        let what = if self.stops_sleep { "Keeps the Mac from sleeping when idle" } else { "Keeps the display from sleeping when idle" };
        let via = b.holder_name.as_ref().map(|n| format!("\nHeld through {n} (PID {})", b.holder_pid)).unwrap_or_default();
        let since = self.since.map(|s| format!("\nSince {}", fmt::when(s, now))).unwrap_or_default();
        let first = first.map(|r| format!("\n{r}")).unwrap_or_default();
        let others: String = self.reasons.iter().skip(1).map(|r| format!("\n{r}")).collect();
        format!("{what}\nPID {}{via}{since}{first}{others}", b.pid)
    }
}

/// When a moment on the chart was, short enough for a tile's label: the time today, the weekday
/// and time this week, the date and time before that.
fn tile_time(date: f64, window: f64) -> String {
    let age = velm_core::sys::now() - date;
    if velm_core::time::same_day(date, velm_core::sys::now()) {
        time_label(date, window)
    } else if age < 6.0 * 86400.0 {
        velm_core::time::format(date, "%a %H:%M")
    } else {
        velm_core::time::format(date, "%-d %b %H:%M")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velm_core::models::{Adapter, BatteryDetail, PortReading};

    /// The battery as a MacBook Pro on macOS 27 reported it, charging from a 60 W adapter.
    fn charging() -> BatterySnapshot {
        let detail = BatteryDetail {
            remaining_mah: Some(1943),
            full_mah: Some(6071),
            design_mah: Some(6249),
            pack_temperature: Some(31.19),
            input_watts: Some(57.739),
            mac_watts: Some(24.681),
            battery_watts: Some(33.058),
            input_volts: Some(19.289),
            adapter: Some(Adapter { description: Some("pd charger".into()), watts: Some(60) }),
            thermally_limited: Some(0),
            cell_volts: vec![3.911, 3.903, 3.905],
            coldest: Some(11.0),
            hottest: Some(41.0),
        };
        BatterySnapshot {
            present: true,
            percent: 33,
            is_charging: true,
            on_ac: true,
            minutes_remaining: Some(208),
            cycle_count: Some(58),
            design_cycles: Some(1000),
            health_percent: Some(98),
            condition: Some("Good".into()),
            voltage: 11.721,
            amperage: 3.06,
            system_power: Some(24.681),
            adapter_watts: Some(60),
            detail: Some(Box::new(detail)),
            ..Default::default()
        }
    }

    /// The same, unplugged and drawing 9.31 W, with the telemetry the gauge gives on battery.
    fn on_battery() -> BatterySnapshot {
        let mut b = charging();
        (b.on_ac, b.is_charging, b.amperage, b.minutes_remaining, b.adapter_watts) = (false, false, -0.794, Some(312), None);
        let d = b.detail.as_mut().unwrap();
        (d.input_watts, d.battery_watts, d.adapter, d.mac_watts) = (None, Some(-9.307), None, Some(9.307));
        b
    }

    /// Each fact as (name, value).
    fn shown(facts: &[Fact]) -> Vec<(&str, &str)> {
        facts.iter().map(|f| (f.name.as_str(), f.value.as_str())).collect()
    }

    fn value<'a>(facts: &'a [Fact], name: &str) -> Option<&'a str> {
        facts.iter().find(|f| f.name == name).map(|f| f.value.as_str())
    }

    /// The first figure in a value, as a number: "24.68 W" is 24.68.
    fn figure(value: &str) -> f64 {
        value.trim_start_matches(['+', '−']).split(' ').next().unwrap().parse().unwrap()
    }

    #[test]
    fn the_power_rows_add_up_as_printed() {
        let f = power_facts(&charging());
        assert_eq!(
            shown(&f),
            vec![("From the adapter", "57.74 W"), ("Used by the Mac", "24.68 W"), ("Into the battery", "+33.06 W"), ("Adapter", "60 W · pd charger")]
        );
        // What a person adds up on screen comes to what came in, within the last digit's rounding.
        let v = |name: &str| figure(value(&f, name).unwrap());
        assert!((v("Used by the Mac") + v("Into the battery") - v("From the adapter")).abs() <= 0.01);
    }

    #[test]
    fn the_power_rows_cover_every_way_power_can_flow() {
        // On battery the caption already says what the Mac draws: no table.
        assert!(power_facts(&on_battery()).is_empty());

        // The battery helping an adapter too small for the load: negative into it.
        let mut b = charging();
        (b.is_charging, b.amperage) = (false, -0.5);
        let d = b.detail.as_mut().unwrap();
        (d.input_watts, d.mac_watts, d.battery_watts) = (Some(28.0), Some(33.86), Some(-5.86));
        assert_eq!(value(&power_facts(&b), "Into the battery"), Some("−5.86 W"));

        // Before the page's detail arrives: the Mac's draw, the battery's side and the wattage.
        let mut b = charging();
        b.detail = None;
        assert_eq!(shown(&power_facts(&b)), vec![("Used by the Mac", "24.68 W"), ("Into the battery", "+35.87 W"), ("Adapter", "60 W")]);
        (b.adapter_watts, b.system_power, b.amperage) = (None, None, 0.0);
        assert_eq!(shown(&power_facts(&b)), vec![("Into the battery", "0.00 W"), ("Adapter", "Wattage not reported")]);

        // Held back for heat: said, and only then.
        let mut b = charging();
        b.detail.as_mut().unwrap().thermally_limited = Some(754);
        assert_eq!(value(&power_facts(&b), "Slowed by heat"), Some("12m"));
        b.detail.as_mut().unwrap().thermally_limited = None;
        assert_eq!(value(&power_facts(&b), "Slowed by heat"), None);
    }

    #[test]
    fn the_battery_view_gives_the_cycles_the_charge_the_cells_and_the_heat() {
        let b = charging();
        let read = |b: &BatterySnapshot, f: bool| -> Vec<(&'static str, String, usize)> { battery_view(b, f).readings.into_iter().map(|r| (r.name, r.value, r.steps)).collect() };
        let all = read(&b, false);
        let names: Vec<_> = all.iter().map(|r| r.0).collect();
        assert!(names.ends_with(&["Charge left", "Cell balance", "Lifetime range"]));
        let get = |n: &str| all.iter().find(|r| r.0 == n).unwrap().clone();
        assert_eq!(get("Charge left").1, "1,943 mAh");
        // 3.911 - 3.903 V.
        assert_eq!(get("Cell balance").1, "8 mV apart");
        assert_eq!(get("Lifetime range").1, "11\u{b0}C to 41\u{b0}C");
        assert_eq!(read(&b, true).iter().find(|r| r.0 == "Lifetime range").unwrap().1, "52\u{b0}F to 106\u{b0}F");
        // 1,943 of 6,071 mAh is a third: four steps of ten.
        assert_eq!(get("Charge left").2, 4);

        // One group of cells has no balance to give; a charge left without a full charge to set
        // it against is left out.
        let mut b = charging();
        b.cycle_count = None;
        b.detail = Some(Box::new(BatteryDetail { cell_volts: vec![4.2], remaining_mah: Some(100), ..Default::default() }));
        assert!(battery_view(&b, false).readings.is_empty());
        // The balance is between the fullest and emptiest group wherever they sit.
        b.detail = Some(Box::new(BatteryDetail { cell_volts: vec![3.9, 4.0125, 3.95], ..Default::default() }));
        assert_eq!(read(&b, false)[0].1, "113 mV apart");
    }

    #[test]
    fn figures_are_written_to_the_precision_the_gauge_gives() {
        assert_eq!((watts(57.7394), watts(0.004), watts(-1.0)), ("57.74 W".into(), "0.00 W".into(), "0.00 W".into()));
        assert_eq!((signed_watts(1.5), signed_watts(-1.5), signed_watts(0.0)), ("+1.50 W".into(), "−1.50 W".into(), "0.00 W".into()));
        assert_eq!((fine_temperature(31.19, false), fine_temperature(100.0, true)), ("31.2°C".into(), "212.0°F".into()));
        let mut b = charging();
        b.temperature = Some(29.0);
        assert_eq!(temperature_tip(&b, false), "From the battery's own sensor: 31.2°C");
        assert_eq!(temperature_tip(&b, true), "From the battery's own sensor: 88.1°F");
        b.detail = None;
        assert_eq!(temperature_tip(&b, false), "From the Mac's sensor next to the battery: 29.0°C");
        b.temperature = None;
        assert_eq!(temperature_tip(&b, false), "This Mac's battery doesn't report its temperature");
    }

    fn session(start: f64, end: f64, ended: bool) -> DischargeSession {
        let mut s = DischargeSession::new(start, 90, velm_core::discharge::Origin::Seen);
        s.last_seen = end;
        if ended {
            s.stage = velm_core::discharge::Stage::Ended;
        }
        s
    }

    #[test]
    fn a_stretch_on_battery_shows_while_it_goes_on_and_for_a_day_after() {
        let now = 1_000_000.0;
        assert!(is_shown(&session(now - 10.0, now, false), now), "one just begun");
        assert!(is_shown(&session(now - 3600.0, now - 3300.0, true), now), "five minutes, ended just now");
        assert!(!is_shown(&session(now - 3600.0, now - 3301.0, true), now), "under five minutes");
        assert!(is_shown(&session(now - 90_000.0, now - 86_399.0, true), now), "ended a day ago, less a second");
        assert!(!is_shown(&session(now - 90_000.0, now - 86_400.0, true), now), "ended a day ago");
    }

    #[test]
    fn points_of_charge_are_always_to_one_decimal() {
        assert_eq!(points_text(0.0), "under 0.1%");
        assert_eq!(points_text(-0.3), "under 0.1%");
        assert_eq!(points_text(0.049), "under 0.1%");
        assert_eq!(points_text(0.05), "0.1%");
        assert_eq!(points_text(12.345), "12.3%");
        assert_eq!(points_text(84.25), "84.2%");
    }

    fn blocker(pid: i32, name: &str, reason: &str, kind: BlockerKind, kind_name: &str, since: Option<f64>, bundle: Option<&str>) -> SleepBlocker {
        SleepBlocker {
            pid,
            name: name.into(),
            holder_pid: pid,
            holder_name: None,
            reason: reason.into(),
            kind,
            assertion_type: kind_name.into(),
            since,
            assertion_id: pid as i64,
            is_system: false,
            bundle_path: bundle.map(str::to_owned),
        }
    }

    #[test]
    fn power_assertions_group_by_app_with_the_plainest_reason_first() {
        let list = [
            blocker(10, "T3 Code", "com.t3.caffeinate", BlockerKind::Display, "PreventUserIdleDisplaySleep", Some(500.0), Some("/Applications/T3 Code.app")),
            blocker(11, "T3 Code", "caffeinate command-line tool", BlockerKind::System, "PreventUserIdleSystemSleep", Some(300.0), Some("/Applications/T3 Code.app")),
            blocker(11, "T3 Code", "caffeinate command-line tool", BlockerKind::System, "PreventUserIdleSystemSleep", None, Some("/Applications/T3 Code.app")),
            blocker(20, "backupd", "", BlockerKind::Display, "PreventUserIdleDisplaySleep", None, None),
            blocker(21, "backupd", "<Time Machine>", BlockerKind::Display, "PreventUserIdleDisplaySleep", Some(100.0), None),
        ];
        let h = holders(&list);
        assert_eq!(h.len(), 2, "one row per app, by bundle or else by name");
        assert_eq!(h[0].reasons, vec!["caffeinate command-line tool", "com.t3.caffeinate"]);
        assert!(h[0].stops_sleep, "any system hold stops sleep");
        assert_eq!(h[0].since, Some(300.0), "held since the earliest");
        assert_eq!(h[1].reasons, vec!["No reason given", "<Time Machine>"]);
        assert!(!h[1].stops_sleep);
        assert_eq!(h[1].since, Some(100.0));
        assert!(reads_as_words("Supercharge - Keep Awake"));
        assert!(!reads_as_words("com.apple.backupd"));
        assert!(!reads_as_words("<Time Machine> backup"));
    }

    #[test]
    fn partners_are_written_as_people_write_them() {
        assert_eq!(partner_name("pd charger"), "PD charger");
        assert_eq!(partner_name("usb device"), "usb device");
        assert_eq!(partner_name(""), "");
        assert!(PortReading { id: 2, partner: None, volts: 19.3, amps: 2.99 }.is_live());
    }
}

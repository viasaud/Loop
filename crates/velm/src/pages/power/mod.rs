//! The Power page (the Battery page; on a Mac without a battery, the Mac's draw), in the shared
//! kit's cards. Top to bottom:
//!
//! - the charge: its figures (the charge, the time left or to full, what the Mac uses or what flows
//!   into the battery, the temperature) as a sheet, then a chart of ticks over the range with the
//!   stretch on battery in a lane under it, the draw's average and peak in the foot. Pointed at,
//!   the chart's moment fills the first figure;
//! - where the charge went since the Mac was unplugged (or the power flowing now), and sleep;
//! - the apps (`energy`), over the week or since unplugged;
//! - the battery's own figures, what keeps the Mac awake, and the USB-C ports.
//!
//! The smaller cards are in `cards`. Without a battery the figures are the draw and its energy,
//! the chart is of the draw, and there is no battery card.

mod cards;
mod energy;
pub mod fake;

use crate::kit::{self, buckets, even_columns, event_lane, rate_top, sheet, tick_chart, tick_count, EventMark, TickColumn, Fact, GUTTER, MAX_W, SheetCell, Stat, past, capitalized, plural, split_unit, Figure, page_title};
use crate::app::App;
use crate::store::ChartRange;
use crate::ui::chart::{time_label, time_weighted};
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::palette::PARTS;
use crate::ui::theme::{palette, role, text, Color, HEALTHY_HUE};
use crate::ui::widgets::{write};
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
    fake: fake::enable,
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

/// A time of minutes as a figure: "7h 59m", or "59m".
fn minutes_figure(minutes: i64) -> Figure {
    let (h, m) = (minutes / 60, minutes % 60);
    if h > 0 { vec![(h.to_string(), "h".into()), (m.to_string(), "m".into())] } else { vec![(m.to_string(), "m".into())] }
}

/// A formatted reading such as "12.0 W" as a figure.
fn reading_figure(reading: &str) -> Figure {
    vec![split_unit(reading)]
}

/// How many of a ladder's ten steps a fraction lights, at least one.
fn ladder_steps(fraction: f64) -> usize {
    ((fraction * 10.0).ceil().max(1.0) as usize).min(10)
}

/// The colour of a charge (0 to 1): mint, warning when low, error when nearly out.
fn charge_ink(fraction: f64) -> Color {
    if fraction < 0.1 {
        role::ERROR
    } else if fraction < 0.2 {
        role::WARNING
    } else {
        palette::MINT
    }
}

/// A moment pointed at on the chart: when it was, and the value there as the chart plots it.
struct Moment {
    when: String,
    value: f64,
}

/// The sheet's quiet meter, filled `share` of the way (0 to 1).
fn quiet_meter(share: f64) -> Option<Vec<(f64, Color)>> {
    Some(vec![(share.clamp(0.0, 1.0) * 100.0, palette::GRAY_8)])
}

/// The cells of a Mac with a battery: the charge (or, pointed at, the chart's moment with its label
/// saying when), the time left or to full, what the Mac uses or what flows into the battery, and
/// the temperature.
fn charge_cells(app: &App, b: &BatterySnapshot, at: Option<&Moment>) -> Vec<SheetCell> {
    let st = &app.store;
    let none = || vec![("\u{2014}".to_string(), String::new())];
    let (percent, label) = at.map_or((b.percent as f64, "Charge".to_string()), |m| (m.value * 100.0, m.when.clone()));
    let ink = charge_ink(percent / 100.0);
    let mut charge = SheetCell::new(label, vec![((percent.round() as i64).to_string(), "%".into())]);
    charge.ink = ink;
    charge.meter = Some(vec![(percent, ink)]);

    let elapsed = st.discharge.as_ref().filter(|s| !s.ended()).map(|s| s.duration());
    let mut second = if b.on_ac && b.fully_charged {
        SheetCell::new("Until full", vec![("Full".into(), String::new())])
    } else if b.on_ac && !b.is_charging {
        let mut c = SheetCell::new("Until full", none());
        c.tip = Some("Not charging".into());
        c
    } else {
        let share = match (b.on_ac, elapsed, b.minutes_remaining) {
            (false, Some(d), Some(m)) => d / (d + m as f64 * 60.0),
            _ => 0.0,
        };
        let mut c = SheetCell::new(if b.on_ac { "Until full" } else { "Time left" }, b.minutes_remaining.map_or_else(none, minutes_figure));
        c.meter = (share > 0.0).then(|| quiet_meter(share)).flatten();
        c
    };
    second.ink = palette::GRAY_10;

    let mut third = if b.on_ac {
        let flow = battery_flow(b);
        let adapter = b.detail.as_deref().and_then(|d| d.adapter.as_ref()).and_then(|a| a.watts).or(b.adapter_watts);
        let mut c = SheetCell::new(if b.is_charging { "Charging" } else { "Into the battery" }, reading_figure(&signed_watts_short(flow)));
        c.meter = quiet_meter(adapter.map_or(0.0, |w| flow.abs() / w as f64));
        c.tip = Some("The share of incoming power that goes into the battery. Negative when the battery is helping the adapter keep up".into());
        c
    } else {
        let draw = mac_draw(b);
        let mut c = SheetCell::new("Using", draw.map_or_else(none, |w| reading_figure(&fmt::power(w))));
        c.meter = quiet_meter(draw.map_or(0.0, |w| w / 30.0));
        c.tip = Some("What the Mac is using right now".into());
        c
    };
    third.ink = palette::GRAY_10;

    let t = b.temperature;
    let mut fourth = SheetCell::new("Temperature", t.map_or_else(none, |t| reading_figure(&fmt::temperature(t, st.settings.fahrenheit))));
    fourth.meter = quiet_meter(t.map_or(0.0, |t| t / 90.0));
    fourth.tip = Some(temperature_tip(b, st.settings.fahrenheit));
    vec![charge, second, third, fourth]
}

/// Watts into (+) or out of (\u{2212}) the battery, to a tenth, for a cell.
fn signed_watts_short(w: f64) -> String {
    format!("{}{}", if w < 0.0 { "\u{2212}" } else if w > 0.0 { "+" } else { "" }, fmt::power(w.abs()))
}

/// What a Mac without a battery drew over the range: its highest, its average, and the energy.
struct Totals {
    peak: f64,
    joules: Option<f64>,
}

fn power_totals(st: &crate::store::Store, range: ChartRange) -> Totals {
    let all = st.series(MetricKey::Power, range, usize::MAX);
    let weighted = time_weighted(&all);
    Totals { peak: all.iter().map(|p| p.value).fold(0.0, f64::max), joules: weighted.map(|t| t.1).filter(|_| all.len() > 1) }
}

/// The cells of a Mac without a battery: what it uses now (or, pointed at, at that moment) and
/// the energy it used over the range. The average and peak are in the card's foot.
fn power_cells(app: &App, b: &BatterySnapshot, range: ChartRange, totals: &Totals, at: Option<&Moment>) -> Vec<SheetCell> {
    let none = || vec![("\u{2014}".to_string(), String::new())];
    let share = |w: f64| if totals.peak > 0.0 { w / totals.peak } else { 0.0 };
    let (watts, label) = at.map_or((b.system_power, "Using".to_string()), |m| (Some(m.value), m.when.clone()));
    let mut using = SheetCell::new(label, watts.map_or_else(none, |w| reading_figure(&fmt::power(w))));
    using.meter = quiet_meter(share(watts.unwrap_or(0.0)));
    using.tip = at.is_none().then(|| "What the Mac is using right now".to_string());
    let mut energy = SheetCell::new("Energy", totals.joules.map_or_else(none, |j| reading_figure(&fmt::energy(j))));
    energy.tip = Some(format!("Total energy the Mac used {}", app.store.span_label(range)));
    vec![using, energy]
}

/// The Power page: the header, then the cards.
pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    refresh_blockers(app);
    let app = &*app;
    let w = w.min(MAX_W);
    let st = &app.store;
    let b = fake::battery(&st.snapshot.battery).unwrap_or_else(|| st.snapshot.battery.clone());
    let end = st.snapshot.date;
    let has_battery = b.present;

    // The header: the name, and under it a condition macOS isn't happy with.
    let mut cy = y + page_title(ui, PAGE.title, x, y, w);
    if let Some(c) = b.condition.as_ref().filter(|_| has_battery && !condition_is_good(&b)) {
        let l = c.to_lowercase();
        let color = if l.contains("now") || l.contains("check") { role::ERROR } else { role::WARNING };
        write(ui, text::META.ink(color), &capitalized(&l), Rect::new(x, cy, w, 16.0), Align::Left);
        cy += crate::kit::SUMMARY_H;
    }
    cy += GUTTER;

    let range = if has_battery { charge_range(app) } else { st.chart_range(PageId::Battery) };
    let ranges = st.page_ranges(PageId::Battery);
    let session = st.discharge.clone().filter(|s| has_battery && is_shown(s, end));
    cy += charge_card(app, ui, &b, range, &ranges, session.as_ref(), x, cy, w) + GUTTER;

    // Where the charge went (or the power flowing now), sleep, then the apps.
    let stretch = session.as_ref().map(|s| stretch_view(app, s));
    if let Some((u, _)) = &stretch {
        cy += cards::since_unplugged(ui, u, x, cy, w) + GUTTER;
    } else {
        let flow = power_facts(&b);
        if !flow.is_empty() {
            cy += cards::power_now(ui, &flow, x, cy, w) + GUTTER;
        }
    }
    if let Some(s) = sleep_view(app) {
        cy += cards::sleep(ui, &s, x, cy, w) + GUTTER;
    }
    cy += energy::apps_card(app, ui, stretch.as_ref().map(|s| &s.1), x, cy, w) + GUTTER;

    // The battery's figures, what keeps the Mac awake, and the USB-C ports.
    if has_battery {
        cy += cards::battery(ui, &battery_view(&b, st.settings.fahrenheit), x, cy, w) + GUTTER;
    }
    let held = app.page_state.power.blockers.get().map(|l| holders(l)).unwrap_or_default();
    cy += cards::awake(app, ui, &held, x, cy, w);
    let ports = &st.snapshot.sensors.ports;
    if !ports.is_empty() {
        cy += GUTTER;
        cy += cards::ports(ui, &port_cells(ports), port_foot(&b, ports).as_ref(), x, cy, w);
    }
    cy - y
}

/// The chart's ticks are this tall, their top's label included.
const CHART_H: f64 = 96.0;
/// The narrowest a figure's cell gets before a sheet takes another row.
const CELL_MIN: f64 = 128.0;

/// The charge (or the draw) over the range as the page's leading card: the cells in a sheet, a
/// chart of ticks as every page draws its history with the stretch on battery in a lane under it,
/// and the draw's average and peak in the foot. Pointed at, the chart's moment fills the first
/// cell. Returns the card's height.
#[allow(clippy::too_many_arguments)]
fn charge_card(app: &App, ui: &mut Ui, b: &BatterySnapshot, range: ChartRange, ranges: &[ChartRange], session: Option<&DischargeSession>, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let end = st.snapshot.date;
    let has_battery = b.present;
    let window = range.seconds();
    let start = end - window;
    let [peak, average] = Stat::peak_average(st, MetricKey::Power, range, fmt::power);
    let totals = (!has_battery).then(|| power_totals(st, range));
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        crate::kit::range_tabs(ui, PageId::Battery, ranges, right, mid - 16.0, range);
    };
    // The foot: what the Mac drew over the range, on average and at most.
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        let ends = [("power.average", "Average", average.value.as_str(), average.tip.as_deref()), ("power.peak", "Peak", peak.value.as_str(), peak.tip.as_deref())];
        kit::foot_ends(ui, ends, x, y, w);
    };
    // The stretch on battery in view, from unplugging to plugging in again.
    let marks: Vec<EventMark> = session
        .map(|s| {
            let at = |t: f64| velm_core::time::format(t, "%H:%M");
            let tip = if s.ended() { format!("On battery from {} to {}", at(s.start), at(s.last_seen)) } else { format!("On battery since {}", at(s.start)) };
            EventMark { key: "battery".into(), from: s.start, to: s.ended().then_some(s.last_seen), ink: palette::MINT, tip, click: None }
        })
        .into_iter()
        .collect();
    let mut head = kit::Card::new("bolt", if has_battery { "Charge" } else { "Power" }).badge().foot(&foot);
    if ranges.len() > 1 {
        head = head.control(&control);
    }
    kit::card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let n = tick_count(w);
        let key = if has_battery { MetricKey::Battery } else { MetricKey::Power };
        let points = st.series_steps(key, range, n * 4);
        let values = buckets(&points, start, end, n);
        // The charge is a share of a full battery; the draw goes up to a round figure over its peak.
        let (top, label) = if has_battery {
            (1.0, "100%".to_string())
        } else {
            let top = rate_top(values.iter().flatten().copied().fold(0.0, f64::max), 10.0, 1.0, 1000.0);
            (top, fmt::power(top))
        };
        let ink = |v: f64| if has_battery { charge_ink(v) } else { HEALTHY_HUE.main };
        let columns: Vec<TickColumn> = values.iter().map(|v| v.map(|v| vec![((v / top).clamp(0.0, 1.0), ink(v))])).collect();
        let cells = |at: Option<&Moment>| match &totals {
            None => charge_cells(app, b, at),
            Some(t) => power_cells(app, b, range, t, at),
        };
        // The figures' height is the same at any moment, so the chart under them is drawn first
        // and they can show the moment it is pointed at.
        let now = cells(None);
        let cols = even_columns(now.len(), w, CELL_MIN);
        let chart_y = y + ui.measure(|ui| sheet(ui, &now, cols, x, y, w)) + 16.0;
        if !has_battery && st.has_data && b.system_power.is_none() && columns.iter().all(Option::is_none) {
            sheet(ui, &now, cols, x, y, w);
            let empty = "This Mac doesn't report how much power it uses";
            write(ui, text::MUTED, empty, Rect::new(x, chart_y + CHART_H / 2.0 - 10.0, w, 20.0), Align::Center);
            return chart_y + CHART_H - y;
        }
        let pointed = tick_chart(ui, if has_battery { "battery.chart" } else { "power.chart" }, &columns, &label, Rect::new(x, chart_y, w, CHART_H));
        let lane = event_lane(ui, "power.events", &marks, (start, end), Rect::new(x, chart_y, w, CHART_H));
        past::axis(ui, window, end, x, chart_y + CHART_H + lane, w);
        let moment = pointed.and_then(|i| {
            let column_end = start + (i + 1) as f64 * window / n as f64;
            let date = points.iter().rev().find(|p| p.date < column_end)?.date;
            Some(Moment { when: tile_time(date, window), value: values[i]? })
        });
        match &moment {
            Some(m) => sheet(ui, &cells(Some(m)), cols, x, y, w),
            None => sheet(ui, &now, cols, x, y, w),
        };
        chart_y + CHART_H + lane + 26.0 - y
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
        summary: format!("{} \u{b7} {}%", fmt::duration(session.duration()), if used > 0 { format!("\u{2212}{used}") } else { "0".to_string() }),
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
        asleep: minutes_figure((s.asleep / 60.0).round() as i64),
        awake: minutes_figure(((86400.0 - s.asleep).max(0.0) / 60.0).round() as i64),
        by_you: s.wakes_by_person,
        by_itself: s.wakes_on_its_own,
        tip: s.causes.first().map(|(cause, n)| format!("Mostly {cause}, {}", plural(n.max(&0).to_owned() as usize, "time"))),
        now,
    })
}

/// The battery's own figures: its health, and four readings each with a ladder. A reading the
/// gauge leaves out is left out.
fn battery_view(b: &BatterySnapshot, fahrenheit: bool) -> cards::Battery {
    let ladder = ladder_steps;
    let mut readings = Vec::new();
    if let Some(n) = b.cycle_count {
        let design = b.design_cycles.unwrap_or(1000).max(1);
        let figure = vec![(fmt::count(n), format!("of {}", fmt::count(design)))];
        readings.push(cards::Reading { name: "Cycles", figure, steps: ladder(n as f64 / design as f64), tip: "Full charges the battery has been through, against what it is designed for".into() });
    }
    if let Some(d) = b.detail.as_deref() {
        if let (Some(left), Some(full)) = (d.remaining_mah, d.full_mah) {
            let tip = format!("Out of {} mAh, what the battery can hold when full today, as it measures itself", fmt::count(full));
            readings.push(cards::Reading { name: "Charge left", figure: vec![(fmt::count(left), "mAh".into())], steps: ladder(left as f64 / full.max(1) as f64), tip });
        }
        if d.cell_volts.len() > 1 {
            let (lo, hi) = d.cell_volts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| (lo.min(v), hi.max(v)));
            let mv = (hi - lo) * 1000.0;
            let tip = "The voltage gap between the fullest and emptiest groups of cells. A healthy battery keeps it within a few tens of millivolts; a growing gap means one group is wearing out faster";
            readings.push(cards::Reading { name: "Cell balance", figure: vec![(format!("{mv:.0}"), "mV apart".into())], steps: ladder(1.0 - mv / 50.0), tip: tip.into() });
        }
        if let (Some(lo), Some(hi)) = (d.coldest, d.hottest) {
            let t = |c: f64| split_unit(&fmt::temperature(c, fahrenheit));
            let ((lo_n, unit), (hi_n, hi_unit)) = (t(lo), t(hi));
            let tip = "The coldest and hottest the battery has been since it was made. Heat wears batteries out faster than anything else";
            readings.push(cards::Reading { name: "Lifetime range", figure: vec![(lo_n, format!("{unit} to")), (hi_n, hi_unit)], steps: ladder((hi - lo) / 60.0), tip: tip.into() });
        }
    }
    cards::Battery { health: b.health_percent, readings }
}

/// A cell for each port: its number, and what it carries in watts, lit while power flows.
fn port_cells(ports: &[PortReading]) -> Vec<SheetCell> {
    ports
        .iter()
        .map(|p| {
            let live = p.is_live();
            let mut c = SheetCell::new(format!("Port {}", p.id), vec![("\u{2014}".to_string(), String::new())]);
            if live {
                let (n, unit) = split_unit(&fmt::power(p.watts()));
                let way = if p.partner.as_deref().is_none_or(|n| n.contains("charger")) { "in" } else { "out" };
                c.figure = vec![(n, format!("{unit} {way}"))];
                c.ink = palette::MINT;
                c.tip = Some(format!("{:.3} V at {:.3} A", p.volts, p.amps));
            } else {
                c.ink = palette::GRAY_8;
            }
            c
        })
        .collect()
}

/// What stands under the ports: the first live one, and what it is plugged into.
fn port_foot(b: &BatterySnapshot, ports: &[PortReading]) -> Option<(String, String)> {
    let p = ports.iter().find(|p| p.is_live())?;
    let adapter = b.detail.as_deref().and_then(|d| d.adapter.as_ref()).and_then(|a| a.description.clone());
    let charger = p.partner.as_deref().is_none_or(|n| n.contains("charger"));
    let partner = match (&adapter, charger, p.partner.as_deref()) {
        (Some(name), true, _) => name.clone(),
        (_, _, Some(name)) => partner_name(name),
        _ => "Connected".into(),
    };
    Some((format!("Port {}", p.id), partner))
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
        let read = |b: &BatterySnapshot, f: bool| -> Vec<(&'static str, String, usize)> { battery_view(b, f).readings.into_iter().map(|r| (r.name, r.figure.iter().map(|(n, u)| format!("{n} {u}")).collect::<Vec<_>>().join(" "), r.steps)).collect() };
        let all = read(&b, false);
        let names: Vec<_> = all.iter().map(|r| r.0).collect();
        assert!(names.ends_with(&["Charge left", "Cell balance", "Lifetime range"]));
        let get = |n: &str| all.iter().find(|r| r.0 == n).unwrap().clone();
        assert_eq!(get("Charge left").1, "1,943 mAh");
        // 3.911 - 3.903 V.
        assert_eq!(get("Cell balance").1, "8 mV apart");
        assert_eq!(get("Lifetime range").1, "11 \u{b0}C to 41 \u{b0}C");
        assert_eq!(read(&b, true).iter().find(|r| r.0 == "Lifetime range").unwrap().1, "52 \u{b0}F to 106 \u{b0}F");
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

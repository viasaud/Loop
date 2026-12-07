//! The Sensors page, in the shared kit's cards. Top to bottom:
//!
//! - the heat: the chip's hottest reading, macOS's thermal pressure and the fans as a sheet
//!   of figures, then a chart of ticks over the range, each column in the colour of its heat, the
//!   range's average and peak in the foot. Pointed at, the chart's moment fills the first figure;
//! - every sensor, by the part it is on: a row for each group with all its readings as ticks on
//!   one ruler of heat, its hottest standing tallest, and the part's temperature. A row opens to
//!   list each sensor;
//! - the fans, each a dial from its slowest to its top speed, beside the lid's angle and the light
//!   around the Mac.
//!
//! Every sensor is read on its own (the SMC's keys and the HID services); the page shows what a
//! person can act on: how hot each part runs, and how hard the fans work.

use crate::app::App;
use crate::kit::{dials, Scale, page_title, pair, range_tabs, sheet, spread_row, spread_scale, spread_span, split_unit, tick_chart, tick_count, buckets, card, detail_columns, even_columns, foot_ends, flip, past, quiet_row, unfold, Card, Dial, Figure, Half, SheetCell, SpreadRow, Stat, TickColumn, CARD_PAD, CARD_ROW, GUTTER, MAX_W};
use crate::pages::page::{Group, Page, Reads};
use crate::store::ChartRange;
use crate::ui::chart::{heat_color, load_color, temperature_bounds, time_label};
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::Rect;
use crate::ui::theme::{palette, role, Color};
use std::cell::RefCell;
use std::collections::HashSet;
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::link::PageId;
use velm_core::models::{FanReading, SensorGroup, SensorSnapshot, TemperatureReading, ThermalLevel, ThermalPressure};

pub mod fake;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    fake: fake::enable,
    figure: |st| st.snapshot.sensors.hottest().map(|h| velm_core::format::temperature(h.celsius, st.settings.fahrenheit)).unwrap_or_default(),
    // The SSD's and the battery pack's temperatures are shown here too.
    reads: Reads { temperatures: true, all_sensors: true, drive_health: true, battery_detail: true, ..Reads::NONE },
    explains: |alert| alert == "thermal",
    first_range: ChartRange::Fifteen,
    ..Page::new(PageId::Sensors, "Sensors", "thermometer.medium", Group::Hardware, render)
};

thread_local! {
    /// The groups opened to list their sensors.
    static OPEN: RefCell<HashSet<SensorGroup>> = RefCell::new(HashSet::new());
}

fn is_open(g: SensorGroup) -> bool {
    fake::all_open() || OPEN.with(|o| o.borrow().contains(&g))
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let made_up = fake::sensors(&st.snapshot.sensors);
    let s = made_up.as_ref().unwrap_or(&st.snapshot.sensors);
    let f = st.settings.fahrenheit;
    let w = w.min(MAX_W);
    let mut cy = y + page_title(ui, PAGE.title, x, y, w) + GUTTER;
    cy += temperature_card(app, ui, s, x, cy, w) + GUTTER;
    cy += groups_card(ui, s, f, x, cy, w);
    let mut halves: Vec<Half> = Vec::new();
    if !s.fans.is_empty() {
        halves.push(Box::new(|ui: &mut Ui, x, y, w, h| fans_card(ui, s, x, y, w, h)));
    }
    let around = surroundings(s);
    if !around.is_empty() {
        let one_column = !s.fans.is_empty();
        halves.push(Box::new(move |ui: &mut Ui, x, y, w, h| {
            let cols = if one_column { 1 } else { even_columns(around.len(), w - CARD_PAD * 2.0, 128.0) };
            card(ui, &Card::plain("Lid and light"), x, y, w, h, |ui, x, y, w| sheet(ui, &cells(&around), cols, x, y, w))
        }));
    }
    if !halves.is_empty() {
        cy += GUTTER;
        cy += pair(ui, &halves, x, cy, w);
    }
    cy - y
}

// MARK: Temperature

/// The chart's height, the row for its top's figure included.
const CHART_H: f64 = 96.0;
/// The narrowest a figure's cell gets before the sheet takes another row.
const CELL_MIN: f64 = 128.0;

/// How far along a temperature is, from room temperature to as hot as a Mac's chip runs.
fn heat_fraction(celsius: f64) -> f64 {
    ((celsius - 20.0) / (105.0 - 20.0)).clamp(0.0, 1.0)
}

/// The heat card: its figures, the chart of the hottest reading and the foot. Returns its
/// height.
fn temperature_card(app: &App, ui: &mut Ui, s: &SensorSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let f = st.settings.fahrenheit;
    let tenths = |c: f64| fmt::temperature_tenths(c, f);
    let range = st.chart_range(PageId::Sensors);
    let ranges = st.page_ranges(PageId::Sensors);
    let (window, end) = (range.seconds(), st.snapshot.date);
    let [peak, average] = Stat::peak_average(st, MetricKey::Temperature, range, tenths);
    let (peak, average) = match fake::no_history() {
        true => (Stat::new("—".into(), ""), Stat::new("—".into(), "")),
        false => (peak, average),
    };
    let average_tip = format!("The hottest sensor {}, weighted by time", crate::kit::span(st, range, "over"));
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        range_tabs(ui, PageId::Sensors, &ranges, right, mid - 16.0, range);
    };
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        foot_ends(ui, [("sensors.average", "Average", &average.value, Some(&average_tip)), ("sensors.peak", "Peak", &peak.value, peak.tip.as_deref())], x, y, w);
    };
    let mut head = Card::new(PAGE.symbol, "Heat").badge().foot(&foot);
    if ranges.len() > 1 {
        head = head.control(&control);
    }
    let hottest = s.hottest().map(|h| h.celsius);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let n = tick_count(w);
        let start = end - window;
        let points = if fake::no_history() { Vec::new() } else { st.series_steps(MetricKey::Temperature, range, n * 4) };
        let heat = buckets(&points, start, end, n);
        let highest = heat.iter().flatten().copied().chain(hottest).reduce(f64::max);
        let (lo, top) = temperature_bounds(f, highest);
        let columns: Vec<TickColumn> = heat.iter().map(|v| v.map(|v| vec![(((v - lo) / (top - lo)).clamp(0.0, 1.0), heat_color(v))])).collect();
        // The figures' height is the same at any moment, so the chart under them is drawn first
        // and they can show the moment it is pointed at.
        let now = temperature_cells(s, f, hottest, None);
        let cols = even_columns(now.len(), w, CELL_MIN);
        let chart_y = y + ui.measure(|ui| sheet(ui, &now, cols, x, y, w)) + 16.0;
        let pointed = tick_chart(ui, "sensors.chart", &columns, &fmt::temperature(top, f), Rect::new(x, chart_y, w, CHART_H));
        past::axis(ui, window, end, x, chart_y + CHART_H, w);
        let shown = pointed.and_then(|i| {
            let column_end = start + (i + 1) as f64 * window / n as f64;
            let date = points.iter().rev().find(|p| p.date < column_end)?.date;
            Some((heat[i]?, time_label(date, window)))
        });
        let cells = match shown {
            Some((v, when)) => temperature_cells(s, f, Some(v), Some(when)),
            None => now,
        };
        sheet(ui, &cells, cols, x, y, w);
        chart_y + CHART_H + 26.0 - y
    })
}

/// The heat card's figures: the chip's hottest reading (or, pointed at, the chart's moment
/// with its label saying when), macOS's thermal pressure, and the fastest fan.
fn temperature_cells(s: &SensorSnapshot, f: bool, celsius: Option<f64>, when: Option<String>) -> Vec<SheetCell> {
    let live = when.is_none();
    let mut hot = SheetCell::new(when.as_deref().unwrap_or("Hottest"), vec![celsius.map_or(("—".into(), String::new()), |c| split_unit(&fmt::temperature_tenths(c, f)))]);
    if let Some(c) = celsius {
        hot.ink = heat_color(c);
        hot.meter = Some(vec![(heat_fraction(c) * 100.0, heat_color(c))]);
    }
    hot.tip = match (live, s.hottest()) {
        (true, Some(h)) => Some(format!("The hottest of {} sensors, on the {}", s.chip_count(), h.group.label())),
        (false, Some(_)) => Some("The hottest sensor at that moment".into()),
        _ => None,
    };
    let (label, word, steps, ink) = pressure(s);
    let mut state = SheetCell::new(label, vec![(word.to_string(), String::new())]);
    state.ink = ink;
    state.ladder = Some((steps, ink));
    state.tip = Some(match s.pressure {
        Some(_) => "How hard macOS is slowing the Mac down to cool it".into(),
        None => "How hot macOS considers the Mac to be".into(),
    });
    let mut cells = vec![hot, state];
    if let Some(fast) = s.fans.iter().max_by(|a, b| a.rpm.total_cmp(&b.rpm)) {
        let on = fast.rpm >= 1.0;
        let mut fans = SheetCell::new(if s.fans.len() == 1 { "Fan" } else { "Fans" }, vec![if on { (fmt::count(fmt::whole(fast.rpm)), "rpm".into()) } else { ("Off".into(), String::new()) }]);
        let share = top_share(fast);
        fans.meter = Some(vec![(share * 100.0, load_color(role::HEALTHY, share))]);
        fans.tip = (s.fans.len() > 1 && on).then(|| fastest_of(s.fans.len()));
        cells.push(fans);
    }
    cells
}

/// What the sheet says of the heat: macOS's thermal pressure when it publishes one, else its
/// thermal state; the word, how many of a ladder's ten steps it lights, and its colour.
fn pressure(s: &SensorSnapshot) -> (&'static str, &'static str, usize, Color) {
    let state_ink = |level: usize| [role::HEALTHY, role::WARNING, role::ERROR][level.min(2)];
    match s.pressure {
        Some(p) => {
            let (steps, level) = match p {
                ThermalPressure::Nominal => (2, 0),
                ThermalPressure::Moderate => (5, 1),
                ThermalPressure::Heavy => (8, 2),
                ThermalPressure::Trapping | ThermalPressure::Sleeping => (10, 2),
            };
            ("Thermal pressure", p.label(), steps, state_ink(level))
        }
        None => {
            let (steps, level) = match s.thermal {
                ThermalLevel::Nominal => (2, 0),
                ThermalLevel::Fair => (5, 1),
                ThermalLevel::Serious => (8, 2),
                ThermalLevel::Critical => (10, 2),
            };
            ("Thermal state", s.thermal.label(), steps, state_ink(level))
        }
    }
}

// MARK: Groups

/// The sensors, gathered into what a person would recognise, each group's readings in order.
fn sensor_groups(s: &SensorSnapshot) -> Vec<(SensorGroup, Vec<&TemperatureReading>)> {
    SensorGroup::ALL
        .into_iter()
        .map(|g| (g, s.temperatures.iter().filter(|t| t.group == g).collect::<Vec<_>>()))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// The ruler's scale: from room temperature to past the hottest reading, as the chart's.
fn ruler_scale(s: &SensorSnapshot, f: bool) -> (f64, f64) {
    let hottest = s.temperatures.iter().map(|t| t.celsius).fold(90.0, f64::max);
    temperature_bounds(f, Some(hottest))
}

/// Every group of sensors as a row: its name, how many sensors it has, all of them on one ruler
/// of heat, and its temperature; a row opens to list its sensors, hottest first. The scale's
/// names are in the foot.
fn groups_card(ui: &mut Ui, s: &SensorSnapshot, f: bool, x: f64, y: f64, w: f64) -> f64 {
    let groups = sensor_groups(s);
    let count = s.temperatures.len().to_string();
    let scale = ruler_scale(s, f);
    let marks = scale_marks(scale, f);
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        let (lead, span) = spread_span(w);
        spread_scale(ui, &marks, x + lead, y + (CARD_ROW - 16.0) / 2.0, span);
    };
    let mut head = Card::plain("Temperatures");
    if !groups.is_empty() {
        head = head.count(&count).foot(&foot);
    }
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        if groups.is_empty() {
            return quiet_row(ui, "No temperature readings", x, y, w);
        }
        let mut cy = y;
        for (i, (group, readings)) in groups.iter().enumerate() {
            let g = *group;
            let open = is_open(g);
            let row = group_row(g, readings, f, open);
            let top = cy;
            let key = format!("sensors.group.{}", g.label());
            let (h, _) = unfold(ui, &key, open, x - CARD_PAD, top, w + CARD_PAD * 2.0, |ui, full| {
                let tip = |from: f64, to: f64| tick_tip(readings, from, to, f);
                let mut hy = top + spread_row(ui, &row, &Scale { range: scale, ink: &heat_color, tip: &tip }, i == 0, x, top, w);
                if full {
                    hy += detail_columns(ui, &sensor_lines(readings, f), 2, x, hy, w) + 10.0;
                }
                hy - top
            });
            cy += h;
        }
        cy - y
    })
}

/// The names under the ruler: its two ends and where the heat turns to a warning.
fn scale_marks(scale: (f64, f64), f: bool) -> Vec<(f64, String)> {
    let at = |c: f64| (c - scale.0) / (scale.1 - scale.0);
    vec![(0.0, fmt::temperature(scale.0, f)), (at(70.0), fmt::temperature(70.0, f)), (1.0, fmt::temperature(scale.1, f))]
}

/// A group's row: its name, its count, its readings and its temperature, and what opens it.
fn group_row<'a>(g: SensorGroup, readings: &[&TemperatureReading], f: bool, open: bool) -> SpreadRow<'a> {
    let name = g.label();
    let (amount, tip, celsius) = group_summary(name, readings, &|c| fmt::temperature_tenths(c, f));
    let click = action(move |_| OPEN.with(|o| flip(&mut o.borrow_mut(), g)));
    SpreadRow {
        key: format!("sensors.row.{name}"),
        name,
        aside: amount,
        values: readings.iter().map(|r| r.celsius).collect(),
        needle: Some(celsius),
        value: fmt::temperature_tenths(celsius, f),
        open: Some(open),
        click: Some(click),
        tip: (!tip.is_empty()).then_some(tip),
    }
}

/// A group's row: how many sensors it has, the tip describing the ones besides its own reading,
/// and the temperature it shows: the part's own reading when it has one, else its hottest sensor.
fn group_summary(name: &str, readings: &[&TemperatureReading], t: &dyn Fn(f64) -> String) -> (String, String, f64) {
    let rest: Vec<&TemperatureReading> = readings.iter().copied().filter(|r| !r.own).collect();
    let g = Spread::of(&rest);
    let hottest = readings.iter().find(|r| r.own).map_or_else(|| Spread::of(readings).hottest, |r| r.celsius);
    let amount = crate::kit::plural(readings.len(), "sensor");
    let tip = match rest.as_slice() {
        [] => String::new(),
        [one] if one.name.starts_with(name) => String::new(),
        [one] => one.name.clone(),
        _ if t(g.coolest) == t(g.hottest) => format!("All {} read the same", crate::kit::plural(rest.len(), "sensor")),
        // The average is left out where it reads as the row's own figure.
        _ if t(g.mean) == t(hottest) => format!("Coolest {}", t(g.coolest)),
        _ => format!("Coolest {}, average {}", t(g.coolest), t(g.mean)),
    };
    (amount, tip, hottest)
}

/// What a tick of a group's ruler says: the sensors on it, hottest first, the first few named.
fn tick_tip(readings: &[&TemperatureReading], from: f64, to: f64, f: bool) -> String {
    let mut on: Vec<&&TemperatureReading> = readings.iter().filter(|r| r.celsius >= from && r.celsius < to).collect();
    if on.is_empty() {
        // The top tick also holds what is past the scale, and the first what is under it.
        on = readings.iter().filter(|r| (r.celsius >= to) == (from > 50.0)).collect();
    }
    on.sort_by(|a, b| b.celsius.total_cmp(&a.celsius));
    let named: Vec<String> = on.iter().take(3).map(|r| format!("{} at {}", r.name, fmt::temperature_tenths(r.celsius, f))).collect();
    match on.len().saturating_sub(named.len()) {
        0 => crate::kit::and_list(&named),
        more => format!("{} and {more} more", named.join(", ")),
    }
}

/// An opened group's lines: each sensor and its temperature, hottest first, the part's own
/// reading in its heat's colour.
fn sensor_lines(readings: &[&TemperatureReading], f: bool) -> Vec<(String, Color, String)> {
    let mut sorted = readings.to_vec();
    sorted.sort_by(|a, b| b.celsius.total_cmp(&a.celsius));
    sorted.iter().map(|r| (r.name.clone(), palette::GRAY_10, fmt::temperature_tenths(r.celsius, f))).collect()
}

/// How a group's sensors read now: its coolest, its mean and its hottest.
#[derive(Debug, PartialEq)]
struct Spread {
    coolest: f64,
    mean: f64,
    hottest: f64,
}

impl Spread {
    /// Of a group's readings; all not-a-number for none.
    fn of(readings: &[&TemperatureReading]) -> Spread {
        if readings.is_empty() {
            return Spread { coolest: f64::NAN, mean: f64::NAN, hottest: f64::NAN };
        }
        let now = readings.iter().map(|r| r.celsius);
        Spread {
            coolest: now.clone().fold(f64::INFINITY, f64::min),
            mean: now.clone().sum::<f64>() / readings.len() as f64,
            hottest: now.fold(f64::NEG_INFINITY, f64::max),
        }
    }
}

// MARK: Fans

/// A fan's share of its top speed, 0 to 1; 0 stopped or with no top speed.
fn top_share(fan: &FanReading) -> f64 {
    if fan.max_rpm > 0.0 && fan.rpm >= 1.0 { (fan.rpm / fan.max_rpm).clamp(0.0, 1.0) } else { 0.0 }
}

fn rpm(v: f64) -> String {
    format!("{} rpm", fmt::count(fmt::whole(v)))
}

/// The fans, each a dial.
fn fans_card(ui: &mut Ui, s: &SensorSnapshot, x: f64, y: f64, w: f64, min_h: f64) -> f64 {
    let items: Vec<Dial> = s.fans.iter().map(fan_dial).collect();
    card(ui, &Card::plain(if s.fans.len() == 1 { "Fan" } else { "Fans" }), x, y, w, min_h, |ui, x, y, w| dials(ui, "sensors.fan", &items, x, y + 6.0, w) + 6.0)
}

/// A fan's dial: lit from its slowest running speed round to its top speed, as far as it turns,
/// mint until it is past the load warning; its speed in the middle, or Off; unlit with no top speed.
fn fan_dial(fan: &FanReading) -> Dial {
    let on = fan.rpm >= 1.0;
    let known = fan.max_rpm > fan.min_rpm;
    let share = top_share(fan);
    let figure: Figure = vec![if on { (fmt::count(fmt::whole(fan.rpm)), "rpm".into()) } else { ("Off".into(), String::new()) }];
    let fraction = known.then(|| if on { ((fan.rpm - fan.min_rpm) / (fan.max_rpm - fan.min_rpm)).clamp(0.0, 1.0).max(0.01) } else { 0.0 });
    let mut parts = Vec::new();
    if known && on {
        parts.push(format!("{}% of its top speed", (share * 100.0).round() as i64));
    }
    if let Some(target) = fan.target_rpm {
        parts.push(format!("Target speed {}", rpm(target)));
    }
    if !known {
        parts.push("Its speed range isn't reported".into());
    }
    if fan.manual {
        parts.push("Under manual control".into());
    }
    Dial {
        fraction,
        ink: if on { load_color(role::HEALTHY, share) } else { palette::GRAY_8 },
        figure,
        // The SMC numbers its fans from 0 (F0Ac, F1Ac); people count from 1.
        name: format!("Fan {}", fan.id + 1),
        ends: if known { (fmt::count(fmt::whole(fan.min_rpm)), fmt::count(fmt::whole(fan.max_rpm))) } else { Default::default() },
        tip: (!parts.is_empty()).then(|| parts.join(". ")),
    }
}

/// What the sheet's fan figure is, with more than one fan.
fn fastest_of(n: usize) -> String {
    if n == 2 { "The faster of the two fans".into() } else { format!("The fastest of {n} fans") }
}

// MARK: Lid and light

/// One of the lid and light's figures: its name, its reading and what it says on hover.
struct Around {
    name: &'static str,
    figure: Figure,
    tip: String,
}

/// The lid's angle and the light around the Mac, where this Mac reads them.
fn surroundings(s: &SensorSnapshot) -> Vec<Around> {
    let mut out = Vec::new();
    if let Some(a) = s.lid_angle {
        out.push(Around { name: "Lid angle", figure: vec![(format!("{}°", a.round() as i64), String::new())], tip: "Reported by the hinge sensor in whole degrees".into() });
    }
    if let Some(lux) = s.ambient_lux {
        out.push(Around { name: "Ambient light", figure: light_figure(lux, s.light_kelvin), tip: light_tip(s.light_kelvin) });
    }
    out
}

fn cells(around: &[Around]) -> Vec<SheetCell> {
    around
        .iter()
        .map(|a| {
            let mut c = SheetCell::new(a.name, a.figure.clone());
            c.tip = (!a.tip.is_empty()).then(|| a.tip.clone());
            c
        })
        .collect()
}

/// What the light's figure rounds away: its colour to the kelvin, when the sensor gives one.
fn light_tip(kelvin: Option<f64>) -> String {
    kelvin.map_or_else(String::new, |k| format!("Colour temperature: {} K", fmt::count(fmt::whole(k))))
}

/// The light around the Mac as the page writes it: a dim room told apart by tenths of a lux, a
/// bright one in whole lux, and its colour to the nearest 10 K when the sensor gives one.
fn light_figure(lux: f64, kelvin: Option<f64>) -> Figure {
    let lux_text = if lux < 10.0 { format!("{lux:.1}") } else { fmt::count(fmt::whole(lux)) };
    let mut figure = vec![(lux_text, "lux".to_string())];
    if let Some(k) = kelvin {
        figure.push((fmt::count(fmt::whole(k / 10.0) * 10), "K".into()));
    }
    figure
}

#[cfg(test)]
mod tests;

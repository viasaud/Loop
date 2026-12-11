//! The readings' panel: a grid of lead readings, each with its meter, and the alert's line.

use super::{Align, App, Color, Content, Geo, Layout, Painter, Point, Rect, Severity, Stage, Trail, Ui, active_alerts, figure_unit, icon, id, motion, palette, panel_width, severity_color, stack_on, text, unit_gap, vivid, write, write_width, ALERT_H, ALERT_MAX_W, BAR_H, CAP_AIR, ICON_GAP, METER_FILL, PANE_FIGURE, PANE_INSET, PANE_LABEL, PANE_PAD, PANE_TRACK, PANE_UNIT};
use crate::ui::geom::Slot;
use crate::kit::{lead_readings, Shown};

/// Gaps: readings to the alert's line, between readings, between rows; at most `COLUMNS` to a row.
const ALERT_GAP: f64 = 10.0;
const GAP: f64 = 20.0;
const COLUMNS: usize = 4;
const ROW_GAP: f64 = 14.0;
/// A reading's label and figure heights, the gap above its meter, and the meter's least width.
const LABEL_H: f64 = 16.0;
const FIGURE_H: f64 = 20.0;
const BAR_GAP: f64 = 6.0;
/// From a label line's top to its capitals, and from the alert line's top to its icon's bottom.
/// How long a figure and meter take to change colour; each column's meter grows this much later.
const ALERT_SHIFT: f64 = 0.2;
const METER_STAGGER: f64 = 0.04;
/// The characters a figure and its unit are measured at, at least (a rate's unit is up to four).
const FIGURE_DIGITS: usize = 6;
const UNIT_CHARS: usize = 4;

pub(super) struct Item {
    label: &'static str,
    number: String,
    unit: String,
    ink: Color,
    gauge: (f64, Color),
    /// The wider of its label and figure, then the column's.
    w: f64,
    /// What its meter's tweens hang from.
    pub(super) key: u64,
}

#[derive(Clone, PartialEq)]
pub(super) struct Line {
    words: String,
    severity: Severity,
    symbol: String,
}

impl Layout {
    pub(super) fn readings(app: &App, p: &Painter, geo: Geo, before: Option<&Content>) -> Layout {
        let items = reading_items(app, p);
        let room = alert_room(&items);
        let st = &app.store;
        let alert = if st.settings.notch_alert { active_alerts(&st.insights).first().map(|i| Line { words: fit_name(p, &i.title, room), severity: i.severity, symbol: i.symbol.clone() }) } else { None };
        let rows = items.len().div_ceil(COLUMNS);
        let rows_h = if rows == 0 { 0.0 } else { rows as f64 * BLOCK_H + (rows - 1) as f64 * ROW_GAP };
        // As wide as the alert's line can be whenever one may show, so the panel and its band
        // buttons stay put as an alert comes and goes.
        let row_w = if st.settings.notch_alert { grid_width(&items).max(ALERT_MAX_W) } else { grid_width(&items) };
        let was = if let Some(Content::Readings { alert, .. }) = before { Some(alert) } else { None };
        let alert_h = alert.as_ref().map_or(0.0, |_| if items.is_empty() { ALERT_H } else { ALERT_GAP + ALERT_H });
        let alert = Trail::new(alert.into_iter().map(|l| (motion::key(id("notch.alert"), &l.words), l)).collect(), was);
        let w = panel_width(geo, row_w, PANE_PAD);
        // The padding is to the ink: capitals at the top, the meter or the alert's baseline at the bottom.
        let bottom = if alert.live.is_empty() { PANE_PAD } else { PANE_PAD - 4.0 };
        let h = geo.notch_h + readings_top(!items.is_empty()) + rows_h + alert_h + bottom + PANE_INSET;
        Layout { geo, content: Content::Readings { items, alert, rows_h }, w, h: h.ceil() }
    }
}

impl Item {
    /// Whether it draws just as `other` does: the same words and colours, its meter to the pixel.
    fn looks_like(&self, other: &Item) -> bool {
        let lit = |i: &Item| (i.gauge.0 * i.w * 2.0).round();
        (self.label, &self.number, &self.unit, self.ink, self.gauge.1, self.w) == (other.label, &other.number, &other.unit, other.ink, other.gauge.1, other.w)
            && lit(self) == lit(other)
    }
}

impl Layout {
    /// Whether a new reading left the readings looking just as they did, so nothing is painted for it.
    pub(super) fn looks_like(&self, other: &Layout) -> bool {
        let (Content::Readings { items, alert, .. }, Content::Readings { items: was, alert: was_alert, .. }) = (&self.content, &other.content) else { return false };
        (self.w, self.h) == (other.w, other.h)
            && items.len() == was.len()
            && items.iter().zip(was).all(|(a, b)| a.looks_like(b))
            && !alert.moved()
            && alert.live == was_alert.live
    }
}

/// The readings the setting asks for, all as wide as the widest, so their meters are as long.
fn reading_items(app: &App, p: &Painter) -> Vec<Item> {
    let st = &app.store;
    let chosen = &st.settings.notch_readings;
    let readings = if st.has_data { lead_readings(&st.snapshot, &st.insights, st.settings.fahrenheit) } else { Vec::new() };
    let width = |words: &str, style: text::Style| p.text_width(words, style.typo);
    let mut items: Vec<Item> = readings
        .into_iter()
        .filter(|r| chosen.iter().any(|c| c.label() == r.label))
        .filter_map(|r| {
            let Shown { figure: (number, unit), share, ink } = r.shown?;
            // Measured padded to a template, so the width does not follow the reading or its
            // unit ("B/s" to "KB/s").
            let template = |text: &str, least: usize| "0".repeat(text.chars().count().max(least));
            let figure_w = width(&template(&number, FIGURE_DIGITS), PANE_FIGURE) + if unit.is_empty() { 0.0 } else { unit_gap(&unit) + width(&template(&unit, UNIT_CHARS), PANE_UNIT) };
            let w = figure_w.max(width(r.label, PANE_LABEL)).max(72.0);
            let ink_now = r.alert.map_or(palette::GRAY_10, |s| vivid(severity_color(s)));
            let key = motion::key(id("notch.meter"), r.label);
            Some(Item { label: r.label, number, unit, ink: ink_now, gauge: (share.clamp(0.0, 1.0), vivid(r.alert.map_or(ink, severity_color))), w, key })
        })
        .collect();
    let column = items.iter().map(|i| i.w).fold(0.0, f64::max);
    for item in &mut items {
        item.w = column;
    }
    items
}

const BLOCK_H: f64 = LABEL_H + FIGURE_H + BAR_GAP + BAR_H;

fn alert_room(items: &[Item]) -> f64 {
    grid_width(items).max(ALERT_MAX_W) - icon::SIZE - ICON_GAP
}

/// `words` fitting `room`: the app's name ("Name: memory grew ...") is cut at its tail.
fn fit_name(p: &Painter, words: &str, room: f64) -> String {
    let Some((name, rest)) = words.split_once(": ") else { return words.to_owned() };
    let mut name: Vec<char> = name.chars().collect();
    let mut fit = words.to_owned();
    while p.text_width(&fit, text::BODY.typo) > room && name.len() > 1 {
        name.pop();
        fit = format!("{}…: {rest}", name.iter().collect::<String>());
    }
    fit
}

/// How far down the pane the readings start, so their capitals are `PANE_PAD` from the top.
fn readings_top(has_items: bool) -> f64 {
    PANE_PAD - if has_items { 3.0 } else { CAP_AIR }
}

fn grid_width(items: &[Item]) -> f64 {
    let across = items.len().min(COLUMNS);
    items.first().map_or(0.0, |i| i.w * across as f64 + GAP * across.saturating_sub(1) as f64)
}

/// The readings in their grid and the alert's line under them. Meters grow from nothing as the
/// readings come in, a column later each (`METER_STAGGER`), then take each new share at once: an
/// eased share would repaint the panel for every frame of it, at each reading.
pub(super) fn draw_readings(ui: &mut Ui, items: &[Item], alert: &Trail<Line>, rows_h: f64, st: Stage) {
    let Stage { geo, mid_x, dy, alpha, .. } = st;
    let dim = |s: text::Style| s.ink(s.ink.alpha(alpha));
    let (left, top) = (mid_x - grid_width(items) / 2.0, geo.notch_h + readings_top(!items.is_empty()) + dy);
    for (i, item) in items.iter().enumerate() {
        let column = i % COLUMNS;
        let x = left + column as f64 * (item.w + GAP);
        let y = top + (i / COLUMNS) as f64 * (BLOCK_H + ROW_GAP);
        write(ui, dim(PANE_LABEL), item.label, Rect::new(x, y, item.w + 8.0, LABEL_H), Align::Left);
        let fy = y + LABEL_H;
        let ink = ui.fade_color(motion::key(item.key, "ink"), item.ink, ALERT_SHIFT);
        figure_unit(ui, (&item.number, dim(PANE_FIGURE.ink(ink))), (&item.unit, dim(PANE_UNIT)), (x, Align::Left), (fy, FIGURE_H, 2.0));
        let (share, color) = item.gauge;
        let color = ui.fade_color(motion::key(item.key, "gauge"), color, ALERT_SHIFT);
        let grown = ui.glide(motion::key(item.key, "grow"), 1.0, METER_FILL + column as f64 * METER_STAGGER);
        stack_on(ui, Slot::new(x, fy + FIGURE_H + BAR_GAP, item.w), BAR_H, &[(share * grown * 100.0, color)], PANE_TRACK, alpha);
    }
    let ay = top + rows_h + if items.is_empty() { 0.0 } else { ALERT_GAP };
    let room = alert_room(items);
    alert.each(ui, |ui, line, strength, _| {
        let color = vivid(severity_color(line.severity));
        let ink = color.alpha(alpha * strength);
        let w = write_width(ui, text::BODY, &line.words).min(room);
        let left = mid_x - (icon::SIZE + ICON_GAP + w) / 2.0;
        ui.p.symbol(&line.symbol, icon::SIZE, ink, Point::new(left + icon::SIZE / 2.0, ay + ALERT_H / 2.0));
        write(ui, text::BODY.ink(ink), &line.words, Rect::new(left + icon::SIZE + ICON_GAP, ay, w + 1.0, ALERT_H), Align::Left);
    });
}

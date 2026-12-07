//! The Power page's smaller cards: since the Mac was unplugged (or the power flowing now), sleep,
//! the battery's figures, and what keeps the Mac awake. A pair stands equally high, each drawn at
//! x, y across w and at least `min_h` tall; each returns its height.

use super::parts::{battery_glyph, day_ticks, note, row, Mark, Row, DAY_TICK_H};
use crate::pages::kit::{card, draw_figure, figure_width, fitted, fits, ladder, rich, stack, Card, Figure, LADDER_H};
use super::{ChargePart, Holder};
use crate::app::App;
use crate::pages::common::{Fact, Lead};
use crate::pages::form::CARD_ROW;
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::{palette, text, Color};
use crate::ui::widgets::write;
use velm_core::format as fmt;

/// What the stretch on battery says.
pub struct Unplugged {
    /// The time on battery, as a figure.
    pub time: Figure,
    /// The points of charge it used, as a figure.
    pub used: Figure,
    pub parts: Vec<ChargePart>,
    /// Why there is nothing to break down yet.
    pub pending: Option<&'static str>,
}

/// The stretch: its time and what it used, one bar of where the charge went, a column for each part.
pub fn since_unplugged(ui: &mut Ui, v: &Unplugged, x: f64, y: f64, w: f64, min_h: f64) -> f64 {
    let head = Card::new("battery.50percent", "Since unplugged");
    card(ui, &head, x, y, w, min_h, |ui, x, y, w| {
        if let Some(pending) = v.pending {
            return note(ui, pending, x, y, w);
        }
        let top = y + 16.0;
        draw_figure(ui, &v.time, palette::GRAY_10, x, top);
        let fw = figure_width(ui, &v.used);
        draw_figure(ui, &v.used, palette::GRAY_10, x + w - fw, top);
        let amounts: Vec<(f64, Color)> = v.parts.iter().map(|p| (p.points, p.color)).collect();
        stack(ui, x, top + 40.0, w, 4.0, &amounts);
        let total: f64 = v.parts.iter().map(|p| p.points).sum::<f64>().max(f64::EPSILON);
        let columns = v.parts.iter().filter(|p| p.name != "Untracked" || p.points > 0.0).count().max(1);
        let cw = (w - 12.0 * (columns - 1) as f64) / columns as f64;
        let ry = top + 72.0;
        for (i, p) in v.parts.iter().enumerate() {
            let cx = x + i as f64 * (cw + 12.0);
            stack(ui, cx, ry, cw, 3.0, &[(p.points / total * 100.0, p.color)]);
            write(ui, fitted(ui, text::BODY, p.name, cw), p.name, Rect::new(cx, ry + 11.0, cw, 20.0), Align::Left);
            write(ui, fitted(ui, text::META, &p.sub, cw), &p.sub, Rect::new(cx, ry + 31.0, cw, 16.0), Align::Left);
            ui.hit(id(&format!("power.part.{i}")), Rect::new(cx, ry, cw, 47.0), None);
            ui.tip(p.tip);
        }
        ry + 47.0 + 16.0 - y
    })
}

/// A card of facts, a row each: the power flowing now on the adapter.
pub fn power_now(ui: &mut Ui, facts: &[Fact], x: f64, y: f64, w: f64, min_h: f64) -> f64 {
    card(ui, &Card::new("bolt", "Power now"), x, y, w, min_h, |ui, x, y, w| {
        let mut cy = y;
        for (i, f) in facts.iter().enumerate() {
            cy += row(ui, Row::new(format!("power.now.{i}"), &f.name, f.value.clone()).tip(f.tip.clone()), x, cy, w);
        }
        cy - y
    })
}

// MARK: Sleep

/// What the last day's sleep says.
pub struct Sleep {
    /// Each quarter hour of the day, whether the Mac was asleep for most of it.
    pub asleep_slots: Vec<bool>,
    pub asleep: String,
    pub awake: String,
    pub by_you: i64,
    pub by_itself: i64,
    /// What the foot says on hover: the Mac's most frequent reason to wake itself, and how often.
    pub tip: Option<String>,
    pub now: f64,
}

/// Sleep: the day in half hours, its axis, what was asleep and awake, and who woke the Mac.
pub fn sleep(ui: &mut Ui, v: &Sleep, x: f64, y: f64, w: f64, min_h: f64) -> f64 {
    let times = |n: i64| if n == 1 { " time by you, ".to_string() } else { " times by you, ".to_string() };
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        let pieces = [("Woken ".to_string(), false), (fmt::count(v.by_you), true), (times(v.by_you), false), (fmt::count(v.by_itself), true), (" by itself".to_string(), false)];
        rich(ui, &pieces, x, y, CARD_ROW, w, false);
        if let Some(tip) = &v.tip {
            ui.hit(id("power.sleep.foot"), Rect::new(x, y, w, CARD_ROW), None);
            ui.tip(tip);
        }
    };
    let head = Card::new("moon", "Sleep").foot(&foot);
    card(ui, &head, x, y, w, min_h, |ui, x, y, w| {
        let top = y + 18.0;
        let (left, span) = day_ticks(ui, x, top, w, &v.asleep_slots);
        let axis = crate::pages::past::axis(ui, 86400.0, v.now, left, top + DAY_TICK_H - 2.0, span);
        let ly = top + DAY_TICK_H - 2.0 + axis + 6.0;
        let mut lx = x;
        for (name, value, ink) in [("Asleep ", &v.asleep, palette::MINT), ("Awake ", &v.awake, crate::pages::common::TRACK)] {
            ui.p.fill_round(Rect::new(lx, ly + 3.0, 2.0, 10.0), 1.0, ink);
            let pieces = [(name.to_string(), false), (value.clone(), true)];
            lx += 8.0 + rich(ui, &pieces, lx + 8.0, ly, 16.0, w, false) + 16.0;
        }
        ly + 16.0 + 16.0 - y
    })
}

// MARK: Battery

/// One of the battery's readings: what it is, what it says, and how far up the ladder it stands.
pub struct Reading {
    pub name: &'static str,
    pub value: String,
    pub steps: usize,
    pub tip: String,
}

/// The battery's own figures: its health with a drawn battery, then four readings with ladders.
pub struct Battery {
    pub health: Option<i64>,
    pub readings: Vec<Reading>,
}

/// The health as a figure and the battery drawn, a hairline, then the readings two by two.
pub fn battery(ui: &mut Ui, v: &Battery, x: f64, y: f64, w: f64, min_h: f64) -> f64 {
    let head = Card::new("battery.100percent", "Battery");
    card(ui, &head, x, y, w, min_h, |ui, x, y, w| {
        let top = y + 16.0;
        let health: Figure = vec![(v.health.map_or("\u{2014}".to_string(), |h| h.to_string()), "%".to_string())];
        write(ui, text::META, "Health", Rect::new(x, top, w - 60.0, 16.0), Align::Left);
        draw_figure(ui, &health, palette::GRAY_10, x, top + 16.0);
        battery_glyph(ui, x + w - 52.0, top + 17.0, v.health.map_or(1.0, |h| h as f64 / 100.0));
        let rule = top + 44.0 + 14.0;
        crate::pages::form::hairline(ui, x, rule, w);
        let (col, gap) = ((w - 20.0) / 2.0, 14.0);
        let mut ry = rule + 14.0;
        for pair in v.readings.chunks(2) {
            for (i, r) in pair.iter().enumerate() {
                let cx = x + i as f64 * (col + 20.0);
                let room = col - 8.0 - 12.0;
                write(ui, text::META, r.name, Rect::new(cx, ry + LADDER_H - 36.0, room, 16.0), Align::Left);
                write(ui, fitted(ui, text::BODY, &r.value, room), &r.value, Rect::new(cx, ry + LADDER_H - 20.0, room, 20.0), Align::Left);
                ladder(ui, cx + col - 8.0, ry + LADDER_H, r.steps, palette::MINT);
                ui.hit(id(&format!("power.reading.{}", r.name)), Rect::new(cx, ry, col, LADDER_H), None);
                ui.tip(&r.tip);
            }
            ry += LADDER_H + gap;
        }
        ry - gap + 16.0 - y
    })
}

// MARK: Keeping the Mac awake

/// What holds off sleep: a row for each app with its icon, name and how long it has held on, its
/// reason under the name. A row opens the process in the Apps page. Nothing is cut: a reason steps
/// down the face's widths, and one that still doesn't fit is left to the tooltip.
pub fn awake(app: &App, ui: &mut Ui, holders: &[Holder], x: f64, y: f64, w: f64, min_h: f64) -> f64 {
    let now = app.store.snapshot.date;
    let head = Card::new("eye", "Keeping it awake");
    card(ui, &head, x, y, w, min_h, |ui, x, y, w| {
        if holders.is_empty() {
            return note(ui, "Nothing is keeping the Mac awake", x, y, w);
        }
        let lead = Lead::BOX + 10.0;
        let mut cy = y;
        for (i, h) in holders.iter().enumerate() {
            let b = h.first;
            let pid = b.pid;
            let held = h.since.map_or_else(|| "\u{2014}".into(), |s| fmt::duration(now - s));
            let reason = h.reasons.first().cloned();
            let mut r = Row::new(format!("power.blocker.{}", b.id()), &b.name, held);
            r.mark = Mark::App(b.bundle_path.as_deref());
            r.value_style = text::META;
            r.rule = i > 0;
            let shown = reason.as_deref().filter(|s| fits(ui, text::META, s, w - lead));
            r.tip = Some(h.tip(now, None));
            r.cut_tip = Some(h.tip(now, reason.as_deref()));
            if shown.is_none() && reason.is_some() {
                // Said on hover instead: the row's tip is the cut one.
                r.tip = r.cut_tip.clone();
            }
            r.click = app.store.snapshot.processes.process(pid).is_some().then(|| action(move |app: &mut App| app.store.reveal_process(pid)));
            cy += row(ui, r, x, cy, w);
            if let Some(reason) = shown {
                write(ui, fitted(ui, text::META, reason, w - lead), reason, Rect::new(x + lead, cy, w - lead, 16.0), Align::Left);
                cy += 26.0;
            }
        }
        cy - y
    })
}

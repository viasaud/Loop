//! The Power page's smaller cards, each of the kit's pieces: since the Mac was unplugged (a strip
//! and keyed rows, as Memory's breakdown), the power flowing now, sleep, the battery's figures and
//! the USB-C ports (sheets of cells), and what keeps the Mac awake (rows). Each draws at x, y
//! across w and returns its height.

use super::{points_text, ChargePart, Holder};
use crate::kit::CELL_MIN;
use crate::app::App;
use crate::kit::{aside, card, foot_ends, note, past, rich, row, sheet, stack, tick_strip, Card, Figure, Lead, Row, SheetCell, CARD_ROW, TICK_H, TRACK, sheet_card};
use crate::ui::ctx::{action, Ui};
use crate::ui::theme::{palette, text, Color};
use loop_core::format as fmt;

/// What the stretch on battery says.
pub struct Unplugged {
    /// The time on battery and the charge it used, in a line.
    pub summary: String,
    pub parts: Vec<ChargePart>,
    /// Why there is nothing to break down yet.
    pub pending: Option<&'static str>,
}

/// The stretch: its time and what it used at the head's right, one strip of where the charge went,
/// a row for each part.
pub fn since_unplugged(ui: &mut Ui, v: &Unplugged, x: f64, y: f64, w: f64) -> f64 {
    let control = |ui: &mut Ui, right: f64, mid: f64| aside(ui, text::MUTED, &v.summary, right, mid);
    let head = Card::plain("Since unplugged").control(&control);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        if let Some(pending) = v.pending {
            return note(ui, pending, x, y, w);
        }
        let amounts: Vec<(f64, Color)> = v.parts.iter().map(|p| (p.points, p.color)).collect();
        stack(ui, x, y + 16.0, w, TICK_H, &amounts);
        let rows_y = y + 16.0 + TICK_H + 10.0;
        let mut cy = rows_y;
        for (i, p) in v.parts.iter().enumerate() {
            let mut r = Row::valued(format!("power.part.{i}"), Lead::Swatch(p.color), p.name, points_text(p.points));
            r.tip = Some(p.tip.into());
            r.aside = Some(p.sub.clone());
            r.rule = (i > 0).into();
            cy += row(ui, r, x, cy, w);
        }
        cy - y
    })
}

// MARK: Sleep

/// What the last day's sleep says.
pub struct Sleep {
    /// Each quarter hour of the day, whether the Mac was asleep for most of it.
    pub asleep_slots: Vec<bool>,
    pub asleep: Figure,
    pub awake: Figure,
    pub by_you: i64,
    pub by_itself: i64,
    /// What the foot says on hover: the Mac's most frequent reason to wake itself, and how often.
    pub tip: Option<String>,
    pub now: f64,
}

/// Sleep: what was asleep and awake, the day as one strip with its axis, and who woke the Mac.
///
/// With none (the log not read yet), the same card empty, so its height is there from the start.
pub fn sleep(ui: &mut Ui, v: Option<&Sleep>, now: f64, x: f64, y: f64, w: f64) -> f64 {
    let count = |n: Option<i64>| n.map_or_else(String::new, fmt::count);
    let (you, itself) = (count(v.map(|v| v.by_you)), count(v.map(|v| v.by_itself)));
    let tip = v.and_then(|v| v.tip.as_deref());
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        foot_ends(ui, [("power.sleep.you", "Woken by you", &you, None), ("power.sleep.itself", "Woken by itself", &itself, tip)], x, y, w);
    };
    let head = Card::plain("Sleep").foot(&foot);
    let figure = |f: fn(&Sleep) -> &Figure| v.map_or_else(Vec::new, |v| f(v).clone());
    let cells = [SheetCell::new("Asleep", figure(|v| &v.asleep)).swatch(palette::MINT), SheetCell::new("Awake", figure(|v| &v.awake)).swatch(TRACK)];
    let slots = v.map_or_else(|| vec![false; 96], |v| v.asleep_slots.clone());
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let top = y + sheet(ui, &cells, 2, x, y, w) + 16.0;
        let (left, span) = tick_strip(ui, &slots, palette::MINT, x, top, w, DAY_TICK_H);
        past::axis(ui, 86400.0, now, left, top + DAY_TICK_H, span);
        top + DAY_TICK_H + 26.0 - y
    })
}

/// A day strip's tick height.
const DAY_TICK_H: f64 = 24.0;

// MARK: Keeping the Mac awake

/// What holds off sleep: a row for each app with its icon, its name, the plainest reason after
/// it (said on hover when it doesn't fit) and how long it has held on. A row opens the process in
/// the Apps page.
pub fn awake(app: &App, ui: &mut Ui, holders: Option<&[Holder]>, x: f64, y: f64, w: f64) -> f64 {
    let now = app.store.snapshot.date;
    // Not read yet: a body of the empty note's height, claiming nothing.
    let unread = holders.is_none();
    let holders = holders.unwrap_or_default();
    let count = (!holders.is_empty()).then(|| holders.len().to_string());
    let head = Card::plain("Keeping it awake");
    let head = match &count {
        Some(count) => head.count(count),
        None => head,
    };
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        if unread {
            return CARD_ROW;
        }
        if holders.is_empty() {
            return note(ui, "Nothing is keeping the Mac awake", x, y, w);
        }
        let mut cy = y;
        for (i, h) in holders.iter().enumerate() {
            let b = h.first;
            let pid = b.pid;
            let held = h.since.map_or_else(|| "\u{2014}".into(), |s| fmt::duration(now - s));
            // An identifier (a bundle id, a UUID) is left to the tip.
            let reason = h.reasons.first().filter(|r| super::reads_as_words(r)).cloned();
            let mut r = Row::valued(format!("power.blocker.{}", b.id()), Lead::App(b.bundle_path.as_deref()), &b.name, held);
            r.rule = (i > 0).into();
            r.tip = Some(h.tip(now, None));
            // Left out when it doesn't fit: the row then says it on hover.
            r.aside = reason;
            r.click = app.store.snapshot.processes.process(pid).is_some().then(|| action(move |app: &mut App| app.store.reveal_process(pid)));
            cy += row(ui, r, x, cy, w);
        }
        cy - y
    })
}

// MARK: Cells

/// A titled card of cells in even columns: the power flowing now, the battery's figures, the USB-C
/// ports (with the live port and what it is plugged into in the foot).
pub fn cells_card(ui: &mut Ui, title: &str, cells: &[SheetCell], foot: Option<&(String, String)>, x: f64, y: f64, w: f64) -> f64 {
    let line = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        if let Some((name, partner)) = foot {
            rich(ui, &[(format!("{name} "), false), (partner.clone(), true)], x, y, CARD_ROW, w, false);
        }
    };
    let mut head = Card::plain(title);
    if foot.is_some() {
        head = head.foot(&line);
    }
    sheet_card(ui, &head, cells, CELL_MIN, 0.0, x, y, w)
}

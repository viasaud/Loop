//! The calendar's drawing: its pane and ears, and the month stepping.

use super::{Align, App, Color, Content, Geo, Instant, Layout, Mode, Painter, Rect, Stage, Ui, action, ears, meta_typo, motion, palette, symbol_button, text, travel, write, write_width, EAR_PAD, MONTH, PANEL_RADIUS, PANE_INSET, PANE_PAD, SHOULDER, TILE_RADIUS};
use super::super::calendar::{self, Month};
use std::rc::Rc;

/// Laid out by glyphs, not line boxes (`CAL_*_CAP`): the weekdays' line, the space from their
/// glyphs to the first row's, and a week's row.
const CAL_WEEK_H: f64 = 14.0;
const CAL_SPACE: f64 = 12.0;
const CAL_ROW_H: f64 = 40.0;
/// Rows of weeks the pane always has room for. A day's numbers, as (size, line): Gregorian, then
/// Hijri; a month's name in place of a first day's number is smaller.
const CAL_ROWS: usize = 6;
const CAL_GREG: (f64, f64) = (16.0, 20.0);
const CAL_GREG_NAME: f64 = 13.0;
const CAL_HIJRI: (f64, f64) = (11.0, 14.0);
const CAL_PAIR_GAP: f64 = 5.0;
const CAL_WEEK_CAP: f64 = 8.5;
const CAL_GREG_CAP: f64 = 12.0;
const CAL_HIJRI_CAP: f64 = 8.5;
/// The room round the pair on today's tile; the chevron's hit box.
const CAL_TILE_PAD: f64 = 6.0;
const CAL_STEP: f64 = 26.0;
/// A day's two numbers' glyphs, top to bottom, and the air above and below them in its row.
const CAL_PAIR_H: f64 = CAL_GREG_CAP + CAL_HIJRI_CAP + CAL_PAIR_GAP;
const CAL_AIR: f64 = (CAL_ROW_H - CAL_PAIR_H) / 2.0;
/// How far a scroll gesture goes before it steps the month (a wheel notch counts one step).
pub(in crate::app) const SCROLL_STEP: f64 = 16.0;

/// The month on show (`at` months from the current) and the one a step is leaving.
pub(super) struct Calendar {
    month: Rc<Month>,
    at: i32,
    from: Option<(i32, Rc<Month>)>,
}

impl Layout {
    /// A cell is as wide as a month's first day needs to name it whole (a Hijri one with its year),
    /// so stepping never resizes.
    pub(super) fn for_calendar(app: &App, p: &Painter, geo: Geo, before: Option<&Content>) -> Layout {
        let at = app.notch.month;
        let month = Rc::new(calendar::month(at));
        let from = match before {
            Some(Content::Calendar(c)) if c.at != at => Some((c.at, c.month.clone())),
            Some(Content::Calendar(c)) => c.from.clone(),
            _ => None,
        };
        let h = geo.notch_h + pane_height() + PANE_INSET;
        let greg_w = calendar::month_names().into_iter().map(|n| p.text_width(&n, meta_typo(CAL_GREG_NAME, CAL_GREG.1, 600)));
        let hijri_w = calendar::hijri_year_names().into_iter().map(|n| p.text_width(&n, meta_typo(CAL_HIJRI.0, CAL_HIJRI.1, 400)));
        let name_w = greg_w.chain(hijri_w).fold(0.0, f64::max);
        let grid_w = 350.0_f64.max(name_w * 7.0);
        let w = (grid_w + (PANE_PAD + PANE_INSET) * 2.0).max(geo.notch_w + (SHOULDER + PANEL_RADIUS) * 2.0).max(geo.notch_w + (EAR_PAD * 2.0 + CAL_STEP) * 2.0).ceil();
        Layout { geo, content: Content::Calendar(Calendar { month, at, from }), w, h: h.ceil() }
    }
}

const OTHER_MONTH: f64 = 0.35;

fn go(app: &mut App, by: i32) {
    app.notch.month += by;
    app.notch_relayout();
}

/// How tall the pane is: padding, weekdays and six rows of weeks, less a row's air (padding is to glyphs).
pub(super) fn pane_height() -> f64 {
    PANE_PAD * 2.0 + CAL_WEEK_CAP + CAL_SPACE - CAL_AIR * 2.0 + CAL_ROWS as f64 * CAL_ROW_H
}

/// A day's number, or a month's first day's name: whole where it fits `cell_w`, else short.
fn words(ui: &Ui, number: i64, starts: &Option<(String, String)>, style: text::Style, cell_w: f64) -> String {
    match starts {
        Some((full, short)) => if write_width(ui, style, full) <= cell_w { full.clone() } else { short.clone() },
        None => number.to_string(),
    }
}

/// The month's days at `slide` points over, `a` strong: each with its Hijri number under it,
/// today on a red tile, the months either side faint. The grid starts at `left`, `days_y`.
fn draw_days(ui: &mut Ui, month: &Month, (left, cell_w, days_y): (f64, f64, f64), slide: f64, a: f64) {
    let styled = |size: f64, line: f64, weight: u16, ink: Color| text::Style { typo: meta_typo(size, line, weight), ink: ink.alpha(a) };
    let after = month.lead + month.days.len();
    let cells = month.before.iter().enumerate().chain(month.days.iter().enumerate().map(|(i, d)| (month.lead + i, d))).chain(month.after.iter().enumerate().map(|(i, d)| (after + i, d)));
    for (slot, day) in cells {
        let own = (month.lead..after).contains(&slot);
        let cell = Rect::new(left + slide + (slot % 7) as f64 * cell_w, days_y + (slot / 7) as f64 * CAL_ROW_H, cell_w, CAL_ROW_H);
        let (greg, hijri, weight) = match (own, day.today, day.past) {
            (false, ..) => (palette::GRAY_10.alpha(OTHER_MONTH), palette::GRAY_10.alpha(OTHER_MONTH * 0.85), 400),
            (_, true, _) => (palette::GRAY_10, palette::GRAY_10, 600),
            (_, _, true) => (palette::GRAY_10.alpha(0.6), palette::GRAY_10.alpha(0.5), 400),
            _ => (palette::GRAY_10, palette::GRAY_10.alpha(0.8), 400),
        };
        let greg_size = if day.greg_starts.is_some() { CAL_GREG_NAME } else { CAL_GREG.0 };
        let (greg_style, hijri_style) = (styled(greg_size, CAL_GREG.1, weight, greg), styled(CAL_HIJRI.0, CAL_HIJRI.1, 400, hijri));
        let (greg_words, hijri_words) = (words(ui, day.greg, &day.greg_starts, greg_style, cell_w), words(ui, day.hijri, &day.hijri_starts, hijri_style, cell_w));
        if own && day.today {
            let (w, h) = (38.0_f64.max(write_width(ui, greg_style, &greg_words) + CAL_TILE_PAD * 2.0), CAL_PAIR_H + CAL_TILE_PAD * 2.0);
            let tile = Rect::new(cell.mid_x() - w / 2.0, cell.mid_y() - h / 2.0, w, h);
            ui.p.fill_round(tile, TILE_RADIUS, palette::VIVID_RED.alpha(a));
        }
        let greg_mid = cell.y + CAL_AIR + CAL_GREG_CAP / 2.0;
        let hijri_mid = cell.y + CAL_AIR + CAL_GREG_CAP + CAL_PAIR_GAP + CAL_HIJRI_CAP / 2.0;
        let line = |mid: f64, h: f64| Rect::new(cell.x, mid - h / 2.0, cell_w, h);
        write(ui, greg_style, &greg_words, line(greg_mid, CAL_GREG.1), Align::Center);
        write(ui, hijri_style, &hijri_words, line(hijri_mid, CAL_HIJRI.1), Align::Center);
    }
}

/// The calendar: chevrons in the ears stepping the month; on the pane the weekdays and the days. A
/// step brings the new month in from the side it went to while the old one slides out and fades
/// quicker; the tween under `MONTH` goes to the month shown, so its distance is the step left.
/// A state fading out (`!st.live`) is at rest.
pub(super) fn draw_calendar(ui: &mut Ui, cal: &Calendar, st: Stage) {
    let Stage { geo, mid_x, w, dy, alpha, live } = st;
    let (month, at) = (&*cal.month, cal.at);
    let away = if live { f64::from(at) - ui.fade(MONTH, f64::from(at), motion::CONTROL) } else { 0.0 };
    let arrived = 1.0 - away.abs().min(1.0);
    let travel = travel(ui, 8.0);
    let slide = (away * travel).clamp(-travel * 2.0, travel * 2.0);
    let out = (1.0 - arrived / 0.6).clamp(0.0, 1.0);
    let heading = if away > 0.0 { 1 } else { -1 };
    let before = if arrived < 0.99 { cal.from.as_ref().filter(|(n, _)| *n == at - heading).map(|(_, m)| &**m) } else { None };
    let step = |ui: &mut Ui, ear: Rect, key: &str, symbol: &str, by: i32, right: bool| {
        let r = Rect::new(if right { ear.max_x() - CAL_STEP } else { ear.x }, ear.mid_y() - CAL_STEP / 2.0, CAL_STEP, CAL_STEP);
        symbol_button(ui, key, r, r, (symbol, 18.0), None, alpha, action(move |app: &mut App| go(app, by)));
    };
    ears(
        ui,
        geo,
        mid_x,
        w,
        0.0,
        |ui, ear| step(ui, ear, "notch.calendar.prev", "chevron.left", -1, false),
        |ui, ear| step(ui, ear, "notch.calendar.next", "chevron.right", 1, true),
    );
    let grid_w = w - (PANE_PAD + PANE_INSET) * 2.0;
    let (left, cell_w) = (mid_x - grid_w / 2.0, grid_w / 7.0);
    let week_top = geo.notch_h + PANE_PAD + dy;
    let week_mid = week_top + CAL_WEEK_CAP / 2.0;
    let weekday = text::Style { typo: meta_typo(11.0, CAL_WEEK_H, 400), ink: palette::GRAY_10.alpha(0.8 * alpha) };
    for (i, initial) in month.initials.iter().enumerate() {
        write(ui, weekday, initial, Rect::new(left + i as f64 * cell_w, week_mid - CAL_WEEK_H / 2.0, cell_w, CAL_WEEK_H), Align::Center);
    }
    let grid = (left, cell_w, week_top + CAL_WEEK_CAP + CAL_SPACE - CAL_AIR);
    // The month it leaves first, so the new one is over it.
    if let Some(was) = before
        && out > 0.01
    {
        draw_days(ui, was, grid, -f64::from(heading) * travel * arrived, alpha * out);
    }
    draw_days(ui, month, grid, slide, alpha * arrived);
}

/// A scroll over the open calendar: a gesture steps one month (down for the next) once it has gone
/// `SCROLL_STEP` points, and no more until it ends.
pub(in crate::app) fn scroll(app: &mut App, dy: f64, began: bool) {
    if !app.notch.open || app.notch.mode != Mode::Calendar {
        return;
    }
    let (gone, last, spent) = &mut app.notch.scroll;
    if began || last.is_none_or(|at| at.elapsed().as_secs_f64() > 0.3) {
        (*gone, *spent) = (0.0, false);
    }
    *last = Some(Instant::now());
    if *spent {
        return;
    }
    *gone += dy;
    if gone.abs() >= SCROLL_STEP {
        let by = if *gone < 0.0 { 1 } else { -1 };
        *spent = true;
        go(app, by);
    }
}

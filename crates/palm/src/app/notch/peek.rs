//! The peek's drawing: icon and figure in the ears, words and meter on the pane, a beat each.

use super::{Align, App, Content, Curve, Geo, Instant, Layout, Painter, Peek, Peeking, Point, Rect, Typo, Ui, action, ear_figure, ears, id, lit, motion, palette, severity_color, stack_on, text, travel, vivid, write, ALERT_H, ALERT_MAX_W, BAR_H, CAP_AIR, CONTENT_TRAVEL, METER_FILL, MOSTLY_OPEN, PANE_INSET, PANE_PAD, PANE_TRACK, RESIZE};
use crate::ui::geom::Slot;
use crate::store::PeekTarget;
use palm_core::link::PageId;

/// The gap above the meter, the symbol's size and an app icon's.
const PEEK_GAP: f64 = 12.0;
const PEEK_ICON: f64 = 14.0;
const PEEK_APP_ICON: f64 = 20.0;
/// From a `BODY` line's baseline to its bottom, where descenders hang (see `CAP_AIR`).
const BASE_AIR: f64 = 5.5;
const PEEK_STAGGER: f64 = 0.05;
const PEEK_FIGURE: text::Style = text::Style { typo: Typo { weight: 300, ..text::TITLE.typo }, ..text::TITLE };

impl Layout {
    /// A peek replacing another is at least the size of the one it replaced, so the ears and words
    /// stay put while that one fades out.
    pub(super) fn for_peek(shown: &Peeking, p: &Painter, geo: Geo) -> Layout {
        let size = |peek: &Peek| {
            let words_w = p.text_width(&peek.words, text::BODY.typo).min(ALERT_MAX_W);
            let w = (geo.notch_w + 72.0 * 2.0).max(words_w + (PANE_PAD + PANE_INSET) * 2.0).ceil();
            let below = peek.share.map_or(PANE_PAD - BASE_AIR, |_| PEEK_GAP + BAR_H + PANE_PAD);
            (w, (geo.notch_h + PANE_PAD - CAP_AIR + ALERT_H + below + PANE_INSET).ceil())
        };
        let (w, h) = size(&shown.peek);
        let (was_w, was_h) = shown.previous.as_ref().map_or((0.0, 0.0), size);
        Layout { geo, content: Content::Peek, w: w.max(was_w), h: h.max(was_h) }
    }
}

pub(super) fn peek_click(ui: &mut Ui, panel: Rect) {
    let open = action(|app: &mut App| {
        app.notch_close();
        let Some(shown) = app.notch.peeking.as_ref() else { return };
        match shown.peek.target.clone() {
            PeekTarget::Alert(id, of) => {
                app.store.open_alert(&id, of.as_deref());
                app.show_window();
            }
            PeekTarget::Power => app.show_page(PageId::Power),
        }
    });
    ui.hit(id("notch.peek"), panel, Some(open));
}

/// How far in each beat is (band row, words, meter), how full the meter, and how strong each line.
pub(super) struct PeekMotion {
    pub(super) band: f64,
    pub(super) words: f64,
    meter: f64,
    fill: f64,
    lines: [f64; 2],
}

/// A peek's motion: its beats come in `PEEK_STAGGER` apart once the panel is mostly open (`grown`)
/// and go together; a line replacing another fades in as that one fades out. Under Reduce Motion
/// and in a snapshot the beats are one.
pub(super) fn peek_motion(ui: &mut Ui, shown: &Peeking, serial: u64, open: bool, grown: f64) -> PeekMotion {
    let instant = ui.reduce || ui.still;
    if open && grown >= MOSTLY_OPEN && shown.mostly.get().is_none() {
        shown.mostly.set(Some(Instant::now()));
    }
    let since = shown.mostly.get().map(|at| at.elapsed().as_secs_f64());
    let on = |beat: usize| open && since.is_some_and(|s| instant || s >= beat as f64 * PEEK_STAGGER);
    let mut beat = |beat: usize, name: &str| {
        let seconds = if !on(beat) { motion::VANISH } else if ui.reduce { motion::APPEAR } else { motion::OPEN };
        ui.fade(motion::key(serial, name), lit(on(beat)), seconds)
    };
    let (band, words, meter) = (beat(0, "band"), beat(1, "words"), beat(2, "meter"));
    let fresh = since.is_none_or(|s| s < PEEK_STAGGER * 2.0 + METER_FILL);
    let share = if open && !on(2) { 0.0 } else { shown.peek.share.unwrap_or(0.0) };
    let fill = ui.glide_with(motion::key(serial, "fill"), share, if fresh { METER_FILL } else { RESIZE }, Curve::EaseOut);
    let line = |ui: &mut Ui, s: usize| {
        let mine = s == shown.slot;
        ui.fade(motion::key(serial, if s == 0 { "line0" } else { "line1" }), lit(mine), if mine { motion::APPEAR } else { motion::VANISH })
    };
    PeekMotion { band, words, meter, fill, lines: [line(ui, 0), line(ui, 1)] }
}

/// A peek: icon left and figure right in the ears, the words and meter on the pane, each beat
/// rising into place; a peek replaced is drawn too, fading out in its line.
pub(super) fn draw_peek(ui: &mut Ui, lay: &Layout, shown: &Peeking, m: &PeekMotion, mid_x: f64) {
    let geo = lay.geo;
    let travel = travel(ui, CONTENT_TRAVEL);
    let rise = |beat: f64| (1.0 - beat) * -travel;
    let (left, right) = (mid_x - lay.w / 2.0 + PANE_INSET + PANE_PAD, mid_x + lay.w / 2.0 - PANE_INSET - PANE_PAD);
    let top = geo.notch_h + PANE_PAD - CAP_AIR;
    let lines = [Some((&shown.peek, m.lines[shown.slot])), shown.previous.as_ref().map(|p| (p, m.lines[shown.slot ^ 1]))];
    for (peek, line) in lines.into_iter().flatten().filter(|(_, line)| *line > 0.01) {
        let accent = vivid(severity_color(peek.severity));
        let (band, words) = (m.band * line, m.words * line);
        ears(
            ui,
            geo,
            mid_x,
            lay.w,
            rise(m.band),
            |ui, ear| match peek.bundle.as_deref().and_then(|b| crate::ui::icons::bundle(b, PEEK_APP_ICON)) {
                Some(app_icon) => ui.p.image(&app_icon, Rect::new(ear.x, ear.mid_y() - PEEK_APP_ICON / 2.0, PEEK_APP_ICON, PEEK_APP_ICON), band),
                None => ui.p.symbol(&peek.symbol, PEEK_ICON, accent.alpha(band), Point::new(ear.x + PEEK_ICON / 2.0, ear.mid_y())),
            },
            |ui, ear| {
                let style = PEEK_FIGURE.ink(accent.alpha(band));
                ear_figure(ui, (&peek.figure, style), ("", style), ear, (ear.max_x() - 1.0, Align::Right));
            },
        );
        let y = top + rise(m.words);
        write(ui, text::BODY.ink(palette::GRAY_10.alpha(words)), &peek.words, Rect::new(left, y, right - left, ALERT_H), Align::Center);
    }
    if shown.peek.share.is_some() {
        let y = top + ALERT_H + PEEK_GAP + rise(m.meter);
        stack_on(ui, Slot::new(left, y, right - left), BAR_H, &[(m.fill * 100.0, vivid(severity_color(shown.peek.severity)))], PANE_TRACK, m.meter);
    }
}

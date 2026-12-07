//! Development aid, debug builds only: alignment guides. With `--snapshot <folder> --guides`,
//! every element a page or the sidebar draws (a surface, a rule, an icon, a line of text) leaves
//! its edges here as it is painted: a box its four sides; an icon or a dot its sides and its
//! middle; a line of text its aligned edge and either its middle (centred in a row, `text_in`)
//! or its baseline (reading on with other text: `text`, `text_at_baseline`, paragraphs). The
//! pieces of a row share one middle line; text read together shares one baseline. When the pass
//! ends, a red line is drawn across the whole canvas at each distinct edge, and the snapshot
//! writes the list beside the picture (`<page>.guides.txt`). Fewer lines means more things share
//! an edge: a stray line a point from another is a misalignment.
//!
//! The marks inside a chart or a meter follow the data, so they are muted and only the whole
//! chart's box is noted (`note_whole`).

use super::num::{fl, whole};
use super::ctx::Hit;
use super::geom::Rect;
use super::paint::Painter;
use super::theme::Color;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// What one pass recorded: each edge, in half points, with what left it there.
#[derive(Default)]
pub struct Guides {
    pub xs: BTreeMap<i64, Vec<String>>,
    pub ys: BTreeMap<i64, Vec<String>>,
    /// Each line of text drawn, whole, at its aligned edge and the line it is placed by: what a
    /// tooltip over it is held against (`tips`).
    pub texts: Vec<(String, f64, f64)>,
    /// Each tooltip with the text drawn in its region, as `report_tips` writes it.
    pub tips: String,
}

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static MUTED: Cell<u32> = const { Cell::new(0) };
    static CURRENT: RefCell<Option<Guides>> = const { RefCell::new(None) };
    /// The last pass's guides, for each surface by name, for the snapshot to write out.
    static LAST: RefCell<BTreeMap<&'static str, Guides>> = const { RefCell::new(BTreeMap::new()) };
}

/// Turns guides on for this launch. Debug builds only.
pub fn enable() {
    if cfg!(debug_assertions) {
        ENABLED.with(|e| e.set(true));
    }
}

pub fn enabled() -> bool {
    ENABLED.with(Cell::get)
}

/// Starts recording a pass.
pub fn begin() {
    CURRENT.with(|c| *c.borrow_mut() = Some(Guides::default()));
}

/// Stops recording what is drawn until the guard returned is dropped: the marks of a chart or a
/// meter, which follow the data.
pub fn mute() -> Mute {
    MUTED.with(|m| m.set(m.get() + 1));
    Mute
}

pub struct Mute;

/// Notes `r` as one box and mutes what is drawn inside it until the guard is dropped: a control,
/// a meter or a chart, whose own parts follow its layout or the data.
pub fn note_whole(r: Rect, what: &str) -> Mute {
    note_box(r, what);
    mute()
}

impl Drop for Mute {
    fn drop(&mut self) {
        MUTED.with(|m| m.set(m.get() - 1));
    }
}

fn recording() -> bool {
    ENABLED.with(Cell::get) && MUTED.with(Cell::get) == 0 && CURRENT.with(|c| c.borrow().is_some())
}

fn key(v: f64) -> i64 {
    whole((v * 2.0).round())
}

fn add(xs: &[f64], ys: &[f64], label: impl FnOnce() -> String) {
    if !recording() {
        return;
    }
    let label = label();
    CURRENT.with(|c| {
        if let Some(g) = c.borrow_mut().as_mut() {
            for x in xs {
                g.xs.entry(key(*x)).or_default().push(label.clone());
            }
            for y in ys {
                g.ys.entry(key(*y)).or_default().push(label.clone());
            }
        }
    });
}

/// A box: its four sides, or one line across a hairline.
pub fn note_box(r: Rect, what: &str) {
    if !recording() || r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let xs: Vec<f64> = if r.w <= 1.5 { vec![r.x] } else { vec![r.x, r.max_x()] };
    let ys: Vec<f64> = if r.h <= 1.5 { vec![r.y] } else { vec![r.y, r.max_y()] };
    add(&xs, &ys, || format!("{what} {:.1},{:.1} {:.1}x{:.1}", r.x, r.y, r.w, r.h));
}

/// An icon or a dot: its sides, and across, its middle, which is what it is centred on in a row.
pub fn note_mark(r: Rect, what: &str) {
    if !recording() || r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    add(&[r.x, r.max_x()], &[r.mid_y()], || format!("{what} {:.1},{:.1} {:.1}x{:.1} middle", r.x, r.y, r.w, r.h));
}

/// A line of text: the edge it is aligned on, and across, the line it is placed by: its middle
/// when it is centred in a row (`how` "middle"), its baseline when it reads on with other text.
pub fn note_text(text: &str, edge: f64, y: f64, how: &str) {
    add(&[edge], &[y], || format!("text {:?} {how}", text.chars().take(32).collect::<String>()));
    if recording() {
        CURRENT.with(|c| {
            if let Some(g) = c.borrow_mut().as_mut() {
                g.texts.push((text.to_string(), edge, y));
            }
        });
    }
}

/// Each tooltip with the text drawn in its region, a line marked `!` where the tooltip repeats
/// it: a tip says what the region doesn't (`tips.txt` beside the picture).
fn tips(g: &Guides, hits: &[Hit]) -> String {
    let mut out = String::new();
    for h in hits {
        let Some(tip) = &h.tip else { continue };
        let r = h.rect;
        let inside: Vec<&str> = g.texts.iter().filter(|(_, x, y)| *x >= r.x - 1.0 && *x <= r.max_x() + 1.0 && *y >= r.y - 1.0 && *y <= r.max_y() + 1.0).map(|(t, _, _)| t.as_str()).collect();
        let repeats: Vec<&str> = inside.iter().copied().filter(|t| t.chars().any(char::is_alphanumeric) && t.chars().count() >= 2 && tip.contains(t)).collect();
        out.push_str(&format!("{} {:?}\n", if repeats.is_empty() { " " } else { "!" }, tip));
        out.push_str(&format!("    shows {inside:?}\n"));
        if !repeats.is_empty() {
            out.push_str(&format!("    repeats {repeats:?}\n"));
        }
    }
    out
}

/// Ends the pass: draws a line across `bounds` at every edge recorded, and keeps the list.
pub fn finish(p: &Painter, bounds: Rect, surface: &'static str, hits: &[Hit]) {
    let Some(mut g) = CURRENT.with(|c| c.borrow_mut().take()) else { return };
    g.tips = tips(&g, hits);
    let red = Color::rgba(1.0, 0.0, 0.0, 0.55);
    for k in g.xs.keys() {
        p.fill_rect(Rect::new(fl(*k) / 2.0 - 0.25, bounds.y, 0.5, bounds.h), red);
    }
    for k in g.ys.keys() {
        p.fill_rect(Rect::new(bounds.x, fl(*k) / 2.0 - 0.25, bounds.w, 0.5), red);
    }
    LAST.with(|l| l.borrow_mut().insert(surface, g));
}

/// The list of a surface's last pass, as the snapshot writes it: the counts, then each line
/// with what left it there.
pub fn report(surface: &str) -> Option<String> {
    LAST.with(|l| {
        let l = l.borrow();
        let g = l.get(surface)?;
        let mut out = format!("vertical {}\nhorizontal {}\ntotal {}\n", g.xs.len(), g.ys.len(), g.xs.len() + g.ys.len());
        for (name, map) in [("x", &g.xs), ("y", &g.ys)] {
            out.push_str(&format!("\n# {name}\n"));
            for (k, labels) in map {
                let shown: Vec<&str> = labels.iter().take(6).map(String::as_str).collect();
                let more = if labels.len() > 6 { format!(" (+{})", labels.len() - 6) } else { String::new() };
                out.push_str(&format!("{name}={:<7} {}{more}\n", fl(*k) / 2.0, shown.join(" | ")));
            }
        }
        Some(out)
    })
}

/// Each tooltip of a surface's last pass beside the text in its region (`tips`).
pub fn report_tips(surface: &str) -> Option<String> {
    LAST.with(|l| l.borrow().get(surface).map(|g| g.tips.clone()))
}

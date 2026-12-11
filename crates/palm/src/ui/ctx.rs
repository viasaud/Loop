//! The drawing context every view renders through: a painter, the pointer, and the clickable
//! regions laid down this pass. Views are functions of the app's state, drawn afresh each pass;
//! a click runs the action of the region under it.

use super::geom::{Point, Rect};
use super::paint::Painter;
use crate::app::App;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

pub type Action = Rc<dyn Fn(&mut App)>;

/// How lit a region is, 0 or 1: it lights and lets go the moment the pointer comes and goes, so a
/// highlight never trails the pointer.
pub fn lit(hovered: bool) -> f64 {
    f64::from(u8::from(hovered))
}

pub fn action(f: impl Fn(&mut App) + 'static) -> Action {
    Rc::new(f)
}

/// A stable id for a control, from a name.
pub fn id(name: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut h);
    h.finish()
}

#[derive(Clone)]
pub struct Hit {
    pub rect: Rect,
    pub id: u64,
    pub click: Option<Action>,
    /// A right-click (or Control-click): typically a menu.
    pub menu: Option<Action>,
    pub tip: Option<String>,
}

/// State a view keeps from one pass to the next: how a sparkline is scaled, what a chart is
/// holding still under the pointer.
#[derive(Default)]
pub struct ViewState {
    pub bounds: HashMap<u64, (f64, f64)>,
    pub held_order: HashMap<u64, Vec<String>>,
    /// What is on its way somewhere (`ui::motion`).
    pub tweens: super::motion::Tweens,
    /// The native text fields the page asked for this pass, by name, where it wants them.
    pub fields: HashMap<&'static str, Rect>,
    /// The field holding the keyboard, as last placed, so its input draws its focus ring.
    pub focused_field: Option<&'static str>,
    /// While a list row is dragged: its place, and how far down it the pointer took it.
    pub drag: Option<(usize, f64)>,
    /// What an opening row measured shut and open when it began opening, by its key, until it
    /// settles: its text isn't measured again every frame.
    pub unfold_heights: HashMap<u64, (f64, f64)>,
}

pub struct Ui<'a> {
    pub p: Painter,
    pub mouse: Option<Point>,
    pub pressed: Option<u64>,
    pub hits: Vec<Hit>,
    pub state: &'a mut ViewState,
    /// Nothing moves: a snapshot is drawn where everything belongs.
    pub still: bool,
    /// Nothing travels or grows, as the person asked macOS (Reduce Motion); colours still fade.
    pub reduce: bool,
    /// What this pass paints, when it paints only part of the page: things wholly outside it
    /// need not be drawn.
    pub view: Option<Rect>,
}

impl<'a> Ui<'a> {
    pub fn new(dry: bool, mouse: Option<Point>, pressed: Option<u64>, state: &'a mut ViewState) -> Ui<'a> {
        Ui { p: Painter::new(dry), mouse, pressed, hits: Vec::new(), state, still: false, reduce: false, view: None }
    }

    pub fn dry(&self) -> bool {
        self.p.dry
    }

    /// Whether `r` is worth drawing: measuring always is, as its heights are the page's.
    pub fn visible(&self, r: Rect) -> bool {
        self.p.dry || self.view.is_none_or(|v| v.intersects(r))
    }

    pub fn hovered(&self, r: Rect) -> bool {
        self.mouse.is_some_and(|m| r.contains(m))
    }

    pub fn is_pressed(&self, id: u64, r: Rect) -> bool {
        self.pressed == Some(id) && self.hovered(r)
    }

    /// Registers a clickable region. Returns (hovered, pressed).
    pub fn hit(&mut self, id: u64, r: Rect, click: Option<Action>) -> (bool, bool) {
        if !self.p.dry {
            self.hits.push(Hit { rect: r, id, click, menu: None, tip: None });
        }
        (self.hovered(r), self.is_pressed(id, r))
    }

    /// Adds a tooltip to the region last registered. Measuring registers no region, so it adds
    /// none either: it would land on whatever region came before.
    pub fn tip(&mut self, text: &str) {
        if self.p.dry {
            return;
        }
        if let Some(h) = self.hits.last_mut() {
            h.tip = Some(text.to_string());
        }
    }

    /// Adds a right-click action to the region last registered (none while measuring, as `tip`).
    pub fn menu(&mut self, menu: Action) {
        if self.p.dry {
            return;
        }
        if let Some(h) = self.hits.last_mut() {
            h.menu = Some(menu);
        }
    }

    /// A colour or opacity under `key` on its way to `to`, over `seconds` (`ui::motion`).
    pub fn fade(&mut self, key: u64, to: f64, seconds: f64) -> f64 {
        self.state.tweens.ease(key, to, if self.still { 0.0 } else { seconds })
    }

    /// A colour under `key` on its way to `to`, over `seconds`, each component faded as `fade`
    /// fades one; it changes no place, so it eases under Reduce Motion too.
    pub fn fade_color(&mut self, key: u64, to: super::theme::Color, seconds: f64) -> super::theme::Color {
        let mut c = [0.0; 4];
        for (i, v) in to.components().into_iter().enumerate() {
            c[i] = self.fade(super::motion::key(key, ["r", "g", "b", "a"][i]), v, seconds);
        }
        super::theme::Color::rgba(c[0], c[1], c[2], c[3])
    }

    /// A place or size under `key` on its way to `to`, over `seconds`: at once under Reduce
    /// Motion.
    pub fn glide(&mut self, key: u64, to: f64, seconds: f64) -> f64 {
        self.glide_with(key, to, seconds, super::motion::Curve::EaseOut)
    }

    /// As `glide`, along `curve`.
    pub fn glide_with(&mut self, key: u64, to: f64, seconds: f64, curve: super::motion::Curve) -> f64 {
        self.state.tweens.ease_with(key, to, if self.still || self.reduce { 0.0 } else { seconds }, curve)
    }

    /// A row's place under `key` on its way to `to`: it glides only while a column click's
    /// re-sort is on (`Tweens::arm_slide`), else it is where it belongs, so live readings that
    /// reorder a list don't move it.
    pub fn slide(&mut self, key: u64, to: f64, seconds: f64) -> f64 {
        let seconds = if self.state.tweens.sliding() { seconds } else { 0.0 };
        self.glide(key, to, seconds)
    }

    /// Runs `f` without drawing, to find out how tall it would be.
    pub fn measure(&mut self, f: impl FnOnce(&mut Ui) -> f64) -> f64 {
        let was = self.p.dry;
        self.p.dry = true;
        // Nothing measured is on the page: it leaves no guides.
        let _mute = super::guides::mute();
        let h = f(self);
        self.p.dry = was;
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A card or an opened row is measured before it is drawn; a tooltip met while measuring
    /// once landed on the region drawn before it, so the row above said the opened row's words.
    #[test]
    fn measuring_leaves_earlier_tips_alone() {
        let mut state = ViewState::default();
        let mut ui = Ui::new(false, None, None, &mut state);
        ui.hit(id("above"), Rect::new(0.0, 0.0, 100.0, 20.0), None);
        ui.tip("above");
        ui.measure(|ui| {
            ui.hit(id("inside"), Rect::new(0.0, 20.0, 100.0, 20.0), None);
            ui.tip("inside");
            ui.menu(action(|_| {}));
            20.0
        });
        assert_eq!(ui.hits.len(), 1);
        assert_eq!(ui.hits.first().and_then(|hit| hit.tip.as_deref()), Some("above"));
        assert!(ui.hits.first().is_some_and(|hit| hit.menu.is_none()));
    }
}

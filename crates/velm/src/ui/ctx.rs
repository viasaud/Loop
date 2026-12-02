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
    pub charts: HashMap<u64, super::chart::Hold>,
    pub held_order: HashMap<u64, Vec<String>>,
}

pub struct Ui<'a> {
    pub p: Painter,
    pub mouse: Option<Point>,
    pub pressed: Option<u64>,
    pub hits: Vec<Hit>,
    pub state: &'a mut ViewState,
}

impl<'a> Ui<'a> {
    pub fn new(dry: bool, mouse: Option<Point>, pressed: Option<u64>, state: &'a mut ViewState) -> Ui<'a> {
        Ui { p: Painter::new(dry), mouse, pressed, hits: Vec::new(), state }
    }

    pub fn dry(&self) -> bool {
        self.p.dry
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

    /// Adds a tooltip to the region last registered.
    pub fn tip(&mut self, text: &str) {
        if let Some(h) = self.hits.last_mut() {
            h.tip = Some(text.to_string());
        }
    }

    /// Adds a right-click action to the region last registered.
    pub fn menu(&mut self, menu: Action) {
        if let Some(h) = self.hits.last_mut() {
            h.menu = Some(menu);
        }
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

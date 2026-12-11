//! The page's canvas, in tiles: a column of canvases over the document, each `TILE` points
//! tall, covering what is on show and half a screen more above and below. Scrolling paints only
//! a tile coming into that reach, half a screen at a time, never the whole page again; a tile
//! leaving it is handed to the one coming in, or let go with its pixels.
//!
//! Every tile is the same page drawn through its own window onto it (`App::render` with the
//! tile's bounds), its bounds beginning where its frame does, so each draws and takes the
//! pointer in the page's own space. Each keeps its own last pass (`Pass`), as a pass lays down
//! only the regions it paints; the pointer's are looked up in the tile it is over.

use super::{snapshot, App, MainWindow, SurfaceState};
use crate::ui::canvas::{CanvasView, Surface};
use crate::ui::ctx::Hit;
use crate::ui::geom::{Point, Rect};
use objc2::rc::Retained;
use objc2_app_kit::NSWindowOrderingMode;

/// A tile's height, in points.
pub const TILE: f64 = 512.0;

/// What a canvas's last pass left: where the canvas is, the regions it laid down, and whether
/// anything in it was still on its way, and changing the page's height as it went.
pub struct Pass {
    pub rect: Rect,
    pub hits: Vec<Hit>,
    pub moving: bool,
    pub reflow: bool,
}

impl SurfaceState {
    /// The regions laid down where `p` is: those of the one canvas, or of the page's tile it
    /// is over.
    pub fn hits_at(&self, p: Point) -> &[Hit] {
        match self.passes.as_slice() {
            [only] => &only.hits,
            passes => passes.iter().find(|t| t.rect.contains(p)).map_or(&[], |t| &t.hits),
        }
    }

    /// Keeps what a canvas's pass left, in place of its last.
    pub fn record(&mut self, pass: Pass) {
        match self.passes.iter_mut().find(|t| same(t.rect, pass.rect)) {
            Some(t) => *t = pass,
            None => self.passes.push(pass),
        }
    }
}

impl MainWindow {
    /// Every canvas the page is drawn in: the first tile, which is always there (it holds the
    /// keyboard and is the one a snapshot saves), then the others.
    pub(super) fn page_canvases(&self) -> Vec<Retained<CanvasView>> {
        std::iter::once(self.page.clone()).chain(self.tiles.borrow().iter().cloned()).collect()
    }

    /// Lays the tiles over the document for what is on show, and returns where they are. A tile
    /// already in place keeps its pixels; one moved paints again.
    pub(super) fn place_tiles(&self) -> Vec<Rect> {
        let wanted = self.wanted_tiles();
        let mut placed = vec![false; wanted.len()];
        let mut free = Vec::new();
        for v in self.page_canvases() {
            let at = Rect::from_ns(v.frame());
            match wanted.iter().enumerate().position(|(i, r)| !placed[i] && same(*r, at)) {
                Some(i) => placed[i] = true,
                None => free.push(v),
            }
        }
        // The first tile is placed before any other, so it is never the one let go.
        free.sort_by_key(|v| !std::ptr::eq(&**v, &*self.page));
        let mut free = free.into_iter();
        for (r, _) in wanted.iter().zip(&placed).filter(|(_, done)| !**done) {
            let v = free.next().unwrap_or_else(|| self.new_tile());
            v.setFrame(r.ns());
            v.setBoundsOrigin(objc2_foundation::NSPoint::new(r.x, r.y));
            v.setNeedsDisplay(true);
        }
        for v in free {
            self.let_go(&v);
        }
        wanted
    }

    /// Where the tiles go: down the document from the first within reach of what is on show to
    /// the last, or one over the whole page for a snapshot.
    fn wanted_tiles(&self) -> Vec<Rect> {
        let doc = self.doc.frame().size;
        if (snapshot::active() && !snapshot::tiled()) || doc.height <= TILE {
            return vec![Rect::new(0.0, 0.0, doc.width, doc.height.max(1.0))];
        }
        let shown = self.scroll.contentView().bounds();
        let reach = shown.size.height / 2.0;
        let bottom = (shown.origin.y + shown.size.height + reach).min(doc.height);
        let mut y = ((shown.origin.y - reach).max(0.0) / TILE).floor() * TILE;
        let mut tiles = Vec::new();
        // At least one, even scrolled past the end.
        while tiles.is_empty() || y < bottom {
            tiles.push(Rect::new(0.0, y, doc.width, TILE.min(doc.height - y).max(1.0)));
            y += TILE;
        }
        tiles
    }

    /// A new tile, under anything else in the document (the page's native fields).
    fn new_tile(&self) -> Retained<CanvasView> {
        let v = CanvasView::new(super::mtm(), Surface::Page);
        self.doc.addSubview_positioned_relativeTo(&v, NSWindowOrderingMode::Below, None);
        self.tiles.borrow_mut().push(v.clone());
        v
    }

    /// Takes a tile away, with its pixels; the keyboard it held goes to the first tile.
    fn let_go(&self, v: &CanvasView) {
        if std::ptr::eq(v, &*self.page) {
            return;
        }
        if self.window.firstResponder().is_some_and(|r| std::ptr::eq(&*r, v.as_ref())) {
            self.window.makeFirstResponder(Some(&*self.page));
        }
        v.removeFromSuperview();
        self.tiles.borrow_mut().retain(|t| !std::ptr::eq(&**t, v));
    }
}

impl App {
    /// Whether a point of the page is on show.
    pub(super) fn page_shows(&self, p: Point) -> bool {
        self.window.as_ref().is_some_and(|w| Rect::from_ns(w.scroll.contentView().bounds()).contains(p))
    }

    /// Lays the page's tiles for what is on show, and forgets the passes of tiles gone.
    pub(super) fn place_tiles(&mut self) {
        let Some(rects) = self.window.as_ref().map(MainWindow::place_tiles) else { return };
        if let Some(s) = self.surfaces.get_mut(&Surface::Page) {
            s.passes.retain(|t| rects.iter().any(|r| same(*r, t.rect)));
        }
    }
}

/// Whether two tile rectangles are the same, to well under a pixel.
fn same(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01 && (a.w - b.w).abs() < 0.01 && (a.h - b.h).abs() < 0.01
}

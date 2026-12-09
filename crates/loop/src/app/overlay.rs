//! Geist's Menu and Tooltip, drawn by Loop over the window rather than left to macOS.
//!
//! What floats is one small type, `Overlay`: nothing, a menu, or a tooltip, never two at once.
//! - A menu opens at the pointer (flipped to stay in the window), takes the keyboard (Up, Down,
//!   Home, End, Return or Space, Escape), and closes when an item is chosen, on Escape, or on a
//!   click anywhere else, which a catcher view under it swallows.
//! - A tooltip opens 150 ms after the pointer comes to rest on a region that has one, above it
//!   (below when there is no room), centred on it, or on the pointer's place along a region
//!   wider than the tooltip, and closes as soon as the pointer leaves the region or clicks. It
//!   never takes the pointer.
//!
//! Its canvas is only as big as the menu or tooltip and its shadow, and is let go when closed.
//! A menu or tooltip fades in, moving a few points from the side it opens from, and fades out
//! (`ui::motion`); one tooltip passing to the next moves at once.

use super::{dispatch_after, post, with, App};
use crate::ui::canvas::{CanvasView, CatcherView, Surface};
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::motion;
use crate::ui::paint::{line_height, Align, Path, Truncate};
use crate::ui::theme::{palette, icon, material, role, text, Typo};
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_foundation::{NSPoint, NSRect, NSSize};

/// One line of a menu: a title and what it does (none: shown disabled), or a divider when the
/// title is empty. `checked` ticks the current choice of a select.
#[derive(Clone)]
pub struct MenuEntry {
    pub title: String,
    pub action: Option<Action>,
    pub checked: bool,
}

/// What floats over the window. See the module comment for the rules.
#[derive(Default)]
pub enum Overlay {
    #[default]
    Closed,
    Menu {
        entries: Vec<MenuEntry>,
        /// The panel's top-left in the window's flipped space.
        at: Point,
        /// The item the keyboard is on, if it has moved.
        keyed: Option<usize>,
        /// The least the panel is wide: a select's menu is as wide as the select.
        min_w: f64,
        /// The control it opened from, in the window's flipped space: a press there goes to the
        /// control, whatever floats over it, and closes the menu (`App::open_menu_under`).
        anchor: Option<Rect>,
    },
    Tip {
        text: String,
        /// The region it speaks for, in the window's flipped space.
        anchor: Rect,
        /// The region's id, so the pointer moving within it keeps the same tooltip.
        region: u64,
    },
}

/// Room around a panel for its shadow, inside its canvas.
const MENU_MARGIN: f64 = 28.0;
const TIP_MARGIN: f64 = 12.0;

// Geist's menu (`--ds-popover-*`): its padding, each row's height, padding and radius.
const MENU_PAD: f64 = 4.0;
const ROW_H: f64 = 32.0;
const ROW_PAD: f64 = 8.0;
const ROW_RADIUS: f64 = 8.0;
/// The panel's corners, its items' type, and the room between a select and the menu it opens.
const MENU_RADIUS: f64 = 12.0;
const MENU_TYPO: Typo = text::BODY.typo;
const MENU_GAP: f64 = 4.0;
/// A divider: a line with the popover's padding above and below.
const DIVIDER_H: f64 = 1.0 + 4.0 * 2.0;
/// Geist's menus are 200 wide in its examples; a longer item widens it.
const MENU_MIN_W: f64 = 160.0;

// Geist's tooltip: `px-2 py-1.5`, `rounded-lg`, 13-point text at 1.3 line height, a stem 14 by 6.
const TIP_PAD_X: f64 = 12.0;
const TIP_PAD_Y: f64 = 8.0;
const TIP_RADIUS: f64 = 10.0;
const TIP_TYPO: Typo = Typo { line: 18.0, ..Typo::LABEL_13 };
const TIP_MAX_W: f64 = 280.0;
const STEM_W: f64 = 14.0;
const STEM_H: f64 = 6.0;
/// Between the region and the tip of the stem.
const TIP_GAP: f64 = 2.0;
/// Geist's entry delay, so a sweeping pointer doesn't flash tooltips.
const TIP_DELAY: f64 = 0.15;

/// How wide a menu item's text is.
fn menu_measure(text: &str) -> f64 {
    text_width(text, MENU_TYPO)
}

fn menu_size(ui_measure: &dyn Fn(&str) -> f64, entries: &[MenuEntry], min_w: f64) -> (f64, f64) {
    let ticked = entries.iter().any(|e| e.checked);
    let prefix = if ticked { icon::SIZE + 8.0 } else { 0.0 };
    let text = entries.iter().map(|e| ui_measure(&e.title)).fold(0.0, f64::max);
    let w = (text + prefix + ROW_PAD * 2.0 + MENU_PAD * 2.0).max(MENU_MIN_W).max(min_w);
    let h = entries.iter().map(|e| if e.title.is_empty() { DIVIDER_H } else { ROW_H }).sum::<f64>() + MENU_PAD * 2.0;
    (w, h)
}

fn text_width(text: &str, typo: Typo) -> f64 {
    crate::ui::paint::Painter::new(true).text_width(text, typo)
}

/// A tip's size: one line up to `TIP_MAX_W`, and past it wrapped and only as wide as its lines
/// need, the narrowest width that still takes no more lines. The last tip's is kept: the one
/// on show is asked for every frame.
fn tip_size(text: &str) -> (f64, f64) {
    thread_local! {
        static LAST: std::cell::RefCell<Option<(String, (f64, f64))>> = const { std::cell::RefCell::new(None) };
    }
    if let Some(size) = LAST.with(|l| l.borrow().as_ref().filter(|(t, _)| t == text).map(|(_, s)| *s)) {
        return size;
    }
    let size = measure_tip(text);
    LAST.with(|l| *l.borrow_mut() = Some((text.to_string(), size)));
    size
}

fn measure_tip(text: &str) -> (f64, f64) {
    let p = crate::ui::paint::Painter::new(true);
    let one_line = text_width(text, TIP_TYPO);
    let mut w = one_line.min(TIP_MAX_W);
    let h = p.paragraph(text, TIP_TYPO, palette::GRAY_10, 0.0, 0.0, w, 0);
    if one_line > TIP_MAX_W {
        let (mut narrow, mut wide) = (0.0_f64, w.ceil());
        while wide - narrow > 1.0 {
            let mid = f64::midpoint(narrow, wide).floor();
            if p.paragraph(text, TIP_TYPO, palette::GRAY_10, 0.0, 0.0, mid, 0) <= h { wide = mid } else { narrow = mid }
        }
        w = wide;
    }
    (w + TIP_PAD_X * 2.0, h.max(line_height(TIP_TYPO)) + TIP_PAD_Y * 2.0)
}

impl App {
    /// The height of the window's content.
    fn content_height(&self) -> Option<f64> {
        let w = self.window.as_ref()?;
        Some(w.window.contentView()?.bounds().size.height)
    }

    /// A rectangle of a surface in the window's flipped space.
    fn to_window(&self, surface: Surface, r: Rect) -> Option<Rect> {
        let w = self.window.as_ref()?;
        let content = w.window.contentView()?;
        let view: &objc2_app_kit::NSView = match surface {
            Surface::Sidebar => &w.sidebar,
            Surface::Page => &w.page,
            Surface::Overlay => return Some(r),
            Surface::Notch => return None,
        };
        let c = view.convertRect_toView(r.ns(), Some(&content));
        let h = content.bounds().size.height;
        Some(Rect::new(c.origin.x, h - c.origin.y - c.size.height, c.size.width, c.size.height))
    }

    /// Opens a menu at the pointer.
    pub fn open_menu(&mut self, entries: Vec<MenuEntry>) {
        let Some(w) = self.window.as_ref() else { return };
        let Some(h) = self.content_height() else { return };
        let mouse = w.window.mouseLocationOutsideOfEventStream();
        let size = w.window.contentView().map_or(NSSize::new(0.0, 0.0), |c| c.bounds().size);
        let (mw, mh) = menu_size(&menu_measure, &entries, 0.0);
        let (px, py) = (mouse.x, h - mouse.y);
        // At the pointer, flipped to the other side where it would leave the window.
        let x = if px + mw > size.width - 8.0 { (px - mw).max(8.0) } else { px };
        let y = if py + mh > size.height - 8.0 { (py - mh).max(8.0) } else { py };
        self.overlay = Overlay::Menu { entries, at: Point::new(x, y), keyed: None, min_w: 0.0, anchor: None };
        self.place_overlay();
    }

    /// Opens a select's menu just under it, at least as wide and ending where it ends (a select
    /// sits at the right of its row), or above it where there is no room below. `anchor` is the
    /// select, on the page.
    pub fn open_menu_under(&mut self, entries: Vec<MenuEntry>, anchor: Rect) {
        let Some(anchor) = self.to_window(Surface::Page, anchor) else { return };
        // Pressed again while its menu shows: closes it, as a pop-up button's does.
        if matches!(self.overlay, Overlay::Menu { anchor: Some(a), .. } if a == anchor) {
            self.close_overlay();
            return;
        }
        let Some(w) = self.window.as_ref() else { return };
        let size = w.window.contentView().map_or(NSSize::new(0.0, 0.0), |c| c.bounds().size);
        let min_w = anchor.w;
        let (mw, mh) = menu_size(&menu_measure, &entries, min_w);
        let x = (anchor.max_x() - mw).min(size.width - mw - 8.0).max(8.0);
        let below = anchor.max_y() + MENU_GAP;
        let y = if below + mh <= size.height - 8.0 { below } else { (anchor.y - MENU_GAP - mh).max(8.0) };
        self.overlay = Overlay::Menu { entries, at: Point::new(x, y), keyed: None, min_w, anchor: Some(anchor) };
        self.place_overlay();
    }

    /// Closes whatever floats.
    pub fn close_overlay(&mut self) {
        if matches!(self.overlay, Overlay::Closed) {
            return;
        }
        self.overlay = Overlay::Closed;
        self.place_overlay();
    }

    /// As `close_overlay`, with no fade: nothing done from the keyboard animates.
    fn close_overlay_now(&mut self) {
        if matches!(self.overlay, Overlay::Closed) {
            return;
        }
        self.overlay = Overlay::Closed;
        self.place_overlay_with(true);
    }

    /// The pointer came to rest on `region` of `surface`, which has `tip`: shown after Geist's
    /// delay if the pointer is still there, and at once when moving between two regions that
    /// both have one.
    pub fn rest_on_tip(&mut self, surface: Surface, region: u64, rect: Rect, tip: String) {
        if matches!(self.overlay, Overlay::Menu { .. }) {
            return;
        }
        // Showing already: it slides along with the pointer.
        if let Overlay::Tip { region: r, .. } = &self.overlay && *r == region {
            let mouse = self.surfaces.get(&surface).and_then(|s| s.mouse);
            if let Some(a) = self.tip_anchor(surface, rect, mouse, &tip)
                && let Overlay::Tip { anchor, .. } = &mut self.overlay
                && *anchor != a
            {
                *anchor = a;
                self.place_overlay();
            }
            return;
        }
        let showing = matches!(self.overlay, Overlay::Tip { .. });
        let show = move |app: &mut App| {
            let Some(state) = app.surfaces.get(&surface).filter(|s| s.top.is_some_and(|(id, _)| id == region)) else { return };
            let mouse = state.mouse;
            if matches!(app.overlay, Overlay::Menu { .. }) {
                return;
            }
            let Some(anchor) = app.tip_anchor(surface, rect, mouse, &tip) else { return };
            app.overlay = Overlay::Tip { text: tip.clone(), anchor, region };
            app.place_overlay();
        };
        if showing {
            show(self);
        } else {
            dispatch_after(TIP_DELAY, move || post(move |app| show(app)));
        }
    }

    /// What a tooltip points at, in the window's flipped space: its region when the tooltip is
    /// as wide as it or wider, so it centres on it as Geist's does; in a wider region (a row
    /// across the page) the pointer's place along it, where the eye is, not the row's middle.
    fn tip_anchor(&self, surface: Surface, rect: Rect, mouse: Option<Point>, tip: &str) -> Option<Rect> {
        self.to_window(surface, narrow_to_pointer(rect, mouse, tip_size(tip).0))
    }

    /// The pointer left any region with a tooltip, or clicked.
    pub fn leave_tip(&mut self) {
        if matches!(self.overlay, Overlay::Tip { .. }) {
            self.close_overlay();
        }
    }

    /// Puts the overlay's canvas where what floats is, the right size, or takes it away.
    pub(super) fn place_overlay(&mut self) {
        self.place_overlay_with(false);
    }

    /// As `place_overlay`; `instant` takes a closing canvas away at once rather than fading it.
    fn place_overlay_with(&mut self, instant: bool) {
        let Some(h) = self.content_height() else { return };
        // Where it is, whether it is a tooltip, and where it comes in from: a menu from the
        // pointer's side, a tooltip from its region's.
        let frame = match &self.overlay {
            Overlay::Closed => None,
            Overlay::Menu { entries, at, min_w, .. } => {
                let (w, mh) = menu_size(&menu_measure, entries, *min_w);
                let pointer_y = self.window.as_ref().map_or(at.y, |w| h - w.window.mouseLocationOutsideOfEventStream().y);
                let from_y = if at.y + 1.0 < pointer_y { motion::MENU_TRAVEL } else { -motion::MENU_TRAVEL };
                Some((Rect::new(at.x, at.y, w, mh).inset(-MENU_MARGIN, -MENU_MARGIN), false, from_y))
            }
            Overlay::Tip { text, anchor, .. } => {
                let (tw, th) = tip_size(text);
                let (r, above) = tip_panel(*anchor, tw, th, self.window_width());
                let from_y = if above { motion::TIP_TRAVEL } else { -motion::TIP_TRAVEL };
                Some((Rect::new(r.x, r.y - STEM_H, r.w, r.h + STEM_H * 2.0).inset(-TIP_MARGIN, -TIP_MARGIN), true, from_y))
            }
        };
        let Some(w) = self.window.as_mut() else { return };
        let Some(content) = w.window.contentView() else { return };
        match frame {
            None => {
                let (view, catcher) = std::mem::take(&mut w.overlay).into_parts();
                if let Some(v) = view.filter(|v| {
                    if instant {
                        v.removeFromSuperview();
                    }
                    !instant
                }) {
                    v.vanish();
                    let gone = Retained::as_ptr(&v) as usize;
                    if let Some(older) = w.leaving.replace(v) {
                        older.removeFromSuperview();
                    }
                    dispatch_after(motion::VANISH, move || post(move |app| app.drop_leaving(gone)));
                }
                if let Some(c) = catcher {
                    c.removeFromSuperview();
                }
                if let Some(s) = self.surfaces.get_mut(&Surface::Overlay) {
                    *s = Default::default();
                }
                // The keyboard goes back to the page.
                w.window.makeFirstResponder(Some(&*w.page));
            }
            Some((r, is_tip, from_y)) => {
                let mtm = w.window.mtm();
                let (old_view, old_catcher) = std::mem::take(&mut w.overlay).into_parts();
                let view = old_view.unwrap_or_else(|| {
                    let view = CanvasView::new(mtm, Surface::Overlay);
                    view.appear_from(from_y, !is_tip);
                    view
                });
                if unsafe { view.superview() }.is_none() {
                    content.addSubview(&view);
                }
                view.setFrame(NSRect::new(NSPoint::new(r.x, h - r.y - r.h), NSSize::new(r.w, r.h)));
                view.set_passes_clicks(is_tip);
                if is_tip {
                    if let Some(c) = old_catcher {
                        c.removeFromSuperview();
                    }
                    w.overlay = Shown::Tip(view.clone());
                } else {
                    let catcher = old_catcher.unwrap_or_else(|| CatcherView::new(mtm));
                    if unsafe { catcher.superview() }.is_none() {
                        catcher.setFrame(content.bounds());
                        catcher.setAutoresizingMask(objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable);
                        content.addSubview_positioned_relativeTo(&catcher, objc2_app_kit::NSWindowOrderingMode::Below, Some(&view));
                    }
                    w.window.makeFirstResponder(Some(&*view));
                    w.overlay = Shown::Menu(view.clone(), catcher);
                }
                view.setNeedsDisplay(true);
            }
        }
    }

    /// Takes away the menu or tooltip that has faded out, `gone`, unless a later one closing
    /// already took its place.
    fn drop_leaving(&mut self, gone: usize) {
        let Some(w) = self.window.as_mut() else { return };
        if w.leaving.as_ref().is_some_and(|v| Retained::as_ptr(v) as usize == gone) && let Some(v) = w.leaving.take() {
            v.removeFromSuperview();
        }
    }

    fn window_width(&self) -> f64 {
        self.window.as_ref().and_then(|w| w.window.contentView()).map_or(0.0, |c| c.bounds().size.width)
    }

    /// Up and down walk a menu's items, Return or Space chooses, Escape closes.
    pub fn overlay_key(&mut self, code: u16) -> bool {
        let Overlay::Menu { entries, keyed, .. } = &mut self.overlay else { return false };
        let items: Vec<usize> = entries.iter().enumerate().filter(|(_, e)| !e.title.is_empty() && e.action.is_some()).map(|(i, _)| i).collect();
        let at = keyed.and_then(|k| items.iter().position(|i| *i == k));
        let next = match code {
            125 => Some(at.map_or(0, |p| (p + 1).min(items.len().saturating_sub(1)))),
            126 => Some(at.map_or(items.len().saturating_sub(1), |p| p.saturating_sub(1))),
            115 => Some(0),
            119 => Some(items.len().saturating_sub(1)),
            36 | 76 | 49 => {
                let chosen = keyed.and_then(|k| entries.get(k)).and_then(|e| e.action.clone());
                self.close_overlay_now();
                if let Some(a) = chosen {
                    a(self);
                    self.refresh();
                }
                return true;
            }
            53 => {
                self.close_overlay_now();
                return true;
            }
            _ => None,
        };
        if let Some(n) = next.and_then(|n| items.get(n)) {
            *keyed = Some(*n);
            if let Some(v) = self.window.as_ref().and_then(|w| w.overlay.view().cloned()) {
                v.setNeedsDisplay(true);
            }
        }
        true
    }
}

/// A region a tooltip `tip_w` wide points at: the whole of it, or in a wider one only the
/// pointer's place along it (see `App::tip_anchor`).
fn narrow_to_pointer(rect: Rect, mouse: Option<Point>, tip_w: f64) -> Rect {
    match mouse {
        Some(m) if rect.w > tip_w => Rect::new(m.x.clamp(rect.x, rect.max_x()), rect.y, 0.0, rect.h),
        _ => rect,
    }
}

/// The tooltip's panel in the window's flipped space, centred on its region and kept inside the
/// window, and whether it sits above the region (Geist's default) or, without room, below.
fn tip_panel(anchor: Rect, w: f64, h: f64, window_w: f64) -> (Rect, bool) {
    let above_top = anchor.y - TIP_GAP - STEM_H - h;
    let above = above_top >= 4.0;
    let top = if above { above_top } else { anchor.max_y() + TIP_GAP + STEM_H };
    let x = (anchor.mid_x() - w / 2.0).clamp(8.0, (window_w - w - 8.0).max(8.0));
    (Rect::new(x, top, w, h), above)
}

/// Draws what floats, in the overlay canvas: its frame's origin is the panel's top-left less the
/// margin.
pub fn render(app: &App, ui: &mut Ui, _bounds: Rect) -> f64 {
    match &app.overlay {
        Overlay::Closed => {}
        Overlay::Menu { entries, keyed, min_w, .. } => draw_menu(ui, entries, *keyed, *min_w),
        Overlay::Tip { text, anchor, .. } => {
            let (tw, th) = tip_size(text);
            let (panel, above) = tip_panel(*anchor, tw, th, app.window_width());
            // In the canvas: the panel's offset from the canvas's own top-left.
            let origin = Point::new(panel.x - TIP_MARGIN, panel.y - STEM_H - TIP_MARGIN);
            let local = Rect::new(TIP_MARGIN, TIP_MARGIN + STEM_H, tw, th);
            let stem_x = (anchor.mid_x() - origin.x).clamp(local.x + TIP_RADIUS + STEM_W / 2.0, local.max_x() - TIP_RADIUS - STEM_W / 2.0);
            draw_tip(ui, text, local, stem_x, above);
        }
    }
    0.0
}

/// Geist's menu: `material-menu`, its items in rows that tint gray 3 under the pointer or
/// the keyboard, disabled ones in gray 8, a tick before the current choice.
fn draw_menu(ui: &mut Ui, entries: &[MenuEntry], keyed: Option<usize>, min_w: f64) {
    let (w, h) = menu_size(&|t| ui.p.text_width(t, MENU_TYPO), entries, min_w);
    let panel = Rect::new(MENU_MARGIN, MENU_MARGIN, w, h);
    if !ui.dry() {
        // Raised a step above the page, as the tooltip and the quick actions' keys are.
        ui.p.shadow_round(panel, MENU_RADIUS, &material::MENU_SHADOW);
        crate::ui::widgets::raised(ui, panel, MENU_RADIUS, palette::GRAY_3);
        ui.p.stroke_round(panel.inset(0.5, 0.5), MENU_RADIUS - 0.5, palette::GRAY_5, 1.0);
    }
    // The panel itself is a region, doing nothing: a click on the canvas that falls on no region
    // is in the room left round the panel for its shadow, outside the menu (`app::pointer`).
    ui.hit(id("overlay.menu.panel"), panel, None);
    let ticked = entries.iter().any(|e| e.checked);
    let mut y = panel.y + MENU_PAD;
    for (i, e) in entries.iter().enumerate() {
        if e.title.is_empty() {
            ui.p.hline(panel.x, y + DIVIDER_H / 2.0, panel.w, palette::GRAY_4);
            y += DIVIDER_H;
            continue;
        }
        let row = Rect::new(panel.x + MENU_PAD, y, panel.w - MENU_PAD * 2.0, ROW_H);
        let choose = e.action.clone().map(|a| {
            action(move |app: &mut App| {
                app.close_overlay();
                a(app);
            })
        });
        let enabled = choose.is_some();
        let (hover, _) = ui.hit(id(&format!("overlay.menu.{i}")), row, choose);
        if enabled && (hover || keyed == Some(i)) {
            ui.p.fill_round(row, ROW_RADIUS, palette::GRAY_4);
        }
        let ink = if enabled { palette::GRAY_10 } else { palette::GRAY_8 };
        let mut tx = row.x + ROW_PAD;
        if ticked {
            if e.checked {
                ui.p.symbol("checkmark", icon::SIZE, role::ACCENT, Point::new(tx + icon::SIZE / 2.0, row.mid_y()));
            }
            tx += icon::SIZE + 8.0;
        }
        ui.p.text_in(&e.title, MENU_TYPO, ink, Rect::new(tx, row.y, row.max_x() - ROW_PAD - tx, row.h), Align::Left, Truncate::Tail);
        y += ROW_H;
    }
}

/// Geist's tooltip: the page's background, `--ds-shadow-tooltip` under it, 13-point text in
/// primary text, and a stem pointing at what it speaks for.
fn draw_tip(ui: &Ui, text: &str, r: Rect, stem_x: f64, above: bool) {
    if ui.dry() {
        return;
    }
    ui.p.shadow_round(r, TIP_RADIUS, &material::TIP_SHADOW);
    // Raised a step above the page, as the quick actions' keys are: gray 3 with light along its
    // top edge.
    crate::ui::widgets::raised(ui, r, TIP_RADIUS, palette::GRAY_3);
    ui.p.stroke_round(r.inset(0.5, 0.5), TIP_RADIUS - 0.5, palette::GRAY_5, 1.0);
    // The stem: Geist's rounded-tip triangle, 14 across and 6 deep.
    let stem = Path::new();
    let (base, tip) = if above { (r.max_y() - 0.5, r.max_y() + STEM_H) } else { (r.y + 0.5, r.y - STEM_H) };
    stem.move_to(Point::new(stem_x - STEM_W / 2.0, base));
    stem.line_to(Point::new(stem_x - 1.5, tip - (tip - base).signum() * 1.0));
    stem.curve_to(Point::new(stem_x + 1.5, tip - (tip - base).signum() * 1.0), Point::new(stem_x - 0.5, tip), Point::new(stem_x + 0.5, tip));
    stem.line_to(Point::new(stem_x + STEM_W / 2.0, base));
    stem.close();
    ui.p.fill(&stem, palette::GRAY_3);
    ui.p.paragraph(text, TIP_TYPO, palette::GRAY_10, r.x + TIP_PAD_X, r.y + TIP_PAD_Y, r.w - TIP_PAD_X * 2.0, 0);
}

/// Opens a menu of (title, action) entries at the pointer; an empty title is a divider.
pub fn popup_menu(entries: Vec<(String, Option<Action>)>) {
    let entries = entries.into_iter().map(|(title, action)| MenuEntry { title, action, checked: false }).collect();
    post(move |app| app.open_menu(entries));
}

/// Opens a select's choices just under it (`anchor`, on the page), the current one ticked.
pub fn choice_menu_under(entries: Vec<(String, bool, Action)>, anchor: Rect) {
    let entries = entries.into_iter().map(|(title, checked, action)| MenuEntry { title, action: Some(action), checked }).collect();
    post(move |app| app.open_menu_under(entries, anchor));
}

/// Whether `p`, in the window content's own (unflipped) space `content_h` tall, is on the control
/// an open menu came from: the overlay and the catcher let a press there through to it.
pub fn on_menu_anchor(p: Point, content_h: f64) -> bool {
    with(|app| matches!(app.overlay, Overlay::Menu { anchor: Some(a), .. } if a.contains(Point::new(p.x, content_h - p.y)))).unwrap_or(false)
}

/// A click outside an open menu.
pub fn dismiss_overlay() {
    with(super::App::close_overlay);
}

/// The overlay canvas, handed back to whoever owns the window when it is let go.
pub type OverlayView = Retained<CanvasView>;

/// The views of what is open, matching `Overlay`: only a menu has a catcher under it, and a view
/// is never half-open.
#[derive(Default)]
pub enum Shown {
    #[default]
    None,
    Tip(OverlayView),
    Menu(OverlayView, Catcher),
}

impl Shown {
    pub fn view(&self) -> Option<&OverlayView> {
        match self {
            Shown::None => None,
            Shown::Tip(v) | Shown::Menu(v, _) => Some(v),
        }
    }

    fn into_parts(self) -> (Option<OverlayView>, Option<Catcher>) {
        match self {
            Shown::None => (None, None),
            Shown::Tip(v) => (Some(v), None),
            Shown::Menu(v, c) => (Some(v), Some(c)),
        }
    }
}
pub type Catcher = Retained<CatcherView>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tip_centres_on_a_narrow_region_and_follows_the_pointer_along_a_wide_one() {
        let button = Rect::new(100.0, 50.0, 60.0, 28.0);
        let tip = narrow_to_pointer(button, Some(Point::new(110.0, 60.0)), 120.0);
        assert_eq!(tip, button);
        let row = Rect::new(0.0, 200.0, 800.0, 40.0);
        let tip = narrow_to_pointer(row, Some(Point::new(90.0, 210.0)), 120.0);
        assert_eq!((tip.mid_x(), tip.y, tip.h), (90.0, 200.0, 40.0));
        let (panel, above) = tip_panel(tip, 120.0, 30.0, 900.0);
        assert!(above);
        assert_eq!(panel.mid_x(), 90.0);
        assert_eq!(panel.max_y(), 200.0 - TIP_GAP - STEM_H);
    }
}

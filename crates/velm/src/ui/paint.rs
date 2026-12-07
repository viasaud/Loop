//! Drawing primitives over AppKit: filled and stroked shapes, lines, gradients, text and
//! images, in a flipped space. A painter in measuring mode draws nothing and only answers sizes,
//! so a layout can be worked out with the same code that draws it.

use super::font::font;
use super::guides;
use super::geom::{Point, Rect};
use super::theme::{Color, Typo, TypoKey};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAttributedStringNSStringDrawing, NSBezierPath, NSColor, NSCompositingOperation, NSFont, NSFontAttributeName,
    NSBaselineOffsetAttributeName, NSForegroundColorAttributeName, NSGradient, NSGraphicsContext, NSImage,
    NSLineBreakMode, NSLineCapStyle, NSLineJoinStyle, NSMutableParagraphStyle, NSParagraphStyleAttributeName,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSNumber, NSString};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Truncate {
    Tail,
    Middle,
}

/// A path being built, in canvas coordinates.
pub struct Path(Retained<NSBezierPath>);

impl Default for Path {
    fn default() -> Self {
        Self::new()
    }
}

impl Path {
    pub fn new() -> Path {
        Path(NSBezierPath::bezierPath())
    }
    pub fn rect(r: Rect) -> Path {
        Path(NSBezierPath::bezierPathWithRect(r.ns()))
    }
    pub fn round(r: Rect, radius: f64) -> Path {
        let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        Path(NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r.ns(), radius, radius))
    }
    pub fn oval(r: Rect) -> Path {
        Path(NSBezierPath::bezierPathWithOvalInRect(r.ns()))
    }
    pub fn move_to(&self, p: Point) {
        self.0.moveToPoint(p.ns());
    }
    pub fn line_to(&self, p: Point) {
        self.0.lineToPoint(p.ns());
    }
    pub fn curve_to(&self, p: Point, c1: Point, c2: Point) {
        self.0.curveToPoint_controlPoint1_controlPoint2(p.ns(), c1.ns(), c2.ns());
    }
    pub fn close(&self) {
        self.0.closePath();
    }
    /// Fills where outlines overlap an odd number of times, so an outline inside another is a hole.
    pub fn even_odd(&self) {
        self.0.setWindingRule(objc2_app_kit::NSWindingRule::EvenOdd);
    }

    /// A polyline through the points with each corner rounded off, as one path.
    pub fn rounded(points: &[Point], radius: f64) -> Path {
        let path = Path::new();
        let Some(first) = points.first() else { return path };
        path.move_to(*first);
        for i in 1..points.len().saturating_sub(1) {
            let (a, b, c) = (points[i - 1], points[i], points[i + 1]);
            let (d1, d2) = ((a.x - b.x).hypot(a.y - b.y), (b.x - c.x).hypot(b.y - c.y));
            let k = radius.min(d1 / 2.0).min(d2 / 2.0);
            if k <= 0.0 {
                path.line_to(b);
                continue;
            }
            let p1 = Point::new(b.x + (a.x - b.x) / d1 * k, b.y + (a.y - b.y) / d1 * k);
            let p2 = Point::new(b.x + (c.x - b.x) / d2 * k, b.y + (c.y - b.y) / d2 * k);
            path.line_to(p1);
            path.curve_to(p2, b, b);
        }
        if points.len() > 1 {
            path.line_to(points[points.len() - 1]);
        }
        path
    }

    /// The corners of a stepped line: each reading holds level until the next one.
    pub fn step_corners(points: &[Point]) -> Vec<Point> {
        let mut corners = Vec::with_capacity(points.len() * 2);
        for (i, p) in points.iter().enumerate() {
            if i > 0 && (points[i - 1].y - p.y).abs() > 0.01 {
                corners.push(Point::new(p.x, points[i - 1].y));
            }
            corners.push(*p);
        }
        corners
    }
}

thread_local! {
    /// The paragraph styles text is drawn with, made once each.
    static STYLES: std::cell::RefCell<std::collections::HashMap<(Option<Truncate>, Align, Option<u64>), Retained<NSMutableParagraphStyle>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// A paragraph style. With `line`, every line of wrapped text is exactly that tall, as Geist's
/// `line-height` makes it; a single line is placed in its line by the painter instead.
fn paragraph_style(truncate: Option<Truncate>, align: Align, line: Option<f64>) -> Retained<NSMutableParagraphStyle> {
    STYLES.with(|styles| {
        styles
            .borrow_mut()
            .entry((truncate, align, line.map(f64::to_bits)))
            .or_insert_with(|| {
                let style = NSMutableParagraphStyle::new();
                if let Some(l) = line {
                    style.setMinimumLineHeight(l);
                    style.setMaximumLineHeight(l);
                }
                style.setLineBreakMode(match truncate {
                    Some(Truncate::Tail) => NSLineBreakMode::ByTruncatingTail,
                    Some(Truncate::Middle) => NSLineBreakMode::ByTruncatingMiddle,
                    None => NSLineBreakMode::ByWordWrapping,
                });
                style.setAlignment(match align {
                    Align::Left => objc2_app_kit::NSTextAlignment::Left,
                    Align::Center => objc2_app_kit::NSTextAlignment::Center,
                    Align::Right => objc2_app_kit::NSTextAlignment::Right,
                });
                style
            })
            .clone()
    })
}

/// Text attributes and measured sizes, kept between passes: every pass lays out and draws the
/// same few hundred strings, and building their attributes and asking Core Text for their size
/// is most of what a pass costs. Emptied once it has grown large.
#[derive(Default)]
struct TextCache {
    attributes: std::collections::HashMap<(TypoKey, [u64; 4], Option<Truncate>, Align, bool), Retained<NSDictionary<NSString, AnyObject>>>,
    sizes: std::collections::HashMap<(String, TypoKey), (f64, f64)>,
    paragraphs: std::collections::HashMap<(String, TypoKey, u64), f64>,
    /// Each first glyph's left side bearing in a style (`ink_inset`).
    insets: std::collections::HashMap<(char, TypoKey), f64>,
}

thread_local! {
    static TEXT: std::cell::RefCell<TextCache> = std::cell::RefCell::new(TextCache::default());
}

fn with_text_cache<R>(f: impl FnOnce(&mut TextCache) -> R) -> R {
    TEXT.with(|c| {
        let mut c = c.borrow_mut();
        if c.sizes.len() > 4096 || c.paragraphs.len() > 1024 {
            *c = TextCache::default();
        }
        f(&mut c)
    })
}

/// Text attributes: the style's face, a colour, and how a line ends. With
/// `wrapped`, lines take the style's full line height, the glyphs centred in each.
fn attributes(typo: Typo, color: Color, truncate: Option<Truncate>, align: Align, wrapped: bool) -> Retained<NSDictionary<NSString, AnyObject>> {
    let key = (typo.key(), color.components().map(f64::to_bits), truncate, align, wrapped);
    if let Some(a) = with_text_cache(|c| c.attributes.get(&key).cloned()) {
        return a;
    }
    let f: Retained<NSFont> = font(typo);
    let c: Retained<NSColor> = color.ns();
    let style = paragraph_style(truncate, align, wrapped.then_some(typo.line));
    // A fixed line puts what it adds above the glyphs; raising them by half of it centres them.
    let raise = NSNumber::new_f64(if wrapped { half_leading(typo) } else { 0.0 });
    let attrs: Retained<NSDictionary<NSString, AnyObject>> = unsafe {
        NSDictionary::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName, NSBaselineOffsetAttributeName],
            &[f.as_ref() as &AnyObject, c.as_ref() as &AnyObject, style.as_ref() as &AnyObject, raise.as_ref() as &AnyObject],
        )
    };
    with_text_cache(|c| c.attributes.insert(key, attrs.clone()));
    attrs
}

pub fn attributed(text: &str, typo: Typo, color: Color, truncate: Option<Truncate>, align: Align) -> Retained<NSAttributedString> {
    attributed_as(text, typo, color, truncate, align, false)
}

/// The Mac's key symbols, drawn in the system face as its menus draw them (`font::key_font`).
const KEY_SYMBOLS: &str = "⇧⌃⌥⌘⌫⌦⏎↩⇥⇪⎋";

fn attributed_as(text: &str, typo: Typo, color: Color, truncate: Option<Truncate>, align: Align, wrapped: bool) -> Retained<NSAttributedString> {
    let attrs = attributes(typo, color, truncate, align, wrapped);
    let plain = unsafe { NSAttributedString::new_with_attributes(&NSString::from_str(text), &attrs) };
    if !text.chars().any(|c| KEY_SYMBOLS.contains(c)) {
        return plain;
    }
    let mixed = objc2_foundation::NSMutableAttributedString::from_attributed_nsstring(&plain);
    let key_font = super::font::key_font(typo);
    let mut at = 0;
    for c in text.chars() {
        let len = c.len_utf16();
        if KEY_SYMBOLS.contains(c) {
            unsafe { mixed.addAttribute_value_range(NSFontAttributeName, &key_font, objc2_foundation::NSRange::new(at, len)) };
        }
        at += len;
    }
    Retained::into_super(mixed)
}

/// The size one line of text's glyph box takes, unrounded.
fn text_size(text: &str, typo: Typo) -> (f64, f64) {
    let key = (text.to_string(), typo.key());
    if let Some(s) = with_text_cache(|c| c.sizes.get(&key).copied()) {
        return s;
    }
    let size = attributed(text, typo, Color::WHITE, None, Align::Left).size();
    let s = (size.width, size.height);
    with_text_cache(|c| c.sizes.insert(key, s));
    s
}

/// How far right of where its line starts a text's ink begins: its first glyph's left side
/// bearing, from the glyph's own bounds (`UsesDeviceMetrics`). It grows with the size: in
/// OpenMono a 48-point figure's is 3.5 points against 1 for the 14-point caption under it, which
/// shows as an indent.
pub fn ink_inset(text: &str, typo: Typo) -> f64 {
    use objc2_app_kit::{NSAttributedStringNSExtendedStringDrawing, NSStringDrawingOptions};
    let Some(first) = text.chars().next() else { return 0.0 };
    let key = (first, typo.key());
    if let Some(i) = with_text_cache(|c| c.insets.get(&key).copied()) {
        return i;
    }
    let glyph = attributed(&first.to_string(), typo, Color::WHITE, None, Align::Left);
    let bounds = glyph.boundingRectWithSize_options_context(objc2_foundation::NSSize::new(10_000.0, 10_000.0), NSStringDrawingOptions::UsesDeviceMetrics | NSStringDrawingOptions::UsesLineFragmentOrigin, None);
    // A space has no ink: nothing to line up.
    let inset = if bounds.size.width > 0.0 { bounds.origin.x } else { 0.0 };
    with_text_cache(|c| c.insets.insert(key, inset));
    inset
}

/// What one line of text in a style occupies: its Geist line height.
pub fn line_height(typo: Typo) -> f64 {
    typo.line
}

/// The height of the face's own glyph box, which Geist's line height is centred around.
fn glyph_height(typo: Typo) -> f64 {
    let f = font(typo);
    f.ascender() - f.descender() + f.leading()
}

/// Half of what the line height adds over the glyph box: the space above the glyphs when a line
/// is centred, as CSS centres it.
fn half_leading(typo: Typo) -> f64 {
    ((typo.line - glyph_height(typo)) / 2.0).round()
}

/// How far a face's baseline sits below the top of its glyph box, as `text_in` places it.
pub fn ascender(typo: Typo) -> f64 {
    font(typo).ascender()
}

/// How far the baseline sits below `y` for text drawn by `Painter::text` at `y`.
pub fn baseline(typo: Typo) -> f64 {
    half_leading(typo) + ascender(typo)
}

/// The height of a face's capitals: the part of a line the eye takes as its middle.
pub fn cap_height(typo: Typo) -> f64 {
    font(typo).capHeight()
}

/// Where `text_in` puts the baseline of a line in `r`: its capitals' middle on the box's middle
/// (to the half point), so text of any size centres on the same line as an icon or a control
/// beside it. Centring the face's whole glyph box instead sets the capitals a point low, and
/// text of two sizes a point apart.
pub fn centred_baseline(r: Rect, typo: Typo) -> f64 {
    ((r.mid_y() + cap_height(typo) / 2.0) * 2.0).round() / 2.0
}

fn align_edge(r: Rect, align: Align) -> f64 {
    match align {
        Align::Left => r.x,
        Align::Center => r.mid_x(),
        Align::Right => r.max_x(),
    }
}

/// Draws a large rounded rectangle's shape in nine pieces instead of one, for the same pixels in
/// a fraction of the time: Core Graphics works out a shape's coverage across every row of its
/// whole box, so a one-point ring around a card cost as much as filling the card. `draw` paints
/// the whole shape, and is clipped in turn to each corner and each side, `reach` deep from the
/// edge of `r`; `inside` fills what lies further in, if anything does (a fill, not a ring).
///
/// The cuts are on whole points, which are whole pixels at every scale a Mac draws at, so no
/// pixel is shared between two pieces. A stroke's pixels come out exactly as drawn whole; a
/// fill's do only when its own edges are on whole points too (`fill_round` checks).
/// Returns false, drawing nothing, when the shape is too small for pieces to save anything.
fn in_pieces(r: Rect, reach: f64, draw: impl Fn(), inside: Option<impl Fn(Rect)>) -> bool {
    let (x0, y0, x1, y1) = (r.x.floor(), r.y.floor(), r.max_x().ceil(), r.max_y().ceil());
    let (left, top) = ((r.x + reach).ceil(), (r.y + reach).ceil());
    let (right, bottom) = ((r.max_x() - reach).floor(), (r.max_y() - reach).floor());
    // Below a few thousand square points, the pieces' own cost is more than they save.
    if right - left < 16.0 || bottom - top < 16.0 || r.w * r.h < 4000.0 {
        return false;
    }
    let cells = [
        Rect::new(x0, y0, left - x0, top - y0),
        Rect::new(left, y0, right - left, top - y0),
        Rect::new(right, y0, x1 - right, top - y0),
        Rect::new(x0, top, left - x0, bottom - top),
        Rect::new(right, top, x1 - right, bottom - top),
        Rect::new(x0, bottom, left - x0, y1 - bottom),
        Rect::new(left, bottom, right - left, y1 - bottom),
        Rect::new(right, bottom, x1 - right, y1 - bottom),
    ];
    for cell in cells {
        NSGraphicsContext::saveGraphicsState_class();
        NSBezierPath::clipRect(cell.ns());
        draw();
        NSGraphicsContext::restoreGraphicsState_class();
    }
    if let Some(inside) = inside {
        inside(Rect::new(left, top, right - left, bottom - top));
    }
    true
}

pub struct Painter {
    /// True while measuring: nothing is drawn.
    pub dry: bool,
}

impl Painter {
    pub fn new(dry: bool) -> Painter {
        Painter { dry }
    }

    pub fn fill(&self, path: &Path, color: Color) {
        if self.dry || color.is_clear() {
            return;
        }
        color.ns().setFill();
        path.0.fill();
    }

    pub fn stroke(&self, path: &Path, color: Color, width: f64) {
        if self.dry || color.is_clear() {
            return;
        }
        color.ns().setStroke();
        path.0.setLineWidth(width);
        path.0.setLineCapStyle(NSLineCapStyle::Round);
        path.0.setLineJoinStyle(NSLineJoinStyle::Round);
        path.0.stroke();
    }

    pub fn stroke_dashed(&self, path: &Path, color: Color, width: f64, dash: &[f64]) {
        if self.dry {
            return;
        }
        color.ns().setStroke();
        path.0.setLineWidth(width);
        path.0.setLineCapStyle(NSLineCapStyle::Butt);
        unsafe {
            path.0.setLineDash_count_phase(dash.as_ptr(), dash.len() as isize, 0.0);
        }
        path.0.stroke();
    }

    pub fn fill_rect(&self, r: Rect, color: Color) {
        if self.dry || color.is_clear() {
            return;
        }
        guides::note_box(r, "fill");
        color.ns().setFill();
        NSBezierPath::fillRect(r.ns());
    }

    pub fn fill_round(&self, r: Rect, radius: f64, color: Color) {
        if self.dry || color.is_clear() {
            return;
        }
        guides::note_box(r, "round");
        let path = Path::round(r, radius);
        color.ns().setFill();
        // A fill whose edges fall between pixels is drawn whole: clipped, its edges' partial
        // coverage rounds a step differently. A ring keeps every pixel either way.
        let on_points = [r.x, r.y, r.max_x(), r.max_y()].iter().all(|v| v.fract() == 0.0);
        if !(on_points && in_pieces(r, radius, || path.0.fill(), Some(|inside: Rect| NSBezierPath::fillRect(inside.ns())))) {
            path.0.fill();
        }
    }
    /// Several rounded rectangles of one colour, filled as one shape.
    pub fn fill_rounds(&self, rects: impl IntoIterator<Item = Rect>, radius: f64, color: Color) {
        if self.dry || color.is_clear() {
            return;
        }
        let path = Path::new();
        let mut union: Option<Rect> = None;
        for r in rects {
            union = Some(union.map_or(r, |u| u.union(r)));
            let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
            path.0.appendBezierPathWithRoundedRect_xRadius_yRadius(r.ns(), radius, radius);
        }
        if let Some(u) = union {
            guides::note_box(u, "rounds");
        }
        self.fill(&path, color);
    }

    /// The CSS `box-shadow` layers of a rounded rectangle, each (offset y, blur, spread, alpha of
    /// black), blurred as Core Graphics blurs a shadow. The rectangle itself is left for the caller
    /// to fill over them; Geist's spreads are never positive, so nothing shows past it but shadow.
    pub fn shadow_round(&self, r: Rect, radius: f64, layers: &[(f64, f64, f64, f64)]) {
        if self.dry {
            return;
        }
        for &(dy, blur, spread, alpha) in layers {
            NSGraphicsContext::saveGraphicsState_class();
            let shadow = objc2_app_kit::NSShadow::new();
            // A flipped context still offsets shadows in its unflipped space: up is positive.
            shadow.setShadowOffset(objc2_foundation::NSSize::new(0.0, -dy));
            shadow.setShadowBlurRadius(blur);
            shadow.setShadowColor(Some(&Color::BLACK.alpha(alpha).ns()));
            shadow.set();
            let shape = r.inset(-spread, -spread);
            Color::BLACK.ns().setFill();
            Path::round(shape, (radius + spread).max(0.0)).0.fill();
            NSGraphicsContext::restoreGraphicsState_class();
        }
    }
    pub fn stroke_round(&self, r: Rect, radius: f64, color: Color, width: f64) {
        if self.dry {
            return;
        }
        guides::note_box(r, "stroke");
        let half = width / 2.0;
        let inner = r.inset(half, half);
        let path = Path::round(inner, (radius - half).max(0.0));
        color.ns().setStroke();
        path.0.setLineWidth(width);
        // The ink lies within `width` of the edge, and the corners curve within `radius` of it.
        if !in_pieces(r, radius.max(width), || path.0.stroke(), None::<fn(Rect)>) {
            path.0.stroke();
        }
    }

    pub fn circle(&self, center: Point, radius: f64, color: Color) {
        if self.dry {
            return;
        }
        let r = Rect::new(center.x - radius, center.y - radius, radius * 2.0, radius * 2.0);
        guides::note_mark(r, "circle");
        self.fill(&Path::oval(r), color);
    }

    /// A one-point hairline across, on whole pixels so it is sharp.
    pub fn hline(&self, x: f64, y: f64, w: f64, color: Color) {
        self.fill_rect(Rect::new(x, y.round(), w, 1.0), color);
    }

    pub fn vline(&self, x: f64, y: f64, h: f64, color: Color) {
        self.fill_rect(Rect::new(x.round(), y, 1.0, h), color);
    }

    pub fn line(&self, a: Point, b: Point, color: Color, width: f64) {
        if self.dry {
            return;
        }
        let p = Path::new();
        p.move_to(a);
        p.line_to(b);
        self.stroke(&p, color, width);
    }

    /// Fills a path with a vertical gradient from `top` (at y0) to `bottom` (at y1).
    pub fn fill_gradient(&self, path: &Path, top: Color, bottom: Color, y0: f64, y1: f64) {
        if self.dry {
            return;
        }
        let Some(gradient) = NSGradient::initWithStartingColor_endingColor(NSGradient::alloc(), &top.ns(), &bottom.ns()) else {
            return;
        };
        self.save();
        path.0.addClip();
        let r = Rect::new(-10000.0, y0.min(y1), 30000.0, (y1 - y0).abs().max(0.5));
        // Flipped canvas: an angle of 90 runs from the bottom of the rectangle to its top on
        // screen, so -90 runs from y0 (top) to y1 (bottom).
        gradient.drawInRect_angle(r.ns(), if y1 >= y0 { 90.0 } else { -90.0 });
        self.restore();
    }

    pub fn save(&self) {
        if !self.dry {
            NSGraphicsContext::saveGraphicsState_class();
        }
    }

    pub fn restore(&self) {
        if !self.dry {
            NSGraphicsContext::restoreGraphicsState_class();
        }
    }

    pub fn clip(&self, r: Rect) {
        if !self.dry {
            NSBezierPath::clipRect(r.ns());
        }
    }

    pub fn clip_path(&self, p: &Path) {
        if !self.dry {
            p.0.addClip();
        }
    }

    /// The width of a single line of text.
    pub fn text_width(&self, text: &str, typo: Typo) -> f64 {
        text_size(text, typo).0.ceil()
    }

    /// Draws one line of text in a line `line_height(typo)` tall whose top-left is (x, y).
    /// Returns its width.
    pub fn text(&self, text: &str, typo: Typo, color: Color, x: f64, y: f64) -> f64 {
        let (w, _) = text_size(text, typo);
        if !self.dry {
            guides::note_text(text, x, y + baseline(typo), "baseline");
            attributed(text, typo, color, None, Align::Left).drawAtPoint(Point::new(x, y + half_leading(typo)).ns());
        }
        w
    }

    /// One line of text vertically centred in `r` (`centred_baseline`), aligned and truncated to
    /// fit its width. For the separate pieces of a row: a name, a figure at its end, a button's
    /// label. Text read on with other text goes on that text's baseline (`text_at_baseline`).
    pub fn text_in(&self, text: &str, typo: Typo, color: Color, r: Rect, align: Align, truncate: Truncate) -> f64 {
        let w = text_size(text, typo).0;
        if !self.dry {
            guides::note_text(&shown(text, w, r.w), align_edge(r, align), r.mid_y(), "middle");
            self.draw_line(text, typo, color, r, centred_baseline(r, typo), align, truncate);
        }
        w.min(r.w)
    }

    /// `text_in`, left-aligned, moved so its first glyph's ink starts at `ink_x` rather than its
    /// line at `r.x`: for large type over smaller text, whose bearings differ (`ink_inset`), so
    /// the two read as starting at one edge. The guide stays at `r.x`, the column's edge.
    pub fn text_in_inked(&self, text: &str, typo: Typo, color: Color, r: Rect, ink_x: f64, truncate: Truncate) -> f64 {
        let w = text_size(text, typo).0;
        if !self.dry {
            guides::note_text(&shown(text, w, r.w), r.x, r.mid_y(), "middle");
            let dx = ink_x - ink_inset(text, typo) - r.x;
            self.draw_line(text, typo, color, Rect::new(r.x + dx, r.y, r.w - dx, r.h), centred_baseline(r, typo), Align::Left, truncate);
        }
        w.min(r.w)
    }

    /// One line of text with its baseline at `baseline`, across `r`'s width (its height is
    /// ignored), aligned and truncated to fit. For text read on with other text in another size:
    /// a figure's unit, the number after a name, a caption on a heading's line.
    pub fn text_at_baseline(&self, text: &str, typo: Typo, color: Color, r: Rect, baseline: f64, align: Align, truncate: Truncate) -> f64 {
        let w = text_size(text, typo).0;
        if !self.dry {
            guides::note_text(&shown(text, w, r.w), align_edge(r, align), baseline, "baseline");
            self.draw_line(text, typo, color, r, baseline, align, truncate);
        }
        w.min(r.w)
    }

    fn draw_line(&self, text: &str, typo: Typo, color: Color, r: Rect, baseline: f64, align: Align, truncate: Truncate) {
        let h = text_size(text, typo).1;
        let y = baseline - ascender(typo);
        attributed(text, typo, color, Some(truncate), align).drawInRect(Rect::new(r.x, y, r.w, h).ns());
    }

    /// Wrapped text within a width. Returns the height used. `max_lines` of 0 means no limit.
    pub fn paragraph(&self, text: &str, typo: Typo, color: Color, x: f64, y: f64, w: f64, max_lines: usize) -> f64 {
        use objc2_app_kit::{NSAttributedStringNSExtendedStringDrawing, NSStringDrawingOptions};
        let opts = NSStringDrawingOptions::UsesLineFragmentOrigin;
        let key = (text.to_string(), typo.key(), w.to_bits());
        let full = match with_text_cache(|c| c.paragraphs.get(&key).copied()) {
            Some(h) => h,
            None => {
                let s = attributed_as(text, typo, color, None, Align::Left, true);
                let h = s.boundingRectWithSize_options_context(objc2_foundation::NSSize::new(w, 100000.0), opts, None).size.height.ceil();
                with_text_cache(|c| c.paragraphs.insert(key, h));
                h
            }
        };
        let lh = line_height(typo);
        let mut h = full;
        if max_lines > 0 {
            h = h.min(lh * max_lines as f64);
        }
        if !self.dry {
            let opts = if max_lines > 0 {
                NSStringDrawingOptions::UsesLineFragmentOrigin | NSStringDrawingOptions::TruncatesLastVisibleLine
            } else {
                opts
            };
            guides::note_text(text, x, y + baseline(typo), "baseline");
            let t = attributed_as(text, typo, color, if max_lines == 1 { Some(Truncate::Tail) } else { None }, Align::Left, true);
            t.drawWithRect_options_context(Rect::new(x, y, w, h).ns(), opts, None);
        }
        h
    }

    /// Draws an image into a rectangle, upright in the flipped canvas.
    pub fn image(&self, image: &NSImage, r: Rect, alpha: f64) {
        if self.dry {
            return;
        }
        guides::note_mark(r, "image");
        unsafe {
            image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                r.ns(),
                objc2_foundation::NSRect::ZERO,
                NSCompositingOperation::SourceOver,
                alpha,
                true,
                None,
            );
        }
    }
}

/// A new bitmap `width` × `height` pixels, drawn into by `draw` with it as the current context.
/// Given a size in `points`, the drawing is in points, scaled to the pixels; without one, it is
/// in pixels. None when AppKit can't make one.
pub fn bitmap(width: isize, height: isize, points: Option<objc2_foundation::NSSize>, draw: impl FnOnce(&objc2_app_kit::NSGraphicsContext)) -> Option<Retained<objc2_app_kit::NSBitmapImageRep>> {
    use objc2_app_kit::{NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext};
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), width, height, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0,
        )
    }?;
    if let Some(size) = points {
        rep.setSize(size);
    }
    let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    // What is drawn into a picture is not on the page, wherever its own origin puts it.
    let _mute = guides::mute();
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&ctx));
    draw(&ctx);
    NSGraphicsContext::restoreGraphicsState_class();
    Some(rep)
}

/// What the guides record of a line `w` wide drawn in `room`: the line, or, cut short, the line
/// marked as cut, so a tooltip giving it in full is not taken for a repeat.
fn shown(text: &str, w: f64, room: f64) -> String {
    if w > room + 0.5 { format!("{text} (cut)") } else { text.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::Color;

    /// The pixels of shapes drawn by `draw` over an opaque ground, at `scale` pixels a point.
    fn pixels(scale: f64, draw: impl FnOnce(&Painter)) -> Vec<u8> {
        let (w, h) = (400.0, 300.0);
        let rep = bitmap((w * scale) as isize, (h * scale) as isize, Some(objc2_foundation::NSSize::new(w, h)), |_| {
            let p = Painter::new(false);
            Color::rgba(0.95, 0.95, 0.95, 1.0).ns().setFill();
            NSBezierPath::fillRect(Rect::new(0.0, 0.0, w, h).ns());
            draw(&p);
        })
        .expect("a bitmap");
        let len = (rep.bytesPerRow() * rep.pixelsHigh()) as usize;
        unsafe { std::slice::from_raw_parts(rep.bitmapData(), len) }.to_vec()
    }

    /// Cards and controls as pages draw them: on whole points and off them, translucent or not,
    /// rings of one and four points.
    const SHAPES: [(Rect, f64, f64); 5] = [
        (Rect { x: 20.0, y: 20.0, w: 300.0, h: 120.0 }, 12.0, 1.0),
        (Rect { x: 10.5, y: 150.25, w: 250.75, h: 90.5 }, 8.0, 1.0),
        (Rect { x: 40.25, y: 30.75, w: 140.5, h: 200.25 }, 6.5, 4.0),
        (Rect { x: 200.0, y: 160.0, w: 180.0, h: 120.0 }, 0.0, 1.0),
        (Rect { x: 300.5, y: 10.5, w: 60.0, h: 60.0 }, 30.0, 2.0),
    ];

    #[test]
    fn large_rounded_shapes_drawn_in_pieces_keep_every_pixel() {
        let colors = [Color::rgba(0.1, 0.2, 0.3, 1.0), Color::rgba(0.9, 0.1, 0.2, 0.45)];
        for scale in [1.0, 2.0] {
            for color in colors {
                let pieces = pixels(scale, |p| {
                    for (r, radius, width) in SHAPES {
                        p.fill_round(r, radius, color);
                        p.stroke_round(r, radius, color.alpha(0.6), width);
                    }
                });
                let whole = pixels(scale, |_| {
                    for (r, radius, width) in SHAPES {
                        color.ns().setFill();
                        Path::round(r, radius).0.fill();
                        let half = width / 2.0;
                        let ring = Path::round(r.inset(half, half), (radius - half).max(0.0));
                        color.alpha(0.6).ns().setStroke();
                        ring.0.setLineWidth(width);
                        ring.0.stroke();
                    }
                });
                let differ = pieces.iter().zip(&whole).filter(|(a, b)| a != b).count();
                assert_eq!(differ, 0, "{differ} bytes differ at {scale}x");
            }
        }
    }
}


//! Drawing primitives over AppKit: filled and stroked shapes, smooth lines, gradients, text and
//! images, in a flipped space. A painter in measuring mode draws nothing and only answers sizes,
//! so a layout can be worked out with the same code that draws it.

use super::font::font;
use super::geom::{Point, Rect};
use super::theme::{Color, Typo, TypoKey};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAttributedStringNSStringDrawing, NSBezierPath, NSColor, NSCompositingOperation, NSFont, NSFontAttributeName,
    NSBaselineOffsetAttributeName, NSForegroundColorAttributeName, NSGradient, NSGraphicsContext, NSImage, NSKernAttributeName,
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

    /// A monotone cubic curve through the points: smooth, but it never overshoots a reading.
    pub fn smooth(points: &[Point]) -> Path {
        let path = Path::new();
        let Some(first) = points.first() else { return path };
        path.move_to(*first);
        let n = points.len();
        if n <= 2 {
            for p in &points[1..] {
                path.line_to(*p);
            }
            return path;
        }
        let mut slopes = vec![0.0; n - 1];
        for i in 0..n - 1 {
            let dx = points[i + 1].x - points[i].x;
            slopes[i] = if dx == 0.0 { 0.0 } else { (points[i + 1].y - points[i].y) / dx };
        }
        let mut t = vec![0.0; n];
        t[0] = slopes[0];
        t[n - 1] = slopes[n - 2];
        for i in 1..n - 1 {
            t[i] = if slopes[i - 1] * slopes[i] <= 0.0 { 0.0 } else { (slopes[i - 1] + slopes[i]) / 2.0 };
        }
        for i in 0..n - 1 {
            if slopes[i] == 0.0 {
                t[i] = 0.0;
                t[i + 1] = 0.0;
                continue;
            }
            let a = t[i] / slopes[i];
            let b = t[i + 1] / slopes[i];
            let sum = a * a + b * b;
            if sum > 9.0 {
                let k = 3.0 / sum.sqrt();
                t[i] = k * a * slopes[i];
                t[i + 1] = k * b * slopes[i];
            }
        }
        for i in 0..n - 1 {
            let dx = (points[i + 1].x - points[i].x) / 3.0;
            path.curve_to(
                points[i + 1],
                Point::new(points[i].x + dx, points[i].y + t[i] * dx),
                Point::new(points[i + 1].x - dx, points[i + 1].y - t[i + 1] * dx),
            );
        }
        path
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

/// Text attributes: the style's face and letter spacing, a colour, and how a line ends. With
/// `wrapped`, lines take the style's full line height, the glyphs centred in each.
fn attributes(typo: Typo, color: Color, truncate: Option<Truncate>, align: Align, wrapped: bool) -> Retained<NSDictionary<NSString, AnyObject>> {
    let key = (typo.key(), color.now().map(f64::to_bits), truncate, align, wrapped);
    if let Some(a) = with_text_cache(|c| c.attributes.get(&key).cloned()) {
        return a;
    }
    let f: Retained<NSFont> = font(typo);
    let c: Retained<NSColor> = color.ns();
    let style = paragraph_style(truncate, align, wrapped.then_some(typo.line));
    let kern = NSNumber::new_f64(typo.tracking);
    // A fixed line puts what it adds above the glyphs; raising them by half of it centres them.
    let raise = NSNumber::new_f64(if wrapped { half_leading(typo) } else { 0.0 });
    let attrs: Retained<NSDictionary<NSString, AnyObject>> = unsafe {
        NSDictionary::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName, NSKernAttributeName, NSBaselineOffsetAttributeName],
            &[f.as_ref() as &AnyObject, c.as_ref() as &AnyObject, style.as_ref() as &AnyObject, kern.as_ref() as &AnyObject, raise.as_ref() as &AnyObject],
        )
    };
    with_text_cache(|c| c.attributes.insert(key, attrs.clone()));
    attrs
}

pub fn attributed(text: &str, typo: Typo, color: Color, truncate: Option<Truncate>, align: Align) -> Retained<NSAttributedString> {
    attributed_as(text, typo, color, truncate, align, false)
}

fn attributed_as(text: &str, typo: Typo, color: Color, truncate: Option<Truncate>, align: Align, wrapped: bool) -> Retained<NSAttributedString> {
    let attrs = attributes(typo, color, truncate, align, wrapped);
    unsafe { NSAttributedString::new_with_attributes(&NSString::from_str(text), &attrs) }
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

    /// A stroke with square ends and sharp corners, as the spark is drawn.
    pub fn stroke_square(&self, path: &Path, color: Color, width: f64) {
        if self.dry || color.is_clear() {
            return;
        }
        color.ns().setStroke();
        path.0.setLineWidth(width);
        path.0.setLineCapStyle(NSLineCapStyle::Square);
        path.0.setLineJoinStyle(NSLineJoinStyle::Miter);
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
        color.ns().setFill();
        NSBezierPath::fillRect(r.ns());
    }

    pub fn fill_round(&self, r: Rect, radius: f64, color: Color) {
        if self.dry || color.is_clear() {
            return;
        }
        self.fill(&Path::round(r, radius), color);
    }
    /// Several rounded rectangles of one colour, filled as one shape.
    pub fn fill_rounds(&self, rects: impl IntoIterator<Item = Rect>, radius: f64, color: Color) {
        if self.dry || color.is_clear() {
            return;
        }
        let path = Path::new();
        for r in rects {
            let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
            path.0.appendBezierPathWithRoundedRect_xRadius_yRadius(r.ns(), radius, radius);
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
        let half = width / 2.0;
        let inner = r.inset(half, half);
        let path = Path::round(inner, (radius - half).max(0.0));
        color.ns().setStroke();
        path.0.setLineWidth(width);
        path.0.stroke();
    }

    pub fn circle(&self, center: Point, radius: f64, color: Color) {
        if self.dry {
            return;
        }
        self.fill(&Path::oval(Rect::new(center.x - radius, center.y - radius, radius * 2.0, radius * 2.0)), color);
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

    /// Measures a single line of text.
    pub fn measure(&self, text: &str, typo: Typo) -> (f64, f64) {
        let (w, h) = text_size(text, typo);
        (w.ceil(), h.ceil())
    }

    pub fn text_width(&self, text: &str, typo: Typo) -> f64 {
        self.measure(text, typo).0
    }

    /// Draws one line of text in a line `line_height(typo)` tall whose top-left is (x, y).
    /// Returns its width.
    pub fn text(&self, text: &str, typo: Typo, color: Color, x: f64, y: f64) -> f64 {
        let (w, _) = text_size(text, typo);
        if !self.dry {
            attributed(text, typo, color, None, Align::Left).drawAtPoint(Point::new(x, y + half_leading(typo)).ns());
        }
        w
    }

    /// One line of text vertically centred in `r`, aligned and truncated to fit its width.
    pub fn text_in(&self, text: &str, typo: Typo, color: Color, r: Rect, align: Align, truncate: Truncate) -> f64 {
        let (w, h) = text_size(text, typo);
        if !self.dry {
            let y = r.y + ((r.h - h) / 2.0).round();
            attributed(text, typo, color, Some(truncate), align).drawInRect(Rect::new(r.x, y, r.w, h).ns());
        }
        w.min(r.w)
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
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&ctx));
    draw(&ctx);
    NSGraphicsContext::restoreGraphicsState_class();
    Some(rep)
}

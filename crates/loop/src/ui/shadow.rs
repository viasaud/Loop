//! Shadows without blurring at every paint. Core Graphics blurs a shadow across the whole of
//! its shape on each draw, so a card as tall as a long list cost most of a page's paint. Each
//! layer is blurred once instead, round a rectangle just long enough on each side to hold two
//! corners and a straight run between them (or the shape's own length, on a side too short to
//! save anything), and kept. A shadow is then drawn as pieces of that picture: the corners as
//! they are, and the one-pixel run along each long side stretched; the middle is the shape
//! itself, left for the caller to fill over. Along a side far enough from the corners a blurred
//! edge is the same at every pixel, so the pieces give the pixels Core Graphics would have.
//!
//! The pieces are laid on whole device pixels, and the picture is made with the rectangle at
//! the same fraction of a pixel as the shadow it stands for, so nothing is resampled.

use super::geom::Rect;
use super::num::index;
use objc2::rc::Retained;
use objc2::msg_send;
use objc2_app_kit::NSGraphicsContext;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;

/// One layer of a shadow: (offset y, blur, spread, alpha of black), as `Painter::shadow_round`.
pub type Layer = (f64, f64, f64, f64);

/// How finely a rectangle's place within a pixel is told apart: 64ths.
const PHASES: f64 = 64.0;

/// Pictures kept at most; past this they are all let go and made again as needed.
const KEPT: usize = 128;

/// Draws one layer of a rounded rectangle's shadow from a kept picture, returning false (and
/// drawing nothing) when it can't: a shape too small on both sides for pieces to save anything,
/// or a canvas turned or stretched unevenly. `blur_layer` draws the layer straight, as Core
/// Graphics would.
pub fn draw(r: Rect, radius: f64, layer: Layer, blur_layer: &dyn Fn(Rect)) -> bool {
    let Some((cg, flipped)) = current() else { return false };
    let t = unsafe { CGContextGetCTM(cg) };
    let s = t.a;
    if t.b != 0.0 || t.c != 0.0 || !(1.0..=4.0).contains(&s) || (t.d.abs() - s).abs() > 1e-9 {
        return false;
    }
    let (dy, blur, spread, _) = layer;
    // How far in from each corner a side's shadow settles, and how far out past the shape it
    // reaches, in device pixels: three blur radii takes in all Core Graphics' blur gives.
    let cut = (s * (radius + 3.0 * blur + dy.abs() + spread.abs() + 1.0)).ceil();
    let margin = (s * (3.0 * blur + dy.abs() + spread.max(0.0) + 1.0)).ceil();
    // In the context's base space, its pixels with y up, where the pieces are drawn.
    let d = unsafe { CGRectApplyAffineTransform(r.ns(), t) };
    let (x, x0, x1) = Axis::new(d.origin.x, d.origin.x + d.size.width, cut);
    let (y, y0, y1) = Axis::new(d.origin.y, d.origin.y + d.size.height, cut);
    if x.stretch == 0.0 && y.stretch == 0.0 {
        return false;
    }
    // Made in the canvas's own colour space, so a piece is drawn without being converted.
    let space = unsafe { CGBitmapContextGetColorSpace(cg) };
    if space.is_null() {
        return false;
    }
    let template = Template { s, margin, x, y, flipped, space };
    let Some(pieces) = picture(Key::new(&template, radius, layer), &template, blur_layer) else { return false };
    let (across, up) = (x.places(x0, x1, margin), y.places(y0, y1, margin));
    // Past a pixel beyond its edge (and any inward spread) the shape is solid, and its caller
    // fills over it (`shadow_round`): a side's piece is drawn only that deep, and the middle not.
    let solid_in = (s * (-spread).max(0.0)).ceil() + 2.0;
    let solid = Rect::new(x0, y0, x1 - x0, y1 - y0).inset(solid_in, solid_in);
    unsafe {
        CGContextSaveGState(cg);
        CGContextConcatCTM(cg, CGAffineTransformInvert(t));
        CGContextSetInterpolationQuality(cg, INTERPOLATION_NONE);
        for (row, &(ya, yb)) in up.iter().enumerate() {
            for (col, &(xa, xb)) in across.iter().enumerate() {
                let piece = pieces.0[row * 3 + col];
                let place = Rect::new(xa, ya, xb - xa, yb - ya);
                if xb > xa && yb > ya && (row, col) != (1, 1) && !piece.is_null() {
                    draw_piece(cg, place, piece, side_outside(place, solid, row, col));
                }
            }
        }
        CGContextRestoreGState(cg);
    }
    true
}

/// What of a side's piece lies outside the solid middle of the shape; a corner's is all drawn.
fn side_outside(place: Rect, solid: Rect, row: usize, col: usize) -> Option<Rect> {
    let (x0, x1, y0, y1) = (place.x, place.max_x(), place.y, place.max_y());
    let kept = match (row, col) {
        (1, 0) => Rect::new(x0, y0, (solid.x - x0).min(place.w), place.h),
        (1, 2) => Rect::new(solid.max_x().max(x0), y0, x1 - solid.max_x().max(x0), place.h),
        (0, 1) => Rect::new(x0, y0, place.w, (solid.y - y0).min(place.h)),
        (2, 1) => Rect::new(x0, solid.max_y().max(y0), place.w, y1 - solid.max_y().max(y0)),
        _ => return None,
    };
    Some(kept)
}

/// Draws a piece over `place`, clipped to `within` when given.
fn draw_piece(cg: Ref, place: Rect, piece: Ref, within: Option<Rect>) {
    unsafe {
        if let Some(clip) = within {
            if clip.w <= 0.0 || clip.h <= 0.0 {
                return;
            }
            CGContextSaveGState(cg);
            CGContextClipToRect(cg, clip.ns());
            CGContextDrawImage(cg, place.ns(), piece);
            CGContextRestoreGState(cg);
        } else {
            CGContextDrawImage(cg, place.ns(), piece);
        }
    }
}

/// A shadow's picture along one side, in device pixels.
#[derive(Clone, Copy)]
struct Axis {
    /// Where the shape's near and far edges fall within their pixels.
    near: f64,
    far: f64,
    /// Whole pixels from the near edge's pixel to the far edge's, in the picture: `2 * cut + 1`
    /// on a side long enough to stretch, else the shape's own.
    run: f64,
    /// Pixels kept as they are past the near edge's pixel, then how many are stretched after
    /// them: one on a long side, none on a short one.
    keep: f64,
    stretch: f64,
}

impl Axis {
    /// The axis for a shape from `v0` to `v1`, with the pixels its edges fall in.
    fn new(v0: f64, v1: f64, cut: f64) -> (Axis, f64, f64) {
        let snap = |v: f64| (v * PHASES).round() / PHASES;
        let (v0, v1) = (snap(v0), snap(v1));
        let (i0, i1) = (v0.floor(), v1.floor());
        let (near, far) = (v0 - i0, v1 - i1);
        let axis = if i1 - i0 >= 2.0 * cut {
            Axis { near, far, run: 2.0 * cut + 1.0, keep: cut, stretch: 1.0 }
        } else {
            let run = i1 - i0;
            Axis { near, far, run, keep: (run / 2.0).floor(), stretch: 0.0 }
        };
        (axis, i0, i1)
    }

    /// The picture's length along this side.
    fn side(&self, margin: f64) -> f64 {
        2.0 * margin + self.run + 1.0
    }

    /// The picture's three spans along this side, from its near end.
    fn spans(&self, margin: f64) -> [(f64, f64); 3] {
        let (a, b) = (margin + self.keep, margin + self.keep + self.stretch);
        [(0.0, a), (a, b), (b, self.side(margin))]
    }

    /// Where those spans go on the canvas, for a shape whose edges fall in pixels `i0` and `i1`.
    fn places(&self, i0: f64, i1: f64, margin: f64) -> [(f64, f64); 3] {
        let far = i1 - (self.run - self.keep - self.stretch);
        [(i0 - margin, i0 + self.keep), (i0 + self.keep, far), (far, i1 + 1.0 + margin)]
    }
}

/// What a picture is made at: the scale, how far out the shadow reaches (in pixels), the
/// picture along each side, whether the canvas runs top down (`AppKit` offsets a shadow the other
/// way in a flipped canvas), and the colour space.
struct Template {
    s: f64,
    margin: f64,
    x: Axis,
    y: Axis,
    flipped: bool,
    space: Ref,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    scale: u64,
    radius: u64,
    layer: [u64; 4],
    runs: [u64; 2],
    phase: [u8; 4],
    flipped: bool,
    space: usize,
}

impl Key {
    fn new(t: &Template, radius: f64, (dy, blur, spread, alpha): Layer) -> Key {
        let sixty_fourths = |v: f64| u8::try_from(index(v * PHASES)).unwrap_or(0);
        Key {
            scale: t.s.to_bits(),
            radius: radius.to_bits(),
            layer: [dy.to_bits(), blur.to_bits(), spread.to_bits(), alpha.to_bits()],
            runs: [t.x.run.to_bits(), t.y.run.to_bits()],
            phase: [t.x.near, t.x.far, t.y.near, t.y.far].map(sixty_fourths),
            flipped: t.flipped,
            space: t.space.addr(),
        }
    }
}

/// The nine pieces of a layer's picture, bottom row first, each row left to right; an empty
/// span's are null.
struct Pieces([Ref; 9]);

impl Drop for Pieces {
    fn drop(&mut self) {
        for piece in self.0 {
            if !piece.is_null() {
                unsafe { CGImageRelease(piece) };
            }
        }
    }
}

thread_local! {
    static PICTURES: RefCell<HashMap<Key, Rc<Pieces>>> = RefCell::new(HashMap::new());
}

/// The kept picture for `key`, made now if there is none.
fn picture(key: Key, t: &Template, blur_layer: &dyn Fn(Rect)) -> Option<Rc<Pieces>> {
    if let Some(p) = PICTURES.with(|m| m.borrow().get(&key).cloned()) {
        return Some(p);
    }
    let pieces = Rc::new(make(t, blur_layer)?);
    PICTURES.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= KEPT {
            m.clear();
        }
        m.insert(key, pieces.clone());
    });
    Some(pieces)
}

/// Blurs one layer round its rectangle, `margin` pixels in from the picture's edges, and cuts
/// the picture in nine.
fn make(t: &Template, blur_layer: &dyn Fn(Rect)) -> Option<Pieces> {
    let (s, m) = (t.s, t.margin);
    let (w, h) = (t.x.side(m), t.y.side(m));
    let ctx = unsafe { CGBitmapContextCreate(std::ptr::null_mut(), index(w), index(h), 8, index(w) * 4, t.space, PREMULTIPLIED_FIRST | BYTE_ORDER_32_LITTLE) };
    if ctx.is_null() {
        return None;
    }
    // Drawn as the canvas draws, in points, flipped or not.
    let top = if t.flipped {
        unsafe {
            CGContextTranslateCTM(ctx, 0.0, h);
            CGContextScaleCTM(ctx, s, -s);
        }
        h - (m + t.y.run + t.y.far)
    } else {
        unsafe { CGContextScaleCTM(ctx, s, s) };
        m + t.y.near
    };
    let shape = Rect::new((m + t.x.near) / s, top / s, (t.x.run + t.x.far - t.x.near) / s, (t.y.run + t.y.far - t.y.near) / s);
    let ns: Option<Retained<NSGraphicsContext>> = unsafe { msg_send![objc2::class!(NSGraphicsContext), graphicsContextWithCGContext: ctx.cast::<CGContext>(), flipped: t.flipped] };
    if let Some(ns) = ns {
        let _mute = super::guides::mute();
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ns));
        blur_layer(shape);
        NSGraphicsContext::restoreGraphicsState_class();
    }
    let image = unsafe { CGBitmapContextCreateImage(ctx) };
    unsafe { CGContextRelease(ctx) };
    if image.is_null() {
        return None;
    }
    // In the picture's own pixels, whose rows run from the top down.
    let mut pieces = Pieces([std::ptr::null_mut(); 9]);
    let mut whole = true;
    for (row, &(ya, yb)) in t.y.spans(m).iter().enumerate() {
        for (col, &(xa, xb)) in t.x.spans(m).iter().enumerate() {
            if xb > xa && yb > ya {
                let rect = NSRect::new(NSPoint::new(xa, h - yb), NSSize::new(xb - xa, yb - ya));
                let piece = unsafe { CGImageCreateWithImageInRect(image, rect) };
                whole &= !piece.is_null();
                pieces.0[row * 3 + col] = piece;
            }
        }
    }
    unsafe { CGImageRelease(image) };
    whole.then_some(pieces)
}

/// The context being drawn into, and whether it is flipped.
fn current() -> Option<(Ref, bool)> {
    let ctx = NSGraphicsContext::currentContext()?;
    // SAFETY: `-[NSGraphicsContext CGContext]` returns the context it draws into.
    let cg: *mut CGContext = unsafe { msg_send![&*ctx, CGContext] };
    (!cg.is_null()).then_some((cg.cast::<c_void>(), ctx.isFlipped()))
}

type Ref = *mut c_void;

const PREMULTIPLIED_FIRST: u32 = 2;
const BYTE_ORDER_32_LITTLE: u32 = 2 << 12;
const INTERPOLATION_NONE: i32 = 1;

/// Core Graphics' context, opaque, typed only so the Objective-C runtime accepts it.
#[repr(C)]
struct CGContext {
    _private: [u8; 0],
}

unsafe impl objc2::encode::RefEncode for CGContext {
    const ENCODING_REF: objc2::encode::Encoding = objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("CGContext", &[]));
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGBitmapContextGetColorSpace(ctx: Ref) -> Ref;
    fn CGBitmapContextCreate(data: *mut c_void, w: usize, h: usize, bits: usize, row: usize, space: Ref, info: u32) -> Ref;
    fn CGBitmapContextCreateImage(ctx: Ref) -> Ref;
    fn CGContextRelease(ctx: Ref);
    fn CGContextTranslateCTM(ctx: Ref, x: f64, y: f64);
    fn CGContextScaleCTM(ctx: Ref, x: f64, y: f64);
    fn CGContextGetCTM(ctx: Ref) -> Affine;
    fn CGContextConcatCTM(ctx: Ref, t: Affine);
    fn CGAffineTransformInvert(t: Affine) -> Affine;
    fn CGRectApplyAffineTransform(r: NSRect, t: Affine) -> NSRect;
    fn CGContextSaveGState(ctx: Ref);
    fn CGContextRestoreGState(ctx: Ref);
    fn CGContextSetInterpolationQuality(ctx: Ref, q: i32);
    fn CGContextDrawImage(ctx: Ref, r: NSRect, image: Ref);
    fn CGContextClipToRect(ctx: Ref, r: NSRect);
    fn CGImageCreateWithImageInRect(image: Ref, r: NSRect) -> Ref;
    fn CGImageRelease(image: Ref);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::paint::{shadow_layer, Painter};
    use crate::ui::theme::{depth, Color};

    /// The pixels of `draw` on a canvas made as the page's is: a bitmap context drawn into
    /// through `AppKit`, flipped or not, in points at `scale`, over an opaque ground.
    fn pixels(scale: f64, flipped: bool, draw: impl FnOnce(&Painter)) -> Vec<u8> {
        let (w, h) = (index(400.0 * scale), index(300.0 * scale));
        let mut data = vec![0_u8; w * h * 4];
        unsafe {
            let space = CGColorSpaceCreateDeviceRGB();
            let ctx = CGBitmapContextCreate(data.as_mut_ptr().cast(), w, h, 8, w * 4, space, PREMULTIPLIED_FIRST | BYTE_ORDER_32_LITTLE);
            if flipped {
                CGContextTranslateCTM(ctx, 0.0, 300.0 * scale);
                CGContextScaleCTM(ctx, scale, -scale);
            } else {
                CGContextScaleCTM(ctx, scale, scale);
            }
            let ns: Option<Retained<NSGraphicsContext>> = msg_send![objc2::class!(NSGraphicsContext), graphicsContextWithCGContext: ctx.cast::<CGContext>(), flipped: flipped];
            if let Some(ns) = ns {
                NSGraphicsContext::saveGraphicsState_class();
                NSGraphicsContext::setCurrentContext(Some(&ns));
                let p = Painter::new(false);
                p.fill_rect(Rect::new(0.0, 0.0, 400.0, 300.0), Color::rgba(0.95, 0.95, 0.95, 1.0));
                draw(&p);
                NSGraphicsContext::restoreGraphicsState_class();
            }
            CGContextRelease(ctx);
        }
        data
    }

    /// Cards as pages draw them, a shadow and then the card over it: from kept pictures, every
    /// pixel within two levels of Core Graphics blurring each shadow itself. Only the card's soft
    /// corner edge is ever apart, by a level for each layer or two, from blending in another order.
    #[test]
    fn kept_shadows_match_blurred_ones() {
        let cards = [
            (Rect::new(40.0, 40.0, 300.0, 200.0), 12.0),
            (Rect::new(30.5, 20.25, 250.75, 180.5), 12.0),
            (Rect::new(60.25, 50.75, 280.5, 160.0), 0.0),
            // A card's head row, and a narrow column: long one way only.
            (Rect::new(40.0, 60.0, 320.0, 36.5), 0.0),
            (Rect::new(150.25, 20.0, 40.0, 250.0), 8.0),
        ];
        let layers: Vec<Layer> = depth::CARD_SHADOW.iter().chain(&depth::HEAD_SHADOW).chain(&depth::LIGHT_SHADOW).copied().collect();
        let card = Color::rgba(0.2, 0.2, 0.2, 1.0);
        let canvases = [(1.0, true), (1.0, false), (2.0, true), (2.0, false)];
        for ((scale, flipped), (r, radius)) in canvases.into_iter().flat_map(|c| cards.map(|card| (c, card))) {
            let kept = pixels(scale, flipped, |p| {
                p.shadow_round(r, radius, &layers);
                p.fill_round(r, radius, card);
            });
            let blurred = pixels(scale, flipped, |p| {
                for layer in &layers {
                    shadow_layer(r, radius, *layer);
                }
                p.fill_round(r, radius, card);
            });
            let worst = kept.iter().zip(&blurred).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
            assert!(worst <= 2, "a pixel differs by {worst} at {scale}x, flipped {flipped}, for {r:?}");
        }
    }

    /// The pictures are used at all: a card's shadow is drawn from one.
    #[test]
    fn a_card_shadow_is_kept() {
        PICTURES.with(|m| m.borrow_mut().clear());
        pixels(2.0, true, |p| p.shadow_round(Rect::new(40.0, 40.0, 300.0, 200.0), 12.0, &depth::CARD_SHADOW));
        assert_eq!(PICTURES.with(|m| m.borrow().len()), depth::CARD_SHADOW.len());
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGColorSpaceCreateDeviceRGB() -> Ref;
    }
}

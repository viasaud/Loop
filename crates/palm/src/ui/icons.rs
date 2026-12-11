//! Icons: Hugeicons drawn from their SVGs, standing in for the SF Symbols the code names; a name
//! without one falls back to the SF Symbol. Every icon is a template, tinted when drawn, at
//! Geist's icon size and stroke (`theme::icon`): Geist's own set is not published under a licence
//! an open-source app can ship.

use super::geom::{Point, Rect};
use super::num::{to_px, whole};
use super::paint::{bitmap, Painter};
use super::theme::{icon, palette, Color};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSCompositingOperation, NSImage, NSImageInterpolation, NSImageSymbolConfiguration, NSRectFillUsingOperation, NSWorkspace};
use objc2_foundation::{NSData, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::collections::HashMap;

/// What an image in the cache is of, at the size it is drawn.
#[derive(PartialEq, Eq, Hash)]
enum Key {
    Template(String, u64),
    Tinted(String, u64, u32),
    Bundle(String, u64),
    Placeholder(u64),
}

thread_local! {
    static CACHE: RefCell<HashMap<Key, Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
}

fn cached(key: Key, make: impl FnOnce() -> Option<Retained<NSImage>>) -> Option<Retained<NSImage>> {
    if let Some(found) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return found;
    }
    let image = make();
    CACHE.with(|c| c.borrow_mut().insert(key, image.clone()));
    image
}

/// The icon in a box `side` points across, as a template image.
pub fn template(name: &str, side: f64) -> Option<Retained<NSImage>> {
    cached(Key::Template(name.to_string(), side.to_bits()), || hugeicon(name, side).or_else(|| system_symbol(name, side)))
}

fn hugeicon(name: &str, side: f64) -> Option<Retained<NSImage>> {
    let svg = palm_core::hugeicons::svg(name, icon::STROKE * 24.0 / icon::SIZE)?;
    let data = NSData::with_bytes(svg.as_bytes());
    let image = NSImage::initWithData(NSImage::alloc(), &data)?;
    image.setSize(NSSize::new(side, side));
    image.setTemplate(true);
    Some(image)
}

fn system_symbol(name: &str, side: f64) -> Option<Retained<NSImage>> {
    let base = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)?;
    // A symbol's point size is about five sixths of the box it fills.
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(side / 1.2, unsafe { objc2_app_kit::NSFontWeightRegular });
    let image = base.imageWithSymbolConfiguration(&config)?;
    image.setTemplate(true);
    Some(image)
}

/// The icon in one colour.
pub fn tinted(name: &str, side: f64, color: Color) -> Option<Retained<NSImage>> {
    let packed = color.components().iter().fold(0_u32, |acc, v| acc << 8 | u32::try_from(whole(v * 255.0)).unwrap_or(0));
    cached(Key::Tinted(name.to_string(), side.to_bits(), packed), || template(name, side).map(|glyph| {
        let extent = glyph.size();
        let out = NSImage::initWithSize(NSImage::alloc(), extent);
        #[allow(deprecated, reason = "lockFocus is the one way to tint an image in place")]
        {
            out.lockFocus();
            glyph.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), extent));
            color.ns().set();
            NSRectFillUsingOperation(NSRect::new(NSPoint::new(0.0, 0.0), extent), NSCompositingOperation::SourceAtop);
            out.unlockFocus();
        }
        out
    }))
}

/// The bundle's own icon, or None when it has none and Finder would show a blank placeholder.
pub fn bundle(path: &str, points: f64) -> Option<Retained<NSImage>> {
    cached(Key::Bundle(path.to_string(), points.to_bits()), || {
        let info = palm_core::cf::read_plist_dict(&format!("{path}/Contents/Info.plist"));
        let has = info.is_some_and(|i| i.contains_key("CFBundleIconFile") || i.contains_key("CFBundleIconName") || i.contains_key("CFBundleIcons"));
        // The workspace's icon, which is what Finder shows (an asset catalog's, a custom one), kept
        // as one bitmap at the size it is drawn rather than every size it holds, up to 1024 pixels.
        // Asked of the bundle itself, not a link to it (Safari's /Applications entry is one),
        // which Finder would badge with an alias arrow.
        has.then(|| {
            let real = std::fs::canonicalize(path).map_or_else(|_| path.to_string(), |p| p.to_string_lossy().into_owned());
            let full = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&real));
            small(&full, points).unwrap_or(full)
        })
    })
}

/// An icon as one bitmap of `points` at Retina resolution: the rendition the icon itself would
/// pick at that size, which for a small size is often simpler artwork than the large one.
fn small(full: &NSImage, points: f64) -> Option<Retained<NSImage>> {
    use objc2_app_kit::NSAffineTransformNSAppKitAdditions;
    let pixels = to_px((points * 2.0).round().max(1.0));
    let rep = bitmap(pixels, pixels, None, |ctx| {
        ctx.setImageInterpolation(NSImageInterpolation::High);
        // Drawn as a Retina screen would: points scaled to pixels, so the icon picks its 2x rendition.
        let transform = objc2_foundation::NSAffineTransform::transform();
        transform.scaleBy(2.0);
        transform.concat();
        let r = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(points, points));
        full.drawInRect_fromRect_operation_fraction(r, NSRect::ZERO, NSCompositingOperation::Copy, 1.0);
    })?;
    rep.setSize(NSSize::new(points, points));
    let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(points, points));
    image.addRepresentation(&rep);
    Some(image)
}

/// The quiet glyph standing in for an app's icon, as one bitmap `points` across at Retina
/// resolution: a tile as big as the one inside a bundle's icon (824 of its 1,024 points, rounded
/// as the tile is) with the glyph as tall as the meters beside it, and the same clear margin
/// around it, so it lines up with real icons as one of them would.
pub fn placeholder(points: f64) -> Option<Retained<NSImage>> {
    cached(Key::Placeholder(points.to_bits()), || {
        let size = NSSize::new(points, points);
        let pixels = to_px((points * 2.0).round().max(1.0));
        bitmap(pixels, pixels, Some(size), |_| {
            let p = Painter::new(false);
            let s = (points * 0.8).round();
            let r = Rect::new((points - s) / 2.0, (points - s) / 2.0, s, s);
            let radius = (s * 0.225).round();
            p.fill_round(r, radius, palette::GRAY_2);
            p.stroke_round(r, radius, palette::GRAY_5, 1.0);
            p.symbol("gearshape.fill", points / 2.0, palette::GRAY_9, Point::new(r.mid_x(), r.mid_y()));
        })
        .map(|rep| {
            let image = NSImage::initWithSize(NSImage::alloc(), size);
            image.addRepresentation(&rep);
            image
        })
    })
}

impl Painter {
    /// Draws an icon in a box `side` points across (`icon::SIZE`, or `icon::SMALL`) centred on a
    /// point.
    pub fn symbol(&self, name: &str, side: f64, color: Color, center: Point) {
        if self.dry {
            return;
        }
        if let Some(image) = tinted(name, side, color) {
            let s = image.size();
            let r = Rect::new((center.x - s.width / 2.0).round(), (center.y - s.height / 2.0).round(), s.width, s.height);
            self.image(&image, r, 1.0);
        }
    }
}

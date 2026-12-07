//! Icons: Hugeicons drawn from their SVGs, standing in for the SF Symbols the code names; a name
//! without one falls back to the SF Symbol. Every icon is a template, tinted when drawn, at
//! Geist's icon size and stroke (`theme::icon`): Geist's own set is not published under a licence
//! an open-source app can ship.

use super::geom::{Point, Rect};
use super::num::whole;
use super::paint::Painter;
use super::theme::{icon, Color};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSCompositingOperation, NSImage, NSImageSymbolConfiguration, NSRectFillUsingOperation};
use objc2_foundation::{NSData, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static TEMPLATES: RefCell<HashMap<(String, u64), Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
    static TINTED: RefCell<HashMap<(String, u64, u32), Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
}

/// The icon in a box `side` points across, as a template image.
pub fn template(name: &str, side: f64) -> Option<Retained<NSImage>> {
    let key = (name.to_string(), side.to_bits());
    if let Some(found) = TEMPLATES.with(|t| t.borrow().get(&key).cloned()) {
        return found;
    }
    let image = hugeicon(name, side).or_else(|| system_symbol(name, side));
    TEMPLATES.with(|t| t.borrow_mut().insert(key, image.clone()));
    image
}

fn hugeicon(name: &str, side: f64) -> Option<Retained<NSImage>> {
    let svg = velm_core::hugeicons::svg(name, icon::STROKE * 24.0 / icon::SIZE)?;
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
    let key = (name.to_string(), side.to_bits(), packed);
    if let Some(found) = TINTED.with(|t| t.borrow().get(&key).cloned()) {
        return found;
    }
    let made = template(name, side).map(|glyph| {
        let extent = glyph.size();
        let out = NSImage::initWithSize(NSImage::alloc(), extent);
        #[allow(deprecated, reason = "lockFocus is the one way to tint an image in place")]
        {
            out.lockFocus();
            glyph.drawInRect(NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), extent));
            color.ns().set();
            NSRectFillUsingOperation(NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), extent), NSCompositingOperation::SourceAtop);
            out.unlockFocus();
        }
        out
    });
    TINTED.with(|t| t.borrow_mut().insert(key, made.clone()));
    made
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

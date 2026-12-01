//! Icons: Hugeicons drawn from their SVGs, standing in for the SF Symbols the code names; a name
//! without one falls back to the SF Symbol. Every icon is a template, tinted when drawn.

use super::geom::{Point, Rect};
use super::paint::Painter;
use super::theme::{Color, Weight};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSCompositingOperation, NSImage, NSImageSymbolConfiguration, NSRectFillUsingOperation};
use objc2_foundation::{NSData, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static TEMPLATES: RefCell<HashMap<(String, u64, Weight), Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
    static TINTED: RefCell<HashMap<(String, u64, Weight, u32), Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
}

fn stroke_for(weight: Weight) -> f64 {
    match weight {
        Weight::Semibold | Weight::Bold => 2.0,
        Weight::Medium => 1.75,
        Weight::Regular => 1.5,
        Weight::Light => 1.25,
    }
}

/// The icon at the size an SF Symbol of this point size would be, as a template image.
pub fn template(name: &str, size: f64, weight: Weight) -> Option<Retained<NSImage>> {
    let key = (name.to_string(), size.to_bits(), weight);
    if let Some(found) = TEMPLATES.with(|t| t.borrow().get(&key).cloned()) {
        return found;
    }
    let image = hugeicon(name, size, weight).or_else(|| system_symbol(name, size, weight));
    TEMPLATES.with(|t| t.borrow_mut().insert(key, image.clone()));
    image
}

fn hugeicon(name: &str, size: f64, weight: Weight) -> Option<Retained<NSImage>> {
    let svg = velm_core::hugeicons::svg(name, stroke_for(weight))?;
    let data = NSData::with_bytes(svg.as_bytes());
    let image = NSImage::initWithData(NSImage::alloc(), &data)?;
    // The drawing fills about five sixths of its grid; this makes the ink as big as the symbol's.
    let side = (size * 1.2).round();
    image.setSize(NSSize::new(side, side));
    image.setTemplate(true);
    Some(image)
}

fn system_symbol(name: &str, size: f64, weight: Weight) -> Option<Retained<NSImage>> {
    let base = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)?;
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(size, super::font::system_weight(weight));
    let image = base.imageWithSymbolConfiguration(&config)?;
    image.setTemplate(true);
    Some(image)
}

/// The icon in one colour.
pub fn tinted(name: &str, size: f64, weight: Weight, color: Color) -> Option<Retained<NSImage>> {
    let packed = ((color.r * 255.0) as u32) << 24 | ((color.g * 255.0) as u32) << 16 | ((color.b * 255.0) as u32) << 8 | (color.a * 255.0) as u32;
    let key = (name.to_string(), size.to_bits(), weight, packed);
    if let Some(found) = TINTED.with(|t| t.borrow().get(&key).cloned()) {
        return found;
    }
    let made = template(name, size, weight).map(|t| {
        let s = t.size();
        let out = NSImage::initWithSize(NSImage::alloc(), s);
        #[allow(deprecated)]
        {
            out.lockFocus();
            t.drawInRect(NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), s));
            color.ns().set();
            NSRectFillUsingOperation(NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), s), NSCompositingOperation::SourceAtop);
            out.unlockFocus();
        }
        out
    });
    TINTED.with(|t| t.borrow_mut().insert(key, made.clone()));
    made
}

impl Painter {
    /// Draws an icon centred on a point.
    pub fn symbol(&self, name: &str, size: f64, weight: Weight, color: Color, center: Point) {
        if self.dry {
            return;
        }
        if let Some(image) = tinted(name, size, weight, color) {
            let s = image.size();
            let r = Rect::new((center.x - s.width / 2.0).round(), (center.y - s.height / 2.0).round(), s.width, s.height);
            self.image(&image, r, 1.0);
        }
    }
}

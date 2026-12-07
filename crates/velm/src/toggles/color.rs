//! Pick Color: the system's own eyedropper loupe, then the colour under it goes to the clipboard
//! as a hex value. Escape in the loupe picks nothing and does nothing. It needs no permission.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSColorSampler, NSColorSpace};
use std::cell::RefCell;

thread_local! {
    /// The sampler while its loupe is up: it must outlive the pick, and a second pick waits.
    static SAMPLER: RefCell<Option<Retained<NSColorSampler>>> = const { RefCell::new(None) };
}

/// Shows the loupe. Main thread.
pub fn pick() {
    if SAMPLER.with(|s| s.borrow().is_some()) {
        return;
    }
    let sampler = NSColorSampler::new();
    let done = RcBlock::new(|color: *mut NSColor| {
        SAMPLER.with(|s| s.borrow_mut().take());
        // SAFETY: the sampler hands over a live colour, or null when the pick was cancelled.
        if let Some(color) = unsafe { color.as_ref() }
            && let Some(hex) = hex(color)
        {
            super::copy_and_chime(&hex);
        }
    });
    SAMPLER.with(|s| *s.borrow_mut() = Some(sampler.clone()));
    // SAFETY: the block is copied by the sampler, which calls it once on the main thread.
    unsafe { sampler.showSamplerWithSelectionHandler(&done) };
}

/// `#RRGGBB` for a colour, in sRGB.
fn hex(color: &NSColor) -> Option<String> {
    let c = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(format!("#{:02X}{:02X}{:02X}", byte(c.redComponent()), byte(c.greenComponent()), byte(c.blueComponent())))
}

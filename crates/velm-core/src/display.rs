//! A display's panel as CoreGraphics knows it: its native resolution, the fastest it can
//! refresh, its physical size, and the mode it is in now.

use crate::cf::{self, CFTypeRef};
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGDisplayShowDuplicateLowResolutionModes: CFTypeRef;
    fn CGDisplayScreenSize(display: u32) -> CGSize;
    fn CGDisplayIsBuiltin(display: u32) -> u32;
    fn CGDisplayCopyAllDisplayModes(display: u32, options: CFTypeRef) -> CFTypeRef;
    fn CGDisplayCopyDisplayMode(display: u32) -> CFTypeRef;
    fn CGDisplayModeGetWidth(mode: CFTypeRef) -> usize;
    fn CGDisplayModeGetHeight(mode: CFTypeRef) -> usize;
    fn CGDisplayModeGetPixelWidth(mode: CFTypeRef) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: CFTypeRef) -> usize;
    fn CGDisplayModeGetRefreshRate(mode: CFTypeRef) -> f64;
    fn CGDisplayModeGetIOFlags(mode: CFTypeRef) -> u32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: CFTypeRef;
}

/// IOKit's kDisplayModeNativeFlag: the panel's own resolution.
const NATIVE: u32 = 0x0200_0000;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Panel {
    pub builtin: bool,
    /// Pixels the panel has.
    pub native: (usize, usize),
    /// The fastest refresh any of its modes offers, in hertz; 0 when none says.
    pub max_hz: f64,
    /// Width and height in millimetres, from its EDID; 0 when unknown.
    pub size_mm: (f64, f64),
    /// The mode now: points across and down, and its refresh.
    pub looks_like: (usize, usize),
    pub hz: f64,
}

impl Panel {
    /// The diagonal in inches, when the size is known.
    pub fn inches(&self) -> Option<f64> {
        let (w, h) = self.size_mm;
        (w > 0.0 && h > 0.0).then(|| (w * w + h * h).sqrt() / 25.4)
    }
}

pub fn panel(display: u32) -> Option<Panel> {
    unsafe {
        let options = cf::Owned::new(cf::CFDictionaryCreateMutable(cf::kCFAllocatorDefault, 0, &cf::kCFTypeDictionaryKeyCallBacks as *const c_void, &cf::kCFTypeDictionaryValueCallBacks as *const c_void) as CFTypeRef)?;
        cf::CFDictionarySetValue(options.0 as cf::CFMutableDictionaryRef, kCGDisplayShowDuplicateLowResolutionModes, kCFBooleanTrue);
        let modes = cf::Owned::new(CGDisplayCopyAllDisplayModes(display, options.0))?;
        let current = cf::Owned::new(CGDisplayCopyDisplayMode(display))?;
        let mut native: Option<(usize, usize)> = None;
        let mut largest = (0usize, 0usize);
        let mut max_hz: f64 = 0.0;
        for i in 0..cf::CFArrayGetCount(modes.0) {
            let mode = cf::CFArrayGetValueAtIndex(modes.0, i);
            let pixels = (CGDisplayModeGetPixelWidth(mode), CGDisplayModeGetPixelHeight(mode));
            if CGDisplayModeGetIOFlags(mode) & NATIVE != 0 && native.is_none_or(|n| pixels.0 * pixels.1 > n.0 * n.1) {
                native = Some(pixels);
            }
            if pixels.0 * pixels.1 > largest.0 * largest.1 {
                largest = pixels;
            }
            max_hz = max_hz.max(CGDisplayModeGetRefreshRate(mode));
        }
        let size = CGDisplayScreenSize(display);
        Some(Panel {
            builtin: CGDisplayIsBuiltin(display) != 0,
            native: native.unwrap_or(largest),
            max_hz,
            size_mm: (size.width, size.height),
            looks_like: (CGDisplayModeGetWidth(current.0), CGDisplayModeGetHeight(current.0)),
            hz: CGDisplayModeGetRefreshRate(current.0),
        })
    }
}

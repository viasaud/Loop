//! The system appearance, light or dark, read and set through SkyLight, the framework behind
//! System Settings' own Appearance choice. Without its calls the state still reads from the
//! user defaults and the toggle does nothing.

use crate::sys::private_symbol;
use objc2_foundation::{ns_string, NSUserDefaults};
use std::sync::OnceLock;

const SKYLIGHT: &std::ffi::CStr = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";

/// `bool SLSGetAppearanceThemeLegacy(void)`: true while the appearance is dark.
type Get = unsafe extern "C" fn() -> bool;
/// `void SLSSetAppearanceThemeLegacy(bool dark)`.
type Set = unsafe extern "C" fn(bool);

fn get() -> Option<Get> {
    static GET: OnceLock<Option<usize>> = OnceLock::new();
    let at = (*GET.get_or_init(|| private_symbol(SKYLIGHT, c"SLSGetAppearanceThemeLegacy").map(|p| p.as_ptr() as usize)))?;
    // SAFETY: the symbol is SkyLight's `bool SLSGetAppearanceThemeLegacy(void)`, which `Get` declares.
    Some(unsafe { std::mem::transmute::<usize, Get>(at) })
}

fn setter() -> Option<Set> {
    static SET: OnceLock<Option<usize>> = OnceLock::new();
    let at = (*SET.get_or_init(|| private_symbol(SKYLIGHT, c"SLSSetAppearanceThemeLegacy").map(|p| p.as_ptr() as usize)))?;
    // SAFETY: the symbol is SkyLight's `void SLSSetAppearanceThemeLegacy(bool)`, which `Set` declares.
    Some(unsafe { std::mem::transmute::<usize, Set>(at) })
}

/// Whether the Mac is in dark appearance now.
pub fn is_dark() -> bool {
    if let Some(get) = get() {
        // SAFETY: takes no arguments and only reads the appearance.
        return unsafe { get() };
    }
    NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleInterfaceStyle")).is_some_and(|s| s.to_string() == "Dark")
}

/// Switches to dark or light appearance. Main thread.
pub fn set(dark: bool) {
    match setter() {
        // SAFETY: takes the one flag the type declares.
        Some(set) => unsafe { set(dark) },
        None => eprintln!("velm: this macOS has no SLSSetAppearanceThemeLegacy; Dark Mode did nothing"),
    }
}

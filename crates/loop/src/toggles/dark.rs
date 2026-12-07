//! The system appearance, light or dark, read and set through `SkyLight`, the framework behind
//! System Settings' own Appearance choice. Without its calls the state still reads from the
//! user defaults and the toggle does nothing.

use crate::sys::private_fn;
use objc2_foundation::{ns_string, NSUserDefaults};

const SKYLIGHT: &std::ffi::CStr = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";

/// Whether the Mac is in dark appearance now.
pub fn is_dark() -> bool {
    // SAFETY: `bool SLSGetAppearanceThemeLegacy(void)`: true while the appearance is dark.
    match unsafe { private_fn::<unsafe extern "C" fn() -> bool>(SKYLIGHT, c"SLSGetAppearanceThemeLegacy") } {
        // SAFETY: takes no arguments and only reads the appearance.
        Some(get) => unsafe { get() },
        None => NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleInterfaceStyle")).is_some_and(|s| s.to_string() == "Dark"),
    }
}

/// Switches to dark or light appearance. Main thread.
pub fn set(dark: bool) {
    // SAFETY: `void SLSSetAppearanceThemeLegacy(bool dark)`.
    match unsafe { private_fn::<unsafe extern "C" fn(bool)>(SKYLIGHT, c"SLSSetAppearanceThemeLegacy") } {
        // SAFETY: takes the one flag the type declares.
        Some(set) => unsafe { set(dark) },
        None => eprintln!("loop: this macOS has no SLSSetAppearanceThemeLegacy; Dark Mode did nothing"),
    }
}

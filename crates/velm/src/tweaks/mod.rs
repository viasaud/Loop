//! Tweaks: small changes to how the Mac behaves, each its own module, switched on from the
//! Tweaks page. `apply` brings them in line with the settings; the ones that watch input share
//! one event tap (`tap`), which needs the Accessibility permission.

pub(crate) mod ax;
pub(crate) mod cg;
mod disk_image;
mod dock_click;
mod finder_columns;
mod finder_keys;
mod focus;
mod keymap;
mod middle_click;
mod paste_plain;
mod settings;
mod super_key;
pub mod tap;
mod url_cleaner;
mod volume;

pub use settings::{SuperModifiers, SuperSource, SuperTap, Tweaks, FOCUS_DELAYS, VOLUME_MIN, VOLUME_STEP};

use crate::sys::CFRelease;
use std::cell::Cell;
use std::ffi::c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    static kAXTrustedCheckOptionPrompt: *const c_void;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    fn CFDictionaryCreate(allocator: *const c_void, keys: *const *const c_void, values: *const *const c_void, count: isize, key_callbacks: *const u8, value_callbacks: *const u8) -> *const c_void;
}

/// Whether macOS lets Velm watch and change input (System Settings, Privacy, Accessibility).
pub fn trusted() -> bool {
    // SAFETY: takes no arguments and only reads the permission.
    unsafe { AXIsProcessTrusted() }
}

/// Asks macOS to show its own prompt for the Accessibility permission. It needs no password.
pub fn request_trust() {
    // SAFETY: the dictionary is made from CoreFoundation's own constants and released after the
    // call; the key and value are immortal constants, so it keeps nothing it must free.
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let values = [kCFBooleanTrue];
        let options = CFDictionaryCreate(std::ptr::null(), keys.as_ptr(), values.as_ptr(), 1, &raw const kCFTypeDictionaryKeyCallBacks, &raw const kCFTypeDictionaryValueCallBacks);
        AXIsProcessTrustedWithOptions(options);
        if !options.is_null() {
            CFRelease(options);
        }
    }
}

/// Opens System Settings at the Accessibility list.
pub fn open_accessibility_settings() {
    crate::app::open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility");
}

thread_local! {
    /// Whether a tweak needing Accessibility was on at the last `apply`; unknown before the first.
    static NEEDED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Brings every tweak in line with `t`. Cheap and safe to call again and again; main thread only.
pub fn apply(t: &Tweaks) {
    let trusted = trusted();
    let needed = t.needs_accessibility();
    // macOS's prompt is shown when a tweak is switched on, never just because Velm launched.
    if NEEDED.with(|n| n.replace(Some(needed))) == Some(false) && needed && !trusted {
        request_trust();
    }
    sync(t, trusted);
    finder_columns::set(t);
}

/// Ends every tweak, as Velm quits.
pub fn shutdown() {
    sync(&Tweaks::OFF, false);
    // A remap that couldn't be removed must still stop acting on keys.
    super_key::deactivate();
}

/// A tweak that watches input through the shared tap.
struct Watcher {
    /// Whether `t` asks for it.
    enabled: fn(&Tweaks) -> bool,
    /// The event types it needs the tap to deliver.
    mask: u64,
    /// Called on the tap's thread for every event: false swallows it.
    on_event: fn(u32, *mut c_void) -> bool,
    /// Presses and releases may have gone by unseen: it forgets any key or button held.
    interrupted: fn(),
    set: fn(&Tweaks, bool),
}

/// In the order the tap offers each event.
const WATCHERS: [Watcher; 5] = [
    Watcher { enabled: |t| t.super_key, mask: super_key::MASK, on_event: super_key::on_event, interrupted: super_key::interrupted, set: |_, _| {} },
    Watcher { enabled: |t| t.middle_click, mask: middle_click::MASK, on_event: middle_click::on_event, interrupted: middle_click::interrupted, set: middle_click::set },
    Watcher { enabled: |t| t.dock_minimize, mask: dock_click::MASK, on_event: dock_click::on_event, interrupted: || {}, set: dock_click::set },
    Watcher { enabled: |t| t.focus_follows_mouse, mask: focus::MASK, on_event: focus::on_event, interrupted: || {}, set: focus::set },
    Watcher { enabled: |t| t.finder_delete_trashes || t.finder_return_opens, mask: finder_keys::MASK, on_event: finder_keys::on_event, interrupted: finder_keys::interrupted, set: finder_keys::set },
];

fn sync(t: &Tweaks, trusted: bool) {
    for w in &WATCHERS {
        (w.set)(t, trusted);
    }
    paste_plain::set(t, trusted);
    url_cleaner::set(t);
    disk_image::set(t);
    volume::set(t);
    let mut mask = 0;
    if trusted {
        let always = [(crate::toggles::cleaning::is_on(), crate::toggles::cleaning::MASK), (crate::toggles::cat::is_on(), crate::toggles::cat::MASK)];
        mask = always.into_iter().chain(WATCHERS.iter().map(|w| ((w.enabled)(t), w.mask))).filter(|(on, _)| *on).fold(0, |all, (_, bit)| all | bit);
    }
    // The super key's remap goes in only once the tap that watches it is running, so a failed
    // tap never leaves the key typing F18 into apps. (Its `set` is not in the table for this.)
    let tapped = tap::configure(mask);
    super_key::set(t, trusted && tapped);
}

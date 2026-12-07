//! Night Shift and True Tone, through `CoreBrightness`'s clients, the framework System Settings'
//! Displays pane uses. They are private: a Mac without a client (or, for True Tone, without the
//! hardware) gets `None` from `available` and the toggle is left out of the page and the menu.
//!
//! The clients' methods are called with `objc_msgSend` directly, typed as their headers declare
//! them: a method whose declared types differ from what objc2 would check can't trip its
//! debug-build verification.

use crate::sys::private_symbol;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{msg_send, sel};
use std::cell::OnceCell;
use std::ffi::CStr;

const LIBRARY: &CStr = c"/System/Library/PrivateFrameworks/CoreBrightness.framework/CoreBrightness";

/// `CBBlueLightStatus`: what `getBlueLightStatus:` fills in. Only `enabled` is read, but the
/// whole 40 bytes must be there for the client to write into.
#[repr(C)]
#[derive(Default)]
struct BlueLightStatus {
    active: i8,
    enabled: i8,
    sun_schedule_permitted: i8,
    mode: i32,
    /// From and to, each an hour and a minute.
    schedule: [i32; 4],
    disable_flags: u64,
    available: i8,
}

type GetStatus = unsafe extern "C" fn(*const AnyObject, Sel, *mut BlueLightStatus) -> u8;
type GetFlag = unsafe extern "C" fn(*const AnyObject, Sel) -> u8;
type SetFlag = unsafe extern "C" fn(*const AnyObject, Sel, bool);

thread_local! {
    static NIGHT_SHIFT: OnceCell<Option<Retained<AnyObject>>> = const { OnceCell::new() };
    static TRUE_TONE: OnceCell<Option<Retained<AnyObject>>> = const { OnceCell::new() };
}

/// One client of `class`, made the first time and kept (they are asked on every draw).
fn client(cell: &'static std::thread::LocalKey<OnceCell<Option<Retained<AnyObject>>>>, class: &'static CStr) -> Option<Retained<AnyObject>> {
    cell.with(|c| {
        c.get_or_init(|| {
            // The class's own symbol loads the library, and says whether this Mac has the class.
            let mut symbol = b"OBJC_CLASS_$_".to_vec();
            symbol.extend_from_slice(class.to_bytes());
            symbol.push(0);
            private_symbol(LIBRARY, CStr::from_bytes_with_nul(&symbol).ok()?)?;
            let class = AnyClass::get(class)?;
            // SAFETY: `new` on an NSObject subclass returns an owned, initialised object.
            unsafe { msg_send![class, new] }
        })
        .clone()
    })
}

fn flag(client: &AnyObject, selector: Sel) -> bool {
    // SAFETY: the selector is a no-argument method returning BOOL, which `GetFlag` declares.
    unsafe { std::mem::transmute::<unsafe extern "C-unwind" fn(), GetFlag>(objc2::ffi::objc_msgSend)(client, selector) != 0 }
}

fn set_flag(client: &AnyObject, selector: Sel, on: bool) {
    // SAFETY: the selector takes one BOOL, which `SetFlag` declares; what it returns is ignored.
    unsafe { std::mem::transmute::<unsafe extern "C-unwind" fn(), SetFlag>(objc2::ffi::objc_msgSend)(client, selector, on) };
}

pub mod night_shift {
    use super::{sel, set_flag, AnyObject, BlueLightStatus, GetStatus, Retained, NIGHT_SHIFT};

    fn client() -> Option<Retained<AnyObject>> {
        super::client(&NIGHT_SHIFT, c"CBBlueLightClient")
    }

    pub fn available() -> bool {
        client().is_some()
    }

    pub fn is_on() -> bool {
        let Some(client) = client() else { return false };
        let mut status = BlueLightStatus::default();
        // SAFETY: `getBlueLightStatus:` takes a pointer to a `CBBlueLightStatus`, which
        // `BlueLightStatus` matches in layout, and returns BOOL.
        let ok = unsafe { std::mem::transmute::<unsafe extern "C-unwind" fn(), GetStatus>(objc2::ffi::objc_msgSend)(&raw const *client, sel!(getBlueLightStatus:), &raw mut status) != 0 };
        ok && status.enabled != 0
    }

    pub fn set(on: bool) {
        if let Some(client) = client() {
            set_flag(&client, sel!(setEnabled:), on);
        }
    }
}

pub mod true_tone {
    use super::{flag, set_flag, sel, AnyObject, Retained, TRUE_TONE};

    fn client() -> Option<Retained<AnyObject>> {
        super::client(&TRUE_TONE, c"CBTrueToneClient").filter(|c| flag(c, sel!(supported)))
    }

    /// Whether this Mac's display has True Tone.
    pub fn available() -> bool {
        client().is_some()
    }

    pub fn is_on() -> bool {
        client().is_some_and(|c| flag(&c, sel!(enabled)))
    }

    pub fn set(on: bool) {
        if let Some(client) = client() {
            set_flag(&client, sel!(setEnabled:), on);
        }
    }
}

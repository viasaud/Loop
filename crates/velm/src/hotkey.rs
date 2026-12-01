//! A keyboard shortcut that brings Velm's window forward from any app, registered with the
//! system's hot key service, which needs no permission (unlike watching every key press).

use std::cell::Cell;
use std::ffi::c_void;

/// The shortcuts Settings offers: (label, key code, modifiers). 9 is the V key; the modifier
/// bits are Carbon's control (0x1000), option (0x0800) and command (0x0100) keys.
pub const CHOICES: [(&str, u32, u32); 3] = [("Off", 0, 0), ("⌃⌥V", 9, 0x1000 | 0x0800), ("⌃⌥⌘V", 9, 0x1000 | 0x0800 | 0x0100)];

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
struct EventHotKeyId {
    signature: u32,
    id: u32,
}

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(target: *mut c_void, handler: Handler, count: u32, types: *const EventTypeSpec, user: *mut c_void, out: *mut *mut c_void) -> i32;
    fn RegisterEventHotKey(code: u32, modifiers: u32, id: EventHotKeyId, target: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
    fn UnregisterEventHotKey(hot_key: *mut c_void) -> i32;
}

/// 'keyb' and the hot key's pressed event.
const KEYBOARD_CLASS: u32 = u32::from_be_bytes(*b"keyb");
const HOT_KEY_PRESSED: u32 = 5;

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    static REGISTERED: Cell<*mut c_void> = const { Cell::new(std::ptr::null_mut()) };
    static CURRENT: Cell<i64> = const { Cell::new(0) };
}

extern "C" fn pressed(_call: *mut c_void, _event: *mut c_void, _user: *mut c_void) -> i32 {
    crate::app::post(crate::app::App::show_window);
    0
}

/// Makes the chosen shortcut (an index into `CHOICES`, 0 for none) the one registered.
pub fn apply(choice: i64) {
    if CURRENT.with(Cell::get) == choice {
        return;
    }
    CURRENT.with(|c| c.set(choice));
    let old = REGISTERED.with(|r| r.replace(std::ptr::null_mut()));
    if !old.is_null() {
        unsafe { UnregisterEventHotKey(old) };
    }
    let Some(&(_, code, modifiers)) = CHOICES.get(choice as usize).filter(|_| choice > 0) else { return };
    unsafe {
        let target = GetApplicationEventTarget();
        if !INSTALLED.with(|i| i.replace(true)) {
            let spec = EventTypeSpec { event_class: KEYBOARD_CLASS, event_kind: HOT_KEY_PRESSED };
            InstallEventHandler(target, pressed, 1, &spec, std::ptr::null_mut(), std::ptr::null_mut());
        }
        let mut hot_key = std::ptr::null_mut();
        let id = EventHotKeyId { signature: u32::from_be_bytes(*b"VELM"), id: 1 };
        if RegisterEventHotKey(code, modifiers, id, target, 0, &mut hot_key) == 0 {
            REGISTERED.with(|r| r.set(hot_key));
        }
    }
}

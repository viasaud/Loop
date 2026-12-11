//! Keyboard shortcuts that work from any app, registered with the system's hot key service, which needs no permission (unlike watching every key press).

use std::cell::{Cell, RefCell};
use std::ffi::c_void;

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
    fn GetEventParameter(event: *mut c_void, name: u32, kind: u32, actual_kind: *mut u32, size: usize, actual_size: *mut usize, data: *mut c_void) -> i32;
}

/// 'keyb', the hot key's pressed event, and the event's direct object ('dobj') of type 'hkid'.
const KEYBOARD_CLASS: u32 = u32::from_be_bytes(*b"keyb");
const HOT_KEY_PRESSED: u32 = 5;
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"dobj");
const HOT_KEY_ID_TYPE: u32 = u32::from_be_bytes(*b"hkid");

struct Registered {
    id: u32,
    hot_key: *mut c_void,
    on_press: fn(),
}

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    static REGISTERED: RefCell<Vec<Registered>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn pressed(_call: *mut c_void, event: *mut c_void, _user: *mut c_void) -> i32 {
    let mut id = EventHotKeyId { signature: 0, id: 0 };
    // SAFETY: `event` is the event the system passed to this handler, and `id` is the
    // `EventHotKeyID` the 'dobj' parameter of a hot key event is, with room for all of it.
    let status = unsafe { GetEventParameter(event, DIRECT_OBJECT, HOT_KEY_ID_TYPE, std::ptr::null_mut(), std::mem::size_of::<EventHotKeyId>(), std::ptr::null_mut(), (&raw mut id).cast()) };
    if status != 0 {
        return status;
    }
    // Copied out so the list isn't borrowed while the shortcut's action runs.
    if let Some(on_press) = REGISTERED.with(|r| r.borrow().iter().find(|h| h.id == id.id).map(|h| h.on_press)) {
        on_press();
    }
    0
}

/// Makes a key code with modifiers (Carbon's bits) call `on_press` from any app, as hot key
/// `id`, and says whether the system accepted it (another app may hold the shortcut).
/// Registering an id again replaces it. Main thread only.
pub fn register(id: u32, code: u32, modifiers: u32, on_press: fn()) -> bool {
    unregister(id);
    // SAFETY: Carbon's hot key calls, on the main thread; the handler is installed once and
    // `hot_key` is written only when the system accepts the registration.
    unsafe {
        let target = GetApplicationEventTarget();
        if !INSTALLED.with(|i| i.replace(true)) {
            let spec = EventTypeSpec { event_class: KEYBOARD_CLASS, event_kind: HOT_KEY_PRESSED };
            InstallEventHandler(target, pressed, 1, &raw const spec, std::ptr::null_mut(), std::ptr::null_mut());
        }
        let mut hot_key = std::ptr::null_mut();
        let hot_key_id = EventHotKeyId { signature: u32::from_be_bytes(*b"PALM"), id };
        let accepted = RegisterEventHotKey(code, modifiers, hot_key_id, target, 0, &raw mut hot_key) == 0;
        if accepted {
            REGISTERED.with(|r| r.borrow_mut().push(Registered { id, hot_key, on_press }));
        }
        accepted
    }
}

/// Stops hot key `id` from calling anything.
pub fn unregister(id: u32) {
    let old = REGISTERED.with(|r| {
        let mut list = r.borrow_mut();
        list.iter().position(|h| h.id == id).map(|i| list.remove(i))
    });
    if let Some(h) = old {
        // SAFETY: `hot_key` came from a successful `RegisterEventHotKey` and is released once.
        unsafe { UnregisterEventHotKey(h.hot_key) };
    }
}

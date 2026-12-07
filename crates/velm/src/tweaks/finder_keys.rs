//! Finder's keys the way some people prefer them: Delete moves files to the Trash (instead of
//! ⌘Delete), and Return opens them (instead of renaming; Shift+Return or F2 rename).
//!
//! The tap never waits on another app. A key that might be one of these is swallowed, and the
//! Accessibility queue checks that Finder's focus isn't a text field (a rename, the search field,
//! Go to Folder) or a dialog or sheet, where Return and Delete must keep their own meaning. Then
//! it posts the key that was meant: ⌘O, Return or ⌘Delete, or, if the keys are to be left alone,
//! the very key that was pressed. What Velm posts carries a mark, so the tap lets it by.
//! The release of a swallowed key is swallowed too, and a key held down repeats only when it was
//! passed on, so nothing is left pressed and nothing opens twice.

use super::ax::{self, Element};
use super::settings::Tweaks;
use super::tap::{bit, KEY_DOWN, KEY_UP};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering::Relaxed};
use std::sync::Mutex;

pub const MASK: u64 = bit(KEY_DOWN) | bit(KEY_UP);

const WATCHER: u8 = 16;
const RETURN_OPENS: u8 = 1;
const DELETE_TRASHES: u8 = 2;

const RETURN: i64 = 36;
const KEYPAD_ENTER: i64 = 76;
const DELETE: i64 = 51;
const F2: i64 = 120;
const O: i64 = 31;

const SHIFT: u64 = 0x2_0000;
const CONTROL: u64 = 0x4_0000;
const OPTION: u64 = 0x8_0000;
const COMMAND: u64 = 0x10_0000;
const MODIFIERS: u64 = SHIFT | CONTROL | OPTION | COMMAND;

/// kCGKeyboardEventKeycode, kCGKeyboardEventAutorepeat, kCGEventSourceUserData.
const KEYCODE: u32 = 9;
const AUTOREPEAT: u32 = 8;
const USER_DATA: u32 = 42;
/// What Velm's own posted keys carry in their user data.
const MARK: i64 = 0x464B_4559;
const FINDER: &str = "com.apple.finder";

/// What a key press becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Open,
    Rename,
    Trash,
}

impl Act {
    /// The key and modifiers Finder understands for it.
    fn keys(self) -> (i64, u64) {
        match self {
            Act::Open => (O, COMMAND),
            Act::Rename => (RETURN, 0),
            Act::Trash => (DELETE, COMMAND),
        }
    }
}

/// What a press of `keycode` with `flags` is to become under the `modes` switched on.
fn plan(modes: u8, keycode: i64, flags: u64) -> Option<Act> {
    let modifiers = flags & MODIFIERS;
    match (keycode, modifiers) {
        (RETURN | KEYPAD_ENTER, 0) if modes & RETURN_OPENS != 0 => Some(Act::Open),
        (RETURN | KEYPAD_ENTER, SHIFT) | (F2, 0) if modes & RETURN_OPENS != 0 => Some(Act::Rename),
        (DELETE, 0) if modes & DELETE_TRASHES != 0 => Some(Act::Trash),
        _ => None,
    }
}

/// Whether the keys may be changed, given Finder's focused element and window: not in a text
/// field or another control that takes the key itself, and not behind a dialog or sheet.
fn keys_are_free(role: Option<&str>, window_role: Option<&str>, window_subrole: Option<&str>, sheets: usize) -> bool {
    const OWN_KEYS: [&str; 15] = [
        "AXTextField", "AXTextArea", "AXComboBox", "AXSearchField", "AXButton", "AXPopUpButton", "AXMenuButton", "AXCheckBox", "AXRadioButton", "AXSlider", "AXSheet", "AXMenu", "AXMenuItem", "AXMenuBarItem", "AXDrawer",
    ];
    const PLAIN_WINDOWS: [&str; 1] = ["AXStandardWindow"];
    if role.is_some_and(|r| OWN_KEYS.contains(&r)) || window_role == Some("AXSheet") || sheets > 0 {
        return false;
    }
    // A window that isn't an ordinary one (a dialog, Quick Look, a panel) keeps its keys. With no
    // window at all, the Desktop's icons are what is focused.
    window_subrole.is_none_or(|s| PLAIN_WINDOWS.contains(&s))
}

/// Which swallowed key is waiting on the Accessibility queue, or has been answered and is held.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Deciding,
    Replaced,
    Passed,
}

struct Pending {
    phase: Phase,
    keycode: i64,
    flags: u64,
    act: Act,
    /// The key came up while the answer was awaited.
    released: bool,
}

static PENDING: Mutex<Pending> = Mutex::new(Pending { phase: Phase::Idle, keycode: 0, flags: 0, act: Act::Open, released: false });
static MODES: AtomicU8 = AtomicU8::new(0);
/// The last app seen in front and whether it is Finder, so the tap asks AppKit once per switch.
static SEEN_PID: AtomicI32 = AtomicI32::new(0);
static SEEN_FINDER: AtomicBool = AtomicBool::new(false);

fn pending() -> std::sync::MutexGuard<'static, Pending> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Main thread only.
pub fn set(t: &Tweaks, trusted: bool) {
    let mut modes = 0;
    if trusted && t.finder_return_opens {
        modes |= RETURN_OPENS;
    }
    if trusted && t.finder_delete_trashes {
        modes |= DELETE_TRASHES;
    }
    MODES.store(modes, Relaxed);
    ax::track_front(WATCHER, modes != 0);
    if modes == 0 {
        pending().phase = Phase::Idle;
    }
}

pub fn shutdown() {
    MODES.store(0, Relaxed);
    ax::track_front(WATCHER, false);
    pending().phase = Phase::Idle;
}

fn front_is_finder() -> bool {
    let pid = ax::front_pid();
    if pid != SEEN_PID.load(Relaxed) {
        let finder = objc2::rc::autoreleasepool(|_| ax::bundle_id(pid).as_deref() == Some(FINDER));
        SEEN_FINDER.store(finder, Relaxed);
        SEEN_PID.store(pid, Relaxed);
    }
    pid != 0 && SEEN_FINDER.load(Relaxed)
}

/// Called on the tap's thread for every key press and release: a lock held for a moment, and
/// no waiting on another app.
pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    let modes = MODES.load(Relaxed);
    if modes == 0 || (kind != KEY_DOWN && kind != KEY_UP) {
        return true;
    }
    // SAFETY: `event` is the live event the tap was handed; these only read it.
    let (marked, keycode, flags, repeat) = unsafe { (CGEventGetIntegerValueField(event, USER_DATA) == MARK, CGEventGetIntegerValueField(event, KEYCODE), CGEventGetFlags(event), CGEventGetIntegerValueField(event, AUTOREPEAT) != 0) };
    if marked {
        return true;
    }
    let mut pending = pending();
    let ours = pending.phase != Phase::Idle && pending.keycode == keycode;
    if kind == KEY_UP {
        return match (ours, pending.phase) {
            (false, _) => true,
            (true, Phase::Deciding) => {
                pending.released = true;
                false
            }
            (true, phase) => {
                pending.phase = Phase::Idle;
                // The press was passed on, so its release is too.
                phase == Phase::Passed
            }
        };
    }
    if ours {
        // A held key repeats only if it was passed on to be typed.
        return repeat && pending.phase == Phase::Passed;
    }
    let Some(act) = plan(modes, keycode, flags).filter(|_| !repeat && pending.phase == Phase::Idle && front_is_finder()) else { return true };
    *pending = Pending { phase: Phase::Deciding, keycode, flags, act, released: false };
    drop(pending);
    ax::queue().exec_async(move || answer(keycode));
    false
}

/// On the Accessibility queue: asks Finder whether the key is free, then posts what it becomes.
fn answer(keycode: i64) {
    let free = focus_is_free();
    let (posts, ()) = {
        let mut pending = pending();
        // The tap went off, or the tweak did, while the answer was awaited.
        if pending.phase != Phase::Deciding || pending.keycode != keycode {
            return;
        }
        let released = pending.released;
        let (key, flags, act) = (pending.keycode, pending.flags, pending.act);
        let posts = if free {
            pending.phase = if released { Phase::Idle } else { Phase::Replaced };
            let (to, with) = act.keys();
            vec![(to, with, true), (to, with, false)]
        } else {
            pending.phase = if released { Phase::Idle } else { Phase::Passed };
            let mut both = vec![(key, flags & MODIFIERS, true)];
            if released {
                both.push((key, flags & MODIFIERS, false));
            }
            both
        };
        (posts, ())
    };
    for (key, flags, down) in posts {
        post(key, flags, down);
    }
}

/// Whether Finder has the keyboard focus, somewhere the keys may be changed.
fn focus_is_free() -> bool {
    let pid = ax::front_pid();
    // A panel that doesn't activate its app (Spotlight, Raycast) takes the keys while Finder
    // stays frontmost: the system's focused app is the one that really has them.
    let focus_in_finder = Element::system_wide().and_then(|s| s.element("AXFocusedApplication")).and_then(|a| a.pid()) == Some(pid);
    if !focus_in_finder {
        return false;
    }
    let Some(app) = Element::application(pid) else { return false };
    let focused = app.element("AXFocusedUIElement");
    let window = app.element("AXFocusedWindow");
    if focused.is_none() && window.is_none() {
        return false;
    }
    let role = focused.as_ref().and_then(|f| f.string("AXRole"));
    let window_role = window.as_ref().and_then(|w| w.string("AXRole"));
    let subrole = window.as_ref().and_then(|w| w.string("AXSubrole"));
    let sheets = window.as_ref().map_or(0, |w| w.elements("AXSheets").len());
    // Finder may have gone to the back while it was asked.
    ax::front_pid() == pid && keys_are_free(role.as_deref(), window_role.as_deref(), subrole.as_deref(), sheets)
}

/// The tap was off for a moment and may have missed a release: let a key that was passed on go.
pub fn interrupted() {
    let held = {
        let mut pending = pending();
        let held = (pending.phase == Phase::Passed).then_some((pending.keycode, pending.flags & MODIFIERS));
        pending.phase = Phase::Idle;
        held
    };
    if let Some((key, flags)) = held {
        post(key, flags, false);
    }
}

/// Posts one marked key event of Velm's own.
fn post(keycode: i64, flags: u64, down: bool) {
    // SAFETY: the source and event are created, used and released here; a private source keeps
    // modifier keys still held down out of the posted key.
    unsafe {
        let source = CGEventSourceCreate(PRIVATE_SOURCE);
        let event = CGEventCreateKeyboardEvent(source, keycode as u16, down);
        if !event.is_null() {
            CGEventSetFlags(event, flags);
            CGEventSetIntegerValueField(event, USER_DATA, MARK);
            // kCGSessionEventTap.
            CGEventPost(1, event);
            CFRelease(event);
        }
        if !source.is_null() {
            CFRelease(source);
        }
    }
}

const PRIVATE_SOURCE: i32 = -1;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceCreate(state: i32) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(source: *mut c_void, keycode: u16, down: bool) -> *mut c_void;
    fn CGEventGetFlags(event: *mut c_void) -> u64;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CGEventPost(tap: u32, event: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: u8 = RETURN_OPENS | DELETE_TRASHES;

    #[test]
    fn return_opens_and_shift_return_or_f2_rename() {
        assert_eq!(plan(BOTH, RETURN, 0), Some(Act::Open));
        assert_eq!(plan(BOTH, KEYPAD_ENTER, 0), Some(Act::Open));
        assert_eq!(plan(BOTH, RETURN, SHIFT), Some(Act::Rename));
        assert_eq!(plan(BOTH, F2, 0), Some(Act::Rename));
    }

    #[test]
    fn delete_trashes_only_on_its_own() {
        assert_eq!(plan(BOTH, DELETE, 0), Some(Act::Trash));
        assert_eq!(plan(BOTH, DELETE, COMMAND), None);
        assert_eq!(plan(BOTH, DELETE, OPTION), None);
    }

    #[test]
    fn other_combinations_and_modes_are_left_alone() {
        assert_eq!(plan(BOTH, RETURN, COMMAND), None);
        assert_eq!(plan(BOTH, RETURN, SHIFT | OPTION), None);
        assert_eq!(plan(DELETE_TRASHES, RETURN, 0), None);
        assert_eq!(plan(DELETE_TRASHES, F2, 0), None);
        assert_eq!(plan(RETURN_OPENS, DELETE, 0), None);
        // Caps Lock and the function key don't count as modifiers.
        assert_eq!(plan(BOTH, RETURN, 0x1_0000 | 0x80_0000), Some(Act::Open));
    }

    #[test]
    fn the_keys_posted_are_finders_own_commands() {
        assert_eq!(Act::Open.keys(), (O, COMMAND));
        assert_eq!(Act::Rename.keys(), (RETURN, 0));
        assert_eq!(Act::Trash.keys(), (DELETE, COMMAND));
    }

    #[test]
    fn a_file_list_is_free_and_text_or_dialogs_are_not() {
        let window = Some("AXStandardWindow");
        assert!(keys_are_free(Some("AXOutline"), Some("AXWindow"), window, 0));
        assert!(keys_are_free(Some("AXScrollArea"), None, None, 0));
        assert!(!keys_are_free(Some("AXTextField"), Some("AXWindow"), window, 0));
        assert!(!keys_are_free(Some("AXButton"), Some("AXWindow"), window, 0));
        assert!(!keys_are_free(Some("AXOutline"), Some("AXWindow"), window, 1));
        assert!(!keys_are_free(Some("AXOutline"), Some("AXSheet"), None, 0));
        assert!(!keys_are_free(Some("AXOutline"), Some("AXWindow"), Some("AXDialog"), 0));
        assert!(!keys_are_free(Some("AXOutline"), Some("AXWindow"), Some("AXFloatingWindow"), 0));
    }
}

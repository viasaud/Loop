//! Turns one key (Caps Lock or a right-hand modifier) into a super key that holds several
//! modifiers while it is down and, tapped alone, can do one thing.
//!
//! The source key is remapped to F18 at the HID level (`keymap`); the event tap then sees F18
//! (virtual key 79), swallows it, and adds the chosen modifiers to everything pressed or
//! clicked while it is held. A crash can't leave the remap behind for good: the applied key is
//! recorded in the defaults, and the next launch takes it away unless the tweak still wants it.

use super::keymap;
use super::settings::{SuperModifiers, SuperSource, SuperTap, Tweaks};
use super::tap::{
    bit, FLAGS_CHANGED, KEY_DOWN, KEY_UP, LEFT_MOUSE_DOWN, LEFT_MOUSE_DRAGGED, LEFT_MOUSE_UP, OTHER_MOUSE_DOWN, OTHER_MOUSE_DRAGGED, OTHER_MOUSE_UP,
    RIGHT_MOUSE_DOWN, RIGHT_MOUSE_DRAGGED, RIGHT_MOUSE_UP, SCROLL_WHEEL,
};
use crate::settings::{get_string, set_string};
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;

pub const MASK: u64 = bit(KEY_DOWN)
    | bit(KEY_UP)
    | bit(FLAGS_CHANGED)
    | bit(LEFT_MOUSE_DOWN)
    | bit(RIGHT_MOUSE_DOWN)
    | bit(OTHER_MOUSE_DOWN)
    | bit(LEFT_MOUSE_UP)
    | bit(RIGHT_MOUSE_UP)
    | bit(OTHER_MOUSE_UP)
    | bit(LEFT_MOUSE_DRAGGED)
    | bit(RIGHT_MOUSE_DRAGGED)
    | bit(OTHER_MOUSE_DRAGGED)
    | bit(SCROLL_WHEEL);

/// The virtual key code F18 has, which the source key becomes.
const F18_KEYCODE: i64 = 79;
/// A press shorter than this, with nothing else pressed, is a tap.
const TAP_MS: u64 = 500;
/// Stamped on every event Velm posts here, so the tap lets it through untouched.
const MARK: i64 = 42;
const APPLIED_KEY: &str = "tweakSuperKeyApplied";

const CONTROL: u64 = 0x4_0000;
const OPTION: u64 = 0x8_0000;
const SHIFT: u64 = 0x2_0000;
const COMMAND: u64 = 0x10_0000;

fn modifier_flags(m: SuperModifiers) -> u64 {
    match m {
        SuperModifiers::Hyper => CONTROL | OPTION | SHIFT | COMMAND,
        SuperModifiers::Meh => CONTROL | OPTION | SHIFT,
        SuperModifiers::ControlOptionCommand => CONTROL | OPTION | COMMAND,
    }
}

/// The HID usage of each source key.
fn usage(s: SuperSource) -> u64 {
    match s {
        SuperSource::CapsLock => 0x7_0000_0039,
        SuperSource::RightControl => 0x7_0000_00E4,
        SuperSource::RightShift => 0x7_0000_00E5,
        SuperSource::RightOption => 0x7_0000_00E6,
        SuperSource::RightCommand => 0x7_0000_00E7,
    }
}

/// What the tap does with one event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Pass,
    Swallow,
    /// Pass it with the super key's modifiers added.
    AddModifiers,
    /// The super key went down: swallow it and show the modifiers as held.
    SuperDown,
    /// The super key came up: swallow it and show the modifiers as released; `tap` if it was
    /// a tap on its own.
    SuperUp { tap: bool },
}

/// Whether the super key is held, and whether anything was pressed or clicked meanwhile.
struct Machine {
    held: AtomicBool,
    used: AtomicBool,
    down_ms: AtomicU64,
}

impl Machine {
    const fn new() -> Machine {
        Machine { held: AtomicBool::new(false), used: AtomicBool::new(false), down_ms: AtomicU64::new(0) }
    }

    fn key_down(&self, keycode: i64, autorepeat: bool, now_ms: u64) -> Verdict {
        if keycode == F18_KEYCODE {
            if !autorepeat {
                self.held.store(true, Ordering::Relaxed);
                self.used.store(false, Ordering::Relaxed);
                self.down_ms.store(now_ms, Ordering::Relaxed);
                return Verdict::SuperDown;
            }
            return Verdict::Swallow;
        }
        self.other()
    }

    fn key_up(&self, keycode: i64, now_ms: u64) -> Verdict {
        if keycode != F18_KEYCODE {
            return self.other();
        }
        if !self.held.swap(false, Ordering::Relaxed) {
            return Verdict::Swallow;
        }
        let quick = now_ms.saturating_sub(self.down_ms.load(Ordering::Relaxed)) < TAP_MS;
        Verdict::SuperUp { tap: quick && !self.used.load(Ordering::Relaxed) }
    }

    /// A key, or a mouse button, other than the super key went down or up.
    fn other(&self) -> Verdict {
        if self.held.load(Ordering::Relaxed) {
            self.used.store(true, Ordering::Relaxed);
            Verdict::AddModifiers
        } else {
            Verdict::Pass
        }
    }

    /// A modifier changed, or a click, drag or scroll went on: shown with ours while held, but it doesn't count as using the key.
    fn flags_changed(&self) -> Verdict {
        if self.held.load(Ordering::Relaxed) { Verdict::AddModifiers } else { Verdict::Pass }
    }

    fn reset(&self) {
        self.held.store(false, Ordering::Relaxed);
    }
}

static MACHINE: Machine = Machine::new();
static ACTIVE: AtomicBool = AtomicBool::new(false);
static FLAGS: AtomicU64 = AtomicU64::new(0);
static TAP: AtomicU8 = AtomicU8::new(0);

fn tap_code(t: SuperTap) -> u8 {
    SuperTap::ALL.iter().position(|&a| a == t).unwrap_or(0) as u8
}

pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    if !ACTIVE.load(Ordering::Relaxed) {
        return true;
    }
    if !matches!(
        kind,
        KEY_DOWN
            | KEY_UP
            | FLAGS_CHANGED
            | LEFT_MOUSE_DOWN
            | RIGHT_MOUSE_DOWN
            | OTHER_MOUSE_DOWN
            | LEFT_MOUSE_UP
            | RIGHT_MOUSE_UP
            | OTHER_MOUSE_UP
            | LEFT_MOUSE_DRAGGED
            | RIGHT_MOUSE_DRAGGED
            | OTHER_MOUSE_DRAGGED
            | SCROLL_WHEEL
    ) {
        return true;
    }
    // SAFETY: `event` is the live event the tap was handed; these only read it.
    let (marked, keycode, repeat) = unsafe { (CGEventGetIntegerValueField(event, USER_DATA) == MARK, CGEventGetIntegerValueField(event, KEYCODE), CGEventGetIntegerValueField(event, AUTOREPEAT) != 0) };
    if marked {
        return true;
    }
    let verdict = match kind {
        KEY_DOWN => MACHINE.key_down(keycode, repeat, now_ms()),
        KEY_UP => MACHINE.key_up(keycode, now_ms()),
        // The rest of a click, a drag or a scroll carries the modifiers too, but only the press
        // counts as using the key.
        FLAGS_CHANGED | LEFT_MOUSE_UP | RIGHT_MOUSE_UP | OTHER_MOUSE_UP | LEFT_MOUSE_DRAGGED | RIGHT_MOUSE_DRAGGED | OTHER_MOUSE_DRAGGED | SCROLL_WHEEL => {
            MACHINE.flags_changed()
        }
        _ => MACHINE.other(),
    };
    let flags = FLAGS.load(Ordering::Relaxed);
    match verdict {
        Verdict::Pass => true,
        Verdict::Swallow => false,
        Verdict::AddModifiers => {
            // SAFETY: as above; the flags are read and written on the same live event.
            unsafe { CGEventSetFlags(event, CGEventGetFlags(event) | flags) };
            true
        }
        Verdict::SuperDown => {
            post_flags(flags);
            false
        }
        Verdict::SuperUp { tap } => {
            post_flags(0);
            let action = SuperTap::ALL[usize::from(TAP.load(Ordering::Relaxed)).min(SuperTap::ALL.len() - 1)];
            if tap && action != SuperTap::Nothing {
                dispatch2::DispatchQueue::main().exec_async(move || perform(action));
            }
            false
        }
    }
}

/// An earlier handler swallowed the event, so `on_event` never sees it: if it is the super key
/// coming up, let go anyway, without a tap, or the key would stay held.
pub fn swallowed(kind: u32, event: *mut c_void) {
    // SAFETY: `event` is the live event the tap was handed; this only reads it.
    if kind == KEY_UP && ACTIVE.load(Ordering::Relaxed) && unsafe { CGEventGetIntegerValueField(event, KEYCODE) } == F18_KEYCODE {
        interrupted();
    }
}

/// The tap was off for a moment and may have missed the super key coming up: let it go, so
/// keys aren't left with modifiers they shouldn't have.
pub fn interrupted() {
    if MACHINE.held.swap(false, Ordering::Relaxed) {
        post_flags(0);
    }
}

/// Milliseconds on a clock that doesn't go back.
fn now_ms() -> u64 {
    // SAFETY: takes a clock id and returns a number.
    unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1_000_000 }
}

const CLOCK_UPTIME_RAW: u32 = 8;
/// kCGKeyboardEventKeycode, kCGKeyboardEventAutorepeat, kCGEventSourceUserData.
const KEYCODE: u32 = 9;
const AUTOREPEAT: u32 = 8;
const USER_DATA: u32 = 42;
/// A left Control key's code, which the posted modifier-change events claim to come from.
const LEFT_CONTROL_KEYCODE: i64 = 59;
const ESCAPE_KEYCODE: u16 = 53;

unsafe extern "C" {
    fn clock_gettime_nsec_np(clock: u32) -> u64;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(source: *mut c_void, keycode: u16, down: bool) -> *mut c_void;
    fn CGEventSetType(event: *mut c_void, kind: u32);
    fn CGEventGetFlags(event: *mut c_void) -> u64;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CGEventPost(tap: u32, event: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    fn CFDictionaryCreate(allocator: *const c_void, keys: *const *const c_void, values: *const *const c_void, count: isize, key_callbacks: *const u8, value_callbacks: *const u8) -> *const c_void;
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFEqual(a: *const c_void, b: *const c_void) -> bool;
    fn CFRelease(object: *const c_void);
}

/// Posts one event of Velm's own, marked so the tap lets it by. `event` is released.
fn post_marked(event: *mut c_void, flags: u64) {
    if event.is_null() {
        return;
    }
    // SAFETY: `event` is a live event made by the caller and owned here; it is posted, then
    // released once.
    unsafe {
        CGEventSetFlags(event, flags);
        CGEventSetIntegerValueField(event, USER_DATA, MARK);
        // kCGSessionEventTap.
        CGEventPost(1, event);
        CFRelease(event);
    }
}

/// Posts a modifier-change event carrying `flags`, so apps that read the modifier state see it.
fn post_flags(flags: u64) {
    // SAFETY: the event is made, retyped as a modifier change, and handed to `post_marked`.
    let event = unsafe {
        let e = CGEventCreate(std::ptr::null());
        if !e.is_null() {
            CGEventSetType(e, FLAGS_CHANGED);
            CGEventSetIntegerValueField(e, KEYCODE, LEFT_CONTROL_KEYCODE);
        }
        e
    };
    post_marked(event, flags);
}

/// Does the tap action. Main thread.
fn perform(action: SuperTap) {
    match action {
        SuperTap::Nothing => {}
        SuperTap::Escape => {
            for down in [true, false] {
                // SAFETY: a null source is allowed; the event goes to `post_marked`.
                post_marked(unsafe { CGEventCreateKeyboardEvent(std::ptr::null_mut(), ESCAPE_KEYCODE, down) }, 0);
            }
        }
        SuperTap::CapsLock => toggle_caps_lock(),
        SuperTap::InputSource => next_input_source(),
    }
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(service: u32, owner: u32, kind: u32, connect: *mut u32) -> i32;
    fn IOServiceClose(connect: u32) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IOHIDGetModifierLockState(connect: u32, selector: i32, state: *mut bool) -> i32;
    fn IOHIDSetModifierLockState(connect: u32, selector: i32, state: bool) -> i32;
}

unsafe extern "C" {
    static mach_task_self_: u32;
}

/// Turns capitals on or off, as the Caps Lock key would have.
fn toggle_caps_lock() {
    // SAFETY: the matching dictionary is consumed by the lookup; the service and the connection
    // are each released once; the state is read into a live bool.
    unsafe {
        let service = IOServiceGetMatchingService(0, IOServiceMatching(c"IOHIDSystem".as_ptr()));
        if service == 0 {
            return;
        }
        let mut connect = 0;
        // kIOHIDParamConnectType.
        if IOServiceOpen(service, mach_task_self_, 1, &mut connect) == 0 {
            let mut on = false;
            // kIOHIDCapsLockState.
            if IOHIDGetModifierLockState(connect, 1, &mut on) == 0 {
                IOHIDSetModifierLockState(connect, 1, !on);
            }
            IOServiceClose(connect);
        }
        IOObjectRelease(service);
    }
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyInputSourceIsSelectCapable: *const c_void;
    static kTISPropertyInputSourceCategory: *const c_void;
    static kTISCategoryKeyboardInputSource: *const c_void;
    static kTISPropertyInputSourceID: *const c_void;
    fn TISCreateInputSourceList(filter: *const c_void, include_all: bool) -> *const c_void;
    fn TISCopyCurrentKeyboardInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(source: *const c_void, key: *const c_void) -> *const c_void;
    fn TISSelectInputSource(source: *const c_void) -> i32;
}

/// Switches to the next keyboard input source the user can select, wrapping round.
fn next_input_source() {
    // SAFETY: the filter, the list and the current source are Create/Copy results released
    // once each; the list's elements are only used while it is alive; the ID strings are
    // borrowed from their sources and only compared.
    unsafe {
        let keys = [kTISPropertyInputSourceIsSelectCapable, kTISPropertyInputSourceCategory];
        let values = [kCFBooleanTrue, kTISCategoryKeyboardInputSource];
        let filter = CFDictionaryCreate(std::ptr::null(), keys.as_ptr(), values.as_ptr(), 2, &raw const kCFTypeDictionaryKeyCallBacks, &raw const kCFTypeDictionaryValueCallBacks);
        let list = TISCreateInputSourceList(filter, false);
        let current = TISCopyCurrentKeyboardInputSource();
        if !list.is_null() && !current.is_null() {
            let count = CFArrayGetCount(list);
            let id = TISGetInputSourceProperty(current, kTISPropertyInputSourceID);
            let at = (0..count).position(|i| CFEqual(TISGetInputSourceProperty(CFArrayGetValueAtIndex(list, i), kTISPropertyInputSourceID), id));
            if count > 1 {
                let next = at.map_or(0, |i| (i + 1) % count as usize);
                TISSelectInputSource(CFArrayGetValueAtIndex(list, next as isize));
            }
        }
        for object in [filter, list, current] {
            if !object.is_null() {
                CFRelease(object);
            }
        }
    }
}

/// The key whose F18 mapping is installed, as far as this run knows; `None` before the first
/// `set`, which reads it from the defaults.
static APPLIED: Mutex<Option<Option<SuperSource>>> = Mutex::new(None);

fn recorded() -> Option<SuperSource> {
    get_string(APPLIED_KEY).and_then(|v| SuperSource::parse(&v))
}

fn record(source: Option<SuperSource>) {
    set_string(APPLIED_KEY, source.map_or("", SuperSource::raw));
}

/// Brings the remap in line with what is wanted: nothing is installed unless the tweak is active,
/// and a different key replaces the old one. The record is written before a mapping is made and
/// cleared after one is removed, so a crash in between leaves a record the next launch acts on.
pub fn set(t: &Tweaks, trusted: bool) {
    let active = t.super_key && trusted;
    FLAGS.store(modifier_flags(t.super_modifiers), Ordering::Relaxed);
    TAP.store(tap_code(t.super_tap), Ordering::Relaxed);
    let wanted = active.then_some(t.super_source);
    let mut applied = APPLIED.lock().unwrap_or_else(|e| e.into_inner());
    let current = *applied.get_or_insert_with(recorded);
    if current != wanted {
        let mut now = None;
        let mut removed = true;
        if let Some(old) = current {
            removed = keymap::remove(usage(old));
            if removed {
                record(None);
            } else {
                // Still mapped: keep the record and the old key as what is applied.
                now = Some(old);
            }
        }
        if let Some(new) = wanted.filter(|_| removed) {
            record(Some(new));
            if keymap::apply(usage(new)) {
                now = Some(new);
            } else {
                record(None);
            }
        }
        *applied = Some(now);
    }
    // Events are acted on only while the remap is really in place.
    let on = applied.flatten().is_some();
    ACTIVE.store(on, Ordering::Relaxed);
    if !on {
        MACHINE.reset();
    }
}

/// Takes the remap away, as Velm quits.
pub fn shutdown() {
    ACTIVE.store(false, Ordering::Relaxed);
    MACHINE.reset();
    let mut applied = APPLIED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(old) = *applied.get_or_insert_with(recorded)
        && keymap::remove(usage(old))
    {
        record(None);
        *applied = Some(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F18: i64 = F18_KEYCODE;

    #[test]
    fn tapping_alone_is_a_tap() {
        let m = Machine::new();
        assert_eq!(m.key_down(F18, false, 1000), Verdict::SuperDown);
        assert_eq!(m.key_up(F18, 1200), Verdict::SuperUp { tap: true });
    }

    #[test]
    fn holding_too_long_is_not_a_tap() {
        let m = Machine::new();
        m.key_down(F18, false, 1000);
        assert_eq!(m.key_up(F18, 1500), Verdict::SuperUp { tap: false });
    }

    #[test]
    fn pressing_another_key_while_held_uses_the_super_key() {
        let m = Machine::new();
        m.key_down(F18, false, 0);
        assert_eq!(m.key_down(0, false, 10), Verdict::AddModifiers);
        assert_eq!(m.key_up(0, 20), Verdict::AddModifiers);
        assert_eq!(m.key_up(F18, 30), Verdict::SuperUp { tap: false });
    }

    #[test]
    fn a_click_while_held_uses_it_too() {
        let m = Machine::new();
        m.key_down(F18, false, 0);
        assert_eq!(m.other(), Verdict::AddModifiers);
        assert_eq!(m.key_up(F18, 30), Verdict::SuperUp { tap: false });
    }

    #[test]
    fn autorepeat_is_swallowed_and_does_not_restart_the_press() {
        let m = Machine::new();
        m.key_down(F18, false, 0);
        assert_eq!(m.key_down(F18, true, 400), Verdict::Swallow);
        assert_eq!(m.key_up(F18, 450), Verdict::SuperUp { tap: true });
    }

    #[test]
    fn keys_pass_untouched_when_not_held() {
        let m = Machine::new();
        assert_eq!(m.key_down(0, false, 0), Verdict::Pass);
        assert_eq!(m.key_up(0, 1), Verdict::Pass);
        assert_eq!(m.flags_changed(), Verdict::Pass);
    }

    #[test]
    fn a_stray_release_is_swallowed_without_a_tap() {
        let m = Machine::new();
        assert_eq!(m.key_up(F18, 5), Verdict::Swallow);
    }

    #[test]
    fn a_modifier_change_while_held_gets_ours_but_is_not_use() {
        let m = Machine::new();
        m.key_down(F18, false, 0);
        assert_eq!(m.flags_changed(), Verdict::AddModifiers);
        assert_eq!(m.key_up(F18, 10), Verdict::SuperUp { tap: true });
    }

    #[test]
    fn the_flags_match_the_choice() {
        assert_eq!(modifier_flags(SuperModifiers::Meh) & COMMAND, 0);
        assert_eq!(modifier_flags(SuperModifiers::ControlOptionCommand) & SHIFT, 0);
        assert_eq!(modifier_flags(SuperModifiers::Hyper), CONTROL | OPTION | SHIFT | COMMAND);
    }
}

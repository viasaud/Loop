//! A click or a tap with three fingers on a trackpad acts as a middle click.
//!
//! The fingers come from the private MultitouchSupport framework, loaded at run time so a Mac
//! without it (or without one of its functions) just never gets the feature. Its callback fires
//! about 90 times a second while fingers touch. A click arrives as a left click, which the event
//! tap rewrites into a middle click in place when three fingers are down. A tap makes no click
//! at all, so the callback spots it itself (three fingers down and up again, quickly and without
//! moving) and posts a middle click where the pointer is.
//!
//! Limit: trackpads are looked up when the tweak is switched on and again when the Mac wakes, so
//! a Magic Trackpad connected later is picked up at the next wake (or by switching the tweak off
//! and on), not the moment it connects.

use super::settings::Tweaks;
use super::tap::{bit, LEFT_MOUSE_DOWN, LEFT_MOUSE_DRAGGED, LEFT_MOUSE_UP, OTHER_MOUSE_DOWN, OTHER_MOUSE_DRAGGED, OTHER_MOUSE_UP};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSWorkspace, NSWorkspaceDidWakeNotification};
use objc2_foundation::{NSNotification, NSObjectProtocol};
use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

pub const MASK: u64 = bit(LEFT_MOUSE_DOWN) | bit(LEFT_MOUSE_UP) | bit(LEFT_MOUSE_DRAGGED);

/// The number of fingers on the trackpad at the last contact frame.
static FINGERS: AtomicU32 = AtomicU32::new(0);
/// Whether the tweak is on and allowed; the tap reads it for every event.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Whether the left button that is down right now was turned into a middle button.
static CONVERTING: AtomicBool = AtomicBool::new(false);
/// Whether the trackpad was pressed down since the fingers landed: then they clicked, not tapped.
static PRESSED: AtomicBool = AtomicBool::new(false);

/// What the tap does with a left-button event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rewrite {
    Leave,
    /// Make the event this kind, button 2 (the middle button).
    To(u32),
}

/// Decides one event: its rewrite, and whether a middle click is in progress afterwards. A press
/// with three fingers starts one; it ends at the release, whatever the fingers have done since.
fn decide(kind: u32, fingers: u32, converting: bool) -> (Rewrite, bool) {
    match kind {
        LEFT_MOUSE_DOWN if fingers == 3 => (Rewrite::To(OTHER_MOUSE_DOWN), true),
        LEFT_MOUSE_DRAGGED if converting => (Rewrite::To(OTHER_MOUSE_DRAGGED), true),
        LEFT_MOUSE_UP if converting => (Rewrite::To(OTHER_MOUSE_UP), false),
        _ => (Rewrite::Leave, converting && kind != LEFT_MOUSE_DOWN),
    }
}

pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    if !ACTIVE.load(Ordering::Relaxed) {
        return true;
    }
    if kind != LEFT_MOUSE_DOWN && kind != LEFT_MOUSE_DRAGGED && kind != LEFT_MOUSE_UP {
        return true;
    }
    if kind == LEFT_MOUSE_DOWN {
        PRESSED.store(true, Ordering::Relaxed);
    }
    let converting = CONVERTING.load(Ordering::Relaxed);
    let (rewrite, now) = decide(kind, FINGERS.load(Ordering::Relaxed), converting);
    if now != converting {
        CONVERTING.store(now, Ordering::Relaxed);
    }
    if let Rewrite::To(new_kind) = rewrite {
        // SAFETY: `event` is the live event the tap was handed; both calls change it in place.
        unsafe {
            CGEventSetType(event, new_kind);
            CGEventSetIntegerValueField(event, BUTTON_NUMBER, 2);
        }
    }
    true
}

/// The tap was off for a moment and may have missed the release: start afresh.
pub fn interrupted() {
    CONVERTING.store(false, Ordering::Relaxed);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSetType(event: *mut c_void, kind: u32);
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventCreateMouseEvent(source: *const c_void, kind: u32, at: CGPoint, button: u32) -> *mut c_void;
    fn CGEventPost(tap: u32, event: *mut c_void);
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

/// kCGHIDEventTap: posted as if from the trackpad, so every app and tap sees it.
const HID_EVENT_TAP: u32 = 0;
/// kCGMouseButtonCenter.
const CENTER_BUTTON: u32 = 2;

/// Clicks the middle button where the pointer is.
fn post_middle_click() {
    // SAFETY: each event is created, posted and released here; a null source is allowed.
    unsafe {
        let probe = CGEventCreate(std::ptr::null());
        if probe.is_null() {
            return;
        }
        let (x, y) = super::ax::event_location(probe);
        CFRelease(probe);
        let at = CGPoint { x, y };
        for kind in [OTHER_MOUSE_DOWN, OTHER_MOUSE_UP] {
            let event = CGEventCreateMouseEvent(std::ptr::null(), kind, at, CENTER_BUTTON);
            if !event.is_null() {
                CGEventPost(HID_EVENT_TAP, event);
                CFRelease(event);
            }
        }
    }
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFRelease(object: *const c_void);
}

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// kCGMouseEventButtonNumber.
const BUTTON_NUMBER: u32 = 3;
const RTLD_NOW: i32 = 2;

type Contact = extern "C" fn(*mut c_void, *const c_void, i32, f64, i32) -> i32;

/// The MultitouchSupport functions this tweak uses.
#[derive(Clone, Copy)]
struct Api {
    create_list: unsafe extern "C" fn() -> *const c_void,
    register: unsafe extern "C" fn(*mut c_void, Contact),
    unregister: unsafe extern "C" fn(*mut c_void, Contact),
    start: unsafe extern "C" fn(*mut c_void, i32),
    stop: unsafe extern "C" fn(*mut c_void),
    /// Missing on some systems; then every device is listened to, as before.
    family: Option<unsafe extern "C" fn(*mut c_void, *mut i32) -> i32>,
}

/// The family IDs MultitouchSupport gives the Magic Mouse (first and second generation). Its
/// touches are not trackpad touches, so they must not count as fingers.
const MAGIC_MOUSE_FAMILIES: [i32; 2] = [112, 113];

impl Api {
    /// Whether the device is a Magic Mouse rather than a trackpad.
    fn is_mouse(&self, device: *mut c_void) -> bool {
        let Some(family) = self.family else { return false };
        let mut id = 0;
        // SAFETY: `device` is alive in the device list and `id` is a valid place for the answer.
        let found = unsafe { family(device, &mut id) } == 0;
        found && MAGIC_MOUSE_FAMILIES.contains(&id)
    }
}

fn load() -> Option<Api> {
    // SAFETY: the path and names are NUL-terminated literals; each symbol is turned into the
    // function type MultitouchSupport declares for it, and null (missing) is checked first.
    unsafe {
        let lib = dlopen(c"/System/Library/PrivateFrameworks/MultitouchSupport.framework/MultitouchSupport".as_ptr(), RTLD_NOW);
        if lib.is_null() {
            return None;
        }
        let sym = |name: &CStr| NonNull::new(dlsym(lib, name.as_ptr())).map(NonNull::as_ptr);
        Some(Api {
            create_list: std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> *const c_void>(sym(c"MTDeviceCreateList")?),
            register: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, Contact)>(sym(c"MTRegisterContactFrameCallback")?),
            unregister: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, Contact)>(sym(c"MTUnregisterContactFrameCallback")?),
            start: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, i32)>(sym(c"MTDeviceStart")?),
            stop: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void)>(sym(c"MTDeviceStop")?),
            family: sym(c"MTDeviceGetFamilyID").map(|f| std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut i32) -> i32>(f)),
        })
    }
}

/// One touch as MultitouchSupport reports it; only where it is matters here.
#[repr(C)]
struct Touch {
    frame: i32,
    timestamp: f64,
    identifier: i32,
    state: i32,
    _unknown: [i32; 2],
    /// Where it is, 0 to 1 across the trackpad, and how fast it moves.
    position: [f32; 2],
    velocity: [f32; 2],
    size: f32,
    _zero: i32,
    angle: f32,
    major_axis: f32,
    minor_axis: f32,
    millimetres: [f32; 4],
    _zero2: [i32; 2],
    _unknown2: f32,
}

/// The longest a tap lasts, in seconds, and the farthest its fingers may travel, as a share of
/// the trackpad.
const TAP_TIME: f64 = 0.3;
const TAP_TRAVEL: f32 = 0.05;

/// The touch under way, from the first finger down to the last one up.
struct Gesture {
    started: f64,
    most: usize,
    /// Where the three fingers' middle first was, and the farthest it has gone from there.
    at: Option<[f32; 2]>,
    travel: f32,
}

/// Only the multitouch thread uses it.
static GESTURE: Mutex<Option<Gesture>> = Mutex::new(None);

/// What one contact frame means for a tap: true when it ends a three-finger tap.
fn track(gesture: &mut Option<Gesture>, count: usize, middle: Option<[f32; 2]>, now: f64) -> bool {
    if count == 0 {
        let Some(g) = gesture.take() else { return false };
        return g.most == 3 && g.at.is_some() && now - g.started <= TAP_TIME && g.travel <= TAP_TRAVEL;
    }
    let g = gesture.get_or_insert(Gesture { started: now, most: 0, at: None, travel: 0.0 });
    g.most = g.most.max(count);
    if count == 3 && let Some(m) = middle {
        let from = *g.at.get_or_insert(m);
        g.travel = g.travel.max(((m[0] - from[0]).powi(2) + (m[1] - from[1]).powi(2)).sqrt());
    }
    false
}

/// Called by MultitouchSupport on its own thread, about 90 times a second while fingers touch,
/// and once more with none as the last one lifts.
extern "C" fn contact(_device: *mut c_void, touches: *const c_void, count: i32, timestamp: f64, _frame: i32) -> i32 {
    let count = count.max(0) as usize;
    FINGERS.store(count as u32, Ordering::Relaxed);
    let middle = (count == 3 && !touches.is_null()).then(|| {
        // SAFETY: MultitouchSupport hands over `count` touches in a row, alive for this call.
        let touches = unsafe { std::slice::from_raw_parts(touches.cast::<Touch>(), count) };
        let sum = touches.iter().fold([0.0, 0.0], |s, t| [s[0] + t.position[0], s[1] + t.position[1]]);
        [sum[0] / 3.0, sum[1] / 3.0]
    });
    let mut gesture = GESTURE.lock().unwrap_or_else(|e| e.into_inner());
    if gesture.is_none() && count > 0 {
        PRESSED.store(false, Ordering::Relaxed);
    }
    let tapped = track(&mut gesture, count, middle, timestamp);
    drop(gesture);
    // A press made it a click, which the event tap has already turned into a middle one.
    if tapped && ACTIVE.load(Ordering::Relaxed) && !PRESSED.load(Ordering::Relaxed) {
        post_middle_click();
    }
    0
}

/// The trackpads being listened to, and the observer that looks for more after a wake.
struct Running {
    api: Api,
    /// The CFArray of devices; they are alive as long as it is.
    devices: *const c_void,
    wake: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

// SAFETY: only ever touched from the main thread, through `STATE`'s lock.
unsafe impl Send for Running {}

static STATE: Mutex<Option<Running>> = Mutex::new(None);

/// Starts listening to every trackpad now present.
fn start_devices(api: Api) -> *const c_void {
    // SAFETY: the list is a CFArray owned here until `stop_devices`; each device in it is passed
    // only to the functions that take one while the array is alive.
    unsafe {
        let devices = (api.create_list)();
        if !devices.is_null() {
            for i in 0..CFArrayGetCount(devices) {
                let device = CFArrayGetValueAtIndex(devices, i).cast_mut();
                if api.is_mouse(device) {
                    continue;
                }
                (api.register)(device, contact);
                (api.start)(device, 0);
            }
        }
        devices
    }
}

fn stop_devices(api: Api, devices: *const c_void) {
    if devices.is_null() {
        return;
    }
    // SAFETY: `devices` came from `start_devices` and is released exactly once, here, after the
    // callbacks are removed and the devices stopped.
    unsafe {
        for i in 0..CFArrayGetCount(devices) {
            let device = CFArrayGetValueAtIndex(devices, i).cast_mut();
            (api.unregister)(device, contact);
            (api.stop)(device);
        }
        CFRelease(devices);
    }
    FINGERS.store(0, Ordering::Relaxed);
}

/// Looks for trackpads again, as the Mac wakes.
fn rescan() {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(running) = state.as_mut() {
        stop_devices(running.api, running.devices);
        running.devices = start_devices(running.api);
    }
}

fn observe_wake() -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let block = RcBlock::new(|_: NonNull<NSNotification>| rescan());
    // SAFETY: the notification name is AppKit's constant; the block is copied by the center and
    // runs on the main queue; the returned observer is kept until `stop`.
    unsafe {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        center.addObserverForName_object_queue_usingBlock(Some(NSWorkspaceDidWakeNotification), None, Some(&objc2_foundation::NSOperationQueue::mainQueue()), &block)
    }
}

pub fn set(t: &Tweaks, trusted: bool) {
    let active = t.middle_click && trusted;
    ACTIVE.store(active, Ordering::Relaxed);
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if active && state.is_none() {
        if let Some(api) = load() {
            *state = Some(Running { api, devices: start_devices(api), wake: Some(observe_wake()) });
        }
    } else if !active && state.is_some() {
        drop(state);
        stop();
    }
}

fn stop() {
    let running = STATE.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(Running { api, devices, wake }) = running {
        if let Some(observer) = wake {
            // SAFETY: the observer is the one `observe_wake` returned, removed once.
            unsafe { NSWorkspace::sharedWorkspace().notificationCenter().removeObserver(observer.as_ref()) };
        }
        stop_devices(api, devices);
    }
    CONVERTING.store(false, Ordering::Relaxed);
}

pub fn shutdown() {
    ACTIVE.store(false, Ordering::Relaxed);
    stop();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_finger_press_starts_a_middle_click() {
        assert_eq!(decide(LEFT_MOUSE_DOWN, 3, false), (Rewrite::To(OTHER_MOUSE_DOWN), true));
    }

    #[test]
    fn other_finger_counts_stay_left_clicks() {
        for fingers in [0, 1, 2, 4] {
            assert_eq!(decide(LEFT_MOUSE_DOWN, fingers, false), (Rewrite::Leave, false));
        }
    }

    #[test]
    fn drag_and_release_follow_the_press_not_the_fingers() {
        assert_eq!(decide(LEFT_MOUSE_DRAGGED, 0, true), (Rewrite::To(OTHER_MOUSE_DRAGGED), true));
        assert_eq!(decide(LEFT_MOUSE_UP, 1, true), (Rewrite::To(OTHER_MOUSE_UP), false));
    }

    #[test]
    fn a_quick_still_three_finger_touch_is_a_tap() {
        let mut g = None;
        assert!(!track(&mut g, 2, None, 0.0));
        assert!(!track(&mut g, 3, Some([0.5, 0.5]), 0.02));
        assert!(!track(&mut g, 3, Some([0.51, 0.5]), 0.08));
        assert!(track(&mut g, 0, None, 0.15));
    }

    #[test]
    fn slow_moving_or_four_finger_touches_are_not_taps() {
        let mut g = None;
        track(&mut g, 3, Some([0.5, 0.5]), 0.0);
        assert!(!track(&mut g, 0, None, 0.5), "too slow");
        track(&mut g, 3, Some([0.5, 0.5]), 0.0);
        track(&mut g, 3, Some([0.7, 0.5]), 0.1);
        assert!(!track(&mut g, 0, None, 0.15), "a swipe");
        track(&mut g, 3, Some([0.5, 0.5]), 0.0);
        track(&mut g, 4, None, 0.05);
        assert!(!track(&mut g, 0, None, 0.1), "four fingers");
    }

    #[test]
    fn a_touch_is_96_bytes() {
        assert_eq!(std::mem::size_of::<Touch>(), 96);
    }

    #[test]
    fn a_plain_drag_and_release_are_untouched() {
        assert_eq!(decide(LEFT_MOUSE_DRAGGED, 3, false), (Rewrite::Leave, false));
        assert_eq!(decide(LEFT_MOUSE_UP, 3, false), (Rewrite::Leave, false));
    }
}

//! One event tap shared by every tweak that watches or changes input, on a thread of its own
//! with its own run loop. With no tweak asking for events there is no tap and no thread.

use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::thread::JoinHandle;

/// Declares event type constants; the ones no feature uses yet are still part of the set.
macro_rules! event_types {
    ($($(#[$m:meta])* $name:ident = $value:literal),+ $(,)?) => {
        $($(#[$m])* #[allow(dead_code, reason = "the full set of event types the tweaks pick from")] pub const $name: u32 = $value;)+
    };
}

event_types! {
    LEFT_MOUSE_DOWN = 1,
    LEFT_MOUSE_UP = 2,
    RIGHT_MOUSE_DOWN = 3,
    RIGHT_MOUSE_UP = 4,
    MOUSE_MOVED = 5,
    LEFT_MOUSE_DRAGGED = 6,
    RIGHT_MOUSE_DRAGGED = 7,
    KEY_DOWN = 10,
    KEY_UP = 11,
    FLAGS_CHANGED = 12,
    SYSTEM_DEFINED = 14,
    SCROLL_WHEEL = 22,
    OTHER_MOUSE_DOWN = 25,
    OTHER_MOUSE_UP = 26,
    OTHER_MOUSE_DRAGGED = 27,
}

/// The mask bit that asks the tap for events of one type.
pub const fn bit(kind: u32) -> u64 {
    1 << kind
}

/// The event types that say the system turned the tap off.
const DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

type Callback = extern "C" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> *mut c_void;
type TimerCallback = extern "C" fn(*mut c_void, *mut c_void);

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, events: u64, callback: Callback, user: *mut c_void) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopCommonModes: *const c_void;
    fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: *mut c_void, order: isize) -> *mut c_void;
    fn CFMachPortInvalidate(port: *mut c_void);
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRemoveSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopAddTimer(run_loop: *mut c_void, timer: *mut c_void, mode: *const c_void);
    fn CFRunLoopRun();
    fn CFRunLoopStop(run_loop: *mut c_void);
    fn CFRunLoopTimerCreate(allocator: *const c_void, fire: f64, interval: f64, flags: u64, order: isize, callback: TimerCallback, context: *mut c_void) -> *mut c_void;
    fn CFAbsoluteTimeGetCurrent() -> f64;
    fn CFRelease(object: *const c_void);
}

/// A run loop the tap's thread owns, which `CFRunLoopStop` may be called on from any thread.
struct RunLoop(*mut c_void);
// SAFETY: a CFRunLoop may be stopped from any thread; this pointer is used for nothing else.
unsafe impl Send for RunLoop {}

struct Running {
    mask: u64,
    run_loop: RunLoop,
    thread: JoinHandle<()>,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
/// The tap's mach port, for the callback to turn it back on.
static PORT: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// Where the tap's thread says its run loop is running.
static READY: Mutex<Option<Sender<()>>> = Mutex::new(None);

/// Makes `mask` (see `bit`) the event types the tap watches. Zero ends it altogether: the tap
/// is invalidated and its thread exits. A different mask replaces the tap. The same mask does
/// nothing, so this is cheap to call again. Without the Accessibility permission the tap can't
/// be made, and the next call tries again. Says whether the tap is as asked: running, or not
/// wanted.
pub fn configure(mask: u64) -> bool {
    let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    if running.as_ref().map_or(0, |r| r.mask) == mask {
        return true;
    }
    if let Some(old) = running.take() {
        // SAFETY: the run loop belongs to a thread that is still in `CFRunLoopRun`, which is
        // only left after this stop (or, if the thread has gone, the stop does nothing).
        unsafe { CFRunLoopStop(old.run_loop.0) };
        let _ = old.thread.join();
    }
    if mask != 0 {
        *running = start(mask);
    }
    // Events went unseen while the old tap was down: forget any key or button held.
    interrupted();
    mask == 0 || running.is_some()
}

/// Presses and releases may have gone by unseen: every tweak forgets any key or button held.
fn interrupted() {
    super::super_key::interrupted();
    super::middle_click::interrupted();
    super::finder_keys::interrupted();
}

/// Starts the tap's thread, and waits until its run loop is running (or it couldn't make the tap).
fn start(mask: u64) -> Option<Running> {
    let (found, rx_found) = channel::<Option<RunLoop>>();
    let (ready, rx_ready) = channel::<()>();
    *READY.lock().unwrap_or_else(|e| e.into_inner()) = Some(ready);
    let thread = std::thread::Builder::new().name("velm-tweaks-tap".into()).spawn(move || run(mask, found)).ok()?;
    let Some(run_loop) = rx_found.recv().ok().flatten() else {
        let _ = thread.join();
        return None;
    };
    // The run loop is stopped only once it runs: a stop before then would be lost.
    let _ = rx_ready.recv();
    Some(Running { mask, run_loop, thread })
}

/// The tap's thread: makes the tap, runs until stopped, then takes the tap down.
fn run(mask: u64, found: Sender<Option<RunLoop>>) {
    // SAFETY: every call below is on this thread's own run loop and on the tap made here, which
    // is released before the thread ends; `callback` and `ready` outlive the run loop's use of them.
    unsafe {
        // kCGSessionEventTap, kCGHeadInsertEventTap, kCGEventTapOptionDefault.
        let port = CGEventTapCreate(1, 0, 0, mask, callback, std::ptr::null_mut());
        if port.is_null() {
            let _ = found.send(None);
            return;
        }
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), port, 0);
        let run_loop = CFRunLoopGetCurrent();
        CFRunLoopAddSource(run_loop, source, kCFRunLoopCommonModes);
        // Fires once the loop runs, to say it is safe to stop.
        let timer = CFRunLoopTimerCreate(std::ptr::null(), CFAbsoluteTimeGetCurrent(), 0.0, 0, 0, ready, std::ptr::null_mut());
        CFRunLoopAddTimer(run_loop, timer, kCFRunLoopCommonModes);
        PORT.store(port, Ordering::Release);
        CGEventTapEnable(port, true);
        let _ = found.send(Some(RunLoop(run_loop)));
        CFRunLoopRun();
        PORT.store(std::ptr::null_mut(), Ordering::Release);
        CGEventTapEnable(port, false);
        CFRunLoopRemoveSource(run_loop, source, kCFRunLoopCommonModes);
        CFMachPortInvalidate(port);
        CFRelease(timer);
        CFRelease(source);
        CFRelease(port);
    }
}

extern "C" fn ready(_timer: *mut c_void, _info: *mut c_void) {
    if let Some(tx) = READY.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = tx.send(());
    }
}

extern "C" fn callback(_proxy: *mut c_void, kind: u32, event: *mut c_void, _user: *mut c_void) -> *mut c_void {
    if kind == DISABLED_BY_TIMEOUT || kind == DISABLED_BY_USER_INPUT {
        let port = PORT.load(Ordering::Acquire);
        if !port.is_null() {
            // SAFETY: the port is the live tap's; it is cleared before the tap is released.
            unsafe { CGEventTapEnable(port, true) };
        }
        interrupted();
        // Cleaning mode has no state a missed event could leave wrong: a tap that was off lets
        // the keys through, and the overlay's Unlock button and its time limit still end it.
        return event;
    }
    // Cleaning mode first: while it is on, nothing after it should see the keys it swallows,
    // except that the super key must still hear it let go.
    if !(crate::toggles::cleaning::on_event(kind, event) && crate::toggles::cat::on_event(kind, event)) {
        super::super_key::swallowed(kind, event);
        return std::ptr::null_mut();
    }
    let keep = super::super_key::on_event(kind, event) && super::middle_click::on_event(kind, event) && super::dock_click::on_event(kind, event) && super::focus::on_event(kind, event) && super::finder_keys::on_event(kind, event);
    if keep { event } else { std::ptr::null_mut() }
}

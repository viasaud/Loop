//! The Accessibility API as the tweaks use it: owned elements that release themselves, a queue
//! for every call that waits on another app, and a tracker of which app is in front.

use crate::sys::{kCFBooleanFalse, kCFBooleanTrue, CFArrayGetCount, CFArrayGetValueAtIndex, CFEqual, CGEventGetFlags, CGEventSourceButtonState};
use super::tap::MODIFIERS;
use crate::sys::CFRelease;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};
use std::sync::atomic::{AtomicI32, AtomicU64, AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

/// How long one Accessibility call may wait for an app before it gives up, in seconds.
const MESSAGING_TIMEOUT: f32 = 0.25;
const UTF8: u32 = 0x0800_0100;
/// kAXValueTypeCGRect.
const VALUE_CG_RECT: u32 = 3;
/// kAXValueTypeCGPoint and kAXValueTypeCGSize.
const VALUE_CG_POINT: u32 = 1;
const VALUE_CG_SIZE: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[repr(C)]
struct Point {
    x: f64,
    y: f64,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateSystemWide() -> *const c_void;
    fn AXUIElementCreateApplication(pid: i32) -> *const c_void;
    fn AXUIElementCopyElementAtPosition(element: *const c_void, x: f32, y: f32, out: *mut *const c_void) -> i32;
    fn AXUIElementCopyAttributeValue(element: *const c_void, attribute: *const c_void, out: *mut *const c_void) -> i32;
    fn AXUIElementSetAttributeValue(element: *const c_void, attribute: *const c_void, value: *const c_void) -> i32;
    fn AXUIElementPerformAction(element: *const c_void, action: *const c_void) -> i32;
    fn AXUIElementCopyActionNames(element: *const c_void, out: *mut *const c_void) -> i32;
    fn AXUIElementGetPid(element: *const c_void, pid: *mut i32) -> i32;
    fn AXUIElementSetMessagingTimeout(element: *const c_void, seconds: f32) -> i32;
    fn AXUIElementGetTypeID() -> usize;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetValue(value: *const c_void, kind: u32, out: *mut c_void) -> bool;
    fn AXValueCreate(kind: u32, value: *const c_void) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRetain(object: *const c_void) -> *const c_void;
    fn CFGetTypeID(object: *const c_void) -> usize;
    fn CFStringCreateWithBytes(allocator: *const c_void, bytes: *const u8, len: isize, encoding: u32, external: bool) -> *const c_void;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetLength(string: *const c_void) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(string: *const c_void, buffer: *mut u8, size: isize, encoding: u32) -> bool;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(boolean: *const c_void) -> bool;
    fn CFArrayGetTypeID() -> usize;
    fn CFURLGetTypeID() -> usize;
    fn CFURLCopyFileSystemPath(url: *const c_void, style: isize) -> *const c_void;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventGetLocation(event: *mut c_void) -> Point;
}

/// Nanoseconds on a clock that only goes forward, never zero: zero can mean "never".
pub fn now_ns() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX - 1) + 1
}

/// Where the pointer was for `event`, in the same top-left space Accessibility uses.
/// `event` is the live event the tap's callback was given.
pub fn event_location(event: *mut c_void) -> (f64, f64) {
    // SAFETY: the callback hands a live event to its tweaks, and this only reads it.
    let p = unsafe { CGEventGetLocation(event) };
    (p.x, p.y)
}

/// Whether Shift, Control, Option or Command is held for `event`.
pub fn has_modifiers(event: *mut c_void) -> bool {
    // SAFETY: the callback hands a live event to its tweaks, and this only reads it.
    let flags = unsafe { CGEventGetFlags(event) };
    flags & MODIFIERS != 0
}

/// Whether the left, right or any other mouse button is held down.
pub fn any_button_down() -> bool {
    // SAFETY: only reads the combined session's button state; state 0 is that session.
    (0..3).any(|button| unsafe { CGEventSourceButtonState(0, button) })
}

/// The serial queue every Accessibility call runs on, made on first use. A hung app stalls
/// this queue for at most `MESSAGING_TIMEOUT` per call, never the input path or the main thread.
pub fn queue() -> &'static DispatchQueue {
    static QUEUE: OnceLock<DispatchRetained<DispatchQueue>> = OnceLock::new();
    QUEUE.get_or_init(|| DispatchQueue::new("palm.tweaks.accessibility", None))
}

/// The bundle identifier of the app with process `pid`.
pub fn bundle_id(pid: i32) -> Option<String> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?.bundleIdentifier().map(|s| s.to_string())
}

/// An owned CoreFoundation object, released when dropped.
struct Owned(*const c_void);

impl Owned {
    fn new(ptr: *const c_void) -> Option<Self> {
        (!ptr.is_null()).then_some(Self(ptr))
    }

    fn string(text: &str) -> Option<Self> {
        // SAFETY: the bytes are valid UTF-8 for the length given; the result is a new string.
        Self::new(unsafe { CFStringCreateWithBytes(null(), text.as_ptr(), text.len() as isize, UTF8, false) })
    }

    /// Whether this object is of the type `id` names.
    fn is(&self, id: usize) -> bool {
        // SAFETY: the pointer is a live CoreFoundation object.
        unsafe { CFGetTypeID(self.0) == id }
    }

    fn to_text(&self) -> Option<String> {
        // SAFETY: the type is checked first; the buffer is sized for the string's longest UTF-8 form.
        unsafe {
            if !self.is(CFStringGetTypeID()) {
                return None;
            }
            let size = CFStringGetMaximumSizeForEncoding(CFStringGetLength(self.0), UTF8) + 1;
            let mut buffer = vec![0u8; usize::try_from(size).ok()?];
            if !CFStringGetCString(self.0, buffer.as_mut_ptr(), size, UTF8) {
                return None;
            }
            let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
            buffer.truncate(end);
            String::from_utf8(buffer).ok()
        }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: this is the one owner of a +1 reference.
        unsafe { CFRelease(self.0) };
    }
}

/// An Accessibility element (a window, a Dock item, an app), released when dropped.
pub struct Element(*const c_void);

// SAFETY: an AXUIElementRef is an immutable, thread-safe CoreFoundation object.
unsafe impl Send for Element {}

impl Drop for Element {
    fn drop(&mut self) {
        // SAFETY: this is the one owner of a +1 reference.
        unsafe { CFRelease(self.0) };
    }
}

impl Element {
    /// Takes ownership of a +1 element and limits how long calls on it wait.
    fn wrap(ptr: *const c_void) -> Option<Self> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: the pointer is a live element, owned by the value made here.
        unsafe { AXUIElementSetMessagingTimeout(ptr, MESSAGING_TIMEOUT) };
        Some(Self(ptr))
    }

    pub fn system_wide() -> Option<Self> {
        // SAFETY: takes no arguments and returns a new element.
        Self::wrap(unsafe { AXUIElementCreateSystemWide() })
    }

    pub fn application(pid: i32) -> Option<Self> {
        // SAFETY: returns a new element for the process, whether or not it exists.
        Self::wrap(unsafe { AXUIElementCreateApplication(pid) })
    }

    /// The deepest element at `x`, `y` on screen. Meant for the system-wide element.
    pub fn at_position(&self, x: f64, y: f64) -> Option<Self> {
        let mut out = null();
        // SAFETY: `self` is live and `out` is a place for one new element.
        let error = unsafe { AXUIElementCopyElementAtPosition(self.0, x as f32, y as f32, &raw mut out) };
        if error != 0 { None } else { Self::wrap(out) }
    }

    fn copy(&self, attribute: &str) -> Option<Owned> {
        let name = Owned::string(attribute)?;
        let mut out = null();
        // SAFETY: `self` and the name are live; `out` is a place for one new value.
        let error = unsafe { AXUIElementCopyAttributeValue(self.0, name.0, &raw mut out) };
        if error != 0 { None } else { Owned::new(out) }
    }

    pub fn string(&self, attribute: &str) -> Option<String> {
        self.copy(attribute)?.to_text()
    }

    pub fn element(&self, attribute: &str) -> Option<Self> {
        let value = self.copy(attribute)?;
        // SAFETY: only a value of the element type is taken, and retained as the new owner.
        unsafe {
            if !value.is(AXUIElementGetTypeID()) {
                return None;
            }
            Self::wrap(CFRetain(value.0))
        }
    }

    /// The elements an attribute such as `AXWindows` lists, in the order the app gives them.
    pub fn elements(&self, attribute: &str) -> Vec<Self> {
        let Some(list) = self.copy(attribute) else { return Vec::new() };
        // SAFETY: only an array is read, within its count; each element is retained for its new owner.
        unsafe {
            if !list.is(CFArrayGetTypeID()) {
                return Vec::new();
            }
            (0..CFArrayGetCount(list.0))
                .filter_map(|i| {
                    let item = CFArrayGetValueAtIndex(list.0, i);
                    (CFGetTypeID(item) == AXUIElementGetTypeID()).then(|| Self::wrap(CFRetain(item))).flatten()
                })
                .collect()
        }
    }

    pub fn bool(&self, attribute: &str) -> Option<bool> {
        let value = self.copy(attribute)?;
        // SAFETY: only a boolean is read.
        unsafe { value.is(CFBooleanGetTypeID()).then(|| CFBooleanGetValue(value.0)) }
    }

    /// An attribute that is a file URL, as its path.
    pub fn path(&self, attribute: &str) -> Option<String> {
        let value = self.copy(attribute)?;
        // SAFETY: only a URL is converted, to a new string that `Owned` releases. Style 0 is POSIX.
        unsafe {
            if !value.is(CFURLGetTypeID()) {
                return None;
            }
            Owned::new(CFURLCopyFileSystemPath(value.0, 0))?.to_text()
        }
    }

    pub fn frame(&self) -> Option<Rect> {
        let value = self.copy("AXFrame")?;
        let mut rect = Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 };
        // SAFETY: only an AXValue is read, into a rectangle the size it is asked for.
        let ok = unsafe { value.is(AXValueGetTypeID()) && AXValueGetValue(value.0, VALUE_CG_RECT, (&raw mut rect).cast()) };
        ok.then_some(rect)
    }

    /// Moves the window (`AXPosition`, from the desktop's top left) and says whether the app took it.
    pub fn set_position(&self, x: f64, y: f64) -> bool {
        let p = Point { x, y };
        self.set_value("AXPosition", VALUE_CG_POINT, (&raw const p).cast())
    }

    /// Resizes the window (`AXSize`) and says whether the app took it.
    pub fn set_size(&self, w: f64, h: f64) -> bool {
        let p = Point { x: w, y: h };
        self.set_value("AXSize", VALUE_CG_SIZE, (&raw const p).cast())
    }

    fn set_value(&self, attribute: &str, kind: u32, value: *const c_void) -> bool {
        let Some(name) = Owned::string(attribute) else { return false };
        // SAFETY: `value` points at two doubles, as a point and a size are; the AXValue made from
        // it is released after the call.
        unsafe {
            let Some(packed) = Owned::new(AXValueCreate(kind, value)) else { return false };
            AXUIElementSetAttributeValue(self.0, name.0, packed.0) == 0
        }
    }

    /// Another reference to the same element.
    pub fn duplicate(&self) -> Self {
        // SAFETY: `self` is live; the retain is the new value's to release.
        Self(unsafe { CFRetain(self.0) })
    }

    pub fn set_bool(&self, attribute: &str, on: bool) -> bool {
        let Some(name) = Owned::string(attribute) else { return false };
        // SAFETY: the name is live and the value is one of CoreFoundation's immortal booleans.
        unsafe { AXUIElementSetAttributeValue(self.0, name.0, if on { kCFBooleanTrue } else { kCFBooleanFalse }) == 0 }
    }

    pub fn raise(&self) -> bool {
        self.perform("AXRaise")
    }

    /// The names of the actions the element offers, such as "Name:Close\nTarget:0x0\nSelector:(null)".
    pub fn actions(&self) -> Vec<String> {
        let mut out = null();
        // SAFETY: `self` is live and `out` is a place for one new array.
        if unsafe { AXUIElementCopyActionNames(self.0, &raw mut out) } != 0 {
            return Vec::new();
        }
        let Some(list) = Owned::new(out) else { return Vec::new() };
        // SAFETY: only an array is read, within its count; each string is borrowed from it.
        unsafe {
            if !list.is(CFArrayGetTypeID()) {
                return Vec::new();
            }
            (0..CFArrayGetCount(list.0))
                .filter_map(|i| {
                    let item = CFRetain(CFArrayGetValueAtIndex(list.0, i));
                    Owned::new(item)?.to_text()
                })
                .collect()
        }
    }

    /// Performs one of the actions `actions` lists, by its full name.
    pub fn perform(&self, action: &str) -> bool {
        let Some(action) = Owned::string(action) else { return false };
        // SAFETY: both are live.
        unsafe { AXUIElementPerformAction(self.0, action.0) == 0 }
    }

    pub fn pid(&self) -> Option<i32> {
        let mut pid = 0;
        // SAFETY: `self` is live and `pid` is a place for one number.
        (unsafe { AXUIElementGetPid(self.0, &raw mut pid) } == 0).then_some(pid)
    }

    /// Whether both are the same element of the same app.
    pub fn same(&self, other: &Self) -> bool {
        // SAFETY: both are live.
        unsafe { CFEqual(self.0, other.0) }
    }
}

// Which app is in front, learned from NSWorkspace rather than asked for on every event.

static FRONT_PID: AtomicI32 = AtomicI32::new(0);
static ACTIVATED_PID: AtomicI32 = AtomicI32::new(0);
static ACTIVATED_AT: AtomicU64 = AtomicU64::new(0);
/// The tweaks that want `FRONT_PID` kept, one bit each.
static WATCHERS: AtomicU8 = AtomicU8::new(0);

thread_local! {
    /// The workspace's observer token, while anything watches. Main thread only.
    static OBSERVER: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// The app that was in front at the last activation seen. Zero before the tracker runs.
pub fn front_pid() -> i32 {
    FRONT_PID.load(Ordering::Relaxed)
}

/// The app last activated and when (`now_ns`; zero for never).
pub fn last_activation() -> (i32, u64) {
    (ACTIVATED_PID.load(Ordering::Relaxed), ACTIVATED_AT.load(Ordering::Relaxed))
}

fn workspace_center() -> (Retained<AnyObject>, Retained<AnyObject>) {
    // SAFETY: both are plain accessors on AppKit's shared objects.
    unsafe {
        let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        let center: Retained<AnyObject> = msg_send![&*workspace, notificationCenter];
        (workspace, center)
    }
}

/// Starts or stops watching for the front app on behalf of the tweak holding `bit`. The
/// observer exists only while some tweak watches. Main thread only.
pub fn track_front(bit: u8, on: bool) {
    let before = WATCHERS.load(Ordering::Relaxed);
    let after = if on { before | bit } else { before & !bit };
    WATCHERS.store(after, Ordering::Relaxed);
    if (before == 0) == (after == 0) {
        return;
    }
    let (workspace, center) = workspace_center();
    if after == 0 {
        if let Some(token) = OBSERVER.with(|o| o.borrow_mut().take()) {
            // SAFETY: the token came from `addObserverForName` on this same center.
            unsafe { let _: () = msg_send![&*center, removeObserver: &*token]; }
        }
        return;
    }
    // SAFETY: a plain accessor on the shared workspace.
    let front: Option<Retained<AnyObject>> = unsafe { msg_send![&*workspace, frontmostApplication] };
    if let Some(app) = front {
        // SAFETY: the app is an NSRunningApplication.
        FRONT_PID.store(unsafe { msg_send![&*app, processIdentifier] }, Ordering::Relaxed);
    }
    let name = NSString::from_str("NSWorkspaceDidActivateApplicationNotification");
    let key = NSString::from_str("NSWorkspaceApplicationKey");
    let block = block2::RcBlock::new(move |note: NonNull<AnyObject>| {
        // SAFETY: the notification is live for the call; its user info holds the activated app.
        unsafe {
            let info: Option<Retained<AnyObject>> = msg_send![note.as_ref(), userInfo];
            let app: Option<Retained<AnyObject>> = info.and_then(|i| msg_send![&*i, objectForKey: &*key]);
            if let Some(app) = app {
                let pid: i32 = msg_send![&*app, processIdentifier];
                FRONT_PID.store(pid, Ordering::Relaxed);
                ACTIVATED_PID.store(pid, Ordering::Relaxed);
                ACTIVATED_AT.store(now_ns(), Ordering::Relaxed);
            }
        }
    });
    // SAFETY: a nil queue runs the block where the notification is posted; the token is kept
    // until `removeObserver`, and the block is copied by the center.
    let token: Retained<AnyObject> = unsafe {
        msg_send![&*center, addObserverForName: &*name, object: null_mut::<AnyObject>(), queue: null_mut::<AnyObject>(), usingBlock: &*block]
    };
    OBSERVER.with(|o| *o.borrow_mut() = Some(token));
}

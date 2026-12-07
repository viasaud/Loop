//! Pastes the clipboard as plain text with a shortcut of its own (⇧⌥⌘V).
//!
//! The shortcut swaps the clipboard for its text alone, presses ⌘V (which needs Accessibility),
//! and half a second later puts the original contents back, unless something was copied since.

use super::settings::Tweaks;
use crate::{app::dispatch_after, hotkey};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
use objc2_foundation::NSArray;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;

const HOTKEY_ID: u32 = 2;
const V_KEY: u32 = 9;
/// Carbon's shift (0x0200), option (0x0800) and command (0x0100) bits.
const MODIFIERS: u32 = 0x0200 | 0x0800 | 0x0100;
const COMMAND_FLAG: u64 = 0x0010_0000;
const PRIVATE_SOURCE: i32 = -1;
/// kCGSessionEventTap: posted as the session sees it, past the hardware's own modifier state.
const SESSION_TAP: u32 = 1;
const RESTORE_AFTER: f64 = 0.5;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceCreate(state: i32) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(source: *mut c_void, key: u16, down: bool) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    fn NSBeep();
}

thread_local! {
    static REGISTERED: Cell<bool> = const { Cell::new(false) };
    /// The clipboard to put back, with the change count of the plain text standing in for it.
    static SAVED: RefCell<Option<(isize, Retained<NSArray<NSPasteboardItem>>)>> = const { RefCell::new(None) };
}

pub fn set(t: &Tweaks, trusted: bool) {
    // Registering needs no permission, but pressing ⌘V does, so the shortcut is held back
    // until Accessibility is granted.
    let want = t.paste_plain && trusted;
    if REGISTERED.with(Cell::get) == want {
        return;
    }
    if want {
        // A shortcut another app holds stays unregistered, so the next apply tries again.
        REGISTERED.with(|r| r.set(hotkey::register(HOTKEY_ID, V_KEY, MODIFIERS, pressed)));
    } else {
        hotkey::unregister(HOTKEY_ID);
        REGISTERED.with(|r| r.set(false));
    }
}

/// Whether a paste is waiting to put the clipboard back, which nothing else should change.
pub fn pending() -> bool {
    SAVED.with(|s| s.borrow().is_some())
}

pub fn shutdown() {
    if REGISTERED.with(|r| r.replace(false)) {
        hotkey::unregister(HOTKEY_ID);
    }
}

fn pressed() {
    // A paste still waiting for its restore keeps the first clipboard; ignore a second press.
    if pending() {
        return;
    }
    let pb = NSPasteboard::generalPasteboard();
    // SAFETY: NSPasteboardTypeString is a constant AppKit provides.
    let Some(text) = pb.stringForType(unsafe { NSPasteboardTypeString }) else {
        // SAFETY: takes no arguments.
        unsafe { NSBeep() };
        return;
    };
    let saved = snapshot(&pb);
    pb.clearContents();
    // SAFETY: the type constant is AppKit's own.
    unsafe { pb.setString_forType(&text, NSPasteboardTypeString) };
    SAVED.with(|s| *s.borrow_mut() = Some((pb.changeCount(), saved)));
    press_command_v();
    dispatch_after(RESTORE_AFTER, restore);
}

/// A deep copy of everything on the clipboard: every item, every type's data.
fn snapshot(pb: &NSPasteboard) -> Retained<NSArray<NSPasteboardItem>> {
    let copies: Vec<Retained<NSPasteboardItem>> = pb
        .pasteboardItems()
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let copy = NSPasteboardItem::new();
                    for ty in item.types().iter() {
                        if let Some(data) = item.dataForType(&ty) {
                            copy.setData_forType(&data, &ty);
                        }
                    }
                    copy
                })
                .collect()
        })
        .unwrap_or_default();
    NSArray::from_retained_slice(&copies)
}

/// Puts the clipboard back, unless the user copied something in the meantime.
fn restore() {
    let Some((count, items)) = SAVED.with(|s| s.borrow_mut().take()) else { return };
    let pb = NSPasteboard::generalPasteboard();
    if pb.changeCount() != count {
        return;
    }
    pb.clearContents();
    let writers: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = items.iter().map(ProtocolObject::from_retained).collect();
    pb.writeObjects(&NSArray::from_retained_slice(&writers));
}

fn press_command_v() {
    // SAFETY: the source and events are created, used and released here; a private source keeps
    // modifier keys still held down (the shortcut's own) out of the pasted key press.
    unsafe {
        let source = CGEventSourceCreate(PRIVATE_SOURCE);
        for down in [true, false] {
            let event = CGEventCreateKeyboardEvent(source, V_KEY as u16, down);
            if event.is_null() {
                continue;
            }
            CGEventSetFlags(event, COMMAND_FLAG);
            CGEventPost(SESSION_TAP, event);
            CFRelease(event);
        }
        if !source.is_null() {
            CFRelease(source);
        }
    }
}

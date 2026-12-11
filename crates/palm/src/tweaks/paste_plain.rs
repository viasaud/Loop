//! Pastes the clipboard as plain text with a shortcut of its own (⇧⌥⌘V).
//!
//! The shortcut swaps the clipboard for its text alone, presses ⌘V (which needs Accessibility),
//! and a moment later puts the original contents back, unless something else was copied since.

use super::settings::{Tweak, Tweaks};
use super::tap::{post_key, COMMAND};
use crate::{app::dispatch_after, hotkey};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
use objc2_foundation::NSArray;
use std::cell::{Cell, RefCell};

const HOTKEY_ID: u32 = 2;
const V_KEY: u32 = 9;
/// Carbon's shift (0x0200), option (0x0800) and command (0x0100) bits.
const MODIFIERS: u32 = 0x0200 | 0x0800 | 0x0100;
/// Long enough for a slow target (an Electron app) to have read the plain text by then.
const RESTORE_AFTER: f64 = 1.5;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    fn NSBeep();
}

thread_local! {
    static REGISTERED: Cell<bool> = const { Cell::new(false) };
    /// The clipboard to put back, with the change count and text of the plain stand-in for it.
    static SAVED: RefCell<Option<(isize, String, Retained<NSArray<NSPasteboardItem>>)>> = const { RefCell::new(None) };
}

pub fn set(t: &Tweaks, trusted: bool) {
    // Registering needs no permission, but pressing ⌘V does, so the shortcut is held back
    // until Accessibility is granted.
    let want = t.has(Tweak::PastePlain) && trusted;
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
    SAVED.with(|s| *s.borrow_mut() = Some((pb.changeCount(), text.to_string(), saved)));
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
                    for ty in &item.types() {
                        if let Some(data) = item.dataForType(&ty) {
                            copy.setData_forType(&data, &ty);
                        } else if let Some(list) = item.propertyListForType(&ty) {
                            // A type with no data (a property list) is kept as one, not dropped.
                            // SAFETY: the list came from this pasteboard item for this type.
                            unsafe { copy.setPropertyList_forType(&list, &ty) };
                        }
                    }
                    copy
                })
                .collect()
        })
        .unwrap_or_default();
    NSArray::from_retained_slice(&copies)
}

/// Whether the clipboard is still ours to put back over: untouched since the write, or (a
/// clipboard manager re-writing what it saw) still holding the very text written.
fn still_ours(count_moved: bool, now: Option<&str>, written: &str) -> bool {
    !count_moved || now == Some(written)
}

/// Puts the clipboard back, unless the user copied something else in the meantime.
fn restore() {
    let Some((count, written, items)) = SAVED.with(|s| s.borrow_mut().take()) else { return };
    let pb = NSPasteboard::generalPasteboard();
    // SAFETY: NSPasteboardTypeString is a constant AppKit provides.
    let now = (pb.changeCount() != count).then(|| pb.stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string()));
    if !still_ours(now.is_some(), now.flatten().as_deref(), &written) {
        return;
    }
    pb.clearContents();
    let writers: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = items.iter().map(ProtocolObject::from_retained).collect();
    pb.writeObjects(&NSArray::from_retained_slice(&writers));
}

fn press_command_v() {
    // A private source keeps modifier keys still held down (the shortcut's own) out of the pasted
    // key press; no tap ignores these, so they carry no mark.
    for down in [true, false] {
        post_key(i64::from(V_KEY), COMMAND, down, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::still_ours;

    #[test]
    fn restores_when_untouched_or_rewritten_to_the_same_text() {
        assert!(still_ours(false, None, "a"));
        assert!(still_ours(true, Some("a"), "a"));
    }

    #[test]
    fn leaves_a_newer_copy_alone() {
        assert!(!still_ours(true, Some("b"), "a"));
        assert!(!still_ours(true, None, "a"));
    }
}

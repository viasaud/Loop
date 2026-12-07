//! Alerts that ask or tell: confirming an action, saying macOS refused, and the administrator
//! password asked for in Velm's own window. Each runs a nested event loop, so each is shown
//! with the app free (`run_free`) and the views keep drawing.

use super::{post, run_free, App};
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSApplication, NSSecureTextField};
use objc2_foundation::{ns_string, MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

/// A request to act, held until the person confirms it.
pub struct Pending {
    pub title: String,
    pub message: String,
    pub confirm: String,
    pub destructive: bool,
    /// Returns false when macOS refused.
    pub perform: Box<dyn FnOnce() -> bool>,
}

const REFUSED: &str = "macOS didn't allow that. Velm needs administrator rights to control processes that belong to the system or another user.";

/// Asks, then acts; says so if macOS refuses.
pub fn ask(p: Pending) {
    run_free(move || {
        if confirm(&p.title, &p.message, &p.confirm, p.destructive) && !(p.perform)() {
            notice("Couldn't do that", REFUSED);
        }
        post(App::refresh);
    });
}

/// Acts at once, with no question; says so if macOS refuses.
pub fn act(p: Pending) {
    if !(p.perform)() {
        run_free(|| notice("Couldn't do that", REFUSED));
    }
    post(App::refresh);
}

pub fn notice(title: &str, message: &str) {
    alert(title, message).runModal();
}

/// An alert saying `title`, then `message` under it. Main thread only.
fn alert(title: &str, message: &str) -> Retained<NSAlert> {
    let alert = NSAlert::new(MainThreadMarker::new().unwrap());
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    alert
}

/// Asks before doing something that cannot be undone. Returns true for the confirming button.
fn confirm(message: &str, info: &str, confirm_title: &str, destructive: bool) -> bool {
    let alert = alert(message, info);
    let ok = alert.addButtonWithTitle(&NSString::from_str(confirm_title));
    ok.setHasDestructiveAction(destructive);
    alert.addButtonWithTitle(ns_string!("Cancel"));
    alert.runModal() == NSAlertFirstButtonReturn
}

/// Asks before doing something that cannot be undone, once the app is free to, then does it.
pub fn confirm_then(title: &str, message: &str, button: &'static str, then: impl FnOnce(&mut App) + 'static) {
    let (title, message) = (title.to_string(), message.to_string());
    run_free(move || {
        if confirm(&title, &message, button, true) {
            post(then);
        }
    });
}

/// Asks for the administrator password in Velm's own window, from any thread: an alert with a
/// secure field. None when the person cancels. The password is handed straight
/// back and never kept.
pub fn ask_password(title: &str, message: &str, wrong: bool) -> Option<String> {
    let (title, message) = (title.to_string(), message.to_string());
    let answer = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let slot = answer.clone();
    let ask = move || {
        let mtm = MainThreadMarker::new().unwrap();
        let info = if wrong { format!("That password didn't work. {message}") } else { message };
        let alert = alert(&title, &info);
        alert.addButtonWithTitle(ns_string!("OK"));
        alert.addButtonWithTitle(ns_string!("Cancel"));
        let field = NSSecureTextField::initWithFrame(NSSecureTextField::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 24.0)));
        field.setPlaceholderString(Some(ns_string!("Password")));
        alert.setAccessoryView(Some(&field));
        alert.window().setInitialFirstResponder(Some(&field));
        NSApplication::sharedApplication(mtm).activate();
        if alert.runModal() == NSAlertFirstButtonReturn {
            let typed = field.stringValue().to_string();
            field.setStringValue(ns_string!(""));
            *slot.lock().unwrap() = Some(typed);
        }
    };
    if MainThreadMarker::new().is_some() {
        ask();
    } else {
        dispatch2::DispatchQueue::main().exec_sync(ask);
    }
    answer.lock().unwrap().take()
}

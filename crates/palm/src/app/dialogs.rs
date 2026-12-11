//! Alerts that ask or tell: confirming an action and saying macOS refused. Each runs a nested
//! event loop, so each is shown with the app free (`run_free`) and the views keep drawing.

use super::{post, run_free, App};
use objc2::rc::Retained;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn};
use objc2_foundation::{ns_string, NSString};

/// A request to act, held until the person confirms it.
pub struct Pending {
    pub title: String,
    pub message: String,
    pub confirm: String,
    pub destructive: bool,
    /// Returns false when macOS refused.
    pub perform: Box<dyn FnOnce() -> bool>,
}

const REFUSED: &str = "macOS didn't allow that. Palm needs administrator rights to control processes that belong to the system or another user.";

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
    let alert = NSAlert::new(super::mtm());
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

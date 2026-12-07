//! Clear Notifications: presses the "Clear All" or "Close" button of every notification that
//! Notification Center shows, through Accessibility. It needs the Accessibility permission, asked
//! for when the toggle is used. The buttons are found by their English action names.

use crate::tweaks::ax::Element;
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;

const CENTER: &str = "com.apple.notificationcenterui";
/// What Notification Center calls its notifications and the stacks that hold them.
const NOTIFICATION: [&str; 2] = ["AXNotificationCenterAlert", "AXNotificationCenterBanner"];
const STACK: [&str; 2] = ["AXNotificationCenterAlertStack", "AXNotificationCenterBannerStack"];
/// The most buttons pressed in one go, and how deep the search goes into the windows.
const MOST_PRESSES: usize = 50;
const MAX_DEPTH: usize = 12;
/// How long Notification Center is given to redraw after a press.
const SETTLE: Duration = Duration::from_millis(250);
/// Whether a sweep is going, so a press while it runs does nothing.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Clears the notifications, on the Accessibility queue; with none showing, it quietly does
/// nothing. Main thread.
pub fn clear() {
    if !crate::tweaks::trusted() {
        crate::tweaks::request_trust();
        return;
    }
    if BUSY.swap(true, SeqCst) {
        return;
    }
    crate::tweaks::ax::queue().exec_async(|| sweep(0));
}

/// Presses one button, since each press redraws the list, then comes back after it has settled.
/// `pressed` is how many it has pressed so far. On the Accessibility queue.
fn sweep(pressed: usize) {
    if pressed < MOST_PRESSES
        && press_one()
        && let Ok(when) = dispatch2::DispatchTime::try_from(SETTLE)
        && crate::tweaks::ax::queue().after(when, move || sweep(pressed + 1)).is_ok()
    {
        return;
    }
    BUSY.store(false, SeqCst);
}

/// Presses the button of the first notification showing; false if there is none.
fn press_one() -> bool {
    let Some(pid) = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(CENTER)).firstObject().map(|a| a.processIdentifier()) else { return false };
    let Some(center) = Element::application(pid) else { return false };
    center.elements("AXWindows").iter().any(|w| press_first(w, 0))
}

/// Presses the button of the first notification or stack under `node`; false if there is none.
fn press_first(node: &Element, depth: usize) -> bool {
    if let Some(subrole) = node.string("AXSubrole") {
        let wanted = if STACK.contains(&subrole.as_str()) {
            Some("Clear All")
        } else if NOTIFICATION.contains(&subrole.as_str()) {
            Some("Close")
        } else {
            None
        };
        let action = wanted.and_then(|w| node.actions().into_iter().find(|a| a.lines().next().is_some_and(|l| l.strip_prefix("Name:") == Some(w))));
        if let Some(action) = action {
            return node.perform(&action);
        }
    }
    depth < MAX_DEPTH && node.elements("AXChildren").iter().any(|child| press_first(child, depth + 1))
}

//! Clear Notifications: presses the "Clear All" or "Close" button of every notification that
//! Notification Center shows, through Accessibility. It needs the Accessibility permission, asked
//! for when the toggle is used. The buttons are found by their English action names.

use crate::tweaks::ax::Element;
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;
use std::sync::atomic::AtomicBool;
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

/// Clears the notifications, on a thread of its own; with none showing, it quietly does
/// nothing. Main thread.
pub fn clear() {
    if !crate::tweaks::trusted() {
        crate::tweaks::request_trust();
        return;
    }
    static BUSY: AtomicBool = AtomicBool::new(false);
    super::job_once(&BUSY, sweep, |_, _| {});
}

/// Presses the buttons one at a time, since each press redraws the list. Returns how many.
fn sweep() -> usize {
    let Some(pid) = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(CENTER)).firstObject().map(|a| a.processIdentifier()) else { return 0 };
    let Some(center) = Element::application(pid) else { return 0 };
    let mut pressed = 0;
    while pressed < MOST_PRESSES && center.elements("AXWindows").iter().any(|w| press_first(w, 0)) {
        pressed += 1;
        std::thread::sleep(SETTLE);
    }
    pressed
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

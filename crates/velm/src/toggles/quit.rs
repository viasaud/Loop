//! Asks every open app to quit, leaving Velm and Finder.

use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};

const FINDER: &str = "com.apple.finder";

/// Asks each regular app to quit, at once. An app with unsaved changes asks the person
/// first, as it does for ⌘Q; none is forced. Main thread.
pub fn quit_all() {
    crate::app::run_free(|| {
        let me = std::process::id() as i32;
        for app in NSWorkspace::sharedWorkspace().runningApplications() {
            let finder = app.bundleIdentifier().is_some_and(|b| b.to_string() == FINDER);
            if app.activationPolicy() == NSApplicationActivationPolicy::Regular && app.processIdentifier() != me && !finder {
                app.terminate();
            }
        }
    });
}

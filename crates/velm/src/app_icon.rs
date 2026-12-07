//! The app icon is the bundle's own (Resources/AppIcon.icon). Earlier versions let people pick
//! another and put it on Velm.app as a custom icon; this takes that custom icon off.

use objc2_app_kit::{NSWorkspace, NSWorkspaceIconCreationOptions};
use objc2_foundation::{NSString, NSUserDefaults};

/// Takes off the custom icon an earlier version put on Velm.app (an `Icon\r` file in the bundle)
/// and forgets the settings that chose it.
pub fn clear_custom() {
    let defaults = NSUserDefaults::standardUserDefaults();
    for key in ["appIcon", "appIconOnBundle"] {
        defaults.removeObjectForKey(&NSString::from_str(key));
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(app) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) else { return };
    if app.extension().is_some_and(|e| e == "app") && app.join("Icon\r").exists() {
        let path = NSString::from_str(&app.display().to_string());
        NSWorkspace::sharedWorkspace().setIcon_forFile_options(None, &path, NSWorkspaceIconCreationOptions(0));
    }
}

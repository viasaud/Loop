//! Finder's two display preferences, hidden files and the Desktop's icons, in Finder's own
//! preferences. Finder reads them at launch, so a change relaunches it.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::msg_send;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSNumber, NSString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Finder's bundle identifier, which is also its preferences domain.
pub const BUNDLE: &str = "com.apple.finder";
const SHOW_ALL: &str = "AppleShowAllFiles";
const DESKTOP: &str = "CreateDesktop";
const COLUMN_AUTO_SIZING: &str = "_FXEnableColumnAutoSizing";

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFPreferencesCopyAppValue(key: *const NSString, app: *const NSString) -> *mut AnyObject;
    fn CFPreferencesSetAppValue(key: *const NSString, value: *const AnyObject, app: *const NSString);
    fn CFPreferencesAppSynchronize(app: *const NSString) -> bool;
}

/// A Finder preference as a flag, or `default` when Finder has never been given one.
fn read(key: &str, default: bool) -> bool {
    let (key, domain) = (NSString::from_str(key), NSString::from_str(BUNDLE));
    // SAFETY: an NSString is a CFString, the type both arguments are; the call returns an owned
    // property-list object or null. Synchronizing first picks up changes Finder or `defaults` made.
    let value = unsafe {
        CFPreferencesAppSynchronize(&raw const *domain);
        Retained::from_raw(CFPreferencesCopyAppValue(&raw const *key, &raw const *domain))
    };
    // A boolean or a number, or text like "YES" that an older Finder wrote: all answer `boolValue`.
    // SAFETY: the object is an NSNumber (a CFBoolean is one) or an NSString, both of which have `boolValue`.
    value.map_or(default, |v| unsafe { msg_send![&*v, boolValue] })
}

fn write(key: &str, on: bool) {
    let (key, domain) = (NSString::from_str(key), NSString::from_str(BUNDLE));
    let value = NSNumber::numberWithBool(on);
    // SAFETY: the key and domain are CFStrings and the NSNumber is the CFBoolean the preference
    // holds; both calls retain what they keep.
    unsafe {
        CFPreferencesSetAppValue(&raw const *key, Retained::as_ptr(&value).cast::<AnyObject>(), &raw const *domain);
        CFPreferencesAppSynchronize(&raw const *domain);
    }
}

pub fn hidden_files() -> bool {
    read(SHOW_ALL, false)
}

pub fn desktop_icons_hidden() -> bool {
    !read(DESKTOP, true)
}

pub fn set_hidden_files(on: bool) {
    write(SHOW_ALL, on);
    relaunch_finder();
}

pub fn set_desktop_icons_hidden(hidden: bool) {
    write(DESKTOP, !hidden);
    relaunch_finder();
}

/// Whether Finder's Columns view sizes each column to its longest filename.
pub fn column_auto_sizing() -> bool {
    read(COLUMN_AUTO_SIZING, false)
}

pub fn set_column_auto_sizing(on: bool) {
    write(COLUMN_AUTO_SIZING, on);
    relaunch_finder();
}

/// Asks Finder to quit, waits for it to, and opens it again. Finder is never forced: one busy
/// copying files may decline, and then the change shows the next time Finder starts. Main
/// thread; the wait is on another.
fn relaunch_finder() {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.load(Ordering::SeqCst) {
        return;
    }
    let pids: Vec<i32> = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(BUNDLE))
        .iter()
        .map(|app| {
            app.terminate();
            app.processIdentifier()
        })
        .collect();
    super::job_once(
        &BUSY,
        move || {
            let started = Instant::now();
            while pids.iter().any(|p| NSRunningApplication::runningApplicationWithProcessIdentifier(*p).is_some_and(|a| !a.isTerminated())) {
                if started.elapsed() > Duration::from_secs(5) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        },
        |_, ()| {
            let workspace = NSWorkspace::sharedWorkspace();
            if let Some(url) = workspace.URLForApplicationWithBundleIdentifier(&NSString::from_str(BUNDLE)) {
                workspace.openApplicationAtURL_configuration_completionHandler(&url, &NSWorkspaceOpenConfiguration::configuration(), None);
            }
        },
    );
}

thread_local! {
    /// What the last `fit_columns` wanted; unknown before the first.
    static WANTED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// The Fit Columns tweak: Finder reads `_FXEnableColumnAutoSizing` when it starts, so a change
/// relaunches it like the toggles above. Main thread only. Finder is left alone unless its
/// preference differs from the choice, and at launch with the tweak off it isn't even looked at.
pub fn fit_columns(want: bool) {
    let before = WANTED.with(|w| w.replace(Some(want)));
    if before == Some(want) || (before.is_none() && !want) {
        return;
    }
    if column_auto_sizing() != want {
        set_column_auto_sizing(want);
    }
}

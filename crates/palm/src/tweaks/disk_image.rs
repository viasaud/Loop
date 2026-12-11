//! Offers to install an app from a disk image the person just opened, and to trash the download
//! after. While on, Palm watches for volumes being mounted; for one that is a disk image holding
//! a single app, it asks, copies the app to Applications, ejects the image and (if allowed)
//! moves the downloaded file to the Trash. Nothing runs while the tweak is off.
//!
//! Threads: the notification and the alerts run on the main thread; `hdiutil`, the folder
//! listing and the copy run on short-lived job threads.

use super::settings::{Tweak, Tweaks};
use crate::app::{job, run_free};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSApplication, NSWorkspace, NSWorkspaceDidMountNotification, NSWorkspaceDidUnmountNotification, NSWorkspaceVolumeURLKey};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSArray, NSData, NSDictionary, NSFileManager, NSNotification, NSNumber, NSObjectProtocol, NSOperationQueue, NSPropertyListMutabilityOptions,
    NSPropertyListSerialization, NSString, NSURL, NSURLVolumeIsBrowsableKey,
};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::Path;
use std::ptr::NonNull;

/// The two observers, alive only while the tweak is on.
struct Watch {
    mount: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    unmount: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
    /// Volumes already looked at while they stay mounted, so one is offered once.
    static SEEN: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// Whether to trash a download from Downloads after installing from it.
    static TRASH: Cell<bool> = const { Cell::new(true) };
}

/// Brings the observers in line with the setting. Main thread only; cheap and repeatable.
pub fn set(t: &Tweaks) {
    TRASH.with(|c| c.set(t.has(Tweak::DmgTrashDownload)));
    let on = WATCH.with(|w| w.borrow().is_some());
    if t.has(Tweak::DmgInstaller) && !on {
        start();
    } else if !t.has(Tweak::DmgInstaller) && on {
        stop();
    }
}

fn stop() {
    if let Some(w) = WATCH.with(|w| w.borrow_mut().take()) {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        // SAFETY: the observers were added to this centre and are removed once, here.
        unsafe {
            center.removeObserver(w.mount.as_ref());
            center.removeObserver(w.unmount.as_ref());
        }
    }
    SEEN.with(|s| s.borrow_mut().clear());
}

fn start() {
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    let queue = NSOperationQueue::mainQueue();
    let mounted = RcBlock::new(|n: NonNull<NSNotification>| {
        // SAFETY: the notification is valid for the duration of the callback.
        if let Some(path) = unsafe { volume_path(n.as_ref()) } {
            on_mount(path);
        }
    });
    let unmounted = RcBlock::new(|n: NonNull<NSNotification>| {
        // SAFETY: as above.
        if let Some(path) = unsafe { volume_path(n.as_ref()) } {
            SEEN.with(|s| s.borrow_mut().remove(&path));
        }
    });
    // SAFETY: the names are AppKit's own constants; the blocks only touch main-thread state and
    // run on the main queue; the observers are kept in `WATCH` and removed in `shutdown`.
    let watch = unsafe {
        Watch {
            mount: center.addObserverForName_object_queue_usingBlock(Some(NSWorkspaceDidMountNotification), None, Some(&queue), &mounted),
            unmount: center.addObserverForName_object_queue_usingBlock(Some(NSWorkspaceDidUnmountNotification), None, Some(&queue), &unmounted),
        }
    };
    WATCH.with(|w| *w.borrow_mut() = Some(watch));
}

/// The volume's path from a mount or unmount notification.
fn volume_path(n: &NSNotification) -> Option<String> {
    let info = n.userInfo()?;
    // SAFETY: the key is AppKit's constant; the value for it is an NSURL.
    let value = unsafe { info.objectForKey(NSWorkspaceVolumeURLKey) }?;
    let url = value.downcast_ref::<NSURL>()?;
    Some(url.path()?.to_string())
}

/// A volume has mounted: look at it off the main thread, unless it was already looked at.
fn on_mount(volume: String) {
    if !SEEN.with(|s| s.borrow_mut().insert(volume.clone())) {
        return;
    }
    job(move || {
        let Some(found) = inspect(&volume) else { return };
        DispatchQueue::main().exec_async(move || run_free(move || offer(found)));
    });
}

/// A disk image holding one app, as found on a job thread.
struct Found {
    app_path: String,
    app_name: String,
    image_path: String,
    volume: String,
}

fn inspect(volume: &str) -> Option<Found> {
    if !is_browsable(volume) {
        return None;
    }
    let output = palm_core::sys::run_tool("/usr/bin/hdiutil", &["info", "-plist"], std::time::Duration::from_secs(10))?;
    let image_path = image_for_volume(&parse_hdiutil(&output)?, volume)?;
    let entries: Vec<Entry> = std::fs::read_dir(volume)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let kind = e.file_type().ok()?;
            Some(Entry { name: e.file_name().to_str()?.to_string(), is_dir: kind.is_dir(), is_symlink: kind.is_symlink() })
        })
        .collect();
    let file = pick_app(&entries)?;
    let app_name = file.strip_suffix(".app")?.to_string();
    Some(Found { app_path: format!("{}/{file}", volume.trim_end_matches('/')), app_name, image_path, volume: volume.to_string() })
}

fn is_browsable(volume: &str) -> bool {
    let url = NSURL::fileURLWithPath(&NSString::from_str(volume));
    // SAFETY: the key is Foundation's constant.
    let value = unsafe { url.resourceValuesForKeys_error(&NSArray::from_slice(&[NSURLVolumeIsBrowsableKey])) };
    let Ok(values) = value else { return false };
    // SAFETY: as above.
    let flag = unsafe { values.objectForKey(NSURLVolumeIsBrowsableKey) };
    flag.and_then(|v| v.downcast_ref::<NSNumber>().map(objc2_foundation::NSNumber::boolValue)).unwrap_or(false)
}

// MARK: - Pure parts

/// One top-level entry of a volume.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    name: String,
    is_dir: bool,
    is_symlink: bool,
}

/// The file name of the one app at the top of a volume, or None when there is none or several.
/// Hidden entries, links (like the Applications alias) and plain files never count.
fn pick_app(entries: &[Entry]) -> Option<String> {
    let mut apps = entries.iter().filter(|e| e.is_dir && !e.is_symlink && !e.name.starts_with('.') && e.name.len() > 4 && e.name.ends_with(".app"));
    let first = apps.next()?;
    if apps.next().is_some() {
        return None;
    }
    Some(first.name.clone())
}

/// What `hdiutil info -plist` says of one attached image.
#[derive(Debug, Clone, PartialEq)]
struct Image {
    path: String,
    mount_points: Vec<String>,
}

/// The file of the image mounted at `volume`.
fn image_for_volume(images: &[Image], volume: &str) -> Option<String> {
    let volume = volume.trim_end_matches('/');
    images.iter().find(|i| !i.path.is_empty() && i.mount_points.iter().any(|m| m.trim_end_matches('/') == volume)).map(|i| i.path.clone())
}

/// Reads the property list `hdiutil info -plist` prints.
fn parse_hdiutil(bytes: &[u8]) -> Option<Vec<Image>> {
    let data = NSData::with_bytes(bytes);
    // SAFETY: the data holds the plist; a null format pointer is allowed.
    let root = unsafe { NSPropertyListSerialization::propertyListWithData_options_format_error(&data, NSPropertyListMutabilityOptions::Immutable, std::ptr::null_mut()) }.ok()?;
    let root = root.downcast_ref::<NSDictionary>()?;
    let list = root.objectForKey(ns_string!("images"))?;
    let list = list.downcast_ref::<NSArray>()?;
    let mut out = Vec::new();
    for item in list {
        let Some(dict) = item.downcast_ref::<NSDictionary>() else { continue };
        let path = string_for(dict, "image-path").unwrap_or_default();
        let mut mount_points = Vec::new();
        let entities = dict.objectForKey(ns_string!("system-entities"));
        for e in entities.iter().filter_map(|e| e.downcast_ref::<NSArray>()).flat_map(|a| a.iter()) {
            if let Some(m) = e.downcast_ref::<NSDictionary>().and_then(|d| string_for(d, "mount-point")) {
                mount_points.push(m);
            }
        }
        out.push(Image { path, mount_points });
    }
    Some(out)
}

fn string_for(dict: &NSDictionary, key: &str) -> Option<String> {
    let value = dict.objectForKey(&NSString::from_str(key))?;
    Some(value.downcast_ref::<NSString>()?.to_string())
}

/// Whether `image` lies inside `home`/Downloads, judged on the text alone: it must be absolute
/// and free of `.` and `..` parts, so a relative or climbing path never counts.
fn in_downloads(image: &str, home: &str) -> bool {
    let home = home.trim_end_matches('/');
    if home.is_empty() || !image.starts_with('/') || !home.starts_with('/') {
        return false;
    }
    if image.split('/').any(|p| p == ".." || p == ".") {
        return false;
    }
    let prefix = format!("{home}/Downloads/");
    image.len() > prefix.len() && image.starts_with(&prefix)
}

/// What the offer says: the title, which carries all of it, and the confirming button.
fn offer_text(app: &str, verb: Verb, trash: bool) -> (String, &'static str) {
    let button = verb.word();
    let title = if trash { format!("{button} {app} and move the download to the Trash?") } else { format!("{button} {app}?") };
    (title, button)
}

/// What the offer does with the app: put it in Applications, or put it over the copy there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Verb {
    Install,
    Replace,
}

impl Verb {
    fn word(self) -> &'static str {
        match self {
            Verb::Install => "Install",
            Verb::Replace => "Replace",
        }
    }
}

// MARK: - Main thread: ask

fn offer(f: Found) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let destination = format!("/Applications/{}.app", f.app_name);
    if is_running(&destination) {
        show(mtm, &format!("Quit {} to replace it", f.app_name), "", &["OK"]);
        return;
    }
    let replacing = Path::new(&destination).exists();
    let home = std::env::var("HOME").unwrap_or_default();
    let trash = TRASH.with(Cell::get) && in_downloads(&f.image_path, &home);
    let (title, button) = offer_text(&f.app_name, if replacing { Verb::Replace } else { Verb::Install }, trash);
    if show(mtm, &title, "", &[button, "Not Now"]) != NSAlertFirstButtonReturn {
        return;
    }
    job(move || {
        let result = install(&f.app_path, &f.app_name, replacing);
        DispatchQueue::main().exec_async(move || run_free(move || finish(f, result, trash)));
    });
}

/// Runs an alert and returns the button chosen. Main thread only.
fn show(mtm: MainThreadMarker, title: &str, text: &str, buttons: &[&str]) -> isize {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(text));
    for b in buttons {
        alert.addButtonWithTitle(&NSString::from_str(b));
    }
    let app = NSApplication::sharedApplication(mtm);
    // With the window closed (⌘Q leaves only the menu bar item) Palm has no Dock icon, and the
    // polite `activate` is refused while Finder, which just opened the image, stays in front: the
    // alert would open behind its windows, unreachable, with the run loop held by it.
    #[allow(deprecated, reason = "the replacement `activate` is only polite, and the alert must come forward")]
    app.activateIgnoringOtherApps(true);
    alert.window().setLevel(objc2_app_kit::NSFloatingWindowLevel);
    let chosen = alert.runModal();
    // Without a window of its own, Palm hands the keyboard back to the app before it.
    if app.activationPolicy() == objc2_app_kit::NSApplicationActivationPolicy::Accessory {
        app.deactivate();
    }
    chosen
}

fn is_running(destination: &str) -> bool {
    NSWorkspace::sharedWorkspace().runningApplications().iter().any(|a| a.bundleURL().and_then(|u| u.path()).is_some_and(|p| p.to_string() == destination))
}

// MARK: - Job thread: copy

/// Copies the app in beside its destination under a temporary name, sets any old copy aside in
/// the Trash, then moves the new one into place. On failure the temporary copy is removed.
fn install(source: &str, name: &str, replacing: bool) -> Result<(), String> {
    let fm = NSFileManager::defaultManager();
    let url = |p: &str| NSURL::fileURLWithPath(&NSString::from_str(p));
    let temp = format!("/Applications/.{name}.palm-install");
    let temp_url = url(&temp);
    fm.removeItemAtURL_error(&temp_url).ok();
    let steps = || -> Result<(), String> {
        fm.copyItemAtURL_toURL_error(&url(source), &temp_url).map_err(|e| e.localizedDescription().to_string())?;
        let destination = url(&format!("/Applications/{name}.app"));
        let mut trashed = None;
        if replacing {
            fm.trashItemAtURL_resultingItemURL_error(&destination, Some(&mut trashed)).map_err(|e| e.localizedDescription().to_string())?;
        }
        fm.moveItemAtURL_toURL_error(&temp_url, &destination).map_err(|e| {
            // The old copy goes back, so Applications is never left without the app.
            if let Some(old) = &trashed {
                fm.moveItemAtURL_toURL_error(old, &destination).ok();
            }
            e.localizedDescription().to_string()
        })
    };
    let result = steps();
    if result.is_err() {
        fm.removeItemAtURL_error(&temp_url).ok();
    }
    result
}

/// Main thread, after the copy: say what went wrong, or eject the image and trash the download.
fn finish(f: Found, result: Result<(), String>, trash: bool) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    if let Err(why) = result {
        show(mtm, &format!("Couldn't install {}", f.app_name), &why, &["OK"]);
        return;
    }
    job(move || {
        let fm = NSFileManager::defaultManager();
        let ejected = NSWorkspace::sharedWorkspace().unmountAndEjectDeviceAtURL_error(&NSURL::fileURLWithPath(&NSString::from_str(&f.volume))).is_ok();
        if ejected && trash {
            fm.trashItemAtURL_resultingItemURL_error(&NSURL::fileURLWithPath(&NSString::from_str(&f.image_path)), None).ok();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Entry {
        Entry { name: name.into(), is_dir: false, is_symlink: false }
    }

    fn dir(name: &str) -> Entry {
        Entry { is_dir: true, ..file(name) }
    }

    fn link(name: &str) -> Entry {
        Entry { is_symlink: true, ..file(name) }
    }

    #[test]
    fn picks_the_one_app() {
        let entries = [dir("Foo.app"), link("Applications"), dir(".background"), file(".DS_Store"), dir(".fseventsd"), file("README.txt")];
        assert_eq!(pick_app(&entries).as_deref(), Some("Foo.app"));
    }

    #[test]
    fn ignores_none_several_links_hidden_and_files() {
        assert_eq!(pick_app(&[]), None);
        assert_eq!(pick_app(&[dir("A.app"), dir("B.app")]), None);
        assert_eq!(pick_app(&[Entry { is_symlink: true, ..dir("A.app") }]), None);
        assert_eq!(pick_app(&[dir(".Hidden.app")]), None);
        assert_eq!(pick_app(&[file("A.app")]), None);
        assert_eq!(pick_app(&[dir(".app")]), None);
    }

    #[test]
    fn downloads_by_text() {
        let h = "/Users/me";
        assert!(in_downloads("/Users/me/Downloads/A.dmg", h));
        assert!(in_downloads("/Users/me/Downloads/sub/A.dmg", "/Users/me/"));
        assert!(!in_downloads("/Users/me/Downloads/", h));
        assert!(!in_downloads("/Users/me/Downloads/../Documents/A.dmg", h));
        assert!(!in_downloads("/Users/me/Downloadsx/A.dmg", h));
        assert!(!in_downloads("/Users/other/Downloads/A.dmg", h));
        assert!(!in_downloads("Downloads/A.dmg", h));
        assert!(!in_downloads("/Users/me/Downloads/A.dmg", ""));
        assert!(!in_downloads("/Users/me/Downloads/A.dmg", "Users/me"));
    }

    #[test]
    fn matches_image_to_volume() {
        let images = [
            Image { path: "/a/One.dmg".into(), mount_points: vec![] },
            Image { path: "/Users/me/Downloads/Two.dmg".into(), mount_points: vec!["/Volumes/Two".into()] },
        ];
        assert_eq!(image_for_volume(&images, "/Volumes/Two/").as_deref(), Some("/Users/me/Downloads/Two.dmg"));
        assert_eq!(image_for_volume(&images, "/Volumes/Three"), None);
        assert_eq!(image_for_volume(&[], "/Volumes/Two"), None);
    }

    #[test]
    fn parses_hdiutil_plist() {
        let plist = br#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>images</key><array>
            <dict><key>image-path</key><string>/Users/me/Downloads/Two.dmg</string><key>system-entities</key><array>
            <dict><key>dev-entry</key><string>/dev/disk4</string></dict>
            <dict><key>mount-point</key><string>/Volumes/Two</string></dict></array></dict></array></dict></plist>"#;
        let images = parse_hdiutil(plist).unwrap();
        assert_eq!(images, vec![Image { path: "/Users/me/Downloads/Two.dmg".into(), mount_points: vec!["/Volumes/Two".into()] }]);
        assert!(parse_hdiutil(b"not a plist").is_none());
    }

    #[test]
    fn wording() {
        assert_eq!(offer_text("Foo", Verb::Install, false), ("Install Foo?".into(), "Install"));
        assert_eq!(offer_text("Foo", Verb::Replace, false), ("Replace Foo?".into(), "Replace"));
        assert_eq!(offer_text("Foo", Verb::Install, true).0, "Install Foo and move the download to the Trash?");
    }
}

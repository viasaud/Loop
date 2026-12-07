//! Ejects every external disk and disk image, and says which would not go.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::msg_send;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{
    NSArray, NSFileManager, NSURLVolumeIsEjectableKey, NSURLVolumeIsInternalKey, NSURLVolumeIsLocalKey, NSURLVolumeIsRemovableKey,
    NSURLVolumeIsRootFileSystemKey, NSURLVolumeNameKey, NSVolumeEnumerationOptions, NSURL,
};

/// What came of ejecting the disks: the names of those that went, and of those that did not
/// with the first reason given.
#[derive(Default)]
struct Outcome {
    ejected: usize,
    failed: Vec<String>,
    reason: Option<String>,
}

/// Ejects the disks on a thread of its own, since a disk may take a while to let go. Main thread.
pub fn eject_all() {
    crate::app::job_then(eject, |_, outcome| {
        let (title, message) = if outcome.failed.is_empty() {
            if outcome.ejected > 0 {
                return;
            }
            ("No disks to eject".to_string(), "Every disk connected is part of this Mac.".to_string())
        } else {
            (format!("Couldn't eject {}", outcome.failed.join(", ")), outcome.reason.unwrap_or_default())
        };
        crate::app::run_free(move || crate::app::notice(&title, &message));
    });
}

/// Whether a volume's resource value is a true flag; a volume that doesn't say counts as false.
fn flag(url: &NSURL, key: &objc2_foundation::NSURLResourceKey) -> bool {
    // SAFETY: a resource value for a volume flag is an NSNumber, which answers `boolValue`.
    unsafe { url.resourceValuesForKeys_error(&NSArray::from_slice(&[key])).ok().and_then(|d| d.objectForKey(key)).is_some_and(|v: Retained<AnyObject>| msg_send![&*v, boolValue]) }
}

/// Whether a volume is still mounted, as its folder is there.
fn mounted(url: &NSURL) -> bool {
    url.path().is_some_and(|p| std::path::Path::new(&p.to_string()).exists())
}

fn eject() -> Outcome {
    let mut out = Outcome::default();
    // SAFETY: the keys are Foundation's own constants.
    let keys = unsafe { NSArray::from_slice(&[NSURLVolumeNameKey, NSURLVolumeIsLocalKey]) };
    let volumes = NSFileManager::defaultManager().mountedVolumeURLsIncludingResourceValuesForKeys_options(Some(&keys), NSVolumeEnumerationOptions::SkipHiddenVolumes);
    let workspace = NSWorkspace::sharedWorkspace();
    for url in volumes.into_iter().flatten() {
        // SAFETY: the keys are Foundation's own constants.
        let (local, internal, root, ejectable, removable) = unsafe {
            (
                flag(&url, NSURLVolumeIsLocalKey),
                flag(&url, NSURLVolumeIsInternalKey),
                flag(&url, NSURLVolumeIsRootFileSystemKey),
                flag(&url, NSURLVolumeIsEjectableKey),
                flag(&url, NSURLVolumeIsRemovableKey),
            )
        };
        if !local || internal || root || !(ejectable || removable) {
            continue;
        }
        // Ejecting one volume of a disk unmounts its others.
        if !mounted(&url) {
            continue;
        }
        let name = url.lastPathComponent().map_or_else(|| "a disk".to_string(), |n| n.to_string());
        match workspace.unmountAndEjectDeviceAtURL_error(&url) {
            Ok(()) => out.ejected += 1,
            // A volume that went along with another one's eject didn't fail.
            Err(_) if !mounted(&url) => out.ejected += 1,
            Err(e) => {
                out.failed.push(name);
                out.reason.get_or_insert_with(|| e.localizedDescription().to_string());
            }
        }
    }
    out
}

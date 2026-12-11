//! One-time carry-over from Loop and Velm, this app's earlier names: the first of their data
//! folders and saved choices that exists is copied under the new name at launch, before anything
//! reads them. The old ones are left as they were.

use objc2_foundation::{ns_string, NSString};
use std::path::Path;

use crate::settings;

/// The earlier names, newest first: only the first with anything to carry over is used.
const OLD_FOLDERS: [&str; 2] = ["Loop", "Velm"];
const OLD_DOMAINS: [&str; 2] = ["app.loop.monitor", "app.velm.monitor"];
const OLD_EXTENSIONS: [&str; 2] = [".loop", ".velm"];
const NEW_FOLDER: &str = "Palm";
const NEW_EXTENSION: &str = ".palm";
const DONE_KEY: &str = "migratedFromLoop";
/// The window's saved frame, which AppKit keeps under the name the window was given.
const OLD_FRAME_KEY: &str = "NSWindow Frame LoopMainWindow";
const NEW_FRAME_KEY: &str = "NSWindow Frame PalmMainWindow";

/// Carries the earlier app's data folder and saved choices over, once.
pub fn run() {
    let support = Path::new(&palm_core::sys::home_dir()).join("Library/Application Support");
    let old = OLD_FOLDERS.iter().map(|name| support.join(name)).find(|dir| dir.is_dir());
    if let Some(old) = old {
        copy_folder(&old, &support.join(NEW_FOLDER));
    }
    copy_defaults();
}

/// Copies `old` to `new` when `new` doesn't exist yet: `.loop` and `.velm` files become `.palm`,
/// and lock files stay behind. It is built beside `new` and moved into place, so a copy cut short
/// is redone.
fn copy_folder(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    let staging = new.with_extension("migrating");
    std::fs::remove_dir_all(&staging).ok();
    if copy_into(old, &staging).is_err() || std::fs::rename(&staging, new).is_err() {
        std::fs::remove_dir_all(&staging).ok();
    }
}

fn copy_into(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if path.is_dir() {
            copy_into(&path, &to.join(name))?;
        } else if !name.ends_with(".lock") {
            std::fs::copy(&path, to.join(renamed(name)))?;
        }
    }
    Ok(())
}

/// A file's name under the new extension, if it carried an old one.
fn renamed(name: &str) -> String {
    let stem = OLD_EXTENSIONS.iter().find_map(|extension| name.strip_suffix(extension));
    stem.map_or_else(|| name.to_string(), |stem| format!("{stem}{NEW_EXTENSION}"))
}

/// Copies every saved choice of the earlier app's that Palm has not set itself, then notes it is done.
fn copy_defaults() {
    let defaults = settings::defaults();
    if defaults.objectForKey(ns_string!(DONE_KEY)).is_some() {
        return;
    }
    let old = OLD_DOMAINS.iter().find_map(|domain| defaults.persistentDomainForName(&NSString::from_str(domain)));
    if let Some(old) = old {
        for key in old.keys() {
            let name = if key.to_string() == OLD_FRAME_KEY { NSString::from_str(NEW_FRAME_KEY) } else { key.clone() };
            if let (None, Some(value)) = (defaults.objectForKey(&name), old.objectForKey(&key)) {
                // SAFETY: the value comes from a property-list domain, which defaults accept back.
                unsafe { defaults.setObject_forKey(Some(&value), &name) };
            }
        }
    }
    defaults.setBool_forKey(true, ns_string!(DONE_KEY));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_copied_once_with_new_names_and_no_locks() {
        let root = std::env::temp_dir().join(format!("palm-migrate-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        let (old, new) = (root.join("Loop"), root.join("Palm"));
        std::fs::create_dir_all(old.join("sub")).unwrap();
        std::fs::write(old.join("history.loop"), "h").unwrap();
        std::fs::write(old.join("history.loop.lock"), "x").unwrap();
        std::fs::write(old.join("old.velm"), "v").unwrap();
        std::fs::write(old.join("apps-energy.txt"), "e").unwrap();
        std::fs::write(old.join("sub/apps.loop"), "a").unwrap();

        copy_folder(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("history.palm")).unwrap(), "h");
        assert_eq!(std::fs::read_to_string(new.join("old.palm")).unwrap(), "v");
        assert_eq!(std::fs::read_to_string(new.join("apps-energy.txt")).unwrap(), "e");
        assert_eq!(std::fs::read_to_string(new.join("sub/apps.palm")).unwrap(), "a");
        assert!(!new.join("history.loop").exists() && !new.join("history.loop.lock").exists() && !new.join("history.palm.lock").exists());
        assert!(old.join("history.loop").exists(), "Loop's own folder is left alone");

        std::fs::write(new.join("history.palm"), "newer").unwrap();
        copy_folder(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("history.palm")).unwrap(), "newer", "an existing Palm folder is never touched");
        std::fs::remove_dir_all(&root).ok();
    }
}

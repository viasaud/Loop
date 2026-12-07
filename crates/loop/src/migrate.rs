//! One-time carry-over from Velm, this app's earlier name: its data folder and its saved choices
//! are copied under the new name at launch, before anything reads them. Velm's own are left as
//! they were.

use objc2_foundation::{ns_string, NSString};
use std::path::Path;

use crate::settings;

const OLD_FOLDER: &str = "Velm";
const NEW_FOLDER: &str = "Loop";
const OLD_DOMAIN: &str = "app.velm.monitor";
const DONE_KEY: &str = "migratedFromVelm";

/// Carries Velm's data folder and saved choices over, once.
pub fn run() {
    let support = Path::new(&loop_core::sys::home_dir()).join("Library/Application Support");
    copy_folder(&support.join(OLD_FOLDER), &support.join(NEW_FOLDER));
    copy_defaults();
}

/// Copies `old` to `new` when `new` doesn't exist yet: `.velm` files become `.loop`, and lock files
/// stay behind. It is built beside `new` and moved into place, so a copy cut short is redone.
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
            let name = name.strip_suffix(".velm").map_or_else(|| name.to_string(), |stem| format!("{stem}.loop"));
            std::fs::copy(&path, to.join(name))?;
        }
    }
    Ok(())
}

/// Copies every saved choice of Velm's that Loop has not set itself, then notes it is done.
fn copy_defaults() {
    let defaults = settings::defaults();
    if defaults.objectForKey(ns_string!(DONE_KEY)).is_some() {
        return;
    }
    if let Some(old) = defaults.persistentDomainForName(&NSString::from_str(OLD_DOMAIN)) {
        for key in old.keys() {
            if let (None, Some(value)) = (defaults.objectForKey(&key), old.objectForKey(&key)) {
                // SAFETY: the value comes from a property-list domain, which defaults accept back.
                unsafe { defaults.setObject_forKey(Some(&value), &key) };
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
        let root = std::env::temp_dir().join(format!("loop-migrate-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        let (old, new) = (root.join("Velm"), root.join("Loop"));
        std::fs::create_dir_all(old.join("sub")).unwrap();
        std::fs::write(old.join("history.velm"), "h").unwrap();
        std::fs::write(old.join("history.velm.lock"), "x").unwrap();
        std::fs::write(old.join("apps-energy.txt"), "e").unwrap();
        std::fs::write(old.join("sub/apps.velm"), "a").unwrap();

        copy_folder(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("history.loop")).unwrap(), "h");
        assert_eq!(std::fs::read_to_string(new.join("apps-energy.txt")).unwrap(), "e");
        assert_eq!(std::fs::read_to_string(new.join("sub/apps.loop")).unwrap(), "a");
        assert!(!new.join("history.velm").exists() && !new.join("history.velm.lock").exists() && !new.join("history.loop.lock").exists());
        assert!(old.join("history.velm").exists(), "Velm's own folder is left alone");

        std::fs::write(new.join("history.loop"), "newer").unwrap();
        copy_folder(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("history.loop")).unwrap(), "newer", "an existing Loop folder is never touched");
        std::fs::remove_dir_all(&root).ok();
    }
}

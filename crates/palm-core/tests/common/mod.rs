//! Fixtures several test files share. Each test file is its own crate and uses a few of these.
#![allow(dead_code, reason = "each test file takes only the helpers it uses")]

use palm_core::cf::{Dict, Value};
use palm_core::sys;
use std::path::PathBuf;

pub fn dict(pairs: &[(&str, Value)]) -> Dict {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

/// A new, empty directory named for `name`.
pub fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("palm-{}-{}", name, sys::new_uuid()));
    // A directory that cannot be made fails the test at its first write.
    let _ = std::fs::create_dir_all(&d);
    d
}

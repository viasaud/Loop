//! Development aid, debug builds only: the made-up state a page is asked to show for a snapshot,
//! `--<page>-case <name>`. Each page's `fake.rs` turns the name into its data.

use loop_core::link::PageId;
use std::sync::Mutex;

static CASES: Mutex<Vec<(PageId, String)>> = Mutex::new(Vec::new());

/// Asks `page` to show the case `name`.
pub fn enable(page: PageId, name: &str) {
    loop_core::sys::lock(&CASES).push((page, name.to_string()));
}

/// The case `page` was asked for; always none in a release build.
pub fn get(page: PageId) -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    loop_core::sys::lock(&CASES).iter().rev().find(|(p, _)| *p == page).map(|(_, name)| name.clone())
}

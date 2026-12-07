//! Finder's Columns view sizes each column to the longest filename in it: Finder's own hidden
//! preference for it, `_FXEnableColumnAutoSizing`, which Finder reads when it starts, so a change
//! relaunches it the way the Finder toggles do (asked to quit, never forced).

use super::settings::Tweaks;
use crate::toggles::finder;
use std::cell::Cell;

thread_local! {
    /// What the last `set` wanted; unknown before the first.
    static WANTED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Main thread only. Finder is left alone unless its preference differs from the choice, and
/// at launch with the tweak off it isn't even looked at.
pub fn set(t: &Tweaks) {
    let want = t.finder_column_widths;
    let before = WANTED.with(|w| w.replace(Some(want)));
    if before == Some(want) || (before.is_none() && !want) {
        return;
    }
    if finder::column_auto_sizing() != want {
        finder::set_column_auto_sizing(want);
    }
}

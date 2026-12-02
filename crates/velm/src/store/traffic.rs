//! Per-app traffic: when it is measured, and when what it measured means something.
//!
//! It comes from one-shot `nettop` runs (R5 in `Docs/DECISIONS.md`), so it is measured only while
//! a page that shows it is open, and for `LINGER` seconds after one is left, so stepping to
//! another page and back doesn't start it over.
//!
//! A figure needs two polls a few seconds apart, so it counts as ready only from the
//! `READY`th reading in a row taken with it measured; a reading without it starts the count
//! again:
//!
//! ```text
//!   measured: warming 1 ─▶ 2 ─▶ 3 ─▶ ready (4 and on)
//!   a reading without it, from anywhere ─▶ warming 0
//! ```

use velm_core::sys::{Date, DISTANT_PAST};

/// Readings in a row before per-app traffic means anything.
const READY: u32 = 4;
/// Seconds it keeps being measured after its pages are left.
const LINGER: f64 = 30.0;

#[derive(Debug)]
pub struct AppTraffic {
    /// Readings in a row taken with it measured.
    in_a_row: u32,
    /// Until when it is measured with none of its pages open.
    linger_until: Date,
}

impl Default for AppTraffic {
    fn default() -> Self {
        AppTraffic { in_a_row: 0, linger_until: DISTANT_PAST }
    }
}

impl AppTraffic {
    /// Whether to measure it: a page that shows it is open, or one was left moments ago.
    pub(super) fn wanted(&self, page_shows_it: bool, now: Date) -> bool {
        page_shows_it || now < self.linger_until
    }

    /// A page that shows it was left: it keeps being measured a while.
    pub(super) fn left_page(&mut self, now: Date) {
        self.linger_until = now + LINGER;
    }

    /// A reading came in, taken with it measured or not.
    pub(super) fn reading(&mut self, measured: bool) {
        self.in_a_row = if measured { self.in_a_row + 1 } else { 0 };
    }

    /// Whether its figures mean anything yet.
    pub fn ready(&self) -> bool {
        self.in_a_row >= READY
    }

    /// How far it is towards ready: (readings so far, readings needed).
    pub fn progress(&self) -> (u32, u32) {
        (self.in_a_row.min(READY), READY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_from_the_fourth_reading_in_a_row() {
        let mut t = AppTraffic::default();
        for n in 1..READY {
            t.reading(true);
            assert!(!t.ready());
            assert_eq!(t.progress(), (n, READY));
        }
        t.reading(true);
        assert!(t.ready());
        t.reading(true);
        assert_eq!(t.progress(), (READY, READY), "counts no further than ready");
        t.reading(false);
        assert!(!t.ready() && t.progress().0 == 0, "a reading without it starts again");
    }

    #[test]
    fn measured_on_its_pages_and_a_while_after() {
        let mut t = AppTraffic::default();
        assert!(t.wanted(true, 1000.0));
        assert!(!t.wanted(false, 1000.0));
        t.left_page(1000.0);
        assert!(t.wanted(false, 1000.0 + LINGER - 1.0));
        assert!(!t.wanted(false, 1000.0 + LINGER));
    }
}

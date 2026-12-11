//! How an alert is raised and let go, so a reading that hovers at a limit is one alert, not one
//! every few seconds.
//!
//! Every reading falls `Over` the raising limit, `Under` the clearing one, or in the `Band`
//! between them. Each alert keeps a `Latch`, stepped once per reading:
//!
//! ```text
//!          Over               lasted raise_after
//!   Idle ───────▶ Pending ───────────────────────▶ Raised
//!    ▲               │ Band (if OnlyHolds)      │
//!    ├───────────────┘                                │
//!    └─ under, release_after since it last held (either) ┘
//! ```
//!
//! An alert's whole behaviour is its `Rule`: one line, next to the alert it governs.

use crate::sys::Date;
use std::collections::{HashMap, HashSet};

/// Where a reading sits against an alert's two limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    Over,
    Band,
    Under,
}

/// How an alert is raised and let go.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    /// Seconds from the first reading over before it is raised; 0 raises it at once.
    pub raise_after: f64,
    /// Seconds from the last reading that held it (over, or in the band) to a reading under that
    /// lets it go; 0 lets go on the first reading under.
    pub release_after: f64,
    pub band: BandRule,
}

/// What a reading in the band does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandRule {
    /// Keeps counting towards `raise_after`: a load swinging around its limit is one busy stretch.
    Counts,
    /// Only keeps an alert that is already raised: a sensor has to stay over its limit to raise
    /// it, not near it.
    OnlyHolds,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Latch {
    #[default]
    Idle,
    /// Over since `since`, not yet for long enough. `held` is the last reading that kept it.
    Pending { since: Date, held: Date },
    Raised { since: Date, held: Date },
}

impl Latch {
    /// Takes in one reading. When raised, gives the moment the condition began.
    pub fn step(&mut self, rule: &Rule, level: Level, now: Date) -> Option<Date> {
        use Latch::{Idle, Pending, Raised};
        *self = match (*self, level) {
            (Idle, Level::Over) => Pending { since: now, held: now },
            (Idle, _) => Idle,
            (Pending { since, .. }, Level::Over) => Pending { since, held: now },
            (Pending { since, .. }, Level::Band) => match rule.band {
                BandRule::Counts => Pending { since, held: now },
                BandRule::OnlyHolds => Idle,
            },
            (Raised { since, .. }, Level::Over | Level::Band) => Raised { since, held: now },
            (Pending { held, .. } | Raised { held, .. }, Level::Under) if now - held >= rule.release_after => Idle,
            (state, Level::Under) => state,
        };
        // A pending alert can come due on any reading it survives, a dip under included.
        if let Pending { since, held } = *self && now - since >= rule.raise_after {
            *self = Raised { since, held };
        }
        self.raised()
    }

    /// When raised, the moment the condition began.
    pub fn raised(&self) -> Option<Date> {
        match *self {
            Latch::Raised { since, .. } => Some(since),
            Latch::Idle | Latch::Pending { .. } => None,
        }
    }

    pub fn is_idle(&self) -> bool {
        *self == Latch::Idle
    }
}

/// One latch per thing (per app, say), kept only while it is doing something.
#[derive(Debug, Default)]
pub(crate) struct Latches(HashMap<String, Latch>);

impl Latches {
    /// Steps `key`'s latch. Nothing is kept for a key that is idle and not over.
    pub fn step(&mut self, key: &str, rule: &Rule, level: Level, now: Date) -> Option<Date> {
        if let Some(latch) = self.0.get_mut(key) {
            return latch.step(rule, level, now);
        }
        if level != Level::Over {
            return None;
        }
        let mut latch = Latch::Idle;
        let raised = latch.step(rule, level, now);
        self.0.insert(key.to_string(), latch);
        raised
    }

    /// Lets go of every latch that is idle, or whose key was not stepped this reading (an app
    /// that has quit).
    pub(crate) fn retain_stepped(&mut self, stepped: &HashSet<&str>) {
        self.0.retain(|k, l| !l.is_idle() && stepped.contains(k.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Level::{Band, Over, Under};

    const SWINGING_LOAD: Rule = Rule { raise_after: 120.0, release_after: 10.0, band: BandRule::Counts };
    const HOT_SENSOR: Rule = Rule { raise_after: 30.0, release_after: 0.0, band: BandRule::OnlyHolds };
    const AT_ONCE: Rule = Rule { raise_after: 0.0, release_after: 0.0, band: BandRule::OnlyHolds };

    fn run(rule: Rule, readings: &[(f64, Level)]) -> Vec<Option<Date>> {
        let mut l = Latch::default();
        readings.iter().map(|&(t, level)| l.step(&rule, level, t)).collect()
    }

    #[test]
    fn raised_only_once_it_has_lasted() {
        assert_eq!(run(HOT_SENSOR, &[(0.0, Over), (10.0, Over), (30.0, Over)]), [None, None, Some(0.0)]);
    }

    #[test]
    fn the_band_holds_a_raised_alert() {
        assert_eq!(run(HOT_SENSOR, &[(0.0, Over), (30.0, Over), (35.0, Band), (40.0, Over)]), [None, Some(0.0), Some(0.0), Some(0.0)]);
    }

    #[test]
    fn the_band_restarts_a_pending_one_unless_it_counts() {
        assert_eq!(run(HOT_SENSOR, &[(0.0, Over), (20.0, Band), (31.0, Over), (50.0, Over)]), [None, None, None, None]);
        assert_eq!(run(SWINGING_LOAD, &[(0.0, Over), (60.0, Band), (120.0, Band)]), [None, None, Some(0.0)]);
    }

    #[test]
    fn a_short_dip_under_neither_clears_nor_stops_the_count() {
        let r = run(SWINGING_LOAD, &[(0.0, Over), (114.0, Over), (115.0, Under), (121.0, Under), (123.0, Under), (124.0, Under)]);
        assert_eq!(r, [None, None, None, Some(0.0), Some(0.0), None]);
    }

    #[test]
    fn going_back_over_resets_the_time_under() {
        let r = run(SWINGING_LOAD, &[(0.0, Over), (120.0, Over), (125.0, Under), (130.0, Over), (131.0, Under), (139.0, Under), (140.0, Under)]);
        assert_eq!(r, [None, Some(0.0), Some(0.0), Some(0.0), Some(0.0), Some(0.0), None]);
    }

    #[test]
    fn once_let_go_it_has_to_last_again() {
        let r = run(HOT_SENSOR, &[(0.0, Over), (30.0, Over), (45.0, Under), (50.0, Over), (70.0, Over), (80.0, Over)]);
        assert_eq!(r, [None, Some(0.0), None, None, None, Some(50.0)]);
    }

    #[test]
    fn a_zero_rule_follows_the_limits_with_a_band_between() {
        assert_eq!(run(AT_ONCE, &[(0.0, Band), (1.0, Over), (2.0, Band), (3.0, Under), (4.0, Band)]), [None, Some(1.0), Some(1.0), None, None]);
    }

    #[test]
    fn latches_keep_only_what_is_doing_something() {
        let mut m = Latches::default();
        assert_eq!(m.step("quiet", &AT_ONCE, Under, 0.0), None);
        assert_eq!(m.step("busy", &AT_ONCE, Over, 0.0), Some(0.0));
        assert_eq!(m.0.len(), 1);
        m.retain_stepped(&HashSet::from(["busy"]));
        assert_eq!(m.0.get("busy").and_then(Latch::raised), Some(0.0));
        m.retain_stepped(&HashSet::new());
        assert!(m.0.is_empty(), "a key not stepped is let go");
    }
}

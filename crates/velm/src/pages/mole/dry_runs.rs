//! Mole's dry runs, which say what each job would do, and where asking them stands.
//!
//! ```text
//!   unasked ──begin──▶ asking ──last answer──▶ answered ──stale after FRESH, or asked──▶ begin
//!                        │ a job ran                 │ a job ran
//!                        ▼                           ▼
//!                 asking, out of date ──last──▶ out of date ──begin──▶ asking
//! ```
//!
//! A job that runs changes what they would find, so answers from before it are out of date at
//! once, and ones still being asked are asked again as soon as the last is in.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use velm_core::mole::{Report, Task};

/// How long a dry run's answer stands before the page asks again.
const FRESH: Duration = Duration::from_secs(3600);

#[derive(Default)]
pub struct DryRuns {
    reports: HashMap<Task, Report>,
    stage: Stage,
}

#[derive(Default)]
enum Stage {
    #[default]
    Unasked,
    /// `left`: the jobs still to answer.
    Asking { left: HashSet<Task>, began: Instant },
    /// Asking, and a job ran since these began: ask again after the last answer.
    AskingOutdated { left: HashSet<Task> },
    Answered { began: Instant },
    Outdated,
}

impl DryRuns {
    /// What a job's dry run last found.
    pub fn report(&self, t: Task) -> Option<&Report> {
        self.reports.get(&t)
    }

    /// Whether any job is still being asked.
    pub fn asking(&self) -> bool {
        self.left().is_some()
    }

    /// The jobs still to answer, while a round is under way.
    fn left(&self) -> Option<&HashSet<Task>> {
        match &self.stage {
            Stage::Asking { left, .. } | Stage::AskingOutdated { left } => Some(left),
            _ => None,
        }
    }

    /// How many jobs are still to answer: none outside a round.
    pub fn waiting(&self) -> usize {
        self.left().map_or(0, HashSet::len)
    }

    /// Whether this job is still being asked.
    pub fn is_asking(&self, t: Task) -> bool {
        self.left().is_some_and(|left| left.contains(&t))
    }

    /// Whether to ask again: never asked, out of date, or answered long enough ago (or asked to).
    pub(super) fn due(&self, force: bool) -> bool {
        match &self.stage {
            Stage::Unasked | Stage::Outdated => true,
            Stage::Asking { .. } | Stage::AskingOutdated { .. } => false,
            Stage::Answered { began } => force || began.elapsed() >= FRESH,
        }
    }

    pub(super) fn begin(&mut self, jobs: &[Task]) {
        self.stage = Stage::Asking { left: jobs.iter().copied().collect(), began: Instant::now() };
    }

    /// Takes in one job's answer; None when Mole gave none. True when it was the last and a job
    /// ran meanwhile, so they should be asked again.
    pub(super) fn answer(&mut self, t: Task, report: Option<Report>) -> bool {
        match report {
            Some(r) => self.reports.insert(t, r),
            None => self.reports.remove(&t),
        };
        let (left, next) = match &mut self.stage {
            Stage::Asking { left, began } => (left, Stage::Answered { began: *began }),
            Stage::AskingOutdated { left } => (left, Stage::Outdated),
            _ => return false,
        };
        left.remove(&t);
        if !left.is_empty() {
            return false;
        }
        let again = matches!(next, Stage::Outdated);
        self.stage = next;
        again
    }

    /// A job ran: what was found before it no longer holds.
    pub(super) fn outdate(&mut self) {
        self.stage = match std::mem::take(&mut self.stage) {
            Stage::Asking { left, .. } | Stage::AskingOutdated { left } => Stage::AskingOutdated { left },
            _ => Stage::Outdated,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(bytes: u64) -> Option<Report> {
        Some(Report { bytes, ..Default::default() })
    }

    #[test]
    fn asked_once_then_fresh_until_a_job_runs() {
        let mut d = DryRuns::default();
        assert!(d.due(false) && !d.asking());
        d.begin(&[Task::Clean, Task::Purge]);
        assert!(d.asking() && d.is_asking(Task::Clean) && !d.due(true), "one round at a time");
        assert!(!d.answer(Task::Purge, found(5)));
        assert!(!d.is_asking(Task::Purge) && d.asking());
        assert!(!d.answer(Task::Clean, None));
        assert!(!d.asking() && !d.due(false), "fresh once answered");
        assert!(d.due(true), "unless asked to look again");
        assert_eq!(d.report(Task::Purge).map(|r| r.bytes), Some(5));
        assert!(d.report(Task::Clean).is_none());
        d.outdate();
        assert!(d.due(false), "a job ran: out of date at once");
    }

    #[test]
    fn a_job_run_while_asking_asks_again_after_the_last_answer() {
        let mut d = DryRuns::default();
        d.begin(&[Task::Clean, Task::Purge]);
        d.outdate();
        assert!(d.asking() && !d.due(false), "the round under way finishes first");
        assert!(!d.answer(Task::Clean, found(1)));
        assert!(d.answer(Task::Purge, found(2)), "the last answer says to ask again");
        assert!(d.due(false));
    }

    #[test]
    fn an_answer_outside_a_round_is_kept_but_starts_nothing() {
        let mut d = DryRuns::default();
        assert!(!d.answer(Task::Slim, found(3)));
        assert_eq!(d.report(Task::Slim).map(|r| r.bytes), Some(3));
        assert!(!d.asking());
    }
}

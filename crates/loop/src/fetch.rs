//! A value read on a thread of its own, and where its reading stands.
//!
//! Loop reads several slow things off the main thread (macOS's power log, the background task
//! list, what is keeping the Mac awake, Mole's install and apps, an app's uninstall plan) and
//! keeps showing the last answer while a fresher one is found. `Fetch` is that state machine,
//! in one place, so no page keeps its own loose `value` / `read_at` / `reading` fields:
//!
//! ```text
//!   unread ──begin──▶ reading ──finish──▶ read ──begin──▶ reading, last answer kept ──▶ …
//!                        └──fail──▶ back as it was, last answer kept
//!   anything ──replace / edit──▶ read; a read already under way is dropped when it lands
//!   anything ──forget──▶ unread; a read already under way is dropped when it lands
//! ```
//!
//! `begin` hands out a ticket that the reading thread carries; `finish` and `fail` take it back.
//! A change made here (`replace`, `edit`) retires the ticket, so a read that started before the
//! change can't land after it and put back what it replaced.

use loop_core::sys::{self, Date};

/// How long, in seconds, after a failed read before a read that is merely due starts again.
const RETRY_AFTER: f64 = 300.0;

/// Proof that a read was started, carried by the thread doing it.
#[must_use = "a read that is never finished or failed stays under way"]
#[derive(Debug)]
pub struct Ticket(u64);

#[derive(Debug)]
pub struct Fetch<T> {
    value: Option<T>,
    read_at: Option<Date>,
    /// When the last read failed, until one succeeds.
    failed_at: Option<Date>,
    /// The ticket of the read under way, if any.
    reading: Option<u64>,
    issued: u64,
}

impl<T> Default for Fetch<T> {
    fn default() -> Self {
        Fetch { value: None, read_at: None, failed_at: None, reading: None, issued: 0 }
    }
}

impl<T> Fetch<T> {
    /// The last answer, even while a fresher one is being read.
    pub fn get(&self) -> Option<&T> {
        self.value.as_ref()
    }

    /// When the last answer came in. None until a read has finished.
    pub fn read_at(&self) -> Option<Date> {
        self.read_at
    }

    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Nothing is being read, the last answer is `max_age` seconds old or there is none, and the
    /// last read didn't fail within `RETRY_AFTER`.
    pub fn is_due(&self, max_age: f64) -> bool {
        self.is_due_at(sys::now(), max_age)
    }

    fn is_due_at(&self, now: Date, max_age: f64) -> bool {
        self.reading.is_none()
            && self.read_at.is_none_or(|t| now - t >= max_age)
            && self.failed_at.is_none_or(|t| now - t >= RETRY_AFTER)
    }

    /// Starts a read, unless one is already under way.
    pub fn begin(&mut self) -> Option<Ticket> {
        if self.reading.is_some() {
            return None;
        }
        self.issued += 1;
        self.reading = Some(self.issued);
        Some(Ticket(self.issued))
    }

    /// Starts a read if one is due: see `is_due`.
    pub fn begin_if_due(&mut self, max_age: f64) -> Option<Ticket> {
        if self.is_due(max_age) { self.begin() } else { None }
    }

    /// `begin` when `force`, otherwise `begin_if_due`.
    pub fn begin_forced_or_due(&mut self, force: bool, max_age: f64) -> Option<Ticket> {
        if force { self.begin() } else { self.begin_if_due(max_age) }
    }

    /// Takes in what a read found. False, and nothing changes, when a change made here since the
    /// read began has retired its ticket.
    pub fn finish(&mut self, ticket: Ticket, value: T) -> bool {
        if self.reading != Some(ticket.0) {
            return false;
        }
        self.reading = None;
        self.value = Some(value);
        self.read_at = Some(sys::now());
        self.failed_at = None;
        true
    }

    /// Ends a read that found nothing usable: the last answer stays.
    pub fn fail(&mut self, ticket: Ticket) {
        if self.reading == Some(ticket.0) {
            self.reading = None;
            self.failed_at = Some(sys::now());
        }
    }

    /// Shows a stand-in (a copy kept from an earlier run) while the first read is under way.
    /// Ignored once there is an answer.
    pub fn preview(&mut self, value: T) {
        if self.value.is_none() {
            self.value = Some(value);
        }
    }

    /// Sets the answer from here, say after a change Loop made itself, and retires any read
    /// already under way.
    pub fn replace(&mut self, value: T) {
        self.value = Some(value);
        self.read_at = Some(sys::now());
        self.failed_at = None;
        self.reading = None;
    }

    /// Drops the answer and retires any read already under way, say once what it was read from
    /// is gone: the next read starts from nothing, and one that began before can't bring it back.
    pub fn forget(&mut self) {
        self.value = None;
        self.read_at = None;
        self.failed_at = None;
        self.reading = None;
    }

    /// Changes the answer in place, and retires any read already under way: it began before
    /// this change and would undo it.
    pub fn edit(&mut self, f: impl FnOnce(&mut T)) {
        if let Some(v) = &mut self.value {
            f(v);
            self.reading = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unread_until_a_read_finishes() {
        let mut f = Fetch::<u32>::default();
        assert!(f.get().is_none() && f.read_at().is_none() && !f.is_reading());
        assert!(f.is_due(60.0));
        let t = f.begin().unwrap();
        assert!(f.is_reading() && !f.is_due(0.0));
        assert!(f.begin().is_none(), "one read at a time");
        assert!(f.finish(t, 7));
        assert_eq!(f.get(), Some(&7));
        assert!(f.read_at().is_some() && !f.is_reading());
        assert!(!f.is_due(60.0) && f.is_due(0.0));
    }

    #[test]
    fn the_last_answer_stays_while_reading_and_after_a_failure() {
        let mut f = Fetch::default();
        let t = f.begin().unwrap();
        assert!(f.finish(t, "old"));
        let t = f.begin().unwrap();
        assert_eq!(f.get(), Some(&"old"));
        f.fail(t);
        assert_eq!(f.get(), Some(&"old"));
        assert!(!f.is_reading());
    }

    #[test]
    fn a_change_made_here_drops_a_read_that_began_before_it() {
        let mut f = Fetch::default();
        let stale = f.begin().unwrap();
        f.replace("switched off");
        assert!(!f.is_reading(), "a new read can start straight away");
        let fresh = f.begin().unwrap();
        assert!(!f.finish(stale, "still on"));
        assert_eq!(f.get(), Some(&"switched off"));
        assert!(f.is_reading(), "the stale read doesn't end the fresh one");
        assert!(f.finish(fresh, "off"));
        assert_eq!(f.get(), Some(&"off"));
    }

    #[test]
    fn an_edit_also_retires_the_read_under_way() {
        let mut f = Fetch::default();
        let t = f.begin().unwrap();
        assert!(f.finish(t, vec!["a", "b"]));
        let stale = f.begin().unwrap();
        f.edit(|v| v.retain(|x| *x != "a"));
        assert!(!f.finish(stale, vec!["a", "b"]));
        assert_eq!(f.get(), Some(&vec!["b"]));
    }

    #[test]
    fn forgetting_drops_the_answer_and_the_read_under_way() {
        let mut f = Fetch::default();
        let t = f.begin().unwrap();
        assert!(f.finish(t, "old"));
        let stale = f.begin().unwrap();
        f.forget();
        assert!(f.get().is_none() && f.read_at().is_none() && !f.is_reading());
        assert!(!f.finish(stale, "old"), "a read from before can't bring it back");
        assert!(f.get().is_none());
    }

    #[test]
    fn a_failed_read_waits_before_it_is_due_again() {
        let mut f = Fetch::<u32>::default();
        let t = f.begin().unwrap();
        f.fail(t);
        let at = f.failed_at.unwrap();
        assert!(!f.is_due_at(at + RETRY_AFTER - 1.0, 0.0));
        assert!(f.is_due_at(at + RETRY_AFTER, 0.0));
        assert!(f.begin().is_some(), "a forced read still runs");
    }

    #[test]
    fn a_finished_read_or_a_change_clears_the_backoff() {
        let mut f = Fetch::<u32>::default();
        let t = f.begin().unwrap();
        f.fail(t);
        let t = f.begin().unwrap();
        assert!(f.finish(t, 1));
        assert!(f.failed_at.is_none());
        let t = f.begin().unwrap();
        f.fail(t);
        f.replace(2);
        assert!(f.failed_at.is_none());
    }

    #[test]
    fn a_preview_stands_in_only_until_there_is_an_answer() {
        let mut f = Fetch::default();
        let t = f.begin().unwrap();
        f.preview(1);
        assert_eq!(f.get(), Some(&1));
        assert!(f.read_at().is_none() && f.is_reading(), "a stand-in isn't a read");
        assert!(f.finish(t, 2));
        f.preview(3);
        assert_eq!(f.get(), Some(&2));
    }
}

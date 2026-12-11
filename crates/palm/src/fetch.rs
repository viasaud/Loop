//! A value read on a thread of its own, and where its reading stands.
//!
//! Palm reads several slow things off the main thread (macOS's power log, the background task
//! list, what is keeping the Mac awake) and keeps showing the last answer while a fresher one is found. `Fetch` is that state machine,
//! in one place, so no page keeps its own loose `value` / `read_at` / `reading` fields:
//!
//! ```text
//!   unread ──begin──▶ reading ──finish──▶ read ──begin──▶ reading, last answer kept ──▶ …
//!   anything ──replace──▶ read; a read already under way is dropped when it lands
//!   anything ──forget──▶ unread; a read already under way is dropped when it lands
//! ```
//!
//! `begin` hands out a ticket that the reading thread carries; `finish` takes it back.
//! A change made here (`replace`) retires the ticket, so a read that started before the
//! change can't land after it and put back what it replaced.

use palm_core::sys::{self, Date};

/// Proof that a read was started, carried by the thread doing it.
#[must_use = "a read that is never finished stays under way"]
#[derive(Debug)]
pub struct Ticket(u64);

impl Ticket {
    /// The read this ticket was handed out for; a ticket is spent once it is checked.
    fn spend(self) -> u64 {
        self.0
    }
}

#[derive(Debug)]
pub struct Fetch<T> {
    value: Option<T>,
    read_at: Option<Date>,
    /// The ticket of the read under way, if any.
    reading: Option<u64>,
    issued: u64,
}

impl<T> Default for Fetch<T> {
    fn default() -> Self {
        Fetch { value: None, read_at: None, reading: None, issued: 0 }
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

    #[cfg(test)]
    fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Nothing is being read, and the last answer is `max_age` seconds old or there is none.
    pub fn is_due(&self, max_age: f64) -> bool {
        self.reading.is_none() && self.read_at.is_none_or(|t| sys::now() - t >= max_age)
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
        if self.reading != Some(ticket.spend()) {
            return false;
        }
        self.reading = None;
        self.value = Some(value);
        self.read_at = Some(sys::now());
        true
    }

    /// Ends a read that found nothing usable: the last answer stays.
    /// Shows a stand-in (a copy kept from an earlier run) while the first read is under way.
    /// Ignored once there is an answer.
    pub fn preview(&mut self, value: T) {
        if self.value.is_none() {
            self.value = Some(value);
        }
    }

    /// Sets the answer from here, say after a change Palm made itself, and retires any read
    /// already under way.
    pub fn replace(&mut self, value: T) {
        self.value = Some(value);
        self.read_at = Some(sys::now());
        self.reading = None;
    }

    /// Drops the answer and retires any read already under way, say once what it was read from
    /// is gone: the next read starts from nothing, and one that began before can't bring it back.
    pub fn forget(&mut self) {
        self.value = None;
        self.read_at = None;
        self.reading = None;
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
    fn the_last_answer_stays_while_reading() {
        let mut f = Fetch::default();
        let t = f.begin().unwrap();
        assert!(f.finish(t, "old"));
        let _t = f.begin().unwrap();
        assert_eq!(f.get(), Some(&"old"));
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

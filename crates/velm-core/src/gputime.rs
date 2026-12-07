//! How much GPU time each process has used, from the graphics driver's own accounting.
//!
//! Every process that draws with the GPU holds a connection to the accelerator in the I/O
//! Registry, and the driver keeps a running total of GPU time on each one. This is what
//! Activity Monitor's GPU column is made from. It needs no special permission.

use crate::cf::DictExt;
use crate::models::Pid;
use crate::sys::Date;
use crate::sys::ioreg;
use crate::fasthash::FastMap;

/// Nanoseconds of GPU time per process, summed over all its connections. A process missing
/// from the result has not used the GPU.
#[must_use]
pub fn per_process() -> FastMap<Pid, u64> {
    let mut totals: FastMap<Pid, u64> = FastMap::default();
    ioreg::for_each("IOAccelerator", |accelerator| {
        ioreg::for_each_child(accelerator, "IOService", |child| {
            // The usage first: most connections have none (two in three, on a Mac at rest), and
            // for those the creator, a second round trip to the kernel, is never asked for.
            let Some(usage) = ioreg::property(child, "AppUsage") else { return };
            let Some(entries) = usage.as_array() else { return };
            let time = entries
                .iter()
                .filter_map(|e| e.as_dict())
                .fold(0u64, |sum, e| sum.wrapping_add(e.u64("accumulatedGPUTime").unwrap_or(0)));
            if time == 0 {
                return;
            }
            let creator = ioreg::property(child, "IOUserClientCreator");
            let Some(pid) = creator.as_ref().and_then(|c| c.as_str()).and_then(pid) else { return };
            let slot = totals.entry(pid).or_insert(0);
            *slot = slot.wrapping_add(time);
        });
    });
    totals
}

/// The process number in a creator string such as "pid 414, `WindowServer`".
pub fn pid(creator: &str) -> Option<Pid> {
    let rest = creator.strip_prefix("pid ")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Two readings of `per_process`, a number of seconds apart, turned into what each process used
/// in between and how busy that kept the GPU. Each process is known by its number and start
/// time, so a reused number never inherits another process's total.
pub struct Interval<'a> {
    before: &'a FastMap<Pid, (Date, u64)>,
    seconds: f64,
    known: bool,
    total: u64,
}

impl<'a> Interval<'a> {
    /// `before` is the last reading, `now_read` whether this one found anything. A first
    /// reading, or either one empty, tells nothing: `WindowServer` always has GPU time, so an empty
    /// reading is a failed one, and counting from it would put every process's whole lifetime
    /// into one interval.
    #[must_use]
    pub fn new(before: &'a FastMap<Pid, (Date, u64)>, now_read: bool, seconds: f64) -> Interval<'a> {
        Interval { before, seconds, known: seconds > 0.0 && !before.is_empty() && now_read, total: 0 }
    }

    /// Nanoseconds of GPU time the process used since the last reading, or None when that
    /// can't be told. A process missing from the last reading had used none then. A total that
    /// went down means a connection closed and took its count with it.
    pub fn used(&mut self, pid: Pid, start: Date, ns: u64) -> Option<u64> {
        if !self.known {
            return None;
        }
        let before = self.before.get(&pid).filter(|(s, _)| *s == start).map_or(0, |&(_, n)| n);
        let used = ns.checked_sub(before)?;
        self.total = self.total.saturating_add(used);
        Some(used)
    }

    /// `used` nanoseconds as a percent of the interval. Several queues can run at once, so the
    /// raw figure can pass 100; the GPU itself can't.
    #[must_use]
    pub fn percent(&self, used: u64) -> f64 {
        (used as f64 / (self.seconds * 1e9) * 100.0).min(100.0)
    }

    /// Share of the interval (0 to 1) every process together kept the GPU busy.
    #[must_use]
    pub fn busy(&self) -> Option<f64> {
        self.known.then(|| (self.total as f64 / (self.seconds * 1e9)).min(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(entries: &[(Pid, Date, u64)]) -> FastMap<Pid, (Date, u64)> {
        entries.iter().map(|&(p, d, n)| (p, (d, n))).collect()
    }

    const S: u64 = 1_000_000_000;

    #[test]
    fn a_process_s_share_is_its_gpu_time_over_the_interval() {
        let before = map(&[(1, 10.0, 4 * S)]);
        let mut i = Interval::new(&before, true, 2.0);
        assert_eq!(i.used(1, 10.0, 4 * S + S / 4), Some(S / 4));
        assert_eq!(i.percent(S / 4), 12.5);
        assert_eq!(i.busy(), Some(0.125));
    }

    #[test]
    fn the_gpu_is_as_busy_as_its_processes_add_up_to() {
        let before = map(&[(1, 1.0, 100), (2, 2.0, 5 * S), (3, 3.0, 7)]);
        let mut i = Interval::new(&before, true, 1.0);
        let shares: f64 = [(1, 1.0, 100 + 123_456_789), (2, 2.0, 5 * S + 1), (3, 3.0, 7 + 98_765_432)].iter().map(|&(p, d, n)| {
                let used = i.used(p, d, n).unwrap();
                i.percent(used)
            })
            .sum();
        assert_eq!(i.busy(), Some(f64::from(123_456_789 + 1 + 98_765_432) / 1e9));
        assert!((shares / 100.0 - i.busy().unwrap()).abs() < 1e-15);
    }

    #[test]
    fn a_process_new_since_the_last_reading_counts_all_its_time() {
        let before = map(&[(1, 1.0, 50)]);
        let mut i = Interval::new(&before, true, 1.0);
        assert_eq!(i.used(2, 5.0, S / 10), Some(S / 10));
        assert_eq!(i.busy(), Some(0.1));
    }

    #[test]
    fn a_reused_process_number_starts_from_nothing() {
        // Process 7 ended with 9 s of GPU time; a new process 7 has used 0.3 s.
        let before = map(&[(7, 1.0, 9 * S)]);
        let mut i = Interval::new(&before, true, 1.0);
        assert_eq!(i.used(7, 2.0, 3 * S / 10), Some(3 * S / 10));
    }

    #[test]
    fn a_closed_connection_is_skipped_not_wrapped() {
        let before = map(&[(1, 1.0, 9 * S), (2, 2.0, S)]);
        let mut i = Interval::new(&before, true, 1.0);
        assert_eq!(i.used(1, 1.0, 2 * S), None);
        assert_eq!(i.used(2, 2.0, S + S / 2), Some(S / 2));
        assert_eq!(i.busy(), Some(0.5));
    }

    #[test]
    fn overlapping_queues_never_make_more_than_the_whole_gpu() {
        let before = map(&[(1, 1.0, 0), (2, 2.0, 0)]);
        let mut i = Interval::new(&before, true, 1.0);
        let a = i.used(1, 1.0, 3 * S / 2).unwrap();
        i.used(2, 2.0, S).unwrap();
        assert_eq!(i.percent(a), 100.0);
        assert_eq!(i.busy(), Some(1.0));
    }

    #[test]
    fn a_first_failed_or_instant_reading_tells_nothing() {
        let empty = FastMap::default();
        let before = map(&[(1, 1.0, 0)]);
        for mut i in [Interval::new(&empty, true, 1.0), Interval::new(&before, false, 1.0), Interval::new(&before, true, 0.0)] {
            assert_eq!(i.used(1, 1.0, 5 * S), None);
            assert_eq!(i.busy(), None);
        }
    }

    #[test]
    fn an_idle_gpu_is_exactly_zero() {
        let before = map(&[(1, 1.0, 42)]);
        let mut i = Interval::new(&before, true, 1.0);
        assert_eq!(i.used(1, 1.0, 42), Some(0));
        assert_eq!(i.busy(), Some(0.0));
    }

    #[test]
    fn creators_name_their_process() {
        assert_eq!(pid("pid 414, WindowServer"), Some(414));
        assert_eq!(pid("pid 7"), Some(7));
        assert_eq!(pid("WindowServer"), None);
    }
}

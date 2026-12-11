//! Local calendar arithmetic over [`Date`] (seconds since 1970), using the system time zone.

use crate::sys::Date;
use std::ffi::CStr;

fn tm(date: Date) -> libc::tm {
    let t = date.floor() as libc::time_t;
    unsafe {
        let mut out: libc::tm = std::mem::zeroed();
        libc::localtime_r(&raw const t, &raw mut out);
        out
    }
}

/// `strftime` in the local time zone.
pub fn format(date: Date, pattern: &str) -> String {
    let t = tm(date);
    let pat = crate::cf::cstr(pattern);
    let mut buf = [0 as libc::c_char; 256];
    unsafe {
        let n = libc::strftime(buf.as_mut_ptr(), buf.len(), pat.as_ptr(), &raw const t);
        if n == 0 {
            return String::new();
        }
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    }
}

/// The time `date` becomes when `change` has adjusted its broken-down local form.
fn adjusted(date: Date, change: impl FnOnce(&mut libc::tm)) -> Date {
    let mut t = tm(date);
    change(&mut t);
    t.tm_isdst = -1;
    unsafe { libc::mktime(&raw mut t) as f64 }
}

/// Midnight at the start of the local day containing `date`.
pub fn start_of_day(date: Date) -> Date {
    adjusted(date, |t| (t.tm_hour, t.tm_min, t.tm_sec) = (0, 0, 0))
}

/// The start of the local hour containing `date`.
pub fn start_of_hour(date: Date) -> Date {
    adjusted(date, |t| (t.tm_min, t.tm_sec) = (0, 0))
}

/// The same wall-clock time `days` days later (or earlier), across daylight-saving changes.
pub fn add_days(date: Date, days: i32) -> Date {
    adjusted(date, |t| t.tm_mday += days) + date.fract()
}

pub fn same_day(a: Date, b: Date) -> bool {
    let (x, y) = (tm(a), tm(b));
    x.tm_year == y.tm_year && x.tm_yday == y.tm_yday
}

/// The local hour (0–23).
pub fn hour(date: Date) -> i32 {
    tm(date).tm_hour
}

/// Day of the week, 1 = Sunday … 7 = Saturday, as Foundation counts it.
pub fn weekday(date: Date) -> i32 {
    tm(date).tm_wday + 1
}

/// A calendar date and time of day, as written on a clock.
#[derive(Clone, Copy, Debug)]
pub struct Civil {
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
    pub second: i32,
}

/// A date from local components.
pub fn make(civil: Civil) -> Date {
    let mut t = components(civil);
    t.tm_isdst = -1;
    unsafe { libc::mktime(&raw mut t) as f64 }
}

/// A date in UTC from components, for parsing stamps that carry their own offset.
pub fn make_utc(civil: Civil) -> Date {
    unsafe { libc::timegm(&mut components(civil)) as f64 }
}

fn components(Civil { year, month, day, hour, minute, second }: Civil) -> libc::tm {
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    (t.tm_year, t.tm_mon, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec) = (year - 1900, month - 1, day, hour, minute, second);
    t
}

/// Dates as Swift's `JSONEncoder` writes them by default: seconds since 1 January 2001. Files
/// Palm wrote before it was rewritten in Rust stay readable, and stay readable by it.
pub mod swift_date {
    use crate::cf::CF_EPOCH_OFFSET;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(date: &f64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_f64(date - CF_EPOCH_OFFSET)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
        Ok(f64::deserialize(d)? + CF_EPOCH_OFFSET)
    }

    /// The same, for an optional date.
    pub mod option {
        use super::{CF_EPOCH_OFFSET, Deserialize, Deserializer, Serializer};
        pub fn serialize<S: Serializer>(date: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
            match date {
                Some(d) => s.serialize_some(&(d - CF_EPOCH_OFFSET)),
                None => s.serialize_none(),
            }
        }
        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
            Ok(Option::<f64>::deserialize(d)?.map(|v| v + CF_EPOCH_OFFSET))
        }
    }
}

/// Whether `interval` seconds have passed since `last`. A clock set back (by hand, or by a time
/// sync) puts `last` in the future; that counts as due, or every reading would stand still until
/// the clock caught up.
pub fn due(now: Date, last: Date, interval: f64) -> bool {
    let since = now - last;
    !(0.0..interval).contains(&since)
}

#[cfg(test)]
mod due_tests {
    use super::due;

    #[test]
    fn due_after_the_interval_not_before() {
        assert!(!due(105.0, 100.0, 10.0));
        assert!(due(110.0, 100.0, 10.0));
        assert!(due(200.0, 100.0, 10.0));
    }

    #[test]
    fn a_clock_set_back_is_due() {
        assert!(due(50.0, 100.0, 10.0));
    }
}

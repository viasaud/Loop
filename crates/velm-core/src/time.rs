//! Local calendar arithmetic over [`Date`] (seconds since 1970), using the system time zone.

use crate::sys::Date;
use std::ffi::CStr;

fn tm(date: Date) -> libc::tm {
    let t = date.floor() as libc::time_t;
    unsafe {
        let mut out: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut out);
        out
    }
}

/// `strftime` in the local time zone.
pub fn format(date: Date, pattern: &str) -> String {
    let t = tm(date);
    let pat = crate::cf::cstr(pattern);
    let mut buf = [0 as libc::c_char; 256];
    unsafe {
        let n = libc::strftime(buf.as_mut_ptr(), buf.len(), pat.as_ptr(), &t);
        if n == 0 {
            return String::new();
        }
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    }
}

/// Midnight at the start of the local day containing `date`.
pub fn start_of_day(date: Date) -> Date {
    let mut t = tm(date);
    t.tm_hour = 0;
    t.tm_min = 0;
    t.tm_sec = 0;
    t.tm_isdst = -1;
    unsafe { libc::mktime(&mut t) as f64 }
}

/// The start of the local hour containing `date`.
pub fn start_of_hour(date: Date) -> Date {
    let mut t = tm(date);
    t.tm_min = 0;
    t.tm_sec = 0;
    t.tm_isdst = -1;
    unsafe { libc::mktime(&mut t) as f64 }
}

/// The same wall-clock time `days` days later (or earlier), across daylight-saving changes.
pub fn add_days(date: Date, days: i32) -> Date {
    let mut t = tm(date);
    t.tm_mday += days;
    t.tm_isdst = -1;
    unsafe { libc::mktime(&mut t) as f64 + date.fract() }
}

pub fn same_day(a: Date, b: Date) -> bool {
    let (x, y) = (tm(a), tm(b));
    x.tm_year == y.tm_year && x.tm_yday == y.tm_yday
}

/// The local hour (0–23).
pub fn hour(date: Date) -> i32 {
    tm(date).tm_hour
}

/// The local minute (0–59).
pub fn minute(date: Date) -> i32 {
    tm(date).tm_min
}

/// Day of the week, 1 = Sunday … 7 = Saturday, as Foundation counts it.
pub fn weekday(date: Date) -> i32 {
    tm(date).tm_wday + 1
}

/// A date from local components.
pub fn make(year: i32, month: i32, day: i32, hour: i32, minute: i32, second: i32) -> Date {
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    t.tm_year = year - 1900;
    t.tm_mon = month - 1;
    t.tm_mday = day;
    t.tm_hour = hour;
    t.tm_min = minute;
    t.tm_sec = second;
    t.tm_isdst = -1;
    unsafe { libc::mktime(&mut t) as f64 }
}

/// A date in UTC from components, for parsing stamps that carry their own offset.
pub fn make_utc(year: i32, month: i32, day: i32, hour: i32, minute: i32, second: i32) -> Date {
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    t.tm_year = year - 1900;
    t.tm_mon = month - 1;
    t.tm_mday = day;
    t.tm_hour = hour;
    t.tm_min = minute;
    t.tm_sec = second;
    unsafe { libc::timegm(&mut t) as f64 }
}

/// Parses ISO 8601 (or with a space for the T) with a Z, ±hh:mm or ±hhmm offset, with or
/// without fractional seconds.
pub fn parse_iso8601(text: &str) -> Option<Date> {
    let s = text.trim();
    if s.len() < 19 {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<i32>().ok());
    let (y, mo, d, h, mi, se) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    let mut rest = &s[19..];
    let mut frac = 0.0;
    if let Some(r) = rest.strip_prefix('.') {
        let digits: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
        frac = format!("0.{digits}").parse().unwrap_or(0.0);
        rest = &r[digits.len()..];
    }
    let base = make_utc(y, mo, d, h, mi, se) + frac;
    if rest.is_empty() || rest == "Z" {
        return Some(base);
    }
    let sign = match rest.chars().next()? {
        '+' => 1.0,
        '-' => -1.0,
        _ => return None,
    };
    let off = rest[1..].replace(':', "");
    if off.len() < 4 {
        return None;
    }
    let oh: f64 = off[0..2].parse().ok()?;
    let om: f64 = off[2..4].parse().ok()?;
    Some(base - sign * (oh * 3600.0 + om * 60.0))
}

/// Dates as Swift's `JSONEncoder` writes them by default: seconds since 1 January 2001. Files
/// Velm wrote before it was rewritten in Rust stay readable, and stay readable by it.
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
        use super::*;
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

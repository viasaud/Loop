//! The one place a count becomes a coordinate and back: pixel maths is in `f64`, counts and
//! indices in `usize`, and `as` between them is written here once, saturating, never elsewhere.

/// The unsigned numbers [`fl`] takes, so a negative one can't reach it and come out huge.
pub trait Unsigned {
    fn wide(self) -> u64;
}

impl Unsigned for u64 {
    fn wide(self) -> u64 {
        self
    }
}

impl Unsigned for usize {
    fn wide(self) -> u64 {
        u64::try_from(self).unwrap_or(u64::MAX)
    }
}

/// A count as a coordinate.
#[allow(clippy::as_conversions, clippy::cast_precision_loss, reason = "the one count to coordinate conversion")]
pub fn fl(n: impl Unsigned) -> f64 {
    n.wide() as f64
}

/// A whole number as a coordinate.
#[allow(clippy::as_conversions, clippy::cast_precision_loss, reason = "the one whole number to coordinate conversion")]
pub fn fli(n: i64) -> f64 {
    n as f64
}

/// The index a coordinate falls on: its whole part, 0 below 0.
#[allow(clippy::as_conversions, clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "the one saturating float to index conversion")]
pub fn index(x: f64) -> usize {
    x as usize
}

/// A pixel count from a coordinate: its whole part, saturating.
pub fn to_px(x: f64) -> isize {
    isize::try_from(whole(x)).unwrap_or(isize::MAX)
}

/// A coordinate as the whole number it truncates to, saturating.
#[allow(clippy::as_conversions, clippy::cast_possible_truncation, reason = "the one saturating float to integer conversion")]
pub fn whole(x: f64) -> i64 {
    x as i64
}

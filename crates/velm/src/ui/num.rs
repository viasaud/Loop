//! The one place a count becomes a coordinate and back: pixel maths is in `f64`, counts and
//! indices in `usize`, and `as` between them is written here once, saturating, never elsewhere.

/// A count (or any unsigned number) as a coordinate, rounded to nearest as `as` would.
pub fn fl(n: impl TryInto<u64>) -> f64 {
    let n = n.try_into().unwrap_or(u64::MAX);
    f64::from(u32::try_from(n >> 32).unwrap_or(u32::MAX)) * 4_294_967_296.0 + f64::from(u32::try_from(n & 0xFFFF_FFFF).unwrap_or(u32::MAX))
}

/// A whole number as a coordinate.
pub fn fli(n: i64) -> f64 {
    f64::from(i32::try_from(n).unwrap_or(if n < 0 { i32::MIN } else { i32::MAX }))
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

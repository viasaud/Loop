//! Velm's mark, the spark: two zigzag strokes and two rays turning round the centre of a
//! 1024-point grid (y downwards, as in SVG), turned 45 degrees, with square ends and sharp
//! corners. The app icon (`make-icon`) and the menu bar item both draw it from here.

/// The zigzags' stroke on the grid, the app icon's and, scaled down with the rest, the menu bar's.
pub const STROKE: f64 = 50.0;
/// The rays' stroke, a little heavier, so the spark has a firm middle.
pub const RAY_STROKE: f64 = 55.0;
/// The zigzags stand 30 points further up and down than they first did, for room round the rays:
/// 30/√2 along each axis of the unturned grid.
pub const ZIGZAGS: [&str; 2] = ["M 190.79 490.79 L 370.79 490.79 L 280.79 280.79 L 490.79 370.79 L 490.79 190.79", "M 833.21 533.21 L 653.21 533.21 L 743.21 743.21 L 533.21 653.21 L 533.21 833.21"];
// The two loose rays start well clear of the centre, so the heavy strokes keep air between them,
// and reach 315 out.
pub const RAYS: [&str; 2] = ["M 618 406 L 734.61 289.39", "M 406 618 L 289.39 734.61"];
/// The turn every stroke is given about the grid's centre.
pub const TURN_DEGREES: f64 = 45.0;
/// How far the rays reach from the centre, side to side, their square ends included: the
/// spark's half width. The zigzags' peaks, which come to points, reach a little further up and down.
pub const REACH: f64 = 315.0 + RAY_STROKE / 2.0;

/// The corners of each stroke, unturned, with its width.
pub fn strokes() -> Vec<(Vec<(f64, f64)>, f64)> {
    let zigzags = ZIGZAGS.iter().map(|p| (points(p), STROKE));
    zigzags.chain(RAYS.iter().map(|p| (points(p), RAY_STROKE))).collect()
}

/// The corners of one of the paths above, as (x, y) on the grid.
pub fn points(path: &str) -> Vec<(f64, f64)> {
    let numbers: Vec<f64> = path.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).filter_map(|s| s.parse().ok()).collect();
    numbers.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0], c[1])).collect()
}

//! Velm's mark, the spark: two zigzag strokes and two rays turning round the centre of a
//! 1024-point grid (y downwards, as in SVG), turned 45 degrees, with square ends and sharp
//! corners. The app icon (`make-icon`) and the menu bar item both draw it from here.

/// The stroke on the grid, the app icon's and, scaled down with the rest, the menu bar's.
pub const STROKE: f64 = 50.0;
pub const ZIGZAGS: [&str; 2] = ["M 212 512 L 392 512 L 302 302 L 512 392 L 512 212", "M 812 512 L 632 512 L 722 722 L 512 632 L 512 812"];
// The two loose rays start well clear of the centre, so the heavy strokes keep air between them.
pub const RAYS: [&str; 2] = ["M 618 406 L 724 300", "M 406 618 L 300 724"];
/// The turn every stroke is given about the grid's centre.
pub const TURN_DEGREES: f64 = 45.0;
/// How far the rays reach from the centre, side to side, their square ends included: the
/// spark's half width. The zigzags' peaks, which come to points, reach a little further up and down.
pub const REACH: f64 = 300.0 + STROKE / 2.0;

/// The corners of each stroke, unturned.
pub fn strokes() -> Vec<Vec<(f64, f64)>> {
    ZIGZAGS.iter().chain(RAYS.iter()).map(|p| points(p)).collect()
}

fn points(path: &str) -> Vec<(f64, f64)> {
    let numbers: Vec<f64> = path.split(|c: char| !(c.is_ascii_digit() || c == '.')).filter_map(|s| s.parse().ok()).collect();
    numbers.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0], c[1])).collect()
}

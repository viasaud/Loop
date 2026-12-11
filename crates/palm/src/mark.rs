//! Palm's mark, the asterisk: seven arms with slightly rounded ends (none pointing down), read from the app
//! icon's own drawing (Resources/AppIcon.icon) so the menu bar item and the icon stay one shape.
//! The drawing is on a 1024-point grid, y downwards as in SVG, straight segments only (its curves
//! already flattened), absolute coordinates, filled even-odd.

const DRAWING: &str = include_str!("../../../Resources/AppIcon.icon/Assets/mark.svg");

/// The middle of the grid, which the asterisk is centred on.
const CENTRE: f64 = 512.0;

/// Each closed outline of the drawing, as (x, y) corners on the grid.
fn outlines() -> Vec<Vec<(f64, f64)>> {
    let d = DRAWING.split(" d=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
    d.split('M').filter(|s| !s.is_empty()).map(points).collect()
}

/// How far the asterisk reaches sideways from the centre, its widest corner.
fn half_width(outlines: &[Vec<(f64, f64)>]) -> f64 {
    outlines.iter().flatten().map(|&(x, _)| (x - CENTRE).abs()).fold(0.0, f64::max)
}

/// The asterisk's centre and the tip of each arm on the grid, read from the outline: the centre
/// sits on the level arm, and each arm reaches as far as the outline does along its direction.
fn arms() -> ((f64, f64), Vec<(f64, f64)>) {
    let corners: Vec<(f64, f64)> = outlines().into_iter().flatten().collect();
    let reach = half_width(std::slice::from_ref(&corners));
    let level: Vec<f64> = corners.iter().filter(|&&(x, _)| (x - CENTRE).abs() > reach - 1.0).map(|&(_, y)| y).collect();
    let middle = (CENTRE, level.iter().sum::<f64>() / level.len().max(1) as f64);
    let tips = (0..8)
        .filter_map(|eighth| {
            let angle = f64::from(eighth) * std::f64::consts::FRAC_PI_4;
            let (dx, dy) = (angle.sin(), -angle.cos());
            // The corners on this arm: within about 23 degrees of its direction.
            let along = corners
                .iter()
                .map(|&(x, y)| (x - middle.0, y - middle.1))
                .filter(|&(x, y)| x * dx + y * dy > (x * x + y * y).sqrt() * 0.92)
                .map(|(x, y)| x * dx + y * dy)
                .fold(0.0, f64::max);
            (along > reach / 2.0).then_some((middle.0 + dx * along, middle.1 + dy * along))
        })
        .collect();
    (middle, tips)
}

/// The asterisk as one line from its centre to each arm's tip, `width` points across and boxed
/// around `centre`, to stroke at a weight of its own where the filled outline is too heavy (the
/// menu bar). `y_up` for a context whose y grows upwards (the menu bar's), else y grows downwards.
pub fn skeleton(centre: crate::ui::geom::Point, width: f64, y_up: bool) -> crate::ui::paint::Path {
    let (middle, tips) = arms();
    let scale = width / 2.0 / half_width(&outlines());
    let flip = if y_up { -1.0 } else { 1.0 };
    // With no arm pointing down, the crossing sits below the middle of the drawing's box.
    let (top, bottom) = tips.iter().fold((middle.1, middle.1), |(t, b), &(_, y)| (t.min(y), b.max(y)));
    let place = |(x, y): (f64, f64)| crate::ui::geom::Point::new(centre.x + (x - middle.0) * scale, centre.y + flip * (y - (top + bottom) / 2.0) * scale);
    let path = crate::ui::paint::Path::new();
    for &tip in &tips {
        path.move_to(place(middle));
        path.line_to(place(tip));
    }
    path
}

fn points(path: &str) -> Vec<(f64, f64)> {
    let numbers: Vec<f64> = path.split(|c: char| !(c.is_ascii_digit() || c == '.')).filter_map(|s| s.parse().ok()).collect();
    numbers.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0], c[1])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_asterisk_is_read_from_the_icon() {
        let outlines = outlines();
        // One closed outline: seven arms, each with two rounded end corners, meeting the next in one.
        assert_eq!(outlines.len(), 1, "{} outlines", outlines.len());
        assert!(outlines[0].len() > 21, "{} corners", outlines[0].len());
        let w = half_width(&outlines);
        assert!((250.0..=450.0).contains(&w), "half width {w}");
    }

    #[test]
    fn the_asterisk_has_seven_arms_of_one_length() {
        let ((cx, cy), tips) = arms();
        assert_eq!(tips.len(), 7, "{} arms", tips.len());
        let lengths: Vec<f64> = tips.iter().map(|&(x, y)| ((x - cx).powi(2) + (y - cy).powi(2)).sqrt()).collect();
        let (short, long) = lengths.iter().fold((f64::MAX, 0.0_f64), |(a, b), &l| (a.min(l), b.max(l)));
        assert!(long - short < 2.0, "arm lengths {lengths:?}");
    }
}

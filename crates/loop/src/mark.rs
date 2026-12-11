//! Loop's mark, the asterisk: seven arms with slightly rounded ends (none pointing down), read from the app
//! icon's own drawing (Resources/AppIcon.icon) so the menu bar item and the icon stay one shape.
//! The drawing is on a 1024-point grid, y downwards as in SVG, straight segments only (its curves
//! already flattened), absolute coordinates, filled even-odd.

const DRAWING: &str = include_str!("../../../Resources/AppIcon.icon/Assets/mark.svg");

/// The middle of the grid, which the asterisk is centred on.
pub const CENTRE: f64 = 512.0;

/// Each closed outline of the drawing, as (x, y) corners on the grid.
pub fn outlines() -> Vec<Vec<(f64, f64)>> {
    let d = DRAWING.split(" d=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
    d.split('M').filter(|s| !s.is_empty()).map(points).collect()
}

/// How far the asterisk reaches sideways from the centre, its widest corner.
pub fn half_width(outlines: &[Vec<(f64, f64)>]) -> f64 {
    outlines.iter().flatten().map(|&(x, _)| (x - CENTRE).abs()).fold(0.0, f64::max)
}

/// The asterisk as a path `width` points across, centred on `centre`; `y_up` for a context whose y
/// grows upwards (the menu bar's), else y grows downwards as on Loop's canvases.
pub fn path(centre: crate::ui::geom::Point, width: f64, y_up: bool) -> crate::ui::paint::Path {
    let outlines = outlines();
    let scale = width / 2.0 / half_width(&outlines);
    let flip = if y_up { -1.0 } else { 1.0 };
    let place = |(x, y): (f64, f64)| crate::ui::geom::Point::new(centre.x + (x - CENTRE) * scale, centre.y + flip * (y - CENTRE) * scale);
    let path = crate::ui::paint::Path::new();
    for outline in outlines.iter().filter(|o| !o.is_empty()) {
        path.move_to(place(outline[0]));
        for &corner in &outline[1..] {
            path.line_to(place(corner));
        }
        path.close();
    }
    path.even_odd();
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
}

//! Loop's mark, the link: a rounded ring cut on a slant, its right half dropped, read from the app
//! icon's own drawing (Resources/AppIcon.icon) so the menu bar item and the icon stay one shape.
//! The drawing is on a 1024-point grid, y downwards as in SVG, straight segments only (its curves
//! already flattened), absolute coordinates, filled even-odd.

const DRAWING: &str = include_str!("../../../Resources/AppIcon.icon/Assets/mark.svg");

/// The middle of the grid, which the link is centred on.
pub const CENTRE: f64 = 512.0;

/// Each closed outline of the drawing, as (x, y) corners on the grid.
pub fn outlines() -> Vec<Vec<(f64, f64)>> {
    let d = DRAWING.split(" d=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
    d.split('M').filter(|s| !s.is_empty()).map(points).collect()
}

/// How far the link reaches from the centre, the largest distance of any corner.
pub fn reach(outlines: &[Vec<(f64, f64)>]) -> f64 {
    outlines.iter().flatten().map(|&(x, y)| (x - CENTRE).hypot(y - CENTRE)).fold(0.0, f64::max)
}

fn points(path: &str) -> Vec<(f64, f64)> {
    let numbers: Vec<f64> = path.split(|c: char| !(c.is_ascii_digit() || c == '.')).filter_map(|s| s.parse().ok()).collect();
    numbers.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0], c[1])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_is_read_from_the_icon() {
        let outlines = outlines();
        // Two closed outlines, the ring's two halves meeting along the cut.
        assert_eq!(outlines.len(), 2, "{} outlines", outlines.len());
        assert!(outlines.iter().all(|o| o.len() >= 3));
        let r = reach(&outlines);
        assert!((300.0..=450.0).contains(&r), "reach {r}");
    }
}

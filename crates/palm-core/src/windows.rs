//! Where a window goes for each window-snapping action: pure geometry, no AppKit.
//!
//! Every rectangle here has its origin at the top left of the desktop with y growing downward, as
//! Accessibility reports windows. AppKit's screens count from the bottom left; the app converts
//! once, as it reads the screens, so nothing here ever sees that.

/// A rectangle, origin top left, y down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn centre(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// Whether the two share any area (touching edges don't).
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.x + other.w && other.x < self.x + self.w && self.y < other.y + other.h && other.y < self.y + self.h
    }

    /// Whether every edge is within `TOLERANCE` points of `other`'s.
    pub fn matches(&self, other: &Rect) -> bool {
        [self.x - other.x, self.y - other.y, self.w - other.w, self.h - other.h].iter().all(|d| d.abs() <= TOLERANCE)
    }
}

/// How far, in points, a window may be off a size and still count as being at it: apps round
/// sizes and enforce minimums.
pub const TOLERANCE: f64 = 6.0;

/// The gap every placed window leaves to the screen's edges and to its neighbours, as a share of
/// the screen's shorter side. Only Maximize fills the screen to its edges.
const MARGIN: f64 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    LeftThird,
    RightThird,
    LeftTwoThirds,
    RightTwoThirds,
    Maximize,
    AlmostMaximize,
    /// Centred, 95%, 80%, 65% and 50% of the screen each way.
    Fill95,
    Fill80,
    Fill65,
    Fill50,
    Center,
    NextScreen,
    PreviousScreen,
    Undo,
}

/// `r` with `by` taken off every side.
fn inset(r: Rect, by: f64) -> Rect {
    Rect::new(r.x + by, r.y + by, r.w - 2.0 * by, r.h - 2.0 * by)
}

/// The gap round placed windows on `screen`.
fn margin(screen: Rect) -> f64 {
    screen.w.min(screen.h) * MARGIN
}

/// The part of `screen` at fractions of it: `x`, `y`, `w`, `h` each from 0 to 1, with the margin
/// round it. Half the margin comes off the screen and half off the part, so a part's gap to the
/// edge and to the part beside it are the same.
fn part(screen: Rect, x: f64, y: f64, w: f64, h: f64) -> Rect {
    let half = margin(screen) / 2.0;
    let area = inset(screen, half);
    inset(Rect::new(area.x + area.w * x, area.y + area.h * y, area.w * w, area.h * h), half)
}

/// The middle of `screen`, `share` of it each way.
fn centred(screen: Rect, share: f64) -> Rect {
    let (w, h) = (screen.w * share, screen.h * share);
    Rect::new(screen.x + (screen.w - w) / 2.0, screen.y + (screen.h - h) / 2.0, w, h)
}

/// Where `action` first puts a window on `screen` (its visible frame), whatever the window is now.
/// The actions that don't resize on one screen (`NextScreen`, `PreviousScreen`, `Undo`) give the
/// screen itself, as they are not decided here.
fn base(action: Action, window: Rect, screen: Rect) -> Rect {
    const THIRD: f64 = 1.0 / 3.0;
    match action {
        Action::LeftHalf => part(screen, 0.0, 0.0, 0.5, 1.0),
        Action::RightHalf => part(screen, 0.5, 0.0, 0.5, 1.0),
        Action::TopHalf => part(screen, 0.0, 0.0, 1.0, 0.5),
        Action::BottomHalf => part(screen, 0.0, 0.5, 1.0, 0.5),
        Action::TopLeft => part(screen, 0.0, 0.0, 0.5, 0.5),
        Action::TopRight => part(screen, 0.5, 0.0, 0.5, 0.5),
        Action::BottomLeft => part(screen, 0.0, 0.5, 0.5, 0.5),
        Action::BottomRight => part(screen, 0.5, 0.5, 0.5, 0.5),
        Action::LeftThird => part(screen, 0.0, 0.0, THIRD, 1.0),
        Action::RightThird => part(screen, 2.0 * THIRD, 0.0, THIRD, 1.0),
        Action::LeftTwoThirds => part(screen, 0.0, 0.0, 2.0 * THIRD, 1.0),
        Action::RightTwoThirds => part(screen, THIRD, 0.0, 2.0 * THIRD, 1.0),
        Action::Maximize | Action::NextScreen | Action::PreviousScreen | Action::Undo => screen,
        Action::AlmostMaximize => part(screen, 0.0, 0.0, 1.0, 1.0),
        Action::Fill95 => centred(screen, 0.95),
        Action::Fill80 => centred(screen, 0.8),
        Action::Fill65 => centred(screen, 0.65),
        Action::Fill50 => centred(screen, 0.5),
        Action::Center => {
            let room = inset(screen, margin(screen));
            let (w, h) = (window.w.min(room.w), window.h.min(room.h));
            Rect::new(screen.x + (screen.w - w) / 2.0, screen.y + (screen.h - h) / 2.0, w, h)
        }
    }
}

/// The sizes pressing a direction again steps through, in order.
fn cycle(action: Action) -> &'static [Action] {
    match action {
        Action::LeftHalf => &[Action::LeftHalf, Action::LeftThird, Action::LeftTwoThirds],
        Action::RightHalf => &[Action::RightHalf, Action::RightThird, Action::RightTwoThirds],
        Action::TopHalf
        | Action::BottomHalf
        | Action::TopLeft
        | Action::TopRight
        | Action::BottomLeft
        | Action::BottomRight
        | Action::LeftThird
        | Action::RightThird
        | Action::LeftTwoThirds
        | Action::RightTwoThirds
        | Action::Maximize
        | Action::AlmostMaximize
        | Action::Fill95
        | Action::Fill80
        | Action::Fill65
        | Action::Fill50
        | Action::Center
        | Action::NextScreen
        | Action::PreviousScreen
        | Action::Undo => &[],
    }
}

/// Where `action` puts `window` on `screen`, the screen's visible frame (the menu bar and Dock
/// left out). A window already at a step of the action's cycle goes to the next step; otherwise
/// the first. Moving to another screen and undoing are not decided here: they give `window` back.
pub fn target(action: Action, window: Rect, screen: Rect) -> Rect {
    if matches!(action, Action::NextScreen | Action::PreviousScreen | Action::Undo) {
        return window;
    }
    let steps = cycle(action);
    // The first step that matches is the one the window is at, whichever of the cycle's actions
    // was last pressed, so left then left again steps on even after a different key.
    match steps.iter().position(|&s| window.matches(&base(s, window, screen))) {
        Some(at) => base(steps[(at + 1) % steps.len()], window, screen),
        None => base(action, window, screen),
    }
}

/// `window` carried to the same place and share of another screen, `from` and `to` being the
/// screens' visible frames.
pub fn move_between(window: Rect, from: Rect, to: Rect) -> Rect {
    let (sx, sy) = (to.w / from.w, to.h / from.h);
    let w = (window.w * sx).min(to.w);
    let h = (window.h * sy).min(to.h);
    let x = (to.x + (window.x - from.x) * sx).clamp(to.x, to.x + to.w - w);
    let y = (to.y + (window.y - from.y) * sy).clamp(to.y, to.y + to.h - h);
    Rect::new(x, y, w, h)
}

/// The side of a screen a stashed window is tucked against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

impl Edge {
    pub fn other(self) -> Edge {
        match self {
            Edge::Left => Edge::Right,
            Edge::Right => Edge::Left,
        }
    }
}

/// How much of a tucked window stays on screen, in points.
pub const SLIVER: f64 = 10.0;

/// `window` tucked against `edge` of `screen` (its whole frame), leaving `SLIVER` showing. It
/// keeps its size and its height on the screen, inside `visible` (below the menu bar).
pub fn tucked(window: Rect, edge: Edge, screen: Rect, visible: Rect) -> Rect {
    let shown = SLIVER.min(window.w);
    let x = match edge {
        Edge::Left => screen.x + shown - window.w,
        Edge::Right => screen.x + screen.w - shown,
    };
    let y = window.y.min(visible.y + visible.h - window.h).max(visible.y);
    Rect::new(x, y, window.w, window.h)
}

/// `window` slid fully out against `edge` of `visible`.
pub fn revealed(window: Rect, edge: Edge, visible: Rect) -> Rect {
    let x = match edge {
        Edge::Left => visible.x,
        Edge::Right => visible.x + visible.w - window.w,
    };
    Rect::new(x, window.y, window.w, window.h)
}

/// Where the pointer reveals a window tucked as `frame`: its visible sliver on `screen`, with `pad`
/// points more towards the middle of the screen and above and below.
pub fn hit_zone(frame: Rect, edge: Edge, screen: Rect, pad: f64) -> Rect {
    let (y, h) = (frame.y - pad, frame.h + 2.0 * pad);
    match edge {
        Edge::Left => Rect::new(screen.x, y, frame.x + frame.w - screen.x + pad, h),
        Edge::Right => Rect::new(frame.x - pad, y, screen.x + screen.w - frame.x + pad, h),
    }
}

/// Whether the pointer at `x`, `y` is more than `margin` points outside `frame`.
pub fn outside(frame: Rect, x: f64, y: f64, margin: f64) -> bool {
    !Rect::new(frame.x - margin, frame.y - margin, frame.w + 2.0 * margin, frame.h + 2.0 * margin).contains(x, y)
}

/// The edge to tuck `window` against on `screen`: `wanted`, unless its tucked part would land on
/// another of `screens` (the side shared with another display), then the other edge. When both
/// sides touch a display, `wanted` stays.
pub fn stash_edge(window: Rect, wanted: Edge, screen: Rect, visible: Rect, screens: &[Rect]) -> Edge {
    let lands_on_another = |edge: Edge| {
        let t = tucked(window, edge, screen, visible);
        screens.iter().any(|s| *s != screen && s.intersects(&t))
    };
    if !lands_on_another(wanted) || lands_on_another(wanted.other()) { wanted } else { wanted.other() }
}

/// Converts a rectangle from AppKit's bottom-left origin to the top-left one used here, given the
/// height of the primary screen (the one whose bottom-left corner is the AppKit origin). The flip
/// is its own inverse, so it also takes a rectangle here back to AppKit's.
pub fn from_bottom_left(r: Rect, primary_height: f64) -> Rect {
    Rect::new(r.x, primary_height - (r.y + r.h), r.w, r.h)
}

/// The eight directions of the radial menu, clockwise from east with y down: the halves on the
/// axes, the quarters on the diagonals.
pub const RADIAL: [Action; 8] = [
    Action::RightHalf,
    Action::BottomRight,
    Action::BottomHalf,
    Action::BottomLeft,
    Action::LeftHalf,
    Action::TopLeft,
    Action::TopHalf,
    Action::TopRight,
];

/// The action for a pointer `dx` right and `dy` down of where the menu opened: maximize within
/// `dead` points of it, else the sector of `RADIAL` it points into (each 45 degrees wide, centred
/// on its direction).
pub fn radial_action(dx: f64, dy: f64, dead: f64) -> Action {
    if dx.hypot(dy) < dead {
        return Action::Maximize;
    }
    let turns = dy.atan2(dx).to_degrees().rem_euclid(360.0);
    RADIAL[(((turns + 22.5) / 45.0) as usize) % 8]
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Rect = Rect::new(0.0, 25.0, 1200.0, 775.0);
    const W: Rect = Rect::new(100.0, 100.0, 300.0, 200.0);

    fn t(a: Action) -> Rect {
        target(a, W, S)
    }

    /// The margin on `S`: 1% of its height.
    const M: f64 = 7.75;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn halves() {
        assert_eq!(t(Action::LeftHalf), Rect::new(7.75, 32.75, 588.375, 759.5));
        assert_eq!(t(Action::RightHalf), Rect::new(603.875, 32.75, 588.375, 759.5));
        assert_eq!(t(Action::TopHalf), Rect::new(7.75, 32.75, 1184.5, 375.875));
        assert_eq!(t(Action::BottomHalf), Rect::new(7.75, 416.375, 1184.5, 375.875));
    }

    #[test]
    fn quarters() {
        assert_eq!(t(Action::TopLeft), Rect::new(7.75, 32.75, 588.375, 375.875));
        assert_eq!(t(Action::TopRight), Rect::new(603.875, 32.75, 588.375, 375.875));
        assert_eq!(t(Action::BottomLeft), Rect::new(7.75, 416.375, 588.375, 375.875));
        assert_eq!(t(Action::BottomRight), Rect::new(603.875, 416.375, 588.375, 375.875));
    }

    #[test]
    fn neighbours_and_edges_have_the_same_gap() {
        let (l, r) = (t(Action::LeftHalf), t(Action::RightHalf));
        assert!(near(l.x - S.x, M) && near(r.x - (l.x + l.w), M) && near(S.x + S.w - (r.x + r.w), M));
        let (l3, r23) = (t(Action::LeftThird), t(Action::RightTwoThirds));
        assert!(near(r23.x - (l3.x + l3.w), M) && near(S.x + S.w - (r23.x + r23.w), M));
        let (top, bottom) = (t(Action::TopHalf), t(Action::BottomHalf));
        assert!(near(top.y - S.y, M) && near(bottom.y - (top.y + top.h), M) && near(S.y + S.h - (bottom.y + bottom.h), M));
    }

    #[test]
    fn maximize_fills_and_almost_keeps_the_margin() {
        assert_eq!(t(Action::Maximize), S);
        assert_eq!(t(Action::AlmostMaximize), Rect::new(7.75, 32.75, 1184.5, 759.5));
    }

    #[test]
    fn fills_are_centred_shares() {
        let f = t(Action::Fill95);
        assert!(near(f.w, 1140.0) && near(f.h, 736.25) && near(f.x, 30.0) && near(f.y, 44.375));
        assert_eq!(t(Action::Fill80), Rect::new(120.0, 102.5, 960.0, 620.0));
        let f = t(Action::Fill65);
        assert!(near(f.w, 780.0) && near(f.h, 503.75) && near(f.x, 210.0) && near(f.y, 160.625));
        assert_eq!(t(Action::Fill50), Rect::new(300.0, 218.75, 600.0, 387.5));
    }

    #[test]
    fn center_keeps_size_and_clamps() {
        assert_eq!(t(Action::Center), Rect::new(450.0, 312.5, 300.0, 200.0));
        let big = Rect::new(0.0, 0.0, 2000.0, 100.0);
        assert_eq!(target(Action::Center, big, S), Rect::new(7.75, 362.5, 1184.5, 100.0));
    }

    #[test]
    fn screen_and_undo_actions_leave_the_window() {
        for a in [Action::NextScreen, Action::PreviousScreen, Action::Undo] {
            assert_eq!(t(a), W);
        }
    }

    const CYCLE: [f64; 4] = [588.375, 389.666_666_666_666_63, 787.083_333_333_333_3, 588.375];

    #[test]
    fn left_cycles_half_third_two_thirds() {
        let mut w = W;
        for width in CYCLE {
            w = target(Action::LeftHalf, w, S);
            assert!(near(w.w, width));
            assert!(near(w.x, M));
        }
    }

    #[test]
    fn right_cycles_and_stays_at_the_right_edge() {
        let mut w = W;
        for width in CYCLE {
            w = target(Action::RightHalf, w, S);
            assert!(near(w.w, width));
            assert!(near(w.x + w.w, S.x + S.w - M));
        }
    }

    #[test]
    fn a_close_window_counts_as_matching() {
        let close = Rect::new(9.75, 34.75, 586.375, 757.5);
        assert!(near(target(Action::LeftHalf, close, S).w, CYCLE[1]));
        let far = Rect::new(27.75, 32.75, 588.375, 759.5);
        assert!(near(target(Action::LeftHalf, far, S).w, CYCLE[0]));
    }

    #[test]
    fn top_and_bottom_do_not_cycle() {
        let top = target(Action::TopHalf, W, S);
        assert_eq!(target(Action::TopHalf, top, S), top);
    }

    #[test]
    fn other_actions_do_not_cycle() {
        let q = t(Action::TopLeft);
        assert_eq!(target(Action::TopLeft, q, S), q);
    }

    #[test]
    fn moving_between_screens_keeps_place_and_share() {
        let to = Rect::new(1200.0, 0.0, 2400.0, 1550.0);
        let w = Rect::new(600.0, 25.0, 600.0, 775.0);
        assert_eq!(move_between(w, S, to), Rect::new(1200.0 + 1200.0, 0.0 + (0.0), 1200.0, 1550.0));
    }

    #[test]
    fn a_window_too_big_for_the_other_screen_is_clamped() {
        let to = Rect::new(0.0, 0.0, 100.0, 100.0);
        let r = move_between(Rect::new(0.0, 0.0, 1200.0, 775.0), S.into_origin(), to);
        assert!(r.w <= 100.0 && r.h <= 100.0 && to.contains(r.x, r.y));
    }

    #[test]
    fn the_radial_menu_maps_directions_to_actions() {
        let go = |dx: f64, dy: f64| radial_action(dx, dy, 20.0);
        assert_eq!(go(3.0, -4.0), Action::Maximize);
        assert_eq!(go(50.0, 0.0), Action::RightHalf);
        assert_eq!(go(-50.0, 0.0), Action::LeftHalf);
        assert_eq!(go(0.0, -50.0), Action::TopHalf);
        assert_eq!(go(0.0, 50.0), Action::BottomHalf);
        assert_eq!(go(40.0, -40.0), Action::TopRight);
        assert_eq!(go(-40.0, -40.0), Action::TopLeft);
        assert_eq!(go(-40.0, 40.0), Action::BottomLeft);
        assert_eq!(go(40.0, 40.0), Action::BottomRight);
        // Just either side of a sector's edge (22.5 degrees).
        assert_eq!(go(50.0, 20.0), Action::RightHalf);
        assert_eq!(go(50.0, 25.0), Action::BottomRight);
        assert_eq!(go(50.0, -20.0), Action::RightHalf);
        assert_eq!(go(50.0, -25.0), Action::TopRight);
    }

    #[test]
    fn bottom_left_origin_flips() {
        // A 1000-tall primary screen: a rect 100 up from the bottom, 200 tall, starts 700 down.
        assert_eq!(from_bottom_left(Rect::new(5.0, 100.0, 50.0, 200.0), 1000.0), Rect::new(5.0, 700.0, 50.0, 200.0));
    }

    #[test]
    fn tucking_leaves_a_sliver() {
        let screen = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let visible = Rect::new(0.0, 25.0, 1200.0, 775.0);
        let w = Rect::new(300.0, 100.0, 400.0, 300.0);
        assert_eq!(tucked(w, Edge::Left, screen, visible), Rect::new(-390.0, 100.0, 400.0, 300.0));
        assert_eq!(tucked(w, Edge::Right, screen, visible), Rect::new(1190.0, 100.0, 400.0, 300.0));
        // A window above the menu bar comes down to the visible part.
        let high = Rect::new(300.0, 0.0, 400.0, 300.0);
        assert_eq!(tucked(high, Edge::Left, screen, visible).y, 25.0);
    }

    #[test]
    fn revealing_puts_the_window_against_its_edge() {
        let visible = Rect::new(100.0, 25.0, 1200.0, 775.0);
        let t = Rect::new(-290.0, 100.0, 400.0, 300.0);
        assert_eq!(revealed(t, Edge::Left, visible), Rect::new(100.0, 100.0, 400.0, 300.0));
        assert_eq!(revealed(t, Edge::Right, visible), Rect::new(900.0, 100.0, 400.0, 300.0));
    }

    #[test]
    fn the_hit_zone_is_the_sliver_and_a_margin() {
        let screen = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let left = Rect::new(-390.0, 100.0, 400.0, 300.0);
        assert_eq!(hit_zone(left, Edge::Left, screen, 4.0), Rect::new(0.0, 96.0, 14.0, 308.0));
        let right = Rect::new(1190.0, 100.0, 400.0, 300.0);
        assert_eq!(hit_zone(right, Edge::Right, screen, 4.0), Rect::new(1186.0, 96.0, 14.0, 308.0));
    }

    #[test]
    fn leaving_needs_more_than_the_margin() {
        let f = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert!(!outside(f, 115.0, 50.0, 20.0));
        assert!(outside(f, 125.0, 50.0, 20.0));
        assert!(outside(f, 50.0, -25.0, 20.0));
    }

    #[test]
    fn a_shared_side_gives_way_to_the_other() {
        let left = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let right = Rect::new(1200.0, 0.0, 1200.0, 800.0);
        let w = Rect::new(1300.0, 100.0, 400.0, 300.0);
        let all = [left, right];
        assert_eq!(stash_edge(w, Edge::Left, right, right, &all), Edge::Right);
        assert_eq!(stash_edge(w, Edge::Right, right, right, &all), Edge::Right);
        // A lone screen keeps the wish; so do two sides that both touch a display.
        assert_eq!(stash_edge(w, Edge::Left, right, right, &[right]), Edge::Left);
        let far = Rect::new(2400.0, 0.0, 1200.0, 800.0);
        assert_eq!(stash_edge(w, Edge::Left, right, right, &[left, right, far]), Edge::Left);
    }

    impl Rect {
        fn into_origin(self) -> Rect {
            Rect::new(0.0, 0.0, self.w, self.h)
        }
    }
}

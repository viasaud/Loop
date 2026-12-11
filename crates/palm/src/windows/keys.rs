//! The window shortcuts: the trigger key held and one of these keys pressed (`menu` watches for
//! them). This is the one table both the tap and the Tweaks page read.

use super::{apply, stash, Action};
use palm_core::windows::Edge;

/// One shortcut: what it does, in words, how its key reads, its key code, and the call.
pub struct Binding {
    pub name: &'static str,
    pub key: &'static str,
    pub code: i64,
    pub press: fn(),
}

macro_rules! bind {
    ($name:expr, $key:expr, $code:expr, $action:ident) => {
        Binding { name: $name, key: $key, code: $code, press: || { apply(Action::$action); } }
    };
    ($name:expr, $key:expr, $code:expr, do $call:expr) => {
        Binding { name: $name, key: $key, code: $code, press: || $call }
    };
}

/// Every shortcut, in the order the Tweaks page lists them. Key codes are the ANSI layout's.
pub const BINDINGS: [Binding; 21] = [
    bind!("Left half", "←", 123, LeftHalf),
    bind!("Right half", "→", 124, RightHalf),
    bind!("Top half", "↑", 126, TopHalf),
    bind!("Bottom half", "↓", 125, BottomHalf),
    bind!("Top left", "U", 32, TopLeft),
    bind!("Top right", "I", 34, TopRight),
    bind!("Bottom left", "J", 38, BottomLeft),
    bind!("Bottom right", "K", 40, BottomRight),
    bind!("Maximize", "↩", 36, Maximize),
    bind!("Almost maximize", "A", 0, AlmostMaximize),
    bind!("95% of the screen", "1", 18, Fill95),
    bind!("80% of the screen", "2", 19, Fill80),
    bind!("65% of the screen", "3", 20, Fill65),
    bind!("50% of the screen", "4", 21, Fill50),
    bind!("Center", "C", 8, Center),
    bind!("Next screen", ".", 47, NextScreen),
    bind!("Previous screen", ",", 43, PreviousScreen),
    bind!("Undo", "Z", 6, Undo),
    bind!("Stash left", "[", 33, do stash::toggle(Edge::Left)),
    bind!("Stash right", "]", 30, do stash::toggle(Edge::Right)),
    bind!("Unstash", "\\", 42, do stash::restore_focused()),
];

/// The shortcut on key code `code`.
pub fn find(code: i64) -> Option<usize> {
    BINDINGS.iter().position(|b| b.code == code)
}

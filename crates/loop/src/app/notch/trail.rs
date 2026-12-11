//! What leaves a list fades out where it was instead of vanishing: a `Trail` keeps a list's items
//! and, for a moment, the ones that just left it; new ones fade in.

use crate::ui::ctx::Ui;
use crate::ui::motion::{self, Tweens};
use std::time::Instant;

/// How long a gone item is kept: well past its fade.
fn life() -> f64 {
    motion::played(0.4)
}

/// The items a list shows under the key of the tween that fades each, and those that just left.
#[derive(Clone)]
pub(super) struct Trail<T> {
    pub live: Vec<(u64, T)>,
    gone: Vec<(u64, T, Instant)>,
    /// Keys new since the list before: seeded clear (`seed`) so they fade in.
    fresh: Vec<u64>,
    /// Whether an item came or went since the list before.
    moved: bool,
}

impl<T: Clone> Trail<T> {
    /// The list `live`, after the one `before` (if any, of the same kind).
    pub fn new(live: Vec<(u64, T)>, before: Option<&Trail<T>>) -> Trail<T> {
        let Some(b) = before else { return Trail { live, gone: Vec::new(), fresh: Vec::new(), moved: false } };
        let is_live = |k: u64| live.iter().any(|l| l.0 == k);
        let left: Vec<_> = b.live.iter().filter(|l| !is_live(l.0)).map(|(k, v)| (*k, v.clone(), Instant::now())).collect();
        let lingering = b.gone.iter().filter(|g| !is_live(g.0) && g.2.elapsed().as_secs_f64() < life()).cloned();
        let fresh: Vec<u64> = live.iter().map(|l| l.0).filter(|k| !b.live.iter().any(|l| l.0 == *k) && !b.gone.iter().any(|g| g.0 == *k)).collect();
        let moved = !left.is_empty() || !fresh.is_empty();
        let gone = lingering.chain(left).collect();
        Trail { live, gone, fresh, moved }
    }

    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Sets the new items' fades clear, so the first frame that draws them fades them in.
    pub fn seed(&self, tweens: &mut Tweens) {
        for k in &self.fresh {
            tweens.ease(*k, 0.0, 0.0);
        }
    }

    /// Draws every item with `draw` (given the item, its strength now, and whether it is still
    /// listed): listed ones fade in over `APPEAR`, gone ones out over `VANISH` until clear.
    pub fn each(&self, ui: &mut Ui, mut draw: impl FnMut(&mut Ui, &T, f64, bool)) {
        for (key, item) in &self.live {
            let strength = ui.fade(*key, 1.0, motion::APPEAR);
            draw(ui, item, strength, true);
        }
        for (key, item, _) in &self.gone {
            let strength = ui.fade(*key, 0.0, motion::VANISH);
            if strength > 0.01 {
                draw(ui, item, strength, false);
            }
        }
    }
}

//! The window menu's and the window keys' trigger, on the shared event tap's thread: holding the
//! chosen key opens the radial menu (`session`) after a short hold, and letting go applies it. A
//! key in `BINDINGS` pressed meanwhile is that shortcut: it runs and is swallowed, and the menu
//! stays away. Any other key, or another modifier, means the key was part of an app's shortcut:
//! nothing opens, or what opened closes, and the press goes through to the app. While the menu is up a left click cycles the
//! sizes (and is swallowed), and Escape cancels.

use super::{keys, session, BINDINGS};
use crate::sys::{locked, CGEventGetFlags, CGEventGetIntegerValueField};
use crate::tweaks::ax;
use crate::tweaks::tap::{bit, CONTROL, COMMAND, FLAGS_CHANGED, AUTOREPEAT, KEYCODE, KEY_DOWN, LEFT_MOUSE_DOWN, LEFT_MOUSE_DRAGGED, LEFT_MOUSE_UP, MODIFIERS, MOUSE_MOVED, OPTION};
use crate::tweaks::{Tweak, Tweaks, WindowTrigger};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::{AcqRel, Relaxed}};
use std::sync::Mutex;

pub const MASK: u64 = bit(FLAGS_CHANGED) | bit(KEY_DOWN) | bit(MOUSE_MOVED) | bit(LEFT_MOUSE_DRAGGED) | bit(LEFT_MOUSE_DOWN) | bit(LEFT_MOUSE_UP);

/// How long the key is held before the menu shows; a shorter press does nothing.
const HOLD: f64 = 0.15;
const ESCAPE: i64 = 53;

/// The Fn flag, and the device-specific bits that say a modifier is the right-hand one.
const FN: u64 = 0x80_0000;
const RIGHT_OPTION: u64 = 0x40;
const RIGHT_COMMAND: u64 = 0x10;
const RIGHT_CONTROL: u64 = 0x2000;

/// The trigger as the tap sees it: zero while the tweak is off, else one more than its index.
static TRIGGER: AtomicU8 = AtomicU8::new(0);
/// Whether the menu may open, and whether the shortcut keys work.
static MENU: AtomicBool = AtomicBool::new(false);
static KEYS: AtomicBool = AtomicBool::new(false);
static MACHINE: Mutex<Machine> = Mutex::new(Machine::new());
/// Where the pointer last was, in the desktop's top-left space, and whether a move is queued.
static X: AtomicU64 = AtomicU64::new(0);
static Y: AtomicU64 = AtomicU64::new(0);
static MOVE_QUEUED: AtomicBool = AtomicBool::new(false);

/// Main thread only.
pub fn set(t: &Tweaks, trusted: bool) {
    let (menu, keys) = (t.has(Tweak::WindowMenu) && trusted, t.has(Tweak::WindowKeys) && trusted);
    MENU.store(menu, Relaxed);
    KEYS.store(keys, Relaxed);
    let on = menu || keys;
    let now = if on { WindowTrigger::ALL.iter().position(|w| *w == t.window_trigger).map_or(1, |i| i as u8 + 1) } else { 0 };
    if TRIGGER.swap(now, Relaxed) != now {
        interrupted();
    }
}

/// The tap went down or the trigger changed: whatever was held is forgotten, and the menu closes.
pub fn interrupted() {
    let effect = locked(&MACHINE).reset();
    run(effect, (0.0, 0.0));
}

/// Where the pointer was at the last move.
pub fn location() -> (f64, f64) {
    MOVE_QUEUED.store(false, Relaxed);
    (f64::from_bits(X.load(Relaxed)), f64::from_bits(Y.load(Relaxed)))
}

/// Called on the tap's thread for every event: false swallows it.
pub fn on_event(kind: u32, event: *mut c_void) -> bool {
    let Some(trigger) = usize::from(TRIGGER.load(Relaxed)).checked_sub(1).and_then(|i| WindowTrigger::ALL.get(i).copied()) else { return true };
    let mut machine = locked(&MACHINE);
    let at = ax::event_location(event);
    match kind {
        FLAGS_CHANGED => {
            // SAFETY: the callback hands a live event to its tweaks, and this only reads it.
            let flags = unsafe { CGEventGetFlags(event) };
            let effect = machine.flags(Keys { held: held(trigger, flags), clean: clean(trigger, flags) });
            run(effect, at);
            true
        }
        KEY_DOWN => {
            // SAFETY: as above.
            let code = unsafe { CGEventGetIntegerValueField(event, KEYCODE) };
            // SAFETY: as above.
            let repeat = unsafe { CGEventGetIntegerValueField(event, AUTOREPEAT) } != 0;
            let bound = if KEYS.load(Relaxed) { keys::find(code) } else { None };
            let press = match bound {
                _ if code == ESCAPE => Press::Escape,
                Some(i) if repeat => Press::Again(i),
                Some(i) => Press::Bound(i),
                None => Press::Other,
            };
            let (effect, pass) = machine.key(press);
            run(effect, at);
            pass
        }
        MOUSE_MOVED | LEFT_MOUSE_DRAGGED => {
            if machine.watching() {
                X.store(at.0.to_bits(), Relaxed);
                Y.store(at.1.to_bits(), Relaxed);
                if machine.showing() && !MOVE_QUEUED.swap(true, AcqRel) {
                    dispatch2::DispatchQueue::main().exec_async(session::moved);
                }
            }
            true
        }
        LEFT_MOUSE_DOWN => {
            let (effect, pass) = machine.click_down();
            run(effect, at);
            pass
        }
        LEFT_MOUSE_UP => machine.click_up(),
        _ => true,
    }
}

/// Whether `trigger`'s key is down in `flags`.
fn held(trigger: WindowTrigger, flags: u64) -> bool {
    let (device, family) = bits(trigger);
    flags & device != 0 && flags & family == family
}

/// Whether no modifier but `trigger`'s own is down in `flags`.
fn clean(trigger: WindowTrigger, flags: u64) -> bool {
    flags & MODIFIERS & !bits(trigger).1 == 0
}

/// The flag that says the key is down, and the modifier family it belongs to (none for Fn).
fn bits(trigger: WindowTrigger) -> (u64, u64) {
    match trigger {
        WindowTrigger::Fn => (FN, 0),
        WindowTrigger::RightOption => (RIGHT_OPTION, OPTION),
        WindowTrigger::RightCommand => (RIGHT_COMMAND, COMMAND),
        WindowTrigger::RightControl => (RIGHT_CONTROL, CONTROL),
    }
}

/// What the tap's thread asks the main thread to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    None,
    /// The key went down: show the menu if still held after `HOLD`; this is which press it was.
    Start(u32),
    Click,
    Finish,
    Cancel,
    /// Shortcut number `.0` in `BINDINGS` was pressed; `.1` says the menu was up and closes first.
    Bind(usize, bool),
}

fn run(effect: Effect, at: (f64, f64)) {
    let main = dispatch2::DispatchQueue::main();
    match effect {
        Effect::None => {}
        Effect::Start(press) => {
            X.store(at.0.to_bits(), Relaxed);
            Y.store(at.1.to_bits(), Relaxed);
            crate::app::dispatch_after(HOLD, move || {
                if locked(&MACHINE).begin(press, MENU.load(Relaxed)) {
                    session::begin(at);
                }
            });
        }
        Effect::Click => main.exec_async(session::click),
        Effect::Finish => main.exec_async(session::finish),
        Effect::Cancel => main.exec_async(session::cancel),
        Effect::Bind(i, menu) => main.exec_async(move || {
            if menu {
                session::cancel();
            }
            (BINDINGS[i].press)();
        }),
    }
}

/// A key that went down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Escape,
    /// Shortcut number `.0` in `BINDINGS`.
    Bound(usize),
    /// The same, an auto-repeat of it.
    Again(usize),
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    /// Held, not yet long enough to show.
    Down,
    /// The menu is up.
    Shown,
    /// Used in a shortcut: nothing happens until the key is let go.
    Spent,
    /// A window shortcut ran: more may follow, and the menu stays away, until the key is let go.
    Keyed,
}

/// What the modifiers say: the trigger is `held`, and no other modifier is down (`clean`).
#[derive(Clone, Copy)]
struct Keys {
    held: bool,
    clean: bool,
}

struct Machine {
    phase: Phase,
    press: u32,
    /// A click was swallowed, so its release is too.
    swallowed: bool,
}

impl Machine {
    const fn new() -> Machine {
        Machine { phase: Phase::Idle, press: 0, swallowed: false }
    }

    /// The modifiers changed.
    fn flags(&mut self, Keys { held, clean }: Keys) -> Effect {
        match (self.phase, held) {
            (Phase::Idle, true) if clean => {
                self.phase = Phase::Down;
                self.press = self.press.wrapping_add(1);
                Effect::Start(self.press)
            }
            (Phase::Idle, true) => {
                self.phase = Phase::Spent;
                Effect::None
            }
            (Phase::Down | Phase::Spent | Phase::Keyed, false) => {
                self.phase = Phase::Idle;
                Effect::None
            }
            (Phase::Shown, false) => {
                self.phase = Phase::Idle;
                Effect::Finish
            }
            (Phase::Down | Phase::Keyed, true) if !clean => {
                self.phase = Phase::Spent;
                Effect::None
            }
            (Phase::Shown, true) if !clean => {
                self.phase = Phase::Spent;
                Effect::Cancel
            }
            _ => Effect::None,
        }
    }

    /// A key went down; says what to do and whether the app gets the key.
    fn key(&mut self, press: Press) -> (Effect, bool) {
        if let Press::Bound(i) | Press::Again(i) = press {
            let again = matches!(press, Press::Again(_));
            return match self.phase {
                Phase::Down | Phase::Keyed => {
                    self.phase = Phase::Keyed;
                    (if again { Effect::None } else { Effect::Bind(i, false) }, false)
                }
                Phase::Shown => {
                    self.phase = Phase::Keyed;
                    (Effect::Bind(i, true), false)
                }
                Phase::Idle | Phase::Spent => (Effect::None, true),
            };
        }
        // Any other key goes through to the app (Right ⌘ 5 is still ⌘5 there), keeps the menu
        // closed, and leaves the window keys working while the hold lasts.
        let escape = press == Press::Escape;
        match self.phase {
            Phase::Down | Phase::Keyed => {
                self.phase = Phase::Keyed;
                (Effect::None, true)
            }
            Phase::Shown => {
                self.phase = Phase::Keyed;
                (Effect::Cancel, !escape)
            }
            Phase::Idle | Phase::Spent => (Effect::None, true),
        }
    }

    /// The hold is over: true if this is the press that is still held and the menu is on, now shown.
    fn begin(&mut self, press: u32, menu: bool) -> bool {
        let yes = menu && self.phase == Phase::Down && self.press == press;
        if yes {
            self.phase = Phase::Shown;
        }
        yes
    }

    /// Whether the pointer's moves matter.
    fn watching(&self) -> bool {
        matches!(self.phase, Phase::Down | Phase::Shown)
    }

    fn showing(&self) -> bool {
        self.phase == Phase::Shown
    }

    /// A left click: says what to do and whether the app gets it.
    fn click_down(&mut self) -> (Effect, bool) {
        match self.phase {
            Phase::Shown => {
                self.swallowed = true;
                (Effect::Click, false)
            }
            // A ⌘-click goes to the app and keeps the menu closed; the window keys still work.
            Phase::Down | Phase::Keyed => {
                self.phase = Phase::Keyed;
                (Effect::None, true)
            }
            Phase::Idle | Phase::Spent => (Effect::None, true),
        }
    }

    /// A left button release: whether the app gets it.
    fn click_up(&mut self) -> bool {
        !std::mem::take(&mut self.swallowed)
    }

    fn reset(&mut self) -> Effect {
        let was = std::mem::replace(&mut self.phase, Phase::Idle);
        self.swallowed = false;
        if was == Phase::Shown { Effect::Cancel } else { Effect::None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_hand_keys_need_their_device_bit() {
        assert!(held(WindowTrigger::RightOption, OPTION | RIGHT_OPTION));
        assert!(!held(WindowTrigger::RightOption, OPTION));
        assert!(held(WindowTrigger::Fn, FN));
        assert!(clean(WindowTrigger::RightCommand, COMMAND | RIGHT_COMMAND));
        assert!(!clean(WindowTrigger::RightCommand, COMMAND | OPTION));
        assert!(!clean(WindowTrigger::Fn, CONTROL | FN));
    }

    #[test]
    fn a_quick_tap_does_nothing() {
        let mut m = Machine::new();
        let Effect::Start(press) = m.flags(Keys { held: true, clean: true }) else { panic!("starts") };
        assert_eq!(m.flags(Keys { held: false, clean: true }), Effect::None);
        assert!(!m.begin(press, true));
    }

    #[test]
    fn a_long_hold_shows_and_release_applies() {
        let mut m = Machine::new();
        let Effect::Start(press) = m.flags(Keys { held: true, clean: true }) else { panic!("starts") };
        assert!(m.begin(press, true));
        assert_eq!(m.click_down(), (Effect::Click, false));
        assert!(!m.click_up());
        assert!(m.click_up());
        assert_eq!(m.flags(Keys { held: false, clean: true }), Effect::Finish);
    }

    #[test]
    fn another_key_keeps_the_menu_away_and_closes_it() {
        let mut m = Machine::new();
        let Effect::Start(press) = m.flags(Keys { held: true, clean: true }) else { panic!("starts") };
        assert_eq!(m.key(Press::Other), (Effect::None, true));
        assert!(!m.begin(press, true));
        assert_eq!(m.flags(Keys { held: false, clean: true }), Effect::None);
        let Effect::Start(press) = m.flags(Keys { held: true, clean: true }) else { panic!("starts") };
        assert!(m.begin(press, true));
        assert_eq!(m.key(Press::Other), (Effect::Cancel, true));
        assert_eq!(m.flags(Keys { held: false, clean: true }), Effect::None);
    }

    #[test]
    fn escape_cancels_and_is_swallowed() {
        let mut m = Machine::new();
        let Effect::Start(press) = m.flags(Keys { held: true, clean: true }) else { panic!("starts") };
        m.begin(press, true);
        assert_eq!(m.key(Press::Escape), (Effect::Cancel, false));
        assert_eq!(m.flags(Keys { held: false, clean: true }), Effect::None);
    }

    #[test]
    fn a_second_modifier_spends_the_hold() {
        let mut m = Machine::new();
        let Effect::Start(press) = m.flags(Keys { held: true, clean: true }) else { panic!("starts") };
        m.begin(press, true);
        assert_eq!(m.flags(Keys { held: true, clean: false }), Effect::Cancel);
        assert_eq!(m.flags(Keys { held: true, clean: true }), Effect::None);
        assert_eq!(m.flags(Keys { held: false, clean: true }), Effect::None);
        assert!(matches!(m.flags(Keys { held: true, clean: true }), Effect::Start(_)));
    }

    #[test]
    fn a_shortcut_runs_swallowed_and_more_follow() {
        let mut m = Machine::new();
        assert!(matches!(m.flags(Keys { held: true, clean: true }), Effect::Start(_)));
        assert_eq!(m.key(Press::Bound(3)), (Effect::Bind(3, false), false));
        assert_eq!(m.key(Press::Again(3)), (Effect::None, false));
        assert_eq!(m.key(Press::Bound(3)), (Effect::Bind(3, false), false));
        assert_eq!(m.key(Press::Bound(5)), (Effect::Bind(5, false), false));
        assert_eq!(m.flags(Keys { held: false, clean: true }), Effect::None);
        assert_eq!(m.key(Press::Bound(3)), (Effect::None, true));
    }

    #[test]
    fn a_shortcut_keeps_the_menu_away() {
        let mut m = Machine::new();
        let Effect::Start(press) = m.flags(Keys { held: true, clean: true }) else { panic!("starts") };
        m.key(Press::Bound(0));
        assert!(!m.begin(press, true));
    }

    #[test]
    fn a_shortcut_closes_the_menu() {
        let mut m = Machine::new();
        let Effect::Start(press) = m.flags(Keys { held: true, clean: true }) else { panic!("starts") };
        assert!(m.begin(press, true));
        assert_eq!(m.key(Press::Bound(2)), (Effect::Bind(2, true), false));
        assert_eq!(m.flags(Keys { held: false, clean: true }), Effect::None);
    }

    #[test]
    fn the_menu_stays_closed_while_it_is_off() {
        let mut m = Machine::new();
        let Effect::Start(press) = m.flags(Keys { held: true, clean: true }) else { panic!("starts") };
        assert!(!m.begin(press, false));
        assert_eq!(m.key(Press::Bound(2)), (Effect::Bind(2, false), false));
    }

    #[test]
    fn an_unbound_key_passes_and_the_window_keys_keep_working() {
        let mut m = Machine::new();
        let Effect::Start(press) = m.flags(Keys { held: true, clean: true }) else { panic!("starts") };
        assert_eq!(m.key(Press::Other), (Effect::None, true));
        assert!(!m.begin(press, true));
        assert_eq!(m.key(Press::Bound(1)), (Effect::Bind(1, false), false));
        assert_eq!(m.key(Press::Other), (Effect::None, true));
        assert_eq!(m.key(Press::Bound(2)), (Effect::Bind(2, false), false));
    }
}

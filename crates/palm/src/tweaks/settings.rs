//! What the Tweaks page chooses, kept in the user defaults beside the other preferences.

use crate::settings::{choices, get, get_string, set_string, Pref};

choices! {
    /// The key that becomes the super key.
    SuperSource {
        CapsLock => ("capsLock", "Caps Lock"),
        RightCommand => ("rightCommand", "Right ⌘"),
        RightOption => ("rightOption", "Right ⌥"),
        RightControl => ("rightControl", "Right ⌃"),
        RightShift => ("rightShift", "Right ⇧"),
    }
}

choices! {
    /// The modifiers the super key holds down.
    SuperModifiers {
        Hyper => ("hyper", "⌃⌥⇧⌘"),
        Meh => ("meh", "⌃⌥⇧"),
        ControlOptionCommand => ("controlOptionCommand", "⌃⌥⌘"),
    }
}

choices! {
    /// What the super key does when pressed and let go on its own.
    SuperTap {
        Nothing => ("nothing", "Nothing"),
        Escape => ("escape", "Press Escape"),
        CapsLock => ("capsLock", "Turn capitals on and off"),
        InputSource => ("inputSource", "Switch input source"),
    }
}

choices! {
    /// The key held to open the window menu.
    WindowTrigger {
        Fn => ("fn", "Fn"),
        RightOption => ("rightOption", "Right ⌥"),
        RightCommand => ("rightCommand", "Right ⌘"),
        RightControl => ("rightControl", "Right ⌃"),
    }
}

/// How long the pointer rests on a window before focus follows, in milliseconds.
pub const FOCUS_DELAYS: [i64; 5] = [0, 100, 250, 500, 1000];

/// The least, and the steps, of the volume limit, in percent.
pub const VOLUME_MIN: i64 = 5;
pub const VOLUME_STEP: i64 = 5;

/// The small system changes with an on/off switch each on the Tweaks page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tweak {
    /// A click on the Dock icon of the app already in front minimizes its windows.
    DockMinimize,
    FocusFollowsMouse,
    FocusWaitForStop,
    SuperKey,
    PastePlain,
    UrlCleaner,
    VolumeLimit,
    FinderDeleteTrashes,
    FinderReturnOpens,
    FinderColumnWidths,
    WindowKeys,
    /// Holding a key opens a radial menu of window positions at the pointer.
    WindowMenu,
}

/// What is fixed about one tweak.
struct Spec {
    tweak: Tweak,
    /// The name it is kept under in the defaults.
    key: &'static str,
    /// Off until chosen, except the one that refines another tweak.
    default_on: bool,
    needs: Needs,
}

/// What a tweak needs of the Mac before it can work.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Needs {
    Nothing,
    /// It watches or changes input, which needs the Accessibility permission.
    Accessibility,
}

const fn spec(tweak: Tweak, key: &'static str, default_on: bool, needs: Needs) -> Spec {
    Spec { tweak, key, default_on, needs }
}

/// One row for each tweak, in the order of the enum.
const SPECS: [Spec; 12] = [
    spec(Tweak::DockMinimize, "tweakDockClick", false, Needs::Accessibility),
    spec(Tweak::FocusFollowsMouse, "tweakFocusFollowsMouse", false, Needs::Accessibility),
    spec(Tweak::FocusWaitForStop, "tweakFocusWaitForStop", true, Needs::Nothing),
    spec(Tweak::SuperKey, "tweakSuperKey", false, Needs::Accessibility),
    spec(Tweak::PastePlain, "tweakPastePlain", false, Needs::Accessibility),
    spec(Tweak::UrlCleaner, "tweakURLCleaner", false, Needs::Nothing),
    spec(Tweak::VolumeLimit, "tweakVolumeLimit", false, Needs::Nothing),
    spec(Tweak::FinderDeleteTrashes, "tweakFinderDelete", false, Needs::Accessibility),
    spec(Tweak::FinderReturnOpens, "tweakFinderReturn", false, Needs::Accessibility),
    spec(Tweak::FinderColumnWidths, "tweakFinderColumns", false, Needs::Nothing),
    spec(Tweak::WindowKeys, "tweakWindowKeys", false, Needs::Accessibility),
    spec(Tweak::WindowMenu, "tweakWindowMenu", false, Needs::Accessibility),
];

impl Tweak {
    pub const ALL: [Tweak; SPECS.len()] = {
        let mut all = [Tweak::DockMinimize; SPECS.len()];
        let mut i = 0;
        while i < all.len() {
            assert!(SPECS[i].tweak as usize == i, "SPECS is in the order of the enum");
            all[i] = SPECS[i].tweak;
            i += 1;
        }
        all
    };

    fn spec(self) -> &'static Spec {
        &SPECS[self as usize]
    }
}

/// Which tweaks are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TweakSet(u32);

impl TweakSet {
    /// Each tweak as its row in the table says.
    const fn defaults() -> TweakSet {
        let (mut bits, mut i) = (0, 0);
        while i < SPECS.len() {
            bits |= (SPECS[i].default_on as u32) << i;
            i += 1;
        }
        TweakSet(bits)
    }

    pub fn has(self, t: Tweak) -> bool {
        self.0 >> t as u32 & 1 == 1
    }

    pub fn set(&mut self, t: Tweak, on: bool) {
        self.0 = self.0 & !(1 << t as u32) | u32::from(on) << t as u32;
    }
}

/// What the Tweaks page chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tweaks {
    pub on: TweakSet,
    pub focus_delay_ms: i64,
    pub super_source: SuperSource,
    pub super_modifiers: SuperModifiers,
    pub super_tap: SuperTap,
    pub window_trigger: WindowTrigger,
    /// The loudest the output volume may be after waking or unlocking, in percent.
    pub volume_max: i64,
}

impl Tweaks {
    /// Every tweak off (and the two that refine another on).
    pub const OFF: Tweaks = Tweaks {
        on: TweakSet::defaults(),
        focus_delay_ms: 250,
        super_source: SuperSource::CapsLock,
        super_modifiers: SuperModifiers::Hyper,
        super_tap: SuperTap::Nothing,
        window_trigger: WindowTrigger::Fn,
        volume_max: 50,
    };

    pub fn has(&self, t: Tweak) -> bool {
        self.on.has(t)
    }

    pub fn load() -> Tweaks {
        let d = Tweaks::OFF;
        let mut on = TweakSet(0);
        for t in Tweak::ALL {
            // The Dock one is stored as a string; only "minimize" turns it on.
            let Spec { key, default_on, .. } = *t.spec();
            on.set(t, if t == Tweak::DockMinimize { get_string(key).as_deref() == Some("minimize") } else { get(key, default_on) });
        }
        Tweaks {
            on,
            focus_delay_ms: Some(get("tweakFocusDelay", d.focus_delay_ms)).filter(|ms| FOCUS_DELAYS.contains(ms)).unwrap_or(d.focus_delay_ms),
            super_source: get("tweakSuperSource", d.super_source),
            super_modifiers: get("tweakSuperModifiers", d.super_modifiers),
            super_tap: get("tweakSuperTap", d.super_tap),
            window_trigger: get("tweakWindowTrigger", d.window_trigger),
            volume_max: get("tweakVolumeMax", d.volume_max).clamp(VOLUME_MIN, 100) / VOLUME_STEP * VOLUME_STEP,
        }
    }

    pub fn save(&self) {
        for t in Tweak::ALL {
            let key = t.spec().key;
            if t == Tweak::DockMinimize {
                set_string(key, if self.has(t) { "minimize" } else { "off" });
            } else {
                self.has(t).write(key);
            }
        }
        self.focus_delay_ms.write("tweakFocusDelay");
        self.super_source.write("tweakSuperSource");
        self.super_modifiers.write("tweakSuperModifiers");
        self.super_tap.write("tweakSuperTap");
        self.window_trigger.write("tweakWindowTrigger");
        self.volume_max.write("tweakVolumeMax");
    }

    /// Whether any tweak that is on needs the Accessibility permission.
    pub fn needs_accessibility(&self) -> bool {
        Tweak::ALL.into_iter().any(|t| self.has(t) && t.spec().needs == Needs::Accessibility)
    }
}

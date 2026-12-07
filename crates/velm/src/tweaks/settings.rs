//! What the Tweaks page chooses, kept in the user defaults beside the other preferences.

use crate::settings::{get_bool, get_i64, get_string, set_bool, set_i64, set_string};

/// A choice among a few named values: its name in the defaults, and its label in Settings.
macro_rules! choices {
    ($(#[$m:meta])* $name:ident { $($v:ident => ($raw:literal, $label:literal)),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($v),+
        }

        impl $name {
            pub const ALL: [$name; [$($name::$v),+].len()] = [$($name::$v),+];
            pub fn raw(self) -> &'static str {
                match self {
                    $($name::$v => $raw),+
                }
            }
            pub fn parse(s: &str) -> Option<$name> {
                Self::ALL.into_iter().find(|v| v.raw() == s)
            }
            pub fn label(self) -> &'static str {
                match self {
                    $($name::$v => $label),+
                }
            }
        }
    };
}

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

/// How long the pointer rests on a window before focus follows, in milliseconds.
pub const FOCUS_DELAYS: [i64; 5] = [0, 100, 250, 500, 1000];

/// The least, and the steps, of the volume limit, in percent.
pub const VOLUME_MIN: i64 = 5;
pub const VOLUME_STEP: i64 = 5;

/// The small system changes the Tweaks page offers, all off until chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tweaks {
    /// A click on the Dock icon of the app already in front minimizes its windows.
    pub dock_minimize: bool,
    pub focus_follows_mouse: bool,
    pub focus_delay_ms: i64,
    pub focus_wait_for_stop: bool,
    pub middle_click: bool,
    pub super_key: bool,
    pub super_source: SuperSource,
    pub super_modifiers: SuperModifiers,
    pub super_tap: SuperTap,
    pub paste_plain: bool,
    pub url_cleaner: bool,
    pub dmg_installer: bool,
    pub dmg_trash_download: bool,
    pub volume_limit: bool,
    /// The loudest the output volume may be after waking or unlocking, in percent.
    pub volume_max: i64,
    pub finder_delete_trashes: bool,
    pub finder_return_opens: bool,
    pub finder_column_widths: bool,
}

impl Tweaks {
    /// Every tweak off.
    pub const OFF: Tweaks = Tweaks {
        dock_minimize: false,
        focus_follows_mouse: false,
        focus_delay_ms: 250,
        focus_wait_for_stop: true,
        middle_click: false,
        super_key: false,
        super_source: SuperSource::CapsLock,
        super_modifiers: SuperModifiers::Hyper,
        super_tap: SuperTap::Nothing,
        paste_plain: false,
        url_cleaner: false,
        dmg_installer: false,
        dmg_trash_download: true,
        volume_limit: false,
        volume_max: 50,
        finder_delete_trashes: false,
        finder_return_opens: false,
        finder_column_widths: false,
    };

    pub fn load() -> Tweaks {
        let d = Tweaks::OFF;
        Tweaks {
            // Stored as the choice it once was among several; only "minimize" is kept.
            dock_minimize: get_string("tweakDockClick").as_deref() == Some("minimize"),
            focus_follows_mouse: get_bool("tweakFocusFollowsMouse", d.focus_follows_mouse),
            focus_delay_ms: Some(get_i64("tweakFocusDelay", d.focus_delay_ms)).filter(|ms| FOCUS_DELAYS.contains(ms)).unwrap_or(d.focus_delay_ms),
            focus_wait_for_stop: get_bool("tweakFocusWaitForStop", d.focus_wait_for_stop),
            middle_click: get_bool("tweakMiddleClick", d.middle_click),
            super_key: get_bool("tweakSuperKey", d.super_key),
            super_source: get_string("tweakSuperSource").and_then(|v| SuperSource::parse(&v)).unwrap_or(d.super_source),
            super_modifiers: get_string("tweakSuperModifiers").and_then(|v| SuperModifiers::parse(&v)).unwrap_or(d.super_modifiers),
            super_tap: get_string("tweakSuperTap").and_then(|v| SuperTap::parse(&v)).unwrap_or(d.super_tap),
            paste_plain: get_bool("tweakPastePlain", d.paste_plain),
            url_cleaner: get_bool("tweakURLCleaner", d.url_cleaner),
            dmg_installer: get_bool("tweakDiskImageInstaller", d.dmg_installer),
            dmg_trash_download: get_bool("tweakDiskImageTrash", d.dmg_trash_download),
            volume_limit: get_bool("tweakVolumeLimit", d.volume_limit),
            volume_max: get_i64("tweakVolumeMax", d.volume_max).clamp(VOLUME_MIN, 100) / VOLUME_STEP * VOLUME_STEP,
            finder_delete_trashes: get_bool("tweakFinderDelete", d.finder_delete_trashes),
            finder_return_opens: get_bool("tweakFinderReturn", d.finder_return_opens),
            finder_column_widths: get_bool("tweakFinderColumns", d.finder_column_widths),
        }
    }

    pub fn save(&self) {
        set_string("tweakDockClick", if self.dock_minimize { "minimize" } else { "off" });
        set_bool("tweakFocusFollowsMouse", self.focus_follows_mouse);
        set_i64("tweakFocusDelay", self.focus_delay_ms);
        set_bool("tweakFocusWaitForStop", self.focus_wait_for_stop);
        set_bool("tweakMiddleClick", self.middle_click);
        set_bool("tweakSuperKey", self.super_key);
        set_string("tweakSuperSource", self.super_source.raw());
        set_string("tweakSuperModifiers", self.super_modifiers.raw());
        set_string("tweakSuperTap", self.super_tap.raw());
        set_bool("tweakPastePlain", self.paste_plain);
        set_bool("tweakURLCleaner", self.url_cleaner);
        set_bool("tweakDiskImageInstaller", self.dmg_installer);
        set_bool("tweakDiskImageTrash", self.dmg_trash_download);
        set_bool("tweakVolumeLimit", self.volume_limit);
        set_i64("tweakVolumeMax", self.volume_max);
        set_bool("tweakFinderDelete", self.finder_delete_trashes);
        set_bool("tweakFinderReturn", self.finder_return_opens);
        set_bool("tweakFinderColumns", self.finder_column_widths);
    }

    /// Whether any tweak that watches or changes input needs the Accessibility permission.
    pub fn needs_accessibility(&self) -> bool {
        self.dock_minimize || self.focus_follows_mouse || self.middle_click || self.super_key || self.paste_plain || self.finder_delete_trashes || self.finder_return_opens
    }
}

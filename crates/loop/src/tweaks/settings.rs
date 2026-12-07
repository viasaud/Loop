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

/// How long the pointer rests on a window before focus follows, in milliseconds.
pub const FOCUS_DELAYS: [i64; 5] = [0, 100, 250, 500, 1000];

/// The least, and the steps, of the volume limit, in percent.
pub const VOLUME_MIN: i64 = 5;
pub const VOLUME_STEP: i64 = 5;

/// The small system changes the Tweaks page offers, all off until chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent tweaks, each its own switch")]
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
            // Stored as a string; only "minimize" turns it on.
            dock_minimize: get_string("tweakDockClick").as_deref() == Some("minimize"),
            focus_follows_mouse: get("tweakFocusFollowsMouse", d.focus_follows_mouse),
            focus_delay_ms: Some(get("tweakFocusDelay", d.focus_delay_ms)).filter(|ms| FOCUS_DELAYS.contains(ms)).unwrap_or(d.focus_delay_ms),
            focus_wait_for_stop: get("tweakFocusWaitForStop", d.focus_wait_for_stop),
            middle_click: get("tweakMiddleClick", d.middle_click),
            super_key: get("tweakSuperKey", d.super_key),
            super_source: get("tweakSuperSource", d.super_source),
            super_modifiers: get("tweakSuperModifiers", d.super_modifiers),
            super_tap: get("tweakSuperTap", d.super_tap),
            paste_plain: get("tweakPastePlain", d.paste_plain),
            url_cleaner: get("tweakURLCleaner", d.url_cleaner),
            dmg_installer: get("tweakDiskImageInstaller", d.dmg_installer),
            dmg_trash_download: get("tweakDiskImageTrash", d.dmg_trash_download),
            volume_limit: get("tweakVolumeLimit", d.volume_limit),
            volume_max: get("tweakVolumeMax", d.volume_max).clamp(VOLUME_MIN, 100) / VOLUME_STEP * VOLUME_STEP,
            finder_delete_trashes: get("tweakFinderDelete", d.finder_delete_trashes),
            finder_return_opens: get("tweakFinderReturn", d.finder_return_opens),
            finder_column_widths: get("tweakFinderColumns", d.finder_column_widths),
        }
    }

    pub fn save(&self) {
        set_string("tweakDockClick", if self.dock_minimize { "minimize" } else { "off" });
        self.focus_follows_mouse.write("tweakFocusFollowsMouse");
        self.focus_delay_ms.write("tweakFocusDelay");
        self.focus_wait_for_stop.write("tweakFocusWaitForStop");
        self.middle_click.write("tweakMiddleClick");
        self.super_key.write("tweakSuperKey");
        self.super_source.write("tweakSuperSource");
        self.super_modifiers.write("tweakSuperModifiers");
        self.super_tap.write("tweakSuperTap");
        self.paste_plain.write("tweakPastePlain");
        self.url_cleaner.write("tweakURLCleaner");
        self.dmg_installer.write("tweakDiskImageInstaller");
        self.dmg_trash_download.write("tweakDiskImageTrash");
        self.volume_limit.write("tweakVolumeLimit");
        self.volume_max.write("tweakVolumeMax");
        self.finder_delete_trashes.write("tweakFinderDelete");
        self.finder_return_opens.write("tweakFinderReturn");
        self.finder_column_widths.write("tweakFinderColumns");
    }

    /// Whether any tweak that watches or changes input needs the Accessibility permission.
    pub fn needs_accessibility(&self) -> bool {
        self.dock_minimize || self.focus_follows_mouse || self.middle_click || self.super_key || self.paste_plain || self.finder_delete_trashes || self.finder_return_opens
    }
}

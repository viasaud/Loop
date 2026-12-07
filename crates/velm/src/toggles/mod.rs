//! Toggles: one-click switches and actions (dark mode, mute, eject and the like), run from the
//! Toggles page and, for the ones the person picks, from Velm's menu bar menu.

pub mod awake;
pub mod cat;
mod capture;
pub mod cleaning;
mod color;
mod dark;
mod display;
mod eject;
pub mod finder;
mod lock;
pub mod mic;
mod notifications;
mod quit;
pub mod settings;
mod trash;

pub use settings::ToggleSettings;

/// One thing the Toggles page runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Toggle {
    DarkMode,
    MicMute,
    EmptyTrash,
    QuitAllApps,
    EjectDisks,
    HiddenFiles,
    DesktopIcons,
    LockScreen,
    KeepAwake,
    CleaningMode,
    ClearNotifications,
    CaptureText,
    PickColor,
    ScanQrCode,
    CatMode,
    NightShift,
    TrueTone,
}

thread_local! {
    /// Each switch's state and when it was read (`Toggle::state`).
    static STATES: std::cell::RefCell<std::collections::HashMap<Toggle, (std::time::Instant, bool)>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

impl Toggle {
    /// Every toggle, in the default order: the actions, then the switches.
    pub const ALL: [Toggle; 17] = [
        Toggle::EmptyTrash,
        Toggle::QuitAllApps,
        Toggle::EjectDisks,
        Toggle::LockScreen,
        Toggle::CleaningMode,
        Toggle::ClearNotifications,
        Toggle::CaptureText,
        Toggle::PickColor,
        Toggle::ScanQrCode,
        Toggle::DarkMode,
        Toggle::MicMute,
        Toggle::HiddenFiles,
        Toggle::DesktopIcons,
        Toggle::KeepAwake,
        Toggle::CatMode,
        Toggle::NightShift,
        Toggle::TrueTone,
    ];

    /// The name saved in the preferences.
    pub fn raw(self) -> &'static str {
        match self {
            Toggle::DarkMode => "darkMode",
            Toggle::MicMute => "micMute",
            Toggle::EmptyTrash => "emptyTrash",
            Toggle::QuitAllApps => "quitAllApps",
            Toggle::EjectDisks => "ejectDisks",
            Toggle::HiddenFiles => "hiddenFiles",
            Toggle::DesktopIcons => "desktopIcons",
            Toggle::LockScreen => "lockScreen",
            Toggle::KeepAwake => "keepAwake",
            Toggle::CleaningMode => "cleaningMode",
            Toggle::ClearNotifications => "clearNotifications",
            Toggle::CaptureText => "captureText",
            Toggle::PickColor => "pickColor",
            Toggle::ScanQrCode => "scanQrCode",
            Toggle::CatMode => "catMode",
            Toggle::NightShift => "nightShift",
            Toggle::TrueTone => "trueTone",
        }
    }

    pub fn parse(s: &str) -> Option<Toggle> {
        Self::ALL.into_iter().find(|t| t.raw() == s)
    }

    /// Its name, on the page and in the menu.
    pub fn title(self) -> &'static str {
        match self {
            Toggle::DarkMode => "Dark Mode",
            Toggle::MicMute => "Mute Microphone",
            Toggle::EmptyTrash => "Empty Trash",
            Toggle::QuitAllApps => "Quit All Apps",
            Toggle::EjectDisks => "Eject All Disks",
            Toggle::HiddenFiles => "Show Hidden Files",
            Toggle::DesktopIcons => "Hide Desktop Icons",
            Toggle::LockScreen => "Lock Screen",
            Toggle::KeepAwake => "Keep Awake",
            Toggle::CleaningMode => "Cleaning Mode",
            Toggle::ClearNotifications => "Clear Notifications",
            Toggle::CaptureText => "Capture Text",
            Toggle::PickColor => "Pick Color",
            Toggle::ScanQrCode => "Scan QR Code",
            Toggle::CatMode => "Cat Mode",
            Toggle::NightShift => "Night Shift",
            Toggle::TrueTone => "True Tone",
        }
    }

    /// What it does, said on hover, for those whose name doesn't already say it all.
    pub fn description(self) -> Option<&'static str> {
        match self {
            Toggle::QuitAllApps => Some("Ask every open app to quit, except Velm and Finder"),
            Toggle::EjectDisks => Some("Eject every external disk and disk image"),
            Toggle::DesktopIcons => Some("Hide the Desktop's icons; the files stay put"),
            Toggle::KeepAwake => Some("Keep the Mac and its display from going to sleep"),
            Toggle::CleaningMode => Some("Turn the keyboard and scrolling off while you wipe them"),
            Toggle::CaptureText => Some("Drag over any text on the screen to copy it"),
            Toggle::PickColor => Some("Pick a color anywhere on the screen and copy its hex value"),
            Toggle::ScanQrCode => Some("Drag over a QR code on the screen to copy what it holds"),
            Toggle::CatMode => Some("Ignore the keyboard while a cat walks on it"),
            _ => None,
        }
    }

    /// Its icon, by the SF Symbol name it stands in for (`ui::icons`; each has a Hugeicon).
    pub fn symbol(self) -> &'static str {
        match self {
            Toggle::DarkMode => "moon",
            Toggle::MicMute => "mic.slash",
            Toggle::EmptyTrash => "trash",
            Toggle::QuitAllApps => "xmark.circle",
            Toggle::EjectDisks => "eject",
            Toggle::HiddenFiles => "eye",
            Toggle::DesktopIcons => "eye.slash",
            Toggle::LockScreen => "lock",
            Toggle::KeepAwake => "cup.and.saucer",
            Toggle::CleaningMode => "keyboard",
            Toggle::ClearNotifications => "bell.slash",
            Toggle::CaptureText => "text.viewfinder",
            Toggle::PickColor => "eyedropper",
            Toggle::ScanQrCode => "qrcode",
            Toggle::CatMode => "pawprint",
            Toggle::NightShift => "sunset",
            Toggle::TrueTone => "sun.max",
        }
    }

    /// Whether it has a state to show, on or off, rather than being done once.
    pub fn is_switch(self) -> bool {
        matches!(self, Toggle::DarkMode | Toggle::MicMute | Toggle::HiddenFiles | Toggle::DesktopIcons | Toggle::KeepAwake | Toggle::CatMode | Toggle::NightShift | Toggle::TrueTone)
    }

    /// Whether this Mac can do it: Night Shift and True Tone are left out where it lacks them.
    pub fn is_available(self) -> bool {
        match self {
            Toggle::NightShift => display::night_shift::available(),
            Toggle::TrueTone => display::true_tone::available(),
            _ => true,
        }
    }

    /// Whether a switch is on, or None for an action. Asked each time the page draws and the
    /// menu opens, so it is read from the Mac at most once a second (asking WindowServer for
    /// Dark Mode or Core Audio for the microphone takes milliseconds), and again at once after
    /// Velm runs a toggle. A change made elsewhere shows within the second. Main thread.
    pub fn state(self) -> Option<bool> {
        const FRESH: std::time::Duration = std::time::Duration::from_secs(1);
        if !self.is_switch() {
            return None;
        }
        STATES.with(|c| {
            let mut c = c.borrow_mut();
            if let Some((at, on)) = c.get(&self).copied()
                && at.elapsed() < FRESH
            {
                return Some(on);
            }
            let on = self.read_state()?;
            c.insert(self, (std::time::Instant::now(), on));
            Some(on)
        })
    }

    /// Whether a switch is on, asked of the Mac now.
    fn read_state(self) -> Option<bool> {
        match self {
            Toggle::DarkMode => Some(dark::is_dark()),
            Toggle::MicMute => Some(mic::is_muted()),
            Toggle::HiddenFiles => Some(finder::hidden_files()),
            Toggle::DesktopIcons => Some(finder::desktop_icons_hidden()),
            Toggle::KeepAwake => Some(awake::is_on()),
            Toggle::CatMode => Some(cat::is_on()),
            Toggle::NightShift => Some(display::night_shift::is_on()),
            Toggle::TrueTone => Some(display::true_tone::is_on()),
            _ => None,
        }
    }

    /// Runs it: a switch goes to the other state. Main thread.
    pub fn run(self) {
        let was = self.read_state();
        match self {
            Toggle::DarkMode => dark::set(!dark::is_dark()),
            Toggle::MicMute => mic::set_muted(!mic::is_muted()),
            Toggle::HiddenFiles => finder::set_hidden_files(!finder::hidden_files()),
            Toggle::DesktopIcons => finder::set_desktop_icons_hidden(!finder::desktop_icons_hidden()),
            Toggle::KeepAwake => awake::set(!awake::is_on()),
            Toggle::CatMode => cat::set(!cat::is_on()),
            Toggle::NightShift => display::night_shift::set(!display::night_shift::is_on()),
            Toggle::TrueTone => display::true_tone::set(!display::true_tone::is_on()),
            Toggle::EmptyTrash => trash::empty(),
            Toggle::QuitAllApps => quit::quit_all(),
            Toggle::EjectDisks => eject::eject_all(),
            Toggle::LockScreen => lock::lock(),
            Toggle::CleaningMode => cleaning::start(),
            Toggle::ClearNotifications => notifications::clear(),
            Toggle::CaptureText => capture::text(),
            Toggle::PickColor => color::pick(),
            Toggle::ScanQrCode => capture::qr_code(),
        }
        // A switch shows its new state at once. Dark Mode, Night Shift and True Tone report it
        // late, so they show the expected one; for any other, what the Mac says is the truth, and
        // an action that failed leaves the switch where it was. The Mac's answer replaces it
        // within the second.
        if let Some(was) = was {
            let now = self.read_state().unwrap_or(was);
            let slow = matches!(self, Toggle::DarkMode | Toggle::NightShift | Toggle::TrueTone);
            let shown = if now == was && slow { !was } else { now };
            STATES.with(|c| c.borrow_mut().insert(self, (std::time::Instant::now(), shown)));
        }
    }
}

/// Puts `text` on the clipboard and plays a short sound, the only sign a capture or a pick gives
/// that it worked. Main thread.
fn copy_and_chime(text: &str) {
    crate::app::copy_to_clipboard(text);
    if let Some(sound) = objc2_app_kit::NSSound::soundNamed(objc2_foundation::ns_string!("Pop")) {
        sound.play();
    }
}

/// Looks up `name` in the system library at `path`, for the private calls the toggles use:
/// they are stable, but not declared anywhere, so a Mac that lacks one gets None and the
/// toggle does nothing. The library stays loaded for good, so the address stays valid.
fn private_symbol(path: &std::ffi::CStr, name: &std::ffi::CStr) -> Option<std::ptr::NonNull<std::ffi::c_void>> {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    const RTLD_LAZY: c_int = 1;
    // SAFETY: both strings are NUL-terminated and outlive the calls; dlopen and dlsym take any
    // path and name, and return null for one they don't know, which `NonNull::new` refuses.
    unsafe {
        let lib = dlopen(path.as_ptr(), RTLD_LAZY);
        if lib.is_null() {
            return None;
        }
        std::ptr::NonNull::new(dlsym(lib, name.as_ptr()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_are_unique() {
        for t in Toggle::ALL {
            assert_eq!(Toggle::parse(t.raw()), Some(t));
        }
        let mut raws: Vec<_> = Toggle::ALL.iter().map(|t| t.raw()).collect();
        raws.sort_unstable();
        raws.dedup();
        assert_eq!(raws.len(), Toggle::ALL.len());
    }

    #[test]
    fn menu_titles_are_plain_and_distinct() {
        let mut titles: Vec<_> = Toggle::ALL.iter().map(|t| t.title()).collect();
        assert!(titles.iter().all(|t| !t.is_empty() && !t.ends_with('…') && !t.ends_with("...")));
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), Toggle::ALL.len());
        assert_eq!(Toggle::DesktopIcons.title(), "Hide Desktop Icons");
        assert_eq!(Toggle::MicMute.title(), "Mute Microphone");
    }

    #[test]
    fn eight_are_switches_and_the_rest_have_verbs() {
        assert_eq!(Toggle::ALL.iter().filter(|t| t.is_switch()).count(), 8);
        for t in Toggle::ALL {
            assert!(velm_core::hugeicons::svg(t.symbol(), 1.5).is_some(), "{}", t.raw());
        }
    }
}



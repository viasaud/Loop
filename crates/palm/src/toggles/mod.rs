//! Toggles: one-click switches and actions (dark mode, mute, eject and the like), run from the
//! Toggles page and, for the ones the person picks, from Palm's menu bar menu.

pub mod awake;
pub mod cat;
mod capture;
pub mod cleaning;
mod color;
mod dark;
mod display;
mod eject;
pub mod finder;
mod key_mode;
pub mod mic;
mod notifications;
pub mod settings;

use objc2::rc::Retained;
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};

pub use settings::ToggleSettings;

/// One thing the Toggles page runs, in the default order: the actions, then the switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Toggle {
    EmptyTrash,
    QuitAllApps,
    EjectDisks,
    LockScreen,
    CleaningMode,
    ClearNotifications,
    CaptureText,
    PickColor,
    ScanQrCode,
    DarkMode,
    MicMute,
    HiddenFiles,
    DesktopIcons,
    KeepAwake,
    CatMode,
    NightShift,
    TrueTone,
}

/// Each switch's state and when it was read (`Toggle::state`).
#[derive(Default)]
pub struct Seen(std::cell::RefCell<std::collections::HashMap<Toggle, (std::time::Instant, bool)>>);

/// What running a toggle does.
#[derive(Clone, Copy)]
enum Kind {
    /// Done once.
    Action(fn()),
    /// Goes to its other state. A `slow` one (Dark Mode, Night Shift, True Tone) reports the change
    /// late, so the page shows the expected state until the Mac says it; any other shows what the
    /// Mac says. `available` is false on a Mac that lacks it, which leaves it out of page and menu.
    Switch { get: fn() -> bool, set: fn(bool), slow: bool, available: fn() -> bool },
}

/// Everything about one toggle.
struct Spec {
    toggle: Toggle,
    /// The name saved in the preferences.
    raw: &'static str,
    /// Its name, on the page and in the menu.
    title: &'static str,
    /// What it does, said on hover, for those whose name doesn't already say it all.
    about: Option<&'static str>,
    /// Its icon, by the SF Symbol name it stands in for (`ui::icons`; each has a Hugeicon).
    symbol: &'static str,
    kind: Kind,
}

const fn spec(toggle: Toggle, raw: &'static str, title: &'static str, about: Option<&'static str>, symbol: &'static str, kind: Kind) -> Spec {
    Spec { toggle, raw, title, about, symbol, kind }
}

const fn switch(get: fn() -> bool, set: fn(bool)) -> Kind {
    Kind::Switch { get, set, slow: false, available: || true }
}

const fn slow(get: fn() -> bool, set: fn(bool), available: fn() -> bool) -> Kind {
    Kind::Switch { get, set, slow: true, available }
}

/// One row for each toggle, in the order of the enum.
const SPECS: [Spec; 17] = [
    spec(Toggle::EmptyTrash, "emptyTrash", "Empty Trash", None, "trash", Kind::Action(empty_trash)),
    spec(Toggle::QuitAllApps, "quitAllApps", "Quit All Apps", Some("Ask every open app to quit, except Palm and Finder"), "xmark.circle", Kind::Action(quit_all)),
    spec(Toggle::EjectDisks, "ejectDisks", "Eject All Disks", Some("Eject every external disk and disk image"), "eject", Kind::Action(eject::eject_all)),
    spec(Toggle::LockScreen, "lockScreen", "Lock Screen", None, "lock", Kind::Action(lock_screen)),
    spec(Toggle::CleaningMode, "cleaningMode", "Cleaning Mode", Some("Turn the keyboard and scrolling off while you wipe them"), "keyboard", Kind::Action(cleaning::start)),
    spec(Toggle::ClearNotifications, "clearNotifications", "Clear Notifications", None, "bell.slash", Kind::Action(notifications::clear)),
    spec(Toggle::CaptureText, "captureText", "Capture Text", Some("Drag over any text on the screen to copy it"), "text.viewfinder", Kind::Action(capture::text)),
    spec(Toggle::PickColor, "pickColor", "Pick Color", Some("Pick a color anywhere on the screen and copy its hex value"), "eyedropper", Kind::Action(color::pick)),
    spec(Toggle::ScanQrCode, "scanQrCode", "Scan QR Code", Some("Drag over a QR code on the screen to copy what it holds"), "qrcode", Kind::Action(capture::qr_code)),
    spec(Toggle::DarkMode, "darkMode", "Dark Mode", None, "moon", slow(dark::is_dark, dark::set, || true)),
    spec(Toggle::MicMute, "micMute", "Mute Microphone", None, "mic.slash", switch(mic::is_muted, mic::set_muted)),
    spec(Toggle::HiddenFiles, "hiddenFiles", "Show Hidden Files", None, "eye", switch(finder::hidden_files, finder::set_hidden_files)),
    spec(Toggle::DesktopIcons, "desktopIcons", "Hide Desktop Icons", Some("Hide the Desktop's icons; the files stay put"), "eye.slash", switch(finder::desktop_icons_hidden, finder::set_desktop_icons_hidden)),
    spec(Toggle::KeepAwake, "keepAwake", "Keep Awake", Some("Keep the Mac and its display from going to sleep"), "cup.and.saucer", switch(awake::is_on, awake::set)),
    spec(Toggle::CatMode, "catMode", "Cat Mode", Some("Ignore the keyboard while a cat walks on it"), "pawprint", switch(cat::is_on, cat::set)),
    spec(Toggle::NightShift, "nightShift", "Night Shift", None, "sunset", slow(display::night_shift::is_on, display::night_shift::set, display::night_shift::available)),
    spec(Toggle::TrueTone, "trueTone", "True Tone", None, "sun.max", slow(display::true_tone::is_on, display::true_tone::set, display::true_tone::available)),
];

impl crate::settings::Choice for Toggle {
    const EVERY: &'static [Toggle] = &Toggle::ALL;
    fn raw(self) -> &'static str {
        Toggle::raw(self)
    }
    fn parse(s: &str) -> Option<Toggle> {
        Toggle::parse(s)
    }
}

impl Toggle {
    /// Every toggle, in the default order.
    pub const ALL: [Toggle; SPECS.len()] = {
        let mut all = [Toggle::EmptyTrash; SPECS.len()];
        let mut i = 0;
        while i < all.len() {
            assert!(SPECS[i].toggle as usize == i, "SPECS is in the order of the enum");
            all[i] = SPECS[i].toggle;
            i += 1;
        }
        all
    };

    fn spec(self) -> &'static Spec {
        &SPECS[self as usize]
    }

    pub fn raw(self) -> &'static str {
        self.spec().raw
    }

    pub fn parse(s: &str) -> Option<Toggle> {
        Self::ALL.into_iter().find(|t| t.raw() == s)
    }

    pub fn title(self) -> &'static str {
        self.spec().title
    }

    pub fn description(self) -> Option<&'static str> {
        self.spec().about
    }

    pub fn symbol(self) -> &'static str {
        self.spec().symbol
    }

    /// Whether it has a state to show, on or off, rather than being done once.
    pub fn is_switch(self) -> bool {
        matches!(self.spec().kind, Kind::Switch { .. })
    }

    /// Whether this Mac can do it.
    pub fn is_available(self) -> bool {
        match self.spec().kind {
            Kind::Switch { available, .. } => available(),
            Kind::Action(_) => true,
        }
    }

    /// Whether a switch is on, or None for an action. Asked each time the page draws and the
    /// menu opens, so it is read from the Mac at most once a second (asking `WindowServer` for
    /// Dark Mode or Core Audio for the microphone takes milliseconds), and again at once after
    /// Palm runs a toggle. A change made elsewhere shows within the second. Main thread.
    pub fn state(self, seen: &Seen) -> Option<bool> {
        const FRESH: std::time::Duration = std::time::Duration::from_secs(1);
        let Kind::Switch { get, .. } = self.spec().kind else { return None };
        let mut seen = seen.0.borrow_mut();
        Some(match seen.get(&self) {
            Some(&(at, on)) if at.elapsed() < FRESH => on,
            _ => {
                let on = get();
                seen.insert(self, (std::time::Instant::now(), on));
                on
            }
        })
    }

    /// Runs it: a switch goes to the other state. Main thread.
    pub fn run(self, seen: &Seen) {
        match self.spec().kind {
            Kind::Action(act) => act(),
            Kind::Switch { get, set, slow, .. } => {
                let cached = seen.0.borrow().get(&self).map(|&(at, on)| (at.elapsed(), on));
                let was = state_before(slow, cached, get);
                set(!was);
                let now = get();
                let shown = if now == was && slow { !was } else { now };
                seen.0.borrow_mut().insert(self, (std::time::Instant::now(), shown));
            }
        }
    }
}

/// How long a slow switch's state, read or set by Palm, is trusted over the Mac's own report.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// The state a click flips. A `slow` switch reports a change late, so one read or set by Palm
/// within `SETTLE` (`cached`: its age and value) stands in for the live state; two quick clicks
/// then go on and off rather than setting the same value twice.
fn state_before(slow: bool, cached: Option<(std::time::Duration, bool)>, live: impl FnOnce() -> bool) -> bool {
    match cached {
        Some((age, on)) if slow && age < SETTLE => on,
        _ => live(),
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

/// `crate::app::job_then`, unless the job `busy` stands for is still going: a press while it
/// runs does nothing. Main thread.
fn job_once<T: Send + 'static>(
    busy: &'static std::sync::atomic::AtomicBool,
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(&mut crate::app::App, T) + Send + 'static,
) {
    use std::sync::atomic::Ordering::SeqCst;
    if busy.swap(true, SeqCst) {
        return;
    }
    /// Clears `busy` when dropped, so a `work` that panics does not leave the feature disabled.
    struct Release(&'static std::sync::atomic::AtomicBool);
    impl Drop for Release {
        fn drop(&mut self) {
            self.0.store(false, SeqCst);
        }
    }
    crate::app::job_then(
        move || {
            let release = Release(busy);
            (work(), release)
        },
        move |app, (value, release)| {
            drop(release);
            then(app, value);
        },
    );
}


/// The apps a person can be asked to quit: the regular ones, except Palm and Finder. Main thread.
pub fn quittable_apps() -> Vec<Retained<NSRunningApplication>> {
    let me = std::process::id() as i32;
    NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|app| {
            let finder = app.bundleIdentifier().is_some_and(|b| b.to_string() == finder::BUNDLE);
            app.activationPolicy() == NSApplicationActivationPolicy::Regular && app.processIdentifier() != me && !finder
        })
        .collect()
}

/// Asks each regular app to quit, at once. An app with unsaved changes asks the person
/// first, as it does for ⌘Q; none is forced. Main thread.
fn quit_all() {
    crate::app::run_free(|| quittable_apps().iter().for_each(|app| { app.terminate(); }));
}

/// Asks just these apps (of those `quittable_apps` lists) to quit, in the same way. Main thread.
pub fn quit_apps(pids: Vec<i32>) {
    crate::app::run_free(move || {
        for app in quittable_apps() {
            if pids.contains(&app.processIdentifier()) {
                app.terminate();
            }
        }
    });
}

/// Locks the screen. Main thread.
fn lock_screen() {
    // SAFETY: `int SACLockScreenImmediate(void)`, which the type declares.
    let found = unsafe { crate::sys::private_fn::<unsafe extern "C" fn() -> i32>(c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login", c"SACLockScreenImmediate") };
    match found {
        // SAFETY: it takes nothing.
        Some(lock) => drop(unsafe { lock() }),
        None => eprintln!("palm: this macOS has no SACLockScreenImmediate; Lock Screen did nothing"),
    }
}

/// Has Finder empty the Trash at once, on a thread of its own, since Finder may take a
/// while. Says so if Finder or macOS refuses (the first time, macOS asks to allow it). Main thread.
fn empty_trash() {
    crate::app::run_free(|| {
        crate::app::job_then(run_script, |_, result| {
            if let Err(message) = result {
                crate::app::run_free(move || crate::app::notice("Couldn't empty the Trash", &message));
            }
        });
    });
}

/// Runs the request with `osascript`, which, unlike `NSAppleScript`, is safe off the main thread;
/// macOS still asks on Palm's behalf. Returns macOS's own words for what went wrong.
#[allow(clippy::disallowed_methods, reason = "the first run waits on a person answering macOS's permission prompt, with no deadline to cut it short, and Finder's refusal comes back on stderr")]
fn run_script() -> Result<(), String> {
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", "tell application \"Finder\" to empty trash"])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if message.is_empty() { "Finder didn't empty it.".into() } else { message })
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
            assert!(palm_core::hugeicons::svg(t.symbol(), 1.5).is_some(), "{}", t.raw());
        }
    }
}



#[cfg(test)]
mod state_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn slow_switch_trusts_a_recent_state() {
        assert!(state_before(true, Some((Duration::from_millis(200), true)), || false));
    }

    #[test]
    fn stale_or_fast_state_is_read_live() {
        assert!(!state_before(true, Some((Duration::from_secs(10), true)), || false));
        assert!(!state_before(false, Some((Duration::from_millis(200), true)), || false));
        assert!(state_before(true, None, || true));
    }
}

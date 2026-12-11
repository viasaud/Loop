//! Development aid, debug builds only: the Tweaks page drawn from made-up settings. `--snapshot
//! <folder> --only tweaks --tweaks-case windows`: the window menu and keys on, with Right ⌘ held.

use crate::settings::Settings;
use crate::tweaks::Tweak;
use palm_core::link::PageId;

/// The settings to draw instead of the real ones, for the case asked for.
pub fn settings(real: &Settings) -> Option<Settings> {
    let name = crate::pages::cases::get(PageId::Tweaks)?;
    let mut s = real.clone();
    match name.as_str() {
        "windows" => {
            s.tweaks.on.set(Tweak::WindowMenu, true);
            s.tweaks.on.set(Tweak::WindowKeys, true);
            s.tweaks.window_trigger = crate::tweaks::WindowTrigger::RightCommand;
        }
        _ => return None,
    }
    Some(s)
}

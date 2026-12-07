//! Preferences, kept in the user defaults under the same keys the Swift app used.

use objc2::rc::Retained;
use objc2_foundation::{NSArray, NSData, NSLocale, NSString, NSUserDefaults};
use crate::toggles::ToggleSettings;
use crate::tweaks::Tweaks;
use loop_core::insights::InsightThresholds;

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
pub(crate) use choices;

choices! {
    /// A reading the menu bar can show, in the order of the menu bar and of the choices in Settings.
    #[derive(Hash)]
    MenuBarReading {
        Cpu => ("cpu", "CPU"),
        Memory => ("memory", "Memory"),
        Gpu => ("gpu", "GPU"),
        Temperature => ("temperature", "Temperature"),
        Network => ("network", "Network"),
        Power => ("power", "Power"),
        Battery => ("battery", "Battery"),
    }
}

/// The fastest pace readings keep on battery while `slow_on_battery` is on, in seconds.
pub const BATTERY_INTERVAL: f64 = 5.0;

/// The kinds of alert, as Settings lets notifications be chosen by: (name kept in the
/// defaults, label).
pub const ALERT_KINDS: [(&str, &str); 5] = [("memory", "Memory"), ("cpu", "CPU"), ("heat", "Heat"), ("disk", "Disk"), ("battery", "Battery")];

/// Which kind an alert is, by its id.
pub fn alert_kind(id: &str) -> &'static str {
    if id.starts_with("memory") || id.starts_with("growth.") {
        "memory"
    } else if id.starts_with("cpu.") {
        "cpu"
    } else if id == "thermal" {
        "heat"
    } else if id.starts_with("disk") {
        "disk"
    } else if id.starts_with("battery") {
        "battery"
    } else {
        ""
    }
}

pub fn defaults() -> Retained<NSUserDefaults> {
    NSUserDefaults::standardUserDefaults()
}

fn key(k: &str) -> Retained<NSString> {
    NSString::from_str(k)
}

fn has(k: &str) -> bool {
    defaults().objectForKey(&key(k)).is_some()
}

fn get_f64(k: &str, default: f64) -> f64 {
    if has(k) { defaults().doubleForKey(&key(k)) } else { default }
}

pub fn get_bool(k: &str, default: bool) -> bool {
    if has(k) { defaults().boolForKey(&key(k)) } else { default }
}

pub fn get_i64(k: &str, default: i64) -> i64 {
    if has(k) { defaults().integerForKey(&key(k)) as i64 } else { default }
}

/// A string from the app's defaults, or failing that the global domain (the system's
/// appearance, say), which the standard defaults search after the app's own.
pub fn get_string(k: &str) -> Option<String> {
    defaults().stringForKey(&key(k)).map(|s| s.to_string())
}

pub fn set_f64(k: &str, v: f64) {
    defaults().setDouble_forKey(v, &key(k));
}

pub fn set_bool(k: &str, v: bool) {
    defaults().setBool_forKey(v, &key(k));
}

pub fn set_i64(k: &str, v: i64) {
    defaults().setInteger_forKey(v as isize, &key(k));
}

pub fn set_string(k: &str, v: &str) {
    unsafe { defaults().setObject_forKey(Some(&NSString::from_str(v)), &key(k)) };
}

/// A list of strings from the defaults; empty if there is none.
pub fn get_strings(k: &str) -> Vec<String> {
    defaults().stringArrayForKey(&key(k)).map(|a| a.iter().map(|s| s.to_string()).collect()).unwrap_or_default()
}

pub fn set_strings<S: AsRef<str>>(k: &str, v: &[S]) {
    let names: Vec<Retained<NSString>> = v.iter().map(|s| NSString::from_str(s.as_ref())).collect();
    let refs: Vec<&NSString> = names.iter().map(|n| &**n).collect();
    unsafe { defaults().setObject_forKey(Some(&NSArray::from_slice(&refs)), &key(k)) };
}

pub fn get_data(k: &str) -> Option<Vec<u8>> {
    defaults().dataForKey(&key(k)).map(|d| d.to_vec())
}

pub fn set_data(k: &str, v: Option<&[u8]>) {
    match v {
        Some(bytes) => unsafe { defaults().setObject_forKey(Some(&NSData::with_bytes(bytes)), &key(k)) },
        None => defaults().removeObjectForKey(&key(k)),
    }
}

/// Whether the Mac shows temperatures in Fahrenheit: the unit chosen in Language & Region, or
/// failing that the one its region uses.
fn system_fahrenheit() -> bool {
    match get_string("AppleTemperatureUnit").as_deref() {
        Some("Fahrenheit") => true,
        Some("Celsius") => false,
        _ => NSLocale::currentLocale().regionCode().is_some_and(|r| FAHRENHEIT_REGIONS.contains(&r.to_string().as_str())),
    }
}

/// The regions that give the weather in Fahrenheit.
const FAHRENHEIT_REGIONS: [&str; 8] = ["US", "BS", "BZ", "KY", "LR", "PW", "FM", "MH"];

/// Preferences, persisted in the user defaults.
#[derive(Clone, Debug, PartialEq)]
#[expect(clippy::struct_excessive_bools, reason = "independent preferences, each its own switch")]
pub struct Settings {
    pub update_interval: f64,
    pub fahrenheit: bool,
    pub menu_bar_readings: Vec<MenuBarReading>,
    pub notifications: bool,
    pub open_window_at_launch: bool,
    pub history_days: i64,
    /// An app's CPU, as a percent of the whole Mac, that raises an alert once held.
    pub cpu_alert_percent: f64,
    pub hot_alert_celsius: f64,
    /// How much an app's memory must grow within 15 minutes to raise an alert, in MB.
    pub growth_alert_mb: f64,
    /// How little of the startup disk may be free before an alert, in percent.
    pub low_disk_percent: f64,
    /// Kinds of alert (`ALERT_KINDS`) that are listed but never sent as notifications.
    pub muted_alerts: Vec<String>,
    /// On battery power, readings are taken at most every 5 seconds.
    pub slow_on_battery: bool,
    /// Network speeds in bits a second rather than bytes.
    pub network_bits: bool,
    /// How long an app must stay above the CPU limit before an alert, in seconds.
    pub cpu_alert_seconds: f64,
    /// Notify once the battery charges to this percent on power (0 for never).
    pub charge_alert: i64,
    /// The small system changes of the Tweaks page.
    pub tweaks: Tweaks,
    /// The order of the Toggles page, and the toggles Loop's menu shows.
    pub toggles: ToggleSettings,
}

/// How wide the sidebar's gray runs round the page's panel, in points.
pub const WINDOW_FRAME: f64 = 8.0;

impl Settings {
    pub fn load() -> Settings {
        let readings = if has("menuBarReadings") {
            get_strings("menuBarReadings").iter().filter_map(|s| MenuBarReading::parse(s)).collect()
        } else {
            vec![MenuBarReading::Cpu, MenuBarReading::Memory]
        };
        let s = Settings {
            update_interval: get_f64("updateInterval", 2.0),
            fahrenheit: get_bool("fahrenheit", system_fahrenheit()),
            menu_bar_readings: readings,
            notifications: get_bool("notifications", false),
            open_window_at_launch: get_bool("openWindowAtLaunch", true),
            history_days: get_i64("historyDays", 30),
            cpu_alert_percent: get_f64("appCpuAlertShare", 10.0),
            hot_alert_celsius: get_f64("hotAlertCelsius", 95.0),
            growth_alert_mb: get_f64("growthAlertMB", 1024.0),
            low_disk_percent: get_f64("lowDiskPercent", 10.0),
            muted_alerts: get_strings("mutedAlerts"),
            slow_on_battery: get_bool("slowOnBattery", true),
            network_bits: get_bool("networkBits", false),
            cpu_alert_seconds: get_f64("cpuAlertSeconds", 120.0),
            charge_alert: get_i64("chargeAlert", 0),
            tweaks: Tweaks::load(),
            toggles: ToggleSettings::load(),
        };
        loop_core::format::set_network_bits(s.network_bits);
        s
    }

    /// Writes every preference back.
    pub fn save(&self) {
        set_f64("updateInterval", self.update_interval);
        set_bool("fahrenheit", self.fahrenheit);
        set_strings("menuBarReadings", &self.menu_bar_readings.iter().map(|r| r.raw()).collect::<Vec<_>>());
        set_bool("notifications", self.notifications);
        set_bool("openWindowAtLaunch", self.open_window_at_launch);
        set_i64("historyDays", self.history_days);
        set_f64("appCpuAlertShare", self.cpu_alert_percent);
        set_f64("hotAlertCelsius", self.hot_alert_celsius);
        set_f64("growthAlertMB", self.growth_alert_mb);
        set_f64("lowDiskPercent", self.low_disk_percent);
        set_strings("mutedAlerts", &self.muted_alerts);
        set_bool("slowOnBattery", self.slow_on_battery);
        set_bool("networkBits", self.network_bits);
        set_f64("cpuAlertSeconds", self.cpu_alert_seconds);
        set_i64("chargeAlert", self.charge_alert);
        loop_core::format::set_network_bits(self.network_bits);
        self.tweaks.save();
        self.toggles.save();
    }

    pub fn toggle(&mut self, reading: MenuBarReading) {
        if let Some(i) = self.menu_bar_readings.iter().position(|r| *r == reading) {
            self.menu_bar_readings.remove(i);
        } else {
            // Keep a stable, predictable order in the menu bar.
            let mut next: Vec<MenuBarReading> =
                MenuBarReading::ALL.iter().copied().filter(|r| self.menu_bar_readings.contains(r) || *r == reading).collect();
            std::mem::swap(&mut self.menu_bar_readings, &mut next);
        }
    }

    /// Whether notifications for one kind of alert (`alert_kind`) are muted.
    pub fn is_muted(&self, kind: &str) -> bool {
        self.muted_alerts.iter().any(|m| m == kind)
    }

    /// How long history is kept, in seconds.
    pub fn history_seconds(&self) -> f64 {
        self.history_days as f64 * 86400.0
    }

    /// Mutes or unmutes notifications for one kind of alert.
    pub fn toggle_muted(&mut self, kind: &str) {
        if let Some(i) = self.muted_alerts.iter().position(|m| m == kind) {
            self.muted_alerts.remove(i);
        } else {
            self.muted_alerts.push(kind.to_string());
        }
    }

    pub fn thresholds(&self) -> InsightThresholds {
        InsightThresholds {
            app_cpu: self.cpu_alert_percent,
            app_cpu_seconds: self.cpu_alert_seconds,
            hot_celsius: self.hot_alert_celsius,
            growth_bytes: (self.growth_alert_mb * 1024.0 * 1024.0) as u64,
            low_disk_fraction: self.low_disk_percent / 100.0,
            fahrenheit: self.fahrenheit,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toggles::Toggle;
    use crate::tweaks::{SuperModifiers, SuperSource, SuperTap};

    /// Every preference written by `save` comes back from `load` unchanged.
    #[test]
    fn save_then_load_keeps_every_field() {
        let s = Settings {
            update_interval: 5.0,
            fahrenheit: true,
            menu_bar_readings: vec![MenuBarReading::Gpu, MenuBarReading::Battery],
            notifications: true,
            open_window_at_launch: false,
            history_days: 90,
            cpu_alert_percent: 33.0,
            hot_alert_celsius: 88.0,
            growth_alert_mb: 512.0,
            low_disk_percent: 7.0,
            muted_alerts: vec!["cpu".into(), "disk".into()],
            slow_on_battery: false,
            network_bits: true,
            cpu_alert_seconds: 60.0,
            charge_alert: 80,
            tweaks: Tweaks {
                dock_minimize: true,
                focus_follows_mouse: true,
                focus_delay_ms: 500,
                focus_wait_for_stop: false,
                middle_click: true,
                super_key: true,
                super_source: SuperSource::RightOption,
                super_modifiers: SuperModifiers::Meh,
                super_tap: SuperTap::Escape,
                paste_plain: true,
                url_cleaner: true,
                dmg_installer: true,
                dmg_trash_download: false,
                volume_limit: true,
                volume_max: 35,
                finder_delete_trashes: true,
                finder_return_opens: true,
                finder_column_widths: true,
            },
            toggles: ToggleSettings { order: Toggle::ALL.into_iter().rev().collect(), in_menu: vec![Toggle::LockScreen, Toggle::DarkMode] },
        };
        s.save();
        let back = Settings::load();
        loop_core::format::set_network_bits(false);
        assert_eq!(back, s);
    }
}

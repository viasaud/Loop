//! Preferences, kept in the user defaults under the same keys the Swift app used.

use objc2::rc::Retained;
use objc2_foundation::{NSArray, NSData, NSLocale, NSString, NSUserDefaults};
use crate::toggles::ToggleSettings;
use crate::tweaks::Tweaks;
use palm_core::insights::InsightThresholds;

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

        impl Pref for $name {
            fn read(k: &str) -> Option<Self> { get_string(k).and_then(|v| Self::parse(&v)) }
            fn write(&self, k: &str) { set_string(k, self.raw()) }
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

choices! {
    /// A reading the notch summary can show, in the order of the Overview.
    NotchReading {
        Cpu => ("cpu", "CPU"),
        Memory => ("memory", "Memory"),
        Gpu => ("gpu", "GPU"),
        Network => ("network", "Network"),
        Disk => ("disk", "Disk"),
        Storage => ("storage", "Storage"),
        Battery => ("battery", "Battery"),
        Temperature => ("temperature", "Temperature"),
    }
}

/// The fastest pace readings keep on battery while `slow_on_battery` is on, in seconds.
pub const BATTERY_INTERVAL: f64 = 5.0;

choices! {
    /// The kinds of alert, as Settings lets notifications be chosen by.
    AlertKind {
        Memory => ("memory", "Memory"),
        Cpu => ("cpu", "CPU"),
        Heat => ("heat", "Heat"),
        Disk => ("disk", "Disk"),
        Battery => ("battery", "Battery"),
    }
}

/// Which kind an alert is, by its id.
pub fn alert_kind(id: &str) -> Option<AlertKind> {
    Some(if id.starts_with("memory") || id.starts_with("growth.") {
        AlertKind::Memory
    } else if id.starts_with("cpu.") {
        AlertKind::Cpu
    } else if id == "thermal" {
        AlertKind::Heat
    } else if id.starts_with("disk") {
        AlertKind::Disk
    } else if id.starts_with("battery") {
        AlertKind::Battery
    } else {
        return None;
    })
}

pub fn defaults() -> Retained<NSUserDefaults> {
    NSUserDefaults::standardUserDefaults()
}

fn key(k: &str) -> Retained<NSString> {
    NSString::from_str(k)
}

/// A value the defaults hold under a key: `read` is `None` when nothing (usable) is saved.
pub trait Pref: Sized {
    fn read(k: &str) -> Option<Self>;
    fn write(&self, k: &str);
}

pub fn get<T: Pref>(k: &str, default: T) -> T {
    T::read(k).unwrap_or(default)
}

fn saved(k: &str) -> bool { defaults().objectForKey(&key(k)).is_some() }

impl Pref for bool {
    fn read(k: &str) -> Option<bool> { saved(k).then(|| defaults().boolForKey(&key(k))) }
    fn write(&self, k: &str) { defaults().setBool_forKey(*self, &key(k)) }
}

impl Pref for i64 {
    fn read(k: &str) -> Option<i64> { saved(k).then(|| defaults().integerForKey(&key(k)) as i64) }
    fn write(&self, k: &str) { defaults().setInteger_forKey(*self as isize, &key(k)) }
}

impl Pref for f64 {
    fn read(k: &str) -> Option<f64> { saved(k).then(|| defaults().doubleForKey(&key(k))) }
    fn write(&self, k: &str) { defaults().setDouble_forKey(*self, &key(k)) }
}

/// A list of strings; `None` if there is none.
impl Pref for Vec<String> {
    fn read(k: &str) -> Option<Vec<String>> { defaults().stringArrayForKey(&key(k)).map(|a| a.iter().map(|s| s.to_string()).collect()) }
    fn write(&self, k: &str) {
        let names: Vec<Retained<NSString>> = self.iter().map(|s| NSString::from_str(s)).collect();
        unsafe { defaults().setObject_forKey(Some(&NSArray::from_retained_slice(&names)), &key(k)) };
    }
}

/// A string from the app's defaults, or failing that the global domain (the system's
/// appearance, say), which the standard defaults search after the app's own.
pub fn get_string(k: &str) -> Option<String> {
    defaults().stringForKey(&key(k)).map(|s| s.to_string())
}

pub fn set_string(k: &str, v: &str) {
    unsafe { defaults().setObject_forKey(Some(&NSString::from_str(v)), &key(k)) };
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
    /// On a Mac with a camera notch, pointing at it opens a summary of the readings.
    pub notch_summary: bool,
    /// Which readings the notch summary shows.
    pub notch_readings: Vec<NotchReading>,
    /// Whether the notch summary shows the most serious alert.
    pub notch_alert: bool,
    /// Whether the notch opens by itself for a moment when an alert comes or the charger is plugged in.
    pub notch_peek: bool,
    pub history_days: i64,
    /// An app's CPU, as a percent of the whole Mac, that raises an alert once held.
    pub cpu_alert_percent: f64,
    pub hot_alert_celsius: f64,
    /// How much an app's memory must grow within 15 minutes to raise an alert, in MB.
    pub growth_alert_mb: f64,
    /// How little of the startup disk may be free before an alert, in percent.
    pub low_disk_percent: f64,
    /// Kinds of alert that are listed but never sent as notifications.
    pub muted_alerts: Vec<AlertKind>,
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
    /// The order of the Toggles page, and the toggles Palm's menu shows.
    pub toggles: ToggleSettings,
}

/// How wide the sidebar's gray runs round the page's panel, in points.
pub const WINDOW_FRAME: f64 = 8.0;

impl Settings {
    pub fn load() -> Settings {
        let s = Settings {
            update_interval: get("updateInterval", 2.0),
            fahrenheit: get("fahrenheit", system_fahrenheit()),
            menu_bar_readings: Vec::<String>::read("menuBarReadings").map(|v| v.iter().filter_map(|s| MenuBarReading::parse(s)).collect()).unwrap_or_else(|| vec![MenuBarReading::Cpu, MenuBarReading::Memory]),
            notifications: get("notifications", false),
            open_window_at_launch: get("openWindowAtLaunch", true),
            notch_summary: get("notchSummary", true),
            notch_readings: Vec::<String>::read("notchReadings").map(|v| v.iter().filter_map(|s| NotchReading::parse(s)).collect()).unwrap_or_else(|| NotchReading::ALL.to_vec()),
            notch_alert: get("notchAlert", true),
            notch_peek: get("notchPeek", true),
            history_days: get("historyDays", 30),
            cpu_alert_percent: get("appCpuAlertShare", 10.0),
            hot_alert_celsius: get("hotAlertCelsius", 95.0),
            growth_alert_mb: get("growthAlertMB", 1024.0),
            low_disk_percent: get("lowDiskPercent", 10.0),
            muted_alerts: Vec::<String>::read("mutedAlerts").map(|v| v.iter().filter_map(|s| AlertKind::parse(s)).collect()).unwrap_or_default(),
            slow_on_battery: get("slowOnBattery", true),
            network_bits: get("networkBits", false),
            cpu_alert_seconds: get("cpuAlertSeconds", 120.0),
            charge_alert: get("chargeAlert", 0),
            tweaks: Tweaks::load(),
            toggles: ToggleSettings::load(),
        };
        palm_core::format::set_network_bits(s.network_bits);
        s
    }

    /// Writes every preference back.
    pub fn save(&self) {
        self.update_interval.write("updateInterval");
        self.fahrenheit.write("fahrenheit");
        self.menu_bar_readings.iter().map(|r| r.raw().to_string()).collect::<Vec<_>>().write("menuBarReadings");
        self.notifications.write("notifications");
        self.open_window_at_launch.write("openWindowAtLaunch");
        self.notch_summary.write("notchSummary");
        self.notch_readings.iter().map(|r| r.raw().to_string()).collect::<Vec<_>>().write("notchReadings");
        self.notch_alert.write("notchAlert");
        self.notch_peek.write("notchPeek");
        self.history_days.write("historyDays");
        self.cpu_alert_percent.write("appCpuAlertShare");
        self.hot_alert_celsius.write("hotAlertCelsius");
        self.growth_alert_mb.write("growthAlertMB");
        self.low_disk_percent.write("lowDiskPercent");
        self.muted_alerts.iter().map(|k| k.raw().to_string()).collect::<Vec<_>>().write("mutedAlerts");
        self.slow_on_battery.write("slowOnBattery");
        self.network_bits.write("networkBits");
        self.cpu_alert_seconds.write("cpuAlertSeconds");
        self.charge_alert.write("chargeAlert");
        palm_core::format::set_network_bits(self.network_bits);
        self.tweaks.save();
        self.toggles.save();
    }

    /// Adds or removes a reading of the notch summary, keeping the Overview's order.
    pub fn toggle_notch(&mut self, reading: NotchReading) {
        self.notch_readings = NotchReading::ALL.iter().copied().filter(|r| self.notch_readings.contains(r) != (*r == reading)).collect();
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

    /// Whether notifications for one kind of alert are muted.
    pub fn is_muted(&self, kind: AlertKind) -> bool {
        self.muted_alerts.contains(&kind)
    }

    /// How long history is kept, in seconds.
    pub fn history_seconds(&self) -> f64 {
        self.history_days as f64 * 86400.0
    }

    /// Mutes or unmutes notifications for one kind of alert.
    pub fn toggle_muted(&mut self, kind: AlertKind) {
        if let Some(i) = self.muted_alerts.iter().position(|m| *m == kind) {
            self.muted_alerts.remove(i);
        } else {
            self.muted_alerts.push(kind);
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
    use crate::tweaks::{SuperModifiers, SuperSource, SuperTap, Tweak, WindowTrigger};

    /// Every preference written by `save` comes back from `load` unchanged.
    #[test]
    fn save_then_load_keeps_every_field() {
        let s = Settings {
            update_interval: 5.0,
            fahrenheit: true,
            menu_bar_readings: vec![MenuBarReading::Gpu, MenuBarReading::Battery],
            notifications: true,
            open_window_at_launch: false,
            notch_summary: false,
            notch_readings: vec![NotchReading::Gpu, NotchReading::Storage],
            notch_alert: false,
            notch_peek: false,
            history_days: 90,
            cpu_alert_percent: 33.0,
            hot_alert_celsius: 88.0,
            growth_alert_mb: 512.0,
            low_disk_percent: 7.0,
            muted_alerts: vec![AlertKind::Cpu, AlertKind::Disk],
            slow_on_battery: false,
            network_bits: true,
            cpu_alert_seconds: 60.0,
            charge_alert: 80,
            tweaks: Tweaks {
                on: {
                    let mut on = Tweaks::OFF.on;
                    for t in Tweak::ALL {
                        on.set(t, !matches!(t, Tweak::FocusWaitForStop | Tweak::DmgTrashDownload));
                    }
                    on
                },
                focus_delay_ms: 500,
                super_source: SuperSource::RightOption,
                super_modifiers: SuperModifiers::Meh,
                super_tap: SuperTap::Escape,
                window_trigger: WindowTrigger::RightControl,
                volume_max: 35,
            },
            toggles: ToggleSettings { order: Toggle::ALL.into_iter().rev().collect(), in_menu: vec![Toggle::LockScreen, Toggle::DarkMode] },
        };
        s.save();
        let back = Settings::load();
        palm_core::format::set_network_bits(false);
        assert_eq!(back, s);
    }
}

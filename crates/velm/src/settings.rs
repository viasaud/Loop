//! Preferences, kept in the user defaults under the same keys the Swift app used.

use objc2::rc::Retained;
use objc2_foundation::{NSArray, NSData, NSLocale, NSString, NSUserDefaults};
use velm_core::insights::InsightThresholds;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuBarReading {
    Cpu,
    Memory,
    Gpu,
    Temperature,
    Network,
    Power,
    Battery,
}

impl MenuBarReading {
    /// The order of the menu bar and of the choices in Settings.
    pub const ALL: [MenuBarReading; 7] = [
        MenuBarReading::Cpu,
        MenuBarReading::Memory,
        MenuBarReading::Gpu,
        MenuBarReading::Temperature,
        MenuBarReading::Network,
        MenuBarReading::Power,
        MenuBarReading::Battery,
    ];
    /// Its name in the defaults, and in Settings.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            MenuBarReading::Cpu => ("cpu", "CPU"),
            MenuBarReading::Memory => ("memory", "Memory"),
            MenuBarReading::Gpu => ("gpu", "GPU"),
            MenuBarReading::Temperature => ("temperature", "Temperature"),
            MenuBarReading::Network => ("network", "Network"),
            MenuBarReading::Power => ("power", "Power"),
            MenuBarReading::Battery => ("battery", "Battery"),
        }
    }
    pub fn raw(self) -> &'static str {
        self.names().0
    }
    pub fn parse(s: &str) -> Option<MenuBarReading> {
        Self::ALL.iter().copied().find(|r| r.raw() == s)
    }
    pub fn label(self) -> &'static str {
        self.names().1
    }
}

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

fn get_bool(k: &str, default: bool) -> bool {
    if has(k) { defaults().boolForKey(&key(k)) } else { default }
}

fn get_i64(k: &str, default: i64) -> i64 {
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
fn get_strings(k: &str) -> Vec<String> {
    defaults().stringArrayForKey(&key(k)).map(|a| a.iter().map(|s| s.to_string()).collect()).unwrap_or_default()
}

fn set_strings<S: AsRef<str>>(k: &str, v: &[S]) {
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

/// Whether the window is drawn light or dark: as the system is, or one chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];
    /// Its name in the defaults, and in Settings.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            ThemeChoice::System => ("system", "System"),
            ThemeChoice::Light => ("light", "Light"),
            ThemeChoice::Dark => ("dark", "Dark"),
        }
    }
    fn raw(self) -> &'static str {
        self.names().0
    }
    pub fn label(self) -> &'static str {
        self.names().1
    }
    fn parse(s: &str) -> Option<ThemeChoice> {
        ThemeChoice::ALL.into_iter().find(|t| t.raw() == s)
    }
}

/// The font's style as saved; a family, width or weight OpenMono doesn't have is its default.
/// The alternate letters are kept by their feature tags.
fn load_font() -> crate::ui::font::Style {
    use crate::ui::font::{Family, Style, Width, ALTERNATES, WEIGHTS};
    let weight = get_i64("fontWeight", 400);
    let alternates = get_strings("fontAlternates");
    Style {
        family: get_string("fontFamily").and_then(|f| Family::parse(&f)).unwrap_or(Family::OpenMono),
        width: get_string("fontWidth").and_then(|w| Width::parse(&w)).unwrap_or(Width::Normal),
        weight: WEIGHTS.iter().map(|w| w.0).find(|w| i64::from(*w) == weight).unwrap_or(400),
        italic: get_bool("fontItalic", false),
        ligatures: get_bool("fontLigatures", false),
        alternates: ALTERNATES.map(|a| alternates.iter().any(|t| t == a.0)),
    }
}

/// Preferences, persisted in the user defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Light, dark, or as the system is.
    pub theme: ThemeChoice,
    /// The width, weight and slant of OpenMono the window is set in.
    pub font: crate::ui::font::Style,
    pub update_interval: f64,
    pub fahrenheit: bool,
    pub menu_bar_readings: Vec<MenuBarReading>,
    pub notifications: bool,
    pub hide_dock_icon: bool,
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
    /// The window opens on the page it was last left on, rather than the Overview.
    pub open_last_page: bool,
    /// A left click on the menu bar item opens the window rather than the menu.
    pub click_opens_window: bool,
    /// On battery power, readings are taken at most every 5 seconds.
    pub slow_on_battery: bool,
    /// Network speeds in bits a second rather than bytes.
    pub network_bits: bool,
    /// The keyboard shortcut that opens Velm, an index into `hotkey::CHOICES` (0 for none).
    pub hotkey: i64,
    /// How long an app must stay above the CPU limit before an alert, in seconds.
    pub cpu_alert_seconds: f64,
    /// Notify once the battery charges to this percent on power (0 for never).
    pub charge_alert: i64,
    /// The icon Velm shows in the Dock, a key in `app_icon::VARIANTS`.
    pub app_icon: String,
    /// How wide the sidebar's gray runs round the page's panel, in points (`FRAME_WIDTHS`).
    pub window_frame: i64,
}

/// The widths the window's frame can be, in points.
pub const FRAME_WIDTHS: [i64; 6] = [4, 8, 12, 16, 20, 24];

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
            hide_dock_icon: get_bool("hideDockIcon", true),
            open_window_at_launch: get_bool("openWindowAtLaunch", true),
            history_days: get_i64("historyDays", 30),
            cpu_alert_percent: get_f64("appCpuAlertShare", 10.0),
            hot_alert_celsius: get_f64("hotAlertCelsius", 95.0),
            growth_alert_mb: get_f64("growthAlertMB", 1024.0),
            low_disk_percent: get_f64("lowDiskPercent", 10.0),
            muted_alerts: get_strings("mutedAlerts"),
            open_last_page: get_bool("openLastPage", true),
            theme: get_string("theme").and_then(|t| ThemeChoice::parse(&t)).unwrap_or(ThemeChoice::System),
            font: load_font(),
            click_opens_window: get_bool("clickOpensWindow", false),
            slow_on_battery: get_bool("slowOnBattery", true),
            network_bits: get_bool("networkBits", false),
            hotkey: get_i64("hotkey", 0),
            cpu_alert_seconds: get_f64("cpuAlertSeconds", 120.0),
            charge_alert: get_i64("chargeAlert", 0),
            window_frame: Some(get_i64("windowFrame", 12)).filter(|w| FRAME_WIDTHS.contains(w)).unwrap_or(12),
            app_icon: get_string("appIcon").filter(|k| crate::app_icon::variant(k).is_some()).unwrap_or_else(|| crate::app_icon::DEFAULT.to_string()),
        };
        velm_core::format::set_network_bits(s.network_bits);
        s
    }

    /// Writes every preference back.
    pub fn save(&self) {
        set_f64("updateInterval", self.update_interval);
        set_bool("fahrenheit", self.fahrenheit);
        set_strings("menuBarReadings", &self.menu_bar_readings.iter().map(|r| r.raw()).collect::<Vec<_>>());
        set_bool("notifications", self.notifications);
        set_bool("hideDockIcon", self.hide_dock_icon);
        set_bool("openWindowAtLaunch", self.open_window_at_launch);
        set_i64("historyDays", self.history_days);
        set_f64("appCpuAlertShare", self.cpu_alert_percent);
        set_f64("hotAlertCelsius", self.hot_alert_celsius);
        set_f64("growthAlertMB", self.growth_alert_mb);
        set_f64("lowDiskPercent", self.low_disk_percent);
        set_strings("mutedAlerts", &self.muted_alerts);
        set_bool("openLastPage", self.open_last_page);
        set_string("theme", self.theme.raw());
        set_string("fontWidth", self.font.width.raw());
        set_i64("fontWeight", i64::from(self.font.weight));
        set_bool("fontItalic", self.font.italic);
        set_string("fontFamily", self.font.family.raw());
        set_bool("fontLigatures", self.font.ligatures);
        let chosen = crate::ui::font::ALTERNATES.iter().zip(self.font.alternates).filter(|(_, on)| *on).map(|(a, _)| a.0);
        set_strings("fontAlternates", &chosen.collect::<Vec<_>>());
        set_bool("clickOpensWindow", self.click_opens_window);
        set_bool("slowOnBattery", self.slow_on_battery);
        set_bool("networkBits", self.network_bits);
        set_i64("hotkey", self.hotkey);
        set_f64("cpuAlertSeconds", self.cpu_alert_seconds);
        set_i64("chargeAlert", self.charge_alert);
        velm_core::format::set_network_bits(self.network_bits);
        set_string("appIcon", &self.app_icon);
        set_i64("windowFrame", self.window_frame);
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

    /// Every preference written by `save` comes back from `load` unchanged.
    #[test]
    fn save_then_load_keeps_every_field() {
        let font = crate::ui::font::Style { weight: 700, italic: true, ligatures: true, alternates: [true, false, true, false], ..crate::ui::font::Style::DEFAULT };
        let s = Settings {
            theme: ThemeChoice::Dark,
            font,
            update_interval: 5.0,
            fahrenheit: true,
            menu_bar_readings: vec![MenuBarReading::Gpu, MenuBarReading::Battery],
            notifications: true,
            hide_dock_icon: false,
            open_window_at_launch: false,
            history_days: 90,
            cpu_alert_percent: 33.0,
            hot_alert_celsius: 88.0,
            growth_alert_mb: 512.0,
            low_disk_percent: 7.0,
            muted_alerts: vec!["cpu".into(), "disk".into()],
            open_last_page: false,
            click_opens_window: true,
            slow_on_battery: false,
            network_bits: true,
            hotkey: 2,
            cpu_alert_seconds: 60.0,
            charge_alert: 80,
            app_icon: crate::app_icon::DEFAULT.to_string(),
            window_frame: 20,
        };
        s.save();
        let back = Settings::load();
        velm_core::format::set_network_bits(false);
        assert_eq!(back, s);
    }
}

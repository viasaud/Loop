//! The Mac's lead readings: the ones each hardware page leads with (CPU, memory, GPU, network,
//! disk, storage, battery, temperature), each with its figure, how high it runs, the colour of its
//! state, and the alert going on about it. The Overview's sheet and the notch summary are both
//! drawn from these, and the alerts that need attention.

use super::{heat_color, load_color, share_reading};
use crate::ui::theme::{pressure_color, Color, HEALTHY_HUE};
use palm_core::format as fmt;
use palm_core::insights::{Insight, Severity};
use palm_core::link::PageId;
use palm_core::models::{BatterySnapshot, Snapshot};

/// A reading that can be read: its figure, how high it runs (0 to 1), and the colour of its gauge.
pub struct Shown {
    pub figure: fmt::Reading,
    pub share: f64,
    pub ink: Color,
}

/// One lead reading: what it is called, the page that leads with it, what it reads (none while it
/// can't be read), the most serious alert about it, and what it means in a few words.
pub struct LeadReading {
    pub label: &'static str,
    pub page: PageId,
    pub shown: Option<Shown>,
    pub alert: Option<Severity>,
    pub tip: Option<String>,
}

impl LeadReading {
    fn new(label: &'static str, page: PageId, shown: Option<(fmt::Reading, f64, Color)>, alert: Option<Severity>, tip: Option<String>) -> LeadReading {
        LeadReading { label, page, shown: shown.map(|(figure, share, ink)| Shown { figure, share, ink }), alert, tip }
    }
}

/// The most serious alert going on whose id starts with one of `prefixes`.
fn alert_on(insights: &[Insight], prefixes: &[&str]) -> Option<Severity> {
    insights.iter().filter(|i| i.severity >= Severity::Warning && prefixes.iter().any(|p| i.id.starts_with(p))).map(|i| i.severity).max()
}

/// Nothing read yet: every lead reading's place, empty.
pub fn empty_readings() -> Vec<LeadReading> {
    let pages = [("CPU", PageId::Cpu), ("Memory", PageId::Memory), ("GPU", PageId::Gpu), ("Network", PageId::Network), ("Disk", PageId::Disk), ("Storage", PageId::Disk), ("Battery", PageId::Power), ("Temperature", PageId::Sensors)];
    pages.into_iter().map(|(label, page)| LeadReading::new(label, page, None, None, None)).collect()
}

/// The lead readings, in the order the pages follow.
pub fn lead_readings(s: &Snapshot, insights: &[Insight], fahrenheit: bool) -> Vec<LeadReading> {
    let healthy = HEALTHY_HUE.main;
    let load = |v: f64| (share_reading(v), v, load_color(healthy, v));
    let cpu = s.cpu.total().clamp(0.0, 1.0);
    let used = s.memory.used_fraction();
    let gpu = s.gpu.utilization.clamp(0.0, 1.0);
    let (net, disk) = (&s.network, &s.disk);
    let memory = LeadReading::new("Memory", PageId::Memory, Some((share_reading(used), used, pressure_color(s.memory.pressure))), alert_on(insights, &["memory.pressure", "growth."]), Some(format!("{} of {} used", fmt::bytes(s.memory.used()), fmt::bytes(s.memory.total))));
    let storage = disk.boot().map(|b| {
        let (amount, unit) = fmt::storage_reading(b.available);
        ((amount, format!("{unit} free")), if b.total > 0 { 1.0 - b.available as f64 / b.total as f64 } else { 0.0 }, healthy)
    });
    let storage = LeadReading::new("Storage", PageId::Disk, storage, alert_on(insights, &["disk.low"]), disk.boot().map(|b| format!("The startup disk holds {}", fmt::storage(b.total))));
    let hottest = s.sensors.hottest();
    let heat = LeadReading::new("Temperature", PageId::Sensors, hottest.map(|h| (fmt::temperature_reading(h.celsius, fahrenheit), h.celsius / 100.0, heat_color(h.celsius))), alert_on(insights, &["thermal"]), hottest.map(|h| format!("The hottest of the Mac's sensors: {}", h.name)));
    vec![
        LeadReading::new("CPU", PageId::Cpu, Some(load(cpu)), alert_on(insights, &["cpu."]), None),
        memory,
        LeadReading::new("GPU", PageId::Gpu, s.gpu.available.then(|| load(gpu)), None, None),
        LeadReading::new("Network", PageId::Network, Some((fmt::net_rate_reading(net.down_rate + net.up_rate), rate_share(net.down_rate + net.up_rate), healthy)), None, None),
        LeadReading::new("Disk", PageId::Disk, Some((fmt::rate_reading(disk.read_rate + disk.write_rate), rate_share(disk.read_rate + disk.write_rate), healthy)), None, None),
        storage,
        power(s, insights),
        heat,
    ]
}

/// The battery's charge, or on a Mac without one, what it draws.
fn power(s: &Snapshot, insights: &[Insight]) -> LeadReading {
    let b = &s.battery;
    if b.present {
        let shown = Some(((b.percent.to_string(), "%".into()), b.percent as f64 / 100.0, HEALTHY_HUE.main));
        return LeadReading::new("Battery", PageId::Power, shown, alert_on(insights, &["battery"]), Some(battery_state(b)));
    }
    LeadReading::new("Power", PageId::Power, b.system_power.map(|w| (fmt::power_reading(w), w / POWER_FULL, HEALTHY_HUE.main)), None, None)
}

/// What a desktop Mac's gauge stands for when full, in watts.
const POWER_FULL: f64 = 100.0;

/// What the battery is doing, in a few words.
fn battery_state(b: &BatterySnapshot) -> String {
    let left = b.minutes_remaining.map(|m| fmt::duration(m as f64 * 60.0));
    match (b.on_ac, b.is_charging, b.fully_charged, left) {
        (true, _, true, _) => "Fully charged".into(),
        (true, true, _, Some(l)) => format!("Charging, {l} until full"),
        (true, true, _, None) => "Charging".into(),
        (true, false, _, _) => "Not charging".into(),
        (false, _, _, Some(l)) => format!("{l} left"),
        (false, _, _, None) => "On battery".into(),
    }
}

/// How high a rate of bytes runs on a gauge: a step for each tenfold from 1 KB/s, so a
/// trickle and a download both read; full at 100 MB/s.
fn rate_share(bytes_per_second: f64) -> f64 {
    if bytes_per_second < 1024.0 { 0.0 } else { ((bytes_per_second / 1024.0).log10() / 5.0).clamp(0.0, 1.0) }
}

/// The alerts going on that need attention, the most serious first.
pub fn active_alerts(insights: &[Insight]) -> Vec<&Insight> {
    let mut active: Vec<&Insight> = insights.iter().filter(|i| i.severity >= Severity::Warning).collect();
    active.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.since.total_cmp(&b.since)));
    active
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rates_gauge_climbs_a_step_pair_for_each_tenfold() {
        assert_eq!(rate_share(500.0), 0.0);
        assert!((rate_share(1000.0 * 1024.0) - 0.6).abs() < 1e-9, "1,000 KB/s is three tenfolds of five");
        assert_eq!(rate_share(1e12), 1.0);
    }

    #[test]
    fn the_battery_says_what_it_is_doing() {
        assert_eq!(battery_state(&BatterySnapshot { on_ac: true, fully_charged: true, ..Default::default() }), "Fully charged");
        assert_eq!(battery_state(&BatterySnapshot { on_ac: true, is_charging: true, ..Default::default() }), "Charging");
        assert_eq!(battery_state(&BatterySnapshot { on_ac: true, ..Default::default() }), "Not charging");
        assert_eq!(battery_state(&BatterySnapshot::default()), "On battery");
        assert_eq!(battery_state(&BatterySnapshot { minutes_remaining: Some(90), ..Default::default() }), format!("{} left", fmt::duration(5400.0)));
    }

    #[test]
    fn a_bare_mac_has_every_readings_place_empty() {
        let all = empty_readings();
        assert_eq!(all.len(), 8);
        assert!(all.iter().all(|r| r.shown.is_none() && r.alert.is_none()));
    }
}

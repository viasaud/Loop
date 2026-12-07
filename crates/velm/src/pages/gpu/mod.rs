//! The GPU page: how busy the graphics processor is now and over the range, then its memory and
//! heat, then the apps keeping it busy.
//!
//! How busy it is comes from the apps' own GPU time, so the page's figure is what the apps under
//! it add up to. The clock, power and limits are IOReport's, read only while this page is open;
//! until its second sample the clock and power show a dash, never a gap. A limit or a restart
//! is listed only while there is one to tell of.

use crate::kit::{fact_rows, kind_table, percent_text, table_stack, Kind, top_apps_under, lead, share_read, share_text, Stat};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::chart::{load_color, load_zones, time_label, Series, TimeChart};
use crate::ui::ctx::Ui;
use crate::ui::theme::palette::PARTS;
use crate::ui::theme::{HEALTHY_HUE, Color};
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::models::{GpuSnapshot, GpuStates, SensorGroup, Snapshot};
use crate::pages::page::{Group, Page, Reads};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    available: |st| st.snapshot.gpu.available,
    figure: |st| velm_core::format::percent(st.snapshot.gpu.utilization),
    reads: Reads { chip: Some(velm_core::ioreport::ChipPart::Gpu), ..Reads::NONE },
    ..Page::new(PageId::Gpu, "GPU", "cube", Group::Hardware, render)
};

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(PageId::Gpu);
    let s = &st.snapshot;
    let g = &s.gpu;
    let now = g.utilization;
    let points = st.series_steps(MetricKey::Gpu, range, 360);
    let mut chart = TimeChart::new("gpu.chart", vec![Series::new("GPU", load_color(HEALTHY_HUE.main, now), points)], range.seconds(), s.date);
    chart.zones = load_zones(HEALTHY_HUE.main, 1.0);
    let [peak, average] = Stat::peak_average(st, MetricKey::Gpu, range, share_text);
    let stats = [peak, average, clock_stat(g.states.as_ref()), power_stat(g)];
    let read = share_read(|f| load_color(HEALTHY_HUE.main, f), |date, _| time_label(date, range.seconds()), now, || "Share of time the GPU was busy".to_string());
    let (lead_h, moment) = lead(ui, st, PageId::Gpu, chart, &stats, read, x, y, w);
    let fahrenheit = st.settings.fahrenheit;
    lead_h
        + top_apps_under(app, ui, AppMetric::Gpu, "GPU", range, moment, x, y + lead_h, w, |ui, x, y, w| {
            table_stack(ui, x, y, w, &[&|ui, x, y, w| gpu_memory(ui, g, s.memory.total, x, y, w), &|ui, x, y, w| facts(ui, s, fahrenheit, x, y, w)])
        })
}

/// The average clock while the GPU was on, "Off" for a sample it slept through.
fn clock_stat(states: Option<&GpuStates>) -> Stat {
    let Some(s) = states else {
        return Stat::new("Clock", "—".into(), "Shows once this page has taken two readings");
    };
    let top = s.max_mhz.map(|m| format!(". Its top speed is {}", fmt::clock(m))).unwrap_or_default();
    match s.mhz() {
        Some(mhz) => Stat::new("Clock", fmt::clock(mhz), format!("Average speed while the GPU was on, which was {} of the last {}{top}", percent_text(s.on * 100.0), seconds(s.seconds))),
        None => Stat::new("Clock", "Off".into(), format!("The GPU was powered off for the last {}", seconds(s.seconds))),
    }
}

fn power_stat(g: &GpuSnapshot) -> Stat {
    let over = g.states.as_ref().map_or("since the previous reading".to_string(), |s| format!("over the last {}", seconds(s.seconds)));
    Stat::new("Power", g.power.map_or("—".into(), fmt::power), format!("The GPU's average power draw {over}"))
}

/// A sample's length, to the hundredth of a second, as a tooltip's sentence says it.
fn seconds(s: f64) -> String {
    format!("{s:.2} seconds")
}

/// The graphics processor's memory, as the memory page lists its kinds: what it is using and
/// what macOS has set aside for it, each with its share of the Mac's memory.
fn gpu_memory(ui: &mut Ui, g: &GpuSnapshot, mac_total: u64, x: f64, y: f64, w: f64) -> f64 {
    let total = mac_total.max(1) as f64;
    let kinds: [(&str, u64, Color, &str); 2] = [
        ("In use", g.memory_in_use, PARTS[0], "Memory the GPU is using right now"),
        ("Allocated", g.memory_allocated, PARTS[1], "Memory set aside for the GPU, from the RAM it shares with the CPU"),
    ];
    let kinds: Vec<Kind> = kinds.iter().map(|(name, bytes, color, tip)| Kind::share(name, fmt::bytes(*bytes), *tip, *color, *bytes as f64, total)).collect();
    kind_table(ui, "gpu.kind", "GPU memory", Some("% of RAM"), "", &kinds, None, x, y, w)
}

/// The GPU's heat, and what only matters when it happens: a limit holding its clock down, or
/// the driver having had to restart it. Nothing to tell, no table.
fn facts(ui: &mut Ui, s: &Snapshot, fahrenheit: bool, x: f64, y: f64, w: f64) -> f64 {
    let facts = gpu_facts(s, fahrenheit);
    if facts.is_empty() { 0.0 } else { fact_rows(ui, "Graphics", &facts, x, y, w) }
}

fn gpu_facts(s: &Snapshot, fahrenheit: bool) -> Vec<(String, String)> {
    let g = &s.gpu;
    let mut f: Vec<(String, String)> = Vec::new();
    let hottest = s.sensors.temperatures.iter().filter(|t| t.group == SensorGroup::Gpu).map(|t| t.celsius).reduce(f64::max);
    if let Some(c) = hottest {
        f.push(("Hottest sensor".into(), fmt::temperature(c, fahrenheit)));
    }
    let states = g.states.as_ref();
    let limits = [("Limited by heat", states.and_then(|s| s.thermal_limit)), ("Limited by power", states.and_then(|s| s.power_limit))];
    for (name, share) in limits {
        if let Some(v) = share.filter(|v| *v > 0.0) {
            f.push((name.into(), format!("{} of the time", percent_text(v * 100.0))));
        }
    }
    if g.restarts > 0 {
        f.push(("Driver restarts".into(), format!("{} since startup", g.restarts)));
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use velm_core::models::TemperatureReading;

    fn states() -> GpuStates {
        GpuStates { seconds: 1.25, on: 0.2, speeds: vec![(338.0, 0.15), (1620.0, 0.05)], max_mhz: Some(1620.0), thermal_limit: Some(0.0), power_limit: Some(0.0125) }
    }

    #[test]
    fn the_clock_is_the_average_while_on_off_or_not_yet_read() {
        // (338 × 0.12 + 1620 × 0.08) / 0.2 = 850.8 MHz.
        let s = GpuStates { speeds: vec![(338.0, 0.12), (1620.0, 0.08)], ..states() };
        let on = clock_stat(Some(&s));
        assert_eq!(on.value, "851 MHz");
        assert!(on.tip.unwrap().contains("20.00% of the last 1.25 seconds. Its top speed is 1.62 GHz"));
        let off = GpuStates { on: 0.0, speeds: Vec::new(), ..s };
        assert_eq!(clock_stat(Some(&off)).value, "Off");
        assert_eq!(clock_stat(None).value, "—");
    }

    #[test]
    fn power_waits_for_its_reading() {
        let mut g = GpuSnapshot::default();
        assert_eq!(power_stat(&g).value, "—");
        g.power = Some(0.123);
        g.states = Some(states());
        let p = power_stat(&g);
        assert_eq!(p.value, "0.12 W");
        assert!(p.tip.unwrap().contains("over the last 1.25 seconds"));
    }

    fn snapshot() -> Snapshot {
        let mut s = Snapshot::default();
        s.gpu.restarts = 2;
        s.gpu.states = Some(states());
        let t = |celsius: f64, group: SensorGroup| TemperatureReading::new("", group, celsius);
        s.sensors.temperatures = vec![t(48.4, SensorGroup::Gpu), t(49.2, SensorGroup::Gpu), t(90.0, SensorGroup::Cpu)];
        s
    }

    fn named(facts: &[(String, String)]) -> Vec<(&str, &str)> {
        facts.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect()
    }

    #[test]
    fn the_facts_tell_only_what_happened() {
        let facts = gpu_facts(&snapshot(), false);
        // Only the GPU's sensors: the CPU's 90° is not the GPU's. No heat limit, so no row for it.
        assert_eq!(named(&facts), [("Hottest sensor", "49°C"), ("Limited by power", "1.25% of the time"), ("Driver restarts", "2 since startup")]);
        assert_eq!(named(&gpu_facts(&snapshot(), true))[0], ("Hottest sensor", "121°F"));
    }

    #[test]
    fn a_calm_gpu_has_only_its_heat_and_none_read_has_nothing() {
        let mut s = snapshot();
        s.gpu.restarts = 0;
        s.gpu.states = Some(GpuStates { power_limit: Some(0.0), ..states() });
        assert_eq!(named(&gpu_facts(&s, false)), [("Hottest sensor", "49°C")]);
        // Off the page's second sample and with no GPU sensor, there is nothing to tell.
        s.gpu.states = None;
        s.sensors.temperatures.clear();
        assert!(gpu_facts(&s, false).is_empty());
    }
}

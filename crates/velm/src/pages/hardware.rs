//! The hardware pages: CPU, memory, GPU, disk, network and sensors.

use super::common::{core_list, core_list_width, fact_rows, kind_table, percent_text, table_stack, Figure, Kind};
use super::lead::{beside_top_apps, lead, Stat};
use super::text::{self, flow_parts, flow_total};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::chart::{load_color, load_meter, load_state, load_zones, temperature_bounds, time_label, zone_color, zone_of, Scale, Series, TimeChart};
use crate::ui::ctx::Ui;
use crate::ui::theme::metrics;
use crate::ui::theme::{kind, pressure_severity, role, series, severity_color, Color};
use velm_core::insights::Severity;
use crate::ui::widgets::beside;
use velm_core::link::PageId as Page;
use velm_core::format as fmt;
use velm_core::history::{MetricKey, TimedValue};
use velm_core::models::{NetworkSnapshot, SensorGroup, SensorSnapshot, ThermalLevel};

/// The CPU page: the load now and over the range, then the cores beside the apps behind it.
pub fn cpu(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Cpu);
    let cpu = &st.snapshot.cpu;
    let share = |f: f64| percent_text(f * 100.0);
    let now = cpu.total();
    let points = st.series_steps(MetricKey::Cpu, range, 360);
    let mut chart = TimeChart::new("cpu.chart", vec![Series::new("CPU", load_color(now), points)], range.seconds(), st.snapshot.date);
    chart.zones = load_zones(1.0);
    let mut stats = vec![
        Stat::peak(st, MetricKey::Cpu, range, share),
        Stat::average(st, MetricKey::Cpu, range, share),
        Stat::new("Load, 1 min", format!("{:.2}", cpu.load1), format!("getloadavg(): {:.2} (1m), {:.2} (5m), {:.2} (15m), over {} logical CPUs", cpu.load1, cpu.load5, cpu.load15, cpu.cores.len())),
    ];
    if let Some(p) = cpu.power {
        stats.push(Stat::new("Power", fmt::power(p), "CPU Energy over the last sample · IOReport Energy Model"));
    }
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (share(v[0]), load_state(v[0]), time_label(date, range.seconds())),
        None => (share(now), load_state(now), format!("user {} · system {} · idle {}", share(cpu.user), share(cpu.system), share(cpu.idle))),
    };
    let (lead_h, moment) = lead(ui, st, Page::Cpu, chart, &stats, read, x, y, w);
    // Side by side only when each half still has room for the cores in two columns.
    let min_col = if cpu.cores.is_empty() { f64::INFINITY } else { core_list_width(2) };
    lead_h + beside_top_apps(app, ui, AppMetric::Cpu, "CPU", min_col, range, moment, x, y + lead_h, w, |ui, x, y, w| {
        if cpu.cores.is_empty() { 0.0 } else { core_list(ui, &cpu.cores, &cpu.clocks, x, y, w) }
    })
}

/// The memory page: how much is in use now and over the range, then where it has gone beside
/// the apps holding the most.
pub fn memory(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Memory);
    let m = &st.snapshot.memory;
    let total = m.total.max(1) as f64;
    let share = |f: f64| percent_text(f * 100.0);
    // The dot says the pressure, quiet while it is normal; the line is data, drawn amber or red
    // only under pressure.
    let severity = pressure_severity(m.pressure);
    let pressure = if severity == Severity::Good { role::QUIET } else { severity_color(severity) };
    let line = if severity == Severity::Good { role::LINE } else { pressure };
    let points = st.series_steps(MetricKey::Memory, range, 360);
    let mut chart = TimeChart::new("memory.chart", vec![Series::new("Memory", line, points)], range.seconds(), st.snapshot.date);
    // Against the whole of memory: use barely moves, and a scale fitted to it would make a
    // still line look like a wall.
    chart.scale = Scale::Fixed(1.0);
    let swap = Stat::new("Swap", fmt::bytes(m.swap_used), format!("vm.swapusage: {} used of {} allocated", fmt::bytes(m.swap_used), fmt::bytes(m.swap_total)));
    let stats = [
        Stat::peak(st, MetricKey::Memory, range, share),
        Stat::average(st, MetricKey::Memory, range, share),
        swap,
    ];
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (share(v[0]), pressure, format!("{} · {}", time_label(date, range.seconds()), fmt::bytes((v[0] * total) as u64))),
        None => (
            share(m.used_fraction()),
            pressure,
            format!("{} used of {} · pressure {} · {}% available", fmt::bytes(m.used()), fmt::capacity(m.total), m.pressure.label().to_lowercase(), m.available_percent),
        ),
    };
    let (lead_h, moment) = lead(ui, st, Page::Memory, chart, &stats, read, x, y, w);
    lead_h + beside_top_apps(app, ui, AppMetric::Memory, "Memory", metrics::MIN_COLUMN, range, moment, x, y + lead_h, w, |ui, x, y, w| memory_breakdown(ui, m, x, y, w))
}

/// The GPU page: how busy the graphics processor is now and over the range, then its memory
/// beside the apps keeping it busy.
pub fn gpu(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Gpu);
    let g = &st.snapshot.gpu;
    let share = |f: f64| percent_text(f * 100.0);
    let now = g.utilization;
    let points = st.series_steps(MetricKey::Gpu, range, 360);
    let mut chart = TimeChart::new("gpu.chart", vec![Series::new("GPU", load_color(now), points)], range.seconds(), st.snapshot.date);
    chart.zones = load_zones(1.0);
    let mut stats = vec![
        Stat::peak(st, MetricKey::Gpu, range, share),
        Stat::average(st, MetricKey::Gpu, range, share),
    ];
    if let Some(mhz) = g.clock_mhz {
        let top = g.max_mhz.map(|m| format!(", of {} at most", fmt::clock(m))).unwrap_or_default();
        stats.push(Stat::new("Clock", fmt::clock(mhz), format!("Average while the GPU was on{top} · IOReport GPU Performance States")));
    }
    if let Some(p) = g.power {
        stats.push(Stat::new("Power", fmt::power(p), "GPU Energy over the last sample · IOReport Energy Model"));
    }
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (share(v[0]), load_state(v[0]), time_label(date, range.seconds())),
        None => (share(now), load_state(now), "Share of time the GPU was busy".to_string()),
    };
    let (lead_h, moment) = lead(ui, st, Page::Gpu, chart, &stats, read, x, y, w);
    let mac_total = st.snapshot.memory.total;
    lead_h + beside_top_apps(app, ui, AppMetric::Gpu, "GPU", metrics::MIN_COLUMN, range, moment, x, y + lead_h, w, |ui, x, y, w| gpu_memory(ui, g, mac_total, x, y, w))
}

/// The graphics processor's memory, as the memory page lists its kinds: what it is using and
/// what macOS has set aside for it, each with its share of the Mac's memory.
fn gpu_memory(ui: &mut Ui, g: &velm_core::models::GpuSnapshot, mac_total: u64, x: f64, y: f64, w: f64) -> f64 {
    let total = mac_total.max(1) as f64;
    let kinds: [(&str, u64, Color, &str); 2] = [
        ("In use", g.memory_in_use, kind::FIRST, "IOAccelerator \"In use system memory\": unified memory the GPU is using now"),
        ("Allocated", g.memory_allocated, kind::RECLAIMABLE, "IOAccelerator \"Alloc system memory\": unified memory allocated to the GPU, shared with the CPU"),
    ];
    let kinds: Vec<Kind> = kinds.iter().map(|(name, bytes, color, tip)| Kind::share(name, fmt::bytes(*bytes), *tip, *color, *bytes as f64, total)).collect();
    kind_table(ui, "gpu.kind", "GPU memory", Some("Of RAM"), "", &kinds, None, x, y, w)
}

/// Where the memory has gone: one bar of the kinds in proportion, then each kind as the Apps
/// page lists an app, its tick meter and share in the bar's colour.
fn memory_breakdown(ui: &mut Ui, m: &velm_core::models::MemorySnapshot, x: f64, y: f64, w: f64) -> f64 {
    let total = m.total.max(1) as f64;
    let kinds = [
        ("App memory", m.app, kind::FIRST, "Anonymous pages: internal − purgeable (host_statistics64)"),
        ("Wired", m.wired, kind::SECOND, "wire_count: kernel memory that cannot be paged out or compressed"),
        ("Compressed", m.compressed, kind::THIRD, "compressor_page_count: pages the compressor occupies"),
        ("Cached files", m.cached, kind::RECLAIMABLE, "File-backed pages: external + purgeable; reclaimable on demand"),
        ("Free", m.free, kind::FREE, "Total − (app + wired + compressed + cached)"),
    ];
    let (kinds, parts) = breakdown(kinds.map(|(name, bytes, color, tip)| (name, bytes, color, tip.to_string())), total, fmt::bytes);
    kind_table(ui, "memory.kind", "Breakdown", Some("Of RAM"), "", &kinds, Some(&parts), x, y, w)
}

/// A breakdown's rows, each kind with its share of `total` and a dot in its colour, and under
/// them, the whole as one long tick meter: each tick in the colour of the kind it falls in, the
/// free space (the kind named "Free") left unlit.
fn breakdown(kinds: impl IntoIterator<Item = (&'static str, u64, Color, String)>, total: f64, amount: fn(u64) -> String) -> (Vec<Kind>, Vec<(f64, Color)>) {
    let mut rows = Vec::new();
    let mut parts = Vec::new();
    for (name, bytes, color, tip) in kinds {
        let free = name == "Free";
        if !free {
            parts.push((bytes as f64 / total, color));
        }
        rows.push(Kind { dot: (!free).then_some(color), ..Kind::share(name, amount(bytes), tip, color, bytes as f64, total) });
    }
    (rows, parts)
}

/// The value of a series at a moment: the reading nearest it.
fn value_at(points: &[TimedValue], date: f64) -> f64 {
    points.iter().min_by(|a, b| (a.date - date).abs().total_cmp(&(b.date - date).abs())).map_or(0.0, |p| p.value)
}

/// Two series added reading by reading, each of the first's readings matched with the second's
/// nearest.
fn sum_series(a: &[TimedValue], b: &[TimedValue]) -> Vec<TimedValue> {
    a.iter()
        .enumerate()
        .map(|(i, p)| {
            let other = b.get(i).filter(|q| q.date == p.date).map_or_else(|| value_at(b, p.date), |q| q.value);
            TimedValue { date: p.date, value: p.value + other }
        })
        .collect()
}

/// The disk page: how much is moving to and from the disks now and over the range, then the
/// volumes beside the apps doing the reading and writing.
pub fn disk(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Disk);
    let d = &st.snapshot.disk;
    let reads = st.series_steps(MetricKey::DiskRead, range, 360);
    let writes = st.series_steps(MetricKey::DiskWrite, range, 360);
    let peak = sum_series(&st.series(MetricKey::DiskRead, range, usize::MAX), &st.series(MetricKey::DiskWrite, range, usize::MAX)).iter().map(|p| p.value).reduce(f64::max);
    // Everything moving in the first series colour, with the reading drawn over it in the
    // second: the band of the first left showing above is the writing.
    let total = sum_series(&reads, &writes);
    let mut chart = TimeChart::new("disk.chart", vec![Series::new("Write", series::ONE, total), Series::new("Read", series::TWO, reads)], range.seconds(), st.snapshot.date);
    chart.layered = true;
    chart.scale = Scale::Auto { floor: 256.0 * 1024.0, cap: f64::INFINITY };
    chart.binary = true;
    chart.format = &fmt::rate;
    chart.quiet_text = "No disk I/O";
    let since = fmt::when(st.started, st.snapshot.date);
    let stats = [
        Stat::new("Peak", peak.map_or("—".into(), fmt::rate), format!("Highest read + write sample, {}", st.span_label(range))),
        Stat::new("Read", fmt::bytes(d.total_read), format!("Bytes read, all IOBlockStorageDriver disks, since {since}")),
        Stat::new("Written", fmt::bytes(d.total_written), format!("Bytes written, all IOBlockStorageDriver disks, since {since}")),
    ];
    let busy = |r: f64, w: f64| if text::flow_idle(r, w) { role::QUIET } else { role::LIVE };
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => {
            let r = v.get(1).copied().unwrap_or(0.0);
            let w = (v[0] - r).max(0.0);
            (flow_total(r, w), busy(r, w), format!("{} · read {}, write {}", time_label(date, range.seconds()), fmt::rate(r), fmt::rate(w)))
        }
        None => {
            let (r, w) = flow_parts(d.read_rate, d.write_rate);
            (flow_total(d.read_rate, d.write_rate), busy(d.read_rate, d.write_rate), format!("Read {r} · write {w}"))
        }
    };
    let (lead_h, moment) = lead(ui, st, Page::Disk, chart, &stats, read, x, y, w);
    lead_h + beside_top_apps(app, ui, AppMetric::Disk, "Disk", metrics::MIN_COLUMN, range, moment, x, y + lead_h, w, |ui, x, y, w| storage(ui, d, x, y, w))
}

/// Below the disk page's line: where the startup disk's space has gone, as the memory page
/// breaks down memory, then any other volumes mounted. The drive itself is on the Specs page.
fn storage(ui: &mut Ui, d: &velm_core::models::DiskSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    let Some(boot) = d.boot() else {
        return kind_table(ui, "disk.kind", "Storage", None, "No browsable volumes mounted", &[], None, x, y, w);
    };
    cy += storage_breakdown(ui, boot, d.startup.as_ref(), x, cy, w);

    let others: Vec<_> = d.volumes.iter().filter(|v| !std::ptr::eq(*v, boot)).collect();
    if !others.is_empty() {
        cy += metrics::SECTION_GAP;
        cy += other_volumes(ui, &others, x, cy, w);
    }
    cy - y
}

/// The startup disk's space by kind, each a row with its share of the disk, then the whole as
/// one long tick meter. Without the APFS layout (an older macOS, another file system) the used
/// space is one kind.
fn storage_breakdown(ui: &mut Ui, v: &velm_core::models::VolumeInfo, layout: Option<&velm_core::models::StartupLayout>, x: f64, y: f64, w: f64) -> f64 {
    let total = v.total.max(1) as f64;
    let purgeable = v.purgeable();
    // Free outright; purgeable space is shown on its own.
    let free = v.available - purgeable;
    let mut kinds: Vec<(&'static str, u64, Color, String)> = match layout {
        Some(l) => {
            let support = l.support(v.total, free);
            vec![
                ("Apps & data", l.data.saturating_sub(purgeable), kind::FIRST, format!("The Data volume, {} (ATTR_VOL_SPACEUSED), less what macOS can purge", fmt::storage(l.data))),
                (
                    "macOS",
                    l.system + support,
                    kind::SECOND,
                    format!("The sealed system volume, {}, and Preboot, Recovery, Update and snapshots, {}", fmt::storage(l.system), fmt::storage(support)),
                ),
                ("Swap", l.swap, kind::THIRD, "The VM volume: swap files and the sleep image".to_string()),
            ]
        }
        None => vec![("Used", v.total.saturating_sub(v.available), kind::FIRST, "Total − available for important use".to_string())],
    };
    if purgeable > 0 {
        kinds.push(("Purgeable", purgeable, kind::RECLAIMABLE, "Caches, iCloud copies and old updates macOS removes as space is needed; Finder counts it as available".to_string()));
    }
    kinds.push(("Free", free, kind::FREE, format!("kCFURLVolumeAvailableCapacityKey · {} available for important use, with purgeable", fmt::storage(v.available))));

    let (kinds, parts) = breakdown(kinds, total, fmt::storage);
    kind_table(ui, "disk.kind", &v.name, Some("Of disk"), "", &kinds, Some(&parts), x, y, w)
}

/// Volumes besides the startup disk, as the memory page lists its kinds: each a dot and name,
/// its free space, and how full it is as a tick meter that turns amber, then red, as it fills.
fn other_volumes(ui: &mut Ui, volumes: &[&velm_core::models::VolumeInfo], x: f64, y: f64, w: f64) -> f64 {
    let kinds: Vec<Kind> = volumes.iter().map(|v| {
        let used = v.used_fraction();
        let color = load_state(used);
        let f = Figure { text: percent_text(used * 100.0), fraction: used, active: true, color: load_meter(used) };
        let mut traits = vec![if v.internal { "Internal" } else { "External" }];
        if v.ejectable {
            traits.push("ejectable");
        }
        if v.read_only {
            traits.push("read-only");
        }
        let tip = format!("{} used of {} · {} free · {} · {}", fmt::storage(v.used()), fmt::storage(v.total), fmt::storage(v.available), v.file_system, traits.join(", "));
        Kind::new(&v.name, format!("{} free", fmt::storage(v.available)), tip, Some(color), f)
    }).collect();
    kind_table(ui, "disk.volume", "Other volumes", Some("Used"), "", &kinds, None, x, y, w)
}

fn connection_facts(n: &NetworkSnapshot) -> Vec<(String, String)> {
    let interface = match (&n.primary_kind, &n.primary_interface) {
        (Some(k), Some(i)) => format!("{k} ({i})"),
        (None, Some(i)) => i.clone(),
        _ => "—".into(),
    };
    let mut facts = vec![("Interface".to_string(), interface)];
    if let Some(ip) = n.primary().and_then(|p| p.ipv4.clone()) {
        facts.push(("IP address".into(), ip));
    }
    if let Some(r) = &n.router {
        facts.push(("Router".into(), r.clone()));
    }
    // Addresses a person would recognise first.
    let mut dns = n.dns.clone();
    dns.sort_by_key(|d| d.contains(':'));
    if !dns.is_empty() {
        facts.push(("DNS".into(), dns.iter().take(2).cloned().collect::<Vec<_>>().join(", ")));
    }
    if n.vpn_active {
        facts.push(("VPN".into(), "Active".into()));
    }
    facts
}

/// The network page: how much is moving in and out now and over the range, then the
/// connection beside the apps doing the talking.
pub fn network(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Network);
    let n = &st.snapshot.network;
    let offline = n.primary_interface.is_none();
    let downs = st.series_steps(MetricKey::NetDown, range, 360);
    let ups = st.series_steps(MetricKey::NetUp, range, 360);
    let peak = sum_series(&st.series(MetricKey::NetDown, range, usize::MAX), &st.series(MetricKey::NetUp, range, usize::MAX)).iter().map(|p| p.value).reduce(f64::max);
    // Everything moving in the first series colour, with the downloading drawn over it in the
    // second: the band of the first left showing above is the uploading.
    let total = sum_series(&downs, &ups);
    let mut chart = TimeChart::new("network.chart", vec![Series::new("Upload", series::ONE, total), Series::new("Download", series::TWO, downs)], range.seconds(), st.snapshot.date);
    chart.layered = true;
    chart.scale = Scale::Auto { floor: 16.0 * 1024.0, cap: f64::INFINITY };
    chart.binary = true;
    chart.format = &fmt::net_rate;
    chart.empty_text = if offline { "No primary network interface" } else { "No samples yet" };
    chart.quiet_text = "No traffic";
    let since = fmt::when(st.started, st.snapshot.date);
    let stats = [
        Stat::new("Peak", peak.map_or("—".into(), fmt::net_rate), format!("Highest down + up sample, {}", st.span_label(range))),
        Stat::new("Received", fmt::bytes(n.session_in), format!("Bytes received on all interfaces since {since}")),
        Stat::new("Sent", fmt::bytes(n.session_out), format!("Bytes sent on all interfaces since {since}")),
    ];
    let busy = |d: f64, u: f64| if text::flow_idle(d, u) { role::QUIET } else { role::LIVE };
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => {
            let d = v.get(1).copied().unwrap_or(0.0);
            let u = (v[0] - d).max(0.0);
            (text::net_flow_total(d, u), busy(d, u), format!("{} · down {}, up {}", time_label(date, range.seconds()), fmt::net_rate(d), fmt::net_rate(u)))
        }
        None if offline => ("Offline".into(), role::WARNING, "No PrimaryInterface in State:/Network/Global/IPv4".into()),
        None => {
            let (d, u) = text::net_flow_parts(n.down_rate, n.up_rate);
            let via = n.primary_kind.as_deref().map(|k| format!(" · {k}")).unwrap_or_default();
            (text::net_flow_total(n.down_rate, n.up_rate), busy(n.down_rate, n.up_rate), format!("Down {d} · up {u}{via}"))
        }
    };
    let (lead_h, moment) = lead(ui, st, Page::Network, chart, &stats, read, x, y, w);
    let facts = if offline { vec![("Primary interface".to_string(), "None".to_string())] } else { connection_facts(n) };
    lead_h + beside_top_apps(app, ui, AppMetric::Network, "Traffic", metrics::MIN_COLUMN, range, moment, x, y + lead_h, w, |ui, x, y, w| fact_rows(ui, "Connection", &facts, x, y, w))
}



/// A temperature's zones from the bottom up, in °C, starting in `normal`: a warning as the chip
/// warms, an error as it nears the point where macOS starts holding it back.
fn heat_zones_from(normal: Color) -> Vec<(f64, Color)> {
    vec![(f64::NEG_INFINITY, normal), (70.0, role::WARNING), (95.0, role::ERROR)]
}

/// A temperature's line: data gray while the chip is comfortable.
pub fn heat_zones() -> Vec<(f64, Color)> {
    heat_zones_from(role::LINE)
}

/// A temperature's tick meter: neutral while comfortable.
fn heat_meter(celsius: f64) -> Color {
    zone_color(&heat_zones_from(role::METER), celsius)
}

/// A temperature's colour.
pub fn heat_color(celsius: f64) -> Color {
    zone_color(&heat_zones(), celsius)
}

/// The sensors page's dot: the hotter of what the sensors read and what macOS says of it, so a
/// Mac being held back never shows calm, and the dot always matches a colour of the line.
pub fn sensors_dot(celsius: f64, thermal: ThermalLevel) -> Color {
    let zones = heat_zones_from(role::QUIET);
    let by_heat = if celsius.is_nan() { 0 } else { zone_of(&zones, celsius) };
    let by_state = match thermal {
        ThermalLevel::Nominal => 0,
        ThermalLevel::Fair => 1,
        ThermalLevel::Serious => 2,
        ThermalLevel::Critical => 3,
    };
    zones[by_heat.max(by_state).min(zones.len() - 1)].1
}

/// How far along a temperature is, from room temperature to as hot as a Mac's chip runs.
fn heat_fraction(celsius: f64) -> f64 {
    ((celsius - 20.0) / (105.0 - 20.0)).clamp(0.0, 1.0)
}

/// The sensors, gathered into what a person would recognise, each group's readings in order.
fn sensor_groups(s: &SensorSnapshot) -> Vec<(&'static str, Vec<f64>)> {
    SensorGroup::ALL
        .into_iter()
        .map(|g| (g.label(), s.temperatures.iter().filter(|t| t.group == g).map(|t| t.celsius).collect::<Vec<_>>()))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// The sensors page, laid out as the other hardware pages are: the hottest reading as one big
/// figure over its line, then the temperatures beside the fans.
pub fn sensors(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Sensors);
    let s = &st.snapshot.sensors;
    let f = st.settings.fahrenheit;
    let t = |c: f64| fmt::temperature(c, f);
    let thermal = s.thermal;
    let state = format!("thermal state {}", thermal.label().to_lowercase());
    let hottest = s.hottest().map(|r| r.celsius);
    let now = hottest.unwrap_or(f64::NAN);

    let points = st.series_steps(MetricKey::Temperature, range, 360);
    let all = st.series(MetricKey::Temperature, range, usize::MAX);
    let axis = temperature_bounds(f, all.iter().map(|p| p.value).chain(hottest).reduce(f64::max));
    let mut chart = TimeChart::new("sensors.chart", vec![Series::new("Hottest", heat_color(now), points)], range.seconds(), st.snapshot.date);
    chart.zones = heat_zones();
    chart.scale = Scale::Fixed(axis.1);
    chart.baseline = axis.0;
    chart.format = &t;
    chart.empty_text = "No temperature sensors read";

    let stats = [
        Stat::peak(st, MetricKey::Temperature, range, t),
        Stat { tip: Some(format!("Time-weighted average of the hottest sensor, {}", st.span_label(range))), ..Stat::average(st, MetricKey::Temperature, range, t) },
    ];
    let dot = sensors_dot(now, thermal);
    let count = s.chip_count();
    let of = if s.temperatures.iter().any(|t| t.group.is_chip()) { "chip sensors" } else { "sensors" };
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (t(v[0]), zone_color(&heat_zones_from(role::QUIET), v[0]), time_label(date, range.seconds())),
        None if hottest.is_none() => (thermal.label().into(), dot, "No temperature sensors read · thermal state from ProcessInfo".into()),
        None => (t(now), dot, format!("Hottest of {} {of}{} · {state}", fmt::count(count as i64), s.hottest().map_or(String::new(), |h| format!(", on the {}", h.group.label())))),
    };
    let (lead_h, _) = lead(ui, st, Page::Sensors, chart, &stats, read, x, y, w);
    // On the left the temperatures, then the lid and the light; on the right the fans, then
    // the USB-C ports: each on the rows' grid, so the two columns' rows run level.
    let facts = surroundings(s);
    let temperatures = |ui: &mut Ui, x, y, w| temperature_table(ui, s, f, x, y, w);
    let surroundings = |ui: &mut Ui, x, y, w| if facts.is_empty() { 0.0 } else { fact_rows(ui, "Lid and light", &facts, x, y, w) };
    let fans = |ui: &mut Ui, x, y, w| fan_table(ui, s, x, y, w);
    let ports = |ui: &mut Ui, x, y, w| if s.ports.is_empty() { 0.0 } else { port_table(ui, s, x, y, w) };
    lead_h + beside(ui, x, y + lead_h, w, metrics::MIN_COLUMN, |ui, x, y, w| table_stack(ui, x, y, w, &[&temperatures, &surroundings]), |ui, x, y, w| table_stack(ui, x, y, w, &[&fans, &ports]))
}

/// What a port's power-delivery controller calls its partner, as a person would write it:
/// "pd charger" is a PD charger.
fn partner_name(raw: &str) -> String {
    match raw.strip_prefix("pd ") {
        Some(rest) => format!("PD {rest}"),
        None => raw.to_string(),
    }
}

/// Each USB-C port: what its power-delivery controller calls the partner, the bus voltage, and
/// the power on it, whichever way it flows.
fn port_table(ui: &mut Ui, s: &SensorSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let kinds: Vec<Kind> = s.ports.iter().map(|port| {
        let live = port.is_live();
        let watts = port.watts();
        let name = match (&port.partner, live) {
            (Some(p), true) => format!("Port {} · {}", port.id, partner_name(p)),
            _ => format!("Port {}", port.id),
        };
        let (amount, figure, tip) = if live {
            (
                format!("{:.2} V", port.volts),
                fmt::power(watts),
                {
                    let partner = port.partner.as_ref().map(|p| format!("{p} · ")).unwrap_or_default();
                    format!("Port {} (SMC D{}): {partner}{:.2} V × {:.3} A = {}", port.id, port.id, port.volts, port.amps, fmt::power(watts))
                },
            )
        } else {
            ("No power".to_string(), "—".to_string(), format!("Port {} (SMC D{}): no voltage on the bus", port.id, port.id))
        };
        // Against 100 W, the most a USB-C cable carries without the extended power range.
        let fig = Figure { text: figure, fraction: if live { (watts / 100.0).clamp(0.01, 1.0) } else { 0.0 }, active: live, color: role::METER };
        Kind::new(name, amount, tip, live.then_some(role::LIVE), fig)
    }).collect();
    kind_table(ui, "sensors.port", "USB-C ports", Some("Power"), "", &kinds, None, x, y, w)
}

/// The lid's angle and the light around the Mac, as facts.
fn surroundings(s: &SensorSnapshot) -> Vec<(String, String)> {
    let mut facts = Vec::new();
    if let Some(a) = s.lid_angle {
        facts.push(("Lid angle".to_string(), format!("{}°", a.round() as i64)));
    }
    if let Some(lux) = s.ambient_lux {
        let kelvin = s.light_kelvin.map_or_else(String::new, |k| format!(" · {} K", fmt::count(fmt::whole(k / 10.0) * 10)));
        let light = format!("{} lux{kelvin}", fmt::count(fmt::whole(lux)));
        facts.push(("Ambient light".to_string(), light));
    }
    facts
}

/// Each group of sensors as the memory page lists its kinds: how many sensors it has, then its
/// hottest reading as a tick meter and a figure, in the colour of its heat.
fn temperature_table(ui: &mut Ui, s: &SensorSnapshot, f: bool, x: f64, y: f64, w: f64) -> f64 {
    let t = |c: f64| fmt::temperature(c, f);
    let kinds: Vec<Kind> = sensor_groups(s).iter().map(|(name, readings)| {
        let high = readings.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let low = readings.iter().copied().fold(f64::INFINITY, f64::min);
        let avg = readings.iter().sum::<f64>() / readings.len() as f64;
        let color = zone_color(&heat_zones_from(role::QUIET), high);
        let fig = Figure { text: t(high), fraction: heat_fraction(high), active: true, color: heat_meter(high) };
        let (amount, tip) = if readings.len() == 1 {
            ("1 sensor".to_string(), format!("{name}: {}", t(high)))
        } else {
            (format!("{} sensors", readings.len()), format!("{name}, {} sensors · min {}, mean {}, max {}", readings.len(), t(low), t(avg), t(high)))
        };
        Kind::new(*name, amount, tip, Some(color), fig)
    }).collect();
    kind_table(ui, "sensors.group", "Temperatures", Some("Hottest"), "No temperature sensors read", &kinds, None, x, y, w)
}

/// The fans, each at its speed and what share of its top speed that is.
fn fan_table(ui: &mut Ui, s: &SensorSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let kinds: Vec<Kind> = s.fans.iter().map(|fan| {
        let on = fan.rpm >= 1.0;
        let fraction = if on && fan.max_rpm > 0.0 { (fan.rpm / fan.max_rpm).clamp(0.01, 1.0) } else { 0.0 };
        let color = load_state(fraction);
        let text = if fan.max_rpm > 0.0 { format!("{}%", ((fan.rpm / fan.max_rpm).clamp(0.0, 1.0) * 100.0).round() as i64) } else { "—".into() };
        let fig = Figure { text, fraction, active: on, color: load_meter(fraction) };
        let rpm = |v: f64| format!("{} rpm", fmt::count(fmt::whole(v)));
        let amount = if on { rpm(fan.rpm) } else { "Off".to_string() };
        let mut tip = if on { format!("Fan {}: {}", fan.id, rpm(fan.rpm)) } else { format!("Fan {}: stopped", fan.id) };
        if let Some(target) = fan.target_rpm {
            tip += &format!(" · target {}", rpm(target));
        }
        if fan.max_rpm > 0.0 {
            tip += &format!(" · runs from {} to {}", fmt::count(fmt::whole(fan.min_rpm)), rpm(fan.max_rpm));
        } else {
            tip += " · max not reported";
        }
        if fan.manual {
            tip += " · under manual control";
        }
        // The SMC's own fan number (F0Ac, F1Ac), from 0.
        Kind::new(format!("Fan {}", fan.id), amount, tip, on.then_some(color), fig)
    }).collect();
    kind_table(ui, "sensors.fan", "Fans", Some("Of max rpm"), "No fans reported by the SMC", &kinds, None, x, y, w)
}

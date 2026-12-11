//! The battery: charge, health, power flowing in and out, and the time left.

use crate::cf::{self, Dict, DictExt, Value};
use crate::models::{Adapter, BatteryDetail, BatterySnapshot};
use crate::sys::{self, ioreg, Date, DISTANT_PAST};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Profiler {
    health: Option<i64>,
    condition: Option<String>,
    requested: Option<Date>,
}

pub struct BatterySampler {
    cached: BatterySnapshot,
    refreshed: Date,
    /// Whether the cached reading carries the Battery page's detail.
    cached_detail: bool,
    profiler: Arc<Mutex<Profiler>>,
}

impl Default for BatterySampler {
    fn default() -> Self {
        BatterySampler { cached: BatterySnapshot::default(), refreshed: DISTANT_PAST, cached_detail: false, profiler: Arc::default() }
    }
}

/// A number the registry reports as an unsigned 64-bit two's-complement value, read as signed.
fn signed(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Int(i) => Some(*i),
        Value::Float(f) => Some(*f as i64),
        Value::Str(_) | Value::Bool(_) | Value::Data(_) | Value::Date(_) | Value::Array(_) | Value::Dict(_) | Value::Uid(_) | Value::Other => None,
    }
}

impl BatterySampler {
    /// The battery, read again every 5 seconds: the gauge itself updates less often than that.
    /// With `detail` (the Battery page open) the pack and its cells are read too, at
    /// once when the page has just opened.
    /// Lets the next `sample` read the battery again, whatever it read a moment ago.
    pub fn stale(&mut self) {
        self.refreshed = f64::NEG_INFINITY;
    }

    pub fn sample(&mut self, now: Date, detail: bool) -> BatterySnapshot {
        if !crate::time::due(now, self.refreshed, 5.0) && detail == self.cached_detail {
            return self.cached.clone();
        }
        self.refreshed = now;
        self.cached_detail = detail;
        self.cached = self.read(now, detail);
        self.cached.clone()
    }

    fn read(&self, now: Date, detail: bool) -> BatterySnapshot {
        let service = ioreg::service("AppleSmartBattery");
        if service == 0 {
            return BatterySnapshot::default();
        }
        let props = ioreg::properties(service);
        ioreg::release(service);
        let mut s = from_properties(&props);
        if !s.present {
            return s;
        }
        if detail {
            let child = |class: &str| {
                let mut found = Vec::new();
                ioreg::for_each(class, |entry| found.push(ioreg::properties(entry)));
                found
            };
            let packs = child("AppleSmartBatteryPack");
            attach_detail(&mut s, read_detail(&props, packs.first(), &child("AppleSmartBatteryBank")));
        }
        merge_power_source_info(&mut s);
        self.merge_profiler(&mut s, now);
        s
    }

    /// `system_profiler` is the one unprivileged place that reports the battery's condition and
    /// the maximum capacity exactly as System Settings shows them.
    fn merge_profiler(&self, s: &mut BatterySnapshot, now: Date) {
        let should_request = {
            let mut p = crate::sys::lock(&self.profiler);
            if let Some(h) = p.health {
                s.health_percent = Some(h);
            }
            if let Some(c) = &p.condition {
                s.condition = Some(c.clone());
            }
            let should = p.requested.is_none_or(|r| crate::time::due(now, r, 3600.0));
            if should {
                p.requested = Some(now);
            }
            should
        };
        if !should_request {
            return;
        }
        let profiler = Arc::downgrade(&self.profiler);
        crate::sys::spawn("loop.battery-profiler", move || {
            let (health, condition) = run_profiler();
            if let Some(p) = profiler.upgrade() {
                let mut p = crate::sys::lock(&p);
                // A failed run keeps what an earlier one found.
                p.health = health.or(p.health);
                p.condition = condition.or(p.condition.take());
            }
        });
    }
}

/// The battery from `AppleSmartBattery`'s own properties: everything but the battery menu's
/// figures (`apply_power_source`), Apple's condition (`system_profiler`) and the page's detail.
/// Not present when the registry says no battery is installed.
pub fn from_properties(props: &Dict) -> BatterySnapshot {
    let mut s = BatterySnapshot::default();
    if !props.bool("BatteryInstalled").unwrap_or(!props.is_empty()) {
        return s;
    }
    s.present = true;
    let current = props.i64("CurrentCapacity").unwrap_or(0);
    let max_capacity = props.i64("MaxCapacity").unwrap_or(100);
    s.percent = if max_capacity > 0 { (current as f64 / max_capacity as f64 * 100.0).round() as i64 } else { current }.clamp(0, 100);
    s.is_charging = props.bool("IsCharging").unwrap_or(false);
    s.on_ac = props.bool("ExternalConnected").unwrap_or(false);
    s.fully_charged = props.bool("FullyCharged").unwrap_or(false);
    s.cycle_count = props.i64("CycleCount");
    s.design_cycles = props.i64("DesignCycleCount9C");
    s.voltage = props.i64("Voltage").unwrap_or(0) as f64 / 1000.0;
    s.amperage = signed(props.get("InstantAmperage")).or(signed(props.get("Amperage"))).unwrap_or(0) as f64 / 1000.0;

    // 65535 is the gauge's "no estimate yet".
    let minutes = if s.is_charging {
        props.i64("AvgTimeToFull")
    } else if !s.on_ac {
        props.i64("AvgTimeToEmpty")
    } else {
        None
    };
    s.minutes_remaining = minutes.filter(|&m| m > 0 && m < 6000);
    // Hundredths of a degree Celsius (2919 is 29.19 °C), not the smart battery's tenths of a kelvin.
    s.temperature = props.f64("Temperature").filter(|&c| c > 0.0).map(|c| c / 100.0);
    s.health_percent = health(props);

    if let Some(t) = props.dict("PowerTelemetryData") {
        let power_in = signed(t.get("SystemPowerIn")).unwrap_or(0) as f64 / 1000.0;
        let load = signed(t.get("SystemLoad")).unwrap_or(0) as f64 / 1000.0;
        // What the Mac itself uses. Power coming in from the adapter also covers whatever
        // is going into the battery, which is not the Mac's draw and is reported separately.
        if load > 0.0 {
            s.system_power = Some(load);
        } else if s.on_ac && power_in > 0.0 {
            s.system_power = Some((power_in - s.battery_power().max(0.0)).max(0.0));
        }
    }
    if !s.on_ac && s.battery_power() < 0.0 {
        // On battery, what leaves the pack is what the Mac is using.
        s.system_power = Some(-s.battery_power());
    }
    s.adapter_watts = props.dict("AdapterDetails").and_then(|a| a.i64("Watts")).filter(|&w| w > 0);
    s
}

/// The page's detail on the reading: the pack's own temperature, to the hundredth, over the
/// SMC's, and no adapter once it is unplugged (the registry keeps the last one's details).
pub fn attach_detail(s: &mut BatterySnapshot, mut d: BatteryDetail) {
    if d.pack_temperature.is_some() {
        s.temperature = d.pack_temperature;
    }
    if !s.on_ac {
        d.adapter = None;
    }
    s.detail = Some(Box::new(d));
}

/// The battery menu's own figures from an `IOPowerSources` description, so the two never disagree:
/// the charge, the time left (none while macOS works it out, or on the adapter without
/// charging), and the battery's health word when `system_profiler` hasn't given one.
pub fn apply_power_source(s: &mut BatterySnapshot, d: &Dict) {
    if d.str("Type") != Some("InternalBattery") {
        return;
    }
    if let Some(h) = d.str("BatteryHealth") && s.condition.is_none() {
        s.condition = Some(h.to_string());
    }
    if let (Some(c), Some(m)) = (d.i64("Current Capacity"), d.i64("Max Capacity")) && m > 0 {
        s.percent = ((c as f64 / m as f64 * 100.0).round() as i64).clamp(0, 100);
    }
    let key = if s.is_charging { "Time to Full Charge" } else { "Time to Empty" };
    if let Some(m) = d.i64(key) {
        s.minutes_remaining = (m > 0).then_some(m);
    }
    if s.on_ac && !s.is_charging {
        s.minutes_remaining = None;
    }
}

/// Maximum capacity against design, read straight from the battery. Current macOS keeps the
/// capacities in a `BatteryData` dictionary; older releases put them at the top level.
///
/// The nominal capacity comes closest to the figure System Settings shows (the raw maximum is a
/// few points lower), but it moves from hour to hour while Apple's is smoothed, so the two can
/// differ by a point. Apple's own, from `system_profiler`, replaces it once known.
pub fn health(props: &Dict) -> Option<i64> {
    let empty = Dict::new();
    let data = props.dict("BatteryData").unwrap_or(&empty);
    let number = |key: &str| data.get(key).or(props.get(key)).and_then(Value::as_f64);
    let design = number("DesignCapacity").filter(|&d| d > 0.0)?;
    let positive = |key: &str| number(key).filter(|&c| c > 0.0);
    let capacity = positive("NominalChargeCapacity").or(positive("AppleRawMaxCapacity"))?;
    Some(((capacity / design * 100.0).round() as i64).min(100))
}

/// The Battery page's figures, from `AppleSmartBattery`'s own properties (`top`), its pack node
/// and each bank of cells. Milli-units become whole ones.
pub fn read_detail(top: &Dict, pack: Option<&Dict>, banks: &[Dict]) -> BatteryDetail {
    let empty = Dict::new();
    let data = top.dict("BatteryData").unwrap_or(&empty);
    let pack_data = pack.and_then(|p| p.dict("BatteryData")).unwrap_or(&empty);
    let mah = |key: &str| [data, top, pack_data].iter().filter_map(|d| d.i64(key)).find(|&n| n > 0);
    let milli = |d: &Dict, key: &str| d.i64(key).map(|n| n as f64 / 1000.0);
    let telemetry = top.dict("PowerTelemetryData").unwrap_or(&empty);
    let positive = |v: Option<f64>| v.filter(|&v| v > 0.0);

    let adapter = top
        .dict("AdapterDetails")
        .filter(|a| a.i64("Watts").is_some_and(|w| w > 0))
        .map(|a| Adapter { description: a.str("Description").filter(|d| !d.is_empty()).map(str::to_owned), watts: a.i64("Watts") });

    let mut banks: Vec<(i64, f64)> = banks
        .iter()
        .filter_map(|b| Some((b.i64("BankID").unwrap_or(0), milli(b.dict("BatteryData")?, "CellVoltage").filter(|&v| v > 0.0)?)))
        .collect();
    banks.sort_by_key(|b| b.0);
    let lifetime = pack_data.dict("LifetimeData").unwrap_or(&empty);

    BatteryDetail {
        remaining_mah: data.i64("AppleRawCurrentCapacity").or(pack_data.i64("AppleRawCurrentCapacity")).filter(|&n| n >= 0),
        full_mah: mah("AppleRawMaxCapacity").or(mah("FullChargeCapacity")),
        design_mah: mah("DesignCapacity"),
        pack_temperature: pack_data.f64("Temperature").filter(|&t| t > 0.0).map(|t| t / 100.0),
        input_watts: positive(milli(telemetry, "SystemPowerIn")),
        mac_watts: positive(milli(telemetry, "SystemLoad")),
        battery_watts: milli(telemetry, "BatteryPower"),
        input_volts: positive(milli(telemetry, "SystemVoltageIn")),
        adapter,
        thermally_limited: top.dict("ChargerData").and_then(|c| c.i64("TimeChargingThermallyLimited")),
        cell_volts: banks.into_iter().map(|b| b.1).collect(),
        coldest: lifetime.f64("MinimumTemperature"),
        hottest: lifetime.f64("MaximumTemperature"),
    }
}

fn merge_power_source_info(s: &mut BatterySnapshot) {
    unsafe {
        let Some(blob) = cf::Owned::new(sys::IOPSCopyPowerSourcesInfo()) else { return };
        let Some(list) = cf::Owned::new(sys::IOPSCopyPowerSourcesList(blob.0)) else { return };
        for i in 0..cf::CFArrayGetCount(list.0) {
            let source = cf::CFArrayGetValueAtIndex(list.0, i);
            if let Some(d) = Value::from_cf(sys::IOPSGetPowerSourceDescription(blob.0, source)).as_dict() {
                apply_power_source(s, d);
            }
        }
    }
}

fn run_profiler() -> (Option<i64>, Option<String>) {
    sys::run_tool("/usr/sbin/system_profiler", &["SPPowerDataType", "-json"], Duration::from_secs(15)).map_or((None, None), |data| parse_profiler(&data))
}

pub fn parse_profiler(data: &[u8]) -> (Option<i64>, Option<String>) {
    let Ok(root) = serde_json::from_slice::<serde_json::Value>(data) else { return (None, None) };
    let Some(items) = root.get("SPPowerDataType").and_then(|v| v.as_array()) else { return (None, None) };
    for item in items {
        let Some(h) = item.get("sppower_battery_health_info").and_then(|v| v.as_object()) else { continue };
        let percent = h
            .get("sppower_battery_health_maximum_capacity")
            .and_then(|v| v.as_str())
            .and_then(|t| t.trim_matches(|c| c == '%' || c == ' ').parse().ok());
        return (percent, h.get("sppower_battery_health").and_then(|v| v.as_str()).map(str::to_owned));
    }
    (None, None)
}

#[cfg(test)]
mod fallback_tests {
    use super::*;

    #[test]
    fn a_zero_capacity_falls_back_to_the_next_source() {
        let mut props = Dict::new();
        props.insert("DesignCapacity".into(), Value::Int(1000));
        props.insert("NominalChargeCapacity".into(), Value::Int(0));
        props.insert("AppleRawMaxCapacity".into(), Value::Int(900));
        assert_eq!(health(&props), Some(90));
        let mut data = Dict::new();
        data.insert("DesignCapacity".into(), Value::Int(5000));
        let mut pack = Dict::new();
        pack.insert("BatteryData".into(), Value::Dict(data));
        let mut top = Dict::new();
        top.insert("DesignCapacity".into(), Value::Int(0));
        assert_eq!(read_detail(&top, Some(&pack), &[]).design_mah, Some(5000));
    }
}

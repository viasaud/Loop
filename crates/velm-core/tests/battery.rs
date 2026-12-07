//! The Battery page's figures held to macOS's own tools on this Mac: every value Velm reads from
//! the gauge and charger against `ioreg`'s printout of the same registry entries, read and
//! converted by code that shares nothing with Velm's, and the figures Apple shows against
//! `system_profiler`. On a Mac without a battery there is nothing to compare, and they pass.

use velm_core::battery::{self, BatterySampler};
use velm_core::models::{BatteryDetail, BatterySnapshot};
use velm_core::sys;
use std::sync::Mutex;

/// A reading with the Battery page's detail, never a cached one. One sampler serves every test,
/// its clock moved on past the 5-second cache each time, so `system_profiler`, which a new
/// sampler starts in the background, runs once.
fn velm() -> BatterySnapshot {
    static SAMPLER: Mutex<Option<(BatterySampler, f64)>> = Mutex::new(None);
    let mut guard = SAMPLER.lock().unwrap_or_else(|e| e.into_inner());
    let (sampler, ahead) = guard.get_or_insert_with(|| (BatterySampler::default(), 0.0));
    let reading = sampler.sample(sys::now() + *ahead, true);
    *ahead += 10.0;
    reading
}

/// `ioreg`'s text for the smart battery and every node under it.
fn ioreg() -> String {
    sys::run_text("/usr/sbin/ioreg", &["-r", "-n", "AppleSmartBattery", "-l", "-w0"]).expect("ioreg runs")
}

/// The `{...}` that follows `"key" = ` or `"key"=` in `text`, braces balanced: one dictionary
/// of the printout. The registry's data and strings hold no braces.
fn section<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let at = [format!("\"{key}\" = {{"), format!("\"{key}\"={{")].iter().filter_map(|p| text.find(p.as_str()).map(|i| i + p.len() - 1)).min()?;
    let mut depth = 0;
    for (i, c) in text[at..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[at..=at + i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Every number printed for `key` in `text`, in order. The registry prints a negative number as
/// its unsigned 64-bit two's complement, which this turns back into a negative one.
fn numbers(text: &str, key: &str) -> Vec<i64> {
    let mut out = Vec::new();
    for pattern in [format!("\"{key}\" = "), format!("\"{key}\"=")] {
        let mut rest = text;
        while let Some(i) = rest.find(pattern.as_str()) {
            let after = &rest[i + pattern.len()..];
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n) = digits.parse::<u64>() {
                out.push((i + (text.len() - rest.len()), n as i64));
            }
            rest = &after[digits.len()..];
        }
    }
    out.sort();
    out.into_iter().map(|(_, n)| n).collect()
}

/// The first number printed for `key`.
fn number(text: &str, key: &str) -> Option<i64> {
    numbers(text, key).first().copied()
}

/// A Yes or No printed for `key` at the top level.
fn flag(text: &str, key: &str) -> Option<bool> {
    let at = text.find(&format!("\"{key}\" = "))? + key.len() + 5;
    Some(text[at..].starts_with("Yes"))
}

/// The top-level `BatteryData` as a dictionary, from `ioreg`'s numbers, for `battery::health`.
fn data_dict(text: &str) -> velm_core::cf::Dict {
    let data = section(text, "BatteryData").unwrap();
    let inner: velm_core::cf::Dict = ["NominalChargeCapacity", "AppleRawMaxCapacity", "DesignCapacity"]
        .iter()
        .filter_map(|k| Some((k.to_string(), velm_core::cf::Value::Int(number(data, k)?))))
        .collect();
    [("BatteryData".to_string(), velm_core::cf::Value::Dict(inner))].into_iter().collect()
}

/// Milli-units as whole ones, as Velm shows them.
fn milli(n: Option<i64>) -> Option<f64> {
    n.map(|n| n as f64 / 1000.0)
}

/// Velm's reading and `ioreg`'s from the same update of the gauge: Velm reads before and after
/// `ioreg`, and the two readings must match, so nothing moved in between.
fn steady() -> Option<(BatterySnapshot, String)> {
    for _ in 0..6 {
        let a = velm();
        let text = ioreg();
        let b = velm();
        let same = |x: &BatterySnapshot, y: &BatterySnapshot| x.detail == y.detail && x.voltage == y.voltage && x.amperage == y.amperage;
        if a.detail.is_some() && same(&a, &b) {
            return Some((a, text));
        }
        std::thread::sleep(std::time::Duration::from_millis(700));
    }
    None
}

#[test]
fn every_gauge_and_charger_figure_agrees_with_ioreg() {
    if !velm().present {
        return;
    }
    let (s, text) = steady().expect("the gauge held still for one reading in six");
    let d: &BatteryDetail = s.detail.as_deref().unwrap();
    let mut wrong: Vec<String> = Vec::new();
    let mut check = |name: &str, velm: String, ioreg: String| {
        if velm != ioreg {
            wrong.push(format!("{name}: Velm {velm}, ioreg {ioreg}"));
        }
    };

    // AppleSmartBattery itself: its capacities, and the battery's voltage and current.
    let data = section(&text, "BatteryData").expect("BatteryData");
    check("AppleRawCurrentCapacity", format!("{:?}", d.remaining_mah), format!("{:?}", number(data, "AppleRawCurrentCapacity")));
    check("AppleRawMaxCapacity", format!("{:?}", d.full_mah), format!("{:?}", number(data, "AppleRawMaxCapacity")));
    check("DesignCapacity", format!("{:?}", d.design_mah), format!("{:?}", number(data, "DesignCapacity")));
    check("Voltage", format!("{:?}", Some(s.voltage)), format!("{:?}", milli(number(&text, "Voltage"))));
    check("InstantAmperage", format!("{:?}", Some(s.amperage)), format!("{:?}", milli(number(&text, "InstantAmperage"))));
    check("CycleCount", format!("{:?}", s.cycle_count), format!("{:?}", number(&text, "CycleCount")));
    check("DesignCycleCount9C", format!("{:?}", s.design_cycles), format!("{:?}", number(&text, "DesignCycleCount9C")));
    for (key, velm) in [("IsCharging", s.is_charging), ("ExternalConnected", s.on_ac), ("FullyCharged", s.fully_charged)] {
        check(key, format!("{velm}"), format!("{}", flag(&text, key).expect(key)));
    }
    check("AdapterDetails Watts", format!("{:?}", s.adapter_watts), format!("{:?}", section(&text, "AdapterDetails").and_then(|a| number(a, "Watts")).filter(|&w| w > 0)));
    // The Mac's draw is the gauge's SystemLoad whenever it gives one on the adapter; on battery,
    // what leaves the pack.
    let load = section(&text, "PowerTelemetryData").and_then(|t| milli(number(t, "SystemLoad"))).filter(|&w| w > 0.0);
    if s.on_ac && load.is_some() {
        check("SystemLoad as the Mac's draw", format!("{:?}", s.system_power), format!("{load:?}"));
    } else if !s.on_ac && s.amperage < 0.0 {
        check("the pack's output as the Mac's draw", format!("{:?}", s.system_power), format!("{:?}", Some(-s.voltage * s.amperage)));
    }
    // The health figure before Apple's own replaces it: nominal over design, rounded.
    let (nominal, design) = (number(data, "NominalChargeCapacity"), number(data, "DesignCapacity"));
    if let (Some(n), Some(dc)) = (nominal, design) {
        check("NominalChargeCapacity / DesignCapacity", format!("{:?}", battery::health(&data_dict(&text))), format!("{:?}", Some(((n as f64 / dc as f64 * 100.0).round() as i64).min(100))));
    }

    // The power flowing, from the gauge's telemetry.
    if let Some(t) = section(&text, "PowerTelemetryData") {
        for (key, velm) in [("SystemPowerIn", d.input_watts), ("SystemVoltageIn", d.input_volts), ("SystemLoad", d.mac_watts), ("BatteryPower", d.battery_watts)] {
            // Zero means "not flowing", which Velm keeps as None for all but the battery's share.
            let ioreg = milli(number(t, key)).filter(|&w| w > 0.0 || key == "BatteryPower");
            check(key, format!("{velm:?}"), format!("{ioreg:?}"));
        }
    }

    // The adapter, only while one is connected.
    if s.on_ac && let Some(a) = section(&text, "AdapterDetails") {
        let va = d.adapter.as_ref().expect("an adapter is connected");
        check("Watts", format!("{:?}", va.watts), format!("{:?}", number(a, "Watts")));
        let name = a.split("\"Description\"=\"").nth(1).and_then(|r| r.split('"').next()).filter(|n| !n.is_empty());
        check("Description", format!("{:?}", va.description.as_deref()), format!("{name:?}"));
    }
    let charger = section(&text, "ChargerData").expect("ChargerData");
    check("TimeChargingThermallyLimited", format!("{:?}", d.thermally_limited), format!("{:?}", number(charger, "TimeChargingThermallyLimited")));

    // The pack node: its temperature and the extremes it has kept since it was made.
    let pack_at = text.find("AppleSmartBatteryPack").expect("a pack node");
    let pack = section(&text[pack_at..], "BatteryData").expect("the pack's BatteryData");
    check("Temperature", format!("{:?}", d.pack_temperature), format!("{:?}", number(pack, "Temperature").map(|t| t as f64 / 100.0)));
    if let Some(life) = section(pack, "LifetimeData") {
        check("MinimumTemperature", format!("{:?}", d.coldest), format!("{:?}", number(life, "MinimumTemperature").map(|t| t as f64)));
        check("MaximumTemperature", format!("{:?}", d.hottest), format!("{:?}", number(life, "MaximumTemperature").map(|t| t as f64)));
    }

    // Each bank of cells, in the order the registry lists them.
    let volts: Vec<f64> = numbers(&text[pack_at..], "CellVoltage").into_iter().map(|v| v as f64 / 1000.0).collect();
    check("CellVoltage", format!("{:?}", d.cell_volts), format!("{volts:?}"));

    assert!(wrong.is_empty(), "Velm and ioreg disagree:\n{}", wrong.join("\n"));
}

#[test]
fn the_figures_shown_as_one_whole_add_up() {
    let s = velm();
    let Some(d) = s.detail.as_deref() else { return };
    // The telemetry's parts add up to what comes in, to the milliwatt, in one reading.
    if let (Some(input), Some(mac), Some(battery)) = (d.input_watts, d.mac_watts, d.battery_watts) {
        assert!((mac + battery - input).abs() < 0.0015, "{mac} W to the Mac + {battery} W to the battery ≠ {input} W in");
    }
    // The cells in series make the pack's voltage, within what moves between their readings.
    if !d.cell_volts.is_empty() {
        let sum: f64 = d.cell_volts.iter().sum();
        assert!((sum - s.voltage).abs() < 0.1, "cells add to {sum} V, the pack reads {} V", s.voltage);
    }
    // Capacities in the order they must stand.
    if let (Some(left), Some(full), Some(design)) = (d.remaining_mah, d.full_mah, d.design_mah) {
        assert!(left <= full, "{left} mAh left of a {full} mAh full charge");
        assert!(full as f64 <= design as f64 * 1.1, "a full charge of {full} mAh against a design of {design}");
    }
    if let (Some(lo), Some(hi)) = (d.coldest, d.hottest) {
        assert!(lo <= hi, "coldest {lo} °C above hottest {hi} °C");
        if let Some(now) = d.pack_temperature {
            assert!(lo - 0.5 <= now && now <= hi + 1.0, "{now} °C now, outside the {lo}..{hi} °C the pack has kept");
        }
    }
}

#[test]
fn the_figures_apple_shows_agree_with_system_profiler() {
    let s = velm();
    let Some(d) = s.detail.as_deref() else { return };
    let data = sys::run_tool("/usr/sbin/system_profiler", &["SPPowerDataType", "-json"], std::time::Duration::from_secs(20)).expect("system_profiler runs");
    let root: serde_json::Value = serde_json::from_slice(&data).unwrap();
    let items = root["SPPowerDataType"].as_array().unwrap();
    let battery = items.iter().find(|i| i["_name"] == "spbattery_information").expect("battery information");
    let after = velm();

    let health = &battery["sppower_battery_health_info"];
    assert_eq!(s.cycle_count, health["sppower_battery_cycle_count"].as_i64(), "cycle count");
    // The charge moves while charging: Apple's figure lies between Velm's before and after.
    if let Some(apple) = battery["sppower_battery_charge_info"]["sppower_battery_state_of_charge"].as_i64() {
        let (lo, hi) = (s.percent.min(after.percent), s.percent.max(after.percent));
        assert!((lo - 1..=hi + 1).contains(&apple), "Apple's charge {apple}%, Velm's {lo}..{hi}%");
    }
    if let Some(charger) = items.iter().find(|i| i["_name"] == "sppower_ac_charger_information")
        && charger["sppower_battery_charger_connected"] == "TRUE"
        && s.on_ac
        && after.on_ac
    {
        let watts = charger["sppower_ac_charger_watts"].as_str().and_then(|w| w.parse::<i64>().ok());
        assert_eq!(d.adapter.as_ref().and_then(|a| a.watts), watts, "adapter watts");
        if s.is_charging == after.is_charging {
            assert_eq!(charger["sppower_battery_is_charging"] == "TRUE", s.is_charging, "charging");
        }
    }
}

/// `pmset -g batt`'s line for the internal battery: the charge, whether it is on the adapter,
/// the state word and the time left in minutes (None for "(no estimate)" or 0:00).
fn pmset() -> Option<(i64, bool, String, Option<i64>)> {
    let text = sys::run_text("/usr/bin/pmset", &["-g", "batt"])?;
    let on_ac = text.contains("'AC Power'");
    let line = text.lines().find(|l| l.contains("InternalBattery"))?;
    let fields: Vec<&str> = line.split('\t').nth(1)?.split(';').map(str::trim).collect();
    let percent = fields.first()?.trim_end_matches('%').parse().ok()?;
    let state = fields.get(1)?.to_string();
    let minutes = fields.iter().find_map(|f| {
        let (time, _) = f.split_once(" remaining")?;
        let (h, m) = time.trim().split_once(':')?;
        Some(h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?)
    });
    Some((percent, on_ac, state, minutes.filter(|&m| m > 0)))
}

#[test]
fn the_charge_state_and_time_left_agree_with_pmset() {
    if !velm().present {
        return;
    }
    // The charge and the estimate move: Velm reads before and after, and only a pair that agree
    // is held to `pmset`.
    for _ in 0..6 {
        let a = velm();
        let Some((percent, on_ac, state, minutes)) = pmset() else { panic!("pmset -g batt has a line for the internal battery") };
        let b = velm();
        if (a.percent, a.on_ac, a.is_charging, a.minutes_remaining) != (b.percent, b.on_ac, b.is_charging, b.minutes_remaining) {
            std::thread::sleep(std::time::Duration::from_millis(700));
            continue;
        }
        assert_eq!(a.percent, percent, "the charge");
        assert_eq!(a.on_ac, on_ac, "the power source");
        let charging = state == "charging" || state == "finishing charge";
        assert_eq!(a.is_charging, charging, "charging, where pmset says {state:?}");
        assert_eq!(a.minutes_remaining, minutes, "the time left, where pmset says {state:?}");
        return;
    }
    panic!("the battery held still for one reading in six");
}

#[test]
fn readings_are_kept_five_seconds_and_the_detail_comes_at_once() {
    let mut sampler = BatterySampler::default();
    let t = sys::now();
    let first = sampler.sample(t, false);
    if !first.present {
        assert_eq!(first, BatterySnapshot::default());
        return;
    }
    assert!(first.detail.is_none(), "no detail unless asked");
    // Within five seconds, the same reading.
    assert_eq!(sampler.sample(t + 4.9, false), first);
    // The page opening asks for the detail: read at once, not after the five seconds.
    let opened = sampler.sample(t + 1.0, true);
    assert!(opened.detail.is_some(), "the detail is read as soon as it is asked for");
    assert_eq!(sampler.sample(t + 5.9, true), opened, "and then kept five seconds like the rest");
    // Closing the page drops it at once too.
    assert!(sampler.sample(t + 2.0, false).detail.is_none());
    // Asked again for the detail, it is read again.
    let later = sampler.sample(t + 7.5, true);
    assert!(later.detail.is_some());
}

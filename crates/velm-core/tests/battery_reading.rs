//! How Velm turns the battery's registry properties and the battery menu's figures into its
//! reading, every branch, from dictionaries shaped as macOS hands them over. The live checks
//! against macOS's own tools are in `battery.rs`.

use velm_core::battery::{self, apply_power_source, attach_detail, from_properties, read_detail};
use velm_core::cf::{Dict, Value};
use velm_core::models::{Adapter, BatteryDetail, BatterySnapshot};

fn dict(pairs: &[(&str, Value)]) -> Dict {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

fn int(n: i64) -> Value {
    Value::Int(n)
}

fn yes(b: bool) -> Value {
    Value::Bool(b)
}

/// The battery's top-level properties with `extra` laid over a charging `MacBook` Pro's.
fn props(extra: &[(&str, Value)]) -> Dict {
    let mut d = dict(&[
        ("BatteryInstalled", yes(true)),
        ("CurrentCapacity", int(33)),
        ("MaxCapacity", int(100)),
        ("IsCharging", yes(true)),
        ("ExternalConnected", yes(true)),
        ("FullyCharged", yes(false)),
        ("CycleCount", int(58)),
        ("DesignCycleCount9C", int(1000)),
        ("Voltage", int(11721)),
        ("InstantAmperage", int(3060)),
        ("Amperage", int(3000)),
        ("AvgTimeToFull", int(208)),
        ("AvgTimeToEmpty", int(65535)),
    ]);
    for (k, v) in extra {
        d.insert(k.to_string(), v.clone());
    }
    d
}

fn without(mut d: Dict, keys: &[&str]) -> Dict {
    for k in keys {
        d.remove(*k);
    }
    d
}

// MARK: from_properties

#[test]
fn no_battery_installed_reads_as_none() {
    assert!(!from_properties(&Dict::new()).present);
    assert!(!from_properties(&props(&[("BatteryInstalled", yes(false))])).present);
    assert_eq!(from_properties(&props(&[("BatteryInstalled", yes(false))])), BatterySnapshot::default());
    // A registry entry that leaves the key out but has properties has a battery.
    assert!(from_properties(&without(props(&[]), &["BatteryInstalled"])).present);
}

#[test]
fn the_charge_is_current_over_maximum_rounded_and_kept_within_0_to_100() {
    let percent = |current: i64, max: i64| from_properties(&props(&[("CurrentCapacity", int(current)), ("MaxCapacity", int(max))])).percent;
    assert_eq!(percent(33, 100), 33);
    // Older Macs give both in milliamp-hours: 1,943 of 6,071 is 32.005%.
    assert_eq!(percent(1943, 6071), 32);
    assert_eq!(percent(3036, 6071), 50); // 50.008%
    assert_eq!(percent(3033, 6071), 50); // 49.959%, rounded up
    assert_eq!(percent(6100, 6071), 100);
    assert_eq!(percent(0, 100), 0);
    // No maximum to divide by: the current figure is the percent, kept in range.
    assert_eq!(percent(45, 0), 45);
    assert_eq!(percent(1943, 0), 100);
    assert_eq!(percent(-5, 0), 0);
    // No maximum at all: out of 100.
    assert_eq!(from_properties(&without(props(&[("CurrentCapacity", int(71))]), &["MaxCapacity"])).percent, 71);
}

#[test]
fn state_counts_and_electrics_are_read_in_whole_units() {
    let s = from_properties(&props(&[("FullyCharged", yes(true))]));
    assert!(s.present && s.is_charging && s.on_ac && s.fully_charged);
    assert_eq!((s.cycle_count, s.design_cycles), (Some(58), Some(1000)));
    assert_eq!((s.voltage, s.amperage), (11.721, 3.06));
    // The instant current before the averaged one; a discharge is negative.
    assert_eq!(from_properties(&props(&[("InstantAmperage", int(-794))])).amperage, -0.794);
    assert_eq!(from_properties(&without(props(&[("Amperage", int(-1200))]), &["InstantAmperage"])).amperage, -1.2);
    assert_eq!(from_properties(&without(props(&[]), &["InstantAmperage", "Amperage", "Voltage"])).battery_power(), 0.0);
    // Missing flags read as false, missing counts as unknown.
    let bare = from_properties(&dict(&[("BatteryInstalled", yes(true))]));
    assert!(!bare.is_charging && !bare.on_ac && !bare.fully_charged);
    assert_eq!((bare.cycle_count, bare.design_cycles, bare.minutes_remaining, bare.temperature), (None, None, None, None));
}

#[test]
fn the_time_left_is_to_full_while_charging_to_empty_on_battery_and_none_otherwise() {
    let minutes = |extra: &[(&str, Value)]| from_properties(&props(extra)).minutes_remaining;
    assert_eq!(minutes(&[]), Some(208));
    let on_battery = [("IsCharging", yes(false)), ("ExternalConnected", yes(false)), ("AvgTimeToEmpty", int(312))];
    assert_eq!(minutes(&on_battery), Some(312));
    // 65535 is the gauge's "no estimate yet"; 0 and anything past 100 hours are no estimate.
    assert_eq!(minutes(&[("AvgTimeToFull", int(65535))]), None);
    assert_eq!(minutes(&[("AvgTimeToFull", int(0))]), None);
    assert_eq!(minutes(&[("AvgTimeToFull", int(5999))]), Some(5999));
    assert_eq!(minutes(&[("AvgTimeToFull", int(6000))]), None);
    assert_eq!(minutes(&[("IsCharging", yes(false)), ("ExternalConnected", yes(false)), ("AvgTimeToEmpty", int(65535))]), None);
    // On the adapter without charging there is nothing to count down to.
    assert_eq!(minutes(&[("IsCharging", yes(false)), ("AvgTimeToEmpty", int(300))]), None);
}

#[test]
fn the_temperature_is_in_hundredths_of_a_degree() {
    assert_eq!(from_properties(&props(&[("Temperature", int(2919))])).temperature, Some(29.19));
    assert_eq!(from_properties(&props(&[("Temperature", int(0))])).temperature, None);
    assert_eq!(from_properties(&props(&[])).temperature, None);
}

#[test]
fn the_macs_own_draw_leaves_out_what_goes_into_the_battery() {
    let telemetry = |load: i64, power_in: i64| ("PowerTelemetryData", Value::Dict(dict(&[("SystemLoad", int(load)), ("SystemPowerIn", int(power_in))])));
    // The gauge's own figure first.
    assert_eq!(from_properties(&props(&[telemetry(24681, 57739)])).system_power, Some(24.681));
    // Without it, on the adapter: what comes in, less what charges the battery (35.87 W).
    let s = from_properties(&props(&[telemetry(0, 57739)]));
    assert!((s.system_power.unwrap() - (57.739 - 11.721 * 3.06)).abs() < 1e-9);
    // The battery helping the adapter adds nothing to take away.
    assert_eq!(from_properties(&props(&[telemetry(0, 30000), ("InstantAmperage", int(-500))])).system_power, Some(30.0));
    // Never below nothing.
    assert_eq!(from_properties(&props(&[telemetry(0, 1000)])).system_power, Some(0.0));
    // On battery, what leaves the pack.
    let on_battery = from_properties(&props(&[telemetry(9000, 0), ("ExternalConnected", yes(false)), ("IsCharging", yes(false)), ("InstantAmperage", int(-800))]));
    assert!((on_battery.system_power.unwrap() - 11.721 * 0.8).abs() < 1e-9);
    // No telemetry and nothing flowing: unknown.
    assert_eq!(from_properties(&props(&[])).system_power, None);
    assert_eq!(from_properties(&props(&[telemetry(0, 0)])).system_power, None);
}

#[test]
fn the_adapter_wattage_is_kept_only_when_it_is_reported() {
    let adapter = |watts: i64| ("AdapterDetails", Value::Dict(dict(&[("Watts", int(watts))])));
    assert_eq!(from_properties(&props(&[adapter(96)])).adapter_watts, Some(96));
    assert_eq!(from_properties(&props(&[adapter(0)])).adapter_watts, None);
    assert_eq!(from_properties(&props(&[])).adapter_watts, None);
}

// MARK: The battery menu's figures

fn menu(extra: &[(&str, Value)]) -> Dict {
    let mut d = dict(&[("Type", Value::Str("InternalBattery".into())), ("Current Capacity", int(69)), ("Max Capacity", int(100)), ("Time to Full Charge", int(86)), ("Time to Empty", int(0))]);
    for (k, v) in extra {
        d.insert(k.to_string(), v.clone());
    }
    d
}

#[test]
fn the_battery_menus_figures_win() {
    let mut s = from_properties(&props(&[]));
    apply_power_source(&mut s, &menu(&[("BatteryHealth", Value::Str("Good".into()))]));
    assert_eq!((s.percent, s.minutes_remaining, s.condition.as_deref()), (69, Some(86), Some("Good")));

    // Another kind of power source (a UPS) is left alone.
    let mut s = from_properties(&props(&[]));
    apply_power_source(&mut s, &menu(&[("Type", Value::Str("UPS".into()))]));
    assert_eq!((s.percent, s.minutes_remaining), (33, Some(208)));

    // Still working it out (-1): no estimate, even where the gauge had one.
    let mut s = from_properties(&props(&[]));
    apply_power_source(&mut s, &menu(&[("Time to Full Charge", int(-1))]));
    assert_eq!(s.minutes_remaining, None);

    // On battery it is the time to empty.
    let mut s = from_properties(&props(&[("IsCharging", yes(false)), ("ExternalConnected", yes(false))]));
    apply_power_source(&mut s, &menu(&[("Time to Empty", int(240))]));
    assert_eq!(s.minutes_remaining, Some(240));

    // On the adapter without charging, none at all.
    let mut s = from_properties(&props(&[("IsCharging", yes(false))]));
    apply_power_source(&mut s, &menu(&[("Time to Empty", int(240))]));
    assert_eq!(s.minutes_remaining, None);

    // A missing time leaves the gauge's; a missing maximum leaves the charge.
    let mut s = from_properties(&props(&[]));
    apply_power_source(&mut s, &without(menu(&[]), &["Time to Full Charge", "Max Capacity"]));
    assert_eq!((s.percent, s.minutes_remaining), (33, Some(208)));

    // A charge over the top is kept at 100; Apple's condition is not overwritten.
    let mut s = from_properties(&props(&[]));
    s.condition = Some("Service Recommended".into());
    apply_power_source(&mut s, &menu(&[("Current Capacity", int(103)), ("BatteryHealth", Value::Str("Good".into()))]));
    assert_eq!((s.percent, s.condition.as_deref()), (100, Some("Service Recommended")));
}

// MARK: The page's detail

#[test]
fn the_detail_brings_the_packs_temperature_and_drops_an_unplugged_adapter() {
    let detail = BatteryDetail { pack_temperature: Some(31.19), adapter: Some(Adapter { watts: Some(60), ..Default::default() }), ..Default::default() };
    let mut s = from_properties(&props(&[("Temperature", int(2900))]));
    attach_detail(&mut s, detail.clone());
    assert_eq!(s.temperature, Some(31.19));
    assert_eq!(s.detail.as_ref().unwrap().adapter.as_ref().unwrap().watts, Some(60));

    // The registry keeps the last adapter's details after it is unplugged.
    let mut s = from_properties(&props(&[("ExternalConnected", yes(false)), ("IsCharging", yes(false))]));
    attach_detail(&mut s, detail);
    assert_eq!(s.detail.as_ref().unwrap().adapter, None);

    // Without the pack's sensor the SMC's stays.
    let mut s = from_properties(&props(&[("Temperature", int(2900))]));
    attach_detail(&mut s, BatteryDetail::default());
    assert_eq!(s.temperature, Some(29.0));
}

#[test]
fn the_detail_reads_in_whole_units_from_each_node() {
    // As a MacBook Pro on macOS 27 reported it, charging from a 60 W adapter.
    let top = dict(&[
        ("BatteryData", Value::Dict(dict(&[("AppleRawCurrentCapacity", int(1943)), ("AppleRawMaxCapacity", int(6071)), ("NominalChargeCapacity", int(6223)), ("DesignCapacity", int(6249))]))),
        ("PowerTelemetryData", Value::Dict(dict(&[("SystemPowerIn", int(57739)), ("SystemVoltageIn", int(19289)), ("SystemLoad", int(24681)), ("BatteryPower", int(33058)), ("AdapterEfficiencyLoss", int(1683))]))),
        ("AdapterDetails", Value::Dict(dict(&[("Watts", int(60)), ("Description", Value::Str("pd charger".into())), ("AdapterVoltage", int(20000))]))),
        ("ChargerData", Value::Dict(dict(&[("TimeChargingThermallyLimited", int(754)), ("NotChargingReason", int(0))]))),
    ]);
    let lifetime = dict(&[("MinimumTemperature", int(11)), ("MaximumTemperature", int(41)), ("AverageTemperature", int(213)), ("TotalOperatingTime", int(7162))]);
    let pack = dict(&[("BatteryData", Value::Dict(dict(&[("Temperature", int(3119)), ("LifetimeData", Value::Dict(lifetime))])))]);
    let bank = |id: i64, mv: i64| dict(&[("BankID", int(id)), ("BatteryData", Value::Dict(dict(&[("CellVoltage", int(mv)), ("Qmax", int(6541))])))]);
    // Banks come back in any order.
    let d = read_detail(&top, Some(&pack), &[bank(2, 3905), bank(0, 3911), bank(1, 3903)]);
    assert_eq!(
        d,
        BatteryDetail {
            remaining_mah: Some(1943),
            full_mah: Some(6071),
            design_mah: Some(6249),
            pack_temperature: Some(31.19),
            input_watts: Some(57.739),
            mac_watts: Some(24.681),
            battery_watts: Some(33.058),
            input_volts: Some(19.289),
            adapter: Some(Adapter { description: Some("pd charger".into()), watts: Some(60) }),
            thermally_limited: Some(754),
            cell_volts: vec![3.911, 3.903, 3.905],
            coldest: Some(11.0),
            hottest: Some(41.0),
        }
    );
    // A Mac whose gauge leaves it all out reads as nothing, not as zeros.
    assert_eq!(read_detail(&Dict::new(), None, &[]), BatteryDetail::default());
}

#[test]
fn the_detail_falls_back_across_where_macos_releases_keep_each_key() {
    // Older releases keep the capacities at the top level, the charge left only in the pack.
    let top = dict(&[("AppleRawMaxCapacity", int(5000)), ("DesignCapacity", int(5100))]);
    let pack = dict(&[("BatteryData", Value::Dict(dict(&[("AppleRawCurrentCapacity", int(2500))])))]);
    let d = read_detail(&top, Some(&pack), &[]);
    assert_eq!((d.remaining_mah, d.full_mah, d.design_mah), (Some(2500), Some(5000), Some(5100)));
    // A full charge given only as FullChargeCapacity.
    assert_eq!(read_detail(&dict(&[("FullChargeCapacity", int(4800))]), None, &[]).full_mah, Some(4800));
    // An empty battery has 0 mAh left, which is a reading, not a missing one.
    let empty = dict(&[("BatteryData", Value::Dict(dict(&[("AppleRawCurrentCapacity", int(0))])))]);
    assert_eq!(read_detail(&empty, None, &[]).remaining_mah, Some(0));
}

#[test]
fn zeros_that_mean_nothing_flows_read_as_none() {
    let top = dict(&[
        ("PowerTelemetryData", Value::Dict(dict(&[("SystemPowerIn", int(0)), ("SystemVoltageIn", int(0)), ("SystemLoad", int(0)), ("BatteryPower", int(-9307))]))),
        ("AdapterDetails", Value::Dict(dict(&[("Watts", int(0)), ("Description", Value::Str("pd charger".into()))]))),
        ("BatteryData", Value::Dict(dict(&[("AppleRawMaxCapacity", int(0)), ("DesignCapacity", int(0))]))),
    ]);
    let pack = dict(&[("BatteryData", Value::Dict(dict(&[("Temperature", int(0)), ("DailyMaxSoc", int(0))])))]);
    let d = read_detail(&top, Some(&pack), &[]);
    assert_eq!((d.input_watts, d.input_volts, d.mac_watts, d.adapter, d.full_mah, d.design_mah), (None, None, None, None, None, None));
    // What leaves the battery is a figure of its own, kept with its sign.
    assert_eq!(d.battery_watts, Some(-9.307));
    assert_eq!(d.pack_temperature, None);
    // An adapter with no name is still an adapter.
    let d = read_detail(&dict(&[("AdapterDetails", Value::Dict(dict(&[("Watts", int(30)), ("Description", Value::Str(String::new()))])))]), None, &[]);
    assert_eq!(d.adapter, Some(Adapter { description: None, watts: Some(30) }));
}

#[test]
fn cells_without_a_voltage_are_left_out_and_the_rest_kept_in_bank_order() {
    let bank = |id: Option<i64>, data: Dict| {
        let mut b = dict(&[("BatteryData", Value::Dict(data))]);
        if let Some(id) = id {
            b.insert("BankID".into(), int(id));
        }
        b
    };
    let banks = [
        bank(Some(1), dict(&[("CellVoltage", int(3903))])),
        bank(Some(2), dict(&[("Qmax", int(6541))])),
        bank(Some(4), dict(&[("CellVoltage", int(0))])),
        bank(None, dict(&[("CellVoltage", int(3911))])),
        dict(&[("BankID", int(3))]),
    ];
    // A missing BankID counts as the first.
    assert_eq!(read_detail(&Dict::new(), None, &banks).cell_volts, vec![3.911, 3.903]);
}

#[test]
fn the_lifetime_extremes_keep_cold_below_zero() {
    let pack = |pairs: &[(&str, Value)]| dict(&[("BatteryData", Value::Dict(dict(&[("LifetimeData", Value::Dict(dict(pairs)))])))]);
    let d = read_detail(&Dict::new(), Some(&pack(&[("MinimumTemperature", int(-3)), ("MaximumTemperature", int(44))])), &[]);
    assert_eq!((d.coldest, d.hottest), (Some(-3.0), Some(44.0)));
    let d = read_detail(&Dict::new(), Some(&pack(&[])), &[]);
    assert_eq!((d.coldest, d.hottest), (None, None));
}

// MARK: Apple's figures

#[test]
fn system_profilers_health_reads_in_every_shape_it_comes() {
    let json = |health: &str| format!(r#"{{"SPPowerDataType":[{{"_name":"sppower_information"}},{{"_name":"spbattery_information","sppower_battery_health_info":{health}}}]}}"#);
    assert_eq!(battery::parse_profiler(json(r#"{"sppower_battery_health":"Good","sppower_battery_health_maximum_capacity":"98%"}"#).as_bytes()), (Some(98), Some("Good".into())));
    assert_eq!(battery::parse_profiler(json(r#"{"sppower_battery_health":"Service Recommended","sppower_battery_health_maximum_capacity":" 79 % "}"#).as_bytes()), (Some(79), Some("Service Recommended".into())));
    assert_eq!(battery::parse_profiler(json(r#"{"sppower_battery_health":"Good"}"#).as_bytes()), (None, Some("Good".into())));
    assert_eq!(battery::parse_profiler(json(r#"{"sppower_battery_health_maximum_capacity":"n/a"}"#).as_bytes()), (None, None));
    // A Mac without a battery, and output that isn't JSON.
    assert_eq!(battery::parse_profiler(br#"{"SPPowerDataType":[{"_name":"sppower_information"}]}"#), (None, None));
    assert_eq!(battery::parse_profiler(b"not json"), (None, None));
    assert_eq!(battery::parse_profiler(b"{}"), (None, None));
}

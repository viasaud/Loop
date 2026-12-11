//! How Palm turns the battery's registry properties and the battery menu's figures into its
//! reading, from dictionaries shaped as macOS hands them over.

use palm_core::battery::{self, apply_power_source, attach_detail, from_properties, read_detail};
use palm_core::cf::{Dict, Value};
use palm_core::models::{Adapter, BatteryDetail, BatterySnapshot};

fn dict(pairs: &[(&str, Value)]) -> Dict {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

fn int(n: i64) -> Value {
    Value::Int(n)
}

fn yes(b: bool) -> Value {
    Value::Bool(b)
}

fn sub(pairs: &[(&str, Value)]) -> Value {
    Value::Dict(dict(pairs))
}

fn text(s: &str) -> Value {
    Value::Str(s.into())
}

/// The battery's top-level properties with `extra` laid over a charging MacBook Pro's.
fn props(extra: &[(&str, Value)]) -> Dict {
    let mut d = dict(&[
        ("BatteryInstalled", yes(true)), ("CurrentCapacity", int(33)), ("MaxCapacity", int(100)), ("IsCharging", yes(true)), ("ExternalConnected", yes(true)),
        ("FullyCharged", yes(false)), ("CycleCount", int(58)), ("DesignCycleCount9C", int(1000)), ("Voltage", int(11721)), ("InstantAmperage", int(3060)),
        ("Amperage", int(3000)), ("AvgTimeToFull", int(208)), ("AvgTimeToEmpty", int(65535)),
    ]);
    d.extend(extra.iter().map(|(k, v)| (k.to_string(), v.clone())));
    d
}

fn without(mut d: Dict, keys: &[&str]) -> Dict {
    keys.iter().for_each(|k| drop(d.remove(*k)));
    d
}

fn read(extra: &[(&str, Value)]) -> BatterySnapshot {
    from_properties(&props(extra))
}

const UNPLUGGED: [(&str, Value); 2] = [("IsCharging", Value::Bool(false)), ("ExternalConnected", Value::Bool(false))];

#[test]
fn state_counts_and_electrics_are_read_in_whole_units() {
    assert!(!from_properties(&Dict::new()).present && !read(&[("BatteryInstalled", yes(false))]).present);
    assert_eq!(read(&[("BatteryInstalled", yes(false))]), BatterySnapshot::default());
    assert!(from_properties(&without(props(&[]), &["BatteryInstalled"])).present);
    let s = read(&[("FullyCharged", yes(true))]);
    assert!(s.is_charging && s.on_ac && s.fully_charged);
    assert_eq!((s.cycle_count, s.design_cycles, s.voltage, s.amperage), (Some(58), Some(1000), 11.721, 3.06));
    assert_eq!(read(&[("InstantAmperage", int(-794))]).amperage, -0.794);
    assert_eq!(from_properties(&without(props(&[("Amperage", int(-1200))]), &["InstantAmperage"])).amperage, -1.2);
    assert_eq!(from_properties(&without(props(&[]), &["InstantAmperage", "Amperage", "Voltage"])).battery_power(), 0.0);
    let bare = from_properties(&dict(&[("BatteryInstalled", yes(true))]));
    assert!(!bare.is_charging && !bare.on_ac && !bare.fully_charged);
    assert_eq!((bare.cycle_count, bare.design_cycles, bare.minutes_remaining, bare.temperature), (None, None, None, None));
    assert_eq!((read(&[("Temperature", int(2919))]).temperature, read(&[("Temperature", int(0))]).temperature, read(&[]).temperature), (Some(29.19), None, None));
    let adapter = |watts: i64| read(&[("AdapterDetails", sub(&[("Watts", int(watts))]))]).adapter_watts;
    assert_eq!((adapter(96), adapter(0), read(&[]).adapter_watts), (Some(96), None, None));
}

#[test]
fn the_charge_is_current_over_maximum_rounded_and_kept_within_0_to_100() {
    let percent = |current: i64, max: i64| read(&[("CurrentCapacity", int(current)), ("MaxCapacity", int(max))]).percent;
    for ((current, max), want) in [((33, 100), 33), ((1943, 6071), 32), ((3036, 6071), 50), ((3033, 6071), 50), ((6100, 6071), 100), ((0, 100), 0), ((45, 0), 45), ((1943, 0), 100), ((-5, 0), 0)] {
        assert_eq!(percent(current, max), want, "{current}/{max}");
    }
    assert_eq!(from_properties(&without(props(&[("CurrentCapacity", int(71))]), &["MaxCapacity"])).percent, 71);
}

#[test]
fn the_time_left_is_to_full_while_charging_to_empty_on_battery_and_none_otherwise() {
    let minutes = |extra: &[(&str, Value)]| read(extra).minutes_remaining;
    let on_battery = |empty: i64| [UNPLUGGED[0].clone(), UNPLUGGED[1].clone(), ("AvgTimeToEmpty", int(empty))];
    assert_eq!((minutes(&[]), minutes(&on_battery(312))), (Some(208), Some(312)));
    for (full, want) in [(65535, None), (0, None), (5999, Some(5999)), (6000, None)] {
        assert_eq!(minutes(&[("AvgTimeToFull", int(full))]), want, "{full}");
    }
    assert_eq!((minutes(&on_battery(65535)), minutes(&[("IsCharging", yes(false)), ("AvgTimeToEmpty", int(300))])), (None, None));
}

#[test]
fn the_macs_own_draw_leaves_out_what_goes_into_the_battery() {
    let telemetry = |load: i64, power_in: i64| ("PowerTelemetryData", sub(&[("SystemLoad", int(load)), ("SystemPowerIn", int(power_in))]));
    assert_eq!(read(&[telemetry(24681, 57739)]).system_power, Some(24.681));
    assert!((read(&[telemetry(0, 57739)]).system_power.unwrap() - (57.739 - 11.721 * 3.06)).abs() < 1e-9);
    assert_eq!((read(&[telemetry(0, 30000), ("InstantAmperage", int(-500))]).system_power, read(&[telemetry(0, 1000)]).system_power), (Some(30.0), Some(0.0)));
    let on_battery = read(&[telemetry(9000, 0), UNPLUGGED[0].clone(), UNPLUGGED[1].clone(), ("InstantAmperage", int(-800))]);
    assert!((on_battery.system_power.unwrap() - 11.721 * 0.8).abs() < 1e-9);
    assert_eq!((read(&[]).system_power, read(&[telemetry(0, 0)]).system_power), (None, None));
}

fn menu(extra: &[(&str, Value)]) -> Dict {
    let mut d = dict(&[("Type", text("InternalBattery")), ("Current Capacity", int(69)), ("Max Capacity", int(100)), ("Time to Full Charge", int(86)), ("Time to Empty", int(0))]);
    d.extend(extra.iter().map(|(k, v)| (k.to_string(), v.clone())));
    d
}

#[test]
fn the_battery_menus_figures_win() {
    let after = |base: &[(&str, Value)], menu: Dict| {
        let mut s = read(base);
        apply_power_source(&mut s, &menu);
        s
    };
    let s = after(&[], menu(&[("BatteryHealth", text("Good"))]));
    assert_eq!((s.percent, s.minutes_remaining, s.condition.as_deref()), (69, Some(86), Some("Good")));
    let ups = after(&[], menu(&[("Type", text("UPS"))]));
    assert_eq!(((ups.percent, ups.minutes_remaining), after(&[], menu(&[("Time to Full Charge", int(-1))])).minutes_remaining), ((33, Some(208)), None));
    assert_eq!(after(&UNPLUGGED, menu(&[("Time to Empty", int(240))])).minutes_remaining, Some(240));
    assert_eq!(after(&[("IsCharging", yes(false))], menu(&[("Time to Empty", int(240))])).minutes_remaining, None);
    let kept = after(&[], without(menu(&[]), &["Time to Full Charge", "Max Capacity"]));
    assert_eq!((kept.percent, kept.minutes_remaining), (33, Some(208)));
    let mut s = read(&[]);
    s.condition = Some("Service Recommended".into());
    apply_power_source(&mut s, &menu(&[("Current Capacity", int(103)), ("BatteryHealth", text("Good"))]));
    assert_eq!((s.percent, s.condition.as_deref()), (100, Some("Service Recommended")));
}

#[test]
fn the_detail_is_attached_and_read_in_whole_units_from_each_node() {
    let detail = BatteryDetail { pack_temperature: Some(31.19), adapter: Some(Adapter { watts: Some(60), ..Default::default() }), ..Default::default() };
    let mut s = read(&[("Temperature", int(2900))]);
    attach_detail(&mut s, detail.clone());
    assert_eq!((s.temperature, s.detail.as_ref().unwrap().adapter.as_ref().unwrap().watts), (Some(31.19), Some(60)));
    let mut s = read(&UNPLUGGED);
    attach_detail(&mut s, detail);
    assert_eq!(s.detail.as_ref().unwrap().adapter, None);
    let mut s = read(&[("Temperature", int(2900))]);
    attach_detail(&mut s, BatteryDetail::default());
    assert_eq!(s.temperature, Some(29.0));
    let top = dict(&[
        ("BatteryData", sub(&[("AppleRawCurrentCapacity", int(1943)), ("AppleRawMaxCapacity", int(6071)), ("NominalChargeCapacity", int(6223)), ("DesignCapacity", int(6249))])),
        ("PowerTelemetryData", sub(&[("SystemPowerIn", int(57739)), ("SystemVoltageIn", int(19289)), ("SystemLoad", int(24681)), ("BatteryPower", int(33058))])),
        ("AdapterDetails", sub(&[("Watts", int(60)), ("Description", text("pd charger")), ("AdapterVoltage", int(20000))])),
        ("ChargerData", sub(&[("TimeChargingThermallyLimited", int(754)), ("NotChargingReason", int(0))])),
    ]);
    let lifetime = sub(&[("MinimumTemperature", int(11)), ("MaximumTemperature", int(41)), ("AverageTemperature", int(213))]);
    let pack = dict(&[("BatteryData", sub(&[("Temperature", int(3119)), ("LifetimeData", lifetime)]))]);
    let bank = |id: i64, mv: i64| dict(&[("BankID", int(id)), ("BatteryData", sub(&[("CellVoltage", int(mv)), ("Qmax", int(6541))]))]);
    let d = read_detail(&top, Some(&pack), &[bank(2, 3905), bank(0, 3911), bank(1, 3903)]);
    assert_eq!(
        d,
        BatteryDetail {
            remaining_mah: Some(1943), full_mah: Some(6071), design_mah: Some(6249), pack_temperature: Some(31.19), input_watts: Some(57.739), mac_watts: Some(24.681),
            battery_watts: Some(33.058), input_volts: Some(19.289), adapter: Some(Adapter { description: Some("pd charger".into()), watts: Some(60) }),
            thermally_limited: Some(754), cell_volts: vec![3.911, 3.903, 3.905], coldest: Some(11.0), hottest: Some(41.0),
        }
    );
    assert_eq!(read_detail(&Dict::new(), None, &[]), BatteryDetail::default());
}

#[test]
fn the_detail_falls_back_across_releases_and_reads_zeros_as_none() {
    let top = dict(&[("AppleRawMaxCapacity", int(5000)), ("DesignCapacity", int(5100))]);
    let pack = dict(&[("BatteryData", sub(&[("AppleRawCurrentCapacity", int(2500))]))]);
    let d = read_detail(&top, Some(&pack), &[]);
    assert_eq!((d.remaining_mah, d.full_mah, d.design_mah), (Some(2500), Some(5000), Some(5100)));
    assert_eq!(read_detail(&dict(&[("FullChargeCapacity", int(4800))]), None, &[]).full_mah, Some(4800));
    assert_eq!(read_detail(&dict(&[("BatteryData", sub(&[("AppleRawCurrentCapacity", int(0))]))]), None, &[]).remaining_mah, Some(0));

    let top = dict(&[
        ("PowerTelemetryData", sub(&[("SystemPowerIn", int(0)), ("SystemVoltageIn", int(0)), ("SystemLoad", int(0)), ("BatteryPower", int(-9307))])),
        ("AdapterDetails", sub(&[("Watts", int(0)), ("Description", text("pd charger"))])),
        ("BatteryData", sub(&[("AppleRawMaxCapacity", int(0)), ("DesignCapacity", int(0))])),
    ]);
    let pack = dict(&[("BatteryData", sub(&[("Temperature", int(0)), ("DailyMaxSoc", int(0))]))]);
    let d = read_detail(&top, Some(&pack), &[]);
    assert_eq!((d.input_watts, d.input_volts, d.mac_watts, d.adapter, d.full_mah, d.design_mah, d.pack_temperature), (None, None, None, None, None, None, None));
    assert_eq!(d.battery_watts, Some(-9.307));
    let d = read_detail(&dict(&[("AdapterDetails", sub(&[("Watts", int(30)), ("Description", text(""))]))]), None, &[]);
    assert_eq!(d.adapter, Some(Adapter { description: None, watts: Some(30) }));
}

#[test]
fn cells_without_a_voltage_are_left_out_and_lifetime_extremes_keep_cold_below_zero() {
    let bank = |id: Option<i64>, data: &[(&str, Value)]| {
        let mut b = dict(&[("BatteryData", sub(data))]);
        if let Some(id) = id {
            b.insert("BankID".into(), int(id));
        }
        b
    };
    let banks = [
        bank(Some(1), &[("CellVoltage", int(3903))]),
        bank(Some(2), &[("Qmax", int(6541))]),
        bank(Some(4), &[("CellVoltage", int(0))]),
        bank(None, &[("CellVoltage", int(3911))]),
        dict(&[("BankID", int(3))]),
    ];
    assert_eq!(read_detail(&Dict::new(), None, &banks).cell_volts, vec![3.911, 3.903]);
    let pack = |pairs: &[(&str, Value)]| dict(&[("BatteryData", sub(&[("LifetimeData", sub(pairs))]))]);
    let d = read_detail(&Dict::new(), Some(&pack(&[("MinimumTemperature", int(-3)), ("MaximumTemperature", int(44))])), &[]);
    assert_eq!((d.coldest, d.hottest), (Some(-3.0), Some(44.0)));
    let d = read_detail(&Dict::new(), Some(&pack(&[])), &[]);
    assert_eq!((d.coldest, d.hottest), (None, None));
}

#[test]
fn system_profilers_health_reads_in_every_shape_it_comes() {
    let json = |health: &str| format!(r#"{{"SPPowerDataType":[{{"_name":"sppower_information"}},{{"_name":"spbattery_information","sppower_battery_health_info":{health}}}]}}"#);
    let parse = |health: &str| battery::parse_profiler(json(health).as_bytes());
    assert_eq!(parse(r#"{"sppower_battery_health":"Good","sppower_battery_health_maximum_capacity":"98%"}"#), (Some(98), Some("Good".into())));
    assert_eq!(parse(r#"{"sppower_battery_health":"Service Recommended","sppower_battery_health_maximum_capacity":" 79 % "}"#), (Some(79), Some("Service Recommended".into())));
    assert_eq!(parse(r#"{"sppower_battery_health":"Good"}"#), (None, Some("Good".into())));
    assert_eq!(parse(r#"{"sppower_battery_health_maximum_capacity":"n/a"}"#), (None, None));
    for raw in [&br#"{"SPPowerDataType":[{"_name":"sppower_information"}]}"#[..], b"not json", b"{}"] {
        assert_eq!(battery::parse_profiler(raw), (None, None));
    }
}

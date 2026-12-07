//! The Sensors page's pure parts, exactly: how SMC values are decoded, how sensors are named,
//! grouped, sorted and told apart, which readings count as readings, and how they are written.
//! Nothing here reads the Mac; the live readings are checked in `sensors.rs`.

use std::cmp::Ordering::*;
use velm_core::format::{temperature, temperature_tenths};
use velm_core::models::{FanReading, PortReading, SensorGroup, SensorSnapshot, TemperatureReading, ThermalPressure};
use velm_core::sensors::{
    decode_number, describe, describe_smc, drop_mirrors, due, feed_charger_port, four_cc, light_reading, lid_angle, natural_cmp, plain, plausible, reading_order, sensor_labels, smc_key_text,
    SensorScope,
};

// MARK: SMC values

/// Each data type Velm reads, from bytes as the SMC holds them.
#[test]
fn smc_values_decode_by_type() {
    // Floats are little-endian on Apple silicon: 19.3 V, a fan's 2317 rpm, a palm rest's 28 °C.
    assert_eq!(decode_number(four_cc("flt "), &19.3f32.to_le_bytes()), Some(f64::from(19.3f32)));
    assert_eq!(decode_number(four_cc("flt "), &2317.0f32.to_le_bytes()), Some(2317.0));
    assert_eq!(decode_number(four_cc("flt "), &(-12.5f32).to_le_bytes()), Some(-12.5));
    // The integer and fixed-point types are big-endian.
    assert_eq!(decode_number(four_cc("ui8 "), &[2]), Some(2.0));
    assert_eq!(decode_number(four_cc("ui16"), &[0x05, 0xd3]), Some(1491.0));
    assert_eq!(decode_number(four_cc("ui32"), &[0, 0, 0x0e, 0x1d]), Some(3613.0));
    assert_eq!(decode_number(four_cc("ui32"), &[0, 0, 0xea, 0x60]), Some(60000.0));
    // fpe2: fourteen bits of whole number, two of fraction (an old fan speed of 2000.25 rpm).
    assert_eq!(decode_number(four_cc("fpe2"), &[0x1f, 0x41]), Some(2000.25));
    // sp78: signed, eight bits of fraction (45.5 °C, and −1 °C).
    assert_eq!(decode_number(four_cc("sp78"), &[0x2d, 0x80]), Some(45.5));
    assert_eq!(decode_number(four_cc("sp78"), &[0xff, 0x00]), Some(-1.0));
}

/// A value of the wrong size for its type, of a type Velm doesn't decode, or not a number, is
/// no reading: zero bytes padded on would read as a plausible wrong number.
#[test]
fn smc_values_that_are_not_readings() {
    assert_eq!(decode_number(four_cc("flt "), &[0, 0, 0x80]), None);
    assert_eq!(decode_number(four_cc("flt "), &[0, 0, 0x80, 0x3f, 0]), None);
    assert_eq!(decode_number(four_cc("flt "), &f32::NAN.to_le_bytes()), None);
    assert_eq!(decode_number(four_cc("flt "), &f32::INFINITY.to_le_bytes()), None);
    assert_eq!(decode_number(four_cc("ui16"), &[0x05]), None);
    assert_eq!(decode_number(four_cc("ui8 "), &[1, 2]), None);
    assert_eq!(decode_number(four_cc("ui32"), &[0, 1]), None);
    assert_eq!(decode_number(four_cc("sp78"), &[0x2d]), None);
    assert_eq!(decode_number(four_cc("ioft"), &[0, 0, 0, 0, 0, 0, 0, 0]), None);
    assert_eq!(decode_number(four_cc("flag"), &[1]), None);
    assert_eq!(decode_number(four_cc("ch8*"), b"pd charger"), None);
    assert_eq!(decode_number(four_cc("flt "), &[]), None);
}

#[test]
fn four_character_codes() {
    assert_eq!(four_cc("flt "), 0x666c_7420);
    assert_eq!(four_cc("#KEY"), 0x234b_4559);
    assert_eq!(smc_key_text(0x5450_3162).as_deref(), Some("TP1b"));
    assert_eq!(smc_key_text(four_cc("TG0B")).as_deref(), Some("TG0B"));
    // A location that isn't a key (spaces, control bytes, none) names no key.
    assert_eq!(smc_key_text(four_cc("    ")), None);
    assert_eq!(smc_key_text(0), None);
    assert_eq!(smc_key_text(0x5450_310a), None);
}

// MARK: Which readings count

/// A temperature a part could read: unpowered channels answer far below zero (the power stages'
/// −9,201 °C), a calibration value or a garbage reading far above anything a Mac survives.
#[test]
fn plausible_temperatures() {
    for c in [0.01, 20.0, 45.27, 105.0, 129.99] {
        assert!(plausible(c), "{c}");
    }
    for c in [0.0, -0.5, -9201.14, 130.0, 1e9, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(!plausible(c), "{c}");
    }
}

/// The hinge's report: its id, then whole degrees little-endian; too short or past a turn is none.
#[test]
fn lid_reports() {
    assert_eq!(lid_angle(&[1, 112, 0]), Some(112.0));
    assert_eq!(lid_angle(&[1, 0x68, 0x01, 0, 0, 0, 0, 0]), Some(360.0));
    assert_eq!(lid_angle(&[1, 0, 0]), Some(0.0));
    assert_eq!(lid_angle(&[1, 0x69, 0x01]), None);
    assert_eq!(lid_angle(&[1, 112]), None);
    assert_eq!(lid_angle(&[]), None);
}

/// Lux from none to sunlight; a colour only in light enough to see one, and only a real one.
#[test]
fn light_readings() {
    assert_eq!(light_reading(264.4, 4300.0), (Some(264.4), Some(4300.0)));
    assert_eq!(light_reading(0.0, 4300.0), (Some(0.0), None));
    assert_eq!(light_reading(0.99, 4300.0), (Some(0.99), None));
    assert_eq!(light_reading(1.0, 1000.0), (Some(1.0), Some(1000.0)));
    assert_eq!(light_reading(500.0, 999.0), (Some(500.0), None));
    assert_eq!(light_reading(500.0, 20_001.0), (Some(500.0), None));
    assert_eq!(light_reading(500.0, f64::NAN), (Some(500.0), None));
    assert_eq!(light_reading(-1.0, 4300.0), (None, None));
    assert_eq!(light_reading(200_000.0, 4300.0), (None, None));
    assert_eq!(light_reading(f64::NAN, 4300.0), (None, None));
}

// MARK: Names and groups

/// Every HID vendor name this Mac and older ones use, to a person's name and its group.
#[test]
fn hid_names() {
    let d = |raw: &str| describe(raw);
    assert_eq!(d("PMU tdie6"), Some(("Chip die 6".into(), SensorGroup::Cpu)));
    assert_eq!(d("PMU tdie14"), Some(("Chip die 14".into(), SensorGroup::Cpu)));
    assert_eq!(d("PMU2 tdie3"), Some(("Chip die 3".into(), SensorGroup::Cpu)));
    assert_eq!(d("PMU tdie"), Some(("Chip die".into(), SensorGroup::Cpu)));
    assert_eq!(d("PMU2 tdev11"), Some(("Power stage 11".into(), SensorGroup::Other)));
    assert_eq!(d("PMU tdev3"), Some(("Power stage 3".into(), SensorGroup::Other)));
    assert_eq!(d("NAND CH0 temp"), Some(("SSD".into(), SensorGroup::Storage)));
    assert_eq!(d("gas gauge battery"), Some(("Battery gauge".into(), SensorGroup::Battery)));
    assert_eq!(d("Battery"), Some(("Battery".into(), SensorGroup::Battery)));
    assert_eq!(d("GPU MTR Temp Sensor1"), Some(("GPU 1".into(), SensorGroup::Gpu)));
    // The M1 names its CPU clusters' sensors, and they are the chip's.
    assert_eq!(d("pACC MTR Temp Sensor2"), Some(("Performance cores 2".into(), SensorGroup::Cpu)));
    assert_eq!(d("eACC MTR Temp Sensor1"), Some(("Efficiency cores 1".into(), SensorGroup::Cpu)));
    assert_eq!(d("ANE MTR Temp Sensor1"), Some(("ANE 1".into(), SensorGroup::Other)));
    assert_eq!(d("SOC MTR Temp Sensor2"), Some(("Chip 2".into(), SensorGroup::Cpu)));
    assert_eq!(d("PMU tcal"), None);
    assert_eq!(d("PMU TCAL"), None);
    assert_eq!(plain("AIRFLOW"), "Airflow");
    assert_eq!(plain("Ambient MTR Temp Sensor3"), "Ambient 3");
    assert_eq!(plain("sensor"), "Sensor");
    assert_eq!(plain("TAOL"), "TAOL");
    assert_eq!(plain("ISP MTR Temp Sensor"), "ISP");
    assert_eq!(plain("AIRFLOW LEFT"), "Airflow left");
    assert_eq!(plain("skin_temp_sensor2"), "Skin 2");
    assert_eq!(plain(""), "Sensor");
    assert_eq!(plain("MTR Temp"), "Sensor");
}

/// Every family of SMC temperature key Velm shows, and the ones it must not: the copies of the
/// HID dies (TPD*, TRD*, TUD*), limits and set points (TVMX), keys of unknown meaning.
#[test]
fn smc_names() {
    let d = |key: &str| describe_smc(key);
    assert_eq!(d("Tp0C"), Some(("CPU sensor Tp0C".into(), SensorGroup::Cpu)));
    assert_eq!(d("Te05"), Some(("CPU sensor Te05".into(), SensorGroup::Cpu)));
    assert_eq!(d("Tm2n"), Some(("CPU sensor Tm2n".into(), SensorGroup::Cpu)));
    assert_eq!(d("Ts0a"), Some(("CPU sensor Ts0a".into(), SensorGroup::Cpu)));
    assert_eq!(d("Tg1Y"), Some(("GPU sensor Tg1Y".into(), SensorGroup::Gpu)));
    assert_eq!(d("TN00"), Some(("SSD flash 1".into(), SensorGroup::Storage)));
    assert_eq!(d("TN03"), Some(("SSD flash 4".into(), SensorGroup::Storage)));
    assert_eq!(d("TB0T"), Some(("Battery 1".into(), SensorGroup::Battery)));
    assert_eq!(d("TB2T"), Some(("Battery 3".into(), SensorGroup::Battery)));
    assert_eq!(d("TW0P"), Some(("Wi-Fi module".into(), SensorGroup::Wireless)));
    assert_eq!(d("TCHP"), Some(("Charger".into(), SensorGroup::Charger)));
    assert_eq!(d("Ts0P"), Some(("Palm rest 1".into(), SensorGroup::Enclosure)));
    assert_eq!(d("Ts1P"), Some(("Palm rest 2".into(), SensorGroup::Enclosure)));
    for key in ["TPD0", "TPDX", "TRD5", "TUDf", "TVMX", "TVmS", "TR0Z", "TaLP", "TD00", "TH0x", "TfC0", "Tz11", "TG0B", "TN0n", "PSTR", "VD0R", "Tg", "Tpx0", "T", "", "Tp0C1"] {
        assert_eq!(d(key), None, "{key}");
    }
}

/// This Mac's (an M5 Pro's) HID services as listed: each die sensor once on each of three
/// power managers with one key between them, the gauge's sensors under one name with a key
/// each, and services with neither key nor manager. No two rows may share a name.
#[test]
fn labels_tell_every_service_apart() {
    let found = [
        ("PMU tdie1", "Chip die 1", "TP1b"),
        ("PMU tdie10", "Chip die 10", "TPab"),
        ("PMU tdie1", "Chip die 1", "TP1b"),
        ("gas gauge battery", "Battery gauge", "TG0B"),
        ("gas gauge battery", "Battery gauge", "TG0V"),
        ("PMU tdie1", "Chip die 1", "TP1b"),
        ("NAND CH0 temp", "SSD", "TN0n"),
        ("Skin sensor", "Skin", ""),
        ("Skin sensor", "Skin", ""),
        ("Lone", "Lone", ""),
    ];
    let labels = sensor_labels(&found);
    assert_eq!(labels, ["Chip die 1 · PMU 1", "Chip die 10", "Chip die 1 · PMU 2", "Battery gauge TG0B", "Battery gauge TG0V", "Chip die 1 · PMU 3", "SSD", "Skin (1)", "Skin (2)", "Lone"]);
    // Two names that share a key and a manager each, and a key shared by two of three.
    let mixed = [("gauge", "Gauge", "TG0B"), ("gauge", "Gauge", "TG0B"), ("gauge", "Gauge", "TG0C")];
    assert_eq!(sensor_labels(&mixed), ["Gauge TG0B (1)", "Gauge TG0B (2)", "Gauge TG0C"]);
    assert!(sensor_labels(&[]).is_empty());
}

/// A reading is due once its interval has passed, and at once when the clock was set back.
#[test]
fn readings_fall_due() {
    assert!(!due(100.0, 99.0, 1.5));
    assert!(due(100.0, 98.5, 1.5));
    assert!(due(100.0, 90.0, 1.5));
    assert!(due(100.0, 100.0, 0.0));
    // The clock set back an hour: the last reading is "in the future", and is read again.
    assert!(due(100.0, 3700.0, 1.5));
    assert!(due(100.0, f64::NEG_INFINITY, 60.0));
}

/// Every group is read on the Sensors page; elsewhere only the chip's and the battery's.
#[test]
fn scopes() {
    for g in SensorGroup::ALL {
        assert!(SensorScope::All.reads(g), "{g:?}");
        assert_eq!(SensorScope::Chip.reads(g), matches!(g, SensorGroup::Cpu | SensorGroup::Gpu | SensorGroup::Battery), "{g:?}");
    }
    assert_eq!(SensorScope::default(), SensorScope::Chip);
}

// MARK: Order and copies

#[test]
fn names_sort_as_people_read_them() {
    assert_eq!(natural_cmp("Chip die 2", "Chip die 10"), Less);
    assert_eq!(natural_cmp("Chip die 10", "Chip die 2"), Greater);
    assert_eq!(natural_cmp("Chip die 10 · PMU 1", "Chip die 10 · PMU 2"), Less);
    assert_eq!(natural_cmp("Chip die 9 · PMU 3", "Chip die 10 · PMU 1"), Less);
    assert_eq!(natural_cmp("SSD flash 1", "SSD flash 1"), Equal);
    assert_eq!(natural_cmp("Battery", "Battery 1"), Less);
    assert_eq!(natural_cmp("", "A"), Less);
    assert_eq!(natural_cmp("", ""), Equal);
    // Leading zeros don't make a number bigger.
    assert_eq!(natural_cmp("Fan 007", "Fan 8"), Less);
    assert_eq!(natural_cmp("x 99999999999999999999 y", "x 100000000000000000000 y"), Less);
}

/// A name ending in its SMC key orders the key letter by letter, as the SMC lists keys; any
/// other name, as people read it.
#[test]
fn smc_keys_sort_letter_by_letter() {
    let smc = |key: &str| TemperatureReading { key: key.into(), ..TemperatureReading::new(format!("CPU sensor {key}"), SensorGroup::Cpu, 40.0) };
    let hid = |name: &str, key: &str| TemperatureReading { key: key.into(), vendor: Some("PMU".into()), ..TemperatureReading::new(name, SensorGroup::Cpu, 40.0) };
    assert_eq!(reading_order(&smc("Tm04"), &smc("Tm2n")), Less);
    assert_eq!(reading_order(&smc("Tm0C"), &smc("Tm08")), Greater);
    assert_eq!(reading_order(&smc("Tm2T"), &smc("Tm2j")), Less);
    assert_eq!(reading_order(&smc("Tp0C"), &smc("Tp0C")), Equal);
    // "CPU sensor" before "Chip die", as their words read; dies by their numbers.
    assert_eq!(reading_order(&smc("Tp00"), &hid("Chip die 1 · PMU 1", "TP1b")), Less);
    assert_eq!(reading_order(&hid("Chip die 2 · PMU 1", "TP2b"), &hid("Chip die 10 · PMU 1", "TPab")), Less);
}

#[test]
fn the_gauge_is_not_shown_twice() {
    let hid = |key: &str| TemperatureReading { key: key.into(), vendor: Some("gas gauge battery".into()), ..TemperatureReading::new(format!("Battery gauge {key}"), SensorGroup::Battery, 32.6) };
    let smc = |key: &str, name: &str| TemperatureReading { key: key.into(), ..TemperatureReading::new(name, SensorGroup::Battery, 32.6) };
    let mut t = vec![hid("TG0B"), hid("TG1B"), hid("TG2B"), hid("TG0V"), hid("TG0C"), smc("TB0T", "Battery 1"), smc("TB2T", "Battery 3")];
    drop_mirrors(&mut t);
    let keys: Vec<&str> = t.iter().map(|t| t.key.as_str()).collect();
    // TG1B stays until the SMC's TB1T is read; TG0V and TG0C have no copy; the SMC's stay.
    assert_eq!(keys, ["TG1B", "TG0V", "TG0C", "TB0T", "TB2T"]);
    // With no SMC rows yet (its key list still being walked), nothing is dropped.
    let mut only_hid = vec![hid("TG0B"), hid("TG1B")];
    drop_mirrors(&mut only_hid);
    assert_eq!(only_hid.len(), 2);
}

// MARK: The headline, ports and writing

/// The headline is the hottest part of the chip, never a warm charger, unless no chip sensor reads.
#[test]
fn the_headline_is_the_chip() {
    let mut s = SensorSnapshot {
        temperatures: vec![
            TemperatureReading::new("Chip die 1 · PMU 1", SensorGroup::Cpu, 41.0),
            TemperatureReading::new("GPU sensor Tg0C", SensorGroup::Gpu, 44.5),
            TemperatureReading::new("Charger", SensorGroup::Charger, 52.0),
        ],
        ..Default::default()
    };
    assert_eq!(s.hottest().unwrap().name, "GPU sensor Tg0C");
    assert_eq!(s.chip_count(), 2);
    s.temperatures.retain(|t| !t.group.is_chip());
    assert_eq!(s.hottest().unwrap().name, "Charger");
    assert_eq!(s.chip_count(), 1);
    s.temperatures.clear();
    assert!(s.hottest().is_none());
    assert_eq!(s.chip_count(), 0);
}

/// The charger's input goes to the one port holding a contract that reads no voltage itself.
#[test]
fn the_charger_feeds_one_port() {
    let port = |id, volts, amps| PortReading { id, partner: None, volts, amps };
    let mut ports = vec![port(1, 5.22, 0.02), port(2, 0.0, 0.0), port(3, 0.0, 0.0)];
    feed_charger_port(&mut ports, &[false, true, false], 19.3, 2.99);
    assert_eq!((ports[1].volts, ports[1].amps), (19.3, 2.99));
    assert!((ports[1].watts() - 57.707).abs() < 1e-9);
    assert_eq!((ports[0].volts, ports[2].volts), (5.22, 0.0));
    // Two candidates, no input, or a live port as the only contract: nothing is guessed.
    for (flags, volts) in [([false, true, true], 19.3), ([false, true, false], 0.4), ([true, false, false], 19.3)] {
        let mut ports = vec![port(1, 5.22, 0.02), port(2, 0.0, 0.0), port(3, 0.0, 0.0)];
        feed_charger_port(&mut ports, &flags, volts, 2.99);
        assert_eq!((ports[0].volts, ports[1].volts, ports[2].volts), (5.22, 0.0, 0.0), "{flags:?} {volts}");
    }
    assert!(port(1, 0.5, 0.0).is_live() && !port(1, 0.49, 1.0).is_live());
}

#[test]
fn temperatures_are_written_to_a_tenth_or_whole() {
    assert_eq!(temperature_tenths(44.85, false), "44.9°C");
    assert_eq!(temperature_tenths(44.84, false), "44.8°C");
    assert_eq!(temperature_tenths(100.0, false), "100.0°C");
    assert_eq!(temperature_tenths(37.0, true), "98.6°F");
    assert_eq!(temperature_tenths(-0.04, false), "0.0°C");
    assert_eq!(temperature_tenths(-17.79, true), "0.0°F");
    assert_eq!(temperature_tenths(44.95, false), "45.0°C");
    assert_eq!(temperature_tenths(f64::NAN, false), "—");
    assert_eq!(temperature_tenths(f64::INFINITY, true), "—");
    assert_eq!(temperature(44.5, false), "45°C");
    assert_eq!(temperature(37.0, true), "99°F");
}

/// The thermal pressure notification's five levels (`OSThermalPressureLevel`), and nothing past.
#[test]
fn pressure_levels_are_the_systems() {
    let levels: Vec<Option<ThermalPressure>> = (0..6).map(ThermalPressure::from_level).collect();
    assert_eq!(
        levels,
        [Some(ThermalPressure::Nominal), Some(ThermalPressure::Moderate), Some(ThermalPressure::Heavy), Some(ThermalPressure::Trapping), Some(ThermalPressure::Sleeping), None]
    );
    assert_eq!(ThermalPressure::from_level(u64::MAX), None);
    assert!(ThermalPressure::Nominal < ThermalPressure::Heavy);
    assert_eq!(ThermalPressure::Trapping.label(), "Critical");
}

/// A reading built without a source has no key and no vendor name.
#[test]
fn a_reading_without_a_source() {
    let t = TemperatureReading::new("SSD", SensorGroup::Storage, 37.25);
    assert_eq!((t.name.as_str(), t.group, t.celsius), ("SSD", SensorGroup::Storage, 37.25));
    assert!(t.key.is_empty() && t.vendor.is_none());
    let fan = FanReading { id: 0, rpm: 0.0, min_rpm: 2317.0, max_rpm: 7826.0, target_rpm: None, manual: false };
    assert_eq!(fan.clone(), fan);
}

//! The Sensors page's pure parts: how SMC values are decoded, how sensors are named, grouped,
//! sorted and told apart, which readings count as readings, and how they are written. The real
//! Mac is read in `smoke.rs`.

use std::cmp::Ordering::*;
use loop_core::time::due;
use loop_core::format::{temperature, temperature_tenths};
use loop_core::models::{FanReading, PortReading, SensorGroup, SensorSnapshot, TemperatureReading, ThermalPressure};
use loop_core::sensors::{
    decode_number, describe, describe_smc, drop_mirrors, feed_charger_port, four_cc, light_reading, lid_angle, natural_cmp, plain, plausible, reading_order, sensor_labels, smc_key_text,
    SensorScope,
};

#[test]
fn smc_values_decode_by_type_and_a_wrong_size_or_type_is_no_reading() {
    let flt = |v: f32| decode_number(four_cc("flt "), &v.to_le_bytes());
    assert_eq!((flt(19.3), flt(2317.0), flt(-12.5)), (Some(f64::from(19.3f32)), Some(2317.0), Some(-12.5)));
    for (code, bytes, want) in [
        ("ui8 ", &[2][..], Some(2.0)), ("ui16", &[0x05, 0xd3], Some(1491.0)), ("ui32", &[0, 0, 0x0e, 0x1d], Some(3613.0)), ("ui32", &[0, 0, 0xea, 0x60], Some(60000.0)),
        ("fpe2", &[0x1f, 0x41], Some(2000.25)), ("sp78", &[0x2d, 0x80], Some(45.5)), ("sp78", &[0xff, 0x00], Some(-1.0)),
        ("flt ", &[0, 0, 0x80], None), ("flt ", &[0, 0, 0x80, 0x3f, 0], None), ("flt ", &[], None), ("ui16", &[0x05], None), ("ui8 ", &[1, 2], None), ("ui32", &[0, 1], None),
        ("sp78", &[0x2d], None), ("ioft", &[0; 8], None), ("flag", &[1], None), ("ch8*", b"pd charger", None),
    ] {
        assert_eq!(decode_number(four_cc(code), bytes), want, "{code} {bytes:?}");
    }
    assert_eq!(((flt(f32::NAN), flt(f32::INFINITY)), (four_cc("flt "), four_cc("#KEY"))), ((None, None), (0x666c_7420, 0x234b_4559)));
    assert_eq!((smc_key_text(0x5450_3162).as_deref(), smc_key_text(four_cc("TG0B")).as_deref()), (Some("TP1b"), Some("TG0B")));
    assert_eq!((smc_key_text(four_cc("    ")), smc_key_text(0), smc_key_text(0x5450_310a)), (None, None, None));
}

#[test]
fn only_plausible_temperatures_lid_angles_and_light_readings_count() {
    assert!([0.01, 20.0, 45.27, 105.0, 129.99].into_iter().all(plausible));
    assert!(![0.0, -0.5, -9201.14, 130.0, 1e9, f64::NAN, f64::INFINITY, f64::NEG_INFINITY].into_iter().any(plausible));
    for (report, want) in [(&[1u8, 112, 0][..], Some(112.0)), (&[1, 0x68, 0x01, 0, 0, 0, 0, 0], Some(360.0)), (&[1, 0, 0], Some(0.0)), (&[1, 0x69, 0x01], None), (&[1, 112], None), (&[], None)] {
        assert_eq!(lid_angle(report), want, "{report:?}");
    }
    for ((lux, colour), want) in [
        ((264.4, 4300.0), (Some(264.4), Some(4300.0))), ((0.0, 4300.0), (Some(0.0), None)), ((0.99, 4300.0), (Some(0.99), None)), ((1.0, 1000.0), (Some(1.0), Some(1000.0))),
        ((500.0, 999.0), (Some(500.0), None)), ((500.0, 20_001.0), (Some(500.0), None)), ((500.0, f64::NAN), (Some(500.0), None)), ((-1.0, 4300.0), (None, None)),
        ((200_000.0, 4300.0), (None, None)), ((f64::NAN, 4300.0), (None, None)),
    ] {
        assert_eq!(light_reading(lux, colour), want, "{lux} {colour}");
    }
}

#[test]
fn hid_and_smc_sensors_are_named_and_grouped() {
    use SensorGroup::*;
    for (raw, want) in [
        ("PMU tdie6", Some(("Chip die 6", Cpu))), ("PMU tdie14", Some(("Chip die 14", Cpu))), ("PMU2 tdie3", Some(("Chip die 3", Cpu))), ("PMU tdie", Some(("Chip die", Cpu))),
        ("PMU2 tdev11", Some(("Power stage 11", Other))), ("NAND CH0 temp", Some(("SSD", Storage))), ("gas gauge battery", Some(("Battery gauge", Battery))), ("Battery", Some(("Battery", Battery))),
        ("GPU MTR Temp Sensor1", Some(("GPU 1", Gpu))), ("pACC MTR Temp Sensor2", Some(("Performance cores 2", Cpu))), ("eACC MTR Temp Sensor1", Some(("Efficiency cores 1", Cpu))),
        ("ANE MTR Temp Sensor1", Some(("ANE 1", Other))), ("SOC MTR Temp Sensor2", Some(("Chip 2", Cpu))), ("PMU tcal", None), ("PMU TCAL", None),
    ] {
        assert_eq!(describe(raw), want.map(|(n, g)| (n.to_string(), g)), "{raw}");
    }
    for (raw, want) in [("AIRFLOW", "Airflow"), ("Ambient MTR Temp Sensor3", "Ambient 3"), ("sensor", "Sensor"), ("TAOL", "TAOL"), ("ISP MTR Temp Sensor", "ISP"), ("AIRFLOW LEFT", "Airflow left"), ("skin_temp_sensor2", "Skin 2"), ("", "Sensor"), ("MTR Temp", "Sensor")] {
        assert_eq!(plain(raw), want, "{raw}");
    }
    for (key, want) in [
        ("Tp0C", Some(("CPU sensor Tp0C", Cpu))), ("Te05", Some(("CPU sensor Te05", Cpu))), ("Tm2n", Some(("CPU sensor Tm2n", Cpu))), ("Ts0a", Some(("CPU sensor Ts0a", Cpu))),
        ("Tg1Y", Some(("GPU sensor Tg1Y", Gpu))), ("TN00", Some(("SSD flash 1", Storage))), ("TN03", Some(("SSD flash 4", Storage))), ("TB0T", Some(("Battery 1", Battery))),
        ("TB2T", Some(("Battery 3", Battery))), ("TW0P", Some(("Wi-Fi module", Wireless))), ("TCHP", Some(("Charger", Charger))), ("Ts0P", Some(("Palm rest 1", Enclosure))),
        ("Ts1P", Some(("Palm rest 2", Enclosure))),
    ] {
        assert_eq!(describe_smc(key), want.map(|(n, g)| (n.to_string(), g)), "{key}");
    }
    for key in ["TPD0", "TPDX", "TRD5", "TUDf", "TVMX", "TVmS", "TR0Z", "TaLP", "TD00", "TH0x", "TfC0", "Tz11", "TG0B", "TN0n", "PSTR", "VD0R", "Tg", "Tpx0", "T", "", "Tp0C1"] {
        assert_eq!(describe_smc(key), None, "{key}");
    }
}

#[test]
fn labels_tell_every_service_apart_and_readings_fall_due_and_scopes_read_their_groups() {
    let found = [
        ("PMU tdie1", "Chip die 1", "TP1b"), ("PMU tdie10", "Chip die 10", "TPab"), ("PMU tdie1", "Chip die 1", "TP1b"), ("gas gauge battery", "Battery gauge", "TG0B"),
        ("gas gauge battery", "Battery gauge", "TG0V"), ("PMU tdie1", "Chip die 1", "TP1b"), ("NAND CH0 temp", "SSD", "TN0n"), ("Skin sensor", "Skin", ""), ("Skin sensor", "Skin", ""), ("Lone", "Lone", ""),
    ];
    assert_eq!(sensor_labels(&found), ["Chip die 1 · PMU 1", "Chip die 10", "Chip die 1 · PMU 2", "Battery gauge TG0B", "Battery gauge TG0V", "Chip die 1 · PMU 3", "SSD", "Skin (1)", "Skin (2)", "Lone"]);
    let mixed = [("gauge", "Gauge", "TG0B"), ("gauge", "Gauge", "TG0B"), ("gauge", "Gauge", "TG0C")];
    assert_eq!(sensor_labels(&mixed), ["Gauge TG0B (1)", "Gauge TG0B (2)", "Gauge TG0C"]);
    assert!(sensor_labels(&[]).is_empty());
    for (now, last, interval, want) in [(100.0, 99.0, 1.5, false), (100.0, 98.5, 1.5, true), (100.0, 90.0, 1.5, true), (100.0, 100.0, 0.0, true), (100.0, 3700.0, 1.5, true), (100.0, f64::NEG_INFINITY, 60.0, true)] {
        assert_eq!(due(now, last, interval), want, "{now} {last} {interval}");
    }
    for g in SensorGroup::ALL {
        assert!(SensorScope::All.reads(g));
        assert_eq!(SensorScope::Chip.reads(g), matches!(g, SensorGroup::Cpu | SensorGroup::Gpu | SensorGroup::Battery), "{g:?}");
    }
    assert_eq!(SensorScope::default(), SensorScope::Chip);
}

#[test]
fn names_sort_as_people_read_them_and_smc_keys_letter_by_letter_and_the_gauge_is_not_shown_twice() {
    for (a, b, want) in [
        ("Chip die 2", "Chip die 10", Less), ("Chip die 10", "Chip die 2", Greater), ("Chip die 10 · PMU 1", "Chip die 10 · PMU 2", Less), ("Chip die 9 · PMU 3", "Chip die 10 · PMU 1", Less),
        ("SSD flash 1", "SSD flash 1", Equal), ("Battery", "Battery 1", Less), ("", "A", Less), ("", "", Equal), ("Fan 007", "Fan 8", Less),
        ("x 99999999999999999999 y", "x 100000000000000000000 y", Less),
    ] {
        assert_eq!(natural_cmp(a, b), want, "{a} / {b}");
    }
    let smc = |key: &str| TemperatureReading { key: key.into(), ..TemperatureReading::new(format!("CPU sensor {key}"), SensorGroup::Cpu, 40.0) };
    let hid = |name: &str, key: &str| TemperatureReading { key: key.into(), vendor: Some("PMU".into()), ..TemperatureReading::new(name, SensorGroup::Cpu, 40.0) };
    assert_eq!((reading_order(&smc("Tm04"), &smc("Tm2n")), reading_order(&smc("Tm0C"), &smc("Tm08")), reading_order(&smc("Tm2T"), &smc("Tm2j")), reading_order(&smc("Tp0C"), &smc("Tp0C"))), (Less, Greater, Less, Equal));
    assert_eq!(reading_order(&smc("Tp00"), &hid("Chip die 1 · PMU 1", "TP1b")), Less);
    assert_eq!(reading_order(&hid("Chip die 2 · PMU 1", "TP2b"), &hid("Chip die 10 · PMU 1", "TPab")), Less);

    let gauge = |key: &str| TemperatureReading { key: key.into(), vendor: Some("gas gauge battery".into()), ..TemperatureReading::new(format!("Battery gauge {key}"), SensorGroup::Battery, 32.6) };
    let battery = |key: &str, name: &str| TemperatureReading { key: key.into(), ..TemperatureReading::new(name, SensorGroup::Battery, 32.6) };
    let mut t = vec![gauge("TG0B"), gauge("TG1B"), gauge("TG2B"), gauge("TG0V"), gauge("TG0C"), battery("TB0T", "Battery 1"), battery("TB2T", "Battery 3")];
    drop_mirrors(&mut t);
    assert_eq!(t.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), ["TG1B", "TG0V", "TG0C", "TB0T", "TB2T"]);
    let mut only_hid = vec![gauge("TG0B"), gauge("TG1B")];
    drop_mirrors(&mut only_hid);
    assert_eq!(only_hid.len(), 2);
}

#[test]
fn the_headline_is_the_chip_the_charger_feeds_one_port_and_a_reading_without_a_source_has_no_key() {
    let mut s = SensorSnapshot {
        temperatures: vec![
            TemperatureReading::new("Chip die 1 · PMU 1", SensorGroup::Cpu, 41.0),
            TemperatureReading::new("GPU sensor Tg0C", SensorGroup::Gpu, 44.5),
            TemperatureReading::new("Charger", SensorGroup::Charger, 52.0),
        ],
        ..Default::default()
    };
    assert_eq!((s.hottest().unwrap().name.as_str(), s.chip_count()), ("GPU sensor Tg0C", 2));
    s.temperatures.retain(|t| !t.group.is_chip());
    assert_eq!((s.hottest().unwrap().name.as_str(), s.chip_count()), ("Charger", 1));
    s.temperatures.clear();
    assert!(s.hottest().is_none() && s.chip_count() == 0);

    let port = |id, volts, amps| PortReading { id, partner: None, volts, amps };
    let mut ports = vec![port(1, 5.22, 0.02), port(2, 0.0, 0.0), port(3, 0.0, 0.0)];
    feed_charger_port(&mut ports, &[false, true, false], 19.3, 2.99);
    assert_eq!((ports[1].volts, ports[1].amps, ports[0].volts, ports[2].volts), (19.3, 2.99, 5.22, 0.0));
    assert!((ports[1].watts() - 57.707).abs() < 1e-9);
    for (flags, volts) in [([false, true, true], 19.3), ([false, true, false], 0.4), ([true, false, false], 19.3)] {
        let mut ports = vec![port(1, 5.22, 0.02), port(2, 0.0, 0.0), port(3, 0.0, 0.0)];
        feed_charger_port(&mut ports, &flags, volts, 2.99);
        assert_eq!((ports[0].volts, ports[1].volts, ports[2].volts), (5.22, 0.0, 0.0), "{flags:?} {volts}");
    }
    assert!(port(1, 0.5, 0.0).is_live() && !port(1, 0.49, 1.0).is_live());

    let t = TemperatureReading::new("SSD", SensorGroup::Storage, 37.25);
    assert_eq!((t.name.as_str(), t.group, t.celsius), ("SSD", SensorGroup::Storage, 37.25));
    assert!(t.key.is_empty() && t.vendor.is_none());
    let fan = FanReading { id: 0, rpm: 0.0, min_rpm: 2317.0, max_rpm: 7826.0, target_rpm: None, manual: false };
    assert_eq!(fan.clone(), fan);
}

#[test]
fn temperatures_are_written_to_a_tenth_or_whole_and_pressure_levels_are_the_systems() {
    for (c, f, want) in [(44.85, false, "44.9°C"), (44.84, false, "44.8°C"), (100.0, false, "100.0°C"), (37.0, true, "98.6°F"), (-0.04, false, "0.0°C"), (-17.79, true, "0.0°F"), (44.95, false, "45.0°C"), (f64::NAN, false, "—"), (f64::INFINITY, true, "—")] {
        assert_eq!(temperature_tenths(c, f), want, "{c}");
    }
    assert_eq!((temperature(44.5, false), temperature(37.0, true)), ("45°C".to_string(), "99°F".to_string()));
    let levels: Vec<_> = (0..6).map(ThermalPressure::from_level).collect();
    assert_eq!(levels, [Some(ThermalPressure::Nominal), Some(ThermalPressure::Moderate), Some(ThermalPressure::Heavy), Some(ThermalPressure::Trapping), Some(ThermalPressure::Sleeping), None]);
    assert!(ThermalPressure::from_level(u64::MAX).is_none() && ThermalPressure::Nominal < ThermalPressure::Heavy && ThermalPressure::Trapping.label() == "Critical");
}

use super::*;

fn reading(name: &str, celsius: f64) -> TemperatureReading {
    TemperatureReading::new(name, SensorGroup::Cpu, celsius)
}

fn fan(rpm: f64, max: f64) -> FanReading {
    FanReading { id: 0, rpm, min_rpm: 2317.0, max_rpm: max, target_rpm: None, manual: false }
}

/// A group's figures: its coolest, mean and hottest now.
#[test]
fn a_group_spreads_from_its_coolest_to_its_hottest() {
    let (a, b, c) = (reading("a", 40.0), reading("b", 50.0), reading("c", 45.0));
    assert_eq!(Heat::of(&[&a, &b, &c]), Heat { coolest: 40.0, mean: 45.0, hottest: 50.0 });
    assert_eq!(Heat::of(&[&b]), Heat { coolest: 50.0, mean: 50.0, hottest: 50.0 });
    assert!(Heat::of(&[]).hottest.is_nan());
}

/// Every group with readings, in the page's order, each sensor once.
#[test]
fn groups_keep_every_sensor_once_in_order() {
    let mut s = SensorSnapshot::default();
    for (name, group) in [("Charger", SensorGroup::Charger), ("Chip die 1", SensorGroup::Cpu), ("SSD", SensorGroup::Storage), ("Chip die 2", SensorGroup::Cpu)] {
        s.temperatures.push(TemperatureReading::new(name, group, 40.0));
    }
    s.temperatures.push(TemperatureReading::own("SSD", SensorGroup::Storage, 35.0));
    let groups = sensor_groups(&s);
    let shape: Vec<(SensorGroup, Vec<&str>)> = groups.iter().map(|(g, r)| (*g, r.iter().map(|t| t.name.as_str()).collect())).collect();
    assert_eq!(shape, [(SensorGroup::Cpu, vec!["Chip die 1", "Chip die 2"]), (SensorGroup::Storage, vec!["SSD", "SSD"]), (SensorGroup::Charger, vec!["Charger"])]);
    assert!(sensor_groups(&SensorSnapshot::default()).is_empty());
}

/// A part's own reading is the row's figure, beside the group's sensors, which still count.
#[test]
fn a_groups_own_reading_is_its_figure() {
    let t = |c: f64| format!("{c}");
    let (a, b) = (TemperatureReading::new("NAND CH0", SensorGroup::Storage, 50.0), TemperatureReading::new("NAND CH1", SensorGroup::Storage, 40.0));
    let own = TemperatureReading::own("SSD", SensorGroup::Storage, 35.0);
    assert_eq!(group_summary("SSD", &[&a, &b, &own], &t), ("3 sensors".into(), "Coolest 40, average 45".into(), 35.0));
    assert_eq!(group_summary("SSD", &[&a, &b], &t), ("2 sensors".into(), "Coolest 40, average 45".into(), 50.0));
    assert_eq!(group_summary("SSD", &[&a, &own], &t), ("2 sensors".into(), "NAND CH0".into(), 35.0));
    assert_eq!(group_summary("SSD", &[&own], &t), ("1 sensor".into(), String::new(), 35.0));
    let c = TemperatureReading::new("NAND CH2", SensorGroup::Storage, 50.0);
    assert_eq!(group_summary("SSD", &[&a, &c], &t).1, "All 2 sensors read the same");
    let d = TemperatureReading::new("NAND CH3", SensorGroup::Storage, 45.0);
    assert_eq!(group_summary("SSD", &[&b, &c, &d], &t).1, "Coolest 40, average 45");
    let whole = |c: f64| format!("{c:.0}");
    let warm = TemperatureReading::new("NAND CH4", SensorGroup::Storage, 46.0);
    let hot: Vec<&TemperatureReading> = std::iter::repeat_n(&a, 9).chain([&warm]).collect();
    assert_eq!(group_summary("SSD", &hot, &whole).1, "Coolest 46");
}

/// A row's needle is the group's figure, and its ticks are every one of its readings.
#[test]
fn a_groups_row_carries_every_reading() {
    let (a, b) = (reading("CPU die 1", 48.0), reading("CPU die 2", 61.5));
    let scale = Scale { range: (20.0, 100.0), ink: &heat_color, tip: &|_, _| String::new() };
    let row = group_row(SensorGroup::Cpu, &[&a, &b], false, scale);
    assert_eq!((row.name, row.aside.as_deref()), ("CPU", Some("2 sensors")));
    let [Trail::Spread(s), Trail::Text(value, ..)] = &row.cells[..] else { panic!("a spread and a figure") };
    assert_eq!((value.as_str(), &s.values, s.needle), ("61.5°C", &vec![48.0, 61.5], Some(61.5)));
}

/// A tick names the sensors on it, hottest first, and counts the rest.
#[test]
fn a_tick_names_its_sensors_hottest_first() {
    let r: Vec<TemperatureReading> = [40.1, 40.6, 40.3, 40.9, 52.0].iter().enumerate().map(|(i, c)| reading(&format!("die {i}"), *c)).collect();
    let refs: Vec<&TemperatureReading> = r.iter().collect();
    assert_eq!(tick_tip(&refs, 40.0, 41.0, false), "die 3 at 40.9°C, die 1 at 40.6°C, die 2 at 40.3°C and 1 more");
    assert_eq!(tick_tip(&refs, 51.5, 52.5, false), "die 4 at 52.0°C");
    assert_eq!(tick_tip(&refs[..2], 40.0, 41.0, false), "die 1 at 40.6°C and die 0 at 40.1°C");
}

/// The sheet says macOS's pressure when it publishes one, else its thermal state, each a step
/// of the ladder and a state's colour.
#[test]
fn the_heat_is_macos_own_word() {
    let mut s = SensorSnapshot::default();
    assert_eq!(pressure(&s), ("Thermal state", "Nominal", 2, role::HEALTHY));
    s.thermal = ThermalLevel::Serious;
    assert_eq!(pressure(&s), ("Thermal state", "Serious", 8, role::ERROR));
    s.pressure = Some(ThermalPressure::Moderate);
    assert_eq!(pressure(&s), ("Thermal pressure", "Moderate", 5, role::WARNING));
    s.pressure = Some(ThermalPressure::Trapping);
    assert_eq!(pressure(&s).1, "Critical");
}

/// A fan's dial: lit from its slowest running speed to its top, at least a tick while it turns,
/// dark when stopped, unlit with no range; mint until past the load warning.
#[test]
fn a_fan_dial_spans_its_speed_range() {
    let turning = fan_dial(&fan(4000.0, 7826.0));
    assert!((turning.fraction.unwrap() - (4000.0 - 2317.0) / (7826.0 - 2317.0)).abs() < 1e-9);
    assert_eq!(turning.figure, vec![("4,000".to_string(), "rpm".to_string())]);
    assert_eq!(turning.ends, ("2,317".to_string(), "7,826".to_string()));
    assert_eq!(turning.ink, role::HEALTHY);
    assert_eq!(turning.tip.as_deref(), Some("51% of its top speed"));
    assert_eq!(fan_dial(&fan(2317.0, 7826.0)).fraction, Some(0.01));
    let stopped = fan_dial(&fan(0.0, 7826.0));
    assert_eq!((stopped.fraction, stopped.figure[0].0.as_str(), stopped.ink), (Some(0.0), "Off", palette::GRAY_8));
    let unknown = fan_dial(&fan(1800.0, 0.0));
    assert_eq!((unknown.fraction, unknown.ends.0.as_str()), (None, ""));
    assert_ne!(fan_dial(&fan(7800.0, 7826.0)).ink, role::HEALTHY);
    assert_eq!(fan_dial(&FanReading { manual: true, target_rpm: Some(3000.0), ..fan(0.0, 7826.0) }).tip.as_deref(), Some("Target speed 3,000 rpm. Under manual control"));
}

#[test]
fn light_is_written_as_finely_as_it_matters() {
    let pair = |n: &str, u: &str| (n.to_string(), u.to_string());
    assert_eq!(light_figure(264.4, Some(4304.0)), vec![pair("264", "lux"), pair("4,300", "K")]);
    assert_eq!(light_figure(0.0, None), vec![pair("0.0", "lux")]);
    assert_eq!(light_figure(9.94, None), vec![pair("9.9", "lux")]);
    assert_eq!(light_figure(12_345.6, Some(6505.0)), vec![pair("12,346", "lux"), pair("6,510", "K")]);
}

/// The lid and light are shown only when read.
#[test]
fn surroundings_appear_only_when_read() {
    let mut s = SensorSnapshot::default();
    assert!(surroundings(&s).is_empty());
    s.lid_angle = Some(112.4);
    s.ambient_lux = Some(264.4);
    let names: Vec<(String, String)> = surroundings(&s).into_iter().map(|c| (c.label, c.figure[0].0.clone())).collect();
    assert_eq!(names, [("Lid angle".to_string(), "112°".to_string()), ("Ambient light".to_string(), "264".to_string())]);
}

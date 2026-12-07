//! Development aid, debug builds only: the Sensors page drawn from made-up readings, so states this
//! Mac is rarely in can be checked. `--snapshot <folder> --only sensors --sensors-case <case>`,
//! where case is `hot` (the chip near its limit, macOS holding it back, the fans near the top, one
//! under manual control), `fanless` (this Mac's sensors with no fans, lid or light sensor),
//! `bare` (no readings at all), `long` (long sensor names, three fans, every group open) or `open`
//! (this Mac's sensors with every group open).

use std::sync::Mutex;
use loop_core::models::{FanReading, SensorGroup, SensorSnapshot, TemperatureReading, ThermalLevel, ThermalPressure};

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *loop_core::sys::lock(&CASE) = Some(name.to_string());
}

fn case() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    loop_core::sys::lock(&CASE).clone()
}

/// Whether every group is drawn open.
pub fn all_open() -> bool {
    matches!(case().as_deref(), Some("long" | "open"))
}

/// Whether the case has no readings over the range, so the chart shows its empty state.
pub fn no_history() -> bool {
    case().as_deref() == Some("bare")
}

/// The made-up readings asked for, in a debug build, from this Mac's own.
pub fn sensors(real: &SensorSnapshot) -> Option<SensorSnapshot> {
    match case()?.as_str() {
        "hot" => Some(hot(real)),
        "fanless" => Some(SensorSnapshot { fans: Vec::new(), lid_angle: None, ambient_lux: None, light_kelvin: None, ..real.clone() }),
        "bare" => Some(SensorSnapshot::default()),
        "long" => Some(long()),
        _ => None,
    }
}

fn fan(id: usize, rpm: f64, manual: bool) -> FanReading {
    FanReading { id, rpm, min_rpm: 2317.0, max_rpm: 7826.0, target_rpm: Some(rpm + 40.0), manual }
}

/// This Mac's sensors run hot: the chip past 95°C, the rest warmed with it.
fn hot(real: &SensorSnapshot) -> SensorSnapshot {
    let mut s = real.clone();
    for t in &mut s.temperatures {
        t.celsius = if t.group.is_chip() { t.celsius + 48.0 } else { t.celsius + 18.0 };
    }
    s.thermal = ThermalLevel::Serious;
    s.pressure = Some(ThermalPressure::Heavy);
    s.fans = vec![fan(0, 7480.0, false), fan(1, 6910.0, true)];
    s
}

/// Sensors with long names in a few groups, three fans (one of them stopped), the lid and light.
fn long() -> SensorSnapshot {
    let mut temperatures = Vec::new();
    for i in 0..14 {
        temperatures.push(TemperatureReading::new(format!("Performance cluster 1 core {i} die"), SensorGroup::Cpu, 52.0 + (i as f64 * 1.7) % 19.0));
    }
    for i in 0..6 {
        temperatures.push(TemperatureReading::new(format!("Graphics processor cluster {i} hotspot"), SensorGroup::Gpu, 46.0 + i as f64 * 2.3));
    }
    temperatures.push(TemperatureReading::new("NAND flash controller channel 0", SensorGroup::Storage, 41.0));
    temperatures.push(TemperatureReading::own("SSD", SensorGroup::Storage, 38.0));
    temperatures.push(TemperatureReading::new("Thunderbolt and USB-C power delivery controller", SensorGroup::Charger, 44.5));
    temperatures.push(TemperatureReading::new("Left palm rest", SensorGroup::Enclosure, 29.1));
    temperatures.push(TemperatureReading::new("Right palm rest", SensorGroup::Enclosure, 30.4));
    SensorSnapshot {
        temperatures,
        fans: vec![fan(0, 2420.0, false), fan(1, 0.0, false), FanReading { id: 2, rpm: 1800.0, min_rpm: 0.0, max_rpm: 0.0, target_rpm: None, manual: false }],
        thermal: ThermalLevel::Fair,
        pressure: Some(ThermalPressure::Moderate),
        lid_angle: Some(112.4),
        ambient_lux: Some(264.4),
        light_kelvin: Some(4304.0),
        ..SensorSnapshot::default()
    }
}

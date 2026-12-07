//! Development aid, debug builds only: the Power page drawn from a made-up battery, so states this
//! Mac is rarely in can be checked. `--snapshot <folder> --only power --power-case <case>`,
//! where case is `unplugged` (on battery, drawing 9 W), `low` (unplugged and nearly flat) or
//! `desktop` (no battery, the Mac drawing 14 W).

use std::sync::Mutex;
use loop_core::models::BatterySnapshot;

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *loop_core::sys::lock(&CASE) = Some(name.to_string());
}

/// The made-up battery asked for, in a debug build, made from this Mac's own reading.
pub fn battery(real: &BatterySnapshot) -> Option<BatterySnapshot> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let name = loop_core::sys::lock(&CASE).clone()?;
    if name == "desktop" {
        return Some(BatterySnapshot { system_power: Some(14.2), ..Default::default() });
    }
    let mut b = real.clone();
    (b.present, b.on_ac, b.is_charging, b.fully_charged, b.minutes_remaining, b.adapter_watts, b.amperage) = (true, false, false, false, Some(312), None, -0.79);
    if let Some(d) = b.detail.as_mut() {
        (d.input_watts, d.adapter, d.mac_watts, d.battery_watts) = (None, None, Some(9.3), Some(-9.3));
    }
    match name.as_str() {
        "unplugged" => {}
        "low" => (b.percent, b.minutes_remaining) = (8, Some(14)),
        _ => return None,
    }
    Some(b)
}

//! Development aid, debug builds only: the GPU page drawn from a made-up reading, so states this
//! Mac is rarely in can be checked. `--snapshot <folder> --only gpu --gpu-case
//! <busy|off|unread>`.

use super::Reading;
use std::sync::Mutex;
use loop_core::models::{GpuSnapshot, GpuStates};

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *loop_core::sys::lock(&CASE) = Some(name.to_string());
}

/// The made-up reading asked for, in a debug build.
pub fn gpu() -> Option<Reading> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let name = loop_core::sys::lock(&CASE).clone()?;
    match name.as_str() {
        "busy" => Some(busy()),
        "off" => Some(off()),
        "unread" => Some(Reading { gpu: GpuSnapshot { available: true, ..Default::default() }, hottest: None }),
        _ => None,
    }
}

/// The DVFS states of an M-series GPU, in megahertz.
const SPEEDS: [f64; 10] = [338.0, 618.0, 796.0, 924.0, 952.0, 1056.0, 1062.0, 1182.0, 1312.0, 1398.0];

/// A GPU working hard and hot: on nearly all the time, most of it near its top speed, held down
/// by heat now and then, with a restart behind it.
fn busy() -> Reading {
    let shares = [0.02, 0.01, 0.03, 0.02, 0.0, 0.06, 0.04, 0.12, 0.28, 0.38];
    let speeds = SPEEDS.iter().zip(shares).filter(|(_, s)| *s > 0.0).map(|(m, s)| (*m, s)).collect();
    let states = GpuStates { seconds: 1.0, on: 0.96, speeds, max_mhz: Some(1398.0), thermal_limit: Some(0.084), power_limit: Some(0.012) };
    let gpu = GpuSnapshot { utilization: 0.873, memory_in_use: 6_442_450_944, memory_allocated: 9_663_676_416, restarts: 1, available: true, states: Some(states), power: Some(14.62) };
    Reading { gpu, hottest: Some(78.4) }
}

/// A GPU asleep through the whole sample.
fn off() -> Reading {
    let states = GpuStates { seconds: 1.0, on: 0.0, speeds: Vec::new(), max_mhz: Some(1398.0), thermal_limit: Some(0.0), power_limit: Some(0.0) };
    let gpu = GpuSnapshot { utilization: 0.0, memory_in_use: 41_943_040, memory_allocated: 402_653_184, available: true, states: Some(states), power: Some(0.0), ..Default::default() };
    Reading { gpu, hottest: Some(36.1) }
}

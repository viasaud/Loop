//! The graphics processor: what the driver says about its memory, and how `IOReport`'s counts of
//! its states become a sample's clock, powered-on time and limits.
//!
//! How busy the GPU is comes from neither: it is the processes' own GPU time, summed by the
//! process sampler (`ProcessSnapshot::gpu_busy`). The driver's "Device Utilization %" is a whole
//! percent caught at one instant; read once a second it says 0 most of the time while the apps
//! add up to several percent.

use crate::cf::DictExt;
use crate::models::{GpuSnapshot, GpuStates};
use crate::sys::ioreg;

/// Reads the accelerator's statistics: its memory and how often the driver has restarted it.
#[derive(Default)]
pub struct GpuSampler;

impl GpuSampler {
    pub fn sample(&self) -> GpuSnapshot {
        let mut snapshot = GpuSnapshot::default();
        // Apple silicon has one accelerator (P4).
        ioreg::for_each("IOAccelerator", |entry| {
            if snapshot.available {
                return;
            }
            let Some(stats) = ioreg::property(entry, "PerformanceStatistics") else { return };
            let Some(stats) = stats.as_dict() else { return };
            snapshot.available = true;
            snapshot.memory_in_use = stats.u64("In use system memory").unwrap_or(0);
            snapshot.memory_allocated = stats.u64("Alloc system memory").unwrap_or(0);
            snapshot.restarts = stats.u64("recoveryCount").unwrap_or(0);
        });
        snapshot
    }
}

/// The state tables `IOReport` and the power manager give for one GPU sample; see [`states`].
#[derive(Clone, Copy)]
pub struct GpuTables<'a> {
    pub performance: &'a [(String, f64)],
    pub speeds: &'a [f64],
    pub controller: &'a [(String, f64)],
    pub thermal: &'a [(String, f64)],
}

/// A sample's GPU states from `IOReport`'s residencies, each a count of ticks, `ticks_per_second`
/// of them a second (the channel's unit, "24Mticks"). The sample's length is the ticks it
/// counted, which time it exactly; `seconds`, the caller's clock, only stands in when the unit
/// can't be read. The states:
/// - `performance`: the GPU's performance states (`GPUPH`), "OFF" first, then P1, P2 and up;
/// - `speeds`: the power manager's speed table, megahertz from slowest, one per state above OFF
///   (a table shorter than the states puts the last states at its top speed);
/// - `controller`: the power controller's states (`PWRCTRL`), why the clock is where it is;
/// - `thermal`: the clock cap the thermal controller set (`GPU_CLTM`), "`NO_CLTM`" when none.
///
/// Speeds that share a megahertz figure are counted as one.
pub fn states(seconds: f64, ticks_per_second: Option<f64>, tables: GpuTables) -> Option<GpuStates> {
    let GpuTables { performance, speeds, controller, thermal } = tables;
    let total: f64 = performance.iter().map(|s| s.1).sum();
    if total <= 0.0 || speeds.is_empty() {
        return None;
    }
    let seconds = ticks_per_second.map_or(seconds, |t| total / t);
    let mut at: Vec<(f64, f64)> = Vec::new();
    let mut off = 0.0;
    let mut index = 0;
    for (name, ticks) in performance {
        if is_off(name) {
            off += ticks;
            continue;
        }
        let mhz = speeds[index.min(speeds.len() - 1)];
        index += 1;
        if *ticks <= 0.0 {
            continue;
        }
        match at.iter_mut().find(|(m, _)| *m == mhz) {
            Some(slot) => slot.1 += ticks / total,
            None => at.push((mhz, ticks / total)),
        }
    }
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    let share_of = |states: &[(String, f64)], pick: &dyn Fn(&str) -> bool| {
        let all: f64 = states.iter().map(|s| s.1).sum();
        (all > 0.0).then(|| states.iter().filter(|(n, _)| pick(n)).map(|s| s.1).sum::<f64>() / all)
    };
    Some(GpuStates {
        seconds,
        on: (1.0 - off / total).clamp(0.0, 1.0),
        speeds: at,
        max_mhz: speeds.last().copied(),
        thermal_limit: share_of(thermal, &|n| n != "NO_CLTM" && !is_off(n)),
        power_limit: share_of(controller, &|n| matches!(n, "POWER" | "PWR_ZONE" | "PPMLIMIT" | "PPMTARGE")),
    })
}

/// A state in which the part is powered off or idle.
fn is_off(name: &str) -> bool {
    matches!(name, "OFF" | "IDLE" | "DOWN" | "IDLE_OFF")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(pairs: &[(&str, f64)]) -> Vec<(String, f64)> {
        pairs.iter().map(|(n, t)| (n.to_string(), *t)).collect()
    }

    #[test]
    fn states_split_the_sample_by_speed() {
        // Off three quarters of the time, a quarter at the lowest speed and at the top.
        let perf = named(&[("OFF", 750.0), ("P1", 150.0), ("P2", 0.0), ("P3", 100.0)]);
        let s = states(1.0, None, GpuTables { performance: &perf, speeds: &[338.0, 486.0, 636.0], controller: &[], thermal: &[] }).unwrap();
        assert!((s.on - 0.25).abs() < 1e-12);
        assert_eq!(s.speeds, vec![(338.0, 0.15), (636.0, 0.1)]);
        assert!((s.mhz().unwrap() - (338.0 * 0.15 + 636.0 * 0.1) / 0.25).abs() < 1e-9);
        assert_eq!(s.thermal_limit, None);
    }

    #[test]
    fn states_past_the_table_run_at_its_top_speed() {
        let perf = named(&[("OFF", 0.0), ("P1", 0.0), ("P2", 50.0), ("P3", 50.0)]);
        let s = states(1.0, None, GpuTables { performance: &perf, speeds: &[338.0, 1620.0], controller: &[], thermal: &[] }).unwrap();
        assert_eq!(s.speeds, vec![(1620.0, 1.0)]);
        assert_eq!(s.max_mhz, Some(1620.0));
    }

    #[test]
    fn a_gpu_off_all_sample_has_no_clock() {
        let s = states(1.0, None, GpuTables { performance: &named(&[("OFF", 100.0), ("P1", 0.0)]), speeds: &[338.0], controller: &[], thermal: &[] }).unwrap();
        assert_eq!(s.on, 0.0);
        assert_eq!(s.mhz(), None);
    }

    #[test]
    fn limits_are_shares_of_the_whole_sample() {
        let perf = named(&[("OFF", 50.0), ("P1", 50.0)]);
        let controller = named(&[("IDLE_OFF", 50.0), ("PERF", 30.0), ("POWER", 15.0), ("PPMLIMIT", 5.0)]);
        let thermal = named(&[("OFF", 0.0), ("P1", 10.0), ("NO_CLTM", 90.0)]);
        let s = states(1.0, None, GpuTables { performance: &perf, speeds: &[338.0], controller: &controller, thermal: &thermal }).unwrap();
        assert!((s.power_limit.unwrap() - 0.2).abs() < 1e-12);
        assert!((s.thermal_limit.unwrap() - 0.1).abs() < 1e-12);
    }

    #[test]
    fn the_sample_is_as_long_as_the_ticks_it_counted() {
        // 24 MHz ticks: 30 million of them are 1.25 s, whatever the caller's clock said.
        let perf = named(&[("OFF", 24e6), ("P1", 6e6)]);
        let s = states(1.31, Some(24e6), GpuTables { performance: &perf, speeds: &[338.0], controller: &[], thermal: &[] }).unwrap();
        assert!((s.seconds - 1.25).abs() < 1e-12);
        assert!((s.on - 0.2).abs() < 1e-12);
        // Without the unit, the caller's clock stands in.
        assert_eq!(states(1.31, None, GpuTables { performance: &perf, speeds: &[338.0], controller: &[], thermal: &[] }).unwrap().seconds, 1.31);
    }

    #[test]
    fn no_ticks_or_no_table_reads_nothing() {
        assert_eq!(states(1.0, None, GpuTables { performance: &named(&[("OFF", 0.0)]), speeds: &[338.0], controller: &[], thermal: &[] }), None);
        assert_eq!(states(1.0, None, GpuTables { performance: &named(&[("OFF", 5.0), ("P1", 5.0)]), speeds: &[], controller: &[], thermal: &[] }), None);
    }
}

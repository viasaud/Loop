//! The GPU's readings on this Mac, checked against each other: what the page shows must add up,
//! whatever the GPU happens to be doing while the tests run. Each test waits about a second
//! between two readings, the app's own pace, and loads nothing.

use std::collections::HashMap;
use std::time::Duration;
use velm_core::gpu::GpuSampler;
use velm_core::ioreport::{ChipPart, ChipSampler};
use velm_core::processes::ProcessSampler;
use velm_core::sys;

fn second() {
    std::thread::sleep(Duration::from_secs(1));
}

/// The page's figure is the apps' GPU time added up: every process's share, summed, is the
/// GPU's busy share to the last bit a float can hold.
#[test]
fn the_gpu_is_exactly_as_busy_as_its_processes_add_up_to() {
    let mut sampler = ProcessSampler::default();
    let first = sys::now();
    sampler.sample(0.0, first, &HashMap::new()).expect("process list");
    second();
    let now = sys::now();
    let snapshot = sampler.sample(now - first, now, &HashMap::new()).expect("process list");
    let busy = snapshot.gpu_busy.expect("a second reading tells how busy the GPU was");
    assert!((0.0..=1.0).contains(&busy), "busy {busy}");
    let shares: Vec<f64> = snapshot.processes.iter().map(|p| p.gpu).filter(|&g| g > 0.0).collect();
    // A process past 100% is cut to 100 and the whole to 1, so only an uncut reading adds up.
    if shares.iter().all(|&g| g < 100.0) && busy < 1.0 {
        let sum: f64 = shares.iter().sum::<f64>() / 100.0;
        assert!((sum - busy).abs() < 1e-12, "processes add up to {sum}, GPU busy {busy}");
    }
    // The apps are their processes grouped: no GPU time is lost or counted twice on the way.
    let apps: f64 = snapshot.apps.iter().map(|a| a.gpu).sum::<f64>() / 100.0;
    if snapshot.apps.iter().all(|a| a.gpu < 100.0) && busy < 1.0 {
        assert!((apps - busy).abs() < 1e-9, "apps add up to {apps}, GPU busy {busy}");
    }
    // WindowServer draws the screen, so the driver has GPU time for it.
    assert!(snapshot.processes.iter().any(|p| p.name == "WindowServer"), "WindowServer is listed");
}

/// IOReport's states cover the whole sample: off plus every speed is all of it, and every speed
/// is one the GPU can run at.
#[test]
fn the_gpu_s_states_cover_the_whole_sample() {
    let mut chip = ChipSampler::new();
    let first = sys::now();
    assert!(chip.sample(first, 15.0, ChipPart::Gpu).is_none(), "a first reading only starts the count");
    second();
    let now = sys::now();
    let reading = chip.sample(now, 15.0, ChipPart::Gpu).expect("a second reading");
    let s = reading.gpu.expect("the GPU's performance states");
    // The ticks time the sample; the first window also took in setting up the subscription.
    assert!(s.seconds > 0.5 && s.seconds <= now - first, "sample {:.4} s", s.seconds);
    assert!((0.0..=1.0).contains(&s.on), "powered on {}", s.on);
    let running: f64 = s.speeds.iter().map(|x| x.1).sum();
    assert!((running - s.on).abs() < 1e-12, "speeds add up to {running}, powered on {}", s.on);
    let top = s.max_mhz.expect("a top speed");
    assert!((300.0..=3000.0).contains(&top), "top speed {top} MHz");
    let mut last = 0.0;
    for &(mhz, share) in &s.speeds {
        assert!(mhz > last && mhz <= top, "speeds slowest first, none past the top: {:?}", s.speeds);
        assert!(share > 0.0, "a speed it never ran at is left out");
        last = mhz;
    }
    if let Some(mhz) = s.mhz() {
        let slowest = s.speeds[0].0;
        assert!((slowest..=top).contains(&mhz), "average clock {mhz} MHz");
    }
    for limit in [s.thermal_limit, s.power_limit].into_iter().flatten() {
        assert!((0.0..=1.0).contains(&limit), "limit {limit}");
    }
    if let Some(watts) = reading.gpu_power {
        // A Mac's GPU draws from nothing to a few tens of watts.
        assert!((0.0..100.0).contains(&watts), "GPU power {watts} W");
    }
}

/// The accelerator's own figures: memory in use within what is allocated.
#[test]
fn the_accelerator_describes_its_memory() {
    let g = GpuSampler.sample();
    assert!(g.available, "an Apple silicon Mac has a GPU");
    assert!(g.memory_allocated > 0 && g.memory_in_use <= g.memory_allocated, "in use {} of {}", g.memory_in_use, g.memory_allocated);
}

/// The GPU's states keep time with the clock: each sample's ticks cover the time between its
/// two reads to the millisecond. A channel brought up to date only when the GPU changes state
/// (as the CPU cores' are, PITFALLS) would cover a stretch that ends early or late.
#[test]
fn the_gpu_s_counts_keep_time_with_the_clock() {
    let mut chip = ChipSampler::new();
    chip.sample(sys::now(), 15.0, ChipPart::Gpu);
    // The first window takes in setting up the subscription; time from a read, not before it.
    second();
    let mut then = sys::now();
    chip.sample(then, 15.0, ChipPart::Gpu).expect("a second reading");
    for _ in 0..3 {
        second();
        let now = sys::now();
        let s = chip.sample(now, 15.0, ChipPart::Gpu).and_then(|r| r.gpu).expect("the GPU's states");
        assert!((s.seconds - (now - then)).abs() < 0.005, "ticks cover {:.4} s of {:.4} s", s.seconds, now - then);
        then = now;
    }
}

/// Two sources that know nothing of each other: the apps' GPU time from the driver, and the
/// time the GPU was powered on from its power controller. The GPU can't work while it is off,
/// so over the same second the apps' time never passes the powered-on time.
#[test]
fn the_apps_never_kept_the_gpu_busier_than_it_was_on() {
    let mut chip = ChipSampler::new();
    chip.sample(sys::now(), 15.0, ChipPart::Gpu);
    let mut used: u64 = velm_core::gputime::per_process().values().sum();
    let mut read = sys::now();
    for _ in 0..3 {
        second();
        let on = chip.sample(sys::now(), 15.0, ChipPart::Gpu).and_then(|r| r.gpu).expect("the GPU's states").on;
        let now_used: u64 = velm_core::gputime::per_process().values().sum();
        let now = sys::now();
        let busy = (now_used.saturating_sub(used) as f64 / ((now - read) * 1e9)).min(1.0);
        // Two reads a fraction of a millisecond apart, so a little slack.
        assert!(busy <= on + 0.02, "apps {:.2}% busy, GPU on {:.2}%", busy * 100.0, on * 100.0);
        (used, read) = (now_used, now);
    }
}

/// The whole sampler, as the app runs it: the GPU's figure is the processes' sum, held between
/// reads of the list, and the page's states come only when the GPU page asks.
#[test]
fn the_sampler_hands_the_page_what_it_shows() {
    use velm_core::sampler::{Sampler, SamplerOptions};
    let mut sampler = Sampler::new();
    let page = SamplerOptions { chip: Some(ChipPart::Gpu), ..Default::default() };
    sampler.sample(&page);
    second();
    let s = sampler.sample(&page);
    assert!(s.gpu.available);
    let busy = s.processes.gpu_busy.expect("a second reading");
    assert_eq!(s.gpu.utilization, busy);
    assert_eq!(s.metric_values().get(&velm_core::history::MetricKey::Gpu), Some(&busy), "history keeps the same figure");
    let states = s.gpu.states.as_ref().expect("the GPU page's states");
    assert!((states.seconds - 1.0).abs() < 0.2, "sample {:.3} s", states.seconds);
    // A pass that skips the list keeps the last figure, not 0.
    let held = sampler.sample(&SamplerOptions { process_interval: 3600.0, ..Default::default() });
    assert_eq!(held.gpu.utilization, busy);
    // Off the GPU page, IOReport isn't read.
    assert_eq!(held.gpu.states, None);
    assert_eq!(held.gpu.power, None);
}

/// Twenty one-second windows of the GPU's sources side by side, each timed at its own read:
/// IOReport's ticks against the clock, powered-on time, the apps' GPU time and the driver's
/// "Device Utilization %" averaged fifty times a second. Run by hand to look into a figure:
/// `cargo test -p velm-core --test gpu probe_sources -- --ignored --nocapture`.
#[test]
#[ignore]
fn probe_sources() {
    use velm_core::cf::DictExt;
    use velm_core::sys::ioreg;
    let util = || {
        let mut u = 0.0;
        ioreg::for_each("IOAccelerator", |e| {
            if let Some(d) = ioreg::property(e, "PerformanceStatistics").as_ref().and_then(|v| v.as_dict()) {
                u = d.f64("Device Utilization %").unwrap_or(0.0);
            }
        });
        u
    };
    let mut chip = ChipSampler::new();
    let mut t0 = sys::now();
    chip.sample(t0, 15.0, ChipPart::Gpu);
    let mut g0: u64 = velm_core::gputime::per_process().values().sum();
    let mut tg0 = sys::now();
    for _ in 0..20 {
        let mut us = Vec::new();
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(20));
            us.push(util());
        }
        let t1 = sys::now();
        let r = chip.sample(t1, 15.0, ChipPart::Gpu).unwrap();
        let g1: u64 = velm_core::gputime::per_process().values().sum();
        let tg1 = sys::now();
        let s = r.gpu.unwrap();
        let busy = g1.saturating_sub(g0) as f64 / ((tg1 - tg0) * 1e9);
        println!(
            "wall {:.4}s ticks {:.4}s | on {:6.2}% | apps {:6.2}% | driver mean {:6.2}% | {:.3} W",
            t1 - t0, s.seconds, s.on * 100.0, busy * 100.0, us.iter().sum::<f64>() / us.len() as f64, r.gpu_power.unwrap_or(f64::NAN)
        );
        t0 = t1;
        g0 = g1;
        tg0 = tg1;
    }
}

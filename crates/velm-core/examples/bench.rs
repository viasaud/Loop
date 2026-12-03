//! What each of Velm's readings costs, one at a time, on this Mac.
//!
//! `cargo run --release -p velm-core --example bench`. Each reading is
//! taken a few dozen times, a little apart so nothing is measured hot from the last call, and
//! the median and the slowest are printed in microseconds. The last lines take whole samples the
//! way the app does: with only the menu bar item on show, and with the window open.
//!
//! It reads; it never loads the Mac. The whole run takes about ten seconds.

use std::collections::HashMap;
use std::time::{Duration, Instant};
use velm_core::cpu::CpuSampler;
use velm_core::ioreport::ChipPart;
use velm_core::disk::DiskSampler;
use velm_core::gpu::GpuSampler;
use velm_core::memory::MemorySampler;
use velm_core::network::NetworkSampler;
use velm_core::processes::ProcessSampler;
use velm_core::sampler::{Sampler, SamplerOptions};
use velm_core::sensors::{SensorSampler, SensorScope};
use velm_core::{battery::BatterySampler, gputime, processes, sleep, sys};

/// How many times each reading is taken, and the pause between two.
const RUNS: usize = 25;
const PAUSE: Duration = Duration::from_millis(15);

/// Processor time this thread has used, in microseconds: what a reading costs, as against how
/// long it waits on the kernel or another process.
fn thread_cpu() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.tv_sec as f64 * 1e6 + t.tv_nsec as f64 / 1e3
}

/// Keeps a reading from being optimised away, then lets it go.
fn keep<T>(value: T) {
    std::hint::black_box(value);
}

fn time(name: &str, mut f: impl FnMut()) {
    f();
    let (mut wall, mut cpu): (Vec<f64>, Vec<f64>) = (0..RUNS)
        .map(|_| {
            std::thread::sleep(PAUSE);
            let (start, start_cpu) = (Instant::now(), thread_cpu());
            f();
            (start.elapsed().as_secs_f64() * 1e6, thread_cpu() - start_cpu)
        })
        .unzip();
    wall.sort_by(f64::total_cmp);
    cpu.sort_by(f64::total_cmp);
    println!("{name:<30} {:>8.0} µs {:>8.0} µs slowest {:>8.0} µs of processor", wall[RUNS / 2], wall[RUNS - 1], cpu[RUNS / 2]);
}

fn main() {
    println!("Velm {} — one reading at a time, {RUNS} runs each: median time, slowest, median processor time\n", velm_core::VERSION);

    let mut cpu = CpuSampler::new();
    time("cpu (per-core load)", || keep(cpu.sample()));
    let mut memory = MemorySampler::new();
    time("memory", || keep(memory.sample(sys::now(), false)));
    time("memory (its page open)", || keep(memory.sample(sys::now(), true)));
    time("gpu (memory and restarts)", || keep(GpuSampler.sample()));
    let mut disk = DiskSampler::default();
    time("disk (throughput)", || keep(disk.sample(sys::now())));
    time("disk volumes (every 20 s)", || keep(velm_core::disk::read_volumes()));
    time("ssd health log (Disk page, every 30 s)", || keep(velm_core::nvme::read_health()));
    time("startup drive (once)", || keep(velm_core::disk::read_drive()));
    // The same, with what can be purged taken from the last ask, as with the window closed.
    let mut volumes_only = DiskSampler::default();
    volumes_only.purgeable_interval = f64::INFINITY;
    volumes_only.sample(sys::now());
    let mut volume_clock = 0.0;
    time("  without asking what can be purged", || {
        volume_clock += 21.0;
        keep(volumes_only.sample(sys::now() + volume_clock))
    });
    let mut network = NetworkSampler::default();
    time("network (throughput)", || keep(network.sample(sys::now(), false)));
    // The Network page: every link, and the Wi-Fi radio's signal every 2 s, its channel and
    // the rest with the routing table, lease and link states every 10 s.
    let mut network_page = NetworkSampler::default();
    network_page.sample(sys::now(), true);
    time("network (Network page)", || keep(network_page.sample(sys::now(), true)));
    let mut network_clock = 0.0;
    time("  with the Wi-Fi signal (2 s)", || {
        network_clock += 3.0;
        keep(network_page.sample(sys::now() + network_clock, true))
    });
    time("  with everything (every 10 s)", || {
        network_clock += 11.0;
        keep(network_page.sample(sys::now() + network_clock, true))
    });
    let mut battery = BatterySampler::default();
    let mut far = 0.0;
    time("battery (every 5 s)", || {
        far += 10.0;
        keep(battery.sample(sys::now() + far, false))
    });
    time("battery with detail (Battery page)", || {
        far += 10.0;
        keep(battery.sample(sys::now() + far, true))
    });
    let mut sensors = SensorSampler::new();
    let mut later = 0.0;
    for (name, smc, scope) in [
        ("sensors, chip", f64::INFINITY, SensorScope::Chip),
        ("sensors, chip and SMC", 0.0, SensorScope::Chip),
        ("sensors, all (Sensors page)", f64::INFINITY, SensorScope::All),
        ("sensors, all and SMC", 0.0, SensorScope::All),
    ] {
        time(name, || {
            // Five seconds apart, the pace with the window open: the sensors outside the chip
            // are then read one time in twelve, which the slowest run shows.
            later += 5.0;
            keep(sensors.sample(sys::now() + later, 0.0, smc, scope))
        });
    }
    for (name, part) in [("clocks and power, CPU page", ChipPart::Cpu), ("clocks and power, GPU page", ChipPart::Gpu)] {
        let mut chip = velm_core::ioreport::ChipSampler::new();
        let mut chip_clock = 0.0;
        time(name, || {
            chip_clock += 1.0;
            keep(chip.sample(sys::now() + chip_clock, 15.0, part))
        });
    }
    time("process list (sysctl)", || keep(processes::list_all()));
    time("gpu time per process", || keep(gputime::per_process()));
    let mut procs = ProcessSampler::default();
    let none = HashMap::new();
    // `ps` is run at most every `restricted_interval`: measured apart, then left out.
    procs.restricted_interval = 0.0;
    time("processes, with ps", || keep(procs.sample(1.0, sys::now(), &none)));
    procs.restricted_interval = f64::INFINITY;
    time("processes, without ps", || keep(procs.sample(1.0, sys::now(), &none)));
    time("what keeps the Mac awake", || keep(sleep::current_blockers()));

    println!();
    let hidden = SamplerOptions { process_interval: 5.0, restricted_interval: 10.0, sensor_interval: 30.0, purgeable_interval: 300.0, ..SamplerOptions::default() };
    let open = SamplerOptions { sensor_interval: 5.0, ..SamplerOptions::default() };
    let developer = SamplerOptions { developer: true, ..open.clone() };
    for (name, options) in [("whole sample, menu bar only", hidden), ("whole sample, window open", open), ("whole sample, Developer page", developer)] {
        let mut sampler = Sampler::new();
        time(name, || keep(sampler.sample(&options)));
    }
}

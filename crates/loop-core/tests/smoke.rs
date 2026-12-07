//! Each top-level reader once on the real Mac: it returns without panicking and within sane
//! ranges. Everything exact is in the fixture tests. One test, so nothing else in this process
//! holds descriptors or tools while the leak check runs.

use std::collections::HashMap;
use std::time::Duration;
use loop_core::battery::BatterySampler;
use loop_core::cpu::{read_ticks, CpuSampler, CpuTopology};
use loop_core::disk::{self, DiskSampler};
use loop_core::gpu::GpuSampler;
use loop_core::ioreport::{ChipPart, ChipSampler};
use loop_core::memory::{memory_detail, MemorySampler};
use loop_core::network::NetworkSampler;
use loop_core::processes::{self, ProcessSampler};
use loop_core::sampler::{Sampler, SamplerOptions};
use loop_core::sensors::{SensorSampler, SensorScope, Smc};
use loop_core::{network, nvme, processes::gputime, specs, sys};

fn unit(x: f64) -> bool {
    (-1e-9..=1.0 + 1e-9).contains(&x)
}

/// Every reader, once, and then what each reports.
#[test]
fn every_reader_runs_on_this_mac() {
    let now = sys::now();
    let mut cpu = CpuSampler::new();
    let mut chip = ChipSampler::new();
    let mut disk = DiskSampler::default();
    let mut memory = MemorySampler::new();
    let mut network = NetworkSampler::default();
    let mut battery = BatterySampler::default();
    let mut sensors = SensorSampler::new();
    let mut procs = ProcessSampler::default();
    let mut sampler = Sampler::new();
    let hidden = SamplerOptions::default();
    let page = SamplerOptions { developer: true, chip: Some(ChipPart::Gpu), memory_detail: true, sensors: SensorScope::All, ..hidden.clone() };

    cpu.sample();
    chip.sample(now, 15.0, ChipPart::Cpu);
    procs.sample(0.0, now, &HashMap::new());
    assert_eq!(sampler.sample(&hidden).developer, None, "not asked for, not read");
    let open_fds = || (0..4096).filter(|&fd| unsafe { libc::fcntl(fd, libc::F_GETFD) } != -1).count();
    network.sample(now, true);
    std::thread::sleep(Duration::from_secs(1));

    let t = sys::now();
    check_processor_and_memory(t, &mut cpu, &mut chip, &mut memory);
    check_storage(t, &mut disk);
    check_network_power_and_sensors(t, &mut network, &mut battery, &mut sensors);
    check_gpu_and_processes(t, &mut procs);

    // The whole sampler: what a pass reads depends on what is on show.
    let full = sampler.sample(&page);
    assert!(full.developer.is_some(), "developer");
    assert!(full.memory.detail.is_some(), "memory detail");
    assert_eq!(sampler.sample(&hidden).developer, None);
    assert!(sampler.sample(&hidden).memory.detail.is_none());
    let fds = open_fds();
    for _ in 0..5 {
        network.sample(sys::now() + 11.0, true);
    }
    assert_eq!(open_fds(), fds, "descriptors left open by the page's readings");
}

fn check_processor_and_memory(t: f64, cpu: &mut CpuSampler, chip: &mut ChipSampler, memory: &mut MemorySampler) {
    let c = cpu.sample();
    assert!(c.cores.len() == sys::processor_count() && unit(c.user + c.system) && (c.user + c.system + c.idle - 1.0).abs() < 1e-6);
    assert!(c.cores.iter().all(|k| unit(k.total())));
    assert_eq!(CpuTopology::detect().kinds.len(), c.cores.len());
    assert_eq!(read_ticks().map(|t| t.len()), Some(c.cores.len()));
    assert!(chip.sample(t, 15.0, ChipPart::Cpu).is_some_and(|r| r.cores.len() == c.cores.len()));

    let m = memory.sample(t, true);
    assert!(m.total == sys::physical_memory() && m.used() > 0 && m.used() <= m.total);
    assert!(memory_detail().swap_peak.is_none_or(|p| p < 1 << 50));
}

fn check_storage(t: f64, disk: &mut DiskSampler) {
    let d = disk.sample(t);
    assert!(d.boot().is_some_and(|b| b.total > 0));
    assert!(disk::read_drive().is_some());
    assert!(disk::read_startup_layout().is_some());
    if let Some(h) = nvme::read_health() {
        assert!(h.available_spare <= 100);
    }
}

fn check_network_power_and_sensors(t: f64, network: &mut NetworkSampler, battery: &mut BatterySampler, sensors: &mut SensorSampler) {
    let n = network.sample(t, true);
    assert!(n.down_rate.is_finite() && n.down_rate >= 0.0 && n.up_rate >= 0.0);
    let b = battery.sample(t, true);
    assert!((0..=100).contains(&b.percent));
    let s = sensors.sample(t, 0.0, 0.0, SensorScope::All);
    assert!(s.temperatures.iter().all(|r| (-20.0..150.0).contains(&r.celsius)));
    if let Some(mut smc) = Smc::open() {
        assert!(smc.has_key("#KEY") && smc.read_number("#KEY").is_some());
    }
    let _ = network::routes();
}

fn check_gpu_and_processes(t: f64, procs: &mut ProcessSampler) {
    let g = GpuSampler.sample();
    assert!(g.available && g.memory_in_use <= g.memory_allocated);
    let _ = specs::gpu_wire_limit_mb();
    let _ = gputime::per_process();

    let me = std::process::id() as i32;
    assert!(processes::rusage(me).is_some());
    let list = procs.sample(1.0, t, &HashMap::new());
    assert!(list.is_some(), "the process list");
    let Some(list) = list else { return };
    assert!(list.processes.len() > 20 && list.process(me).is_some());
    assert!(list.gpu_busy.is_none_or(unit));
    assert!(list.processes.iter().all(|p| (0.0..64e9).contains(&p.disk_read_rate) && (0.0..64e9).contains(&p.disk_write_rate)));
}

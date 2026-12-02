//! Reads every sensor Velm supports.

use crate::battery::BatterySampler;
use crate::cpu::CpuSampler;
use crate::developer::DeveloperSampler;
use crate::disk::DiskSampler;
use crate::ioreport::{ChipPart, ChipSampler};
use crate::memory::{GpuSampler, MemorySampler};
use crate::models::{DeveloperSnapshot, ProcessSnapshot, SensorGroup, Snapshot};
use crate::network::{NetTopMonitor, NetworkSampler};
use crate::processes::ProcessSampler;
use crate::sensors::{SensorSampler, SensorScope};
use crate::sys::{self, Date};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct SamplerOptions {
    /// Scan for listening ports and agent sessions.
    pub developer: bool,
    /// Run `nettop` to attribute traffic to apps.
    pub per_app_network: bool,
    /// The least time between two reads of the process list. Reading every process is most of
    /// the cost of a sample, so while nobody is looking at them it is done less often.
    pub process_interval: f64,
    /// The least time between two runs of `ps`, which fills in other users' processes. A one-off
    /// reading sets it below the gap between its two samples.
    pub restricted_interval: f64,
    /// The least time between two reads of the temperature sensors and fans. Each sensor is a
    /// round trip to the kernel, and temperatures move slowly.
    pub sensor_interval: f64,
    /// The least time between two reads of the SMC's own temperatures, a hundred or more round
    /// trips that cost about a fifth of a millisecond each. Kept long unless the sensors page
    /// is open.
    pub smc_interval: f64,
    /// Read clock speeds and power from IOReport, a few milliseconds a time, for the part of
    /// the chip the page on show is about.
    pub chip: Option<ChipPart>,
    /// Which sensors to read: every one only for the Sensors page.
    pub sensors: SensorScope,
    /// The least time between two asks for what each volume could purge, the costly part of
    /// reading free space: often while the window shows free space, seldom for the alert alone.
    pub purgeable_interval: f64,
}

impl Default for SamplerOptions {
    fn default() -> Self {
        SamplerOptions {
            developer: false,
            per_app_network: false,
            process_interval: 0.0,
            restricted_interval: 3.5,
            sensor_interval: 1.5,
            smc_interval: 30.0,
            chip: None,
            sensors: SensorScope::Chip,
            purgeable_interval: 20.0,
        }
    }
}

/// Reads every sensor Velm supports. Call `sample` from one thread at a time.
pub struct Sampler {
    cpu: CpuSampler,
    memory: MemorySampler,
    gpu: GpuSampler,
    disk: DiskSampler,
    network: NetworkSampler,
    battery: BatterySampler,
    sensors: SensorSampler,
    chip: ChipSampler,
    processes: ProcessSampler,
    developer: DeveloperSampler,
    net_top: NetTopMonitor,
    last_sample: Option<Date>,
    last_process_sample: Option<Date>,
    last_processes: std::sync::Arc<ProcessSnapshot>,
    last_developer: DeveloperSnapshot,
    /// The SMC's whole-system watts and when they were read: refreshed with the battery's own
    /// figures, every few seconds, not every sample.
    system_power: (Date, Option<f64>),
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    pub fn new() -> Sampler {
        Sampler {
            cpu: CpuSampler::new(),
            memory: MemorySampler::new(),
            gpu: GpuSampler,
            disk: DiskSampler::default(),
            network: NetworkSampler::default(),
            battery: BatterySampler::default(),
            sensors: SensorSampler::new(),
            chip: ChipSampler::new(),
            processes: ProcessSampler::default(),
            developer: DeveloperSampler::default(),
            net_top: NetTopMonitor::default(),
            last_sample: None,
            last_process_sample: None,
            last_processes: Default::default(),
            last_developer: DeveloperSnapshot::default(),
            system_power: (f64::NEG_INFINITY, None),
        }
    }

    pub fn sample(&mut self, options: &SamplerOptions) -> Snapshot {
        let now = sys::now();
        let interval = self.last_sample.map_or(0.0, |l| now - l);
        self.last_sample = Some(now);

        let mut s = Snapshot { date: now, ..Default::default() };
        s.cpu = self.cpu.sample();
        s.memory = self.memory.sample();
        s.gpu = self.gpu.sample();
        self.disk.purgeable_interval = options.purgeable_interval;
        s.disk = self.disk.sample(interval, now);
        s.network = self.network.sample(interval, now);
        s.sensors = self.sensors.sample(now, options.sensor_interval, options.smc_interval, options.sensors);
        if let Some(part) = options.chip
            && let Some(chip) = self.chip.sample(now, 15.0, part)
        {
            s.cpu.clocks = chip.clocks;
            s.cpu.power = chip.cpu_power;
            s.gpu.clock_mhz = chip.gpu_mhz;
            s.gpu.max_mhz = chip.gpu_max_mhz;
            s.gpu.power = chip.gpu_power;
        }
        s.battery = self.battery.sample(now);
        if s.battery.present && s.battery.temperature.is_none() {
            s.battery.temperature = s.sensors.temperatures.iter().find(|t| t.group == SensorGroup::Battery).map(|t| t.celsius);
        }
        if s.battery.system_power.is_none() || !s.battery.present {
            if now - self.system_power.0 >= 5.0 {
                self.system_power = (now, self.sensors.system_power());
            }
            s.battery.system_power = self.system_power.1.or(s.battery.system_power);
        }

        let traffic = if options.per_app_network {
            self.net_top.poll(now, 2.5)
        } else {
            self.net_top.reset();
            HashMap::new()
        };

        let due = self.last_process_sample.is_none_or(|l| now - l >= options.process_interval - 0.25);
        if due {
            // Per-process rates are measured over the time since processes were last read, which
            // is longer than the sampling interval when a pass skipped them.
            let process_interval = self.last_process_sample.map_or(0.0, |l| now - l);
            // A list that could not be read leaves the last one, and its counters, in place.
            self.processes.restricted_interval = options.restricted_interval;
            if let Some(fresh) = self.processes.sample(process_interval, now, &traffic) {
                self.last_process_sample = Some(now);
                self.last_processes = std::sync::Arc::new(fresh);
            }
            if options.developer {
                self.last_developer = self.developer.sample(&self.last_processes, now, 4.0);
            }
        }
        // A pass that skips the process list still carries the last one, so nothing that reads a
        // snapshot ever sees the Mac with no apps running.
        s.processes = self.last_processes.clone();
        if options.developer {
            s.developer = self.last_developer.clone();
        }
        s
    }
}

//! Processor load per core, and which kind of core and which cluster each one is.
//!
//! The load comes from the kernel's tick counters (`host_processor_info`), which count whole
//! 10 ms ticks (`kern.clockrate` stathz = 100): over a second, about 100 a core, so a core's
//! share is good to about 1% and the whole Mac's to a few hundredths. While the CPU page is
//! open the sampler adds the chip's own count of each core's time from `IOReport` (see
//! `ioreport`), which is the figure that page shows for a core. The finer flavor,
//! `PROCESSOR_CPU_COUNTERS_INFO` (each core's time in mach units, cycles, instructions), answers
//! `KERN_NO_ACCESS` without root.

use crate::models::{CoreKind, CoreLoad, CpuSnapshot};
use crate::cf::Value;
use crate::sys::{self, ioreg, sysctl};
use std::collections::HashMap;

/// Which kind of core each logical CPU is, and which cluster it is in, read from the device
/// tree.
#[derive(Clone, Debug)]
pub struct CpuTopology {
    pub kinds: Vec<CoreKind>,
    /// The device tree's `cluster-id` of each logical CPU.
    pub clusters: Vec<u32>,
}

impl CpuTopology {
    pub fn detect() -> CpuTopology {
        let count = sysctl::int("hw.logicalcpu").map_or_else(sys::processor_count, |n| n as usize);
        let top_name = sysctl::string("hw.perflevel0.name").unwrap_or_else(|| "Performance".into());
        let has_super = top_name.to_lowercase() == "super";

        // The device tree labels each CPU's cluster: E (efficiency), M (mid / performance), P (top tier).
        let mut cluster_by_cpu: HashMap<usize, (char, Option<u32>)> = HashMap::new();
        let cpus = ioreg::from_path("IODeviceTree:/cpus");
        if cpus != 0 {
            ioreg::for_each_child(cpus, "IODeviceTree", |child| {
                let id = ioreg::property(child, "logical-cpu-id").and_then(|v| v.as_i64());
                let kind = ioreg::property(child, "cluster-type").and_then(|v| v.data_string()).and_then(|s| s.chars().next());
                let cluster = match ioreg::property(child, "cluster-id") {
                    Some(Value::Data(d)) if d.len() >= 4 => Some(u32::from_le_bytes(sys::rd(&d, 0))),
                    Some(v) => v.as_i64().map(|n| n as u32),
                    None => None,
                };
                if let (Some(id), Some(kind)) = (id, kind) {
                    cluster_by_cpu.insert(id as usize, (kind, cluster));
                }
            });
            ioreg::release(cpus);
        }

        if cluster_by_cpu.len() == count {
            let kinds: Vec<CoreKind> = (0..count).map(|i| cluster_by_cpu.get(&i).and_then(|c| CoreKind::from_cluster(c.0, has_super)).unwrap_or(CoreKind::Performance)).collect();
            let ids: Option<Vec<u32>> = (0..count).map(|i| cluster_by_cpu.get(&i).and_then(|c| c.1)).collect();
            let clusters = ids.unwrap_or_else(|| clusters_by_kind(&kinds));
            return CpuTopology { kinds, clusters };
        }

        // Without the device tree: each tier `sysctl` names, with its count.
        let levels: Vec<(String, usize)> = (0..sysctl::int("hw.nperflevels").unwrap_or(1).max(1))
            .map(|l| {
                let name = sysctl::string(&format!("hw.perflevel{l}.name")).unwrap_or_default();
                (name, sysctl::int(&format!("hw.perflevel{l}.logicalcpu")).unwrap_or(0).max(0) as usize)
            })
            .collect();
        let kinds = kinds_from_levels(&levels, count);
        let clusters = clusters_by_kind(&kinds);
        CpuTopology { kinds, clusters }
    }
}

/// Each logical CPU's kind from the tiers `sysctl` lists, fastest first (`hw.perflevel0` is
/// the top tier), each with its name and count: slower tiers come first in the kernel's CPU
/// order. Tiers that don't add up to `count` CPUs say nothing sure, and every CPU is taken as a
/// performance core.
pub fn kinds_from_levels(levels: &[(String, usize)], count: usize) -> Vec<CoreKind> {
    if levels.iter().map(|l| l.1).sum::<usize>() != count {
        return vec![CoreKind::Performance; count];
    }
    levels.iter().rev().flat_map(|(name, n)| std::iter::repeat_n(CoreKind::from_level_name(name), *n)).collect()
}

/// Without the device tree's cluster numbers, one cluster per kind of core, numbered in order.
pub(crate) fn clusters_by_kind(kinds: &[CoreKind]) -> Vec<u32> {
    let mut seen: Vec<CoreKind> = Vec::new();
    kinds
        .iter()
        .map(|k| {
            if !seen.contains(k) {
                seen.push(*k);
            }
            seen.iter().position(|s| s == k).unwrap_or(0) as u32
        })
        .collect()
}

pub struct CpuSampler {
    topology: CpuTopology,
    previous: Vec<Ticks>,
}

impl Default for CpuSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuSampler {
    pub fn new() -> CpuSampler {
        CpuSampler { topology: CpuTopology::detect(), previous: Vec::new() }
    }

    pub fn sample(&mut self) -> CpuSnapshot {
        let mut snapshot = CpuSnapshot::default();
        let mut loads = [0f64; 3];
        if unsafe { libc::getloadavg(loads.as_mut_ptr(), 3) } == 3 {
            snapshot.load1 = loads[0];
            snapshot.load5 = loads[1];
            snapshot.load15 = loads[2];
        }

        let Some(current) = read_ticks() else { return snapshot };
        let previous = std::mem::replace(&mut self.previous, current);
        let Some(shares) = tick_shares(&previous, &self.previous) else { return snapshot };
        snapshot.user = shares.user;
        snapshot.system = shares.system;
        snapshot.idle = shares.idle;
        snapshot.cores = shares
            .cores
            .iter()
            .enumerate()
            .map(|(cpu, &(user, system))| CoreLoad {
                kind: self.topology.kinds.get(cpu).copied().unwrap_or(CoreKind::Performance),
                cluster: self.topology.clusters.get(cpu).copied().unwrap_or(0),
                user,
                system,
                residency: None,
            })
            .collect();
        snapshot
    }
}

/// One logical CPU's tick counters as the kernel keeps them, indexed by `sys::CPU_STATE_*`:
/// user, system, idle, nice. Each counts 10 ms ticks since startup in 32 bits, so it wraps
/// after about 497 days of that state.
pub type Ticks = [u32; sys::CPU_STATE_MAX];

/// Every logical CPU's tick counters now, in the kernel's CPU order.
pub fn read_ticks() -> Option<Vec<Ticks>> {
    // Asked once: each `mach_host_self` adds a send right to the host port.
    static HOST: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let host = *HOST.get_or_init(|| unsafe { sys::mach_host_self() });
    let mut cpu_count: u32 = 0;
    let mut info: *mut i32 = std::ptr::null_mut();
    let mut info_count: u32 = 0;
    let ok = unsafe { sys::host_processor_info(host, sys::PROCESSOR_CPU_LOAD_INFO, &raw mut cpu_count, &raw mut info, &raw mut info_count) };
    if ok != sys::KERN_SUCCESS || info.is_null() {
        return None;
    }
    let states = sys::CPU_STATE_MAX;
    let ticks = unsafe {
        let slice = std::slice::from_raw_parts(info, info_count as usize);
        let ticks = (0..cpu_count as usize)
            .map(|cpu| {
                let mut t: Ticks = [0; sys::CPU_STATE_MAX];
                for (state, tick) in t.iter_mut().enumerate() {
                    *tick = slice.get(cpu * states + state).copied().unwrap_or(0) as u32;
                }
                t
            })
            .collect();
        sys::vm_deallocate(sys::mach_task_self_, info as usize, info_count as usize * std::mem::size_of::<i32>());
        ticks
    };
    Some(ticks)
}

/// What the ticks between two readings say.
#[derive(Clone, Debug, PartialEq)]
pub struct TickShares {
    /// Each core's shares of its own ticks in user code (nice included) and in the kernel.
    pub cores: Vec<(f64, f64)>,
    /// The whole Mac's shares of every core's ticks together.
    pub user: f64,
    pub system: f64,
    pub idle: f64,
}

/// The shares two readings of the tick counters give, None when they are of different CPU
/// counts. A counter that wrapped between them counts on past the wrap. A core counted no ticks
/// for has no share; the whole Mac's shares are of all the ticks, so a core counted more often
/// weighs more, and with none at all the Mac is idle.
pub fn tick_shares(previous: &[Ticks], current: &[Ticks]) -> Option<TickShares> {
    if previous.len() != current.len() || current.is_empty() {
        return None;
    }
    let (mut total_user, mut total_system, mut total_idle) = (0.0, 0.0, 0.0);
    let cores = previous
        .iter()
        .zip(current)
        .map(|(before, after)| {
            let d = |s: usize| f64::from(after[s].wrapping_sub(before[s])); // wraps: the kernel's 32-bit tick counts roll over
            let user = d(sys::CPU_STATE_USER) + d(sys::CPU_STATE_NICE);
            let system = d(sys::CPU_STATE_SYSTEM);
            let idle = d(sys::CPU_STATE_IDLE);
            total_user += user;
            total_system += system;
            total_idle += idle;
            let sum = user + system + idle;
            if sum > 0.0 { (user / sum, system / sum) } else { (0.0, 0.0) }
        })
        .collect();
    let total = total_user + total_system + total_idle;
    let (user, system, idle) = if total > 0.0 { (total_user / total, total_system / total, total_idle / total) } else { (0.0, 0.0, 1.0) };
    Some(TickShares { cores, user, system, idle })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CoreResidency;

    fn core(kind: CoreKind, cluster: u32) -> CoreLoad {
        CoreLoad { kind, cluster, user: 0.25, system: 0.05, residency: None }
    }

    fn counted(kind: CoreKind, active: f64) -> (CoreKind, Option<CoreResidency>) {
        (kind, Some(CoreResidency { active, down: 0.0, mhz: Some(1500.0), span: 1.0 }))
    }

    #[test]
    fn without_cluster_numbers_each_kind_is_one_cluster() {
        use CoreKind::*;
        assert_eq!(clusters_by_kind(&[Efficiency, Efficiency, Performance, Performance, Performance]), vec![0, 0, 1, 1, 1]);
        assert_eq!(clusters_by_kind(&[]), Vec::<u32>::new());
    }

    #[test]
    fn residency_is_taken_only_core_for_core() {
        use CoreKind::*;
        let mut cpu = CpuSnapshot { cores: vec![core(Performance, 0), core(SuperCore, 1)], ..Default::default() };
        assert!((cpu.cores[0].total() - 0.30).abs() < 1e-9);
        // A list of another length, or with a kind out of place, would give one core another's
        // time: it is left out.
        cpu.take_residency(&[counted(Performance, 0.5)]);
        cpu.take_residency(&[counted(SuperCore, 0.5), counted(Performance, 0.1)]);
        assert!(cpu.cores.iter().all(|c| c.residency.is_none()));
        cpu.take_residency(&[counted(Performance, 0.3104), counted(SuperCore, 0.02)]);
        assert_eq!(cpu.cores[0].residency.as_ref().map(|r| r.active), Some(0.3104));
        assert_eq!(cpu.cores[1].residency.as_ref().map(|r| r.active), Some(0.02));
        // How busy a core was stays the ticks'.
        assert!((cpu.cores[0].total() - 0.30).abs() < 1e-9);
        // A core whose counts missed the reading has none; the others keep theirs.
        cpu.take_residency(&[(Performance, None), counted(SuperCore, 0.02)]);
        assert!(cpu.cores[0].residency.is_none());
        assert_eq!(cpu.cores[1].residency.as_ref().map(|r| r.active), Some(0.02));
    }
}

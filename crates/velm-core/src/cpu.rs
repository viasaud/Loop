//! Processor load per core, and which kind of core each one is.

use crate::models::{CoreKind, CoreLoad, CpuSnapshot};
use crate::sys::{self, ioreg, sysctl};
use std::collections::HashMap;

/// Which kind of core each logical CPU is, read from the device tree.
#[derive(Clone, Debug)]
pub struct CpuTopology {
    pub kinds: Vec<CoreKind>,
}

impl CpuTopology {
    pub fn detect() -> CpuTopology {
        let count = sysctl::int("hw.logicalcpu").map(|n| n as usize).unwrap_or_else(sys::processor_count);
        let top_name = sysctl::string("hw.perflevel0.name").unwrap_or_else(|| "Performance".into());
        let has_super = top_name.to_lowercase() == "super";

        // The device tree labels each CPU's cluster: E (efficiency), M (mid / performance), P (top tier).
        let mut cluster_by_cpu: HashMap<usize, char> = HashMap::new();
        let cpus = ioreg::from_path("IODeviceTree:/cpus");
        if cpus != 0 {
            ioreg::for_each_child(cpus, "IODeviceTree", |child| {
                let id = ioreg::property(child, "logical-cpu-id").and_then(|v| v.as_i64());
                let kind = ioreg::property(child, "cluster-type").and_then(|v| v.data_string()).and_then(|s| s.chars().next());
                if let (Some(id), Some(kind)) = (id, kind) {
                    cluster_by_cpu.insert(id as usize, kind);
                }
            });
            ioreg::release(cpus);
        }

        if cluster_by_cpu.len() == count {
            let kinds = (0..count)
                .map(|i| match cluster_by_cpu.get(&i) {
                    Some('E') => CoreKind::Efficiency,
                    Some('P') if has_super => CoreKind::SuperCore,
                    // M, the middle tier, and P without super cores.
                    _ => CoreKind::Performance,
                })
                .collect();
            return CpuTopology { kinds };
        }

        // Fallback: slower tiers come first in the logical ordering.
        let levels = sysctl::int("hw.nperflevels").unwrap_or(1);
        if levels >= 2 {
            let top = sysctl::int("hw.perflevel0.logicalcpu").unwrap_or(0).max(0) as usize;
            let low = count.saturating_sub(top);
            let low_kind = if has_super { CoreKind::Performance } else { CoreKind::Efficiency };
            let top_kind = if has_super { CoreKind::SuperCore } else { CoreKind::Performance };
            let mut kinds = vec![low_kind; low];
            kinds.extend(std::iter::repeat_n(top_kind, top));
            return CpuTopology { kinds };
        }
        CpuTopology { kinds: vec![CoreKind::Performance; count] }
    }
}

pub struct CpuSampler {
    topology: CpuTopology,
    previous: Vec<[u32; sys::CPU_STATE_MAX]>,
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

        let mut cpu_count: u32 = 0;
        let mut info: *mut i32 = std::ptr::null_mut();
        let mut info_count: u32 = 0;
        let ok = unsafe {
            sys::host_processor_info(sys::mach_host_self(), sys::PROCESSOR_CPU_LOAD_INFO, &mut cpu_count, &mut info, &mut info_count)
        };
        if ok != sys::KERN_SUCCESS || info.is_null() {
            return snapshot;
        }
        let states = sys::CPU_STATE_MAX;
        let mut current = Vec::with_capacity(cpu_count as usize);
        unsafe {
            let slice = std::slice::from_raw_parts(info, info_count as usize);
            for cpu in 0..cpu_count as usize {
                let mut ticks = [0u32; sys::CPU_STATE_MAX];
                for (state, tick) in ticks.iter_mut().enumerate() {
                    *tick = slice.get(cpu * states + state).copied().unwrap_or(0) as u32;
                }
                current.push(ticks);
            }
            sys::vm_deallocate(sys::mach_task_self_, info as usize, info_count as usize * std::mem::size_of::<i32>());
        }
        let previous = std::mem::replace(&mut self.previous, current);
        let current = &self.previous;
        if previous.len() != current.len() {
            return snapshot;
        }

        let (mut total_user, mut total_system, mut total_idle) = (0.0, 0.0, 0.0);
        let mut cores = Vec::with_capacity(current.len());
        for cpu in 0..current.len() {
            let d = |s: usize| current[cpu][s].wrapping_sub(previous[cpu][s]) as f64;
            let user = d(sys::CPU_STATE_USER) + d(sys::CPU_STATE_NICE);
            let system = d(sys::CPU_STATE_SYSTEM);
            let idle = d(sys::CPU_STATE_IDLE);
            let sum = user + system + idle;
            total_user += user;
            total_system += system;
            total_idle += idle;
            let kind = self.topology.kinds.get(cpu).copied().unwrap_or(CoreKind::Performance);
            cores.push(CoreLoad {
                kind,
                user: if sum > 0.0 { user / sum } else { 0.0 },
                system: if sum > 0.0 { system / sum } else { 0.0 },
            });
        }
        let total = total_user + total_system + total_idle;
        if total > 0.0 {
            snapshot.user = total_user / total;
            snapshot.system = total_system / total;
            snapshot.idle = total_idle / total;
        }
        snapshot.cores = cores;
        snapshot
    }
}

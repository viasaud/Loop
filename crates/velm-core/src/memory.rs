//! Memory use the way Activity Monitor counts it, and the GPU's load.

use crate::cf::DictExt;
use crate::models::{GpuSnapshot, MemoryPressure, MemorySnapshot};
use crate::sys::{self, ioreg, sysctl};

pub struct MemorySampler {
    page_size: u64,
    total: u64,
}

impl Default for MemorySampler {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySampler {
    pub fn new() -> MemorySampler {
        let mut size = 0usize;
        // The kernel's page size, which the virtual memory counters are counted in.
        let page_size = if unsafe { sys::host_page_size(sys::mach_host_self(), &mut size) } == sys::KERN_SUCCESS && size > 0 {
            size as u64
        } else {
            unsafe { libc::sysconf(libc::_SC_PAGESIZE) as u64 }
        };
        MemorySampler { page_size, total: sys::physical_memory() }
    }

    pub fn sample(&self) -> MemorySnapshot {
        let mut snapshot = MemorySnapshot { total: self.total, ..Default::default() };
        let mut stats = sys::vm_statistics64::default();
        let mut count = (std::mem::size_of::<sys::vm_statistics64>() / std::mem::size_of::<i32>()) as u32;
        let result = unsafe {
            sys::host_statistics64(sys::mach_host_self(), sys::HOST_VM_INFO64, &mut stats as *mut _ as *mut i32, &mut count)
        };
        if result == sys::KERN_SUCCESS {
            let page = self.page_size;
            let purgeable = stats.purgeable_count as u64;
            let internal = stats.internal_page_count as u64;
            // The same arithmetic Activity Monitor uses for its memory breakdown.
            snapshot.app = internal.saturating_sub(purgeable) * page;
            snapshot.wired = stats.wire_count as u64 * page;
            snapshot.compressed = stats.compressor_page_count as u64 * page;
            snapshot.cached = (stats.external_page_count as u64 + purgeable) * page;
            let accounted = snapshot.used() + snapshot.cached;
            snapshot.free = self.total.saturating_sub(accounted);
        }
        if let Some(swap) = sysctl::value("vm.swapusage", sys::xsw_usage::default()) {
            snapshot.swap_used = swap.xsu_used;
            snapshot.swap_total = swap.xsu_total;
        }
        if let Some(p) = sysctl::int("kern.memorystatus_vm_pressure_level").and_then(MemoryPressure::from_raw) {
            snapshot.pressure = p;
        }
        if let Some(available) = sysctl::int("kern.memorystatus_level") {
            snapshot.available_percent = available.clamp(0, 100);
        }
        snapshot
    }
}

#[derive(Default)]
pub struct GpuSampler;

impl GpuSampler {
    pub fn sample(&self) -> GpuSnapshot {
        let mut snapshot = GpuSnapshot::default();
        ioreg::for_each("IOAccelerator", |entry| {
            let Some(stats) = ioreg::property(entry, "PerformanceStatistics") else { return };
            let Some(stats) = stats.as_dict() else { return };
            let utilization = stats.f64("Device Utilization %").unwrap_or(0.0);
            // With several GPUs, report the busiest one.
            if snapshot.available && utilization / 100.0 <= snapshot.utilization {
                return;
            }
            snapshot.available = true;
            snapshot.utilization = (utilization / 100.0).min(1.0);
            snapshot.memory_in_use = stats.u64("In use system memory").unwrap_or(0);
            snapshot.memory_allocated = stats.u64("Alloc system memory").unwrap_or(0);
            if let Some(model) = ioreg::property(entry, "model").and_then(|v| v.data_string()) {
                snapshot.name = model;
            }
        });
        snapshot
    }
}

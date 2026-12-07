//! Memory use the way Activity Monitor counts it.
//!
//! The kernel rations `host_statistics64` for apps: after a few calls in about a second it hands
//! back a copy of the last answer until the next second. Velm's readings are a second or more
//! apart, so each is fresh, but a reading taken sooner can be a stale copy. One is told apart by
//! its fault count, which never stands still on a running Mac: the rates then stay measured from
//! the last fresh reading, never across a copy as if no time had passed.

use crate::models::{MemoryDetail, MemoryPressure, MemorySnapshot, VmEvents, VmPages};
use crate::sys::{self, sysctl, Date};

pub struct MemorySampler {
    page_size: u64,
    total: u64,
    /// The host's port, asked for once: each `mach_host_self` adds a reference to it.
    host: sys::mach_port_t,
    rates: PageRates,
}

/// The pages' rates a second, from one reading of the counts since startup to the next.
#[derive(Default)]
pub struct PageRates {
    /// The last fresh reading's counts and when they were read, and the rates worked out at it,
    /// for the copies that follow (see the module comment).
    last: Option<(Date, VmEvents<u64>)>,
    rates: Option<VmEvents<f64>>,
}

impl PageRates {
    /// The rates as of a reading of `events` at `now`: none for the first; the last fresh rates
    /// again for a copy of the last answer, whose counts have not moved at all.
    pub fn advance(&mut self, now: Date, events: &VmEvents<u64>) -> Option<VmEvents<f64>> {
        let copy = self.last.is_some_and(|(_, before)| before == *events);
        if !copy {
            self.rates = self.last.and_then(|(then, before)| events.per_second(&before, now - then));
            self.last = Some((now, *events));
        }
        self.rates
    }
}

/// The six kinds of memory from the kernel's page counts, into `s`, whose `total` and
/// `page_size` are set: Activity Monitor's arithmetic, plus what the booter took.
pub fn add_kinds(s: &mut MemorySnapshot, pages: &VmPages) {
    let page = s.page_size;
    // App memory is anonymous pages less those apps marked purgeable, which count as cache
    // with the file-backed ones.
    s.app = pages.internal.saturating_sub(pages.purgeable) * page;
    s.wired = pages.wired * page;
    s.compressed = pages.compressor * page;
    s.cached = (pages.external + pages.purgeable) * page;
    s.free = pages.free * page;
    // Every page the kernel manages is on one of its lists; what is installed and on none of
    // them the booter took. macOS 27 counts those itself.
    let listed = pages.free + pages.speculative + pages.active + pages.inactive + pages.throttled + pages.wired + pages.compressor;
    let stolen = if pages.revision >= 6 { pages.firmware } else { (s.total / page.max(1)).saturating_sub(listed) };
    s.firmware = stolen * page;
}

impl Default for MemorySampler {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySampler {
    #[must_use]
    pub fn new() -> MemorySampler {
        let host = unsafe { sys::mach_host_self() };
        let mut size = 0usize;
        // The kernel's page size, which the virtual memory counters are counted in.
        let page_size = if unsafe { sys::host_page_size(host, &raw mut size) } == sys::KERN_SUCCESS && size > 0 {
            size as u64
        } else {
            unsafe { libc::sysconf(libc::_SC_PAGESIZE) as u64 }
        };
        MemorySampler { page_size, total: sys::physical_memory(), host, rates: PageRates::default() }
    }

    /// The memory now, with the pages' rates since the last call; `detail` adds what only the
    /// memory page shows, a few more `sysctl`s.
    pub fn sample(&mut self, now: Date, detail: bool) -> MemorySnapshot {
        let mut snapshot = MemorySnapshot { total: self.total, page_size: self.page_size, ..Default::default() };
        let mut stats = sys::vm_statistics64::default();
        let mut count = (std::mem::size_of::<sys::vm_statistics64>() / std::mem::size_of::<i32>()) as u32;
        let result = unsafe { sys::host_statistics64(self.host, sys::HOST_VM_INFO64, (&raw mut stats).cast::<i32>(), &raw mut count) };
        if result == sys::KERN_SUCCESS {
            let pages = vm_pages(&stats, sys::vm_revision(count));
            add_kinds(&mut snapshot, &pages);
            snapshot.rates = self.rates.advance(now, &pages.events);
            snapshot.pages = pages;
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
        if detail {
            snapshot.detail = Some(memory_detail());
        }
        snapshot
    }
}

/// The kernel's counts as Velm keeps them, those a `revision` older than 6 doesn't fill left
/// at zero.
#[must_use]
pub fn vm_pages(s: &sys::vm_statistics64, revision: u8) -> VmPages {
    let n = |v: u32| u64::from(v);
    let speculative = n(s.speculative_count);
    VmPages {
        revision,
        // The kernel's free count includes the pages it read ahead, which are file-backed too.
        free: n(s.free_count).saturating_sub(speculative),
        active: n(s.active_count),
        inactive: n(s.inactive_count),
        speculative,
        throttled: n(s.throttled_count),
        wired: n(s.wire_count),
        purgeable: n(s.purgeable_count),
        compressor: n(s.compressor_page_count),
        internal: n(s.internal_page_count),
        external: n(s.external_page_count),
        in_compressor: s.total_uncompressed_pages_in_compressor,
        swapped: s.swapped_count,
        in_swap_files: s.swap_count,
        tag_storage: s.total_tag_storage_pages,
        firmware: s.boot_stolen_count,
        active_internal: s.active_internal_count,
        inactive_internal: s.inactive_internal_count,
        active_external: s.active_external_count,
        inactive_external: s.inactive_external_count,
        events: VmEvents {
            pageins: s.pageins,
            pageouts: s.pageouts,
            compressions: s.compressions,
            decompressions: s.decompressions,
            swapins: s.swapins,
            swapouts: s.swapouts,
            faults: s.faults,
        },
    }
}

/// The memory page's facts from `sysctl`. The swap's peak is macOS 27's; an older macOS leaves
/// it out.
#[must_use]
pub fn memory_detail() -> MemoryDetail {
    let u = |name: &str| sysctl::int(name).and_then(|v| u64::try_from(v).ok());
    MemoryDetail { swap_peak: u("vm.compressor.swapper.used_bytes_hwm") }
}

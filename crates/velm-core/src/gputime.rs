//! How much GPU time each process has used, from the graphics driver's own accounting.
//!
//! Every process that draws with the GPU holds a connection to the accelerator in the I/O
//! Registry, and the driver keeps a running total of GPU time on each one. This is what
//! Activity Monitor's GPU column is made from. It needs no special permission.

use crate::cf::DictExt;
use crate::models::Pid;
use crate::sys::ioreg;
use crate::fasthash::FastMap;

/// Nanoseconds of GPU time per process, summed over all its connections. A process missing
/// from the result has not used the GPU.
pub fn per_process() -> FastMap<Pid, u64> {
    let mut totals: FastMap<Pid, u64> = FastMap::default();
    ioreg::for_each("IOAccelerator", |accelerator| {
        ioreg::for_each_child(accelerator, "IOService", |child| {
            // The usage first: most connections have none (two in three, on a Mac at rest), and
            // for those the creator, a second round trip to the kernel, is never asked for.
            let Some(usage) = ioreg::property(child, "AppUsage") else { return };
            let Some(entries) = usage.as_array() else { return };
            let time = entries
                .iter()
                .filter_map(|e| e.as_dict())
                .fold(0u64, |sum, e| sum.wrapping_add(e.u64("accumulatedGPUTime").unwrap_or(0)));
            if time == 0 {
                return;
            }
            let creator = ioreg::property(child, "IOUserClientCreator");
            let Some(pid) = creator.as_ref().and_then(|c| c.as_str()).and_then(pid) else { return };
            let slot = totals.entry(pid).or_insert(0);
            *slot = slot.wrapping_add(time);
        });
    });
    totals
}

/// The process number in a creator string such as "pid 414, WindowServer".
pub fn pid(creator: &str) -> Option<Pid> {
    let rest = creator.strip_prefix("pid ")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

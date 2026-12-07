//! Everything Velm knows about the Mac at one instant.

use crate::sys::{Date, DISTANT_PAST};

pub type Pid = i32;
pub type Uid = u32;

// MARK: - CPU

/// In order of speed, slowest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CoreKind {
    Efficiency,
    Performance,
    SuperCore,
}

impl CoreKind {
    /// A cluster's kind from its letter in the device tree (`cluster-type`) and `IOReport`'s
    /// channel names: E for efficiency, M for the middle tier of a chip with super cores, P for
    /// the top tier, which is the super cores on such a chip and the performance cores on others.
    #[must_use]
    pub fn from_cluster(letter: char, top_is_super: bool) -> Option<CoreKind> {
        match letter {
            'E' => Some(CoreKind::Efficiency),
            'P' if top_is_super => Some(CoreKind::SuperCore),
            'M' | 'P' => Some(CoreKind::Performance),
            _ => None,
        }
    }

    /// A tier's kind from its `hw.perflevelN.name`.
    #[must_use]
    pub fn from_level_name(name: &str) -> CoreKind {
        match name.to_ascii_lowercase().as_str() {
            "efficiency" => CoreKind::Efficiency,
            "super" => CoreKind::SuperCore,
            _ => CoreKind::Performance,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            CoreKind::Efficiency => "Efficiency",
            CoreKind::Performance => "Performance",
            CoreKind::SuperCore => "Super",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CoreLoad {
    pub kind: CoreKind,
    /// The cluster the core is in, as the device tree numbers them: a cluster's cores share
    /// one clock and are powered down together.
    pub cluster: u32,
    /// Shares of the last reading spent in user and system code, from the kernel's tick
    /// counters. These count whole 10 ms ticks, so over a second they are good to about 1%.
    pub user: f64,
    pub system: f64,
    /// What the chip itself counted for the core, while the CPU page is open: its clock and
    /// how long it slept, which the ticks can't tell.
    pub residency: Option<CoreResidency>,
}

impl CoreLoad {
    /// How busy the core was, by the kernel's ticks. The chip's count of the time it ran is
    /// finer but can lag a busy core by seconds (`CoreResidency`), so it never stands in.
    #[must_use]
    pub fn total(&self) -> f64 {
        self.user + self.system
    }
}

/// One core's time over a reading as the chip counts it, in `IOReport`'s `CPU Core Performance
/// States`: every state's residency on the 24 MHz timebase, 42 ns a count. This is what
/// `powermetrics` calls a core's active residency. A core's counts are brought up to date only
/// when it changes state, so a core running flat out at its top clock can be counted seconds
/// late: the shares are exact for the counts, but not always for the last second. Velm takes
/// its clocks and sleep from them, never how busy it was.
#[derive(Clone, Debug, PartialEq)]
pub struct CoreResidency {
    /// The share of the reading the core was running, at any speed: neither idle nor powered
    /// down.
    pub active: f64,
    /// The share it was powered down, its cluster asleep.
    pub down: f64,
    /// Megahertz, averaged over the time it was running; None when it never ran.
    pub mhz: Option<f64>,
    /// The seconds these shares are of: the last reading's, or a few readings' when the
    /// core's counts lagged and were carried until they covered the time (`CarriedCounts`).
    pub span: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CpuSnapshot {
    pub user: f64,
    pub system: f64,
    pub idle: f64,
    pub cores: Vec<CoreLoad>,
    pub load1: f64,
    pub load5: f64,
    pub load15: f64,
    /// Each kind of core's average clock while running, from `IOReport`. Empty while the CPU and
    /// GPU pages are closed, since reading them costs a few milliseconds.
    pub clocks: Vec<ClusterClock>,
    /// Watts the CPU is drawing, when `IOReport`'s energy model reports it without root.
    pub power: Option<f64>,
}

impl Default for CpuSnapshot {
    fn default() -> Self {
        CpuSnapshot { user: 0.0, system: 0.0, idle: 1.0, cores: Vec::new(), load1: 0.0, load5: 0.0, load15: 0.0, clocks: Vec::new(), power: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClusterClock {
    pub kind: CoreKind,
    /// Megahertz, averaged over the time the kind's cores were running.
    pub mhz: f64,
    /// The fastest the kind's cores can run, in megahertz.
    pub max_mhz: f64,
}

impl CpuSnapshot {
    #[must_use]
    pub fn total(&self) -> f64 {
        self.user + self.system
    }

    /// How many cores the Mac has: the ones measured, or the system's count before any are.
    #[must_use]
    pub fn core_count(&self) -> usize {
        (if self.cores.is_empty() { crate::sys::processor_count() } else { self.cores.len() }).max(1)
    }

    /// A process's CPU, given in percent of one core, as a percent of the whole Mac.
    #[must_use]
    pub fn share(&self, percent_of_core: f64) -> f64 {
        percent_of_core / self.core_count() as f64
    }

    /// Gives each core what the chip counted for it, `counted` listed in `IOReport`'s order,
    /// which is the kernel's CPU order, each with its kind. Only a list that matches core for
    /// core, kind for kind, is taken: anything else leaves the ticks alone rather than give one
    /// core another's time. A core counted as None keeps its ticks.
    pub fn take_residency(&mut self, counted: &[(CoreKind, Option<CoreResidency>)]) {
        if counted.len() != self.cores.len() || self.cores.iter().zip(counted).any(|(c, r)| c.kind != r.0) {
            return;
        }
        for (core, r) in self.cores.iter_mut().zip(counted) {
            core.residency = r.1.clone();
        }
    }
}

// MARK: - Memory

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MemoryPressure {
    #[default]
    Normal = 1,
    Warning = 2,
    Critical = 4,
}

impl MemoryPressure {
    #[must_use]
    pub fn from_raw(v: i64) -> Option<Self> {
        match v {
            1 => Some(Self::Normal),
            2 => Some(Self::Warning),
            4 => Some(Self::Critical),
            _ => None,
        }
    }
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Warning => "Warning",
            Self::Critical => "Critical",
        }
    }
}

/// Where the Mac's memory is, from the kernel's own page counts (`host_statistics64`), the way
/// Activity Monitor adds them up, plus what it leaves out. The six kinds (`app`, `wired`,
/// `compressed`, `cached`, `free`, `firmware`) add up to `total` exactly, up to the few pages that
/// move while the kernel is counting.
#[derive(Clone, Debug, PartialEq)]
pub struct MemorySnapshot {
    pub total: u64,
    pub app: u64,
    pub wired: u64,
    pub compressed: u64,
    pub cached: u64,
    pub free: u64,
    /// What was taken at boot, before macOS's memory manager started: installed, but never
    /// macOS's to hand out.
    pub firmware: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub pressure: MemoryPressure,
    /// The kernel's own "memory available" percentage (0...100).
    pub available_percent: i64,
    /// Bytes in a page, what every count in `pages` is counted in.
    pub page_size: u64,
    pub pages: VmPages,
    /// How fast pages moved, a second, over the time since the last reading; none for the first.
    pub rates: Option<VmEvents<f64>>,
    /// Facts only the memory page shows, read while it is open.
    pub detail: Option<MemoryDetail>,
}

impl Default for MemorySnapshot {
    fn default() -> Self {
        MemorySnapshot {
            total: 0,
            app: 0,
            wired: 0,
            compressed: 0,
            cached: 0,
            free: 0,
            firmware: 0,
            swap_used: 0,
            swap_total: 0,
            pressure: MemoryPressure::Normal,
            available_percent: 100,
            page_size: 16384,
            pages: VmPages::default(),
            rates: None,
            detail: None,
        }
    }
}

impl MemorySnapshot {
    /// Matches Activity Monitor's "Memory Used".
    #[must_use]
    pub fn used(&self) -> u64 {
        self.app + self.wired + self.compressed
    }
    #[must_use]
    pub fn used_fraction(&self) -> f64 {
        if self.total == 0 { 0.0 } else { self.used() as f64 / self.total as f64 }
    }
    /// `pages` pages in bytes.
    #[must_use]
    pub fn bytes(&self, pages: u64) -> u64 {
        pages * self.page_size
    }
}

/// The kernel's page counts at one moment, each in pages. `revision` says how much of them the
/// kernel filled: what a later revision added stays zero on an older macOS.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VmPages {
    /// 0 for macOS before 10.9; 6 for macOS 27, which counts everything below.
    pub revision: u8,
    /// Free and holding nothing (the kernel's free count less its read-ahead pages).
    pub free: u64,
    pub active: u64,
    pub inactive: u64,
    /// Read ahead from files and not yet used: counted as free by the kernel, file-backed here.
    pub speculative: u64,
    /// Waiting for the disk before they can be paged out.
    pub throttled: u64,
    pub wired: u64,
    pub purgeable: u64,
    /// Pages the compressor's segments occupy.
    pub compressor: u64,
    /// Anonymous (app) pages and file-backed pages.
    pub internal: u64,
    pub external: u64,
    /// App pages, at their full size, held compressed in memory (revision 1).
    pub in_compressor: u64,
    /// App pages, at their full size, whose compressed copy has gone to swap (revision 2).
    pub swapped: u64,
    /// Pages of the swap files in use (revision 5).
    pub in_swap_files: u64,
    /// Memory tagging's storage: none on a Mac without memory tagging (revision 3).
    pub tag_storage: u64,
    // Revision 6.
    pub firmware: u64,
    pub active_internal: u64,
    pub inactive_internal: u64,
    pub active_external: u64,
    pub inactive_external: u64,
    /// What has happened to pages since the Mac started.
    pub events: VmEvents<u64>,
}

/// What happens to pages, counted: since the Mac started (`u64`), or a second (`f64`), in pages
/// but for the faults.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VmEvents<T> {
    /// Pages read in from files and written back to them.
    pub pageins: T,
    pub pageouts: T,
    pub compressions: T,
    pub decompressions: T,
    pub swapins: T,
    pub swapouts: T,
    /// Shown nowhere: it moves every moment on a running Mac, so a reading whose faults have
    /// not moved is the kernel's copy of its last answer (see `memory`).
    pub faults: T,
}

impl VmEvents<u64> {
    /// Each count's change from `before`, a second over `seconds`. None when any count went
    /// backwards, which only a kernel that restarted its counts would do.
    #[must_use]
    pub fn per_second(&self, before: &VmEvents<u64>, seconds: f64) -> Option<VmEvents<f64>> {
        if !seconds.is_finite() || seconds <= 0.0 {
            return None;
        }
        let d = |now: u64, then: u64| now.checked_sub(then).map(|v| v as f64 / seconds);
        Some(VmEvents {
            pageins: d(self.pageins, before.pageins)?,
            pageouts: d(self.pageouts, before.pageouts)?,
            compressions: d(self.compressions, before.compressions)?,
            decompressions: d(self.decompressions, before.decompressions)?,
            swapins: d(self.swapins, before.swapins)?,
            swapouts: d(self.swapouts, before.swapouts)?,
            faults: d(self.faults, before.faults)?,
        })
    }
}

/// The memory page's own facts, from `sysctl`: each None where this macOS doesn't say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryDetail {
    /// The most swap in use at once since the Mac started.
    pub swap_peak: Option<u64>,
}

// MARK: - GPU

#[derive(Clone, Debug, PartialEq, Default)]
pub struct GpuSnapshot {
    /// Share of the GPU's time (0 to 1) the processes kept it busy: the driver's count of each
    /// one's GPU time, in nanoseconds, summed over the time since the processes were last read.
    /// Not the driver's "Device Utilization %", a whole percent caught at one instant that reads
    /// 0 most of the second while the GPU works in bursts.
    pub utilization: f64,
    pub memory_in_use: u64,
    pub memory_allocated: u64,
    /// Times the driver has had to restart the GPU since the Mac started (`recoveryCount`).
    pub restarts: u64,
    pub available: bool,
    /// How the GPU spent the last sample, from `IOReport`: read only while the GPU page is open.
    pub states: Option<GpuStates>,
    /// Watts, from `IOReport`'s energy model.
    pub power: Option<f64>,
}

/// How the GPU spent one sample, from `IOReport`'s counts of 24 MHz ticks in each of its states.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct GpuStates {
    /// The sample's length, in seconds.
    pub seconds: f64,
    /// Share of the time the GPU was powered on (any speed), 0 to 1.
    pub on: f64,
    /// Each speed the GPU ran at, slowest first, in megahertz, with its share of the whole
    /// sample. Speeds it never ran at are left out.
    pub speeds: Vec<(f64, f64)>,
    /// The fastest the GPU can run, in megahertz.
    pub max_mhz: Option<f64>,
    /// Share of the time the thermal controller (CLTM) held the GPU's clock down.
    pub thermal_limit: Option<f64>,
    /// Share of the time a power limit held it down (the power controller's power, peak power
    /// and power-zone states).
    pub power_limit: Option<f64>,
}

impl GpuStates {
    /// The average clock while the GPU was on, in megahertz; None for a sample it was off for.
    #[must_use]
    pub fn mhz(&self) -> Option<f64> {
        let on: f64 = self.speeds.iter().map(|s| s.1).sum();
        (on > 0.0).then(|| self.speeds.iter().map(|(mhz, share)| mhz * share).sum::<f64>() / on)
    }
}

// MARK: - Disk

#[derive(Clone, Debug, PartialEq, Default)]
pub struct VolumeInfo {
    pub name: String,
    pub total: u64,
    /// Free for important use, as Finder counts it: free space and what macOS can purge.
    pub available: u64,
    /// Free outright, nothing purged (kCFURLVolumeAvailableCapacityKey); 0 when unknown.
    pub free: u64,
    pub is_boot: bool,
    pub file_system: String,
    pub internal: bool,
    pub ejectable: bool,
    pub read_only: bool,
    /// Where it is mounted ("/", "/Volumes/Backup"), from `getmntinfo`.
    pub mount_point: String,
    /// Whether it is encrypted; None when not said.
    pub encrypted: Option<bool>,
}

impl VolumeInfo {
    #[must_use]
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
    /// Space macOS frees when something needs it: caches, iCloud copies, old updates.
    #[must_use]
    pub fn purgeable(&self) -> u64 {
        if self.free == 0 { 0 } else { self.available.saturating_sub(self.free) }
    }
    #[must_use]
    pub fn used_fraction(&self) -> f64 {
        if self.total == 0 { 0.0 } else { self.used() as f64 / self.total as f64 }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DiskSnapshot {
    pub volumes: Vec<VolumeInfo>,
    /// How the startup disk's container is shared out, where it is APFS.
    pub startup: Option<StartupLayout>,
    /// The drive the Mac starts from.
    pub drive: Option<DriveInfo>,
    /// Bytes a second read from and written to the drives, disk images left out.
    pub read_rate: f64,
    pub write_rate: f64,
    /// Every drive's requests over the last interval together, disk images left out; None
    /// until two readings have been taken.
    pub rates: Option<IoRates>,
    /// What the drives have done since Velm started, disk images left out.
    pub session: IoCounters,
    /// Every block device holding media: drives, a card in the reader, disk images.
    pub devices: Vec<BlockDevice>,
    /// The startup SSD's own health log, read only while the Disk page is open.
    pub health: Option<crate::nvme::DriveHealth>,
    /// When the Mac started (`kern.boottime`): the built-in drive counts from then.
    pub booted: Date,
    /// When the drives' counts were read: each rate is over the time between two such reads.
    pub counted_at: Date,
}

/// A block device's own counts since it appeared, since the Mac started for a built-in drive
/// (`IOBlockStorageDriver`'s "Statistics"). The times are each request's time from being handed
/// to the drive to coming back, summed, in nanoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct IoCounters {
    pub bytes_read: u64,
    pub bytes_written: u64,
    pub reads: u64,
    pub writes: u64,
    pub read_ns: u64,
    pub write_ns: u64,
    pub read_errors: u64,
    pub write_errors: u64,
    pub read_retries: u64,
    pub write_retries: u64,
}

impl IoCounters {
    fn fields(&self) -> [u64; 10] {
        [self.bytes_read, self.bytes_written, self.reads, self.writes, self.read_ns, self.write_ns, self.read_errors, self.write_errors, self.read_retries, self.write_retries]
    }

    fn from_fields(f: [u64; 10]) -> IoCounters {
        let [bytes_read, bytes_written, reads, writes, read_ns, write_ns, read_errors, write_errors, read_retries, write_retries] = f;
        IoCounters { bytes_read, bytes_written, reads, writes, read_ns, write_ns, read_errors, write_errors, read_retries, write_retries }
    }

    /// What changed since `earlier`, or None when any count went back: the device was reset,
    /// and its counts started again.
    #[must_use]
    pub fn since(&self, earlier: &IoCounters) -> Option<IoCounters> {
        let (now, then) = (self.fields(), earlier.fields());
        let mut out = [0; 10];
        for ((o, n), t) in out.iter_mut().zip(now).zip(then) {
            *o = n.checked_sub(t)?;
        }
        Some(IoCounters::from_fields(out))
    }

    pub fn add(&mut self, other: &IoCounters) {
        let (mine, theirs) = (self.fields(), other.fields());
        *self = IoCounters::from_fields(std::array::from_fn(|i| mine[i].saturating_add(theirs[i])));
    }

    #[must_use]
    pub fn errors(&self) -> u64 {
        self.read_errors + self.write_errors
    }

    #[must_use]
    pub fn retries(&self) -> u64 {
        self.read_retries + self.write_retries
    }
}

/// What moved over one interval, each a second. A queue is the requests outstanding on
/// average: each request's time summed, over the interval's (Little's law), so a queue over the
/// requests a second is the time each took.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct IoRates {
    pub read_bytes: f64,
    pub write_bytes: f64,
    pub reads: f64,
    pub writes: f64,
    pub read_queue: f64,
    pub write_queue: f64,
}

impl IoRates {
    #[must_use]
    pub fn over(d: &IoCounters, interval: f64) -> IoRates {
        let per = |n: u64| n as f64 / interval;
        IoRates {
            read_bytes: per(d.bytes_read),
            write_bytes: per(d.bytes_written),
            reads: per(d.reads),
            writes: per(d.writes),
            read_queue: per(d.read_ns) / 1e9,
            write_queue: per(d.write_ns) / 1e9,
        }
    }

    pub fn add(&mut self, o: &IoRates) {
        self.read_bytes += o.read_bytes;
        self.write_bytes += o.write_bytes;
        self.reads += o.reads;
        self.writes += o.writes;
        self.read_queue += o.read_queue;
        self.write_queue += o.write_queue;
    }

    #[must_use]
    pub fn ops(&self) -> f64 {
        self.reads + self.writes
    }

    /// Seconds a request took on average, reads, writes and both; None with no requests.
    #[must_use]
    pub fn read_latency(&self) -> Option<f64> {
        (self.reads > 0.0).then(|| self.read_queue / self.reads)
    }
    #[must_use]
    pub fn write_latency(&self) -> Option<f64> {
        (self.writes > 0.0).then(|| self.write_queue / self.writes)
    }
    #[must_use]
    pub fn latency(&self) -> Option<f64> {
        (self.ops() > 0.0).then(|| (self.read_queue + self.write_queue) / self.ops())
    }
}

/// Where a block device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DeviceKind {
    #[default]
    Internal,
    External,
    /// A disk image: what it reads and writes reaches a drive as reads and writes of its file,
    /// so it is left out of the drives' figures rather than counted twice.
    Image,
}

impl DeviceKind {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            DeviceKind::Internal => "Internal",
            DeviceKind::External => "External",
            DeviceKind::Image => "Disk image",
        }
    }
}

/// One block device and what it has done.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BlockDevice {
    /// The product name `IOKit` gives ("APPLE SSD AP1024Z", "Disk Image").
    pub name: String,
    /// The whole disk's BSD name ("disk0").
    pub bsd: String,
    pub kind: DeviceKind,
    /// "Apple Fabric", "USB", "Thunderbolt", "Virtual Interface".
    pub interconnect: String,
    pub size: u64,
    /// The Mac starts from it.
    pub startup: bool,
    /// Its counts since it appeared.
    pub counters: IoCounters,
    /// Over the last interval; None for its first reading.
    pub rates: Option<IoRates>,
}

/// The space each of the startup container's volumes takes (`ATTR_VOL_SPACEUSED`), as `df` and
/// Disk Utility report it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StartupLayout {
    /// The sealed macOS volume, mounted read-only at /.
    pub system: u64,
    /// The Data volume: apps, files and settings, purgeable space included.
    pub data: u64,
    /// The VM volume: swap files and the sleep image.
    pub swap: u64,
    /// The Data volume is encrypted (`FileVault`).
    pub encrypted: bool,
}

impl StartupLayout {
    /// What macOS itself takes beyond the system volume, within a container of `total` with
    /// `free` left: Preboot, Recovery, Update and snapshots, the part no mounted volume names.
    #[must_use]
    pub fn support(&self, total: u64, free: u64) -> u64 {
        total.saturating_sub(free).saturating_sub(self.system + self.data + self.swap)
    }
}

/// The startup drive as `IOKit` describes it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DriveInfo {
    pub model: String,
    /// "Apple Fabric", "PCI-Express", "SATA".
    pub interconnect: String,
    pub internal: bool,
    pub solid_state: bool,
    /// Raw size of the whole disk, in bytes; 0 when unknown.
    pub size: u64,
    /// macOS tells the drive which blocks are free (TRIM, "Unmap" in `IOStorageFeatures`).
    pub trim: Option<bool>,
    /// The whole disk's BSD name ("disk0").
    pub bsd: String,
}

impl DiskSnapshot {
    #[must_use]
    pub fn boot(&self) -> Option<&VolumeInfo> {
        self.volumes.iter().find(|v| v.is_boot).or(self.volumes.first())
    }
}

// MARK: - Network

// The network's readings live with the code that reads them.
pub use crate::network::{LinkCounters, LinkRates, NetworkDetail, NetworkInterface, NetworkSnapshot, Route, WifiInfo};

// MARK: - Battery

#[derive(Clone, Debug, PartialEq, Default)]
pub struct BatterySnapshot {
    pub present: bool,
    pub percent: i64,
    pub is_charging: bool,
    pub on_ac: bool,
    pub fully_charged: bool,
    /// Minutes until empty (on battery) or full (charging). None while macOS is still estimating.
    pub minutes_remaining: Option<i64>,
    pub cycle_count: Option<i64>,
    pub design_cycles: Option<i64>,
    /// Maximum capacity relative to design, 0...100.
    pub health_percent: Option<i64>,
    pub condition: Option<String>,
    pub temperature: Option<f64>,
    pub voltage: f64,
    /// Amps. Negative while discharging.
    pub amperage: f64,
    /// Watts the whole Mac is drawing right now, when macOS reports it.
    pub system_power: Option<f64>,
    pub adapter_watts: Option<i64>,
    /// What only the Battery page shows, read only while it is open.
    pub detail: Option<Box<BatteryDetail>>,
}

impl BatterySnapshot {
    /// Watts flowing into (+) or out of (−) the battery.
    #[must_use]
    pub fn battery_power(&self) -> f64 {
        self.voltage * self.amperage
    }
}

/// What the Battery page shows beyond the battery menu's figures, from `AppleSmartBattery` and the
/// nodes under it, in milliamp-hours, volts, watts and degrees. Each is None where this Mac's
/// gauge leaves the key out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BatteryDetail {
    /// The charge left and a full charge now, as the gauge measures them (AppleRaw…Capacity), and
    /// a full charge when new.
    pub remaining_mah: Option<i64>,
    pub full_mah: Option<i64>,
    pub design_mah: Option<i64>,
    /// The pack's own temperature, °C (the pack node's Temperature, in hundredths).
    pub pack_temperature: Option<f64>,
    /// The power flowing, from the gauge's telemetry: what comes in from the adapter, and its two
    /// parts, what the Mac uses and what goes to the battery (positive into it), which add up to
    /// it to the milliwatt.
    pub input_watts: Option<f64>,
    pub mac_watts: Option<f64>,
    pub battery_watts: Option<f64>,
    /// The volts coming in (`SystemVoltageIn`). Not shown: the Sensors tests hold the charger
    /// port's voltage to it, as a second source that shares nothing with the SMC.
    pub input_volts: Option<f64>,
    pub adapter: Option<Adapter>,
    /// Seconds the charger has held back because the battery was warm (`TimeChargingThermallyLimited`).
    pub thermally_limited: Option<i64>,
    /// Each group of cells' voltage, in the order the registry lists them.
    pub cell_volts: Vec<f64>,
    /// The coldest and hottest the pack has been since it was made, °C (`LifetimeData`).
    pub coldest: Option<f64>,
    pub hottest: Option<f64>,
}

/// The power adapter, as it told the Mac about itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adapter {
    pub description: Option<String>,
    pub watts: Option<i64>,
}

// MARK: - Sensors

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SensorGroup {
    Cpu,
    Gpu,
    Storage,
    Battery,
    Wireless,
    Charger,
    Enclosure,
    Other,
}

impl SensorGroup {
    pub const ALL: [SensorGroup; 8] = [
        SensorGroup::Cpu,
        SensorGroup::Gpu,
        SensorGroup::Storage,
        SensorGroup::Battery,
        SensorGroup::Wireless,
        SensorGroup::Charger,
        SensorGroup::Enclosure,
        SensorGroup::Other,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            SensorGroup::Cpu => "CPU",
            SensorGroup::Gpu => "GPU",
            SensorGroup::Storage => "SSD",
            SensorGroup::Battery => "Battery",
            SensorGroup::Wireless => "Wi-Fi",
            SensorGroup::Charger => "Charger",
            SensorGroup::Enclosure => "Palm rest",
            SensorGroup::Other => "Other",
        }
    }

    /// The chip itself, whose heat the headline and alerts are about.
    #[must_use]
    pub fn is_chip(self) -> bool {
        matches!(self, SensorGroup::Cpu | SensorGroup::Gpu)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TemperatureReading {
    pub name: String,
    pub group: SensorGroup,
    pub celsius: f64,
    /// The SMC key it is kept under ("`Tp0C`"), which a HID service carries as its location;
    /// empty when it has none.
    pub key: String,
    /// The HID service's own name ("PMU tdie6") when it was read through HID, not the SMC.
    pub vendor: Option<String>,
    /// Set on the part's own reading (the drive's health log, the battery pack), which stands
    /// for its group beside the group's sensors.
    pub own: bool,
}

impl TemperatureReading {
    /// A reading with no key or vendor name, as tests and other sources build one.
    pub fn new(name: impl Into<String>, group: SensorGroup, celsius: f64) -> TemperatureReading {
        TemperatureReading { name: name.into(), group, celsius, key: String::new(), vendor: None, own: false }
    }
    /// A part's own reading, which stands for its group.
    pub fn own(name: impl Into<String>, group: SensorGroup, celsius: f64) -> TemperatureReading {
        TemperatureReading { own: true, ..TemperatureReading::new(name, group, celsius) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FanReading {
    pub id: usize,
    pub rpm: f64,
    pub min_rpm: f64,
    pub max_rpm: f64,
    /// The speed the SMC is steering the fan towards, when it reports one.
    pub target_rpm: Option<f64>,
    /// Set when something has taken the fan out of the SMC's automatic control.
    pub manual: bool,
}

/// What one USB-C port is carrying, from the SMC's power-delivery keys.
#[derive(Clone, Debug, PartialEq)]
pub struct PortReading {
    /// The SMC's own port number (D1, D2), from 1.
    pub id: usize,
    /// What the port's power-delivery controller calls the partner ("pd charger").
    pub partner: Option<String>,
    pub volts: f64,
    pub amps: f64,
}

impl PortReading {
    #[must_use]
    pub fn watts(&self) -> f64 {
        self.volts * self.amps
    }
    /// Something is on the port and the bus is powered.
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.volts >= 0.5
    }
}

/// How hard macOS is holding the Mac back for heat, as its thermal pressure notification says
/// (`com.apple.system.thermalpressurelevel`): finer than `ThermalLevel`, and the one the
/// system itself acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ThermalPressure {
    Nominal,
    Moderate,
    Heavy,
    Trapping,
    Sleeping,
}

impl ThermalPressure {
    /// From the notification's state (`OSThermalPressureLevel`).
    #[must_use]
    pub fn from_level(level: u64) -> Option<ThermalPressure> {
        Some(match level {
            0 => ThermalPressure::Nominal,
            1 => ThermalPressure::Moderate,
            2 => ThermalPressure::Heavy,
            3 => ThermalPressure::Trapping,
            4 => ThermalPressure::Sleeping,
            _ => return None,
        })
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            ThermalPressure::Nominal => "Nominal",
            ThermalPressure::Moderate => "Moderate",
            ThermalPressure::Heavy => "Heavy",
            ThermalPressure::Trapping => "Critical",
            ThermalPressure::Sleeping => "Forcing sleep",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum ThermalLevel {
    #[default]
    Nominal,
    Fair,
    Serious,
    Critical,
}

impl ThermalLevel {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            // ProcessInfo.ThermalState's own names.
            ThermalLevel::Nominal => "Nominal",
            ThermalLevel::Fair => "Fair",
            ThermalLevel::Serious => "Serious",
            ThermalLevel::Critical => "Critical",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SensorSnapshot {
    pub temperatures: Vec<TemperatureReading>,
    pub fans: Vec<FanReading>,
    pub thermal: ThermalLevel,
    /// The thermal pressure level, when the system publishes one.
    pub pressure: Option<ThermalPressure>,
    pub ports: Vec<PortReading>,
    /// Degrees the lid is open, from the hinge sensor on recent `MacBooks`.
    pub lid_angle: Option<f64>,
    /// Lux at the ambient light sensor.
    pub ambient_lux: Option<f64>,
    /// The colour temperature of that light, in kelvin.
    pub light_kelvin: Option<f64>,
}

impl SensorSnapshot {
    /// The hottest part of the chip, or of anything when no chip sensor reads. A warm charger
    /// or palm rest is shown in its own row, not as the Mac's temperature.
    #[must_use]
    pub fn hottest(&self) -> Option<&TemperatureReading> {
        let hottest = |chip: bool| self.temperatures.iter().filter(|t| !chip || t.group.is_chip()).max_by(|a, b| a.celsius.total_cmp(&b.celsius));
        hottest(true).or_else(|| hottest(false))
    }
    /// How many sensors `hottest` chose from.
    #[must_use]
    pub fn chip_count(&self) -> usize {
        match self.temperatures.iter().filter(|t| t.group.is_chip()).count() {
            0 => self.temperatures.len(),
            n => n,
        }
    }
}

// MARK: - Processes

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ProcessSample {
    pub pid: Pid,
    pub ppid: Pid,
    pub responsible_pid: Pid,
    pub uid: Uid,
    pub user: String,
    pub name: String,
    pub path: String,
    pub start_time: Date,
    /// Percent of one core. 100 means a full core.
    pub cpu: f64,
    pub memory: u64,
    pub disk_read_rate: f64,
    pub disk_write_rate: f64,
    /// Watts attributed to this process by the kernel's energy accounting.
    pub power: f64,
    /// Nanojoules the kernel billed this process since the list was last read: 0 when it can't
    /// be measured, for a first reading, or when its counter went back.
    pub energy_nj: u64,
    pub net_in_rate: f64,
    pub net_out_rate: f64,
    pub is_suspended: bool,
    /// True when the kernel won't hand us detailed accounting and we fall back to `ps`.
    pub is_restricted: bool,
    pub is_system: bool,
    /// Percent of the GPU's time this process kept it busy. 100 means the whole GPU.
    pub gpu: f64,
}

impl ProcessSample {
    /// A sample with every figure at zero, for building test data.
    #[must_use]
    pub fn blank(pid: Pid, name: &str, path: &str) -> ProcessSample {
        ProcessSample { pid, ppid: 1, responsible_pid: pid, uid: 501, name: name.into(), path: path.into(), start_time: DISTANT_PAST, ..Default::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct AppGroup {
    pub id: String,
    pub name: String,
    pub bundle_path: Option<String>,
    pub leader_pid: Pid,
    pub pids: Vec<Pid>,
    pub cpu: f64,
    pub memory: u64,
    pub power: f64,
    /// Nanojoules its measured processes were billed since the list was last read.
    pub energy_nj: u64,
    pub disk_rate: f64,
    pub net_in_rate: f64,
    pub net_out_rate: f64,
    pub is_system: bool,
    pub is_suspended: bool,
    pub start_time: Date,
    /// How many of its processes macOS lets Velm measure in detail (power, disk, peak memory).
    pub measured_count: usize,
    /// Percent of the GPU's time its processes kept it busy, together.
    pub gpu: f64,
}

impl AppGroup {
    /// True when none of its processes can be measured: power and disk are unknown, not zero.
    #[must_use]
    pub fn is_restricted(&self) -> bool {
        self.measured_count == 0
    }
    #[must_use]
    pub fn process_count(&self) -> usize {
        self.pids.len()
    }
    #[must_use]
    pub fn net_rate(&self) -> f64 {
        self.net_in_rate + self.net_out_rate
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ProcessSnapshot {
    pub processes: Vec<ProcessSample>,
    pub apps: Vec<AppGroup>,
    /// Share of the GPU's time (0 to 1) every process together kept it busy since the list was
    /// last read; None for the first reading.
    pub gpu_busy: Option<f64>,
    /// When the list was read; 0 for the default. A snapshot carried between reads keeps its
    /// time, so a consumer that sums per-read figures can tell a copy from a new reading.
    pub read_at: Date,
    /// Seconds since the list before it was read; 0 for a first reading.
    pub interval: f64,
}

impl ProcessSnapshot {
    #[must_use]
    pub fn process(&self, pid: Pid) -> Option<&ProcessSample> {
        self.processes.iter().find(|p| p.pid == pid)
    }
}

// MARK: - Developer

#[derive(Clone, Debug, PartialEq)]
pub struct ListeningPort {
    pub port: u16,
    pub pid: Pid,
    pub process_name: String,
    pub is_local_only: bool,
    pub is_ipv6: bool,
    /// The address it listens on: `127.0.0.1`, `[::1]`, or `*` for every address.
    pub address: String,
    /// True for macOS services such as `AirPlay`, which a person should not be offered to stop.
    pub is_system: bool,
    pub project: Option<String>,
    pub cwd: Option<String>,
    pub app_name: Option<String>,
}

impl ListeningPort {
    #[must_use]
    pub fn id(&self) -> String {
        format!("{}:{}:{}", self.pid, self.port, if self.is_ipv6 { 6 } else { 4 })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentSession {
    pub pid: Pid,
    pub agent: String,
    pub project: String,
    pub cwd: String,
    pub start_time: Date,
    pub cpu: f64,
    pub memory: u64,
    pub child_count: usize,
    /// True while the session is doing something, and for a few seconds after: agents work in
    /// bursts, and a label that flickered with every pause would say nothing.
    pub is_working: bool,
}

impl AgentSession {
    /// CPU, as a percentage of one core, above which a session counts as working.
    pub const WORKING_CPU: f64 = 1.0;
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DeveloperSnapshot {
    pub ports: Vec<ListeningPort>,
    pub agents: Vec<AgentSession>,
}

/// Everything Velm knows about the Mac at one instant.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Snapshot {
    pub date: Date,
    pub cpu: CpuSnapshot,
    pub memory: MemorySnapshot,
    pub gpu: GpuSnapshot,
    pub disk: DiskSnapshot,
    pub network: NetworkSnapshot,
    pub battery: BatterySnapshot,
    pub sensors: SensorSnapshot,
    /// Shared, not copied: the list is read every few seconds at most, while a sample is
    /// taken every second, and each copy would be hundreds of processes and their names.
    pub processes: std::sync::Arc<ProcessSnapshot>,
    /// The agents and listening ports, only for a pass that was asked for them; None until the
    /// first such reading, so a page never takes "not read yet" for "nothing running".
    pub developer: Option<DeveloperSnapshot>,
}

impl Snapshot {
    #[must_use]
    pub fn new() -> Snapshot {
        Snapshot { date: crate::sys::now(), ..Default::default() }
    }
}

//! Everything Velm knows about the Mac at one instant.

use crate::sys::{Date, DISTANT_PAST};

pub type Pid = i32;
pub type Uid = u32;

// MARK: - CPU

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CoreKind {
    Efficiency,
    Performance,
    SuperCore,
}

impl CoreKind {
    pub fn label(self) -> &'static str {
        match self {
            CoreKind::Efficiency => "Efficiency",
            CoreKind::Performance => "Performance",
            CoreKind::SuperCore => "Super",
        }
    }
    /// Higher is faster. Used to list the fastest cores first.
    pub fn rank(self) -> i32 {
        match self {
            CoreKind::Efficiency => 0,
            CoreKind::Performance => 1,
            CoreKind::SuperCore => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CoreLoad {
    pub kind: CoreKind,
    pub user: f64,
    pub system: f64,
}

impl CoreLoad {
    pub fn total(&self) -> f64 {
        self.user + self.system
    }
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
    /// Each kind of core's average clock while running, from IOReport. Empty while the CPU and
    /// GPU pages are closed, since reading them costs a few milliseconds.
    pub clocks: Vec<ClusterClock>,
    /// Watts the CPU is drawing, when IOReport's energy model reports it without root.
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
    pub fn clock(&self, kind: CoreKind) -> Option<&ClusterClock> {
        self.clocks.iter().find(|c| c.kind == kind)
    }
}

impl CpuSnapshot {
    pub fn total(&self) -> f64 {
        self.user + self.system
    }

    /// How many cores the Mac has: the ones measured, or the system's count before any are.
    pub fn core_count(&self) -> usize {
        (if self.cores.is_empty() { crate::sys::processor_count() } else { self.cores.len() }).max(1)
    }

    /// A process's CPU, given in percent of one core, as a percent of the whole Mac.
    pub fn share(&self, percent_of_core: f64) -> f64 {
        percent_of_core / self.core_count() as f64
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
    pub fn from_raw(v: i64) -> Option<Self> {
        match v {
            1 => Some(Self::Normal),
            2 => Some(Self::Warning),
            4 => Some(Self::Critical),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Warning => "Warning",
            Self::Critical => "Critical",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemorySnapshot {
    pub total: u64,
    pub app: u64,
    pub wired: u64,
    pub compressed: u64,
    pub cached: u64,
    pub free: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub pressure: MemoryPressure,
    /// The kernel's own "memory available" percentage (0...100).
    pub available_percent: i64,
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
            swap_used: 0,
            swap_total: 0,
            pressure: MemoryPressure::Normal,
            available_percent: 100,
        }
    }
}

impl MemorySnapshot {
    /// Matches Activity Monitor's "Memory Used".
    pub fn used(&self) -> u64 {
        self.app + self.wired + self.compressed
    }
    pub fn used_fraction(&self) -> f64 {
        if self.total == 0 { 0.0 } else { self.used() as f64 / self.total as f64 }
    }
}

// MARK: - GPU

#[derive(Clone, Debug, PartialEq, Default)]
pub struct GpuSnapshot {
    pub name: String,
    pub utilization: f64,
    pub memory_in_use: u64,
    pub memory_allocated: u64,
    pub available: bool,
    /// Megahertz averaged over the time the GPU was on, and its top clock, from IOReport.
    pub clock_mhz: Option<f64>,
    pub max_mhz: Option<f64>,
    /// Watts, from IOReport's energy model.
    pub power: Option<f64>,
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
}

impl VolumeInfo {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
    /// Space macOS frees when something needs it: caches, iCloud copies, old updates.
    pub fn purgeable(&self) -> u64 {
        if self.free == 0 { 0 } else { self.available.saturating_sub(self.free) }
    }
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
    pub read_rate: f64,
    pub write_rate: f64,
    pub total_read: u64,
    pub total_written: u64,
}

/// The space each of the startup container's volumes takes (ATTR_VOL_SPACEUSED), as `df` and
/// Disk Utility report it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StartupLayout {
    /// The sealed macOS volume, mounted read-only at /.
    pub system: u64,
    /// The Data volume: apps, files and settings, purgeable space included.
    pub data: u64,
    /// The VM volume: swap files and the sleep image.
    pub swap: u64,
    /// The Data volume is encrypted (FileVault).
    pub encrypted: bool,
}

impl StartupLayout {
    /// What macOS itself takes beyond the system volume, within a container of `total` with
    /// `free` left: Preboot, Recovery, Update and snapshots, the part no mounted volume names.
    pub fn support(&self, total: u64, free: u64) -> u64 {
        total.saturating_sub(free).saturating_sub(self.system + self.data + self.swap)
    }
}

/// The startup drive as IOKit describes it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DriveInfo {
    pub model: String,
    /// "Apple Fabric", "PCI-Express", "SATA".
    pub interconnect: String,
    pub internal: bool,
    pub solid_state: bool,
    /// Raw size of the whole disk, in bytes; 0 when unknown.
    pub size: u64,
    /// macOS tells the drive which blocks are free (TRIM, "Unmap" in IOStorageFeatures).
    pub trim: Option<bool>,
}

impl DiskSnapshot {
    pub fn boot(&self) -> Option<&VolumeInfo> {
        self.volumes.iter().find(|v| v.is_boot).or(self.volumes.first())
    }
}

// MARK: - Network

#[derive(Clone, Debug, PartialEq, Default)]
pub struct NetworkInterface {
    pub name: String,
    pub ipv4: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct NetworkSnapshot {
    pub down_rate: f64,
    pub up_rate: f64,
    pub session_in: u64,
    pub session_out: u64,
    pub primary_interface: Option<String>,
    pub primary_kind: Option<String>,
    pub router: Option<String>,
    pub dns: Vec<String>,
    pub interfaces: Vec<NetworkInterface>,
    pub vpn_active: bool,
}

impl NetworkSnapshot {
    pub fn primary(&self) -> Option<&NetworkInterface> {
        let name = self.primary_interface.as_ref()?;
        self.interfaces.iter().find(|i| &i.name == name)
    }
}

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
}

impl BatterySnapshot {
    /// Watts flowing into (+) or out of (−) the battery.
    pub fn battery_power(&self) -> f64 {
        self.voltage * self.amperage
    }
}

// MARK: - Sensors

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    pub fn is_chip(self) -> bool {
        matches!(self, SensorGroup::Cpu | SensorGroup::Gpu)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TemperatureReading {
    pub name: String,
    pub group: SensorGroup,
    pub celsius: f64,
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
    pub fn watts(&self) -> f64 {
        self.volts * self.amps
    }
    /// Something is on the port and the bus is powered.
    pub fn is_live(&self) -> bool {
        self.volts >= 0.5
    }
}

impl FanReading {
    pub fn fraction(&self) -> f64 {
        if self.max_rpm <= self.min_rpm {
            return 0.0;
        }
        ((self.rpm - self.min_rpm) / (self.max_rpm - self.min_rpm)).clamp(0.0, 1.0)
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
    pub ports: Vec<PortReading>,
    /// Degrees the lid is open, from the hinge sensor on recent MacBooks.
    pub lid_angle: Option<f64>,
    /// Lux at the ambient light sensor.
    pub ambient_lux: Option<f64>,
    /// The colour temperature of that light, in kelvin.
    pub light_kelvin: Option<f64>,
}

impl SensorSnapshot {
    /// The hottest part of the chip, or of anything when no chip sensor reads. A warm charger
    /// or palm rest is shown in its own row, not as the Mac's temperature.
    pub fn hottest(&self) -> Option<&TemperatureReading> {
        let hottest = |chip: bool| self.temperatures.iter().filter(|t| !chip || t.group.is_chip()).max_by(|a, b| a.celsius.total_cmp(&b.celsius));
        hottest(true).or_else(|| hottest(false))
    }
    /// How many sensors `hottest` chose from.
    pub fn chip_count(&self) -> usize {
        match self.temperatures.iter().filter(|t| t.group.is_chip()).count() {
            0 => self.temperatures.len(),
            n => n,
        }
    }
    pub fn cpu_average(&self) -> Option<f64> {
        let cpu: Vec<f64> = self.temperatures.iter().filter(|t| t.group == SensorGroup::Cpu).map(|t| t.celsius).collect();
        if cpu.is_empty() { None } else { Some(cpu.iter().sum::<f64>() / cpu.len() as f64) }
    }
}

// MARK: - Processes

#[derive(Clone, Debug, PartialEq)]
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
    pub cpu_time: f64,
    pub disk_read_rate: f64,
    pub disk_write_rate: f64,
    pub disk_read: u64,
    pub disk_written: u64,
    /// Watts attributed to this process by the kernel's energy accounting.
    pub power: f64,
    pub wakeups: f64,
    pub net_in_rate: f64,
    pub net_out_rate: f64,
    pub peak_memory: u64,
    pub is_suspended: bool,
    pub is_translated: bool,
    /// True when the kernel won't hand us detailed accounting and we fall back to `ps`.
    pub is_restricted: bool,
    pub is_system: bool,
    /// Percent of the GPU's time this process kept it busy. 100 means the whole GPU.
    pub gpu: f64,
}

impl ProcessSample {
    /// A sample with every figure at zero, for building test data.
    pub fn blank(pid: Pid, name: &str, path: &str) -> ProcessSample {
        ProcessSample {
            pid,
            ppid: 1,
            responsible_pid: pid,
            uid: 501,
            user: String::new(),
            name: name.into(),
            path: path.into(),
            start_time: DISTANT_PAST,
            cpu: 0.0,
            memory: 0,
            cpu_time: 0.0,
            disk_read_rate: 0.0,
            disk_write_rate: 0.0,
            disk_read: 0,
            disk_written: 0,
            power: 0.0,
            wakeups: 0.0,
            net_in_rate: 0.0,
            net_out_rate: 0.0,
            peak_memory: 0,
            is_suspended: false,
            is_translated: false,
            is_restricted: false,
            is_system: false,
            gpu: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppGroup {
    pub id: String,
    pub name: String,
    pub bundle_path: Option<String>,
    pub leader_pid: Pid,
    pub pids: Vec<Pid>,
    pub cpu: f64,
    pub memory: u64,
    pub power: f64,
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
    pub fn is_restricted(&self) -> bool {
        self.measured_count == 0
    }
    pub fn process_count(&self) -> usize {
        self.pids.len()
    }
    pub fn net_rate(&self) -> f64 {
        self.net_in_rate + self.net_out_rate
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ProcessSnapshot {
    pub processes: Vec<ProcessSample>,
    pub apps: Vec<AppGroup>,
}

impl ProcessSnapshot {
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
    /// True for macOS services such as AirPlay, which a person should not be offered to stop.
    pub is_system: bool,
    pub project: Option<String>,
    pub cwd: Option<String>,
    pub app_name: Option<String>,
}

impl ListeningPort {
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
    pub processes: ProcessSnapshot,
    pub developer: DeveloperSnapshot,
}

impl Snapshot {
    pub fn new() -> Snapshot {
        Snapshot { date: crate::sys::now(), ..Default::default() }
    }
}

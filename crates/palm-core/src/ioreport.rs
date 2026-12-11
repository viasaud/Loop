//! Clock speeds and energy from `IOReport`, the kernel's reporting channels: how long each core
//! and the GPU spent at each of their speeds, and the energy the chip's power model counts for
//! its parts. This is what `powermetrics` reads, without the root it asks for. Only some of the
//! energy channels fill in without root (on an M5 Pro, only the GPU's), so a part's power is
//! reported only once its channel has been seen to count.
//!
//! Each reading is a round trip through the power manager whose cost depends on which providers
//! are asked, not how many of their channels: on an M5 Pro, a second apart, the CPU's states
//! take about 7 ms and the GPU's states and energy together under 2. So the sampler only asks
//! while a page that shows the result is open, only for that page's part of the chip, and
//! stops asking for the CPU's energy when its channel stays empty.

use crate::cf::{self, CFArrayRef, CFDictionaryRef, CFIndex, CFMutableDictionaryRef, CFStringRef, CFTypeRef, Value};
use crate::models::{ClusterClock, CoreKind, CoreResidency, GpuStates};
use crate::sys::{ioreg, sysctl, Date};
use std::collections::HashMap;
use std::ffi::c_void;

#[link(name = "IOReport")]
unsafe extern "C" {
    fn IOReportCopyChannelsInGroup(group: CFStringRef, subgroup: CFStringRef, a: u64, b: u64, c: u64) -> CFDictionaryRef;
    fn IOReportMergeChannels(a: CFDictionaryRef, b: CFDictionaryRef, unused: CFTypeRef);
    fn IOReportCreateSubscription(unused: *const c_void, channels: CFMutableDictionaryRef, out: *mut CFMutableDictionaryRef, id: u64, unused2: CFTypeRef) -> CFTypeRef;
    fn IOReportCreateSamples(subscription: CFTypeRef, channels: CFMutableDictionaryRef, unused: CFTypeRef) -> CFDictionaryRef;
    fn IOReportCreateSamplesDelta(a: CFDictionaryRef, b: CFDictionaryRef, unused: CFTypeRef) -> CFDictionaryRef;
    fn IOReportChannelGetGroup(channel: CFDictionaryRef) -> CFStringRef;
    fn IOReportChannelGetSubGroup(channel: CFDictionaryRef) -> CFStringRef;
    fn IOReportChannelGetChannelName(channel: CFDictionaryRef) -> CFStringRef;
    fn IOReportChannelGetUnitLabel(channel: CFDictionaryRef) -> CFStringRef;
    fn IOReportChannelGetFormat(channel: CFDictionaryRef) -> i32;
    fn IOReportSimpleGetIntegerValue(channel: CFDictionaryRef, index: i32) -> i64;
    fn IOReportStateGetCount(channel: CFDictionaryRef) -> i32;
    fn IOReportStateGetNameForIndex(channel: CFDictionaryRef, index: i32) -> CFStringRef;
    fn IOReportStateGetResidency(channel: CFDictionaryRef, index: i32) -> i64;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFArrayCreateMutable(alloc: CFTypeRef, capacity: CFIndex, callbacks: *const c_void) -> CFTypeRef;
    fn CFArrayAppendValue(array: CFTypeRef, value: CFTypeRef);
    fn CFDictionaryCreateMutableCopy(alloc: CFTypeRef, capacity: CFIndex, dict: CFDictionaryRef) -> CFMutableDictionaryRef;
}

const SIMPLE: i32 = 1;
const STATE: i32 = 2;
const ENERGY: &str = "Energy Model";
const CPU_STATS: &str = "CPU Stats";
const CPU_STATES: &str = "CPU Core Performance States";
const GPU_STATS: &str = "GPU Stats";
const GPU_STATES: &str = "GPU Performance States";
const GPU_CONTROLLER: &str = "GPU Power Controller States";
const GPU_THERMAL: &str = "CLTM-induced GPU Performance States";

/// The part of the chip a page shows: the CPU page its clusters' clocks and power, the GPU page
/// the GPU's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChipPart {
    Cpu,
    Gpu,
}

impl ChipPart {
    fn energy_channel(self) -> &'static str {
        match self {
            ChipPart::Cpu => "CPU Energy",
            ChipPart::Gpu => "GPU Energy",
        }
    }
}

/// What is known of a part's energy channel: how many readings in a row it has counted nothing
/// before it ever counted, or that it has counted. One that never fills in without root is not
/// shown as drawing nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Energy {
    Silent(u32),
    Counted,
}

/// The channels a subscription covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Channels {
    cpu_states: bool,
    gpu_states: bool,
    /// The energy model's channel for this part.
    energy: Option<ChipPart>,
}

/// How many readings the CPU's energy channel may count nothing before it is no longer asked
/// for. A CPU draws something every second, so a channel that stays at zero is one that can't
/// count without root (on an M5 Pro, it never does). The GPU's is always kept: a GPU at rest is
/// powered off and counts nothing, honestly.
const SILENT_LIMIT: u32 = 5;

/// One reading's worth of clocks and power.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChipReading {
    pub clocks: Vec<ClusterClock>,
    /// Each core's kind and own time, in the channels' order, which is the kernel's CPU order;
    /// None for a core whose counts did not cover the reading (see `core_residency`).
    pub cores: Vec<(CoreKind, Option<CoreResidency>)>,
    pub cpu_power: Option<f64>,
    /// How the GPU spent the sample: its speeds, powered-on time and limits.
    pub gpu: Option<GpuStates>,
    pub gpu_power: Option<f64>,
}

pub struct ChipSampler {
    subscription: Option<(Channels, cf::Owned, cf::Owned)>,
    previous: Option<(cf::Owned, Date)>,
    /// The power manager's speed tables, megahertz from slowest to fastest, by name.
    tables: HashMap<String, Vec<f64>>,
    /// Which table each kind of core and the GPU use, chosen once their state counts are known.
    chosen: HashMap<String, Option<Vec<f64>>>,
    top_is_super: bool,
    energy: HashMap<ChipPart, Energy>,
    /// The last reading, handed back once when the channels change and the next delta is a
    /// reading away, so the page's figures don't blink.
    last: Option<ChipReading>,
    /// Each core's counts that fell short of the time that passed, by its place among the
    /// cores' channels, carried into the next reading (see `CarriedCounts`).
    carried: Vec<CarriedCounts>,
}

// The subscription is only used from the thread that owns the sampler.
unsafe impl Send for ChipSampler {}

impl Default for ChipSampler {
    fn default() -> Self {
        Self::new()
    }
}

/// The channels of an `IOReport` dictionary (a sample, a delta or a subscription), borrowed from it.
unsafe fn channels_of(dict: CFTypeRef) -> Option<Vec<CFDictionaryRef>> {
    unsafe {
        let key = cf::string("IOReportChannels");
        let list = cf::CFDictionaryGetValue(dict, key.0) as CFArrayRef;
        (!list.is_null()).then(|| (0..cf::CFArrayGetCount(list)).map(|i| cf::CFArrayGetValueAtIndex(list, i) as CFDictionaryRef).collect())
    }
}

/// A state channel's states by name, each with its residency or, when only the names matter, 0.
unsafe fn states_of(channel: CFDictionaryRef, residency: bool) -> Vec<(String, f64)> {
    unsafe {
        (0..IOReportStateGetCount(channel))
            .map(|k| (text(IOReportStateGetNameForIndex(channel, k)), if residency { IOReportStateGetResidency(channel, k) as f64 } else { 0.0 }))
            .collect()
    }
}

unsafe fn text(s: CFStringRef) -> String {
    if s.is_null() { String::new() } else { unsafe { cf::read_string(s) } }
}

impl ChipSampler {
    pub fn new() -> ChipSampler {
        ChipSampler {
            subscription: None,
            previous: None,
            tables: speed_tables(),
            chosen: HashMap::new(),
            top_is_super: sysctl::string("hw.perflevel0.name").is_some_and(|n| n.eq_ignore_ascii_case("super")),
            energy: HashMap::new(),
            last: None,
            carried: Vec::new(),
        }
    }

    /// What a page showing `part` needs: its states, and its energy unless that channel has
    /// been found not to count.
    fn wanted(&self, part: ChipPart) -> Channels {
        let given_up = part == ChipPart::Cpu && matches!(self.energy.get(&part), Some(Energy::Silent(n)) if *n >= SILENT_LIMIT);
        let energy = (!given_up).then_some(part);
        Channels { cpu_states: part == ChipPart::Cpu, gpu_states: part == ChipPart::Gpu, energy }
    }

    /// Subscribes to `want`, unless already subscribed to exactly that. A new subscription
    /// starts the count again.
    fn subscribe(&mut self, want: Channels) -> Option<()> {
        if self.subscription.as_ref().is_some_and(|(c, _, _)| *c == want) {
            return Some(());
        }
        self.subscription = None;
        self.previous = None;
        unsafe {
            let mut groups = Vec::new();
            if want.energy.is_some() {
                groups.push((ENERGY, None));
            }
            if want.cpu_states {
                groups.push((CPU_STATS, Some(CPU_STATES)));
            }
            if want.gpu_states {
                // One provider: the controller's and the thermal cap's states cost a tenth of a
                // millisecond more than the speeds alone.
                groups.extend([(GPU_STATS, Some(GPU_STATES)), (GPU_STATS, Some(GPU_CONTROLLER)), (GPU_STATS, Some(GPU_THERMAL))]);
            }
            let mut merged: Option<cf::Owned> = None;
            for (group, subgroup) in groups {
                let g = cf::string(group);
                let sg = subgroup.map(cf::string);
                let Some(found) = cf::Owned::new(IOReportCopyChannelsInGroup(g.0, sg.as_ref().map_or(std::ptr::null(), |s| s.0), 0, 0, 0)) else { continue };
                match &merged {
                    None => merged = cf::Owned::new(CFDictionaryCreateMutableCopy(cf::kCFAllocatorDefault, 0, found.0).cast_const()),
                    Some(m) => IOReportMergeChannels(m.0, found.0, std::ptr::null()),
                }
            }
            let merged = merged?;
            // Of the energy model's hundreds of channels, only the part's total is wanted.
            let all = channels_of(merged.0)?;
            let keep = cf::Owned::new(CFArrayCreateMutable(cf::kCFAllocatorDefault, 0, &raw const kCFTypeArrayCallBacks))?;
            for channel in all {
                let group = text(IOReportChannelGetGroup(channel));
                let name = text(IOReportChannelGetChannelName(channel));
                if group != ENERGY || want.energy.is_some_and(|p| name == p.energy_channel()) {
                    CFArrayAppendValue(keep.0, channel);
                }
            }
            cf::CFDictionarySetValue(merged.0.cast_mut(), cf::string("IOReportChannels").0, keep.0);
            let mut subscribed: CFMutableDictionaryRef = std::ptr::null_mut();
            let sub = cf::Owned::new(IOReportCreateSubscription(std::ptr::null(), merged.0.cast_mut(), &raw mut subscribed, 0, std::ptr::null()))?;
            let subscribed = cf::Owned::new(subscribed.cast_const())?;
            self.subscription = Some((want, sub, subscribed));
        }
        Some(())
    }

    /// The clocks and power of `part` since the last call. The first call, and the first after
    /// a gap of more than `stale` seconds or a change of part, only starts the count and
    /// returns None.
    pub fn sample(&mut self, now: Date, stale: f64, part: ChipPart) -> Option<ChipReading> {
        let want = self.wanted(part);
        // Only an energy channel given up on changes the channels of a part already on show:
        // its last reading bridges the one the new subscription needs to start counting.
        let narrowed = self.subscription.as_ref().is_some_and(|(c, _, _)| c.cpu_states == want.cpu_states && c.gpu_states == want.gpu_states && *c != want);
        let bridge = if narrowed { self.last.take() } else { None };
        self.subscribe(want)?;
        let (_, sub, channels) = self.subscription.as_ref()?;
        let current = cf::Owned::new(unsafe { IOReportCreateSamples(sub.0, channels.0.cast_mut(), std::ptr::null()) })?;
        let previous = self.previous.replace((current, now));
        let Some((before, then)) = previous else {
            // A new count: nothing carried belongs to it.
            self.carried.clear();
            return bridge;
        };
        let seconds = now - then;
        if !(0.05..=stale).contains(&seconds) {
            self.carried.clear();
            return bridge;
        }
        let after = &self.previous.as_ref()?.0;
        let delta = cf::Owned::new(unsafe { IOReportCreateSamplesDelta(before.0, after.0, std::ptr::null()) })?;
        let reading = self.read(&delta, seconds);
        self.last = Some(reading.clone());
        Some(reading)
    }

    fn read(&mut self, delta: &cf::Owned, seconds: f64) -> ChipReading {
        let mut reading = ChipReading::default();
        // Per kind of core: residency at each speed, weighted, and in all.
        let mut cores: HashMap<CoreKind, (f64, f64, f64)> = HashMap::new();
        // The GPU's states, its speed table, its power controller's states and its thermal cap.
        let (mut gpu_performance, mut gpu_controller, mut gpu_thermal) = (Vec::new(), Vec::new(), Vec::new());
        let mut gpu_table: Option<Vec<f64>> = None;
        let mut gpu_ticks: Option<f64> = None;
        unsafe {
            let Some(list) = channels_of(delta.0) else { return reading };
            for channel in list {
                let group = text(IOReportChannelGetGroup(channel));
                let name = text(IOReportChannelGetChannelName(channel));
                let format = IOReportChannelGetFormat(channel);
                if group == ENERGY && format == SIMPLE {
                    let Some(part) = [ChipPart::Cpu, ChipPart::Gpu].into_iter().find(|p| name == p.energy_channel()) else { continue };
                    let joules = IOReportSimpleGetIntegerValue(channel, 0) as f64 * joules_per(&text(IOReportChannelGetUnitLabel(channel)));
                    let energy = self.energy.entry(part).or_insert(Energy::Silent(0));
                    if joules > 0.0 {
                        *energy = Energy::Counted;
                    } else if let Energy::Silent(n) = energy {
                        *n += 1;
                    }
                    if *energy == Energy::Counted {
                        let watts = Some((joules / seconds).max(0.0));
                        if part == ChipPart::Cpu { reading.cpu_power = watts } else { reading.gpu_power = watts }
                    }
                    continue;
                }
                if format != STATE {
                    continue;
                }
                let subgroup = text(IOReportChannelGetSubGroup(channel));
                let states = states_of(channel, true);
                if group == CPU_STATS && subgroup == CPU_STATES {
                    let Some(kind) = self.kind_of(&name) else { continue };
                    let prefix = cluster_prefix(&name);
                    let per_second = counts_per_second(&text(IOReportChannelGetUnitLabel(channel)));
                    let place = reading.cores.len();
                    if self.carried.len() <= place {
                        self.carried.resize_with(place + 1, CarriedCounts::default);
                    }
                    // Taken out while the speed table, which the sampler holds, is in use.
                    let mut carried = std::mem::take(&mut self.carried[place]);
                    let table = self.cpu_table(&prefix, &states);
                    if let Some(t) = table {
                        let running: f64 = active(&states).sum();
                        let e = cores.entry(kind).or_insert((0.0, 0.0, *t.last().unwrap_or(&0.0)));
                        e.0 += active(&states).enumerate().map(|(index, r)| r * t[index.min(t.len() - 1)]).sum::<f64>();
                        e.1 += running;
                    }
                    let counted = match per_second {
                        Some(per_second) => carried.add(&states, per_second * seconds, seconds).and_then(|(window, expected, span)| {
                            core_residency(&window, table.map(Vec::as_slice), Some(expected)).map(|r| CoreResidency { span, ..r })
                        }),
                        // A unit not known: the counts are taken as they come, over the reading.
                        None => core_residency(&states, table.map(Vec::as_slice), None).map(|r| CoreResidency { span: seconds, ..r }),
                    };
                    self.carried[place] = carried;
                    reading.cores.push((kind, counted));
                } else if group == GPU_STATS && subgroup == GPU_STATES && name == "GPUPH" {
                    gpu_table = self.gpu_table(&states).cloned();
                    gpu_ticks = counts_per_second(&text(IOReportChannelGetUnitLabel(channel)));
                    gpu_performance = states;
                } else if group == GPU_STATS && subgroup == GPU_CONTROLLER && name == "PWRCTRL" {
                    gpu_controller = states;
                } else if group == GPU_STATS && subgroup == GPU_THERMAL && name == "GPU_CLTM" {
                    gpu_thermal = states;
                }
            }
        }
        if let Some(table) = gpu_table {
            reading.gpu = crate::gpu::states(seconds, gpu_ticks, crate::gpu::GpuTables { performance: &gpu_performance, speeds: &table, controller: &gpu_controller, thermal: &gpu_thermal });
            // The energy was counted over the same stretch as the states, which time it to the
            // tick; `seconds` is from the sampler's pass, which can start tens of milliseconds
            // before this reading.
            if let (Some(watts), Some(s)) = (reading.gpu_power, &reading.gpu) {
                reading.gpu_power = Some(watts * seconds / s.seconds);
            }
        }
        let mut clocks: Vec<ClusterClock> = cores.into_iter().filter(|(_, (_, t, _))| *t > 0.0).map(|(kind, (w, t, max))| ClusterClock { kind, mhz: w / t, max_mhz: max }).collect();
        clocks.sort_by_key(|c| std::cmp::Reverse(c.kind));
        reading.clocks = clocks;
        reading
    }

    /// A core channel's kind, from its cluster letter (`CoreKind::from_cluster`).
    fn kind_of(&self, name: &str) -> Option<CoreKind> {
        CoreKind::from_cluster(name.chars().next()?, self.top_is_super)
    }

    /// The speed table for a CPU cluster with these states, chosen the first time it is asked for.
    fn cpu_table(&mut self, prefix: &str, states: &[(String, f64)]) -> Option<&Vec<f64>> {
        self.chosen_table(prefix, states, true)
    }

    /// The GPU's speed table, chosen the first time it is asked for.
    fn gpu_table(&mut self, states: &[(String, f64)]) -> Option<&Vec<f64>> {
        self.chosen_table("GPU", states, false)
    }

    fn chosen_table(&mut self, prefix: &str, states: &[(String, f64)], cpu: bool) -> Option<&Vec<f64>> {
        let count = active(states).count();
        let tables = &self.tables;
        if !self.chosen.contains_key(prefix) {
            self.chosen.insert(prefix.to_string(), choose_table(tables, prefix, count, cpu));
        }
        self.chosen.get(prefix)?.as_ref()
    }
}

/// A core channel's cluster prefix: its name up to the core's number ("PACC0" gives "PACC").
fn cluster_prefix(name: &str) -> String {
    name.chars().take_while(|c| !c.is_ascii_digit()).collect()
}

/// The residency at each speed, slowest first, leaving out the states where the part is off.
fn active(states: &[(String, f64)]) -> impl Iterator<Item = f64> + '_ {
    states.iter().filter(|(name, _)| !matches!(name.as_str(), "IDLE" | "DOWN" | "OFF")).map(|(_, r)| *r)
}

/// How far a core's counts may stray from the time that passed and still be believed. A core's
/// channel is brought up to date when the core changes state, so a reading can carry a few
/// milliseconds from either side of it; past this, its counts are not of this reading.
pub const COVERAGE_SLACK: f64 = 0.1;

/// One core's time over a reading, from its channel's states (name, counts) in `IOReport`'s order,
/// slowest speed first: the shares running and powered down, and with its speed table
/// (megahertz, slowest first) its clock while running. With `expected`, the counts the time that
/// passed comes to, a channel whose states sum to more than `COVERAGE_SLACK` away from it gives
/// None: shares of a stretch that is not this reading's would be precise and wrong.
pub fn core_residency(states: &[(String, f64)], table: Option<&[f64]>, expected: Option<f64>) -> Option<CoreResidency> {
    // Each core's channel counts every moment in one state or another, so the shares are of
    // the states' sum, not of the seconds asked.
    let whole: f64 = states.iter().map(|s| s.1).sum();
    if whole <= 0.0 || expected.is_some_and(|e| (whole - e).abs() > e * COVERAGE_SLACK) {
        return None;
    }
    let down: f64 = states.iter().filter(|(n, _)| matches!(n.as_str(), "DOWN" | "OFF")).map(|s| s.1).sum();
    let running: f64 = active(states).sum();
    let weighted = table.filter(|t| !t.is_empty()).map(|t| active(states).enumerate().map(|(index, r)| r * t[index.min(t.len() - 1)]).sum::<f64>());
    Some(CoreResidency { active: running / whole, down: down / whole, mhz: weighted.filter(|_| running > 0.0).map(|w| w / running), span: 0.0 })
}

/// A state channel's states as `IOReport` lists them: each name with its counts.
pub(crate) type States = Vec<(String, f64)>;

/// The most readings a core's counts are carried over while they fall short.
pub const CARRY_READINGS: u32 = 4;

/// One core's counts that fell short of the time that passed, waiting for the rest. A core's
/// channel is brought up to date only when the core changes state, so a quiet core's counts for
/// one second can come to 72% of it, and the missing time arrive with the next (113%). The counts
/// are running totals, so added together over readings they cover the time that passed, give or
/// take only the lag at the window's end: shares over such a window are exact for it.
#[derive(Clone, Debug, Default)]
pub struct CarriedCounts {
    states: Vec<(String, f64)>,
    /// The counts the carried readings' time comes to, and that time in seconds.
    expected: f64,
    seconds: f64,
    readings: u32,
}

impl CarriedCounts {
    /// Adds a reading's counts, `expected` what its time comes to. Returns the counts of the
    /// window up to now with what its time comes to and its seconds, once they cover it to
    /// within `COVERAGE_SLACK`; or once too many readings have been carried, or the counts run
    /// over, for `core_residency` to turn down. While they fall short, None.
    pub fn add(&mut self, states: &[(String, f64)], expected: f64, seconds: f64) -> Option<(States, f64, f64)> {
        let same = self.states.len() == states.len() && self.states.iter().zip(states).all(|(a, b)| a.0 == b.0);
        let mut window: Vec<(String, f64)> = states.to_vec();
        if same {
            for (w, carried) in window.iter_mut().zip(&self.states) {
                w.1 += carried.1;
            }
        } else {
            *self = CarriedCounts::default();
        }
        let (expected, seconds, readings) = (self.expected + expected, self.seconds + seconds, self.readings + 1);
        let whole: f64 = window.iter().map(|s| s.1).sum();
        if whole < expected * (1.0 - COVERAGE_SLACK) && readings < CARRY_READINGS {
            *self = CarriedCounts { states: window, expected, seconds, readings };
            return None;
        }
        *self = CarriedCounts::default();
        Some((window, expected, seconds))
    }
}

/// A state channel's counts a second, from its unit: "24Mticks" is the 24 MHz timebase.
pub fn counts_per_second(unit: &str) -> Option<f64> {
    let number = unit.trim().strip_suffix("ticks")?;
    let (digits, scale) = match number.chars().last()? {
        'k' | 'K' => (&number[..number.len() - 1], 1e3),
        'M' => (&number[..number.len() - 1], 1e6),
        'G' => (&number[..number.len() - 1], 1e9),
        _ => (number, 1.0),
    };
    digits.parse::<f64>().ok().filter(|n| *n > 0.0).map(|n| n * scale)
}

fn joules_per(unit: &str) -> f64 {
    match unit.trim() {
        "mJ" => 1e-3,
        "uJ" | "µJ" => 1e-6,
        "nJ" => 1e-9,
        _ => 0.0,
    }
}

/// Picks the power manager's table for a cluster: for a CPU cluster, a table of as many
/// speeds as the cluster has states, in kilohertz (the `-sram` tables); for the GPU, table 9,
/// in hertz. Where several fit, the one the cluster has used on every Apple chip so far comes
/// first (1 for efficiency cores, 5 for the top tier).
pub fn choose_table(tables: &HashMap<String, Vec<f64>>, prefix: &str, count: usize, cpu: bool) -> Option<Vec<f64>> {
    if !cpu {
        return tables.get("voltage-states9").filter(|t| t.len() >= 2).cloned();
    }
    let preferred = match prefix.chars().next() {
        Some('E') => Some("voltage-states1-sram"),
        Some('P') => Some("voltage-states5-sram"),
        _ => None,
    };
    let fits = |t: &Vec<f64>| t.len() == count && t.windows(2).all(|w| w[0] <= w[1]) && t.iter().all(|&f| (300.0..=8000.0).contains(&f));
    if let Some(t) = preferred.and_then(|p| tables.get(p)).filter(|t| fits(t)) {
        return Some(t.clone());
    }
    let mut names: Vec<&String> = tables.keys().filter(|n| n.ends_with("-sram")).collect();
    names.sort_by_key(|n| n.trim_start_matches("voltage-states").trim_end_matches("-sram").parse::<u32>().unwrap_or(u32::MAX));
    names.into_iter().map(|n| &tables[n]).find(|t| fits(t)).cloned()
}

/// Decodes one of the power manager's tables: pairs of little-endian 32-bit words, a speed and
/// a voltage. CPU tables count in kilohertz, the GPU's in hertz; both come back in megahertz,
/// with the GPU's "off" entry (0 Hz) dropped.
pub fn decode_table(name: &str, bytes: &[u8]) -> Vec<f64> {
    let per_mhz = if name.ends_with("-sram") { 1e3 } else { 1e6 };
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| f64::from(u32::from_le_bytes([c[0], c[1], c[2], c[3]])) / per_mhz)
        .filter(|&mhz| mhz > 0.0)
        .collect()
}

/// The power manager's speed tables, from the device tree.
fn speed_tables() -> HashMap<String, Vec<f64>> {
    let mut tables = HashMap::new();
    ioreg::for_each("AppleARMIODevice", |entry| {
        let is_pmgr = matches!(ioreg::property(entry, "name"), Some(Value::Data(d)) if d.split(|&b| b == 0).next() == Some(b"pmgr"));
        if !is_pmgr {
            return;
        }
        for (key, value) in &ioreg::properties(entry) {
            if let (true, Value::Data(bytes)) = (key.starts_with("voltage-states"), value) {
                tables.insert(key.clone(), decode_table(key, bytes));
            }
        }
    });
    tables
}

impl ChipSampler {
    /// The fastest each kind of core and the GPU can run, in megahertz: from one reading's
    /// list of performance states, matched to the power manager's tables. These never change,
    /// so the Specs page asks once.
    pub(crate) fn top_speeds(&mut self) -> (Vec<(CoreKind, f64)>, Option<f64>) {
        let mut cores: Vec<(CoreKind, f64)> = Vec::new();
        let mut gpu = None;
        if self.subscribe(Channels { cpu_states: true, gpu_states: true, energy: None }).is_none() {
            return (cores, gpu);
        }
        let Some((_, sub, channels)) = self.subscription.as_ref() else { return (cores, gpu) };
        let Some(sample) = cf::Owned::new(unsafe { IOReportCreateSamples(sub.0, channels.0.cast_mut(), std::ptr::null()) }) else { return (cores, gpu) };
        unsafe {
            let Some(list) = channels_of(sample.0) else { return (cores, gpu) };
            for channel in list {
                if IOReportChannelGetFormat(channel) != STATE {
                    continue;
                }
                let group = text(IOReportChannelGetGroup(channel));
                let subgroup = text(IOReportChannelGetSubGroup(channel));
                let name = text(IOReportChannelGetChannelName(channel));
                let states = states_of(channel, false);
                if group == CPU_STATS && subgroup == CPU_STATES {
                    let Some(kind) = self.kind_of(&name) else { continue };
                    if cores.iter().any(|(k, _)| *k == kind) {
                        continue;
                    }
                    if let Some(top) = self.cpu_table(&cluster_prefix(&name), &states).and_then(|t| t.last().copied()) {
                        cores.push((kind, top));
                    }
                } else if group == GPU_STATS && subgroup == GPU_STATES && name == "GPUPH" {
                    gpu = self.gpu_table(&states).and_then(|t| t.last().copied());
                }
            }
        }
        cores.sort_by_key(|(k, _)| std::cmp::Reverse(*k));
        (cores, gpu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_cpus_silent_energy_channel_is_given_up() {
        let mut chip = ChipSampler::new();
        assert_eq!(chip.wanted(ChipPart::Cpu), Channels { cpu_states: true, gpu_states: false, energy: Some(ChipPart::Cpu) });
        assert_eq!(chip.wanted(ChipPart::Gpu), Channels { cpu_states: false, gpu_states: true, energy: Some(ChipPart::Gpu) });
        // Five readings of nothing: the CPU's channel can't count here, and is no longer read.
        chip.energy = HashMap::from([(ChipPart::Cpu, Energy::Silent(SILENT_LIMIT)), (ChipPart::Gpu, Energy::Silent(SILENT_LIMIT))]);
        assert_eq!(chip.wanted(ChipPart::Cpu).energy, None);
        // A GPU at rest counts nothing too, honestly: its channel is always read.
        assert_eq!(chip.wanted(ChipPart::Gpu).energy, Some(ChipPart::Gpu));
        // A channel that has counted once is never given up.
        chip.energy.insert(ChipPart::Cpu, Energy::Counted);
        assert_eq!(chip.wanted(ChipPart::Cpu).energy, Some(ChipPart::Cpu));
    }
}


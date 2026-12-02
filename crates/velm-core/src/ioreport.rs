//! Clock speeds and energy from IOReport, the kernel's reporting channels: how long each core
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
use crate::models::{ClusterClock, CoreKind};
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

/// The part of the chip a page shows: the CPU page its clusters' clocks and power, the GPU page
/// the GPU's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChipPart {
    Cpu,
    Gpu,
}

impl ChipPart {
    /// Its slot in the energy channels' bookkeeping.
    fn slot(self) -> usize {
        match self {
            ChipPart::Cpu => 0,
            ChipPart::Gpu => 1,
        }
    }

    fn energy_channel(self) -> &'static str {
        match self {
            ChipPart::Cpu => "CPU Energy",
            ChipPart::Gpu => "GPU Energy",
        }
    }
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
    pub cpu_power: Option<f64>,
    pub gpu_mhz: Option<f64>,
    pub gpu_max_mhz: Option<f64>,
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
    /// Energy channels that have counted something, so a channel that never fills in without
    /// root is not shown as drawing nothing.
    counted: [bool; 2],
    /// Readings in a row each energy channel has counted nothing, before it ever counted.
    silent: [u32; 2],
    /// The last reading, handed back once when the channels change and the next delta is a
    /// reading away, so the page's figures don't blink.
    last: Option<ChipReading>,
}

// The subscription is only used from the thread that owns the sampler.
unsafe impl Send for ChipSampler {}

impl Default for ChipSampler {
    fn default() -> Self {
        Self::new()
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
            counted: [false; 2],
            silent: [0; 2],
            last: None,
        }
    }

    /// What a page showing `part` needs: its states, and its energy unless that channel has
    /// been found not to count.
    fn wanted(&self, part: ChipPart) -> Channels {
        let slot = part.slot();
        let given_up = part == ChipPart::Cpu && !self.counted[slot] && self.silent[slot] >= SILENT_LIMIT;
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
                groups.push((GPU_STATS, Some(GPU_STATES)));
            }
            let mut merged: Option<cf::Owned> = None;
            for (group, subgroup) in groups {
                let g = cf::string(group);
                let sg = subgroup.map(cf::string);
                let Some(found) = cf::Owned::new(IOReportCopyChannelsInGroup(g.0, sg.as_ref().map_or(std::ptr::null(), |s| s.0), 0, 0, 0)) else { continue };
                match &merged {
                    None => merged = cf::Owned::new(CFDictionaryCreateMutableCopy(cf::kCFAllocatorDefault, 0, found.0) as CFTypeRef),
                    Some(m) => IOReportMergeChannels(m.0, found.0, std::ptr::null()),
                }
            }
            let merged = merged?;
            // Of the energy model's hundreds of channels, only the part's total is wanted.
            let key = cf::string("IOReportChannels");
            let all = cf::CFDictionaryGetValue(merged.0, key.0) as CFArrayRef;
            if all.is_null() {
                return None;
            }
            let keep = cf::Owned::new(CFArrayCreateMutable(cf::kCFAllocatorDefault, 0, &kCFTypeArrayCallBacks))?;
            for i in 0..cf::CFArrayGetCount(all) {
                let channel = cf::CFArrayGetValueAtIndex(all, i);
                let group = text(IOReportChannelGetGroup(channel));
                let name = text(IOReportChannelGetChannelName(channel));
                if group != ENERGY || want.energy.is_some_and(|p| name == p.energy_channel()) {
                    CFArrayAppendValue(keep.0, channel);
                }
            }
            cf::CFDictionarySetValue(merged.0 as CFMutableDictionaryRef, key.0, keep.0);
            let mut subscribed: CFMutableDictionaryRef = std::ptr::null_mut();
            let sub = cf::Owned::new(IOReportCreateSubscription(std::ptr::null(), merged.0 as CFMutableDictionaryRef, &mut subscribed, 0, std::ptr::null()))?;
            let subscribed = cf::Owned::new(subscribed as CFTypeRef)?;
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
        let current = cf::Owned::new(unsafe { IOReportCreateSamples(sub.0, channels.0 as CFMutableDictionaryRef, std::ptr::null()) })?;
        let previous = self.previous.replace((current, now));
        let Some((before, then)) = previous else { return bridge };
        let seconds = now - then;
        if !(0.05..=stale).contains(&seconds) {
            return None;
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
        unsafe {
            let key = cf::string("IOReportChannels");
            let list = cf::CFDictionaryGetValue(delta.0, key.0) as CFArrayRef;
            if list.is_null() {
                return reading;
            }
            for i in 0..cf::CFArrayGetCount(list) {
                let channel = cf::CFArrayGetValueAtIndex(list, i);
                let group = text(IOReportChannelGetGroup(channel));
                let name = text(IOReportChannelGetChannelName(channel));
                let format = IOReportChannelGetFormat(channel);
                if group == ENERGY && format == SIMPLE {
                    let joules = IOReportSimpleGetIntegerValue(channel, 0) as f64 * joules_per(&text(IOReportChannelGetUnitLabel(channel)));
                    let slot = if name == "CPU Energy" { 0 } else { 1 };
                    if joules > 0.0 {
                        self.counted[slot] = true;
                    } else if !self.counted[slot] {
                        self.silent[slot] += 1;
                    }
                    if self.counted[slot] {
                        let watts = Some((joules / seconds).max(0.0));
                        if slot == 0 { reading.cpu_power = watts } else { reading.gpu_power = watts }
                    }
                    continue;
                }
                if format != STATE {
                    continue;
                }
                let subgroup = text(IOReportChannelGetSubGroup(channel));
                let states: Vec<(String, f64)> = (0..IOReportStateGetCount(channel)).map(|k| (text(IOReportStateGetNameForIndex(channel, k)), IOReportStateGetResidency(channel, k) as f64)).collect();
                if group == CPU_STATS && subgroup == CPU_STATES {
                    let Some(kind) = self.kind_of(&name) else { continue };
                    let prefix: String = name.chars().take_while(|c| !c.is_ascii_digit()).collect();
                    let Some(table) = self.table_for(&prefix, &states, true) else { continue };
                    let e = cores.entry(kind).or_insert((0.0, 0.0, *table.last().unwrap_or(&0.0)));
                    for (index, residency) in active(&states).enumerate() {
                        e.0 += residency * table[index.min(table.len() - 1)];
                        e.1 += residency;
                    }
                } else if group == GPU_STATS && subgroup == GPU_STATES && name == "GPUPH" {
                    let Some(table) = self.table_for("GPU", &states, false) else { continue };
                    let (mut weighted, mut total) = (0.0, 0.0);
                    for (index, residency) in active(&states).enumerate() {
                        weighted += residency * table[index.min(table.len() - 1)];
                        total += residency;
                    }
                    reading.gpu_max_mhz = table.last().copied();
                    reading.gpu_mhz = (total > 0.0).then(|| weighted / total);
                }
            }
        }
        let mut clocks: Vec<ClusterClock> = cores.into_iter().filter(|(_, (_, t, _))| *t > 0.0).map(|(kind, (w, t, max))| ClusterClock { kind, mhz: w / t, max_mhz: max }).collect();
        clocks.sort_by_key(|c| std::cmp::Reverse(c.kind));
        reading.clocks = clocks;
        reading
    }

    /// A core channel's kind, from its cluster letter: E (efficiency), M (the middle tier on
    /// chips with super cores), P (the top tier).
    fn kind_of(&self, name: &str) -> Option<CoreKind> {
        match name.chars().next()? {
            'E' => Some(CoreKind::Efficiency),
            'P' if self.top_is_super => Some(CoreKind::SuperCore),
            'M' | 'P' => Some(CoreKind::Performance),
            _ => None,
        }
    }

    /// The speed table for a cluster with these states, chosen the first time it is asked for.
    fn table_for(&mut self, prefix: &str, states: &[(String, f64)], cpu: bool) -> Option<&Vec<f64>> {
        let count = active(states).count();
        let tables = &self.tables;
        self.chosen.entry(prefix.to_string()).or_insert_with(|| choose_table(tables, prefix, count, cpu)).as_ref()
    }
}

/// The residency at each speed, slowest first, leaving out the states where the part is off.
fn active(states: &[(String, f64)]) -> impl Iterator<Item = f64> + '_ {
    states.iter().filter(|(name, _)| !matches!(name.as_str(), "IDLE" | "DOWN" | "OFF")).map(|(_, r)| *r)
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
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64 / per_mhz)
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
        for (key, value) in ioreg::properties(entry).iter() {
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
    pub fn top_speeds(&mut self) -> (Vec<(CoreKind, f64)>, Option<f64>) {
        let mut cores: Vec<(CoreKind, f64)> = Vec::new();
        let mut gpu = None;
        if self.subscribe(Channels { cpu_states: true, gpu_states: true, energy: None }).is_none() {
            return (cores, gpu);
        }
        let Some((_, sub, channels)) = self.subscription.as_ref() else { return (cores, gpu) };
        let Some(sample) = cf::Owned::new(unsafe { IOReportCreateSamples(sub.0, channels.0 as CFMutableDictionaryRef, std::ptr::null()) }) else { return (cores, gpu) };
        unsafe {
            let key = cf::string("IOReportChannels");
            let list = cf::CFDictionaryGetValue(sample.0, key.0) as CFArrayRef;
            if list.is_null() {
                return (cores, gpu);
            }
            for i in 0..cf::CFArrayGetCount(list) {
                let channel = cf::CFArrayGetValueAtIndex(list, i);
                if IOReportChannelGetFormat(channel) != STATE {
                    continue;
                }
                let group = text(IOReportChannelGetGroup(channel));
                let subgroup = text(IOReportChannelGetSubGroup(channel));
                let name = text(IOReportChannelGetChannelName(channel));
                let states: Vec<(String, f64)> = (0..IOReportStateGetCount(channel)).map(|k| (text(IOReportStateGetNameForIndex(channel, k)), 0.0)).collect();
                if group == CPU_STATS && subgroup == CPU_STATES {
                    let Some(kind) = self.kind_of(&name) else { continue };
                    if cores.iter().any(|(k, _)| *k == kind) {
                        continue;
                    }
                    let prefix: String = name.chars().take_while(|c| !c.is_ascii_digit()).collect();
                    if let Some(top) = self.table_for(&prefix, &states, true).and_then(|t| t.last().copied()) {
                        cores.push((kind, top));
                    }
                } else if group == GPU_STATS && subgroup == GPU_STATES && name == "GPUPH" {
                    gpu = self.table_for("GPU", &states, false).and_then(|t| t.last().copied());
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
        chip.silent = [SILENT_LIMIT, SILENT_LIMIT];
        assert_eq!(chip.wanted(ChipPart::Cpu).energy, None);
        // A GPU at rest counts nothing too, honestly: its channel is always read.
        assert_eq!(chip.wanted(ChipPart::Gpu).energy, Some(ChipPart::Gpu));
        // A channel that has counted once is never given up.
        chip.counted[0] = true;
        assert_eq!(chip.wanted(ChipPart::Cpu).energy, Some(ChipPart::Cpu));
    }
}

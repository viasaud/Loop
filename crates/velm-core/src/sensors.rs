//! Temperatures (from the HID event system Apple silicon exposes them through, and the System
//! Management Controller's own keys), fans, USB-C port power and the system's power draw (from
//! the SMC), the lid angle and ambient light (from their HID sensors), and the thermal state.

use crate::cf::{self, CFTypeRef, Value};
use crate::models::{FanReading, PortReading, SensorGroup, SensorSnapshot, TemperatureReading, ThermalLevel};
use crate::sys::{self, ioreg, Date, DISTANT_PAST};
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;

// These symbols live in IOKit but are not in the public headers.
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOHIDEventSystemClientCreate(alloc: CFTypeRef) -> CFTypeRef;
    fn IOHIDEventSystemClientSetMatching(client: CFTypeRef, matching: CFTypeRef) -> i32;
    fn IOHIDEventSystemClientCopyServices(client: CFTypeRef) -> CFTypeRef;
    fn IOHIDServiceClientCopyProperty(service: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn IOHIDServiceClientCopyEvent(service: CFTypeRef, kind: i64, options: i32, timestamp: i64) -> CFTypeRef;
    fn IOHIDEventGetFloatValue(event: CFTypeRef, field: i32) -> f64;
    fn IOHIDDeviceCreate(alloc: CFTypeRef, service: u32) -> CFTypeRef;
    fn IOHIDDeviceOpen(device: CFTypeRef, options: u32) -> i32;
    fn IOHIDDeviceGetReport(device: CFTypeRef, kind: u32, id: isize, report: *mut u8, length: *mut isize) -> i32;
}

const TEMPERATURE_EVENT: i64 = 15;
const TEMPERATURE_FIELD: i32 = 15 << 16;
const LIGHT_EVENT: i64 = 12;
/// The light sensor's event carries lux in its level field and, ten fields on, the colour
/// temperature it worked out from its CIE XYZ channels (fields 7 to 9).
const LUX_FIELD: i32 = 12 << 16;
const KELVIN_FIELD: i32 = (12 << 16) | 10;
const FEATURE_REPORT: u32 = 2;
/// How many readings in a row a service may fail before it is left alone until the list is
/// next reloaded. Asking costs a round trip to the kernel, and a third of the services (power
/// stages, on Apple silicon) never answer with a temperature.
const MISS_LIMIT: u32 = 3;

struct Service {
    name: String,
    /// What `describe` makes of its name: whether it is read when only the chip is asked for.
    group: SensorGroup,
    service: cf::Owned,
    misses: u32,
    /// Its last reading, shown until it is next read.
    celsius: Option<f64>,
}

/// Which sensors are read at the pace asked for. Only the Sensors page shows every one;
/// everything else (the sidebar, the menu bar, the history, the heat alert) needs the hottest
/// chip temperature, and the battery's for when its gauge gives none. Each sensor is a round
/// trip that waits on the chip's power manager (0.8 ms for a die, near 3 ms for the SSD), so
/// leaving out the SSD, Wi-Fi, charger and palm rest, their SMC keys, the USB-C ports, the lid
/// and the light saves about a seventh of a reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SensorScope {
    /// The chip's and the battery's temperatures, and the fans; the other sensors once every
    /// `REST_INTERVAL`, so the Sensors page has every row the moment it opens.
    #[default]
    Chip,
    /// Every sensor: all temperatures, the fans, the USB-C ports, the lid and the light.
    All,
}

/// How often the sensors outside the chip are read while the Sensors page is closed.
pub const REST_INTERVAL: f64 = 60.0;

impl SensorScope {
    pub fn reads(self, group: SensorGroup) -> bool {
        self == SensorScope::All || group.is_chip() || group == SensorGroup::Battery
    }
}

/// A temperature key of the SMC's that Velm knows how to name, and its last reading.
struct SmcTemperature {
    key: String,
    name: String,
    group: SensorGroup,
    misses: u32,
    celsius: Option<f64>,
}

pub struct SensorSampler {
    client: Option<cf::Owned>,
    services: Vec<Service>,
    services_loaded: Date,
    smc: Option<Smc>,
    fan_count: Option<usize>,
    fan_limits: HashMap<usize, (f64, f64)>,
    /// The SMC's temperature keys, found by walking its key list once. That takes most of a
    /// second, so it is done on a thread of its own and picked up when it is ready.
    smc_temperatures: Option<Vec<SmcTemperature>>,
    smc_keys: Option<std::sync::mpsc::Receiver<Vec<SmcTemperature>>>,
    smc_refreshed: Date,
    /// The SMC's USB-C port numbers, found once.
    port_ids: Option<Vec<usize>>,
    light: Option<cf::Owned>,
    light_client: Option<cf::Owned>,
    lid: Option<cf::Owned>,
    cached: SensorSnapshot,
    refreshed: Date,
    /// The scope last asked for: a wider one reads again at once.
    cached_scope: SensorScope,
    /// When every sensor was last read.
    rest_refreshed: Date,
}

// The HID client and SMC connection are only ever used from the thread that owns the sampler.
unsafe impl Send for SensorSampler {}

impl Default for SensorSampler {
    fn default() -> Self {
        Self::new()
    }
}

/// A matching dictionary for HID services by usage page and usage, owned.
fn usage_matching(page: i64, usage: i64) -> cf::Owned {
    unsafe {
        let d = cf::CFDictionaryCreateMutable(
            cf::kCFAllocatorDefault,
            0,
            &cf::kCFTypeDictionaryKeyCallBacks as *const c_void,
            &cf::kCFTypeDictionaryValueCallBacks as *const c_void,
        );
        let (k1, v1) = (cf::string("PrimaryUsagePage"), cf::number(page));
        let (k2, v2) = (cf::string("PrimaryUsage"), cf::number(usage));
        cf::CFDictionarySetValue(d, k1.0, v1.0);
        cf::CFDictionarySetValue(d, k2.0, v2.0);
        cf::Owned(d as CFTypeRef)
    }
}

/// An event-system client that sees only the HID services of one usage.
fn hid_client(page: i64, usage: i64) -> Option<cf::Owned> {
    let client = cf::Owned::new(unsafe { IOHIDEventSystemClientCreate(cf::kCFAllocatorDefault) })?;
    let matching = usage_matching(page, usage);
    unsafe { IOHIDEventSystemClientSetMatching(client.0, matching.0) };
    Some(client)
}

/// The first service an event-system client sees, retained.
fn first_service(client: &cf::Owned) -> Option<cf::Owned> {
    unsafe {
        let list = cf::Owned::new(IOHIDEventSystemClientCopyServices(client.0))?;
        if cf::CFArrayGetCount(list.0) == 0 {
            return None;
        }
        let service = cf::CFArrayGetValueAtIndex(list.0, 0);
        cf::CFRetain(service);
        Some(cf::Owned(service))
    }
}

/// The hinge's angle sensor, opened. MacBooks from 2019 on have one; it reports through a
/// feature report and needs no permission.
fn open_lid_sensor() -> Option<cf::Owned> {
    unsafe {
        let matching = sys::IOServiceMatching(c"IOHIDDevice".as_ptr());
        if matching.is_null() {
            return None;
        }
        let (k1, v1) = (cf::string("PrimaryUsagePage"), cf::number(0x20));
        let (k2, v2) = (cf::string("PrimaryUsage"), cf::number(0x8a));
        cf::CFDictionarySetValue(matching, k1.0, v1.0);
        cf::CFDictionarySetValue(matching, k2.0, v2.0);
        // The matching dictionary is consumed by the call.
        let service = sys::IOServiceGetMatchingService(0, matching);
        if service == 0 {
            return None;
        }
        let device = cf::Owned::new(IOHIDDeviceCreate(cf::kCFAllocatorDefault, service));
        ioreg::release(service);
        let device = device?;
        if IOHIDDeviceOpen(device.0, 0) != 0 {
            return None;
        }
        Some(device)
    }
}

impl SensorSampler {
    pub fn new() -> SensorSampler {
        let light_client = hid_client(0xff00, 4);
        SensorSampler {
            client: hid_client(0xff00, 5),
            services: Vec::new(),
            services_loaded: DISTANT_PAST,
            smc: Smc::open(),
            fan_count: None,
            fan_limits: HashMap::new(),
            smc_temperatures: None,
            smc_keys: find_smc_temperatures(),
            smc_refreshed: DISTANT_PAST,
            port_ids: None,
            light: light_client.as_ref().and_then(first_service),
            light_client,
            lid: open_lid_sensor(),
            cached: SensorSnapshot::default(),
            refreshed: DISTANT_PAST,
            cached_scope: SensorScope::Chip,
            rest_refreshed: DISTANT_PAST,
        }
    }

    /// Reads the sensors `scope` names when `minimum_interval` has passed since the last time,
    /// else hands back that reading; the others keep their last reading. The SMC's own
    /// temperatures, a hundred or more round trips that cost about a fifth of a millisecond
    /// each, are read at most every `smc_interval`.
    pub fn sample(&mut self, now: Date, minimum_interval: f64, smc_interval: f64, scope: SensorScope) -> SensorSnapshot {
        let widened = scope == SensorScope::All && self.cached_scope == SensorScope::Chip;
        if now - self.refreshed < minimum_interval && !widened {
            return self.cached.clone();
        }
        if widened {
            self.smc_refreshed = DISTANT_PAST;
        }
        self.refreshed = now;
        self.cached_scope = scope;
        let read = if scope == SensorScope::All || now - self.rest_refreshed >= REST_INTERVAL { SensorScope::All } else { SensorScope::Chip };
        if read == SensorScope::All {
            self.rest_refreshed = now;
        }
        let mut temperatures = self.read_temperatures(now, read);
        temperatures.extend(self.read_smc_temperatures(now, smc_interval, read));
        temperatures.sort_by_key(|a| (group_index(a.group), sort_key(&a.name)));
        let previous = std::mem::take(&mut self.cached);
        let all = read == SensorScope::All;
        let (ambient_lux, light_kelvin) = if all { self.read_light() } else { (previous.ambient_lux, previous.light_kelvin) };
        let snapshot = SensorSnapshot {
            temperatures,
            fans: self.read_fans(),
            thermal: thermal_state(),
            ports: if all { self.read_ports() } else { previous.ports },
            lid_angle: if all { self.read_lid() } else { previous.lid_angle },
            ambient_lux,
            light_kelvin,
        };
        self.cached = snapshot.clone();
        snapshot
    }

    /// Watts the whole system is drawing according to the SMC, when the key exists.
    pub fn system_power(&mut self) -> Option<f64> {
        self.smc.as_mut()?.read_number("PSTR").filter(|&v| v > 0.0 && v < 1000.0)
    }

    fn read_temperatures(&mut self, now: Date, scope: SensorScope) -> Vec<TemperatureReading> {
        let Some(client) = &self.client else { return Vec::new() };
        if self.services.is_empty() || now - self.services_loaded > 300.0 {
            self.services_loaded = now;
            self.services.clear();
            unsafe {
                if let Some(list) = cf::Owned::new(IOHIDEventSystemClientCopyServices(client.0)) {
                    let key = cf::string("Product");
                    for i in 0..cf::CFArrayGetCount(list.0) {
                        let service = cf::CFArrayGetValueAtIndex(list.0, i);
                        let name = cf::Owned::new(IOHIDServiceClientCopyProperty(service, key.0)).map(|o| o.value());
                        // A calibration channel is never shown, so it is never read either.
                        if let Some(Value::Str(name)) = name && let Some((_, group)) = describe(&name) {
                            cf::CFRetain(service);
                            self.services.push(Service { name, group, service: cf::Owned(service), misses: 0, celsius: None });
                        }
                    }
                }
            }
        }

        // A Mac whose sensors don't say which are the chip's has every one read.
        let scope = if self.services.iter().any(|s| s.group.is_chip()) { scope } else { SensorScope::All };
        // Several services can share one name (one per power-management IC), so they are averaged.
        let mut sums: BTreeMap<String, (f64, u32)> = BTreeMap::new();
        for s in self.services.iter_mut().filter(|s| s.misses < MISS_LIMIT) {
            if scope.reads(s.group) {
                let event = cf::Owned::new(unsafe { IOHIDServiceClientCopyEvent(s.service.0, TEMPERATURE_EVENT, 0, 0) });
                let value = event.map(|e| unsafe { IOHIDEventGetFloatValue(e.0, TEMPERATURE_FIELD) });
                s.celsius = value.filter(|v| v.is_finite() && *v > 0.0 && *v < 130.0);
                s.misses = if s.celsius.is_some() { 0 } else { s.misses + 1 };
            }
            let Some(value) = s.celsius else { continue };
            let e = sums.entry(s.name.clone()).or_insert((0.0, 0));
            e.0 += value;
            e.1 += 1;
        }
        // Raw names in a fixed order, so two that read alike are always numbered the same way.
        let mut taken: HashMap<String, u32> = HashMap::new();
        let mut readings = Vec::new();
        for (raw, (total, count)) in &sums {
            let Some((name, group)) = describe(raw) else { continue };
            let seen = taken.entry(name.clone()).or_insert(0);
            *seen += 1;
            readings.push(TemperatureReading {
                name: if *seen == 1 { name } else { format!("{} ({})", name, seen) },
                group,
                celsius: total / *count as f64,
            });
        }
        readings
    }

    fn read_fans(&mut self) -> Vec<FanReading> {
        let Some(smc) = self.smc.as_mut() else { return Vec::new() };
        if self.fan_count.is_none() {
            self.fan_count = Some(smc.read_number("FNum").unwrap_or(0.0).max(0.0) as usize);
        }
        let count = self.fan_count.unwrap_or(0);
        let mut fans = Vec::new();
        for index in 0..count.min(8) {
            let Some(rpm) = smc.read_number(&format!("F{index}Ac")) else { continue };
            self.fan_limits.entry(index).or_insert_with(|| {
                let low = smc.read_number(&format!("F{index}Mn")).unwrap_or(0.0);
                let high = smc.read_number(&format!("F{index}Mx")).unwrap_or(0.0);
                (low, high)
            });
            let (min, max) = self.fan_limits[&index];
            let target_rpm = smc.read_number(&format!("F{index}Tg")).filter(|&t| t >= 1.0);
            let manual = smc.read_number(&format!("F{index}md")).is_some_and(|m| m == 1.0);
            fans.push(FanReading { id: index, rpm: rpm.max(0.0), min_rpm: min, max_rpm: max, target_rpm, manual });
        }
        fans
    }

    /// The SMC's temperatures that HID does not carry: each GPU core, the CPU clusters, the
    /// SSD's flash, the battery's cells, the Wi-Fi module, the charger and the palm rest.
    fn read_smc_temperatures(&mut self, now: Date, interval: f64, scope: SensorScope) -> Vec<TemperatureReading> {
        let Some(smc) = self.smc.as_mut() else { return Vec::new() };
        if let Some(found) = self.smc_keys.as_ref().and_then(|r| r.try_recv().ok()) {
            self.smc_temperatures = Some(found);
            self.smc_keys = None;
            self.smc_refreshed = DISTANT_PAST;
        }
        let Some(sensors) = self.smc_temperatures.as_mut() else { return Vec::new() };
        if now - self.smc_refreshed >= interval {
            self.smc_refreshed = now;
            for t in sensors.iter_mut().filter(|t| t.misses < MISS_LIMIT && scope.reads(t.group)) {
                if let Some(v) = smc.read_number(&t.key).filter(|v| v.is_finite() && *v > 0.0 && *v < 130.0) {
                    t.misses = 0;
                    t.celsius = Some(v);
                } else {
                    t.misses += 1;
                    t.celsius = None;
                }
            }
        }
        sensors.iter().filter_map(|t| Some(TemperatureReading { name: t.name.clone(), group: t.group, celsius: t.celsius? })).collect()
    }

    /// What each USB-C port is carrying: the bus voltage and current its power-delivery
    /// controller measures, whichever way the power flows, and what it calls the partner.
    fn read_ports(&mut self) -> Vec<PortReading> {
        let Some(smc) = self.smc.as_mut() else { return Vec::new() };
        let ids = self.port_ids.get_or_insert_with(|| (1..=9).filter(|n| smc.has_key(&format!("D{n}JV"))).collect());
        let mut ports = Vec::new();
        for &id in ids.iter() {
            let volts = smc.read_number(&format!("D{id}JV")).filter(|v| v.is_finite()).unwrap_or(0.0).max(0.0);
            let amps = smc.read_number(&format!("D{id}JI")).filter(|v| v.is_finite()).unwrap_or(0.0).abs();
            // The partner's name outlives it, so it is only believed while the bus is powered.
            let partner = if volts >= 0.5 { smc.read_text(&format!("D{id}DE")).filter(|t| !t.is_empty()) } else { None };
            ports.push(PortReading { id, partner, volts, amps });
        }
        ports
    }

    fn read_lid(&mut self) -> Option<f64> {
        let device = self.lid.as_ref()?;
        let mut report = [0u8; 8];
        let mut length = report.len() as isize;
        let ok = unsafe { IOHIDDeviceGetReport(device.0, FEATURE_REPORT, 1, report.as_mut_ptr(), &mut length) };
        if ok != 0 || length < 3 {
            return None;
        }
        // The report's id, then the angle in whole degrees, little-endian.
        let angle = u16::from_le_bytes([report[1], report[2]]) as f64;
        (angle <= 360.0).then_some(angle)
    }

    fn read_light(&mut self) -> (Option<f64>, Option<f64>) {
        if self.light.is_none() {
            // The sensor can appear after launch, once the display wakes.
            self.light = self.light_client.as_ref().and_then(first_service);
        }
        let Some(service) = &self.light else { return (None, None) };
        let Some(event) = cf::Owned::new(unsafe { IOHIDServiceClientCopyEvent(service.0, LIGHT_EVENT, 0, 0) }) else { return (None, None) };
        let lux = unsafe { IOHIDEventGetFloatValue(event.0, LUX_FIELD) };
        let kelvin = unsafe { IOHIDEventGetFloatValue(event.0, KELVIN_FIELD) };
        let lux = ((0.0..200_000.0).contains(&lux)).then_some(lux);
        let kelvin = (kelvin.is_finite() && (1000.0..=20_000.0).contains(&kelvin) && lux.is_some_and(|l| l >= 1.0)).then_some(kelvin);
        (lux, kelvin)
    }
}

/// Walks the SMC's key list on a thread of its own, over a connection of its own, and sends
/// back the temperature keys `describe_smc` can name.
fn find_smc_temperatures() -> Option<std::sync::mpsc::Receiver<Vec<SmcTemperature>>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("velm-smc-keys".into())
        .spawn(move || {
            let Some(mut smc) = Smc::open() else { return };
            let found = smc
                .keys()
                .into_iter()
                .filter_map(|key| {
                    let (name, group) = describe_smc(&key)?;
                    Some(SmcTemperature { key, name, group, misses: 0, celsius: None })
                })
                .collect();
            let _ = tx.send(found);
        })
        .ok()?;
    Some(rx)
}

/// Names the SMC temperature keys whose meaning is known well enough to show, from their
/// four-character code. Returns None for the rest: the SMC also keeps copies of the HID
/// readings, limits and set points under T keys, and showing those as sensors would mislead.
pub fn describe_smc(key: &str) -> Option<(String, SensorGroup)> {
    let c: Vec<char> = key.chars().collect();
    if c.len() != 4 || c[0] != 'T' {
        return None;
    }
    let alnum = |ch: char| ch.is_ascii_alphanumeric();
    match (c[1], c[2], c[3]) {
        // Thermal sensors spread over the CPU clusters and the GPU cores.
        ('p' | 'm' | 'e', d, x) if d.is_ascii_digit() && alnum(x) => Some((format!("CPU sensor {key}"), SensorGroup::Cpu)),
        ('s', d, x) if d.is_ascii_digit() && alnum(x) && x != 'P' => Some((format!("CPU sensor {key}"), SensorGroup::Cpu)),
        ('g', d, x) if d.is_ascii_digit() && alnum(x) => Some((format!("GPU sensor {key}"), SensorGroup::Gpu)),
        // The SSD's flash, one per channel.
        ('N', d, e) if d.is_ascii_digit() && e.is_ascii_digit() => Some((format!("SSD flash {}", e.to_digit(10)? + 1), SensorGroup::Storage)),
        ('B', d, 'T') if d.is_ascii_digit() => Some((format!("Battery cell {}", d.to_digit(10)? + 1), SensorGroup::Battery)),
        ('W', '0', 'P') => Some(("Wi-Fi module".into(), SensorGroup::Wireless)),
        ('C', 'H', 'P') => Some(("Charger".into(), SensorGroup::Charger)),
        ('s', d, 'P') if d.is_ascii_digit() => Some((format!("Palm rest {}", d.to_digit(10)? + 1), SensorGroup::Enclosure)),
        _ => None,
    }
}

/// The thermal state macOS reports to apps (`ProcessInfo.thermalState`).
pub fn thermal_state() -> ThermalLevel {
    use objc2_foundation::{NSProcessInfo, NSProcessInfoThermalState};
    let state = NSProcessInfo::processInfo().thermalState();
    match state {
        NSProcessInfoThermalState::Fair => ThermalLevel::Fair,
        NSProcessInfoThermalState::Serious => ThermalLevel::Serious,
        NSProcessInfoThermalState::Critical => ThermalLevel::Critical,
        _ => ThermalLevel::Nominal,
    }
}

fn group_index(g: SensorGroup) -> usize {
    SensorGroup::ALL.iter().position(|&x| x == g).unwrap_or(0)
}

/// Sorts "Chip die 2" before "Chip die 10".
fn sort_key(name: &str) -> String {
    let digits: String = name.chars().filter(|c| c.is_numeric()).collect();
    let prefix: String = name.chars().filter(|c| !c.is_numeric()).collect();
    format!("{}{}{}", prefix, "0".repeat(4usize.saturating_sub(digits.chars().count())), digits)
}

/// Turns a raw sensor name into something a person can read. Returns None for calibration channels.
pub fn describe(raw: &str) -> Option<(String, SensorGroup)> {
    let lower = raw.to_lowercase();
    if lower.contains("tcal") {
        return None;
    }
    let from_first_number = || -> String { raw.chars().skip_while(|c| !c.is_numeric()).collect() };
    if lower.contains("tdie") {
        return Some((format!("Chip die {}", from_first_number()), SensorGroup::Cpu));
    }
    if lower.contains("tdev") {
        return Some((format!("Power stage {}", from_first_number()), SensorGroup::Other));
    }
    if lower.contains("nand") {
        return Some(("SSD".into(), SensorGroup::Storage));
    }
    if lower.contains("battery") {
        return Some(("Battery".into(), SensorGroup::Battery));
    }
    // The sensor's own number, when its name ends in one ("GPU MTR Temp Sensor1").
    let mut digits: Vec<char> = raw.chars().rev().take_while(|c| c.is_numeric()).collect();
    digits.reverse();
    let digits: String = digits.into_iter().collect();
    let suffix = if digits.is_empty() { String::new() } else { format!(" {digits}") };
    if lower.contains("gpu") {
        return Some((format!("Graphics{suffix}"), SensorGroup::Gpu));
    }
    if lower.contains("cpu") || lower.contains("soc") || lower.contains("pmu") {
        return Some((format!("Chip{suffix}"), SensorGroup::Cpu));
    }
    Some((plain(raw), SensorGroup::Other))
}

/// A vendor's sensor name with the boilerplate removed, in sentence case.
pub fn plain(raw: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    for word in raw.split([' ', '_']).filter(|w| !w.is_empty()) {
        let lower = word.to_lowercase();
        if ["mtr", "temp", "temperature", "sensor"].contains(&lower.as_str()) {
            continue;
        }
        // A number glued to a dropped word ("Sensor1") is kept on its own.
        let rest: String = word.chars().skip(6).collect();
        if lower.starts_with("sensor") && rest.chars().all(char::is_numeric) {
            words.push(rest);
        } else {
            words.push(word.to_string());
        }
    }
    let joined = words.join(" ");
    let mut chars = joined.chars();
    let Some(first) = chars.next() else { return "Sensor".into() };
    // Short all-capital names are abbreviations and stay as they are; shouted words do not.
    let rest: String = chars.collect();
    if joined.chars().count() <= 4 {
        return joined;
    }
    let rest = if rest == rest.to_uppercase() { rest.to_lowercase() } else { rest };
    format!("{}{}", first.to_uppercase(), rest)
}

// MARK: - SMC

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SmcVersion {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SmcLimits {
    version: u16,
    length: u16,
    cpu: u32,
    gpu: u32,
    mem: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SmcKeyInfo {
    data_size: u32,
    data_type: u32,
    data_attributes: u8,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SmcKeyData {
    key: u32,
    version: SmcVersion,
    limits: SmcLimits,
    key_info: SmcKeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

const _: () = assert!(std::mem::size_of::<SmcKeyData>() == 80);

/// Minimal read-only client for the System Management Controller (fans and power rails).
pub struct Smc {
    connection: u32,
    info_cache: HashMap<u32, (u32, u32)>,
}

fn four_cc(text: &str) -> u32 {
    text.bytes().take(4).fold(0u32, |acc, b| (acc << 8) | b as u32)
}

impl Smc {
    pub fn open() -> Option<Smc> {
        let service = ioreg::service("AppleSMC");
        if service == 0 {
            return None;
        }
        let mut connection = 0u32;
        let ok = unsafe { sys::IOServiceOpen(service, sys::mach_task_self_, 0, &mut connection) };
        ioreg::release(service);
        if ok != sys::KERN_SUCCESS {
            return None;
        }
        Some(Smc { connection, info_cache: HashMap::new() })
    }

    fn call(&self, input: &SmcKeyData) -> Option<SmcKeyData> {
        let mut output = SmcKeyData::default();
        let mut size = std::mem::size_of::<SmcKeyData>();
        let r = unsafe {
            sys::IOConnectCallStructMethod(
                self.connection,
                2,
                input as *const _ as *const c_void,
                std::mem::size_of::<SmcKeyData>(),
                &mut output as *mut _ as *mut c_void,
                &mut size,
            )
        };
        if r == sys::KERN_SUCCESS && output.result == 0 { Some(output) } else { None }
    }

    /// A key's size and data type, asked once.
    fn info(&mut self, code: u32) -> Option<(u32, u32)> {
        if let Some(&info) = self.info_cache.get(&code) {
            return Some(info);
        }
        let request = SmcKeyData { key: code, data8: 9, ..Default::default() };
        let response = self.call(&request)?;
        if response.key_info.data_size == 0 {
            return None;
        }
        let info = (response.key_info.data_size, response.key_info.data_type);
        self.info_cache.insert(code, info);
        Some(info)
    }

    pub fn has_key(&mut self, key: &str) -> bool {
        self.info(four_cc(key)).is_some()
    }

    /// Every key the SMC has, in its own order.
    pub fn keys(&mut self) -> Vec<String> {
        let count = self.read_number("#KEY").unwrap_or(0.0).clamp(0.0, 20_000.0) as u32;
        (0..count)
            .filter_map(|index| {
                let request = SmcKeyData { data8: 8, data32: index, ..Default::default() };
                let code = self.call(&request)?.key;
                let text: String = code.to_be_bytes().iter().map(|&b| b as char).collect();
                text.chars().all(|c| c.is_ascii_graphic() || c == ' ').then_some(text)
            })
            .collect()
    }

    fn read_raw(&mut self, key: &str) -> Option<(u32, u32, [u8; 32])> {
        let code = four_cc(key);
        let (size, kind) = self.info(code)?;
        let mut request = SmcKeyData { key: code, data8: 5, ..Default::default() };
        request.key_info.data_size = size;
        Some((size, kind, self.call(&request)?.bytes))
    }

    /// Reads a text key, up to its first NUL.
    pub fn read_text(&mut self, key: &str) -> Option<String> {
        let (size, _, b) = self.read_raw(key)?;
        let bytes: Vec<u8> = b[..(size as usize).min(32)].iter().copied().take_while(|&c| c != 0).collect();
        let text = String::from_utf8(bytes).ok()?;
        Some(text.trim().to_string())
    }

    /// Reads a numeric key, decoding the handful of SMC data types Velm needs.
    pub fn read_number(&mut self, key: &str) -> Option<f64> {
        let (size, kind, b) = self.read_raw(key)?;
        match kind {
            k if k == four_cc("flt ") => {
                if size != 4 {
                    return None;
                }
                let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                if v.is_finite() { Some(v as f64) } else { None }
            }
            k if k == four_cc("ui8 ") => Some(b[0] as f64),
            k if k == four_cc("ui16") => Some(u16::from_be_bytes([b[0], b[1]]) as f64),
            k if k == four_cc("ui32") => Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64),
            k if k == four_cc("fpe2") => Some(u16::from_be_bytes([b[0], b[1]]) as f64 / 4.0),
            k if k == four_cc("sp78") => Some(i16::from_be_bytes([b[0], b[1]]) as f64 / 256.0),
            _ => None,
        }
    }
}

impl Drop for Smc {
    fn drop(&mut self) {
        if self.connection != 0 {
            unsafe {
                sys::IOServiceClose(self.connection);
            }
        }
    }
}

//! Temperatures (from the HID event system Apple silicon exposes them through, and the System
//! Management Controller's own keys), fans, USB-C port power and the system's power draw (from
//! the SMC), the lid angle and ambient light (from their HID sensors), and the thermal state.

use crate::cf::{self, CFTypeRef, Value};
use crate::models::{FanReading, PortReading, SensorGroup, SensorSnapshot, TemperatureReading, ThermalLevel, ThermalPressure};
use crate::sys::{self, ioreg, Date, DISTANT_PAST};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use objc2_foundation::{NSProcessInfo, NSProcessInfoThermalState as State};
use std::ffi::{c_char, c_void};

// These symbols live in IOKit but are not in the public headers.
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOHIDEventSystemClientCreate(alloc: CFTypeRef) -> CFTypeRef;
    fn IOHIDEventSystemClientSetMatching(client: CFTypeRef, matching: CFTypeRef) -> i32;
    fn IOHIDEventSystemClientCopyServices(client: CFTypeRef) -> CFTypeRef;
    fn IOHIDServiceClientCopyProperty(service: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn IOHIDServiceClientGetRegistryID(service: CFTypeRef) -> CFTypeRef;
    fn IOHIDServiceClientCopyEvent(service: CFTypeRef, kind: i64, options: i32, timestamp: i64) -> CFTypeRef;
    fn IOHIDEventGetFloatValue(event: CFTypeRef, field: i32) -> f64;
    fn IOHIDDeviceCreate(alloc: CFTypeRef, service: u32) -> CFTypeRef;
    fn IOHIDDeviceOpen(device: CFTypeRef, options: u32) -> i32;
    fn IOHIDDeviceGetReport(device: CFTypeRef, kind: u32, id: isize, report: *mut u8, length: *mut isize) -> i32;
}

// libnotify, in libSystem.
unsafe extern "C" {
    fn notify_register_check(name: *const c_char, out_token: *mut i32) -> u32;
    fn notify_get_state(token: i32, state: *mut u64) -> u32;
    fn notify_cancel(token: i32) -> u32;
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
/// How often the sensors outside the chip are read while the Sensors page is closed.
pub const REST_INTERVAL: f64 = 60.0;

/// A sensor's last reading and how many readings in a row it has missed.
#[derive(Default)]
struct Last {
    misses: u32,
    /// Shown until it is next read.
    celsius: Option<f64>,
}

impl Last {
    fn record(&mut self, value: Option<f64>) {
        self.celsius = value.filter(|&v| plausible(v));
        self.misses = if self.celsius.is_some() { 0 } else { self.misses + 1 };
    }
}

/// A HID temperature service. Its label is `describe`'s name until `sensor_labels` tells it
/// apart from the services that share it.
struct Service {
    label: String,
    group: SensorGroup,
    /// Its vendor name, and the SMC key it carries, as a person would check them.
    raw: String,
    key: String,
    handle: cf::Owned,
    last: Last,
}

/// The name each HID service is shown under, given each one's vendor name, `describe`'s name
/// for it and the SMC key it carries, in registry order. A name met once is kept; services
/// under one name are told apart by their keys when those differ (the gas gauge's six sensors),
/// and by their place in the registry when they don't (one die sensor on each of three power
/// managers, all with the same key).
#[must_use]
pub fn sensor_labels(found: &[(&str, &str, &str)]) -> Vec<String> {
    let mut seen: HashMap<(&str, &str), usize> = HashMap::new();
    found
        .iter()
        .map(|&(raw, name, key)| {
            let same_name = found.iter().filter(|g| g.1 == name).count();
            let same_key = found.iter().filter(|g| g.1 == name && g.2 == key).count();
            let nth = seen.entry((name, key)).or_insert(0);
            *nth += 1;
            let mut label = name.to_string();
            if same_name > 1 && same_key < same_name && !key.is_empty() {
                label = format!("{label} {key}");
            }
            match (same_key > 1, raw.starts_with("PMU")) {
                (false, _) => label,
                (true, true) => format!("{label} · PMU {nth}"),
                (true, false) => format!("{label} ({nth})"),
            }
        })
        .collect()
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

impl SensorScope {
    #[must_use]
    pub fn reads(self, group: SensorGroup) -> bool {
        self == SensorScope::All || group.is_chip() || group == SensorGroup::Battery
    }
}

/// A temperature key of the SMC's that Velm knows how to name, and its last reading.
struct SmcTemperature {
    key: String,
    name: String,
    group: SensorGroup,
    last: Last,
}

/// The thermal pressure notification: registered the first time it is read.
enum Pressure {
    Unregistered,
    Unavailable,
    Token(i32),
}

pub struct SensorSampler {
    client: Option<cf::Owned>,
    services: Vec<Service>,
    services_loaded: Date,
    smc: Option<Smc>,
    /// The SMC's `FNum`, read once.
    fan_count: Option<f64>,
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
    pressure: Pressure,
}

impl Drop for SensorSampler {
    fn drop(&mut self) {
        if let Pressure::Token(token) = self.pressure {
            unsafe { notify_cancel(token) };
        }
    }
}

// The HID client and SMC connection are only ever used from the thread that owns the sampler.
unsafe impl Send for SensorSampler {}

impl Default for SensorSampler {
    fn default() -> Self {
        Self::new()
    }
}

/// Adds a HID usage page and usage to a matching dictionary.
unsafe fn set_usage(dict: *mut c_void, page: i64, usage: i64) {
    let (k1, v1) = (cf::string("PrimaryUsagePage"), cf::number(page));
    let (k2, v2) = (cf::string("PrimaryUsage"), cf::number(usage));
    unsafe {
        cf::CFDictionarySetValue(dict, k1.0, v1.0);
        cf::CFDictionarySetValue(dict, k2.0, v2.0);
    }
}

/// An event-system client that sees only the HID services of one usage.
fn hid_client(page: i64, usage: i64) -> Option<cf::Owned> {
    let client = cf::Owned::new(unsafe { IOHIDEventSystemClientCreate(cf::kCFAllocatorDefault) })?;
    unsafe {
        let matching = cf::CFDictionaryCreateMutable(cf::kCFAllocatorDefault, 0, &raw const cf::kCFTypeDictionaryKeyCallBacks, &raw const cf::kCFTypeDictionaryValueCallBacks);
        set_usage(matching, page, usage);
        let matching = cf::Owned(matching.cast_const());
        IOHIDEventSystemClientSetMatching(client.0, matching.0);
    }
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

impl SensorSampler {
    pub fn new() -> SensorSampler {
        let light_client = hid_client(0xff00, 4);
        // The hinge's angle sensor, which MacBooks from 2019 on have: it reports through a
        // feature report and needs no permission.
        let lid = unsafe {
            let matching = sys::IOServiceMatching(c"IOHIDDevice".as_ptr());
            if !matching.is_null() {
                set_usage(matching, 0x20, 0x8a);
            }
            ioreg::first_match(matching).and_then(|service| {
                let device = cf::Owned::new(IOHIDDeviceCreate(cf::kCFAllocatorDefault, service));
                ioreg::release(service);
                device.filter(|d| IOHIDDeviceOpen(d.0, 0) == 0)
            })
        };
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
            lid,
            cached: SensorSnapshot::default(),
            refreshed: DISTANT_PAST,
            cached_scope: SensorScope::Chip,
            rest_refreshed: DISTANT_PAST,
            pressure: Pressure::Unregistered,
        }
    }

    /// Reads the sensors `scope` names when `minimum_interval` has passed since the last time,
    /// else hands back that reading; the others keep their last reading. The SMC's own
    /// temperatures, a hundred or more round trips that cost about a fifth of a millisecond
    /// each, are read at most every `smc_interval`.
    pub fn sample(&mut self, now: Date, minimum_interval: f64, smc_interval: f64, scope: SensorScope) -> SensorSnapshot {
        let widened = scope == SensorScope::All && self.cached_scope == SensorScope::Chip;
        if !due(now, self.refreshed, minimum_interval) && !widened {
            return self.cached.clone();
        }
        if widened {
            self.smc_refreshed = DISTANT_PAST;
        }
        self.refreshed = now;
        self.cached_scope = scope;
        let all = scope == SensorScope::All || due(now, self.rest_refreshed, REST_INTERVAL);
        let read = if all { SensorScope::All } else { SensorScope::Chip };
        if all {
            self.rest_refreshed = now;
        }
        let mut temperatures = self.read_temperatures(now, read);
        temperatures.extend(self.read_smc_temperatures(now, smc_interval, read));
        drop_mirrors(&mut temperatures);
        temperatures.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| reading_order(a, b)));
        let previous = std::mem::take(&mut self.cached);
        let (ambient_lux, light_kelvin) = if all { self.read_light() } else { (previous.ambient_lux, previous.light_kelvin) };
        let snapshot = SensorSnapshot {
            temperatures,
            fans: self.read_fans(),
            thermal: match NSProcessInfo::processInfo().thermalState() {
                State::Fair => ThermalLevel::Fair,
                State::Serious => ThermalLevel::Serious,
                State::Critical => ThermalLevel::Critical,
                _ => ThermalLevel::Nominal,
            },
            pressure: self.read_pressure(),
            ports: if all { self.read_ports() } else { previous.ports },
            lid_angle: if all { self.read_lid() } else { previous.lid_angle },
            ambient_lux,
            light_kelvin,
        };
        self.cached = snapshot.clone();
        snapshot
    }

    /// The HID services that gave no temperature when last asked (unpowered power stages, the
    /// light sensor's own thermometer), by vendor name and SMC key: listed, never shown.
    #[must_use]
    pub fn silent_services(&self) -> Vec<(String, String)> {
        self.services.iter().filter(|s| s.last.celsius.is_none()).map(|s| (s.raw.clone(), s.key.clone())).collect()
    }

    /// Watts the whole system is drawing according to the SMC, when the key exists.
    pub fn system_power(&mut self) -> Option<f64> {
        self.smc.as_mut()?.read_number("PSTR").filter(|&v| v > 0.0 && v < 1000.0)
    }

    fn read_temperatures(&mut self, now: Date, scope: SensorScope) -> Vec<TemperatureReading> {
        let Some(client) = &self.client else { return Vec::new() };
        if self.services.is_empty() || due(now, self.services_loaded, 300.0) {
            self.services_loaded = now;
            self.services = find_services(client);
            let triples: Vec<_> = self.services.iter().map(|s| (s.raw.as_str(), s.label.as_str(), s.key.as_str())).collect();
            let labels = sensor_labels(&triples);
            for (s, label) in self.services.iter_mut().zip(labels) {
                s.label = label;
            }
        }
        // A Mac whose sensors don't say which are the chip's has every one read.
        let scope = if self.services.iter().any(|s| s.group.is_chip()) { scope } else { SensorScope::All };
        let mut readings = Vec::new();
        for s in self.services.iter_mut().filter(|s| s.last.misses < MISS_LIMIT) {
            if scope.reads(s.group) {
                let event = cf::Owned::new(unsafe { IOHIDServiceClientCopyEvent(s.handle.0, TEMPERATURE_EVENT, 0, 0) });
                s.last.record(event.map(|e| unsafe { IOHIDEventGetFloatValue(e.0, TEMPERATURE_FIELD) }));
            }
            if let Some(celsius) = s.last.celsius {
                readings.push(TemperatureReading { key: s.key.clone(), vendor: Some(s.raw.clone()), ..TemperatureReading::new(s.label.clone(), s.group, celsius) });
            }
        }
        readings
    }

    /// The thermal pressure level, registering for it the first time.
    fn read_pressure(&mut self) -> Option<ThermalPressure> {
        if matches!(self.pressure, Pressure::Unregistered) {
            let mut token = -1;
            let ok = unsafe { notify_register_check(c"com.apple.system.thermalpressurelevel".as_ptr(), &raw mut token) };
            self.pressure = if ok == 0 { Pressure::Token(token) } else { Pressure::Unavailable };
        }
        let Pressure::Token(token) = self.pressure else { return None };
        let mut state = 0u64;
        if unsafe { notify_get_state(token, &raw mut state) } != 0 {
            return None;
        }
        ThermalPressure::from_level(state)
    }

    fn read_fans(&mut self) -> Vec<FanReading> {
        let Some(smc) = self.smc.as_mut() else { return Vec::new() };
        let count = *self.fan_count.get_or_insert_with(|| smc.read_number("FNum").unwrap_or(0.0));
        let mut fans = Vec::new();
        for index in (0..8u8).take_while(|&i| f64::from(i) < count).map(usize::from) {
            let Some(rpm) = smc.read_number(&format!("F{index}Ac")) else { continue };
            let (min_rpm, max_rpm) = *self.fan_limits.entry(index).or_insert_with(|| {
                (smc.read_number(&format!("F{index}Mn")).unwrap_or(0.0), smc.read_number(&format!("F{index}Mx")).unwrap_or(0.0))
            });
            let target_rpm = smc.read_number(&format!("F{index}Tg")).filter(|&t| t >= 1.0);
            let manual = smc.read_number(&format!("F{index}md")).is_some_and(|m| (m - 1.0).abs() < 0.5);
            fans.push(FanReading { id: index, rpm: rpm.max(0.0), min_rpm, max_rpm, target_rpm, manual });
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
        if due(now, self.smc_refreshed, interval) {
            self.smc_refreshed = now;
            for t in sensors.iter_mut().filter(|t| t.last.misses < MISS_LIMIT && scope.reads(t.group)) {
                t.last.record(smc.read_number(&t.key));
            }
        }
        sensors
            .iter()
            .filter_map(|t| Some(TemperatureReading { key: t.key.clone(), ..TemperatureReading::new(t.name.clone(), t.group, t.last.celsius?) }))
            .collect()
    }

    /// What each USB-C port is carrying: the bus voltage and current its power-delivery
    /// controller measures, whichever way the power flows, and what it calls the partner.
    ///
    /// Some Macs leave a port's own bus keys at zero while a charger feeds it (a `MacBook` Pro on
    /// macOS 27 does, 60 W charger and all); that port is then the one holding a power contract
    /// (`D?MP`, the most milliwatts agreed), and the SMC's DC-in voltage and current (`VD0R`,
    /// `ID0R`) are what flows through it.
    fn read_ports(&mut self) -> Vec<PortReading> {
        let Some(smc) = self.smc.as_mut() else { return Vec::new() };
        let ids = self.port_ids.get_or_insert_with(|| (1..=9).filter(|n| smc.has_key(&format!("D{n}JV"))).collect());
        let mut ports: Vec<PortReading> = ids
            .iter()
            .map(|&id| PortReading {
                id,
                partner: None,
                volts: smc.read_number(&format!("D{id}JV")).unwrap_or(0.0).max(0.0),
                amps: smc.read_number(&format!("D{id}JI")).unwrap_or(0.0).abs(),
            })
            .collect();
        let contracted: Vec<bool> = ports.iter().map(|p| !p.is_live() && smc.read_number(&format!("D{}MP", p.id)).is_some_and(|mw| mw > 0.0)).collect();
        if contracted.contains(&true) {
            let volts = smc.read_number("VD0R").unwrap_or(0.0);
            let amps = smc.read_number("ID0R").unwrap_or(0.0).abs();
            feed_charger_port(&mut ports, &contracted, volts, amps);
        }
        for port in ports.iter_mut().filter(|p| p.is_live()) {
            // The partner's name outlives it, so it is only believed while the bus is powered.
            port.partner = smc.read_text(&format!("D{}DE", port.id)).filter(|t| !t.is_empty());
        }
        ports
    }

    fn read_lid(&mut self) -> Option<f64> {
        let device = self.lid.as_ref()?;
        let mut report = [0u8; 8];
        let mut length = 8isize;
        if unsafe { IOHIDDeviceGetReport(device.0, FEATURE_REPORT, 1, report.as_mut_ptr(), &raw mut length) } != 0 {
            return None;
        }
        lid_angle(report.get(..usize::try_from(length).ok()?)?)
    }

    fn read_light(&mut self) -> (Option<f64>, Option<f64>) {
        if self.light.is_none() {
            // The sensor can appear after launch, once the display wakes.
            self.light = self.light_client.as_ref().and_then(first_service);
        }
        let Some(service) = &self.light else { return (None, None) };
        let Some(event) = cf::Owned::new(unsafe { IOHIDServiceClientCopyEvent(service.0, LIGHT_EVENT, 0, 0) }) else { return (None, None) };
        let (lux, kelvin) = unsafe { (IOHIDEventGetFloatValue(event.0, LUX_FIELD), IOHIDEventGetFloatValue(event.0, KELVIN_FIELD)) };
        light_reading(lux, kelvin)
    }
}

/// Whether `interval` seconds have passed since `last`. A clock set back (by hand, or by a time
/// sync) puts `last` in the future; that counts as due, or every reading would stand still until
/// the clock caught up.
#[must_use]
pub fn due(now: Date, last: Date, interval: f64) -> bool {
    !(0.0..interval).contains(&(now - last))
}

/// Every HID temperature service a person would want to see, in registry order, so services
/// that share a name are always told apart the same way. A calibration channel is never shown,
/// so it is never read either.
fn find_services(client: &cf::Owned) -> Vec<Service> {
    let mut found: Vec<(u64, Service)> = Vec::new();
    unsafe {
        let Some(list) = cf::Owned::new(IOHIDEventSystemClientCopyServices(client.0)) else { return Vec::new() };
        let (product, location) = (cf::string("Product"), cf::string("LocationID"));
        for i in 0..cf::CFArrayGetCount(list.0) {
            let handle = cf::CFArrayGetValueAtIndex(list.0, i);
            let Some(Value::Str(raw)) = cf::Owned::new(IOHIDServiceClientCopyProperty(handle, product.0)).map(|o| o.value()) else { continue };
            let Some((label, group)) = describe(&raw) else { continue };
            let key = match cf::Owned::new(IOHIDServiceClientCopyProperty(handle, location.0)).map(|o| o.value()) {
                Some(Value::Int(code)) => u32::try_from(code).ok().and_then(smc_key_text).unwrap_or_default(),
                _ => String::new(),
            };
            // Not a copy: the registry ID is the service's own, released with it.
            let registry = IOHIDServiceClientGetRegistryID(handle);
            let registry = if registry.is_null() {
                u64::MAX
            } else {
                cf::CFRetain(registry);
                cf::Owned(registry).value().as_u64().unwrap_or(u64::MAX)
            };
            cf::CFRetain(handle);
            found.push((registry, Service { label, group, raw, key, handle: cf::Owned(handle), last: Last::default() }));
        }
    }
    found.sort_by_key(|f| f.0);
    found.into_iter().map(|f| f.1).collect()
}

/// The hinge sensor's feature report as an angle: the report's id, then whole degrees,
/// little-endian. A report too short to hold one, or past a full turn, is no reading.
#[must_use]
pub fn lid_angle(report: &[u8]) -> Option<f64> {
    let [_, low, high, ..] = *report else { return None };
    let angle = f64::from(u16::from_le_bytes([low, high]));
    (angle <= 360.0).then_some(angle)
}

/// The light sensor's lux and colour temperature, each only when it is one a sensor could read:
/// lux from none to bright sunlight, and a colour only between 1,000 and 20,000 K, and only in
/// light enough (a lux or more) for the sensor to tell colours apart.
#[must_use]
pub fn light_reading(lux: f64, kelvin: f64) -> (Option<f64>, Option<f64>) {
    let lux = (0.0..200_000.0).contains(&lux).then_some(lux);
    let kelvin = ((1000.0..=20_000.0).contains(&kelvin) && lux.is_some_and(|l| l >= 1.0)).then_some(kelvin);
    (lux, kelvin)
}

/// Leaves out the gas gauge's readings the SMC also keeps under a key of its own: TG0B, TG1B
/// and TG2B through HID read what the SMC's TB0T, TB1T and TB2T do, to the hundredth. The
/// SMC's are kept, so the battery's rows don't change once its key list has been walked.
pub fn drop_mirrors(temperatures: &mut Vec<TemperatureReading>) {
    let smc: HashSet<String> = temperatures.iter().filter(|t| t.vendor.is_none()).map(|t| t.key.clone()).collect();
    temperatures.retain(|t| {
        let mut c = t.key.chars();
        let mirrored = matches!((c.next(), c.next(), c.next(), c.next(), c.next()), (Some('T'), Some('G'), Some(n), Some('B'), None) if t.vendor.is_some() && smc.contains(&format!("TB{n}T")));
        !mirrored
    });
}

/// A four-character code as text, when every character is one `keep` accepts.
fn code_text(code: u32, keep: fn(&char) -> bool) -> Option<String> {
    let text: String = code.to_be_bytes().into_iter().map(char::from).collect();
    text.chars().all(|c| keep(&c)).then_some(text)
}

/// A four-character code as text, when it is one an SMC key could be ("`TP6b`").
pub fn smc_key_text(code: u32) -> Option<String> {
    code_text(code, char::is_ascii_alphanumeric)
}

/// A temperature a sensor could truly read, in °C: unpowered channels answer far below zero
/// (the power stages' −9,201) or not a number.
#[must_use]
pub fn plausible(celsius: f64) -> bool {
    celsius > 0.0 && celsius < 130.0
}

/// Walks the SMC's key list on a thread of its own, over a connection of its own, and sends
/// back the temperature keys `describe_smc` can name.
fn find_smc_temperatures() -> Option<std::sync::mpsc::Receiver<Vec<SmcTemperature>>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("velm.smc-keys".into())
        .spawn(move || {
            let Some(mut smc) = Smc::open() else { return };
            let found = smc
                .keys()
                .into_iter()
                .filter_map(|key| {
                    let (name, group) = describe_smc(&key)?;
                    Some(SmcTemperature { key, name, group, last: Last::default() })
                })
                .collect();
            tx.send(found).ok();
        })
        .ok()?;
    Some(rx)
}

/// Names the SMC temperature keys whose meaning is known well enough to show, from their
/// four-character code. Returns None for the rest: the SMC also keeps copies of the HID
/// readings, limits and set points under T keys, and showing those as sensors would mislead.
#[must_use]
pub fn describe_smc(key: &str) -> Option<(String, SensorGroup)> {
    let Ok(['T', a, d, x]) = <[char; 4]>::try_from(key.chars().collect::<Vec<_>>()) else { return None };
    let digit = d.to_digit(10);
    let alnum = x.is_ascii_alphanumeric();
    let (name, group) = match (a, x) {
        // Thermal sensors spread over the CPU clusters and the GPU cores.
        ('p' | 'm' | 'e', _) if digit.is_some() && alnum => (format!("CPU sensor {key}"), SensorGroup::Cpu),
        ('s', 'P') => (format!("Palm rest {}", digit? + 1), SensorGroup::Enclosure),
        ('s', _) if digit.is_some() && alnum => (format!("CPU sensor {key}"), SensorGroup::Cpu),
        ('g', _) if digit.is_some() && alnum => (format!("GPU sensor {key}"), SensorGroup::Gpu),
        // The SSD's flash, one per channel.
        ('N', _) if digit.is_some() => (format!("SSD flash {}", x.to_digit(10)? + 1), SensorGroup::Storage),
        // The battery's thermistors: not one per cell, as three of them on a three-cell pack
        // suggest, since they read what the gas gauge's TG0B, TG1B and TG2B do.
        ('B', 'T') => (format!("Battery {}", digit? + 1), SensorGroup::Battery),
        ('W', 'P') if d == '0' => ("Wi-Fi module".into(), SensorGroup::Wireless),
        ('C', 'P') if d == 'H' => ("Charger".into(), SensorGroup::Charger),
        _ => return None,
    };
    Some((name, group))
}

/// Gives the charger's input (`volts`, `amps`, the SMC's DC-in) to the port it must be coming
/// through: the one port, of those reporting no voltage of their own, that holds a power
/// contract (`contracted`, one flag per port). With two such ports, or no input, nothing is
/// guessed.
pub fn feed_charger_port(ports: &mut [PortReading], contracted: &[bool], volts: f64, amps: f64) {
    let mut candidates = ports.iter_mut().zip(contracted).filter(|(p, c)| **c && !p.is_live());
    if let (true, Some((port, _)), None) = (volts >= 0.5, candidates.next(), candidates.next()) {
        port.volts = volts;
        port.amps = amps;
    }
}

/// Two readings of one group in the order they are listed: by name as a person reads it, except
/// that a name ending in its SMC key ("CPU sensor `Tm0C`") orders that key as the SMC does, letter
/// by letter, since its digits are not numbers: Tm04 comes before Tm2n.
#[must_use]
pub fn reading_order(a: &TemperatureReading, b: &TemperatureReading) -> Ordering {
    fn stem(t: &TemperatureReading) -> Option<&str> {
        t.name.strip_suffix(t.key.as_str()).filter(|_| !t.key.is_empty())
    }
    match (stem(a), stem(b)) {
        (Some(x), Some(y)) => natural_cmp(x, y).then_with(|| a.key.cmp(&b.key)),
        _ => natural_cmp(&a.name, &b.name),
    }
}

/// Orders names as a person reads them, each run of digits by its number: "Chip die 2" before
/// "Chip die 10", and "Chip die 10 · PMU 1" before "Chip die 10 · PMU 2".
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    let run = |it: &mut std::iter::Peekable<std::str::Chars>| {
        let mut digits = String::new();
        while let Some(c) = it.next_if(char::is_ascii_digit) {
            digits.push(c);
        }
        digits.trim_start_matches('0').to_string()
    };
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let (m, n) = (run(&mut x), run(&mut y));
                let order = m.len().cmp(&n.len()).then_with(|| m.cmp(&n));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (c, d) if c != d => return c.cmp(&d),
            _ => {
                x.next();
                y.next();
            }
        }
    }
}

/// Turns a raw sensor name into something a person can read. Returns None for calibration channels.
pub fn describe(raw: &str) -> Option<(String, SensorGroup)> {
    let lower = raw.to_lowercase();
    let has = |word: &str| lower.contains(word);
    if has("tcal") {
        return None;
    }
    // The number right after the word ("PMU2 tdie3" is die 3 of the second manager, not die 2).
    let counted = |name: &str, word: &str| {
        let number: String = lower.split(word).nth(1).unwrap_or("").chars().take_while(char::is_ascii_digit).collect();
        format!("{name} {number}").trim_end().to_string()
    };
    // The sensor's own number, when its name ends in one ("GPU MTR Temp Sensor1").
    let digits = raw.strip_prefix(raw.trim_end_matches(char::is_numeric)).unwrap_or_default();
    let suffixed = |name: &str| if digits.is_empty() { name.to_string() } else { format!("{name} {digits}") };
    let (name, group) = if has("tdie") {
        (counted("Chip die", "tdie"), SensorGroup::Cpu)
    } else if has("tdev") {
        (counted("Power stage", "tdev"), SensorGroup::Other)
    } else if has("nand") {
        ("SSD".into(), SensorGroup::Storage)
    } else if has("gas gauge") {
        ("Battery gauge".into(), SensorGroup::Battery)
    } else if has("battery") {
        ("Battery".into(), SensorGroup::Battery)
    } else if has("gpu") {
        (suffixed("GPU"), SensorGroup::Gpu)
    // The M1's CPU clusters: performance (pACC) and efficiency (eACC) cores.
    } else if lower.starts_with("pacc") {
        (suffixed("Performance cores"), SensorGroup::Cpu)
    } else if lower.starts_with("eacc") {
        (suffixed("Efficiency cores"), SensorGroup::Cpu)
    } else if has("cpu") || has("soc") || has("pmu") {
        (suffixed("Chip"), SensorGroup::Cpu)
    } else {
        (plain(raw), SensorGroup::Other)
    };
    Some((name, group))
}

/// A vendor's sensor name with the boilerplate removed, in sentence case.
#[must_use]
pub fn plain(raw: &str) -> String {
    let words: Vec<String> = raw
        .split([' ', '_'])
        .filter(|w| !w.is_empty())
        .filter_map(|word| {
            let lower = word.to_lowercase();
            if ["mtr", "temp", "temperature", "sensor"].contains(&lower.as_str()) {
                return None;
            }
            // A number glued to a dropped word ("Sensor1") is kept on its own.
            let rest: String = word.chars().skip(6).collect();
            Some(if lower.starts_with("sensor") && rest.chars().all(char::is_numeric) { rest } else { word.to_string() })
        })
        .collect();
    // A short all-capital word is an abbreviation and stays as it is (ANE, ISP, TAOL), unless
    // the name is shouted, as one with a longer all-capital word is (AIRFLOW LEFT): then every
    // all-capital word is lowered. Then the first letter is a capital.
    let capitals = |w: &str| w.chars().any(char::is_alphabetic) && w == w.to_uppercase();
    let shouted = words.iter().any(|w| capitals(w) && w.chars().filter(|c| c.is_alphabetic()).count() > 4);
    let joined = words.iter().map(|w| if shouted && capitals(w) { w.to_lowercase() } else { w.clone() }).collect::<Vec<_>>().join(" ");
    let mut chars = joined.chars();
    chars.next().map_or_else(|| "Sensor".into(), |first| format!("{}{}", first.to_uppercase(), chars.as_str()))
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
    selector: u8,
    index: u32,
    bytes: [u8; 32],
}

const _: () = assert!(std::mem::size_of::<SmcKeyData>() == 80);

/// Minimal read-only client for the System Management Controller (fans and power rails).
pub struct Smc {
    connection: u32,
    /// Each key's size and data type, asked once.
    info_cache: HashMap<u32, (u32, u32)>,
}

/// A four-character code as the SMC numbers it ("flt " is 0x666c7420).
#[must_use]
pub fn four_cc(text: &str) -> u32 {
    text.bytes().take(4).fold(0, |acc, b| (acc << 8) | u32::from(b))
}

impl Smc {
    #[must_use]
    pub fn open() -> Option<Smc> {
        let service = ioreg::service("AppleSMC");
        if service == 0 {
            return None;
        }
        let mut connection = 0u32;
        let ok = unsafe { sys::IOServiceOpen(service, sys::mach_task_self_, 0, &raw mut connection) };
        ioreg::release(service);
        (ok == sys::KERN_SUCCESS).then(|| Smc { connection, info_cache: HashMap::new() })
    }

    fn call(&self, input: &SmcKeyData) -> Option<SmcKeyData> {
        let mut output = SmcKeyData::default();
        let mut size = std::mem::size_of::<SmcKeyData>();
        let r = unsafe {
            sys::IOConnectCallStructMethod(self.connection, 2, std::ptr::from_ref(input).cast(), size, (&raw mut output).cast(), &raw mut size)
        };
        (r == sys::KERN_SUCCESS && output.result == 0).then_some(output)
    }

    /// A key's size and data type.
    fn info(&mut self, code: u32) -> Option<(u32, u32)> {
        if let Some(&info) = self.info_cache.get(&code) {
            return Some(info);
        }
        let response = self.call(&SmcKeyData { key: code, selector: 9, ..Default::default() })?;
        let info = (response.key_info.data_size, response.key_info.data_type);
        (info.0 != 0).then(|| *self.info_cache.entry(code).or_insert(info))
    }

    pub fn has_key(&mut self, key: &str) -> bool {
        self.info(four_cc(key)).is_some()
    }

    /// Every key the SMC has, in its own order.
    pub fn keys(&mut self) -> Vec<String> {
        let count = self.read_number("#KEY").unwrap_or(0.0).min(20_000.0);
        (0..20_000u32)
            .take_while(|&index| f64::from(index) < count)
            .filter_map(|index| code_text(self.call(&SmcKeyData { selector: 8, index, ..Default::default() })?.key, |c| c.is_ascii_graphic() || *c == ' '))
            .collect()
    }

    /// A key's data type and its bytes, as many as its size says.
    fn read_raw(&mut self, key: &str) -> Option<(u32, Vec<u8>)> {
        let code = four_cc(key);
        let (size, kind) = self.info(code)?;
        let mut request = SmcKeyData { key: code, selector: 5, ..Default::default() };
        request.key_info.data_size = size;
        let bytes = self.call(&request)?.bytes;
        Some((kind, bytes.into_iter().take(usize::try_from(size).ok()?).collect()))
    }

    /// Reads a text key, up to its first NUL.
    pub fn read_text(&mut self, key: &str) -> Option<String> {
        let (_, bytes) = self.read_raw(key)?;
        let text = String::from_utf8(bytes.into_iter().take_while(|&c| c != 0).collect()).ok()?;
        Some(text.trim().to_string())
    }

    /// Reads a numeric key, decoding the handful of SMC data types Velm needs.
    pub fn read_number(&mut self, key: &str) -> Option<f64> {
        let (kind, bytes) = self.read_raw(key)?;
        decode_number(kind, &bytes)
    }
}

/// An SMC value of data type `kind` (its four-character code) as a number, from exactly the
/// bytes the key holds: floats little-endian as the Apple silicon SMC keeps them, the integer
/// and fixed-point types big-endian as the SMC has always kept them. A value of a type Velm
/// doesn't decode, of the wrong size for its type, or not a number, is no reading.
#[must_use]
pub fn decode_number(kind: u32, bytes: &[u8]) -> Option<f64> {
    let is = |code: &str| kind == four_cc(code);
    let v = match *bytes {
        [a, b, c, d] if is("flt ") => f64::from(f32::from_le_bytes([a, b, c, d])),
        [a] if is("ui8 ") => f64::from(a),
        [a, b] if is("ui16") => f64::from(u16::from_be_bytes([a, b])),
        [a, b, c, d] if is("ui32") => f64::from(u32::from_be_bytes([a, b, c, d])),
        [a, b] if is("fpe2") => f64::from(u16::from_be_bytes([a, b])) / 4.0,
        [a, b] if is("sp78") => f64::from(i16::from_be_bytes([a, b])) / 256.0,
        _ => return None,
    };
    v.is_finite().then_some(v)
}

impl Drop for Smc {
    fn drop(&mut self) {
        if self.connection != 0 {
            unsafe { sys::IOServiceClose(self.connection) };
        }
    }
}

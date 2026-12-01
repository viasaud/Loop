//! Network throughput, addresses, and per-process traffic from `nettop`.

use crate::cf::{self, CFTypeRef, DictExt, Value};
use crate::models::{NetworkInterface, NetworkSnapshot, Pid};
use crate::sys::{self, Date, DISTANT_PAST};
use std::collections::HashMap;
use std::ffi::{c_char, CStr};

#[derive(Default)]
struct Info {
    primary: Option<String>,
    kind: Option<String>,
    router: Option<String>,
    dns: Vec<String>,
    /// Each interface's IPv4 address.
    addresses: HashMap<String, String>,
}

struct Counter {
    name: String,
    bytes_in: u64,
    bytes_out: u64,
}

pub struct NetworkSampler {
    last_in: Option<u64>,
    last_out: Option<u64>,
    session_in: u64,
    session_out: u64,
    info: Info,
    info_refreshed: Date,
    /// Interface names by index. Looking one up walks every address on the Mac, so each is
    /// looked up once and kept until the rest of the network details are next refreshed.
    interface_names: HashMap<u16, String>,
    counter_buffer: Vec<u8>,
}

impl Default for NetworkSampler {
    fn default() -> Self {
        NetworkSampler {
            last_in: None,
            last_out: None,
            session_in: 0,
            session_out: 0,
            info: Info::default(),
            info_refreshed: DISTANT_PAST,
            interface_names: HashMap::new(),
            counter_buffer: Vec::new(),
        }
    }
}

/// Only real hardware links count toward throughput, so VPN tunnels and bridges aren't counted twice.
fn is_physical(name: &str) -> bool {
    name.starts_with("en") || name.starts_with("pdp_ip")
}

impl NetworkSampler {
    pub fn sample(&mut self, interval: f64, now: Date) -> NetworkSnapshot {
        let mut snapshot = NetworkSnapshot::default();
        if now - self.info_refreshed > 10.0 {
            self.info = read_info();
            self.info_refreshed = now;
            self.interface_names.clear();
        }
        let counters = self.read_counters();
        let (mut total_in, mut total_out) = (0u64, 0u64);
        for c in counters.iter().filter(|c| is_physical(&c.name)) {
            total_in = total_in.wrapping_add(c.bytes_in);
            total_out = total_out.wrapping_add(c.bytes_out);
        }
        if let (Some(li), Some(lo)) = (self.last_in, self.last_out) && interval > 0.0 {
            // A counter that goes backwards means an interface went away; skip that tick.
            let di = total_in.saturating_sub(li);
            let d_out = total_out.saturating_sub(lo);
            snapshot.down_rate = di as f64 / interval;
            snapshot.up_rate = d_out as f64 / interval;
            self.session_in = self.session_in.wrapping_add(di);
            self.session_out = self.session_out.wrapping_add(d_out);
        }
        self.last_in = Some(total_in);
        self.last_out = Some(total_out);
        snapshot.session_in = self.session_in;
        snapshot.session_out = self.session_out;
        snapshot.primary_interface = self.info.primary.clone();
        snapshot.primary_kind = self.info.kind.clone();
        snapshot.router = self.info.router.clone();
        snapshot.dns = self.info.dns.clone();
        snapshot.interfaces = counters
            .iter()
            .filter_map(|c| {
                let ipv4 = self.info.addresses.get(&c.name).cloned();
                if (ipv4.is_none() && Some(&c.name) != self.info.primary.as_ref()) || c.name.starts_with("lo") {
                    return None;
                }
                Some(NetworkInterface { name: c.name.clone(), ipv4 })
            })
            .collect();
        snapshot.vpn_active = snapshot.interfaces.iter().any(|i| {
            (i.name.starts_with("utun") || i.name.starts_with("ipsec") || i.name.starts_with("ppp")) && i.ipv4.is_some()
        });
        snapshot
    }

    fn interface_name(&mut self, index: u16) -> Option<String> {
        if let Some(n) = self.interface_names.get(&index) {
            return Some(n.clone());
        }
        let mut buf = [0 as c_char; libc::IF_NAMESIZE + 1];
        let r = unsafe { libc::if_indextoname(index as u32, buf.as_mut_ptr()) };
        if r.is_null() {
            return None;
        }
        let name = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
        self.interface_names.insert(index, name.clone());
        Some(name)
    }

    fn read_counters(&mut self) -> Vec<Counter> {
        const NET_RT_IFLIST2: i32 = 6;
        const RTM_IFINFO2: u8 = 0x12;
        let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, NET_RT_IFLIST2, 0];
        let mut length = 0usize;
        unsafe {
            if libc::sysctl(mib.as_mut_ptr(), 6, std::ptr::null_mut(), &mut length, std::ptr::null_mut(), 0) != 0 || length == 0 {
                return Vec::new();
            }
            // Room to spare, so an interface that appears between the two calls still fits.
            length += 4096;
            if self.counter_buffer.len() < length {
                self.counter_buffer = vec![0; length];
            }
            length = self.counter_buffer.len();
            if libc::sysctl(mib.as_mut_ptr(), 6, self.counter_buffer.as_mut_ptr() as *mut _, &mut length, std::ptr::null_mut(), 0) != 0 {
                return Vec::new();
            }
        }
        let buffer = std::mem::take(&mut self.counter_buffer);
        let mut result = Vec::new();
        let mut offset = 0usize;
        let u16_at = |o: usize| u16::from_ne_bytes([buffer[o], buffer[o + 1]]);
        let u64_at = |o: usize| u64::from_ne_bytes(buffer[o..o + 8].try_into().unwrap());
        // if_msghdr2: msglen at 0, type at 3, index at 12, if_data64 at 32
        // (its byte counters at +64 and +72); 160 bytes in all.
        while offset + 4 <= length {
            let message_length = u16_at(offset) as usize;
            if message_length == 0 {
                break;
            }
            if buffer[offset + 3] == RTM_IFINFO2 && offset + 160 <= length {
                let index = u16_at(offset + 12);
                if let Some(name) = self.interface_name(index) {
                    result.push(Counter {
                        name,
                        bytes_in: u64_at(offset + 32 + 64),
                        bytes_out: u64_at(offset + 32 + 72),
                    });
                }
            }
            offset += message_length;
        }
        self.counter_buffer = buffer;
        result
    }
}

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCDynamicStoreCreate(alloc: CFTypeRef, name: CFTypeRef, callout: *const u8, context: *const u8) -> CFTypeRef;
    fn SCDynamicStoreCopyValue(store: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn SCNetworkInterfaceCopyAll() -> CFTypeRef;
    fn SCNetworkInterfaceGetBSDName(i: CFTypeRef) -> CFTypeRef;
    fn SCNetworkInterfaceGetLocalizedDisplayName(i: CFTypeRef) -> CFTypeRef;
}

/// A value from the system configuration store, such as `State:/Network/Global/IPv4`.
pub fn dynamic_store_value(key: &str) -> Option<Value> {
    unsafe {
        let name = cf::string("Velm");
        let store = cf::Owned::new(SCDynamicStoreCreate(std::ptr::null(), name.0, std::ptr::null(), std::ptr::null()))?;
        let k = cf::string(key);
        cf::Owned::new(SCDynamicStoreCopyValue(store.0, k.0)).map(|o| o.value())
    }
}

fn read_info() -> Info {
    let mut info = Info::default();
    if let Some(Value::Dict(global)) = dynamic_store_value("State:/Network/Global/IPv4") {
        info.primary = global.str("PrimaryInterface").map(str::to_owned);
        info.router = global.str("Router").map(str::to_owned);
    }
    if let Some(Value::Dict(dns)) = dynamic_store_value("State:/Network/Global/DNS") {
        // Link-local servers carry an interface suffix (fe80::1%en0) that means nothing to a reader.
        info.dns = dns
            .array("ServerAddresses")
            .unwrap_or(&[])
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.split('%').next().unwrap_or(s).to_string())
            .collect();
    }
    if let Some(primary) = &info.primary {
        info.kind = display_name(primary).or_else(|| primary.starts_with("utun").then(|| "VPN".to_string()));
    }

    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 || list.is_null() {
            return info;
        }
        let mut cursor = list;
        while !cursor.is_null() {
            let entry = &*cursor;
            cursor = entry.ifa_next;
            if entry.ifa_addr.is_null() {
                continue;
            }
            if (*entry.ifa_addr).sa_family as i32 != libc::AF_INET {
                continue;
            }
            if let Some(v4) = host_string(entry.ifa_addr, std::mem::size_of::<libc::sockaddr_in>() as u32) {
                info.addresses.insert(CStr::from_ptr(entry.ifa_name).to_string_lossy().into_owned(), v4);
            }
        }
        libc::freeifaddrs(list);
    }
    info
}

/// What System Settings calls an interface ("Wi-Fi", "Thunderbolt Bridge"), by its BSD name.
fn display_name(bsd_name: &str) -> Option<String> {
    unsafe {
        let all = cf::Owned::new(SCNetworkInterfaceCopyAll())?;
        for i in 0..cf::CFArrayGetCount(all.0) {
            let interface = cf::CFArrayGetValueAtIndex(all.0, i);
            let bsd = SCNetworkInterfaceGetBSDName(interface);
            let display = SCNetworkInterfaceGetLocalizedDisplayName(interface);
            if !bsd.is_null() && !display.is_null() && cf::read_string(bsd) == bsd_name {
                return Some(cf::read_string(display));
            }
        }
        None
    }
}

unsafe fn host_string(address: *const libc::sockaddr, length: u32) -> Option<String> {
    let mut host = [0 as c_char; libc::NI_MAXHOST as usize];
    unsafe {
        if libc::getnameinfo(address, length, host.as_mut_ptr(), host.len() as u32, std::ptr::null_mut(), 0, libc::NI_NUMERICHOST) != 0 {
            return None;
        }
        Some(CStr::from_ptr(host.as_ptr()).to_string_lossy().into_owned())
    }
}

/// Attributes traffic to processes using `nettop`, the only unprivileged source macOS offers.
///
/// Each poll is a short one-shot run, so there is never a helper process left behind.
#[derive(Default)]
pub struct NetTopMonitor {
    totals: HashMap<Pid, (f64, f64)>,
    polled: Option<Date>,
    rates: HashMap<Pid, (f64, f64)>,
}

impl NetTopMonitor {
    /// The latest per-process rates (down, up), refreshed at most every few seconds.
    pub fn poll(&mut self, now: Date, minimum_interval: f64) -> HashMap<Pid, (f64, f64)> {
        if let Some(p) = self.polled && now - p < minimum_interval {
            return self.rates.clone();
        }
        let rows = run_nettop();
        if rows.is_empty() {
            return self.rates.clone();
        }
        let mut next: HashMap<Pid, (f64, f64)> = HashMap::with_capacity(rows.len());
        for (pid, bin, bout) in rows {
            let e = next.entry(pid).or_insert((0.0, 0.0));
            e.0 += bin;
            e.1 += bout;
        }
        if let Some(polled) = self.polled {
            let elapsed = now - polled;
            let mut updated = HashMap::new();
            if elapsed > 0.0 && elapsed < 60.0 {
                for (pid, current) in &next {
                    let Some(previous) = self.totals.get(pid) else { continue };
                    let down = (current.0 - previous.0).max(0.0) / elapsed;
                    let up = (current.1 - previous.1).max(0.0) / elapsed;
                    if down > 0.0 || up > 0.0 {
                        updated.insert(*pid, (down, up));
                    }
                }
            }
            self.rates = updated;
        }
        self.totals = next;
        self.polled = Some(now);
        self.rates.clone()
    }

    pub fn reset(&mut self) {
        self.totals.clear();
        self.rates.clear();
        self.polled = None;
    }
}

fn run_nettop() -> Vec<(Pid, f64, f64)> {
    // -n skips reverse DNS, which is what makes a one-shot sample return instantly.
    // -t external leaves out loopback, so an app talking to itself on localhost is not
    // counted as traffic the headline figure (which reads the real interfaces) never sees.
    let Some(text) = sys::run_text("/usr/bin/nettop", &["-P", "-L", "1", "-x", "-n", "-t", "external", "-J", "bytes_in,bytes_out"]) else {
        return Vec::new();
    };
    text.lines().filter_map(parse_nettop_line).collect()
}

/// Parses one `name.pid,bytes_in,bytes_out,` row.
pub fn parse_nettop_line(line: &str) -> Option<(Pid, f64, f64)> {
    let fields: Vec<&str> = line.split(',').collect();
    if fields.len() < 3 {
        return None;
    }
    let dot = fields[0].rfind('.')?;
    let pid: Pid = fields[0][dot + 1..].parse().ok()?;
    Some((pid, fields[1].parse().ok()?, fields[2].parse().ok()?))
}

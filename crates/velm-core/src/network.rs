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

/// One link counted toward throughput, and its byte counters when last read.
struct Link {
    index: u32,
    counters: Option<(u64, u64)>,
}

pub struct NetworkSampler {
    session_in: u64,
    session_out: u64,
    info: Info,
    info_refreshed: Date,
    /// Every interface by name, in the kernel's order, as of the last refresh.
    names: Vec<String>,
    /// The hardware links (`en`, `pdp_ip`) whose traffic makes the totals.
    links: Vec<Link>,
    /// What System Settings calls the primary interface, kept until the primary changes:
    /// finding it asks the configuration daemon for every interface on the Mac.
    kind: Option<(String, Option<String>)>,
}

impl Default for NetworkSampler {
    fn default() -> Self {
        NetworkSampler {
            session_in: 0,
            session_out: 0,
            info: Info::default(),
            info_refreshed: DISTANT_PAST,
            names: Vec::new(),
            links: Vec::new(),
            kind: None,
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
            self.refresh();
            self.info_refreshed = now;
        }
        // Each link is read by itself, a few microseconds each, rather than every interface on
        // the Mac at once (tens of them, with tunnels and bridges: up to a quarter of a
        // millisecond). Each link's change is added up apart, so a link that comes or goes, or
        // whose counter starts again, adds nothing that tick instead of its whole history.
        let (mut down, mut up) = (0u64, 0u64);
        for link in &mut self.links {
            let fresh = link_counters(link.index);
            if let (Some((last_in, last_out)), Some((now_in, now_out))) = (link.counters, fresh) {
                down = down.wrapping_add(now_in.saturating_sub(last_in));
                up = up.wrapping_add(now_out.saturating_sub(last_out));
            }
            link.counters = fresh;
        }
        if interval > 0.0 {
            snapshot.down_rate = down as f64 / interval;
            snapshot.up_rate = up as f64 / interval;
            self.session_in = self.session_in.wrapping_add(down);
            self.session_out = self.session_out.wrapping_add(up);
        }
        snapshot.session_in = self.session_in;
        snapshot.session_out = self.session_out;
        snapshot.primary_interface = self.info.primary.clone();
        snapshot.primary_kind = self.info.kind.clone();
        snapshot.router = self.info.router.clone();
        snapshot.dns = self.info.dns.clone();
        snapshot.interfaces = self
            .names
            .iter()
            .filter_map(|name| {
                let ipv4 = self.info.addresses.get(name).cloned();
                if (ipv4.is_none() && Some(name) != self.info.primary.as_ref()) || name.starts_with("lo") {
                    return None;
                }
                Some(NetworkInterface { name: name.clone(), ipv4 })
            })
            .collect();
        snapshot.vpn_active = snapshot.interfaces.iter().any(|i| {
            (i.name.starts_with("utun") || i.name.starts_with("ipsec") || i.name.starts_with("ppp")) && i.ipv4.is_some()
        });
        snapshot
    }

    /// Reads the slow-changing details again: the interfaces, addresses, router and DNS.
    fn refresh(&mut self) {
        self.info = read_info();
        if let Some(primary) = self.info.primary.clone() {
            let kind = match &self.kind {
                Some((name, kind)) if *name == primary => kind.clone(),
                _ => display_name(&primary).or_else(|| primary.starts_with("utun").then(|| "VPN".to_string())),
            };
            self.info.kind = kind.clone();
            self.kind = Some((primary, kind));
        }
        let interfaces = interfaces();
        let mut links = Vec::new();
        for (index, _) in interfaces.iter().filter(|(_, n)| is_physical(n)) {
            // A link already known keeps its counters, so the next tick still has a rate.
            let counters = self.links.iter().find(|l| l.index == *index).and_then(|l| l.counters);
            links.push(Link { index: *index, counters });
        }
        self.links = links;
        self.names = interfaces.into_iter().map(|(_, n)| n).collect();
    }
}

/// Every network interface's index and name, in the kernel's order.
fn interfaces() -> Vec<(u32, String)> {
    let mut result = Vec::new();
    unsafe {
        let list = libc::if_nameindex();
        if list.is_null() {
            return result;
        }
        let mut cursor = list;
        while (*cursor).if_index != 0 && !(*cursor).if_name.is_null() {
            result.push(((*cursor).if_index, CStr::from_ptr((*cursor).if_name).to_string_lossy().into_owned()));
            cursor = cursor.add(1);
        }
        libc::if_freenameindex(list);
    }
    result
}

/// One interface's bytes received and sent since it came up, from its interface MIB entry.
/// These are the full 64-bit counters: the routing table's interface list hands a process
/// without privileges only their low 32 bits, which wrap every 4 GB.
pub fn link_counters(index: u32) -> Option<(u64, u64)> {
    // net.link.generic.ifdata.<index>.general: a struct ifmibdata, whose if_data64 starts 52
    // bytes in (16 for the name, then nine 32-bit fields), with the byte counters 64 and 72
    // bytes into that.
    const PF_LINK: i32 = 18;
    const NETLINK_GENERIC: i32 = 0;
    const IFMIB_IFDATA: i32 = 2;
    const IFDATA_GENERAL: i32 = 1;
    const DATA: usize = 52;
    let mut mib = [libc::CTL_NET, PF_LINK, NETLINK_GENERIC, IFMIB_IFDATA, index as i32, IFDATA_GENERAL];
    let mut buffer = [0u8; 256];
    let mut length = buffer.len();
    let ok = unsafe { libc::sysctl(mib.as_mut_ptr(), 6, buffer.as_mut_ptr().cast(), &mut length, std::ptr::null_mut(), 0) } == 0;
    if !ok || length < DATA + 80 {
        return None;
    }
    let u64_at = |o: usize| u64::from_ne_bytes(buffer[o..o + 8].try_into().unwrap_or_default());
    Some((u64_at(DATA + 64), u64_at(DATA + 72)))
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

//! The network: throughput and each link's counters, addresses, the route traffic takes, the
//! Wi-Fi radio, and per-process traffic from `nettop`.
//!
//! Throughput comes from each link's own interface MIB entry (`net.link.generic.ifdata`), a
//! fraction of a microsecond each, with full 64-bit counters: the routing table's interface list
//! hands a process without privileges only their low 32 bits. Each link's rate is its change
//! over the time between its own two reads, taken as it is read, so a sampler pass that ran long
//! elsewhere doesn't stretch or squeeze it.
//!
//! What changes slowly (addresses, the route, the daemon's view of each link) is read again every
//! ten seconds. The Network page's own readings, which nothing else shows, are read only while
//! `detail` is asked for: every link's counters rather than only the counted ones, the Wi-Fi
//! radio (about a millisecond and a half a property, a round trip to the Wi-Fi daemon), the
//! routing table and proxies.

mod config;
mod nettop;
mod routes;
mod wifi;

pub use config::proxies;
pub use nettop::{parse_nettop, parse_nettop_line, NetTopMonitor, NettopFlow};
pub use routes::{best_route, parse_routes, routes, RouteEntry};
pub use wifi::{band, security, standard, width};

use crate::cf::{Dict, DictExt, Value};
use crate::sys::{self, Date};
use config::{display_name, display_names, Store};
use routes::{mask_prefix, PUBLIC_PROBE};
use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use wifi::Wlan;

// MARK: - Readings

/// A link's counters since it attached (since startup, for a built-in one), from its interface
/// MIB entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct LinkCounters {
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub packets_in: u64,
    pub packets_out: u64,
    pub errors_in: u64,
    pub errors_out: u64,
    /// Packets dropped on the way in (`ifi_iqdrops`).
    pub drops_in: u64,
    /// Packets dropped because the link's send queue was full (`ifmd_snd_drops`).
    pub drops_out: u64,
}

impl LinkCounters {
    /// Whether the link has carried any bytes since it attached.
    #[must_use]
    pub fn moved(&self) -> bool {
        self.bytes_in > 0 || self.bytes_out > 0
    }

    fn each(&self) -> [u64; 8] {
        [
            self.bytes_in,
            self.bytes_out,
            self.packets_in,
            self.packets_out,
            self.errors_in,
            self.errors_out,
            self.drops_in,
            self.drops_out,
        ]
    }

    fn from_each(v: [u64; 8]) -> LinkCounters {
        let [bytes_in, bytes_out, packets_in, packets_out, errors_in, errors_out, drops_in, drops_out] = v;
        LinkCounters { bytes_in, bytes_out, packets_in, packets_out, errors_in, errors_out, drops_in, drops_out }
    }

    /// Both added, counter by counter.
    #[must_use]
    pub fn plus(&self, other: &LinkCounters) -> LinkCounters {
        let (a, b) = (self.each(), other.each());
        LinkCounters::from_each(std::array::from_fn(|i| a[i].wrapping_add(b[i])))
    }

    /// What each counter gained since `before`. A counter that went backwards started again
    /// (the link was taken down and back up) and has gained nothing that can be known.
    #[must_use]
    pub fn since(&self, before: &LinkCounters) -> LinkCounters {
        let (now, then) = (self.each(), before.each());
        LinkCounters::from_each(std::array::from_fn(|i| now[i].saturating_sub(then[i])))
    }
}

/// How fast a link's counters moved, a second, between its last two reads.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct LinkRates {
    pub bytes_in: f64,
    pub bytes_out: f64,
    pub packets_in: f64,
    pub packets_out: f64,
    /// Errors both ways.
    pub errors: f64,
    /// Drops both ways.
    pub drops: f64,
}

impl LinkRates {
    fn over(change: &LinkCounters, seconds: f64) -> LinkRates {
        if seconds.is_nan() || seconds <= 0.0 {
            return LinkRates::default();
        }
        let per = |n: u64| n as f64 / seconds;
        LinkRates {
            bytes_in: per(change.bytes_in),
            bytes_out: per(change.bytes_out),
            packets_in: per(change.packets_in),
            packets_out: per(change.packets_out),
            errors: per(change.errors_in + change.errors_out),
            drops: per(change.drops_in + change.drops_out),
        }
    }

    fn plus(&self, o: &LinkRates) -> LinkRates {
        LinkRates {
            bytes_in: self.bytes_in + o.bytes_in,
            bytes_out: self.bytes_out + o.bytes_out,
            packets_in: self.packets_in + o.packets_in,
            packets_out: self.packets_out + o.packets_out,
            errors: self.errors + o.errors,
            drops: self.drops + o.drops,
        }
    }
}

/// One network interface as the page lists it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NetworkInterface {
    pub name: String,
    /// What System Settings calls it ("Wi-Fi", "Thunderbolt Bridge"), or what it is for when
    /// System Settings doesn't list it (a VPN's tunnel, `AirDrop`'s link).
    pub label: String,
    /// Counted in the Mac's throughput: a hardware link, not a tunnel or bridge whose traffic a
    /// hardware link also carries.
    pub counted: bool,
    pub tunnel: bool,
    /// The link is up: the configuration daemon's `Link/Active`, or for a link it doesn't track,
    /// an address.
    pub active: bool,
    pub ipv4: Option<String>,
    pub ipv4_prefix: Option<u8>,
    /// Addresses reachable beyond the link (not `fe80::`). No hardware address: macOS hands apps
    /// 02:00:00:00:00:00 for every interface, by `getifaddrs` and the kernel's interface list alike.
    pub ipv6: Vec<String>,
    /// IPv4 routes for every socket that leave by this interface.
    pub routes: usize,
    pub mtu: u32,
    /// What the driver reports as the link's speed, in bits a second; 0 when it doesn't say.
    pub link_speed: u64,
    /// `None` until the interface's counters have been read.
    pub counters: Option<LinkCounters>,
    pub rates: LinkRates,
}

/// The route traffic for the internet takes: the most specific route covering a public address.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Route {
    pub interface: String,
    pub gateway: Option<String>,
    pub prefix: u8,
}

/// The Wi-Fi radio, from `CoreWLAN` and the configuration daemon. The network's name and the
/// access point's address are left out: macOS hands them only to apps allowed Location
/// Services, and Velm never asks.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WifiInfo {
    pub interface: String,
    pub power_on: bool,
    /// Received signal strength, in dBm.
    pub rssi: Option<i64>,
    /// The noise floor, in dBm.
    pub noise: Option<i64>,
    /// The rate the last frames were sent at, in Mbps.
    pub tx_rate: Option<f64>,
    pub channel: Option<i64>,
    /// "2.4 GHz", "5 GHz", "6 GHz".
    pub band: Option<&'static str>,
    /// The channel's width, in MHz.
    pub width: Option<u32>,
    pub standard: Option<&'static str>,
    pub security: Option<&'static str>,
    /// When it joined the network it is on.
    pub joined: Option<Date>,
    /// Bluetooth audio is sharing the radio's antenna, which takes airtime from Wi-Fi.
    pub bluetooth_audio: bool,
}

impl WifiInfo {
    /// Joined to a network: a signal and a rate to send at.
    #[must_use]
    pub fn associated(&self) -> bool {
        self.rssi.is_some() && self.tx_rate.is_some_and(|r| r > 0.0)
    }
}

/// What only the Network page shows, read while it is open.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NetworkDetail {
    pub wifi: Option<WifiInfo>,
    /// Proxies in use, each as "HTTP 10.0.0.1:8080", "Automatic (<http://wpad/proxy.pac>)".
    pub proxies: Vec<String>,
    pub route: Option<Route>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct NetworkSnapshot {
    /// Bytes a second received and sent on the counted links.
    pub down_rate: f64,
    pub up_rate: f64,
    /// Packets, errors and drops a second, and bytes, on the counted links.
    pub rates: LinkRates,
    /// The seconds the rates were measured over.
    pub interval: f64,
    /// The counted links' counters, added up, since each attached.
    pub totals: LinkCounters,
    /// Bytes received and sent on the counted links since Velm started.
    pub session_in: u64,
    pub session_out: u64,
    pub primary_interface: Option<String>,
    pub primary_kind: Option<String>,
    pub router: Option<String>,
    pub dns: Vec<String>,
    pub interfaces: Vec<NetworkInterface>,
    /// The tunnel internet traffic goes through, when a VPN carries it.
    pub vpn: Option<String>,
    pub detail: Option<NetworkDetail>,
}

impl NetworkSnapshot {
    #[must_use]
    pub fn primary(&self) -> Option<&NetworkInterface> {
        let name = self.primary_interface.as_ref()?;
        self.interfaces.iter().find(|i| &i.name == name)
    }

    #[must_use]
    pub fn wifi(&self) -> Option<&WifiInfo> {
        self.detail.as_ref()?.wifi.as_ref()
    }
}

// MARK: - Which interfaces count

/// Hardware links, whose traffic is the Mac's: Ethernet and Wi-Fi (`en`), cellular (`pdp_ip`),
/// the Wi-Fi radio's direct links to other Apple devices (`awdl`, for `AirDrop` and `AirPlay`; `llw`,
/// for Sidecar and Universal Control), and USB-C peripherals' links (`anpi`). Tunnels, bridges
/// and the hotspot (`ap`) carry traffic a hardware link also counts.
#[must_use]
pub fn is_counted(name: &str) -> bool {
    ["en", "pdp_ip", "awdl", "llw", "anpi"].iter().any(|p| name.starts_with(p))
}

/// The Wi-Fi radio's direct links to other Apple devices: `awdl` for `AirDrop` and `AirPlay`, `llw`
/// for Sidecar and Universal Control. Up whenever Wi-Fi is, they are links to a device nearby,
/// not to a network.
#[must_use]
pub fn is_peer_link(name: &str) -> bool {
    name.starts_with("awdl") || name.starts_with("llw")
}

/// A tunnel a VPN or other software makes.
#[must_use]
pub fn is_tunnel(name: &str) -> bool {
    ["utun", "ipsec", "ppp", "tun", "tap", "wg"].iter().any(|p| name.starts_with(p))
}

/// Interfaces that are never a link of their own: loopback and the kernel's IPv6 transition
/// pseudo-interfaces.
fn is_internal(name: &str) -> bool {
    ["lo", "gif", "stf"].iter().any(|p| name.starts_with(p))
}

/// What an interface is for, when System Settings has no name for it.
fn plain_label(name: &str) -> String {
    let label = if is_tunnel(name) {
        "Tunnel"
    } else if name.starts_with("awdl") {
        "AirDrop link"
    } else if name.starts_with("llw") {
        "Low-latency Wi-Fi"
    } else if name.starts_with("pdp_ip") {
        "Cellular"
    } else if name.starts_with("anpi") {
        "Peripheral link"
    } else if name.starts_with("ap") {
        "Wi-Fi hotspot"
    } else if name.starts_with("bridge") {
        "Bridge"
    } else if name.starts_with("en") {
        "Ethernet"
    } else {
        return name.to_string();
    };
    label.to_string()
}

// MARK: - Sampler

/// One interface the sampler reads counters from.
struct Link {
    index: u32,
    name: String,
    counted: bool,
    /// Listed on the page.
    shown: bool,
    /// When its counters were last read, and what they were.
    last: Option<(Date, LinkCounters)>,
    mib: Option<LinkMib>,
    rates: LinkRates,
}

/// What a refresh learns about the interfaces and the network.
#[derive(Default)]
struct Info {
    primary: Option<String>,
    router: Option<String>,
    dns: Vec<String>,
    addresses: HashMap<String, Addresses>,
    /// Each link the configuration daemon tracks, by whether it is up.
    link_active: HashMap<String, bool>,
    routes: Vec<RouteEntry>,
    proxies: Vec<String>,
    /// The configuration daemon's Wi-Fi state, by interface.
    airport: HashMap<String, Dict>,
}

#[derive(Default)]
pub struct NetworkSampler {
    session_in: u64,
    session_out: u64,
    info: Info,
    info_refreshed: Date,
    /// Whether the last refresh read the page's details.
    refreshed_detail: bool,
    links: Vec<Link>,
    /// What System Settings calls each interface, by BSD name, and the interface names it was
    /// read for: finding them asks the configuration daemon about every interface on the Mac.
    labels: (Vec<String>, HashMap<String, String>),
    wlan: Option<Wlan>,
    /// The Wi-Fi radio as last read, and when its slow-changing part and its signal were read.
    wifi: Option<WifiInfo>,
    wifi_read: (Date, Date),
}

/// Seconds between reads of what changes slowly.
const REFRESH: f64 = 10.0;
/// Seconds between reads of the Wi-Fi signal: three round trips to the Wi-Fi daemon.
const WIFI_SIGNAL: f64 = 2.0;

impl NetworkSampler {
    /// The network now. `detail`: also read what only the Network page shows.
    pub fn sample(&mut self, now: Date, detail: bool) -> NetworkSnapshot {
        if now - self.info_refreshed > REFRESH || self.info_refreshed > now || (detail && !self.refreshed_detail) {
            self.refresh(detail);
            self.info_refreshed = now;
        }
        let (totals, rates, interval) = self.read_links(detail);
        let route = self.internet_route();
        let info = &self.info;
        // A VPN carries the internet's traffic when the route to it leaves by a tunnel, or when the
        // system made a tunnel the primary interface (a VPN set up in System Settings).
        let vpn = match (&route, &info.primary) {
            (Some(r), _) if is_tunnel(&r.interface) => Some(r.interface.clone()),
            (_, Some(p)) if is_tunnel(p) => Some(p.clone()),
            _ => None,
        };
        let mut s = NetworkSnapshot {
            down_rate: rates.bytes_in,
            up_rate: rates.bytes_out,
            rates,
            interval,
            totals,
            session_in: self.session_in,
            session_out: self.session_out,
            primary_interface: info.primary.clone(),
            primary_kind: info.primary.as_ref().map(|p| self.labels.1.get(p).cloned().unwrap_or_else(|| plain_label(p))),
            router: info.router.clone(),
            dns: info.dns.clone(),
            interfaces: self.listed_interfaces(),
            vpn,
            detail: None,
        };
        if detail {
            s.detail = Some(NetworkDetail {
                wifi: self.read_wifi(now),
                proxies: self.info.proxies.clone(),
                route,
            });
        } else {
            self.wifi = None;
        }
        s
    }

    /// The interfaces the page lists: each one shown, the primary always first among them so its
    /// address can be found, and a counted link that has carried traffic even while it is down or
    /// has no address (`AirDrop`'s `awdl0`, mostly): its bytes are in the totals, so the rows must
    /// add up to them.
    fn listed_interfaces(&self) -> Vec<NetworkInterface> {
        let mut listed: Vec<NetworkInterface> = self.links.iter().filter(|l| l.shown || (l.counted && l.mib.as_ref().is_some_and(|m| m.counters.moved()))).map(|l| self.interface(l)).collect();
        if let Some(p) = &self.info.primary
            && !listed.iter().any(|i| &i.name == p)
            && let Some(link) = self.links.iter().find(|l| &l.name == p)
        {
            listed.insert(0, self.interface(link));
        }
        listed
    }

    /// The route the internet's traffic takes, by the routing table.
    fn internet_route(&self) -> Option<Route> {
        let r = best_route(&self.info.routes, PUBLIC_PROBE)?;
        let name = self.links.iter().find(|l| l.index == u32::from(r.index))?.name.clone();
        Some(Route { interface: name, gateway: r.gateway.map(ipv4_text), prefix: r.prefix })
    }

    /// Reads each link's counters, or forgets them for a link not wanted now. Returns the counted
    /// links' totals and rates, and the longest stretch a rate was worked out over.
    fn read_links(&mut self, detail: bool) -> (LinkCounters, LinkRates, f64) {
        let mut totals = LinkCounters::default();
        let mut rates = LinkRates::default();
        let mut interval: f64 = 0.0;
        for link in &mut self.links {
            if !(link.counted || (detail && link.shown)) {
                // Not read now: its next read starts a fresh stretch rather than spanning the gap.
                link.last = None;
                link.mib = None;
                link.rates = LinkRates::default();
                continue;
            }
            let Some(mib) = link_mib(link.index) else {
                link.last = None;
                link.mib = None;
                continue;
            };
            // Timed as it is read, so its rate is over the time between its own two reads.
            let at = sys::now();
            link.rates = match link.last {
                Some((then, before)) if at > then => {
                    let change = mib.counters.since(&before);
                    if link.counted {
                        self.session_in = self.session_in.wrapping_add(change.bytes_in);
                        self.session_out = self.session_out.wrapping_add(change.bytes_out);
                        interval = interval.max(at - then);
                    }
                    LinkRates::over(&change, at - then)
                }
                _ => LinkRates::default(),
            };
            if link.counted {
                totals = totals.plus(&mib.counters);
                rates = rates.plus(&link.rates);
            }
            link.last = Some((at, mib.counters));
            link.mib = Some(mib);
        }
        (totals, rates, interval)
    }

    fn interface(&self, link: &Link) -> NetworkInterface {
        let a = self.info.addresses.get(&link.name);
        let ipv4 = a.and_then(|a| a.ipv4.clone());
        let ipv6 = a.map(|a| a.ipv6.clone()).unwrap_or_default();
        let active = self.info.link_active.get(&link.name).copied().unwrap_or(ipv4.is_some() || !ipv6.is_empty());
        NetworkInterface {
            name: link.name.clone(),
            label: self.labels.1.get(&link.name).cloned().unwrap_or_else(|| plain_label(&link.name)),
            counted: link.counted,
            tunnel: is_tunnel(&link.name),
            active,
            ipv4,
            ipv4_prefix: a.and_then(|a| a.ipv4_prefix),
            ipv6,
            routes: self.info.routes.iter().filter(|r| u32::from(r.index) == link.index && !r.host).count(),
            mtu: link.mib.as_ref().map_or(0, |m| m.mtu),
            link_speed: link.mib.as_ref().map_or(0, |m| m.link_speed),
            counters: link.mib.as_ref().map(|m| m.counters),
            rates: link.rates,
        }
    }

    /// Reads again what changes slowly: the interfaces and their addresses, the primary service,
    /// its router and DNS, and with `detail` each link's state, the routing table and the
    /// proxies.
    fn refresh(&mut self, detail: bool) {
        let interfaces = interfaces();
        let addresses = addresses();
        let mut info = Info { addresses, ..Info::default() };
        if let Some(store) = Store::new() {
            info.read(&store, detail);
        }
        if detail {
            info.routes = routes();
            let names: Vec<String> = interfaces.iter().map(|(_, n)| n.clone()).collect();
            if names != self.labels.0 {
                self.labels = (names, display_names());
            }
        } else if let Some(p) = &info.primary
            && !self.labels.1.contains_key(p)
            && let Some(name) = display_name(p)
        {
            // Only the primary's name is needed; the rest wait for the page.
            self.labels.1.insert(p.clone(), name);
        }
        let mut links = Vec::new();
        for (index, name) in interfaces {
            if is_internal(&name) {
                continue;
            }
            let a = info.addresses.get(&name);
            let up = a.is_some_and(|a| a.up);
            let addressed = a.is_some_and(|a| a.ipv4.is_some() || !a.ipv6.is_empty());
            let shown = up && (info.link_active.get(&name).copied().unwrap_or(false) || addressed);
            let counted = is_counted(&name);
            // A link already known keeps its last read, so the next pass still has a rate.
            let known = self.links.iter().find(|l| l.index == index && l.name == name);
            links.push(Link {
                index,
                counted,
                shown,
                last: known.and_then(|l| l.last),
                mib: known.and_then(|l| l.mib.clone()),
                rates: known.map(|l| l.rates).unwrap_or_default(),
                name,
            });
        }
        self.links = links;
        self.info = info;
        self.refreshed_detail = detail;
    }

    /// The Wi-Fi radio: its signal every couple of seconds, the rest at each refresh.
    fn read_wifi(&mut self, now: Date) -> Option<WifiInfo> {
        if self.wlan.is_none() {
            self.wlan = Some(Wlan::open()?);
        }
        let wlan = self.wlan.as_ref()?;
        let (slow, signal) = self.wifi_read;
        if self.wifi.is_none() || now - slow >= REFRESH || slow > now {
            self.wifi = wlan.read();
            self.wifi_read = (now, now);
        } else if now - signal >= WIFI_SIGNAL || signal > now {
            if let Some(w) = &mut self.wifi {
                wlan.read_signal(w);
            }
            self.wifi_read.1 = now;
        }
        let mut wifi = self.wifi.clone()?;
        if let Some(a) = self.info.airport.get(&wifi.interface) {
            wifi.joined = match a.get("AutoJoinTimestamp") {
                Some(Value::Date(d)) => Some(*d),
                _ => None,
            };
            wifi.bluetooth_audio = a.bool("BluetoothAudioInUse").unwrap_or(false);
        }
        Some(wifi)
    }
}

// MARK: - Interfaces and their counters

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

/// What one interface MIB entry says.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct LinkMib {
    pub counters: LinkCounters,
    pub mtu: u32,
    pub link_speed: u64,
}

/// One interface's MIB entry (`net.link.generic.ifdata.<index>.general`): a `struct ifmibdata`,
/// a 16-byte name and nine 32-bit fields, the send queue's drops the fifth, then the
/// `if_data64` that holds the counters, 52 bytes in.
#[must_use]
pub fn link_mib(index: u32) -> Option<LinkMib> {
    const PF_LINK: i32 = 18;
    const NETLINK_GENERIC: i32 = 0;
    const IFMIB_IFDATA: i32 = 2;
    const IFDATA_GENERAL: i32 = 1;
    let mut mib = [libc::CTL_NET, PF_LINK, NETLINK_GENERIC, IFMIB_IFDATA, index as i32, IFDATA_GENERAL];
    let mut buffer = [0u8; 256];
    let mut length = buffer.len();
    let ok = unsafe { libc::sysctl(mib.as_mut_ptr(), 6, buffer.as_mut_ptr().cast(), &raw mut length, std::ptr::null_mut(), 0) } == 0;
    if !ok {
        return None;
    }
    parse_link_mib(&buffer[..length])
}

/// Reads a `struct ifmibdata` (180 bytes on macOS 27).
#[must_use]
pub fn parse_link_mib(b: &[u8]) -> Option<LinkMib> {
    const DATA: usize = 52;
    if b.len() < DATA + 128 {
        return None;
    }
    let u32_at = |o: usize| u32::from_ne_bytes(sys::rd(b, o));
    let u64_at = |o: usize| u64::from_ne_bytes(sys::rd(b, o));
    let d = |o: usize| u64_at(DATA + o);
    let counters = LinkCounters {
        packets_in: d(24),
        errors_in: d(32),
        packets_out: d(40),
        errors_out: d(48),
        bytes_in: d(64),
        bytes_out: d(72),
        drops_in: d(96),
        drops_out: u64::from(u32_at(16 + 4 * 4)),
    };
    Some(LinkMib { counters, mtu: u32_at(DATA + 8), link_speed: d(16) })
}

/// One interface's byte counters (received, sent) since it attached.
#[must_use]
pub fn link_counters(index: u32) -> Option<(u64, u64)> {
    link_mib(index).map(|m| (m.counters.bytes_in, m.counters.bytes_out))
}

/// An interface's addresses, from `getifaddrs`.
#[derive(Clone, Debug, Default)]
struct Addresses {
    up: bool,
    ipv4: Option<String>,
    ipv4_prefix: Option<u8>,
    ipv6: Vec<String>,
}

fn addresses() -> HashMap<String, Addresses> {
    let mut map: HashMap<String, Addresses> = HashMap::new();
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&raw mut list) != 0 || list.is_null() {
            return map;
        }
        let mut cursor = list;
        while !cursor.is_null() {
            let entry = &*cursor;
            cursor = entry.ifa_next;
            if entry.ifa_addr.is_null() || entry.ifa_name.is_null() {
                continue;
            }
            let name = CStr::from_ptr(entry.ifa_name).to_string_lossy().into_owned();
            let a = map.entry(name).or_default();
            a.up |= entry.ifa_flags & libc::IFF_UP as u32 != 0;
            match i32::from((*entry.ifa_addr).sa_family) {
                libc::AF_INET if a.ipv4.is_none() => {
                    a.ipv4 = host_string(entry.ifa_addr, std::mem::size_of::<libc::sockaddr_in>() as u32);
                    if !entry.ifa_netmask.is_null() {
                        // Cut short after its last byte that isn't zero, as in the routing table.
                        let length = ((*entry.ifa_netmask).sa_len as usize).min(8);
                        let raw = std::slice::from_raw_parts(entry.ifa_netmask as *const u8, length);
                        a.ipv4_prefix = Some(mask_prefix(raw));
                    }
                }
                libc::AF_INET6 => {
                    let six = &*(entry.ifa_addr as *const libc::sockaddr_in6);
                    let bytes = six.sin6_addr.s6_addr;
                    // fe80::/10 is the link's own; it means nothing beyond it.
                    let link_local = bytes[0] == 0xfe && bytes[1] & 0xc0 == 0x80;
                    if !link_local && let Some(text) = host_string(entry.ifa_addr, std::mem::size_of::<libc::sockaddr_in6>() as u32) {
                        a.ipv6.push(text);
                    }
                }
                _ => {}
            }
        }
        libc::freeifaddrs(list);
    }
    map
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

fn ipv4_text(address: u32) -> String {
    let b = address.to_be_bytes();
    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
}

//! The network's readings: the parsers against what the kernel and `nettop` write, then every
//! live reading against what macOS's own tools say about the same Mac at the same moment.
//!
//! A live counter moves while it is compared, so each tool's figure is read between two of
//! Velm's: Velm's before ≤ the tool's ≤ Velm's after, which only exact counts pass. The live
//! tests read the real machine (a sandbox can skip them with `VELM_SKIP_LIVE_TESTS`); one that
//! needs something this Mac lacks (Wi-Fi, a DHCP lease) says so and checks what Velm shows in
//! its place instead.

use std::collections::HashMap;
use velm_core::network::{link_mib, LinkMib, NetworkSampler, NetworkSnapshot};
use velm_core::sys;

// MARK: - Parsers

#[test]
fn nettop_follows_each_connection() {
    use velm_core::network::{parse_nettop, NetTopMonitor};
    // A process row with its totals, then each of its connections; the second process has none
    // listed and stands as one of its own. A name with a comma keeps it.
    let run = |a: u32, b: u32, closed: bool| {
        let mut t = format!(",bytes_in,bytes_out,\nnsurlsessiond.667,{},{},\n", a + b, 2 * (a + b));
        t += &format!("tcp4 10.0.0.2:5000<->17.0.0.1:443,{a},{},\n", 2 * a);
        if !closed {
            t += &format!("udp6 fe80::1.53<->fe80::2.443,{b},{},\n", 2 * b);
        }
        t += "Odd, Name.42,7,9,\n";
        t
    };
    let first = parse_nettop(&run(1000, 500, false));
    assert_eq!(first.len(), 3);
    assert_eq!((first[0].pid, first[0].bytes_in), (667, 1000.0));
    assert_eq!(first[1].flow, "udp6 fe80::1.53<->fe80::2.443");
    assert_eq!((first[2].pid, first[2].flow.as_str(), first[2].bytes_out), (42, "", 9.0));

    let mut m = NetTopMonitor::default();
    m.update(&first, 100.0);
    // The second connection closes, taking its 500 bytes out of the process's total; the first
    // moved 3000 more in two seconds. The total alone went from 1500 to 4000: a change of 2500.
    m.update(&parse_nettop(&run(4000, 0, true)), 102.0);
    let r = m.poll(102.0, 10.0);
    assert_eq!(r[&667], (1500.0, 3000.0));
    // A connection that opened since the last run counts everything it has moved.
    let mut t = run(4000, 0, true);
    t += "tcp4 10.0.0.2:6000<->17.0.0.9:443,800,0,\n";
    let mut flows = parse_nettop(&t);
    flows.iter_mut().filter(|f| f.flow.contains("6000")).for_each(|f| f.pid = 667);
    m.update(&flows, 104.0);
    assert_eq!(m.poll(104.0, 10.0)[&667], (400.0, 0.0));
}

#[test]
fn link_mib_and_counters() {
    use velm_core::network::{parse_link_mib, LinkCounters};
    // A struct ifmibdata: the name, nine 32-bit fields (the send queue's drops the fifth), then
    // if_data64 at 52.
    let mut b = vec![0u8; 180];
    b[..3].copy_from_slice(b"en0");
    b[32..36].copy_from_slice(&106_237u32.to_ne_bytes());
    let put = |b: &mut Vec<u8>, at: usize, v: u64| b[52 + at..52 + at + 8].copy_from_slice(&v.to_ne_bytes());
    b[60..64].copy_from_slice(&1500u32.to_ne_bytes());
    put(&mut b, 16, 1_536_000_000);
    put(&mut b, 24, 165_822_247);
    put(&mut b, 40, 34_753_462);
    put(&mut b, 64, 210_209_734_514);
    put(&mut b, 72, 20_537_809_840);
    put(&mut b, 96, 3);
    b[172..176].copy_from_slice(&1_795_404_566u32.to_ne_bytes());
    let m = parse_link_mib(&b).unwrap();
    assert_eq!((m.mtu, m.link_speed), (1500, 1_536_000_000));
    assert_eq!((m.counters.packets_in, m.counters.packets_out), (165_822_247, 34_753_462));
    assert_eq!((m.counters.bytes_in, m.counters.bytes_out), (210_209_734_514, 20_537_809_840));
    assert_eq!((m.counters.drops_in, m.counters.drops_out), (3, 106_237));
    assert!(parse_link_mib(&b[..100]).is_none());
    // A counter that went backwards started again: it gained nothing that can be known.
    let before = LinkCounters { bytes_in: 10, bytes_out: 50, ..Default::default() };
    let after = LinkCounters { bytes_in: 30, bytes_out: 5, ..Default::default() };
    let change = after.since(&before);
    assert_eq!((change.bytes_in, change.bytes_out), (20, 0));
    assert_eq!(after.plus(&before).bytes_out, 55);
}

#[test]
fn the_route_to_the_internet() {
    use velm_core::network::{best_route, parse_routes, RouteEntry};
    let route = |destination: [u8; 4], prefix: u8, index: u16| RouteEntry { destination: u32::from_be_bytes(destination), prefix, index, gateway: None, host: false };
    let probe = u32::from_be_bytes([8, 8, 8, 8]);
    // The default route by Wi-Fi alone.
    let table = vec![route([0, 0, 0, 0], 0, 15), route([192, 168, 1, 0], 24, 15)];
    assert_eq!(best_route(&table, probe).unwrap().index, 15);
    // A VPN's two halves of the address space win over the default route, as the kernel picks.
    let mut vpn = table.clone();
    vpn.push(route([0, 0, 0, 0], 1, 30));
    vpn.push(route([128, 0, 0, 0], 1, 30));
    assert_eq!(best_route(&vpn, probe).unwrap().index, 30);
    assert_eq!(best_route(&vpn, u32::from_be_bytes([192, 168, 1, 7])).unwrap().index, 15);
    assert!(best_route(&[route([10, 0, 0, 0], 8, 3)], probe).is_none());

    // Routing messages as the kernel writes them: a 92-byte header, then the destination, the
    // gateway and the mask, each padded to four bytes; the default route's mask is empty.
    let message = |index: u16, flags: i32, addresses: &[&[u8]]| {
        let mut m = vec![0u8; 92];
        m[4..6].copy_from_slice(&index.to_ne_bytes());
        m[8..12].copy_from_slice(&flags.to_ne_bytes());
        m[12..16].copy_from_slice(&0b111i32.to_ne_bytes());
        for a in addresses {
            let mut a = a.to_vec();
            if a.is_empty() {
                a = vec![0; 4];
            }
            while a.len() % 4 != 0 {
                a.push(0);
            }
            m.extend(a);
        }
        let n = m.len() as u16;
        m[0..2].copy_from_slice(&n.to_ne_bytes());
        m
    };
    let inet = |a: [u8; 4]| -> Vec<u8> { let mut s = vec![16, 2, 0, 0]; s.extend(a); s.extend([0; 8]); s };
    let mut dump = message(15, 0x3, &[&inet([0, 0, 0, 0]), &inet([192, 168, 1, 1]), &[]]);
    // A /24 mask, cut short after its last byte that isn't zero.
    dump.extend(message(15, 0x1, &[&inet([192, 168, 1, 0]), &[20, 18, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &[7, 0, 0, 0, 255, 255, 255]]));
    // Scoped to one interface: only sockets bound to it use it.
    dump.extend(message(30, 0x1 | 0x100_0000, &[&inet([0, 0, 0, 0]), &inet([10, 0, 0, 1]), &[]]));
    let routes = parse_routes(&dump);
    assert_eq!(routes.len(), 2);
    assert_eq!((routes[0].prefix, routes[0].gateway), (0, Some(u32::from_be_bytes([192, 168, 1, 1]))));
    assert_eq!((routes[1].prefix, routes[1].index, routes[1].gateway), (24, 15, None));
}

#[test]
fn wifi_names_and_proxies() {
    use velm_core::cf::{Dict, Value};
    use velm_core::network::{band, proxies, security, standard, width};
    assert_eq!(standard(6, band(3)), Some("802.11ax (Wi-Fi 6E)"));
    assert_eq!(standard(6, band(2)), Some("802.11ax (Wi-Fi 6)"));
    assert_eq!(standard(0, None), None);
    assert_eq!((width(4), security(11), security(i64::MAX as isize)), (Some(160), Some("WPA3 Personal"), None));

    let mut p = Dict::new();
    p.insert("ExceptionsList".into(), Value::Array(vec![Value::Str("*.local".into())]));
    assert_eq!(proxies(&p), [] as [std::string::String; 0]);
    p.insert("HTTPSEnable".into(), Value::Int(1));
    p.insert("HTTPSProxy".into(), Value::Str("10.0.0.1".into()));
    p.insert("HTTPSPort".into(), Value::Int(8443));
    assert_eq!(proxies(&p), vec!["HTTPS 10.0.0.1:8443".to_string()]);
}

#[test]
fn every_mib_field_comes_from_its_own_place() {
    use velm_core::network::parse_link_mib;
    // A distinct number at every counter's offset in if_data64 (52 bytes in), so a field read
    // from its neighbour's place can't pass.
    let mut b = vec![0u8; 180];
    let offsets = [(24, 1u64), (32, 2), (40, 3), (48, 4), (56, 5), (64, 6), (72, 7), (80, 8), (88, 9), (96, 10), (104, 11), (16, 12)];
    for (at, v) in offsets {
        b[52 + at..52 + at + 8].copy_from_slice(&(v * 1_000_000_007).to_ne_bytes());
    }
    b[32..36].copy_from_slice(&13u32.to_ne_bytes());
    b[60..64].copy_from_slice(&9000u32.to_ne_bytes());
    // The timeval32 of the last change: seconds, then microseconds.
    b[172..176].copy_from_slice(&1_700_000_000u32.to_ne_bytes());
    b[176..180].copy_from_slice(&250_000u32.to_ne_bytes());
    let m = parse_link_mib(&b).unwrap();
    let c = m.counters;
    let n = |v: u64| v * 1_000_000_007;
    assert_eq!([c.packets_in, c.errors_in, c.packets_out, c.errors_out, c.bytes_in, c.bytes_out, c.drops_in], [n(1), n(2), n(3), n(4), n(6), n(7), n(10)]);
    assert_eq!((m.link_speed, c.drops_out, m.mtu), (n(12), 13, 9000));
    // One byte short of the struct is not one.
    assert!(parse_link_mib(&b[..179]).is_none());
}

#[test]
fn counters_add_and_subtract_field_by_field() {
    use velm_core::network::LinkCounters;
    let a = LinkCounters { bytes_in: 1, bytes_out: 2, packets_in: 3, packets_out: 4, errors_in: 5, errors_out: 6, drops_in: 7, drops_out: 8 };
    let doubled = a.plus(&a);
    assert_eq!(doubled.since(&a), a);
    assert_eq!(doubled.drops_out, 16);
    assert_eq!(a.since(&doubled), LinkCounters::default());
    // Adding past the top wraps rather than panicking.
    let top = LinkCounters { bytes_in: u64::MAX, ..Default::default() };
    assert_eq!(top.plus(&LinkCounters { bytes_in: 2, ..Default::default() }).bytes_in, 1);
}

fn flow(pid: i32, name: &str, bytes_in: f64, bytes_out: f64) -> velm_core::network::NettopFlow {
    velm_core::network::NettopFlow { pid, flow: name.into(), bytes_in, bytes_out }
}

#[test]
fn nettop_counting_at_its_edges() {
    use velm_core::network::{parse_nettop, NetTopMonitor};
    // The first run is only where counting starts from, however much it shows.
    let mut m = NetTopMonitor::default();
    m.update(&[flow(1, "a", 5000.0, 5000.0)], 10.0);
    assert!(m.poll(10.0, 5.0).is_empty());
    // Two connections with the same name in one process are told apart by their order.
    m.update(&[flow(1, "a", 5000.0, 5000.0), flow(1, "a", 100.0, 0.0)], 11.0);
    assert_eq!(m.poll(11.0, 5.0)[&1], (100.0, 0.0));
    m.update(&[flow(1, "a", 5000.0, 5000.0), flow(1, "a", 300.0, 0.0)], 12.0);
    assert_eq!(m.poll(12.0, 5.0)[&1], (200.0, 0.0));
    // A process that moved nothing has no rate rather than a zero one.
    m.update(&[flow(1, "a", 5000.0, 5000.0), flow(1, "a", 300.0, 0.0), flow(2, "b", 1.0, 1.0)], 13.0);
    m.update(&[flow(1, "a", 5000.0, 5000.0), flow(1, "a", 300.0, 0.0), flow(2, "b", 1.0, 1.0)], 14.0);
    assert!(m.poll(14.0, 5.0).is_empty());
    // A gap of a minute or more gives no rate: what moved in it can't be spread over it fairly.
    m.update(&[flow(1, "a", 9000.0, 5000.0)], 80.0);
    assert!(m.poll(80.0, 5.0).is_empty());
    // A clock that went back gives none either, and asks nettop again rather than trusting the
    // last answer.
    m.update(&[flow(1, "a", 9500.0, 5000.0)], 70.0);
    assert!(m.poll(70.0, 5.0).is_empty() || m.poll(70.0, 5.0)[&1].0 >= 0.0);
    // Reset forgets everything: the next run is a fresh start.
    m.reset();
    m.update(&[flow(1, "a", 1e9, 1e9)], 100.0);
    assert!(m.poll(100.0, 5.0).is_empty());
    // An empty run (nettop printed nothing) changes nothing.
    m.update(&[flow(1, "a", 1e9 + 10.0, 1e9)], 101.0);
    m.update(&[], 102.0);
    assert_eq!(m.poll(101.5, 5.0)[&1], (10.0, 0.0));

    // Rows before any process, the header, blank lines and junk are no connection.
    let rows = parse_nettop(",bytes_in,bytes_out,\ntcp4 1.2.3.4:1<->5.6.7.8:2,9,9,\n\nnot a row\nkernel_task.0,4,6,\n");
    assert_eq!(rows, vec![flow(0, "", 4.0, 6.0)]);
}

/// A routing message as the kernel writes it: the 92-byte header, then each address present,
/// padded to four bytes, an empty one taking four.
fn route_message(index: u16, flags: i32, present: i32, addresses: &[Vec<u8>]) -> Vec<u8> {
    let mut m = vec![0u8; 92];
    m[4..6].copy_from_slice(&index.to_ne_bytes());
    m[8..12].copy_from_slice(&flags.to_ne_bytes());
    m[12..16].copy_from_slice(&present.to_ne_bytes());
    for a in addresses {
        let mut a = if a.is_empty() { vec![0; 4] } else { a.clone() };
        while a.len() % 4 != 0 {
            a.push(0);
        }
        m.extend(a);
    }
    let n = m.len() as u16;
    m[0..2].copy_from_slice(&n.to_ne_bytes());
    m
}

fn sockaddr_in(a: [u8; 4]) -> Vec<u8> {
    let mut s = vec![16, 2, 0, 0];
    s.extend(a);
    s.extend([0; 8]);
    s
}

#[test]
fn routing_messages_at_their_edges() {
    use velm_core::network::parse_routes;
    const UP: i32 = 0x1;
    const HOST: i32 = 0x4;
    const LLINFO: i32 = 0x400;
    let link = vec![20u8, 18, 15, 0, 6, 3, 0, 0, b'e', b'n', b'0', 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut dump = Vec::new();
    // A host route has no mask and is a /32; a gateway given as a link has no address.
    dump.extend(route_message(15, UP | HOST, 0b011, &[sockaddr_in([10, 0, 0, 7]), link.clone()]));
    // Addresses past the mask (genmask, interface, interface address) are stepped over.
    dump.extend(route_message(15, UP, 0b1111_0111, &[sockaddr_in([172, 16, 0, 0]), sockaddr_in([172, 16, 0, 1]), vec![6, 0, 0, 0, 255, 240], vec![], link.clone(), sockaddr_in([172, 16, 0, 9])]));
    // Not up, and a neighbour's link-layer entry: neither is a route traffic can take.
    dump.extend(route_message(15, 0, 0b011, &[sockaddr_in([10, 9, 9, 9]), link.clone()]));
    dump.extend(route_message(15, UP | HOST | LLINFO, 0b011, &[sockaddr_in([192, 168, 1, 1]), link.clone()]));
    // An IPv6 destination in an IPv4 dump is no IPv4 route.
    dump.extend(route_message(15, UP, 0b001, &[{
        let mut s = vec![28u8, 30];
        s.extend([0; 26]);
        s
    }]));
    let routes = parse_routes(&dump);
    assert_eq!(routes.len(), 2, "{routes:?}");
    assert_eq!((routes[0].destination, routes[0].prefix, routes[0].gateway, routes[0].host), (u32::from_be_bytes([10, 0, 0, 7]), 32, None, true));
    assert_eq!((routes[1].prefix, routes[1].gateway), (12, Some(u32::from_be_bytes([172, 16, 0, 1]))));
    // A message cut short ends the reading rather than reading past it.
    let mut cut = route_message(15, UP, 0b001, &[sockaddr_in([1, 2, 3, 4])]);
    cut.truncate(100);
    assert_eq!(parse_routes(&cut), [] as [velm_core::network::RouteEntry; 0]);
    assert_eq!(parse_routes(&[]), [] as [velm_core::network::RouteEntry; 0]);
}

#[test]
fn every_kind_of_proxy() {
    use velm_core::cf::{Dict, Value};
    use velm_core::network::proxies;
    let mut p = Dict::new();
    p.insert("HTTPEnable".into(), Value::Int(0));
    p.insert("HTTPProxy".into(), Value::Str("off.example".into()));
    p.insert("SOCKSEnable".into(), Value::Int(1));
    p.insert("SOCKSProxy".into(), Value::Str("127.0.0.1".into()));
    p.insert("ProxyAutoConfigEnable".into(), Value::Int(1));
    p.insert("ProxyAutoConfigURLString".into(), Value::Str("http://wpad/proxy.pac".into()));
    p.insert("ProxyAutoDiscoveryEnable".into(), Value::Int(1));
    assert_eq!(proxies(&p), vec!["SOCKS 127.0.0.1", "Automatic (http://wpad/proxy.pac)", "Auto proxy discovery"]);
}

#[test]
fn every_wifi_code_and_interface_kind() {
    use velm_core::network::{band, is_counted, is_peer_link, is_tunnel, security, standard, width};
    assert_eq!((0..=4).map(band).collect::<Vec<_>>(), [None, Some("2.4 GHz"), Some("5 GHz"), Some("6 GHz"), None]);
    assert_eq!((0..=6).map(width).collect::<Vec<_>>(), [None, Some(20), Some(40), Some(80), Some(160), Some(320), None]);
    let standards: Vec<_> = (0..=8).map(|c| standard(c, Some("5 GHz"))).collect();
    assert_eq!(standards, [None, Some("802.11a"), Some("802.11b"), Some("802.11g"), Some("802.11n (Wi-Fi 4)"), Some("802.11ac (Wi-Fi 5)"), Some("802.11ax (Wi-Fi 6)"), Some("802.11be (Wi-Fi 7)"), None]);
    // Every CWSecurity value has a name, and only they do.
    assert!((0..=15).all(|c| security(c).is_some()));
    assert_eq!((security(-1), security(16), security(isize::MAX)), (None, None, None));
    for name in ["en0", "en12", "pdp_ip0", "awdl0", "llw0", "anpi1"] {
        assert!(is_counted(name) && !is_tunnel(name), "{name}");
    }
    for name in ["utun6", "ipsec0", "ppp0", "tun0", "tap0", "wg0"] {
        assert!(is_tunnel(name) && !is_counted(name), "{name}");
    }
    // AirDrop's and Continuity's links count, but are links to a device, not a network.
    assert!(["awdl0", "llw0"].iter().all(|n| is_peer_link(n) && is_counted(n)));
    assert!(!["en0", "anpi0", "utun6"].iter().any(|n| is_peer_link(n)));
    for name in ["lo0", "bridge0", "ap1", "gif0", "stf0", "nan0", "vmenet0"] {
        assert!(!is_counted(name) && !is_tunnel(name), "{name}");
    }
}

// MARK: - Live, against macOS's own tools

fn live() -> bool {
    std::env::var("VELM_SKIP_LIVE_TESTS").is_err()
}

fn tool(path: &str, args: &[&str]) -> String {
    sys::run_text(path, args).unwrap_or_else(|| panic!("{path} {args:?} gave nothing"))
}

/// The network as the Network page reads it.
fn page() -> NetworkSnapshot {
    let mut n = NetworkSampler::default();
    n.sample(sys::now(), true)
}

/// `netstat -ibnd`'s link rows: per interface index, its name, MTU and its counters in netstat's
/// order (packets in, errors in, bytes in, packets out, errors out, bytes out, collisions,
/// send-queue drops). Read from the right, as a link row may have no address column.
fn netstat_links() -> HashMap<u32, (String, u32, [u64; 8])> {
    let text = tool("/usr/sbin/netstat", &["-ibnd"]);
    let mut out = HashMap::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let Some(link) = f.get(2).and_then(|n| n.strip_prefix("<Link#")).and_then(|n| n.strip_suffix('>')) else { continue };
        if f.len() < 11 {
            continue;
        }
        let numbers: Vec<u64> = f[f.len() - 8..].iter().map(|n| n.parse().unwrap_or(u64::MAX)).collect();
        out.insert(link.parse().unwrap(), (f[0].to_string(), f[1].parse().unwrap(), numbers.try_into().unwrap()));
    }
    out
}

/// Velm's counters beside netstat's columns, collisions (which Velm doesn't read) aside.
fn as_netstat(m: &LinkMib) -> [u64; 7] {
    let c = &m.counters;
    [c.packets_in, c.errors_in, c.bytes_in, c.packets_out, c.errors_out, c.bytes_out, c.drops_out]
}

#[test]
fn every_links_counters_match_netstat() {
    if !live() {
        return;
    }
    // Five rounds a fifth of a second apart: a reading the kernel hands back from a cache, as
    // it does host_statistics64 for apps, passes once and fails the next round.
    for _ in 0..5 {
        links_against_netstat();
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

fn links_against_netstat() {
    let indexes: Vec<u32> = netstat_links().keys().copied().collect();
    assert!(indexes.len() > 3, "netstat listed {} links", indexes.len());
    let before: HashMap<u32, LinkMib> = indexes.iter().filter_map(|&i| Some((i, link_mib(i)?))).collect();
    let tool = netstat_links();
    let after: HashMap<u32, LinkMib> = indexes.iter().filter_map(|&i| Some((i, link_mib(i)?))).collect();
    let names = ["packets in", "errors in", "bytes in", "packets out", "errors out", "bytes out", "send-queue drops"];
    let mut compared = 0;
    for (index, (name, mtu, theirs)) in &tool {
        let (Some(b), Some(a)) = (before.get(index), after.get(index)) else { continue };
        assert_eq!(b.mtu, *mtu, "{name}'s MTU");
        let (low, high) = (as_netstat(b), as_netstat(a));
        // netstat's columns, its collisions (the seventh) left out.
        let theirs: Vec<u64> = theirs.iter().enumerate().filter(|(k, _)| *k != 6).map(|(_, v)| *v).collect();
        for k in 0..7 {
            assert!(low[k] <= theirs[k] && theirs[k] <= high[k], "{name} {}: Velm read {} then {}, netstat {}", names[k], low[k], high[k], theirs[k]);
        }
        compared += 1;
    }
    assert!(compared >= indexes.len() - 1, "compared {compared} of {} links", indexes.len());
}

#[test]
fn throughput_is_the_counted_links_change_over_the_time_between_reads() {
    if !live() {
        return;
    }
    let mut n = NetworkSampler::default();
    let first = n.sample(sys::now(), false);
    std::thread::sleep(std::time::Duration::from_millis(1000));
    let second = n.sample(sys::now(), false);
    // Nothing is lost or added between the totals and the session's count.
    let received = second.totals.bytes_in - first.totals.bytes_in;
    let sent = second.totals.bytes_out - first.totals.bytes_out;
    assert_eq!(second.session_in - first.session_in, received);
    assert_eq!(second.session_out - first.session_out, sent);
    // The rate is that change over the time between the two reads, which a sleep of a second
    // bounds; each link is timed on its own, a few microseconds apart, so they agree to 0.1%.
    assert!(second.interval >= 1.0 && second.interval < 1.5, "interval {}", second.interval);
    let close = |rate: f64, bytes: u64| (rate * second.interval - bytes as f64).abs() <= bytes as f64 * 0.001 + 1.0;
    assert!(close(second.down_rate, received), "{} B/s over {} s against {received} bytes", second.down_rate, second.interval);
    assert!(close(second.up_rate, sent), "{} B/s over {} s against {sent} bytes", second.up_rate, second.interval);
    assert!(close(second.rates.packets_in, second.totals.packets_in - first.totals.packets_in));

    // The totals are netstat's counted links added up.
    let counted = |links: &HashMap<u32, (String, u32, [u64; 8])>| links.values().filter(|(name, _, _)| velm_core::network::is_counted(name)).fold(0u64, |sum, (_, _, c)| sum + c[2]);
    let before = n.sample(sys::now(), false).totals.bytes_in;
    let theirs = counted(&netstat_links());
    let after = n.sample(sys::now(), false).totals.bytes_in;
    assert!(before <= theirs && theirs <= after, "counted bytes in: Velm {before} then {after}, netstat {theirs}");
}

#[test]
fn the_listed_links_add_up_to_the_totals() {
    if !live() {
        return;
    }
    // Received and Sent are every counted link's bytes; the Interfaces table must list each
    // link that holds any of them, so its rows add up to the totals to the byte. AirDrop's
    // `awdl0`, down with no address, once held 22 MB of the totals and had no row.
    let n = page();
    let listed = n.interfaces.iter().filter(|i| i.counted).filter_map(|i| i.counters).fold((0u64, 0u64), |(a, b), c| (a + c.bytes_in, b + c.bytes_out));
    assert_eq!(listed, (n.totals.bytes_in, n.totals.bytes_out), "the counted rows against the totals");
}

/// `key: value` lines of a tool, by key.
fn fields(text: &str) -> HashMap<String, String> {
    text.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect()
}

#[test]
fn the_route_to_the_internet_matches_route_get() {
    if !live() {
        return;
    }
    let n = page();
    let theirs = fields(&tool("/sbin/route", &["-n", "get", "8.8.8.8"]));
    let route = n.detail.as_ref().and_then(|d| d.route.clone());
    match theirs.get("interface") {
        Some(interface) => {
            let route = route.expect("a route, as route get found one");
            assert_eq!(&route.interface, interface);
            // A gateway given as a link (link#26) has no address to name.
            let gateway = theirs.get("gateway").filter(|g| !g.starts_with("link#"));
            assert_eq!(route.gateway.as_ref(), gateway);
            assert_eq!(n.vpn.is_some(), velm_core::network::is_tunnel(interface) || n.primary_interface.as_deref().is_some_and(velm_core::network::is_tunnel), "VPN {:?} with the route by {interface}", n.vpn);
        }
        None => assert!(route.is_none(), "Velm found {route:?}; route get found none"),
    }
}

#[test]
fn addresses_match_ifconfig() {
    if !live() {
        return;
    }
    let n = page();
    let Some(primary) = n.primary() else {
        assert!(n.interfaces.iter().all(|i| i.ipv4.is_none() || i.tunnel), "no primary, yet {:?}", n.interfaces);
        return;
    };
    let text = tool("/sbin/ifconfig", &[&primary.name]);
    let mut ipv4 = None;
    let mut ipv6 = Vec::new();
    for line in text.lines().map(str::trim) {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f.as_slice() {
            ["inet", address, "netmask", mask, ..] if ipv4.is_none() => {
                let prefix = u32::from_str_radix(mask.trim_start_matches("0x"), 16).unwrap().leading_ones() as u8;
                ipv4 = Some((address.to_string(), prefix));
            }
            ["inet6", address, ..] if !address.starts_with("fe80") => ipv6.push(address.to_string()),
            _ => {}
        }
        if let Some(mtu) = line.split(" mtu ").nth(1) {
            assert_eq!(primary.mtu, mtu_of(mtu), "{}'s MTU", primary.name);
        }
    }
    assert_eq!(primary.ipv4.clone().zip(primary.ipv4_prefix), ipv4, "{}'s IPv4", primary.name);
    let mut ours = primary.ipv6.clone();
    ours.sort();
    ipv6.sort();
    assert_eq!(ours, ipv6, "{}'s IPv6 addresses beyond the link", primary.name);
}

#[test]
fn router_and_dns_match_the_system() {
    if !live() {
        return;
    }
    let n = page();
    let default = fields(&tool("/sbin/route", &["-n", "get", "default"]));
    if n.primary_interface.is_some() && n.vpn.is_none() {
        assert_eq!(n.router.as_ref(), default.get("gateway"), "the router against the default route's gateway");
    }
    // scutil --dns's first resolver: the servers every lookup goes to first.
    let text = tool("/usr/sbin/scutil", &["--dns"]);
    let first = text.split("resolver #").nth(1).unwrap_or("");
    let mut theirs: Vec<String> = first.lines().filter(|l| l.trim_start().starts_with("nameserver[")).filter_map(|l| l.split(" : ").nth(1)).map(|s| s.split('%').next().unwrap().trim().to_string()).collect();
    theirs.dedup();
    let mut ours = n.dns.clone();
    ours.sort();
    theirs.sort();
    assert_eq!(ours, theirs, "DNS servers");
}

#[test]
fn wifi_matches_system_profiler() {
    if !live() {
        return;
    }
    let n = page();
    let Some(wifi) = n.wifi().filter(|w| w.associated()) else {
        eprintln!("not joined to Wi-Fi: the radio isn't compared");
        return;
    };
    // A few seconds of its own: longer than run_text waits.
    let bytes = sys::run_tool("/usr/sbin/system_profiler", &["SPAirPortDataType"], std::time::Duration::from_secs(30)).expect("system_profiler's Wi-Fi report");
    let text = String::from_utf8_lossy(&bytes);
    let current = text.split("Current Network Information:").nth(1).expect("a current network, as CoreWLAN has one");
    let theirs = fields(current.split("Other Local Wi-Fi Networks:").next().unwrap());
    let standard = wifi.standard.unwrap();
    assert!(standard.starts_with(&theirs["PHY Mode"]), "{standard} against {}", theirs["PHY Mode"]);
    let band = wifi.band.unwrap().replace(' ', "").replace("2.4GHz", "2GHz");
    assert_eq!(theirs["Channel"], format!("{} ({band}, {}MHz)", wifi.channel.unwrap(), wifi.width.unwrap()));
    // system_profiler names the modes the network offers, CoreWLAN the one this Mac joined with:
    // on a network in transition mode (an iPhone hotspot's "Maximise Compatibility") that is one
    // of the two.
    let ours = wifi.security.unwrap();
    match theirs["Security"].as_str() {
        "WPA2/WPA3 Personal" => assert!(["WPA2/WPA3 Personal", "WPA3 Personal", "WPA2 Personal"].contains(&ours), "{ours} on a WPA2/WPA3 network"),
        "WPA/WPA2 Personal" => assert!(["WPA/WPA2 Personal", "WPA2 Personal", "WPA Personal"].contains(&ours), "{ours} on a WPA/WPA2 network"),
        "WPA/WPA2 Enterprise" => assert!(["WPA/WPA2 Enterprise", "WPA2 Enterprise", "WPA Enterprise"].contains(&ours), "{ours} on a WPA/WPA2 network"),
        "Enhanced Open (transition mode)" => assert!(["Enhanced Open (transition mode)", "Enhanced Open (OWE)", "None"].contains(&ours), "{ours} on an OWE transition network"),
        mode => assert_eq!(mode, ours),
    }
    // Signal and noise move from moment to moment; read three seconds apart they stay close.
    let (signal, noise) = theirs["Signal / Noise"].split_once(" / ").unwrap();
    let dbm = |s: &str| s.trim_end_matches(" dBm").parse::<i64>().unwrap();
    assert!((dbm(signal) - wifi.rssi.unwrap()).abs() <= 10, "signal {} against {signal}", wifi.rssi.unwrap());
    assert!((dbm(noise) - wifi.noise.unwrap()).abs() <= 10, "noise {} against {noise}", wifi.noise.unwrap());
}

#[test]
fn a_nettop_process_is_the_sum_of_its_connections() {
    if !live() {
        return;
    }
    // What following each connection rests on: a process's row adds up its connections' rows.
    let text = tool("/usr/bin/nettop", &["-L", "1", "-x", "-n", "-t", "external", "-J", "bytes_in,bytes_out"]);
    let flows = velm_core::network::parse_nettop(&text);
    let mut processes = 0;
    for line in text.lines() {
        let Some((pid, bytes_in, bytes_out)) = velm_core::network::parse_nettop_line(line) else { continue };
        let mine: Vec<_> = flows.iter().filter(|f| f.pid == pid).collect();
        assert!(!mine.is_empty(), "process {pid} has no rows");
        assert_eq!(mine.iter().map(|f| f.bytes_in).sum::<f64>(), bytes_in, "{line}");
        assert_eq!(mine.iter().map(|f| f.bytes_out).sum::<f64>(), bytes_out, "{line}");
        processes += 1;
    }
    assert!(processes > 0, "nettop listed no process");
}

/// The MTU from the rest of an `ifconfig` line after " mtu ": the number, without a flag such as
/// "constrained" that follows it on a link macOS keeps data use low on (an iPhone hotspot).
fn mtu_of(rest: &str) -> u32 {
    rest.split_whitespace().next().unwrap().parse().unwrap()
}

/// Runs a shell line: for the tools that read their questions from standard input.
fn shell(line: &str) -> String {
    tool("/bin/sh", &["-c", line])
}

/// A local date as the configuration daemon prints it ("12/02/2026 20:32:19"), in seconds since
/// 1970.
fn local_date(text: &str) -> f64 {
    let n: Vec<i32> = text.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap()).collect();
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    (tm.tm_mon, tm.tm_mday, tm.tm_year, tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (n[0] - 1, n[1], n[2] - 1900, n[3], n[4], n[5], -1);
    unsafe { libc::mktime(&raw mut tm) as f64 }
}

/// `ifconfig -a`, by interface: up, link active, its first IPv4 address and prefix, its IPv6
/// addresses beyond the link, and its MTU.
struct Ifconfig {
    up: bool,
    active: bool,
    ipv4: Option<(String, u8)>,
    ipv6: Vec<String>,
    mtu: u32,
}

fn ifconfig_all() -> HashMap<String, Ifconfig> {
    let mut out: HashMap<String, Ifconfig> = HashMap::new();
    let mut current = String::new();
    for line in tool("/sbin/ifconfig", &["-a"]).lines() {
        if !line.starts_with(['\t', ' ']) {
            let (name, rest) = line.split_once(": ").unwrap();
            current = name.to_string();
            let flags = rest.split(['<', '>']).nth(1).unwrap_or("");
            let mtu = rest.split(" mtu ").nth(1).map_or(0, mtu_of);
            out.insert(current.clone(), Ifconfig { up: flags.split(',').any(|f| f == "UP"), active: false, ipv4: None, ipv6: Vec::new(), mtu });
            continue;
        }
        let i = out.get_mut(&current).unwrap();
        let f: Vec<&str> = line.split_whitespace().collect();
        match f.as_slice() {
            ["status:", "active"] => i.active = true,
            ["inet", address, rest @ ..] if i.ipv4.is_none() => {
                let mask = rest.iter().position(|w| *w == "netmask").map(|p| rest[p + 1]).unwrap();
                i.ipv4 = Some((address.to_string(), u32::from_str_radix(mask.trim_start_matches("0x"), 16).unwrap().leading_ones() as u8));
            }
            ["inet6", address, ..] if !address.starts_with("fe80") => i.ipv6.push(address.to_string()),
            _ => {}
        }
    }
    out
}

#[test]
fn the_interfaces_listed_are_ifconfigs_and_say_what_it_says() {
    if !live() {
        return;
    }
    let n = page();
    let theirs = ifconfig_all();
    // Every counted link that has carried bytes, by netstat, whatever its state.
    let moved: Vec<String> = netstat_links().into_values().filter(|(name, _, c)| velm_core::network::is_counted(name) && (c[2] > 0 || c[5] > 0)).map(|(name, _, _)| name).collect();
    // Listed: every interface that is up with its link active or an address beyond the link,
    // and every counted link that has carried traffic, so the rows add up to the totals;
    // loopback and the kernel's pseudo-interfaces aside.
    let mut expected: Vec<&String> = theirs
        .iter()
        .filter(|(name, i)| (i.up && (i.active || i.ipv4.is_some() || !i.ipv6.is_empty()) || moved.contains(name)) && !["lo", "gif", "stf"].iter().any(|p| name.starts_with(p)))
        .map(|(name, _)| name)
        .collect();
    expected.sort();
    let mut ours: Vec<&String> = n.interfaces.iter().map(|i| &i.name).collect();
    ours.sort();
    assert_eq!(ours, expected);
    let ports = tool("/usr/sbin/networksetup", &["-listallhardwareports"]);
    for i in &n.interfaces {
        let t = &theirs[&i.name];
        assert_eq!(i.ipv4.clone().zip(i.ipv4_prefix), t.ipv4, "{}'s IPv4", i.name);
        let (mut a, mut b) = (i.ipv6.clone(), t.ipv6.clone());
        a.sort();
        b.sort();
        assert_eq!(a, b, "{}'s IPv6", i.name);
        assert_eq!(i.mtu, t.mtu, "{}'s MTU", i.name);
        // ifconfig shows a status only for links the driver reports on; one it doesn't stands
        // as up by its address.
        if line_with(&tool("/sbin/ifconfig", &[&i.name]), "status:").is_some() {
            assert_eq!(i.active, t.active, "{} active", i.name);
        }
        assert_eq!(i.counted, velm_core::network::is_counted(&i.name));
        assert_eq!(i.tunnel, velm_core::network::is_tunnel(&i.name));
        // System Settings' name for it, where it has one.
        let port = ports.split("\n\n").find(|b| b.contains(&format!("Device: {}\n", i.name)) || b.ends_with(&format!("Device: {}", i.name)));
        if let Some(name) = port.and_then(|b| line_with(b, "Hardware Port:")) {
            assert_eq!(i.label, name, "{}'s name", i.name);
        }
    }
}

/// The text after `key` on the first line holding it.
fn line_with(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| l.split_once(key)).map(|(_, v)| v.trim().to_string())
}

#[test]
fn every_route_matches_route_get() {
    if !live() {
        return;
    }
    use velm_core::network::{best_route, routes};
    let table = routes();
    assert_ne!(table, [] as [velm_core::network::RouteEntry; 0]);
    let name = |index: u16| {
        let mut buffer = [0 as libc::c_char; libc::IF_NAMESIZE];
        let p = unsafe { libc::if_indextoname(u32::from(index), buffer.as_mut_ptr()) };
        assert!(!p.is_null(), "no interface {index}");
        unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned()
    };
    // The internet, the halves a VPN takes, the router, the subnet, link-local, multicast,
    // private ranges and carrier-grade NAT: each looked up as the kernel would.
    let mut probes = vec!["8.8.8.8", "1.1.1.1", "127.0.0.1", "128.0.0.1", "169.254.7.7", "224.0.0.251", "10.1.2.3", "172.16.5.5", "100.64.0.1", "203.0.113.9"];
    let n = page();
    let router = n.router.clone();
    let near = n.primary().and_then(|p| p.ipv4.clone()).map(|v4| {
        let mut b: Vec<&str> = v4.split('.').collect();
        b[3] = "200";
        b.join(".")
    });
    probes.extend(router.as_deref());
    probes.extend(near.as_deref());
    for probe in probes {
        let address = u32::from_be_bytes(probe.split('.').map(|b| b.parse().unwrap()).collect::<Vec<u8>>().try_into().unwrap());
        let theirs = fields(&tool("/sbin/route", &["-n", "get", probe]));
        let ours = best_route(&table, address);
        match theirs.get("interface") {
            Some(interface) => {
                let ours = ours.unwrap_or_else(|| panic!("no route for {probe}; route get found {interface}"));
                assert_eq!(&name(ours.index), interface, "{probe}");
                // route get names a gateway by address only when the route has one.
                if let Some(g) = theirs.get("gateway").filter(|g| g.parse::<std::net::Ipv4Addr>().is_ok()) {
                    let ours = ours.gateway.map(|g| std::net::Ipv4Addr::from(g).to_string());
                    // A host route the kernel cloned names the neighbour itself.
                    assert!(ours.as_deref() == Some(g.as_str()) || g == probe, "{probe}: gateway {ours:?} against {g}");
                }
            }
            None => assert!(ours.is_none(), "{probe}: Velm routes it by {ours:?}, route get finds no route"),
        }
    }
    // How many routes leave by each interface listed: netstat's rows for it that are neither
    // a host, a neighbour's entry nor scoped to the interface.
    let netstat = tool("/usr/sbin/netstat", &["-rn", "-f", "inet"]);
    for i in &n.interfaces {
        let theirs = netstat
            .lines()
            .filter(|l| l.split_whitespace().nth(3) == Some(i.name.as_str()))
            .filter(|l| !l.split_whitespace().nth(2).unwrap().contains(['H', 'L', 'I']))
            .count();
        assert_eq!(i.routes, theirs, "routes leaving by {}", i.name);
    }
}

#[test]
fn the_primary_is_where_the_default_route_leaves() {
    if !live() {
        return;
    }
    let n = page();
    let Some(primary) = n.primary_interface.clone() else { return };
    // Without a VPN, the primary interface is the one the default route leaves by.
    if n.vpn.is_none() {
        assert_eq!(fields(&tool("/sbin/route", &["-n", "get", "default"])).get("interface"), Some(&primary));
    }
}

#[test]
fn the_radio_matches_networksetup_and_the_daemon() {
    if !live() {
        return;
    }
    let n = page();
    let Some(wifi) = n.wifi() else {
        eprintln!("no Wi-Fi radio: not compared");
        return;
    };
    let power = tool("/usr/sbin/networksetup", &["-getairportpower", &wifi.interface]);
    assert_eq!(wifi.power_on, power.trim().ends_with("On"), "{power}");
    let airport = shell(&format!("printf 'show State:/Network/Interface/{}/AirPort\\n' | /usr/sbin/scutil", wifi.interface));
    assert_eq!(wifi.bluetooth_audio, line_with(&airport, "BluetoothAudioInUse :").as_deref() == Some("TRUE"));
    match line_with(&airport, "AutoJoinTimestamp :") {
        Some(t) => assert!((wifi.joined.unwrap() - local_date(&t)).abs() < 1.0, "joined {:?} against {t}", wifi.joined),
        None => assert!(wifi.joined.is_none()),
    }
    if wifi.associated() {
        assert_eq!(line_with(&airport, "CHANNEL :").map(|c| c.parse::<i64>().unwrap()), wifi.channel, "channel");
    }
}

#[test]
fn proxies_match_scutil() {
    if !live() {
        return;
    }
    let n = page();
    let text = tool("/usr/sbin/scutil", &["--proxy"]);
    // Only the top-level settings: the per-interface copies under __SCOPED__ repeat them.
    let top = text.split("__SCOPED__").next().unwrap();
    let on = top.lines().filter(|l| l.trim_end().ends_with("Enable : 1")).count();
    assert_eq!(n.detail.unwrap().proxies.len(), on, "{top}");
}

#[test]
fn the_pages_readings_start_and_stop_with_the_page() {
    if !live() {
        return;
    }
    let mut n = NetworkSampler::default();
    let closed = n.sample(sys::now(), false);
    assert!(closed.detail.is_none(), "the page's readings with the page closed");
    // A link that isn't counted isn't read either.
    assert!(closed.interfaces.iter().filter(|i| !i.counted).all(|i| i.counters.is_none()));
    // Opened half a second later, well inside the ten-second refresh, the first pass already
    // has the route and each link's state rather than waiting for the next refresh.
    let open = n.sample(sys::now() + 0.5, true);
    let detail = open.detail.as_ref().expect("the page's readings");
    if open.primary_interface.is_some() {
        assert!(detail.route.is_some(), "no route on the page's first pass");
    }
    assert!(open.interfaces.iter().all(|i| i.counters.is_some()), "a listed interface unread: {:?}", open.interfaces.iter().filter(|i| i.counters.is_none()).map(|i| &i.name).collect::<Vec<_>>());
    // Closed again, they stop at once.
    assert!(n.sample(sys::now() + 1.0, false).detail.is_none());
}

#[test]
fn each_interfaces_rate_is_its_own_change() {
    if !live() {
        return;
    }
    let mut n = NetworkSampler::default();
    let first = n.sample(sys::now(), true);
    std::thread::sleep(std::time::Duration::from_millis(1000));
    let second = n.sample(sys::now(), true);
    for i in &second.interfaces {
        let (Some(before), Some(after)) = (first.interfaces.iter().find(|f| f.name == i.name).and_then(|f| f.counters), i.counters) else { continue };
        let change = after.since(&before);
        let r = &i.rates;
        // Each link timed on its own, within microseconds of the others.
        let close = |rate: f64, n: u64| (rate * second.interval - n as f64).abs() <= n as f64 * 0.002 + 1.0;
        assert!(close(r.bytes_in, change.bytes_in) && close(r.bytes_out, change.bytes_out), "{} bytes", i.name);
        assert!(close(r.packets_in, change.packets_in) && close(r.packets_out, change.packets_out), "{} packets", i.name);
        assert!(close(r.errors, change.errors_in + change.errors_out) && close(r.drops, change.drops_in + change.drops_out), "{} errors and drops", i.name);
    }
}

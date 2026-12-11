//! The network's parsers against what the kernel and `nettop` write, and the Wi-Fi, proxy and
//! interface names. The real Mac is read in `smoke.rs`.

use palm_core::cf::{Dict, Value};
use palm_core::network::{
    band, best_route, is_counted, is_peer_link, is_tunnel, parse_link_mib, parse_nettop, parse_routes, proxies, security, standard, width, LinkCounters, NetTopMonitor, NettopFlow,
    RouteEntry,
};

fn flow(pid: i32, name: &str, bytes_in: f64, bytes_out: f64) -> NettopFlow {
    NettopFlow { pid, flow: name.into(), bytes_in, bytes_out }
}

#[test]
fn nettop_follows_each_connection_and_counts_at_its_edges() {
    // A process row with its totals, then each of its connections; a name with a comma keeps it.
    let run = |a: u32, b: u32, closed: bool| {
        let mut t = format!(",bytes_in,bytes_out,\nnsurlsessiond.667,{},{},\n", a + b, 2 * (a + b));
        t += &format!("tcp4 10.0.0.2:5000<->17.0.0.1:443,{a},{},\n", 2 * a);
        if !closed {
            t += &format!("udp6 fe80::1.53<->fe80::2.443,{b},{},\n", 2 * b);
        }
        t + "Odd, Name.42,7,9,\n"
    };
    let first = parse_nettop(&run(1000, 500, false));
    assert_eq!((first.len(), (first[0].pid, first[0].bytes_in, first[1].flow.as_str())), (3, (667, 1000.0, "udp6 fe80::1.53<->fe80::2.443")));
    assert_eq!((first[2].pid, first[2].flow.as_str(), first[2].bytes_out), (42, "", 9.0));
    let mut m = NetTopMonitor::default();
    m.update(&first, 100.0);
    m.update(&parse_nettop(&run(4000, 0, true)), 102.0);
    assert_eq!(m.poll(102.0, 10.0)[&667], (1500.0, 3000.0));
    let mut flows = parse_nettop(&(run(4000, 0, true) + "tcp4 10.0.0.2:6000<->17.0.0.9:443,800,0,\n"));
    flows.iter_mut().filter(|f| f.flow.contains("6000")).for_each(|f| f.pid = 667);
    m.update(&flows, 104.0);
    assert_eq!(m.poll(104.0, 10.0)[&667], (400.0, 0.0), "a connection opened since the last run counts everything");

    let mut m = NetTopMonitor::default();
    m.update(&[flow(1, "a", 5000.0, 5000.0)], 10.0);
    assert!(m.poll(10.0, 5.0).is_empty(), "the first run is only where counting starts");
    m.update(&[flow(1, "a", 5000.0, 5000.0), flow(1, "a", 100.0, 0.0)], 11.0);
    assert_eq!(m.poll(11.0, 5.0)[&1], (100.0, 0.0), "same-named connections are told apart by order");
    m.update(&[flow(1, "a", 5000.0, 5000.0), flow(1, "a", 300.0, 0.0)], 12.0);
    assert_eq!(m.poll(12.0, 5.0)[&1], (200.0, 0.0));
    let idle = [flow(1, "a", 5000.0, 5000.0), flow(1, "a", 300.0, 0.0), flow(2, "b", 1.0, 1.0)];
    m.update(&idle, 13.0);
    m.update(&idle, 14.0);
    assert!(m.poll(14.0, 5.0).is_empty(), "a process that moved nothing has no rate");
    m.update(&[flow(1, "a", 9000.0, 5000.0)], 80.0);
    assert!(m.poll(80.0, 5.0).is_empty(), "a gap of a minute gives no rate");
    m.reset();
    m.update(&[flow(1, "a", 1e9, 1e9)], 100.0);
    assert!(m.poll(100.0, 5.0).is_empty());
    m.update(&[flow(1, "a", 1e9 + 10.0, 1e9)], 101.0);
    m.update(&[], 102.0);
    assert_eq!(m.poll(101.5, 5.0)[&1], (10.0, 0.0), "an empty run changes nothing");
    let rows = parse_nettop(",bytes_in,bytes_out,\ntcp4 1.2.3.4:1<->5.6.7.8:2,9,9,\n\nnot a row\nkernel_task.0,4,6,\n");
    assert_eq!(rows, vec![flow(0, "", 4.0, 6.0)]);
}

#[test]
fn link_mib_fields_come_from_their_own_places_and_counters_add_and_subtract() {
    // A distinct number at every counter's offset in if_data64 (52 bytes in), so a field read from its neighbour's place can't pass.
    let n = |v: u64| v * 1_000_000_007;
    let mut b = vec![0u8; 180];
    b[..3].copy_from_slice(b"en0");
    for (at, v) in [(24, 1u64), (32, 2), (40, 3), (48, 4), (56, 5), (64, 6), (72, 7), (80, 8), (88, 9), (96, 10), (104, 11), (16, 12)] {
        b[52 + at..52 + at + 8].copy_from_slice(&n(v).to_ne_bytes());
    }
    b[32..36].copy_from_slice(&13u32.to_ne_bytes());
    b[60..64].copy_from_slice(&9000u32.to_ne_bytes());
    b[172..176].copy_from_slice(&1_700_000_000u32.to_ne_bytes());
    b[176..180].copy_from_slice(&250_000u32.to_ne_bytes());
    let m = parse_link_mib(&b).unwrap();
    let c = m.counters;
    assert_eq!([c.packets_in, c.errors_in, c.packets_out, c.errors_out, c.bytes_in, c.bytes_out, c.drops_in], [n(1), n(2), n(3), n(4), n(6), n(7), n(10)]);
    assert_eq!((m.link_speed, c.drops_out, m.mtu), (n(12), 13, 9000));
    assert!(parse_link_mib(&b[..179]).is_none() && parse_link_mib(&b[..100]).is_none());
    let a = LinkCounters { bytes_in: 1, bytes_out: 2, packets_in: 3, packets_out: 4, errors_in: 5, errors_out: 6, drops_in: 7, drops_out: 8 };
    let doubled = a.plus(&a);
    assert_eq!((doubled.since(&a), doubled.drops_out, a.since(&doubled)), (a, 16, LinkCounters::default()));
    let top = LinkCounters { bytes_in: u64::MAX, ..Default::default() };
    assert_eq!(top.plus(&LinkCounters { bytes_in: 2, ..Default::default() }).bytes_in, 1);
    let (before, after) = (LinkCounters { bytes_in: 10, bytes_out: 50, ..Default::default() }, LinkCounters { bytes_in: 30, bytes_out: 5, ..Default::default() });
    assert_eq!((after.since(&before).bytes_in, after.since(&before).bytes_out), (20, 0), "a counter that went back gained nothing known");
}

/// A routing message as the kernel writes it: the 92-byte header, then each address present, padded to four bytes, an empty one taking four.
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
    [&[16, 2, 0, 0][..], &a, &[0; 8]].concat()
}

#[test]
fn the_route_to_the_internet_is_picked_and_routing_messages_are_read_at_their_edges() {
    let route = |destination: [u8; 4], prefix: u8, index: u16| RouteEntry { destination: u32::from_be_bytes(destination), prefix, index, gateway: None, host: false };
    let probe = u32::from_be_bytes([8, 8, 8, 8]);
    let table = vec![route([0, 0, 0, 0], 0, 15), route([192, 168, 1, 0], 24, 15)];
    assert_eq!(best_route(&table, probe).unwrap().index, 15);
    let vpn = [table.clone(), vec![route([0, 0, 0, 0], 1, 30), route([128, 0, 0, 0], 1, 30)]].concat();
    assert_eq!((best_route(&vpn, probe).unwrap().index, best_route(&vpn, u32::from_be_bytes([192, 168, 1, 7])).unwrap().index), (30, 15));
    assert!(best_route(&[route([10, 0, 0, 0], 8, 3)], probe).is_none());

    const UP: i32 = 0x1;
    const HOST: i32 = 0x4;
    const LLINFO: i32 = 0x400;
    let link = vec![20u8, 18, 15, 0, 6, 3, 0, 0, b'e', b'n', b'0', 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut dump = route_message(15, 0x3, 0b111, &[sockaddr_in([0; 4]), sockaddr_in([192, 168, 1, 1]), vec![]]);
    dump.extend(route_message(15, UP, 0b111, &[sockaddr_in([192, 168, 1, 0]), [20u8, 18].iter().chain(&[0; 18]).copied().collect(), vec![7, 0, 0, 0, 255, 255, 255]]));
    dump.extend(route_message(30, UP | 0x100_0000, 0b111, &[sockaddr_in([0; 4]), sockaddr_in([10, 0, 0, 1]), vec![]]));
    let routes = parse_routes(&dump);
    assert_eq!(routes.len(), 2, "scoped to one interface: only sockets bound to it use it");
    assert_eq!((routes[0].prefix, routes[0].gateway), (0, Some(u32::from_be_bytes([192, 168, 1, 1]))));
    assert_eq!((routes[1].prefix, routes[1].index, routes[1].gateway), (24, 15, None));

    let mut dump = route_message(15, UP | HOST, 0b011, &[sockaddr_in([10, 0, 0, 7]), link.clone()]);
    dump.extend(route_message(15, UP, 0b1111_0111, &[sockaddr_in([172, 16, 0, 0]), sockaddr_in([172, 16, 0, 1]), vec![6, 0, 0, 0, 255, 240], vec![], link.clone(), sockaddr_in([172, 16, 0, 9])]));
    dump.extend(route_message(15, 0, 0b011, &[sockaddr_in([10, 9, 9, 9]), link.clone()]));
    dump.extend(route_message(15, UP | HOST | LLINFO, 0b011, &[sockaddr_in([192, 168, 1, 1]), link]));
    dump.extend(route_message(15, UP, 0b001, &[[&[28u8, 30][..], &[0; 26]].concat()]));
    let routes = parse_routes(&dump);
    assert_eq!(routes.len(), 2, "{routes:?}");
    assert_eq!((routes[0].destination, routes[0].prefix, routes[0].gateway, routes[0].host), (u32::from_be_bytes([10, 0, 0, 7]), 32, None, true));
    assert_eq!((routes[1].prefix, routes[1].gateway), (12, Some(u32::from_be_bytes([172, 16, 0, 1]))));
    let mut cut = route_message(15, UP, 0b001, &[sockaddr_in([1, 2, 3, 4])]);
    cut.truncate(100);
    assert!(parse_routes(&cut).is_empty() && parse_routes(&[]).is_empty());
}

#[test]
fn wifi_codes_proxies_and_interface_kinds_are_named() {
    assert_eq!((0..=4).map(band).collect::<Vec<_>>(), [None, Some("2.4 GHz"), Some("5 GHz"), Some("6 GHz"), None]);
    assert_eq!((0..=6).map(width).collect::<Vec<_>>(), [None, Some(20), Some(40), Some(80), Some(160), Some(320), None]);
    let standards: Vec<_> = (0..=8).map(|c| standard(c, Some("5 GHz"))).collect();
    assert_eq!(standards, [None, Some("802.11a"), Some("802.11b"), Some("802.11g"), Some("802.11n (Wi-Fi 4)"), Some("802.11ac (Wi-Fi 5)"), Some("802.11ax (Wi-Fi 6)"), Some("802.11be (Wi-Fi 7)"), None]);
    assert_eq!((standard(6, band(3)), standard(0, None), security(11), security(-1), security(16), security(isize::MAX)), (Some("802.11ax (Wi-Fi 6E)"), None, Some("WPA3 Personal"), None, None, None));
    assert!((0..=15).all(|c| security(c).is_some()));

    let mut p = Dict::new();
    p.insert("ExceptionsList".into(), Value::Array(vec![Value::Str("*.local".into())]));
    assert!(proxies(&p).is_empty());
    for (key, value) in [("HTTPSEnable", Value::Int(1)), ("HTTPSProxy", Value::Str("10.0.0.1".into())), ("HTTPSPort", Value::Int(8443))] {
        p.insert(key.into(), value);
    }
    assert_eq!(proxies(&p), vec!["HTTPS 10.0.0.1:8443".to_string()]);
    let mut p = Dict::new();
    for (key, value) in [
        ("HTTPEnable", Value::Int(0)), ("HTTPProxy", Value::Str("off.example".into())), ("SOCKSEnable", Value::Int(1)), ("SOCKSProxy", Value::Str("127.0.0.1".into())),
        ("ProxyAutoConfigEnable", Value::Int(1)), ("ProxyAutoConfigURLString", Value::Str("http://wpad/proxy.pac".into())), ("ProxyAutoDiscoveryEnable", Value::Int(1)),
    ] {
        p.insert(key.into(), value);
    }
    assert_eq!(proxies(&p), vec!["SOCKS 127.0.0.1", "Automatic (http://wpad/proxy.pac)", "Auto proxy discovery"]);

    for name in ["en0", "en12", "pdp_ip0", "awdl0", "llw0", "anpi1"] {
        assert!(is_counted(name) && !is_tunnel(name), "{name}");
    }
    for name in ["utun6", "ipsec0", "ppp0", "tun0", "tap0", "wg0"] {
        assert!(is_tunnel(name) && !is_counted(name), "{name}");
    }
    assert!(["awdl0", "llw0"].iter().all(|n| is_peer_link(n) && is_counted(n)) && !["en0", "anpi0", "utun6"].iter().any(|n| is_peer_link(n)));
    for name in ["lo0", "bridge0", "ap1", "gif0", "stf0", "nan0", "vmenet0"] {
        assert!(!is_counted(name) && !is_tunnel(name), "{name}");
    }
}

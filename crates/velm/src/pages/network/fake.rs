//! Development aid, debug builds only: the Network page drawn from made-up connections, so states
//! a Mac doesn't show on demand can be checked. `--snapshot <folder> --only network
//! --network-case <case>`, where case is `wired` (Ethernet with a long name, a VPN, a proxy,
//! errors and drops, AirDrop busy, and Wi-Fi joined beside it), `radio` (Ethernet, with Wi-Fi on
//! but not joined), `offline` (no route, Wi-Fi off, no readings) or `loading` (on Wi-Fi before
//! the page's own readings, and before any history).

use std::sync::Mutex;
use velm_core::models::{LinkCounters, LinkRates, NetworkDetail, NetworkInterface, NetworkSnapshot, Route, WifiInfo};
use velm_core::sys::Date;

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *CASE.lock().unwrap() = Some(name.to_string());
}

fn case() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    CASE.lock().unwrap().clone()
}

/// The made-up network asked for, in a debug build, as of `now`.
pub fn network(now: Date) -> Option<NetworkSnapshot> {
    match case()?.as_str() {
        "wired" => Some(wired(now)),
        "radio" => Some(radio()),
        "offline" => Some(NetworkSnapshot { detail: Some(NetworkDetail { wifi: Some(WifiInfo { power_on: false, ..WifiInfo::default() }), ..Default::default() }), ..Default::default() }),
        "loading" => Some(loading()),
        _ => None,
    }
}

/// Whether the case has no readings over the range, so the chart shows its empty state.
pub fn no_history() -> bool {
    matches!(case().as_deref(), Some("offline" | "loading"))
}

fn link(name: &str, label: &str) -> NetworkInterface {
    NetworkInterface {
        name: name.into(),
        label: label.into(),
        counted: velm_core::network::is_counted(name),
        tunnel: velm_core::network::is_tunnel(name),
        active: true,
        mtu: 1500,
        counters: Some(LinkCounters::default()),
        ..Default::default()
    }
}

fn wifi(interface: &str, joined: Option<Date>) -> WifiInfo {
    WifiInfo {
        interface: interface.into(),
        power_on: true,
        rssi: Some(-78),
        noise: Some(-92),
        tx_rate: Some(144.0),
        channel: Some(6),
        band: Some("2.4 GHz"),
        width: Some(20),
        standard: Some("802.11n (Wi-Fi 4)"),
        security: Some("WPA2/WPA3 Personal"),
        joined,
        bluetooth_audio: true,
    }
}

const GB: u64 = 1 << 30;

fn wired(now: Date) -> NetworkSnapshot {
    let en7 = NetworkInterface {
        ipv4: Some("10.20.30.144".into()),
        ipv4_prefix: Some(22),
        ipv6: vec!["2001:db8:4f1a:9c00:8d3e:21ff:fe4b:7a10".into(), "2001:db8:4f1a:9c00::1f".into(), "fd00:1::44".into()],
        routes: 12,
        link_speed: 2_500_000_000,
        counters: Some(LinkCounters { bytes_in: 812 * GB, bytes_out: 96 * GB, packets_in: 690_000_000, packets_out: 120_000_000, errors_in: 41, drops_out: 3_200, ..Default::default() }),
        rates: LinkRates { bytes_in: 38_400_000.0, bytes_out: 2_100_000.0, packets_in: 26_000.0, packets_out: 9_000.0, errors: 4.0, drops: 0.6 },
        ..link("en7", "Belkin USB-C LAN Adapter with Power Delivery")
    };
    let en0 = NetworkInterface { ipv4: Some("192.168.4.21".into()), ipv4_prefix: Some(24), rates: LinkRates { bytes_in: 1_200.0, bytes_out: 400.0, ..Default::default() }, ..link("en0", "Wi-Fi") };
    let awdl = NetworkInterface { rates: LinkRates { bytes_in: 5_600_000.0, bytes_out: 90_000.0, ..Default::default() }, ..link("awdl0", "AirDrop link") };
    let utun = NetworkInterface { ipv4: Some("100.88.12.7".into()), ipv4_prefix: Some(32), routes: 3, rates: LinkRates { bytes_in: 2_400_000.0, bytes_out: 300_000.0, ..Default::default() }, ..link("utun4", "Tunnel") };
    let mut n = NetworkSnapshot {
        down_rate: 45_201_200.0,
        up_rate: 2_190_400.0,
        rates: LinkRates { bytes_in: 45_201_200.0, bytes_out: 2_190_400.0, packets_in: 30_000.0, packets_out: 11_000.0, errors: 4.0, drops: 0.6 },
        interval: 1.0,
        totals: LinkCounters { bytes_in: 812 * GB, bytes_out: 96 * GB, errors_in: 41, drops_out: 3_200, ..Default::default() },
        session_in: 21 * GB,
        session_out: 2 * GB,
        primary_interface: Some("en7".into()),
        primary_kind: Some("Ethernet".into()),
        router: Some("10.20.28.1".into()),
        dns: vec!["10.20.28.53".into(), "10.20.28.54".into(), "2001:db8:4f1a::53".into()],
        interfaces: vec![en7, en0, awdl, utun],
        vpn: Some("utun4".into()),
        detail: Some(NetworkDetail {
            wifi: Some(wifi("en0", Some(now - 4.0 * 3600.0))),
            proxies: vec!["HTTP proxy.corp.example.com:8080".into(), "HTTPS proxy.corp.example.com:8443".into()],
            route: Some(Route { interface: "utun4".into(), gateway: None, prefix: 1 }),
        }),
    };
    n.interfaces[0].routes = 12;
    n
}

fn radio() -> NetworkSnapshot {
    let en5 = NetworkInterface { ipv4: Some("192.168.1.40".into()), ipv4_prefix: Some(24), link_speed: 1_000_000_000, rates: LinkRates { bytes_in: 640.0, bytes_out: 220.0, ..Default::default() }, ..link("en5", "Thunderbolt Ethernet Slot 1") };
    let idle = WifiInfo { rssi: None, noise: None, tx_rate: None, channel: None, band: None, width: None, standard: None, security: None, joined: None, bluetooth_audio: false, ..wifi("en0", None) };
    NetworkSnapshot {
        down_rate: 640.0,
        up_rate: 220.0,
        primary_interface: Some("en5".into()),
        primary_kind: Some("Ethernet".into()),
        router: Some("192.168.1.1".into()),
        dns: vec!["1.1.1.1".into()],
        interfaces: vec![en5],
        detail: Some(NetworkDetail { wifi: Some(idle), proxies: Vec::new(), route: Some(Route { interface: "en5".into(), gateway: Some("192.168.1.1".into()), prefix: 0 }) }),
        ..Default::default()
    }
}

fn loading() -> NetworkSnapshot {
    let en0 = NetworkInterface { ipv4: Some("192.168.1.99".into()), ipv4_prefix: Some(24), counters: None, link_speed: 1_200_000_000, ..link("en0", "Wi-Fi") };
    NetworkSnapshot { primary_interface: Some("en0".into()), primary_kind: Some("Wi-Fi".into()), router: Some("192.168.1.1".into()), interfaces: vec![en0], ..Default::default() }
}

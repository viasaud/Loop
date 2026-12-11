//! The network page's logic: what each card says in each state.

use super::*;

fn at(date: f64, value: f64) -> TimedValue {
    TimedValue { date, value }
}

#[test]
fn peak_and_average_are_of_the_line_on_show() {
    // A step that held until before the window began isn't drawn, so it is no peak; the one
    // that holds into the window is.
    let line = [at(0.0, 900.0), at(5.0, 300.0), at(12.0, 100.0), at(14.0, 200.0)];
    assert_eq!(held_peak(&line, 10.0), Some(at(5.0, 300.0)));
    // 300 from 10 to 12, 100 from 12 to 14, 200 from 14 to 16: (600 + 200 + 400) / 6.
    assert_eq!(held_average(&line, 10.0, 16.0), Some(200.0));
    assert_eq!(held_average(&[], 0.0, 1.0), None);
}

#[test]
fn the_line_at_its_edges() {
    // A point exactly at the window's start is on show; a pause far over its usual step is a gap,
    // not a step held across it.
    let line = [at(10.0, 4.0), at(11.0, 8.0), at(12.0, 6.0), at(13.0, 2.0), at(200.0, 1.0)];
    assert_eq!(held_peak(&line, 10.0), Some(at(11.0, 8.0)));
    assert_eq!(held_average(&line, 10.0, 201.0), Some((4.0 + 8.0 + 6.0 + 1.0) / 4.0));
    assert_eq!(held_peak(&[], 0.0), None);
    // Nothing on show at all.
    assert_eq!(held_peak(&[at(1.0, 5.0)], 10.0), None);
}

#[test]
fn a_thinned_long_range_still_has_an_average() {
    // Steps of 300 s, as a long range's history is thinned to: each holds, none is a gap.
    let line: Vec<_> = (0..4).map(|i| at(f64::from(i) * 300.0, f64::from(i) * 100.0)).collect();
    assert_eq!(held_average(&line, 0.0, 1200.0), Some((0.0 + 100.0 + 200.0 + 300.0) / 4.0));
}

#[test]
fn figures_at_their_edges() {
    assert_eq!((link_speed(1e8), link_speed(1e10), link_speed(2.5e9)), ("100 Mbps".into(), "10 Gbps".into(), "2.5 Gbps".into()));
    let words: Vec<_> = [-50, -51, -60, -61, -70, -71, -80, -81].into_iter().map(signal_word).collect();
    assert_eq!(words, ["excellent", "strong", "strong", "good", "good", "weak", "weak", "poor"]);
    assert_eq!(exact_rate(1234.4), "1,234 B/s (9,875 bits/s)");
}

use palm_core::models::{LinkCounters, LinkRates, NetworkDetail, Route};

const NOW: Date = 1_796_240_000.0;

fn link(name: &str, label: &str) -> NetworkInterface {
    NetworkInterface {
        name: name.into(),
        label: label.into(),
        counted: palm_core::network::is_counted(name),
        tunnel: palm_core::network::is_tunnel(name),
        active: true,
        counters: Some(LinkCounters::default()),
        ..Default::default()
    }
}

fn joined() -> WifiInfo {
    WifiInfo {
        interface: "en0".into(),
        power_on: true,
        rssi: Some(-68),
        noise: Some(-97),
        tx_rate: Some(864.0),
        channel: Some(48),
        band: Some("5 GHz"),
        width: Some(160),
        standard: Some("802.11ax (Wi-Fi 6)"),
        security: Some("WPA3 Personal"),
        joined: Some(NOW - 600.0),
        ..Default::default()
    }
}

/// This Mac as it was: on Wi-Fi, with a VPN's tunnel left up and an AirDrop link.
fn on_wifi() -> NetworkSnapshot {
    let en0 = NetworkInterface {
        ipv4: Some("192.168.1.99".into()),
        ipv4_prefix: Some(24),
        ipv6: vec!["2a02::1".into(), "2a02::2".into()],
        routes: 7,
        mtu: 1500,
        link_speed: 1_300_000_000,
        counters: Some(LinkCounters { bytes_in: 3 << 30, bytes_out: 1 << 30, ..Default::default() }),
        rates: LinkRates { bytes_in: 40_000.0, bytes_out: 8_000.0, ..Default::default() },
        ..link("en0", "Wi-Fi")
    };
    let utun6 = NetworkInterface { ipv4: Some("10.136.151.1".into()), ipv4_prefix: Some(8), ..link("utun6", "Tunnel") };
    let en3 = NetworkInterface { active: false, counters: None, ..link("en3", "Ethernet Adapter (en3)") };
    NetworkSnapshot {
        primary_interface: Some("en0".into()),
        primary_kind: Some("Wi-Fi".into()),
        router: Some("192.168.1.1".into()),
        dns: vec!["192.168.1.1".into(), "fe80::1".into()],
        interfaces: vec![en0, link("awdl0", "AirDrop link"), utun6, en3],
        detail: Some(NetworkDetail {
            wifi: Some(joined()),
            route: Some(Route { interface: "en0".into(), gateway: Some("192.168.1.1".into()), prefix: 0 }),
            proxies: Vec::new(),
        }),
        ..Default::default()
    }
}

fn values(facts: &[Fact]) -> Vec<(&str, &str)> {
    facts.iter().map(|f| (f.name.as_str(), f.value.as_str())).collect()
}

fn value<'a>(facts: &'a [Fact], name: &str) -> Option<&'a str> {
    facts.iter().find(|f| f.name == name).map(|f| f.value.as_str())
}

#[test]
fn the_connection_on_wifi_with_a_tunnel_left_up() {
    let f = connection(&on_wifi());
    let v = values(&f);
    assert_eq!(
        v,
        [
            ("Internet route", "en0 via 192.168.1.1"),
            ("VPN", "Off · utun6 up with no routes"),
            ("IPv4", "192.168.1.99/24"),
            ("IPv6", "2a02::1, 2a02::2"),
            ("Router", "192.168.1.1"),
            ("DNS", "192.168.1.1, fe80::1"),
        ]
    );
    // On the radio, no link speed: its transmit rate is among its readings. Long lists
    // have a short form for a narrow row.
    assert_eq!(f.iter().find(|f| f.name == "IPv6").and_then(|f| f.short.as_deref()), Some("2 addresses"));
    assert_eq!(f.iter().find(|f| f.name == "DNS").and_then(|f| f.short.as_deref()), Some("192.168.1.1 +1"));
    // A proxy is named only while one is on.
    let mut proxied = on_wifi();
    proxied.detail.as_mut().unwrap().proxies = vec!["HTTP 10.0.0.1:8080".into()];
    assert_eq!(value(&connection(&proxied), "Proxy"), Some("HTTP 10.0.0.1:8080"));
    proxied.detail.as_mut().unwrap().proxies.push("HTTPS 10.0.0.1:8443".into());
    assert_eq!(connection(&proxied).iter().find(|f| f.name == "Proxy").and_then(|f| f.short.as_deref()), Some("2 proxies"));
    // Every row says where it comes from.
    assert!(f.iter().all(|f| !f.tip.is_empty()));
}

#[test]
fn the_connection_through_a_vpn() {
    let mut n = on_wifi();
    n.vpn = Some("utun6".into());
    n.interfaces[2].routes = 2;
    n.detail.as_mut().unwrap().route = Some(Route { interface: "utun6".into(), gateway: None, prefix: 1 });
    let f = connection(&n);
    assert_eq!(value(&f, "Internet route"), Some("utun6 (VPN)"));
    assert_eq!(value(&f, "VPN"), Some("On, through utun6"));
}

#[test]
fn the_connection_without_the_pages_readings_or_wifi() {
    // Before the page's first own reading: no route, so nothing said of a VPN either way.
    let mut n = on_wifi();
    n.detail = None;
    let f = connection(&n);
    assert_eq!((value(&f, "Internet route"), value(&f, "VPN")), (None, None));
    // Without Wi-Fi to give a rate, the driver's link speed.
    assert_eq!(value(&f, "Link speed"), Some("1.3 Gbps"));
    // A radio that isn't the primary interface gives the primary no rate.
    let mut wired = on_wifi();
    wired.detail.as_mut().unwrap().wifi.as_mut().unwrap().interface = "en1".into();
    assert_eq!(value(&connection(&wired), "Link speed"), Some("1.3 Gbps"));
    // Offline: the card's head says so, and there are no rows.
    assert!(connection(&NetworkSnapshot::default()).is_empty());
}

fn labels(cells: &[SheetCell]) -> Vec<&str> {
    cells.iter().map(|c| c.label.as_str()).collect()
}

fn meter(c: &SheetCell) -> f64 {
    c.meter.as_ref().unwrap()[0].0
}

#[test]
fn interface_cells_and_tips() {
    let cells = interface_cells(&on_wifi());
    // A link that is down with no address isn't listed, nor AirDrop's while it is idle.
    assert_eq!(labels(&cells), ["Wi-Fi (en0)", "Tunnel (utun6)"]);
    // The busiest fills its meter; one moving nothing lights none and reads quieter.
    assert_eq!((meter(&cells[0]), cells[0].figure[0].clone()), (100.0, ("47".to_string(), "KB/s".to_string())));
    assert_eq!((meter(&cells[1]), cells[1].ink), (0.0, palette::GRAY_9));
    // Its tip says what it is and all it has moved since it attached.
    let tip = cells[0].tip.as_deref().unwrap();
    assert!(tip.contains("Since it was connected: received 3,221,225,472 bytes"), "{tip}");
    assert!(tip.contains("A hardware link, counted in the totals") && tip.contains("IPv4: 192.168.1.99/24") && tip.contains("7 IPv4 routes go through it"));
    assert!(tip.contains("MTU: 1,500 bytes") && tip.contains("Link speed: 1.3 Gbps"));
    let tip = cells[1].tip.as_deref().unwrap();
    assert!(tip.contains("A tunnel, left out of the totals") && tip.contains("No IPv4 routes go through it"));
    // Counters not read yet are said as unknown, not as nothing.
    let mut n = on_wifi();
    n.interfaces[2].counters = None;
    n.interfaces[2].routes = 1;
    let cells = interface_cells(&n);
    assert_eq!(cells[1].figure[0].0, "—");
    assert!(cells[1].tip.as_deref().unwrap().starts_with("A tunnel") && cells[1].tip.as_deref().unwrap().contains("1 IPv4 route goes through it"));
    // AirDrop's link has a cell while it carries something; a wired link up without an
    // address keeps its cell, idle or not: no address is a fault.
    let mut n = on_wifi();
    n.interfaces[1].rates = LinkRates { bytes_in: 2_000_000.0, ..Default::default() };
    n.interfaces[3] = link("en3", "Ethernet Adapter (en3)");
    assert_eq!(labels(&interface_cells(&n)), ["Wi-Fi (en0)", "AirDrop link (awdl0)", "Tunnel (utun6)", "Ethernet Adapter (en3)"]);
    // A counted link that is down with no address is listed only while it moves traffic;
    // what it has moved is told in the totals' tooltips instead.
    let mut n = on_wifi();
    n.interfaces[3] = NetworkInterface { active: false, counted: true, counters: Some(LinkCounters { bytes_in: 19_620_068, bytes_out: 3_040_392, ..Default::default() }), ..link("en3", "Ethernet Adapter (en3)") };
    assert!(!labels(&interface_cells(&n)).contains(&"Ethernet Adapter (en3)"));
    assert!(by_link(&n, |c| c.bytes_in).contains("Ethernet Adapter (en3) 19,620,068 bytes"), "{}", by_link(&n, |c| c.bytes_in));
    n.interfaces[3].rates = LinkRates { bytes_in: 50_000.0, ..Default::default() };
    assert!(labels(&interface_cells(&n)).contains(&"Ethernet Adapter (en3)"));
    assert_eq!(named(&link("en3", "Ethernet Adapter (en3)")), "Ethernet Adapter (en3)");
    assert_eq!(named(&link("utun6", "utun6")), "utun6");
    // One link holding the bytes needs no split.
    assert_eq!(by_link(&on_wifi(), |c| c.bytes_in), "");
}

#[test]
fn the_radio_in_each_state() {
    let n = on_wifi();
    let w = n.wifi().unwrap();
    // Joined and carrying the traffic: its readings join the connection's card.
    assert!(on_radio(&n, w));
    let cells = radio_cells(w);
    assert_eq!(labels(&cells), ["Signal", "Signal-to-noise", "Transmit rate", "Channel"]);
    let figures: Vec<_> = cells.iter().map(|c| c.figure[0].clone()).collect();
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(figures, [pair("-68", "dBm"), pair("29", "dB"), pair("864", "Mbps"), pair("48", "5 GHz")]);
    // −68 dBm is good: 44% of the meter, healthy; 29 dB clears the 25 the fastest rates need.
    assert_eq!(cells[0].meter, Some(vec![(44.0, role::HEALTHY)]));
    assert_eq!(cells[1].meter.as_ref().map(|m| m[0].1), Some(role::HEALTHY));
    assert_eq!(cells[3].tip.as_deref(), Some("160 MHz wide"));
    assert!(cells[0].tip.as_deref().unwrap().starts_with("Good signal on en0") && cells[1].tip.as_deref().unwrap().contains("noise floor of −97"));
    let f = radio_facts(w, NOW);
    assert_eq!(values(&f), [("Standard", "Wi-Fi 6"), ("Security", "WPA3 Personal"), ("Joined", "10m ago")]);
    assert_eq!(f[0].tip, "The standard in use: 802.11ax");
    let shared = radio_facts(&WifiInfo { bluetooth_audio: true, ..joined() }, NOW);
    assert_eq!(value(&shared, "Bluetooth audio"), Some("Sharing the radio"));
    // Not joined, off, or joined while traffic goes another way: a card of its own.
    let idle = WifiInfo { rssi: None, noise: None, tx_rate: None, ..joined() };
    assert!(!on_radio(&n, &idle) && radio_cells(&idle).len() == 1);
    assert!(!on_radio(&n, &WifiInfo { power_on: false, ..joined() }));
    assert!(!on_radio(&n, &WifiInfo { interface: "en1".into(), ..joined() }));
}

#[test]
fn the_radio_at_its_edges() {
    assert_eq!((signal_percent(-95), signal_percent(-90), signal_percent(-65), signal_percent(-40), signal_percent(-20)), (0.0, 0.0, 50.0, 100.0, 100.0));
    assert_eq!((graded(-70, -70, -80), graded(-71, -70, -80), graded(-80, -70, -80), graded(-81, -70, -80)), (role::HEALTHY, role::WARNING, role::WARNING, role::ERROR));
    assert_eq!((graded(25, 25, 15), graded(24, 25, 15), graded(15, 25, 15), graded(14, 25, 15)), (role::HEALTHY, role::WARNING, role::WARNING, role::ERROR));
    assert_eq!((generation("802.11ax (Wi-Fi 6E)"), generation("802.11a")), ("Wi-Fi 6E", "802.11a"));
}

#[test]
fn a_rate_charts_top_reads_round() {
    // Bytes: KB steps of 1024; a quiet link still gets the floor's 16 KB, shown as 20 KB.
    assert_eq!(rate_top(0.0, 16.0 * 1024.0, 1.0, 1024.0), 20.0 * 1024.0);
    // 60,000 B/s is 58.6 KB/s: the top is 100 KB/s.
    assert_eq!(rate_top(60_000.0, 0.0, 1.0, 1024.0), 100.0 * 1024.0);
    assert_eq!(rate_top(3.0 * 1024.0 * 1024.0, 0.0, 1.0, 1024.0), 5.0 * 1024.0 * 1024.0);
    // Bits: 1.2 Mbps rounds to 2 Mbps.
    assert_eq!(rate_top(150_000.0, 0.0, 8.0, 1000.0), 2_000_000.0 / 8.0);
}

#[test]
fn errors_and_drops_only_while_they_happen() {
    // A lifetime count alone says nothing: no table while nothing goes wrong now.
    let mut n = on_wifi();
    n.totals = LinkCounters { errors_in: 4, drops_out: 106_478, ..Default::default() };
    assert!(trouble(&n).is_empty());
    n.rates = LinkRates { drops: 3.26, ..Default::default() };
    n.interval = 1.0;
    let f = trouble(&n);
    assert_eq!(labels(&f), ["Dropped"]);
    let tip = f[0].tip.as_deref().unwrap();
    assert!(tip.contains("each interface was connected: 0 in, 106,478 out") && tip.contains("over the last 1.00 s"));
    n.rates.errors = 12.0;
    let f = trouble(&n);
    assert_eq!((labels(&f), f[0].figure[0].clone(), f[1].figure[0].clone()), (vec!["Errors", "Dropped"], ("12".into(), "/s".into()), ("3.3".into(), "/s".into())));
}

#[test]
fn masks_and_rates() {
    assert_eq!(link_speed(1_382_400_000.0), "1.38 Gbps");
    assert_eq!(signal_word(-68), "good");
}

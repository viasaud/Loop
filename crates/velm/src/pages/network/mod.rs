//! The network page: how much is moving in and out now and over the range, the connection
//! and the apps doing the talking, then each interface's traffic, the Wi-Fi radio's signal
//! and channel, and errors and drops while there are any. What only a network administrator
//! could use (multicast counts, packet sizes, the DHCP lease, socket counts) is left out.
//!
//! Every figure comes from the kernel or the configuration daemon, and each row's tip gives
//! its exact count. The details under the line are read only while this page is on
//! show (`SamplerOptions::network_detail`).

use crate::kit::{fact_table, kind_table, tables_below, Fact, MeterFigure, Kind, flow_at, flow_chart, flow_color, held_peak, shown_steps, top_apps_under, lead, Stat, words, count, exact_bytes, per_second};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::ctx::Ui;
use crate::ui::theme::{role, HEALTHY_HUE};
use velm_core::format as fmt;
use velm_core::history::{MetricKey, TimedValue};
use velm_core::models::{LinkCounters, NetworkInterface, NetworkSnapshot, WifiInfo};
use velm_core::sys::Date;
use crate::pages::page::{Group, Page, Reads};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    figure: |st| crate::kit::flow_network(&st.snapshot.network).0,
    reads: Reads { app_traffic: true, network_detail: true, ..Reads::NONE },
    ..Page::new(PageId::Network, "Network", "arrow.up.arrow.down", Group::Hardware, render)
};

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(PageId::Network);
    let n = &st.snapshot.network;
    let now = st.snapshot.date;
    let offline = n.primary_interface.is_none();
    let downs = st.series_steps(MetricKey::NetDown, range, 360);
    let ups = st.series_steps(MetricKey::NetUp, range, 360);
    let mut chart = flow_chart("network.chart", HEALTHY_HUE, ("Upload", "Download"), downs, &ups, 16.0 * 1024.0, &fmt::net_rate, range, now);
    // The peak and the average are of the line as drawn, so the peak is always its tallest step.
    let start = now - range.seconds();
    let peak = held_peak(&chart.series[0].points, start);
    let average = held_average(&chart.series[0].points, start, now);
    chart.empty_text = if offline { "No network connection" } else { "No readings yet" };
    chart.quiet_text = "No traffic";
    let since = fmt::when(st.started, now);
    let span = st.span_label(range);
    let t = &n.totals;
    let stats = [
        Stat::new("Peak", peak.map_or("—".into(), |p| fmt::net_rate(p.value)), peak.map_or(format!("Highest combined download and upload rate {span}"), |p| format!("Highest combined download and upload rate {span}: {} at {}", exact_rate(p.value), fmt::when(p.date, now)))),
        Stat::new("Average", average.map_or("—".into(), fmt::net_rate), format!("Download and upload combined {}, weighted by time", crate::kit::span(st, range, "over"))),
        total_stat(n, &since, "Received", t.bytes_in, n.session_in, |c| c.bytes_in),
        total_stat(n, &since, "Sent", t.bytes_out, n.session_out, |c| c.bytes_out),
    ];
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => flow_at(HEALTHY_HUE, ("down", "up"), words::net_flow_total, fmt::net_rate, range, date, v),
        None if offline => ("Offline".into(), role::WARNING, "This Mac isn't connected to a network".into()),
        None => {
            let (d, u) = words::net_flow_parts(n.down_rate, n.up_rate);
            let via = n.primary_kind.as_deref().map(|k| format!(" · {k}")).unwrap_or_default();
            (words::net_flow_total(n.down_rate, n.up_rate), flow_color(HEALTHY_HUE, n.down_rate, n.up_rate), format!("Down {d} · up {u}{via}"))
        }
    };
    let (lead_h, moment) = lead(ui, st, PageId::Network, chart, &stats, read, x, y, w);
    let mut cy = y + lead_h;
    let facts = connection(n);
    cy += top_apps_under(app, ui, AppMetric::Network, "Traffic", range, moment, x, cy, w, |ui, x, y, w| fact_table(ui, "network.connection", "Connection", &facts, x, y, w));

    let interfaces = interface_rows(n);
    let sections = [
        ("network.wifi", "Wi-Fi", n.wifi().map(|wifi| wifi_facts(wifi, now)).unwrap_or_default()),
        ("network.trouble", "Errors and dropped packets", trouble(n)),
    ];
    let interface_block = |ui: &mut Ui, x: f64, y: f64, w: f64| kind_table(ui, "network.interface", "Interfaces", Some("Now"), "No active interfaces", &interfaces, None, x, y, w);
    cy += tables_below(ui, x, cy, w, Some(&interface_block), &sections);
    cy - y
}

// MARK: The line

/// A stepped line's average from `start` to `end`, each step weighted by how long it held on
/// show. A pause of more than a minute between two readings is a gap, not a step.
fn held_average(points: &[TimedValue], start: f64, end: f64) -> Option<f64> {
    let (mut area, mut covered) = (0.0, 0.0);
    for (i, p) in shown_steps(points, start) {
        let until = points.get(i + 1).map_or(end, |n| n.date).min(end);
        let from = p.date.max(start);
        if until > from && until - from <= 60.0 {
            area += p.value * (until - from);
            covered += until - from;
        }
    }
    (covered > 0.0).then(|| area / covered)
}

// MARK: Facts

/// A total's stat: its figure, and in the tip its exact count, each link's share and what moved since Velm opened.
fn total_stat(n: &NetworkSnapshot, since: &str, label: &'static str, total: u64, session: u64, link: fn(&LinkCounters) -> u64) -> Stat {
    Stat::new(label, fmt::bytes(total), format!("{} {SINCE_ATTACHED}{}. Since Velm opened at {since}: {}", exact_bytes(total), by_link(n, link), exact_bytes(session)))
}

/// Errors or drops since the hardware links' counts began, as the tips of the trouble rows end.
fn since_attached(inbound: u64, outbound: u64) -> String {
    format!("{}: {} in, {} out", words::capitalized(SINCE_ATTACHED), count(inbound), count(outbound))
}

/// When the hardware links' counts begin, as the totals' and the errors' tips say it.
const SINCE_ATTACHED: &str = "since the Mac started or each interface was connected";

/// A rate in bytes a second to the byte, and in bits.
fn exact_rate(bytes_per_second: f64) -> String {
    format!("{} B/s ({} bits/s)", fmt::count(fmt::whole(bytes_per_second)), fmt::count(fmt::whole(bytes_per_second * 8.0)))
}

/// "Wi-Fi (en0)". A name System Settings already ends with the BSD name ("Ethernet Adapter
/// (en3)") isn't given it twice.
fn named(i: &NetworkInterface) -> String {
    if i.label == i.name || i.label.ends_with(&format!("({})", i.name)) { i.label.clone() } else { format!("{} ({})", i.label, i.name) }
}

fn ipv4_with_prefix(i: &NetworkInterface) -> Option<String> {
    let v4 = i.ipv4.as_ref()?;
    Some(i.ipv4_prefix.map_or_else(|| v4.clone(), |p| format!("{v4}/{p}")))
}

/// When something happened, and how long ago.
fn when_ago(date: Date, now: Date) -> String {
    format!("{}, {} ago", fmt::when(date, now), fmt::duration(now - date))
}

/// A link's speed in bits a second, as networks are sold.
fn link_speed(bits: f64) -> String {
    if bits >= 1e9 { format!("{} Gbps", fmt::trimmed(bits / 1e9)) } else { format!("{} Mbps", fmt::trimmed(bits / 1e6)) }
}

/// The connection, above the apps: how the Mac reaches the network and where its traffic goes.
fn connection(n: &NetworkSnapshot) -> Vec<Fact> {
    let Some(name) = &n.primary_interface else {
        return vec![Fact::new("Primary interface", "None", "The Mac has no route to a network")];
    };
    let primary = n.primary();
    let shown = primary.map_or_else(|| name.clone(), named);
    let mut f = vec![Fact::new("Interface", shown, "The interface macOS sends traffic through first, named as in System Settings")];
    let detail = n.detail.as_ref();
    if let Some(r) = detail.and_then(|d| d.route.as_ref()) {
        let via = r.gateway.as_ref().map(|g| format!(" via {g}")).unwrap_or_default();
        let tunnel = if n.vpn.as_deref() == Some(&r.interface) { " (VPN)" } else { "" };
        let tip = format!(
            "The IPv4 route macOS picks for internet traffic: /{} through {}{via}. Routes tied to a single interface are skipped, since only apps bound to that interface use them",
            r.prefix, r.interface
        );
        f.push(Fact::new("Internet route", format!("{}{tunnel}{via}", r.interface), tip));
    }
    // A VPN is on only when it carries the traffic; a tunnel left up by a VPN app with an
    // address but no routes carries nothing.
    let idle_tunnels: Vec<&str> = n.interfaces.iter().filter(|i| i.tunnel && i.ipv4.is_some() && i.routes == 0 && n.vpn.as_deref() != Some(&i.name)).map(|i| i.name.as_str()).collect();
    match (&n.vpn, idle_tunnels.is_empty()) {
        (Some(v), _) => f.push(Fact::new("VPN", format!("On, through {v}"), "Internet traffic goes through a tunnel, or macOS has made a tunnel the primary interface")),
        (None, false) if detail.is_some() => f.push(Fact::new(
            "VPN",
            format!("Off · {} up with no routes", words::and_list(&idle_tunnels.iter().map(|s| s.to_string()).collect::<Vec<_>>())),
            "A tunnel with an IPv4 address but no routes carries no traffic. A disconnected VPN app often leaves one behind",
        )),
        _ => {}
    }
    if let Some(p) = primary
        && let Some(v4) = ipv4_with_prefix(p)
    {
        f.push(Fact::new("IPv4", v4, format!("Address and prefix length on {}", p.name)));
    }
    if let Some(p) = primary
        && let Some(first) = p.ipv6.first()
    {
        let more = if p.ipv6.len() > 1 { format!(" +{}", p.ipv6.len() - 1) } else { String::new() };
        f.push(Fact::new("IPv6", format!("{first}{more}"), format!("All addresses on {} except link-local ones: {}", p.name, p.ipv6.join(", "))));
    }
    if let Some(r) = &n.router {
        f.push(Fact::new("Router", r.clone(), "Where macOS sends traffic headed outside the local network"));
    }
    if !n.dns.is_empty() {
        f.push(Fact::new("DNS", n.dns.join(", "), "The servers macOS uses to look up names, IPv4 first"));
    }
    // A proxy is named only when one is on: it changes where every request goes.
    if let Some(d) = detail
        && !d.proxies.is_empty()
    {
        f.push(Fact::new("Proxy", d.proxies.join(", "), "The proxies turned on in System Settings"));
    }
    if let Some(p) = primary {
        let wifi = n.wifi().filter(|w| w.interface == p.name && w.associated());
        match (wifi.and_then(|w| w.tx_rate), p.link_speed) {
            (Some(rate), _) => f.push(Fact::new("Link rate", format!("{} Mbps", fmt::trimmed(rate)), "The rate at which the last data was sent; it changes with signal strength")),
            (None, bits) if bits > 0 => f.push(Fact::new("Link speed", link_speed(bits as f64), format!("{} bits per second, as reported by {}'s driver", count(bits), p.name))),
            _ => {}
        }
    }
    f
}

/// How a total splits between the counted links that hold any of it, when more than one does:
/// ": Wi-Fi (en0) 195.90 GB, AirDrop link (awdl0) 19.6 MB". A link that is idle has no row
/// of its own, so this is where its share of the totals is told.
fn by_link(n: &NetworkSnapshot, bytes: fn(&LinkCounters) -> u64) -> String {
    let parts: Vec<String> = n.interfaces.iter().filter(|i| i.counted).filter_map(|i| Some((i, bytes(i.counters.as_ref()?)))).filter(|(_, b)| *b > 0).map(|(i, b)| format!("{} {}", named(i), fmt::bytes(b))).collect();
    if parts.len() > 1 { format!(": {}", parts.join(", ")) } else { String::new() }
}

/// Each interface that is up, with its traffic now; its meter against the busiest one's. A
/// counted link that is down with no address (AirDrop's `awdl0`, mostly) is listed only while
/// it carries traffic; its share of the totals is in their tooltips (`by_link`).
fn interface_rows(n: &NetworkSnapshot) -> Vec<Kind> {
    let rate = |i: &NetworkInterface| i.rates.bytes_in + i.rates.bytes_out;
    let busiest = n.interfaces.iter().map(rate).fold(1024.0, f64::max);
    n.interfaces
        .iter()
        .filter(|i| {
            let moving = !words::flow_idle(i.rates.bytes_in, i.rates.bytes_out);
            // AirDrop's and Continuity's links are up whenever Wi-Fi is, and idle nearly always:
            // a row only while they carry something. A wired link up without an address is a
            // fault worth seeing, so it keeps its row.
            if velm_core::network::is_peer_link(&i.name) {
                return moving;
            }
            i.active || i.ipv4.is_some() || (i.counted && moving)
        })
        .map(|i| {
            let r = rate(i);
            let read = i.counters.is_some();
            let moving = !words::flow_idle(i.rates.bytes_in, i.rates.bytes_out);
            let figure = MeterFigure::steady(if read { fmt::net_rate(r) } else { "—".into() }, r / busiest, moving, HEALTHY_HUE.main);
            // Everything it has moved since it attached; its addresses are in the tip.
            let amount = i.counters.map_or_else(|| "—".to_string(), |c| fmt::bytes(c.bytes_in.saturating_add(c.bytes_out)));
            Kind::new(named(i), amount, interface_tip(i), figure)
        })
        .collect()
}

fn interface_tip(i: &NetworkInterface) -> String {
    let mut parts = vec![
        if i.counted {
            "A hardware link, counted in the totals"
        } else if i.tunnel {
            "A tunnel, left out of the totals because its traffic is already counted on a hardware link"
        } else {
            "Left out of the totals because its traffic is already counted on a hardware link"
        }
        .to_string(),
    ];
    if let Some(c) = &i.counters {
        let r = &i.rates;
        parts.push(format!("Now receiving {} and sending {}, {} packets per second", exact_rate(r.bytes_in), exact_rate(r.bytes_out), per_second(r.packets_in + r.packets_out)));
        parts.push(format!("Since it was connected: received {} in {} packets, sent {} in {} packets", exact_bytes(c.bytes_in), count(c.packets_in), exact_bytes(c.bytes_out), count(c.packets_out)));
        parts.push(format!("Errors: {} in, {} out. Dropped: {} in, {} out", count(c.errors_in), count(c.errors_out), count(c.drops_in), count(c.drops_out)));
    }
    if i.mtu > 0 {
        parts.push(format!("MTU: {} bytes", count(i.mtu as u64)));
    }
    if i.link_speed > 0 {
        parts.push(format!("Link speed: {}", link_speed(i.link_speed as f64)));
    }
    if let Some(v4) = ipv4_with_prefix(i) {
        parts.push(format!("IPv4: {v4}"));
    }
    if !i.ipv6.is_empty() {
        parts.push(format!("IPv6: {}", i.ipv6.join(", ")));
    }
    parts.push(match i.routes {
        0 => "No IPv4 routes go through it".to_string(),
        1 => "1 IPv4 route goes through it".to_string(),
        n => format!("{n} IPv4 routes go through it"),
    });
    parts.join("\n")
}

/// A signal strength as people speak of it, by the usual bands for Wi-Fi.
fn signal_word(dbm: i64) -> &'static str {
    match dbm {
        d if d >= -50 => "excellent",
        d if d >= -60 => "strong",
        d if d >= -70 => "good",
        d if d >= -80 => "weak",
        _ => "poor",
    }
}

fn wifi_facts(w: &WifiInfo, now: Date) -> Vec<Fact> {
    let iface = &w.interface;
    if !w.power_on {
        return vec![Fact::new("Status", "Off", format!("The Wi-Fi radio ({iface}) is turned off"))];
    }
    let mut f = Vec::new();
    if !w.associated() {
        f.push(Fact::new("Status", "On, not connected", format!("No signal or transmit rate to show until {iface} joins a network")));
    }
    if let Some(rssi) = w.rssi {
        let tip = format!("Signal strength on {iface}: −50 dBm or higher is excellent, down to −60 strong, down to −70 good, down to −80 weak, and anything lower poor");
        f.push(Fact::new("Signal", format!("{rssi} dBm ({})", signal_word(rssi)), tip));
    }
    if let (Some(rssi), Some(noise)) = (w.rssi, w.noise) {
        let tip = format!("How far the signal rises above the channel's noise ({noise} dBm). 25 dB or more reliably carries the fastest rates; below 15 dB, little gets through");
        f.push(Fact::new("Signal-to-noise", format!("{} dB", rssi - noise), tip));
    }
    if let Some(rate) = w.tx_rate {
        f.push(Fact::new("Transmit rate", format!("{} Mbps", fmt::trimmed(rate)), format!("The rate at which {iface} last sent data")));
    }
    let channel: Vec<String> = [w.channel.map(|c| c.to_string()), w.band.map(str::to_string), w.width.map(|m| format!("{m} MHz"))].into_iter().flatten().collect();
    if !channel.is_empty() {
        f.push(Fact::new("Channel", channel.join(" · "), "Channel number, band and width"));
    }
    if let Some(s) = w.standard {
        f.push(Fact::new("Standard", s, "The Wi-Fi standard in use"));
    }
    if let Some(s) = w.security {
        f.push(Fact::new("Security", s, "How the network is secured"));
    }
    if let Some(joined) = w.joined {
        f.push(Fact::new("Joined", when_ago(joined, now), format!("When {} joined this network", w.interface)));
    }
    if w.bluetooth_audio {
        f.push(Fact::new("Bluetooth audio", "Sharing the radio", "Bluetooth audio shares the antenna and takes airtime from Wi-Fi"));
    }
    f
}

/// Errors and drops on the counted links, only while they are happening: a lifetime count can't
/// be told good from bad, a rate now can. Nothing, while nothing goes wrong.
fn trouble(n: &NetworkSnapshot) -> Vec<Fact> {
    let (t, r) = (&n.totals, &n.rates);
    let over = if n.interval > 0.0 { format!(" over the last {:.2} s", n.interval) } else { String::new() };
    let mut f = Vec::new();
    if r.errors > 0.0 {
        let tip = format!("Packets that couldn't be received or sent: {:.2} per second{over}. {}", r.errors, since_attached(t.errors_in, t.errors_out));
        f.push(Fact::new("Errors", format!("{}/s", per_second(r.errors)), tip));
    }
    if r.drops > 0.0 {
        let tip = format!("Packets dropped on arrival, or on the way out because an interface's send queue was full: {:.2} per second{over}. {}", r.drops, since_attached(t.drops_in, t.drops_out));
        f.push(Fact::new("Dropped", format!("{}/s", per_second(r.drops)), tip));
    }
    f
}

#[cfg(test)]
mod tests {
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
        // A point exactly at the window's start is on show; a pause of over a minute is a gap,
        // not a step held across it.
        let line = [at(10.0, 4.0), at(11.0, 8.0), at(200.0, 1.0)];
        assert_eq!(held_peak(&line, 10.0), Some(at(11.0, 8.0)));
        assert_eq!(held_average(&line, 10.0, 201.0), Some((4.0 + 1.0) / 2.0));
        assert_eq!(held_peak(&[], 0.0), None);
        // Nothing on show at all.
        assert_eq!(held_peak(&[at(1.0, 5.0)], 10.0), None);
    }

    #[test]
    fn figures_at_their_edges() {
        assert_eq!((link_speed(1e8), link_speed(1e10), link_speed(2.5e9)), ("100 Mbps".into(), "10 Gbps".into(), "2.5 Gbps".into()));
        let words: Vec<_> = [-50, -51, -60, -61, -70, -71, -80, -81].into_iter().map(signal_word).collect();
        assert_eq!(words, ["excellent", "strong", "strong", "good", "good", "weak", "weak", "poor"]);
        assert_eq!(exact_rate(1234.4), "1,234 B/s (9,875 bits/s)");
    }

    use velm_core::models::{LinkCounters, LinkRates, NetworkDetail, Route};

    const NOW: Date = 1_796_240_000.0;

    fn link(name: &str, label: &str) -> NetworkInterface {
        NetworkInterface {
            name: name.into(),
            label: label.into(),
            counted: velm_core::network::is_counted(name),
            tunnel: velm_core::network::is_tunnel(name),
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
                ("Interface", "Wi-Fi (en0)"),
                ("Internet route", "en0 via 192.168.1.1"),
                ("VPN", "Off · utun6 up with no routes"),
                ("IPv4", "192.168.1.99/24"),
                ("IPv6", "2a02::1 +1"),
                ("Router", "192.168.1.1"),
                ("DNS", "192.168.1.1, fe80::1"),
                ("Link rate", "864 Mbps"),
            ]
        );
        // A proxy is named only while one is on.
        let mut proxied = on_wifi();
        proxied.detail.as_mut().unwrap().proxies = vec!["HTTP 10.0.0.1:8080".into()];
        assert_eq!(value(&connection(&proxied), "Proxy"), Some("HTTP 10.0.0.1:8080"));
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
        // Offline: one row that says so.
        let offline = NetworkSnapshot::default();
        assert_eq!(values(&connection(&offline)), [("Primary interface", "None")]);
    }

    #[test]
    fn interface_rows_and_tips() {
        let rows = interface_rows(&on_wifi());
        // A link that is down with no address isn't listed, nor AirDrop's while it is idle.
        let names: Vec<&str> = rows.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(names, ["Wi-Fi (en0)", "Tunnel (utun6)"]);
        // The busiest fills its meter; one moving nothing lights none.
        assert_eq!((rows[0].figure.fraction, rows[0].figure.active, rows[0].figure.text.as_str()), (1.0, true, "47 KB/s"));
        assert_eq!((rows[1].figure.fraction, rows[1].figure.active), (0.0, false));
        // Its amount is all it has moved since it attached.
        assert_eq!(rows[0].amount, fmt::bytes(4 << 30));
        assert!(rows[0].tip.contains("A hardware link, counted in the totals") && rows[0].tip.contains("IPv4: 192.168.1.99/24") && rows[0].tip.contains("7 IPv4 routes go through it"));
        assert!(rows[0].tip.contains("MTU: 1,500 bytes") && rows[0].tip.contains("Link speed: 1.3 Gbps"));
        assert!(rows[1].tip.contains("A tunnel, left out of the totals") && rows[1].tip.contains("No IPv4 routes go through it"));
        // Counters not read yet are said as unknown, not as nothing.
        let mut n = on_wifi();
        n.interfaces[2].counters = None;
        n.interfaces[2].routes = 1;
        let rows = interface_rows(&n);
        assert_eq!((rows[1].figure.text.as_str(), rows[1].amount.as_str()), ("—", "—"));
        assert!(rows[1].tip.contains("1 IPv4 route goes through it"));
        // AirDrop's link has a row while it carries something; a wired link up without an
        // address keeps its row, idle or not: no address is a fault.
        let mut n = on_wifi();
        n.interfaces[1].rates = LinkRates { bytes_in: 2_000_000.0, ..Default::default() };
        n.interfaces[3] = link("en3", "Ethernet Adapter (en3)");
        let names: Vec<String> = interface_rows(&n).into_iter().map(|k| k.name).collect();
        assert_eq!(names, ["Wi-Fi (en0)", "AirDrop link (awdl0)", "Tunnel (utun6)", "Ethernet Adapter (en3)"]);
        assert_eq!(interface_rows(&n)[3].amount, fmt::bytes(0));
        // A counted link that is down with no address is listed only while it moves traffic;
        // what it has moved is told in the totals' tooltips instead.
        let mut n = on_wifi();
        n.interfaces[3] = NetworkInterface { active: false, counted: true, counters: Some(LinkCounters { bytes_in: 19_620_068, bytes_out: 3_040_392, ..Default::default() }), ..link("en3", "Ethernet Adapter (en3)") };
        let names: Vec<String> = interface_rows(&n).into_iter().map(|k| k.name).collect();
        assert!(!names.iter().any(|n| n.starts_with("Ethernet Adapter (en3)")), "{names:?}");
        assert!(by_link(&n, |c| c.bytes_in).contains("Ethernet Adapter (en3) 18.7 MB"), "{}", by_link(&n, |c| c.bytes_in));
        n.interfaces[3].rates = LinkRates { bytes_in: 50_000.0, ..Default::default() };
        let names: Vec<String> = interface_rows(&n).into_iter().map(|k| k.name).collect();
        assert!(names.iter().any(|n| n.starts_with("Ethernet Adapter (en3)")), "{names:?}");
        assert_eq!(named(&link("en3", "Ethernet Adapter (en3)")), "Ethernet Adapter (en3)");
        assert_eq!(named(&link("utun6", "utun6")), "utun6");
        // One link holding the bytes needs no split.
        assert_eq!(by_link(&on_wifi(), |c| c.bytes_in), "");
    }

    #[test]
    fn the_radio_in_each_state() {
        let f = wifi_facts(&joined(), NOW);
        assert_eq!(
            values(&f)[..6],
            [
                ("Signal", "-68 dBm (good)"),
                ("Signal-to-noise", "29 dB"),
                ("Transmit rate", "864 Mbps"),
                ("Channel", "48 · 5 GHz · 160 MHz"),
                ("Standard", "802.11ax (Wi-Fi 6)"),
                ("Security", "WPA3 Personal"),
            ]
        );
        assert!(value(&f, "Joined").unwrap().ends_with(", 10m ago"));
        assert_eq!(f.len(), 7);
        // The noise is in the signal to noise's tip, not a row of its own.
        assert!(f[1].tip.contains("-97 dBm"));
        // Rows for what isn't so are left out rather than said as "no".
        assert_eq!((value(&f, "Bluetooth audio"), value(&f, "Status")), (None, None));
        let shared = wifi_facts(&WifiInfo { bluetooth_audio: true, ..joined() }, NOW);
        assert_eq!(value(&shared, "Bluetooth audio"), Some("Sharing the radio"));
        // Not joined: said first, and no signal or rate to show.
        let idle = wifi_facts(&WifiInfo { rssi: None, noise: None, tx_rate: None, ..joined() }, NOW);
        assert_eq!(values(&idle)[0], ("Status", "On, not connected"));
        assert_eq!((value(&idle, "Signal"), value(&idle, "Transmit rate"), value(&idle, "Signal-to-noise")), (None, None, None));
        // Off: that alone.
        assert_eq!(values(&wifi_facts(&WifiInfo { power_on: false, ..joined() }, NOW)), [("Status", "Off")]);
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
        assert_eq!(values(&f), [("Dropped", "3.3/s")]);
        assert!(f[0].tip.contains("each interface was connected: 0 in, 106,478 out") && f[0].tip.contains("over the last 1.00 s"));
        n.rates.errors = 12.0;
        assert_eq!(values(&trouble(&n)), [("Errors", "12/s"), ("Dropped", "3.3/s")]);
    }

    #[test]
    fn masks_and_rates() {
        assert_eq!(link_speed(1_382_400_000.0), "1.38 Gbps");
        assert_eq!(signal_word(-68), "good");
    }
}

//! The network page: how much is moving in and out now and over the range, the connection
//! and the apps doing the talking, then each interface's traffic, the Wi-Fi radio's signal
//! and channel, and errors and drops while there are any. What only a network administrator
//! could use (multicast counts, packet sizes, the DHCP lease, socket counts) is left out.
//!
//! Every figure comes from the kernel or the configuration daemon, and each row's tip gives
//! its exact count. The details under the line are read only while this page is on
//! show (`SamplerOptions::network_detail`).

//! The network page, in the shared kit's cards. Top to bottom:
//!
//! - the traffic: download and upload now and what the Mac has received and sent as a sheet of
//!   figures, then a mirrored chart of ticks over the range, download rising over its middle
//!   line and upload hanging under it on one scale, and the range's average and peak in the foot.
//!   Pointed at, the chart's moment fills the rates;
//! - errors and dropped packets, only while they are happening;
//! - the apps moving the most traffic now;
//! - the connection: the interface macOS sends traffic through, the Wi-Fi radio's signal,
//!   noise margin, rate and channel when that is Wi-Fi, then its addresses and route;
//! - the Wi-Fi radio on its own, when it isn't the connection;
//! - each interface's traffic now, when more than one carries any.
//!
//! What only a network administrator could use (multicast counts, packet sizes, the DHCP lease,
//! socket counts) is left out. Every figure comes from the kernel or the configuration daemon,
//! and each tip gives its exact count. The details are read only while this page is on show
//! (`SamplerOptions::network_detail`).

pub mod fake;

use crate::kit::{aside, buckets, card, count, empty_text, even_columns, exact_bytes, fact_columns, figure, foot_ends, held_peak, mirror_chart, note, page_title, per_second, pick_top, range_tabs, rate_top, row_columns, sheet, shown_steps, split_unit, sum_series, tick_count, words, Card, Fact, Lead, Row, SheetCell, CARD_ROW, GUTTER, MAX_W};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::chart::time_label;
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::Rect;
use crate::ui::theme::{palette, role, text, Color, HEALTHY_HUE};
use velm_core::format as fmt;
use velm_core::history::{MetricKey, TimedValue};
use velm_core::models::{LinkCounters, NetworkInterface, NetworkSnapshot, WifiInfo};
use velm_core::sys::Date;
use crate::pages::page::{Group, Page, Reads};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    fake: fake::enable,
    figure: |st| crate::kit::flow_network(&st.snapshot.network).0,
    reads: Reads { app_traffic: true, network_detail: true, ..Reads::NONE },
    ..Page::new(PageId::Network, "Network", "arrow.up.arrow.down", Group::Hardware, render)
};

/// Download's colour, in the figures and the chart alike.
const DOWN: Color = palette::SKY;
/// Upload's colour.
const UP: Color = palette::VIOLET;

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let now = app.store.snapshot.date;
    let faked = fake::network(now);
    let n = faked.as_ref().unwrap_or(&app.store.snapshot.network);
    let w = w.min(MAX_W);
    let mut cy = y + page_title(ui, PAGE.title, x, y, w) + GUTTER;
    cy += traffic_card(app, ui, n, x, cy, w) + GUTTER;
    let trouble = trouble(n);
    if !trouble.is_empty() {
        cy += trouble_card(ui, &trouble, x, cy, w) + GUTTER;
    }
    cy += apps_card(app, ui, x, cy, w) + GUTTER;
    cy += connection_card(ui, n, now, x, cy, w);
    if let Some(wifi) = n.wifi().filter(|w| !on_radio(n, w)) {
        cy += GUTTER;
        cy += radio_card(ui, wifi, now, x, cy, w);
    }
    let links = interface_cells(n);
    if links.len() > 1 {
        cy += GUTTER;
        let head = Card::new("point.3.connected.trianglepath.dotted", "Interfaces");
        cy += card(ui, &head, x, cy, w, 0.0, |ui, x, y, w| sheet(ui, &links, even_columns(links.len(), w, LINK_CELL_MIN), x, y, w));
    }
    cy - y
}

// MARK: Traffic

/// The chart's height, the row for its top's figure included.
const CHART_H: f64 = 120.0;
/// The narrowest a figure's cell gets before the sheet takes another row.
const FIGURE_CELL_MIN: f64 = 128.0;
/// The least a chart's top stands for, so a quiet link's few bytes don't fill it.
const CHART_FLOOR: f64 = 16.0 * 1024.0;

/// The traffic card: its figures, the chart and the foot. Returns its height.
fn traffic_card(app: &App, ui: &mut Ui, n: &NetworkSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let range = st.chart_range(PageId::Network);
    let ranges = st.page_ranges(PageId::Network);
    let (window, end) = (range.seconds(), st.snapshot.date);
    let start = end - window;
    // The peak and the average are of both directions together, as drawn step by step.
    let line = sum_series(&st.series_steps(MetricKey::NetDown, range, 360), &st.series_steps(MetricKey::NetUp, range, 360));
    let span = st.span_label(range);
    let (peak, average) = (held_peak(&line, start), held_average(&line, start, end));
    let peak_value = peak.map_or("—".into(), |p| fmt::net_rate(p.value));
    let peak_tip = peak.map_or(format!("Highest combined download and upload rate {span}"), |p| format!("Highest combined download and upload rate {span}: {} at {}", exact_rate(p.value), fmt::when(p.date, end)));
    let average_value = average.map_or("—".into(), fmt::net_rate);
    let average_tip = format!("Download and upload combined {}, weighted by time", crate::kit::span(st, range, "over"));
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        range_tabs(ui, PageId::Network, &ranges, right, mid - 16.0, range);
    };
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        foot_ends(ui, [("network.average", "Average", &average_value, Some(&average_tip)), ("network.peak", "Peak", &peak_value, Some(&peak_tip))], x, y, w);
    };
    let mut head = Card::new("arrow.up.arrow.down", "Traffic").badge().foot(&foot);
    if ranges.len() > 1 {
        head = head.control(&control);
    }
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let cols = tick_count(w);
        let downs = buckets(&st.series_steps(MetricKey::NetDown, range, cols * 4), start, end, cols);
        let ups = buckets(&st.series_steps(MetricKey::NetUp, range, cols * 4), start, end, cols);
        let highest = downs.iter().chain(&ups).flatten().copied().fold(0.0, f64::max);
        let (factor, base) = if fmt::network_bits() { (8.0, 1000.0) } else { (1.0, 1024.0) };
        let top = rate_top(highest, CHART_FLOOR, factor, base);
        // Each column read in either direction shows both, the other at nothing.
        let half = |share: &dyn Fn(&(Option<f64>, Option<f64>)) -> Option<f64>, ink| -> Vec<_> {
            downs.iter().copied().zip(ups.iter().copied()).map(|c| match c {
                _ if fake::no_history() => None,
                (None, None) => None,
                _ => Some(vec![(share(&c).unwrap_or(0.0) / top, ink)]),
            }).collect()
        };
        let (down_ticks, up_ticks) = (half(&|c| c.0, DOWN), half(&|c| c.1, UP));

        // The figures' height is the same at any moment, so the chart under them is drawn first
        // and they can show the moment it is pointed at.
        let live = Moment { down: n.down_rate, up: n.up_rate, when: None };
        let figure_cols = even_columns(4, w, FIGURE_CELL_MIN);
        let chart_y = y + ui.measure(|ui| sheet(ui, &traffic_cells(n, &live, top), figure_cols, x, y, w)) + 16.0;
        let empty = if n.primary_interface.is_none() { "No network connection" } else { "No readings yet" };
        let pointed = mirror_chart(ui, "network.chart", &down_ticks, &up_ticks, ["", &fmt::net_rate(top), empty], Rect::new(x, chart_y, w, CHART_H));
        crate::kit::past::axis(ui, window, end, x, chart_y + CHART_H, w);
        let shown = match pointed {
            Some(i) => {
                let column_end = start + (i + 1) as f64 * window / cols as f64;
                Moment { down: downs[i].unwrap_or(0.0), up: ups[i].unwrap_or(0.0), when: Some(time_label(column_end.min(end), window)) }
            }
            None => live,
        };
        sheet(ui, &traffic_cells(n, &shown, top), figure_cols, x, y, w);
        chart_y + CHART_H + 26.0 - y
    })
}

/// The rates the traffic card's figures show: now, or at a moment pointed at on the chart.
struct Moment {
    down: f64,
    up: f64,
    /// When the moment was, for a moment pointed at.
    when: Option<String>,
}

/// The traffic's figures: download and upload, each with a meter against the chart's top, and
/// what has been received and sent since the links attached.
fn traffic_cells(n: &NetworkSnapshot, m: &Moment, top: f64) -> Vec<SheetCell> {
    let rate = |label: &str, v: f64, ink: Color, tip: String| {
        let label = m.when.as_ref().map_or_else(|| label.to_string(), |w| format!("{label} at {w}"));
        let mut c = SheetCell::new(label, vec![split_unit(&fmt::net_rate(v))]);
        c.meter = Some(vec![((v / top).min(1.0) * 100.0, ink)]);
        c.tip = Some(tip);
        c
    };
    let r = &n.rates;
    let (down_tip, up_tip) = match m.when {
        Some(_) => (format!("On average {} received", other_unit(m.down)), format!("On average {} sent", other_unit(m.up))),
        None => (format!("Receiving {} in {} packets a second", other_unit(m.down), per_second(r.packets_in)), format!("Sending {} in {} packets a second", other_unit(m.up), per_second(r.packets_out))),
    };
    let t = &n.totals;
    vec![
        rate("Download", m.down, DOWN, down_tip),
        rate("Upload", m.up, UP, up_tip),
        total_cell(n, "Received", t.bytes_in, n.session_in, |c| c.bytes_in),
        total_cell(n, "Sent", t.bytes_out, n.session_out, |c| c.bytes_out),
    ]
}

/// A total's cell: its figure, and in the tip its exact count, each link's share and what moved
/// since Velm opened.
fn total_cell(n: &NetworkSnapshot, label: &str, total: u64, session: u64, link: fn(&LinkCounters) -> u64) -> SheetCell {
    let mut c = SheetCell::new(label, vec![split_unit(&fmt::bytes(total))]);
    c.tip = Some(format!("{} {SINCE_ATTACHED}{}. Since Velm opened: {}", exact_bytes(total), by_link(n, link), exact_bytes(session)));
    c
}

// MARK: Errors

/// Errors and drops a second, while there are any: a cell each, red for errors and yellow for drops.
fn trouble_card(ui: &mut Ui, facts: &[Fact], x: f64, y: f64, w: f64) -> f64 {
    let cells: Vec<SheetCell> = facts
        .iter()
        .map(|f| {
            let mut c = SheetCell::new(f.name.clone(), vec![split_unit(&f.value)]);
            c.ink = if f.name == "Errors" { role::ERROR } else { role::WARNING };
            c.tip = Some(f.tip.clone());
            c
        })
        .collect();
    let head = Card::new("exclamationmark.triangle", "Errors");
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| sheet(ui, &cells, cells.len(), x, y, w))
}

// MARK: Apps

/// How many apps the card lists, in two columns.
const APP_ROWS: usize = 6;

/// The apps moving the most traffic now, in an order held while the pointer is over them. Each
/// app's traffic is measured only now, never saved, so over a longer range the head says "Now".
fn apps_card(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let range = st.chart_range(PageId::Network);
    let when = if range.is_live() { "" } else { "Now" };
    let control = |ui: &mut Ui, right: f64, mid: f64| aside(ui, text::MUTED, when, right, mid);
    let head = Card::new("square.grid.2x2", "Apps").control(&control);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let area = Rect::new(x, y, w, CARD_ROW * APP_ROWS.div_ceil(2) as f64);
        let shown = pick_top(app, ui, "network.apps", AppMetric::Network, APP_ROWS, area, true);
        if shown.is_empty() {
            return note(ui, &empty_text(app, AppMetric::Network), x, y, w);
        }
        let rows = shown
            .iter()
            .map(|a| {
                let mut row = Row::new(format!("network.app.{}", a.id), &a.name, figure(a, AppMetric::Network, &st.snapshot).text);
                row.mark = Lead::App(a.bundle_path.as_deref());
                row.tip = Some(format!("{} in, {} out", words::capitalized(&other_unit(a.net_in_rate)), other_unit(a.net_out_rate)));
                let id = a.id.clone();
                row.click = Some(action(move |app: &mut App| app.store.reveal_app(&id)));
                row
            })
            .collect();
        row_columns(ui, rows, x, y, w)
    })
}

// MARK: Connection

/// The narrowest an interface's cell gets before the sheet takes another row.
const LINK_CELL_MIN: f64 = 200.0;
/// The narrowest a radio reading's cell gets.
const RADIO_CELL_MIN: f64 = 128.0;

/// Whether `w` is the radio the Mac's traffic goes through, joined to a network: its readings
/// are then part of the connection's card.
fn on_radio(n: &NetworkSnapshot, w: &WifiInfo) -> bool {
    w.power_on && w.associated() && n.primary_interface.as_deref() == Some(w.interface.as_str())
}

/// The symbol for a kind of link, as System Settings names it.
fn link_symbol(kind: &str) -> &'static str {
    match kind {
        "Wi-Fi" => "wifi",
        k if k.contains("Ethernet") || k.contains("LAN") => "cable.connector.horizontal",
        k if k.contains("iPhone") || k.contains("Cellular") => "antenna.radiowaves.left.and.right",
        _ => "network",
    }
}

/// The connection: the interface macOS sends traffic through by its name, its BSD name at the
/// right with what it is on hover; when it is the Wi-Fi radio, the radio's readings; then the
/// addresses and the route. Offline, its head alone says so.
fn connection_card(ui: &mut Ui, n: &NetworkSnapshot, now: Date, x: f64, y: f64, w: f64) -> f64 {
    let Some(name) = &n.primary_interface else {
        let head = Card::new("wifi.slash", "Not connected");
        return card(ui, &head, x, y, w, 0.0, |_, _, _, _| 0.0);
    };
    let primary = n.primary();
    let kind = primary.map_or_else(|| n.primary_kind.clone().unwrap_or_else(|| name.clone()), |p| p.label.clone());
    let symbol = link_symbol(n.primary_kind.as_deref().unwrap_or(&kind));
    let radio = n.wifi().filter(|w| on_radio(n, w));
    let tip = primary.map(interface_tip);
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        aside(ui, text::MUTED, name, right, mid);
        if let Some(tip) = &tip {
            let nw = crate::ui::widgets::write_width(ui, text::MUTED, name);
            ui.hit(id("network.primary"), Rect::new(right - nw, mid - CARD_ROW / 2.0, nw, CARD_ROW), None);
            ui.tip(tip);
        }
    };
    let head = Card::new(symbol, &kind).control(&control);
    let mut facts = connection(n);
    if let Some(r) = radio {
        facts.extend(radio_facts(r, now));
    }
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let mut h = 0.0;
        if let Some(r) = radio {
            let cells = radio_cells(r);
            h += sheet(ui, &cells, even_columns(cells.len(), w, RADIO_CELL_MIN), x, y, w);
        }
        h + fact_columns(ui, "network.connection", &facts, x, y + h, w)
    })
}

/// The Wi-Fi radio when it isn't the connection: off, on but not joined, or joined while traffic
/// goes another way, with its readings then.
fn radio_card(ui: &mut Ui, w: &WifiInfo, now: Date, x: f64, y: f64, width: f64) -> f64 {
    let state = if !w.power_on { "Off" } else if !w.associated() { "Not connected" } else { "" };
    let control = |ui: &mut Ui, right: f64, mid: f64| aside(ui, text::MUTED, state, right, mid);
    let head = Card::new(if w.power_on { "wifi" } else { "wifi.slash" }, "Wi-Fi").control(&control);
    let joined = w.power_on && w.associated();
    card(ui, &head, x, y, width, 0.0, |ui, x, y, cw| {
        if !joined {
            return 0.0;
        }
        let cells = radio_cells(w);
        let h = sheet(ui, &cells, even_columns(cells.len(), cw, RADIO_CELL_MIN), x, y, cw);
        h + fact_columns(ui, "network.radio", &radio_facts(w, now), x, y + h, cw)
    })
}

/// The radio's readings as a sheet: the signal and the noise margin, each with a ladder of how
/// good it is, the rate it last sent at, and its channel with the band and width.
fn radio_cells(w: &WifiInfo) -> Vec<SheetCell> {
    let iface = &w.interface;
    let mut cells = Vec::new();
    if let Some(rssi) = w.rssi {
        let mut c = SheetCell::new("Signal", vec![split_unit(&format!("{rssi} dBm"))]);
        c.ladder = Some((signal_steps(rssi), signal_ink(rssi)));
        c.tip = Some(format!("{} signal on {iface}. Excellent is −50 or higher, strong down to −60, good down to −70, weak down to −80, and anything lower poor", words::capitalized(signal_word(rssi))));
        cells.push(c);
    }
    if let (Some(rssi), Some(noise)) = (w.rssi, w.noise) {
        let snr = rssi - noise;
        let mut c = SheetCell::new("Signal-to-noise", vec![split_unit(&format!("{snr} dB"))]);
        c.ladder = Some((((snr as f64 / 4.0).round() as usize).min(10), snr_ink(snr)));
        c.tip = Some(format!("How far the signal rises above the channel's noise floor of {}. At 25 or more the fastest rates hold; under 15, little gets through", noise.to_string().replace('-', "−")));
        cells.push(c);
    }
    if let Some(rate) = w.tx_rate {
        let mut c = SheetCell::new("Transmit rate", vec![(fmt::trimmed(rate), "Mbps".into())]);
        c.tip = Some(format!("The rate at which {iface} last sent data; it changes with signal strength"));
        cells.push(c);
    }
    if let Some(ch) = w.channel {
        let mut c = SheetCell::new("Channel", vec![(ch.to_string(), w.band.unwrap_or_default().to_string())]);
        c.tip = w.width.map(|m| format!("{m} MHz wide"));
        cells.push(c);
    }
    cells
}

/// How many of a ladder's ten steps a signal lights: none at −90 dBm, all at −40.
fn signal_steps(dbm: i64) -> usize {
    ((dbm + 90).clamp(0, 50) as f64 / 5.0).round() as usize
}

/// A signal's colour by its state: healthy down to good, then weak, then poor.
fn signal_ink(dbm: i64) -> Color {
    match dbm {
        d if d >= -70 => role::HEALTHY,
        d if d >= -80 => role::WARNING,
        _ => role::ERROR,
    }
}

/// A noise margin's colour: healthy from 25 dB, where the fastest rates hold, poor under 15.
fn snr_ink(db: i64) -> Color {
    match db {
        d if d >= 25 => role::HEALTHY,
        d if d >= 15 => role::WARNING,
        _ => role::ERROR,
    }
}

/// The radio's standard, its security, when it joined and whether Bluetooth shares it: the rows
/// under its readings.
fn radio_facts(w: &WifiInfo, now: Date) -> Vec<Fact> {
    let mut f = Vec::new();
    if let Some(s) = w.standard {
        f.push(Fact::new("Standard", generation(s), format!("The standard in use: {}", s.split(" (").next().unwrap_or(s))));
    }
    if let Some(s) = w.security {
        f.push(Fact::new("Security", s, "How the network is secured"));
    }
    if let Some(joined) = w.joined {
        f.push(Fact::new("Joined", format!("{} ago", fmt::duration(now - joined)), format!("When {} joined this network: {}", w.interface, fmt::when(joined, now))));
    }
    if w.bluetooth_audio {
        f.push(Fact::new("Bluetooth audio", "Sharing the radio", "It shares the antenna and takes airtime from Wi-Fi").short("On"));
    }
    f
}

/// A Wi-Fi standard by the Wi-Fi Alliance's name for its generation, when it has one: "Wi-Fi 6"
/// for "802.11ax (Wi-Fi 6)".
fn generation(standard: &str) -> &str {
    standard.split_once('(').and_then(|(_, g)| g.strip_suffix(')')).unwrap_or(standard)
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

/// A rate exactly, in the unit the figures aren't shown in, so a tip adds to its figure rather
/// than repeat it: "147,657 bits/s" beside "18 KB/s".
fn other_unit(bytes_per_second: f64) -> String {
    if fmt::network_bits() { format!("{} B/s", fmt::count(fmt::whole(bytes_per_second))) } else { format!("{} bits/s", fmt::count(fmt::whole(bytes_per_second * 8.0))) }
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

/// A link's speed in bits a second, as networks are sold.
fn link_speed(bits: f64) -> String {
    if bits >= 1e9 { format!("{} Gbps", fmt::trimmed(bits / 1e9)) } else { format!("{} Mbps", fmt::trimmed(bits / 1e6)) }
}

/// The connection's rows: where its traffic goes and the addresses it has. The interface itself
/// is the card's head; offline, there is nothing to say.
fn connection(n: &NetworkSnapshot) -> Vec<Fact> {
    if n.primary_interface.is_none() {
        return Vec::new();
    }
    let primary = n.primary();
    let mut f = Vec::new();
    let detail = n.detail.as_ref();
    if let Some(r) = detail.and_then(|d| d.route.as_ref()) {
        let via = r.gateway.as_ref().map(|g| format!(" via {g}")).unwrap_or_default();
        let tunnel = if n.vpn.as_deref() == Some(&r.interface) { " (VPN)" } else { "" };
        let tip = format!("The IPv4 route macOS picks for internet traffic (/{}). Routes tied to a single interface are skipped, since only apps bound to that interface use them", r.prefix);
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
    // Every address when they fit, else how many; the tip then lists them.
    if let Some(p) = primary
        && !p.ipv6.is_empty()
    {
        let fact = Fact::new("IPv6", p.ipv6.join(", "), format!("Addresses on {} other than link-local ones", p.name));
        f.push(if p.ipv6.len() > 1 { fact.short(format!("{} addresses", p.ipv6.len())) } else { fact });
    }
    if let Some(r) = &n.router {
        f.push(Fact::new("Router", r.clone(), "Where macOS sends traffic headed outside the local network"));
    }
    if !n.dns.is_empty() {
        let fact = Fact::new("DNS", n.dns.join(", "), "The servers macOS uses to look up names, IPv4 first");
        f.push(if n.dns.len() > 1 { fact.short(format!("{} +{}", n.dns[0], n.dns.len() - 1)) } else { fact });
    }
    // A proxy is named only when one is on: it changes where every request goes.
    if let Some(d) = detail
        && !d.proxies.is_empty()
    {
        let fact = Fact::new("Proxy", d.proxies.join(", "), "The proxies turned on in System Settings");
        f.push(match d.proxies.len() {
            1 => fact,
            n => fact.short(format!("{n} proxies")),
        });
    }
    // On the radio, its transmit rate is among its readings; else the driver's link speed.
    if let Some(p) = primary
        && p.link_speed > 0
        && !n.wifi().is_some_and(|w| on_radio(n, w))
    {
        f.push(Fact::new("Link speed", link_speed(p.link_speed as f64), format!("{} bits per second, as reported by {}'s driver", count(p.link_speed), p.name)));
    }
    f
}

/// How a total splits between the counted links that hold any of it, when more than one does:
/// ": Wi-Fi (en0) 195.90 GB, AirDrop link (awdl0) 19.6 MB". A link that is idle has no row
/// of its own, so this is where its share of the totals is told.
fn by_link(n: &NetworkSnapshot, bytes: fn(&LinkCounters) -> u64) -> String {
    let parts: Vec<String> = n.interfaces.iter().filter(|i| i.counted).filter_map(|i| Some((i, bytes(i.counters.as_ref()?)))).filter(|(_, b)| *b > 0).map(|(i, b)| format!("{} {}", named(i), exact_bytes(b))).collect();
    if parts.len() > 1 { format!(": {}", parts.join(", ")) } else { String::new() }
}

/// Each interface that is up, as a cell of its traffic now with a meter against the busiest
/// one's, and on hover what it is and all it has moved. A counted link that is down with no
/// address (AirDrop's `awdl0`, mostly) is listed only while it carries traffic; its share of the
/// totals is in their tooltips (`by_link`).
fn interface_cells(n: &NetworkSnapshot) -> Vec<SheetCell> {
    let rate = |i: &NetworkInterface| i.rates.bytes_in + i.rates.bytes_out;
    let busiest = n.interfaces.iter().map(rate).fold(1024.0, f64::max);
    n.interfaces
        .iter()
        .filter(|i| {
            let moving = !words::flow_idle(i.rates.bytes_in, i.rates.bytes_out);
            // AirDrop's and Continuity's links are up whenever Wi-Fi is, and idle nearly always:
            // a cell only while they carry something. A wired link up without an address is a
            // fault worth seeing, so it keeps its cell.
            if velm_core::network::is_peer_link(&i.name) {
                return moving;
            }
            i.active || i.ipv4.is_some() || (i.counted && moving)
        })
        .map(|i| {
            let r = rate(i);
            let moving = !words::flow_idle(i.rates.bytes_in, i.rates.bytes_out);
            let figure = if i.counters.is_some() { split_unit(&fmt::net_rate(r)) } else { ("—".into(), String::new()) };
            let mut c = SheetCell::new(named(i), vec![figure]);
            c.ink = if moving { palette::GRAY_10 } else { palette::GRAY_9 };
            c.meter = Some(vec![(if moving { r / busiest * 100.0 } else { 0.0 }, HEALTHY_HUE.main)]);
            c.tip = Some(interface_tip(i));
            c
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

/// Errors and drops on the counted links, only while they are happening: a lifetime count can't
/// be told good from bad, a rate now can. Nothing, while nothing goes wrong.
fn trouble(n: &NetworkSnapshot) -> Vec<Fact> {
    let (t, r) = (&n.totals, &n.rates);
    let over = if n.interval > 0.0 { format!(" over the last {:.2} s", n.interval) } else { String::new() };
    let mut f = Vec::new();
    if r.errors > 0.0 {
        let tip = format!("Packets a second that couldn't be received or sent, measured{over}. {}", since_attached(t.errors_in, t.errors_out));
        f.push(Fact::new("Errors", format!("{}/s", per_second(r.errors)), tip));
    }
    if r.drops > 0.0 {
        let tip = format!("Packets a second dropped on arrival, or on the way out because an interface's send queue was full, measured{over}. {}", since_attached(t.drops_in, t.drops_out));
        f.push(Fact::new("Dropped", format!("{}/s", per_second(r.drops)), tip));
    }
    f
}

#[cfg(test)]
mod tests;

//! How figures are worded, in one place, so the sidebar, the Overview and the pages
//! always say the same thing.

use velm_core::format as fmt;
use velm_core::models::{BatterySnapshot, NetworkSnapshot};

/// Below this, a pair of rates is noise rather than activity.
pub const IDLE_BELOW: f64 = 1024.0;

pub fn flow_idle(a: f64, b: f64) -> bool {
    a + b < IDLE_BELOW
}

type Rate = fn(f64) -> String;
type Parts = fn(f64, f64) -> (String, String, String);

/// The headline: the combined rate. Under a kilobyte a second it reads "<1 KB/s", never a word.
pub fn flow_total(a: f64, b: f64) -> String {
    total_in(a, b, fmt::rate, fmt::rate_parts)
}

/// Both directions, in the total's unit.
pub fn flow_parts(a: f64, b: f64) -> (String, String) {
    parts_in(a, b, fmt::rate, fmt::rate_parts)
}

/// `flow_total` for the network, in bytes or bits as chosen in Settings.
pub fn net_flow_total(a: f64, b: f64) -> String {
    total_in(a, b, fmt::net_rate, fmt::net_rate_parts)
}

/// `flow_parts` for the network, in bytes or bits as chosen in Settings.
pub fn net_flow_parts(a: f64, b: f64) -> (String, String) {
    parts_in(a, b, fmt::net_rate, fmt::net_rate_parts)
}

fn total_in(a: f64, b: f64, rate: Rate, parts: Parts) -> String {
    if flow_idle(a, b) { rate(a + b) } else { parts(a, b).0 }
}

fn parts_in(a: f64, b: f64, rate: Rate, parts: Parts) -> (String, String) {
    if flow_idle(a, b) {
        return (rate(a), rate(b));
    }
    let (_, x, y) = parts(a, b);
    (x, y)
}

/// (total, note) for the network.
pub fn flow_network(n: &NetworkSnapshot) -> (String, String) {
    let (down, up) = net_flow_parts(n.down_rate, n.up_rate);
    (net_flow_total(n.down_rate, n.up_rate), format!("↓ {down} · ↑ {up}"))
}

/// The battery's state: the power source, what the battery is doing, and macOS's estimate.
pub fn battery_status(b: &BatterySnapshot) -> String {
    if b.is_charging {
        return b.minutes_remaining.map_or("Charging".into(), |m| format!("Charging · {} until full", fmt::duration(m as f64 * 60.0)));
    }
    if b.on_ac {
        return if b.fully_charged { "Plugged in · fully charged".into() } else { "Plugged in · not charging".into() };
    }
    b.minutes_remaining.map_or("On battery · estimating time left".into(), |m| format!("On battery · {} left", fmt::duration(m as f64 * 60.0)))
}

/// The text with its first letter a capital.
pub fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// "1 agent", "3 agents", "2 processes".
pub fn plural(n: usize, one: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        _ if one.ends_with('s') => format!("{n} {one}es"),
        _ => format!("{n} {one}s"),
    }
}

/// "1 read", "1,233 writes": the count with its thousands separated, `one` made plural unless it is 1.
pub fn counted(n: u64, one: &str) -> String {
    format!("{} {one}{}", super::hardware::count(n), if n == 1 { "" } else { "s" })
}

/// The text with its first letter lower case.
pub fn decapitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

/// "3000", "3000 and 8080", "3000, 5173 and 8080".
pub fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

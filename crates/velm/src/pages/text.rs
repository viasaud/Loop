//! How figures are worded, in one place, so the sidebar, the Overview and the pages
//! always say the same thing.

use velm_core::format as fmt;
use velm_core::models::NetworkSnapshot;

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
    format!("{} {one}{}", count(n), if n == 1 { "" } else { "s" })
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

/// A count to the unit, its thousands separated.
pub(super) fn count(n: u64) -> String {
    fmt::count(n.min(i64::MAX as u64) as i64)
}

/// A count to the unit, as `count` writes it, of one the drive keeps in 128 bits.
pub(super) fn count128(n: u128) -> String {
    fmt::count(n.min(i64::MAX as u128) as i64)
}

/// A size the drive keeps in 128 bits, in the unit a person reads.
pub(super) fn big(b: u128) -> String {
    fmt::storage(b.min(u64::MAX as u128) as u64)
}

/// Bytes to the byte.
pub(super) fn exact_bytes(n: u64) -> String {
    format!("{} bytes", count(n))
}

/// Events a second: a tenth under ten, whole numbers above. Judged after rounding, so 9.96 is
/// "10", never "10.0".
pub(super) fn per_second(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        return "0".into();
    }
    let tenths = (v * 10.0).round() / 10.0;
    if tenths < 10.0 { format!("{tenths:.1}") } else { fmt::count(fmt::whole(v)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_written_out_in_full() {
        assert_eq!(exact_bytes(24 << 30), "25,769,803,776 bytes");
        assert_eq!(count(u64::MAX), count(i64::MAX as u64), "too large to write is written as the most it can");
    }

    #[test]
    fn events_a_second_are_whole_from_ten() {
        for v in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(per_second(v), "0", "{v}");
        }
        // Judged after rounding: 9.96 a second is 10, not "10.0".
        assert_eq!((per_second(9.94), per_second(9.96), per_second(0.04)), ("9.9".into(), "10".into(), "0.0".into()));
        assert_eq!((per_second(0.5), per_second(4.0), per_second(4.26)), ("0.5".into(), "4.0".into(), "4.3".into()));
        assert_eq!((per_second(1234.4), per_second(1866.6)), ("1,234".into(), "1,867".into()));
    }
}

//! How figures are worded, in one place, so the sidebar, the Overview and the pages always say the
//! same thing; and words fitted to their room.

use crate::ui::widgets::*;
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::{palette, text, Color, Typo, Width};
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
pub fn count(n: u64) -> String {
    fmt::count(n.min(i64::MAX as u64) as i64)
}

/// A count to the unit, as `count` writes it, of one the drive keeps in 128 bits.
pub fn count128(n: u128) -> String {
    fmt::count(n.min(i64::MAX as u128) as i64)
}

/// A size the drive keeps in 128 bits, in the unit a person reads.
pub fn big(b: u128) -> String {
    fmt::storage(b.min(u64::MAX as u128) as u64)
}

/// Bytes to the byte.
pub fn exact_bytes(n: u64) -> String {
    format!("{} bytes", count(n))
}

/// Events a second: a tenth under ten, whole numbers above. Judged after rounding, so 9.96 is
/// "10", never "10.0".
pub fn per_second(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        return "0".into();
    }
    let tenths = (v * 10.0).round() / 10.0;
    if tenths < 10.0 { format!("{tenths:.1}") } else { fmt::count(fmt::whole(v)) }
}

/// A share of the Mac, always with two decimals.
pub fn percent_text(share: f64) -> String {
    format!("{:.2}%", if share.is_finite() { share.max(0.0) } else { 0.0 })
}

/// Too small to show, or not known.
pub fn is_idle(share: f64) -> bool {
    share.is_nan() || share < 0.005
}

/// A foot's words: each piece in META, the ones marked in white at weight 500. Stepped down the
/// face's widths if they don't fit `room`. `right`: x is the right edge, not the left.
pub fn rich(ui: &Ui, pieces: &[(String, bool)], x: f64, y: f64, h: f64, room: f64, right: bool) -> f64 {
    let total = |narrow: Option<Width>| -> f64 { pieces.iter().map(|(p, b)| write_width(ui, piece_style(*b, narrow), p)).sum() };
    let narrow = if total(None) <= room {
        None
    } else if total(Some(Width::SemiCondensed)) <= room {
        Some(Width::SemiCondensed)
    } else {
        Some(Width::Condensed)
    };
    let start = if right { x - total(narrow) } else { x };
    let mut cx = start;
    for (p, b) in pieces {
        // Never past the room: what still doesn't fit at the narrowest width is cut.
        cx += write(ui, piece_style(*b, narrow), p, Rect::new(cx, y, (start + room - cx).max(0.0), h), Align::Left);
    }
    total(narrow)
}

/// META at weight 500 in `ink`: a figure in a line of quiet words.
pub fn bold(ink: Color) -> text::Style {
    let mut s = text::META.ink(ink);
    s.typo.weight = 500;
    s
}

fn piece_style(bold_piece: bool, width: Option<Width>) -> text::Style {
    let mut s = if bold_piece { bold(palette::GRAY_10) } else { text::META };
    if let Some(w) = width {
        s.typo.width = w;
    }
    s
}

/// A file's path that fits `room` in `style`: whole when it fits, else its leading folders
/// given up for "…/" one by one, so the end of it (the file's own name) always shows.
pub fn fitted_path(ui: &Ui, style: text::Style, path: &str, room: f64) -> String {
    if fits(ui, style, path, room) {
        return path.to_string();
    }
    let parts: Vec<&str> = path.split('/').collect();
    (1..parts.len()).map(|i| format!("…/{}", parts[i..].join("/"))).find(|p| fits(ui, style, p, room)).unwrap_or_else(|| parts.last().copied().unwrap_or(path).to_string())
}

/// `style` stepped down OpenMono's widths until `words` fit `room`, so a long text is never cut.
pub fn fitted(ui: &Ui, mut style: text::Style, words: &str, room: f64) -> text::Style {
    for width in [Width::SemiCondensed, Width::Condensed] {
        if write_width(ui, style, words) <= room {
            break;
        }
        style.typo.width = width;
    }
    style
}

/// Whether `words` fit `room` in `style` once stepped down as far as they can.
pub fn fits(ui: &Ui, style: text::Style, words: &str, room: f64) -> bool {
    let mut narrow = style;
    narrow.typo.width = Width::Condensed;
    write_width(ui, narrow, words) <= room
}

/// Breaks text into at most `max_lines` lines of `w` at word boundaries; whatever is left over
/// joins the last line, which is cut with an ellipsis when drawn.
pub fn wrap(ui: &Ui, text: &str, typo: Typo, w: f64, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut words = text.split_whitespace().peekable();
    while words.peek().is_some() {
        if lines.len() + 1 == max_lines {
            lines.push(words.collect::<Vec<_>>().join(" "));
            break;
        }
        let mut line = String::new();
        while let Some(word) = words.peek() {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && ui.p.text_width(&candidate, typo) > w {
                break;
            }
            line = candidate;
            words.next();
        }
        lines.push(line);
    }
    lines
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

//! How figures are worded, in one place, so the sidebar, the Overview and the pages always say the
//! same thing; and words fitted to their room.

use crate::ui::widgets::{write_width, write};
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::{palette, text, Color, Typo, Width};
pub use loop_core::format::{big, count, exact_bytes, flow_idle, flow_network, flow_parts, flow_total, is_idle, per_second, percent_text};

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

/// How wide `words` set in `typo` draw.
pub fn typo_width(ui: &Ui, words: &str, typo: Typo) -> f64 {
    ui.p.text_width(words, typo)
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
    (1..parts.len()).map(|i| format!("…/{}", parts.get(i..).unwrap_or_default().join("/"))).find(|p| fits(ui, style, p, room)).unwrap_or_else(|| parts.last().copied().unwrap_or(path).to_string())
}

/// `style` stepped down `OpenMono`'s widths until `words` fit `room`, so a long text is never cut.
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

/// A rate exactly, in the unit the figures aren't shown in, so a tip adds to its figure rather
/// than repeat it: "147,657 bits/s" beside "18 KB/s".
pub fn other_unit(bytes_per_second: f64) -> String {
    if loop_core::format::network_bits() { format!("{} B/s", loop_core::format::count(loop_core::format::whole(bytes_per_second))) } else { format!("{} bits/s", loop_core::format::count(loop_core::format::whole(bytes_per_second * 8.0))) }
}

/// A round figure without its empty decimals, for a chart's scale: "10.0 MB/s" is "10 MB/s",
/// while "1.50 GB" stays as it is.
pub fn round_scale(text: &str) -> String {
    match text.split_once(' ') {
        Some((n, unit)) if n.contains('.') && n.trim_end_matches('0').ends_with('.') => format!("{} {unit}", n.trim_end_matches('0').trim_end_matches('.')),
        _ => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_drops_only_empty_decimals() {
        assert_eq!(round_scale("10.0 MB/s"), "10 MB/s");
        assert_eq!(round_scale("128.00 KB/s"), "128 KB/s");
        assert_eq!(round_scale("1.50 GB"), "1.50 GB");
        assert_eq!(round_scale("100 W"), "100 W");
    }

    #[test]
    fn counts_are_written_out_in_full() {
        assert_eq!(exact_bytes(24 << 30), "25,769,803,776 bytes");
        assert_eq!(count(u64::MAX), count(i64::MAX), "too large to write is written as the most it can");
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


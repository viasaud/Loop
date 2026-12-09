//! Human-readable formatting for every reading Loop shows.

use crate::sys::Date;

/// Decimals shown in each unit, smallest first; the last holds for any unit past the table.
const DECIMALS: [usize; 5] = [0, 0, 1, 2, 2];

/// A figure and its unit, apart, for a page that sets them in two styles. Never split back out of
/// text: each reading below is built in these two pieces and `joined` writes them as one.
pub type Reading = (String, String);

/// The reading as one text: the unit after a space, but `%` and `°` against the figure.
pub fn joined((number, unit): &Reading) -> String {
    if unit.is_empty() || unit.starts_with(['%', '°']) { format!("{number}{unit}") } else { format!("{number} {unit}") }
}

/// Words with no unit, set as the figure alone ("—", "Off").
pub fn bare(words: impl Into<String>) -> Reading {
    (words.into(), String::new())
}

/// The reading `Some` gives, or "—".
pub fn or_dash(reading: Option<Reading>) -> Reading {
    reading.unwrap_or_else(|| bare("—"))
}

fn fixed(value: f64, decimals: usize) -> String {
    format!("{value:.decimals$}")
}

/// Memory-style sizes (binary, 1024-based), with Activity Monitor's precision: whole kilobytes,
/// one decimal for megabytes, two for gigabytes. Each unit always shows the same number of
/// decimals, so a live figure never changes width or jumps between formats.
pub fn bytes(value: u64) -> String {
    bytes_f(value as f64)
}

pub fn bytes_f(value: f64) -> String {
    joined(&bytes_reading_f(value))
}

pub fn bytes_reading(value: u64) -> Reading {
    bytes_reading_f(value as f64)
}

pub fn bytes_reading_f(value: f64) -> Reading {
    scaled(value, 1024.0, &SIZE_UNITS)
}

const SIZE_UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];

/// `value` divided by `base` until it is under 1000 (or the units run out), with its unit's
/// place in `SIZE_UNITS` and name.
fn shrink(value: u64, base: f64) -> (f64, usize, &'static str) {
    let (mut v, mut i) = (value as f64, 0);
    while v >= 1000.0 && i < SIZE_UNITS.len() - 1 {
        v /= base;
        i += 1;
    }
    (v, i, SIZE_UNITS.get(i).copied().unwrap_or_default())
}

/// A fixed capacity such as installed memory: a round number is shown round ("24 GB").
pub fn capacity(value: u64) -> String {
    let (v, _, unit) = shrink(value, 1024.0);
    format!("{} {unit}", trimmed(v))
}

/// Storage-style sizes (decimal, 1000-based) the way Finder reports them.
pub fn storage(value: u64) -> String {
    joined(&storage_reading(value))
}

pub fn storage_reading(value: u64) -> Reading {
    let (mut v, mut i, _) = shrink(value, 1000.0);
    let shown = |v: f64, i: usize| if i >= 4 { format!("{v:.2}") } else { format!("{}", v.round()) };
    // A figure that rounds up to 1000 belongs to the next unit ("999.6 MB" is "1 GB").
    if shown(v, i).parse::<f64>().is_ok_and(|r| r >= 1000.0) && i < SIZE_UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    (shown(v, i), SIZE_UNITS[i].to_string())
}

/// How a rate is counted: bytes a second in steps of 1024, or bits a second (Mbps), the way
/// internet plans are sold, in steps of 1000.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RateUnit {
    Bytes,
    Bits,
}

impl RateUnit {
    /// Units from the smallest, and what a byte a second is worth in the first.
    fn units(self) -> [&'static str; 5] {
        match self {
            RateUnit::Bytes => ["B/s", "KB/s", "MB/s", "GB/s", "TB/s"],
            RateUnit::Bits => ["bps", "Kbps", "Mbps", "Gbps", "Tbps"],
        }
    }

    fn factor_base(self) -> (f64, f64) {
        match self {
            RateUnit::Bytes => (1.0, 1024.0),
            RateUnit::Bits => (8.0, 1000.0),
        }
    }

    /// A rate given in bytes a second, in this unit. Never bytes: under a kilobyte a second is
    /// said as "<1 KB/s", so one row never mixes units; nothing at all is "0 KB/s".
    fn reading(self, bytes_per_second: f64) -> Reading {
        let (factor, base) = self.factor_base();
        let first = self.units().get(1).copied().unwrap_or_default().to_string();
        if !(bytes_per_second.is_finite() && bytes_per_second > 0.0) {
            return ("0".into(), first);
        }
        let value = bytes_per_second * factor;
        if value < base {
            return ("<1".into(), first);
        }
        scaled(value, base, &self.units())
    }

    /// Two rates and their total, all three in the unit the total calls for. The total is the
    /// sum rounded, as `text` would write it, so it never reads above a peak of the same moment;
    /// the parts are rounded to add up to it, the step left over going to the part nearest the
    /// next.
    fn parts(self, first: f64, second: f64) -> (String, String, String) {
        let (factor, base) = self.factor_base();
        let units = self.units();
        let clean = |v: f64| if v.is_finite() { v.max(0.0) * factor } else { 0.0 };
        let (a, b) = (clean(first), clean(second));
        let (i, divisor) = unit_step(a + b, base, units.len());
        let scale = 10f64.powi(DECIMALS[i] as i32);
        // In steps of the last digit shown.
        let (sa, sb) = (a / divisor * scale, b / divisor * scale);
        let total = (sa + sb).round();
        let (mut ra, mut rb) = (sa.floor(), sb.floor());
        let left = total - ra - rb;
        if left >= 1.0 {
            if sa.fract() >= sb.fract() { ra += 1.0 } else { rb += 1.0 }
        }
        if left >= 2.0 {
            if sa.fract() >= sb.fract() { rb += 1.0 } else { ra += 1.0 }
        }
        let text = |v: f64| format!("{} {}", fixed(v / scale, DECIMALS[i]), units[i]);
        (text(total), text(ra), text(rb))
    }
}

/// Transfer rate in bytes per second.
pub fn rate(bytes_per_second: f64) -> String {
    joined(&rate_reading(bytes_per_second))
}

pub fn rate_reading(bytes_per_second: f64) -> Reading {
    RateUnit::Bytes.reading(bytes_per_second)
}

pub fn rate_parts(first: f64, second: f64) -> (String, String, String) {
    RateUnit::Bytes.parts(first, second)
}

static NETWORK_BITS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Network speeds in bits a second (Mbps), the way internet plans are sold, rather than bytes.
pub fn set_network_bits(bits: bool) {
    NETWORK_BITS.store(bits, std::sync::atomic::Ordering::Relaxed);
}

pub fn network_bits() -> bool {
    NETWORK_BITS.load(std::sync::atomic::Ordering::Relaxed)
}

fn network_unit() -> RateUnit {
    if network_bits() { RateUnit::Bits } else { RateUnit::Bytes }
}

/// A network rate, given in bytes a second, in the unit chosen for the network.
pub fn net_rate(bytes_per_second: f64) -> String {
    joined(&net_rate_reading(bytes_per_second))
}

pub fn net_rate_reading(bytes_per_second: f64) -> Reading {
    network_unit().reading(bytes_per_second)
}

/// `rate_parts` for the network, in the unit chosen for it.
pub fn net_rate_parts(first: f64, second: f64) -> (String, String, String) {
    network_unit().parts(first, second)
}

/// The unit a figure is shown in and what to divide it by: it steps up a unit before a figure
/// needs four digits, so 0.99 GB reads better than 1010 MB. The test is on the figure as it will
/// be printed, so 999.96 MB never comes out as "1000.0 MB".
fn unit_step(value: f64, base: f64, units: usize) -> (usize, f64) {
    let (mut i, mut divisor) = (0, 1.0);
    while i < units - 1 {
        let scale = 10f64.powi(DECIMALS[i.min(DECIMALS.len() - 1)] as i32);
        if (value / divisor * scale).round() / scale < 1000.0 {
            break;
        }
        divisor *= base;
        i += 1;
    }
    (i, divisor)
}

fn scaled(value: f64, base: f64, units: &[&str]) -> Reading {
    let v = if value.is_finite() { value.max(0.0) } else { 0.0 };
    let (i, divisor) = unit_step(v, base, units.len());
    (fixed(v / divisor, DECIMALS[i.min(DECIMALS.len() - 1)]), units[i].to_string())
}

/// Up to three significant figures with no trailing zeros: 24, 9.5, 1.37.
pub fn trimmed(value: f64) -> String {
    let mut text = if value >= 100.0 {
        format!("{value:.0}")
    } else if value >= 10.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    };
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

/// A 0...1 fraction as a whole percentage.
pub fn percent(fraction: f64) -> String {
    if !fraction.is_finite() {
        return "—".into();
    }
    format!("{}%", whole(fraction * 100.0))
}

/// CPU usage where 100 means one full core.
pub fn cpu(percent_of_core: f64) -> String {
    if !percent_of_core.is_finite() {
        return "—".into();
    }
    if percent_of_core < 0.05 {
        return "0.0%".into();
    }
    // Judged as rounded, so 99.96 reads 100% and never 100.0%.
    if (percent_of_core * 10.0).round() < 1000.0 {
        return format!("{percent_of_core:.1}%");
    }
    format!("{percent_of_core:.0}%")
}

/// When something happened, the same way everywhere: the clock time to the second today, and
/// the full date before it (2026-11-29 20:31:05). Never "yesterday" or a weekday.
pub fn when(date: Date, now: Date) -> String {
    stamp(date, now, "%H:%M:%S")
}

/// The same, to the minute, for times that are only known to the minute.
pub fn when_minute(date: Date, now: Date) -> String {
    stamp(date, now, "%H:%M")
}

fn stamp(date: Date, now: Date, clock: &str) -> String {
    if crate::time::same_day(date, now) {
        crate::time::format(date, clock)
    } else {
        crate::time::format(date, &format!("%Y-%m-%d {clock}"))
    }
}

pub fn duration(seconds: f64) -> String {
    if !seconds.is_finite() {
        return "—".into();
    }
    let s = seconds.clamp(0.0, 1e12) as i64;
    let (d, h, m) = (s / 86400, (s % 86400) / 3600, (s % 3600) / 60);
    if d > 0 {
        return format!("{d}d {h}h");
    }
    if h > 0 {
        return format!("{h}h {m}m");
    }
    if m > 0 {
        return format!("{m}m");
    }
    format!("{s}s")
}

/// CPU time the way `ps` shows it: 1:02:03 or 2:03.45.
pub fn cpu_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 || seconds >= 1e12 {
        return "—".into();
    }
    // Rounded to the hundredths shown first, so 59.999 reads 1:00.00 and never 0:60.00.
    let seconds = (seconds * 100.0).round() / 100.0;
    let total = seconds as i64;
    let (h, m) = (total / 3600, (total % 3600) / 60);
    let s = seconds - (h * 3600 + m * 60) as f64;
    if h > 0 {
        return format!("{}:{:02}:{:02}", h, m, s as i64);
    }
    format!("{m}:{s:05.2}")
}

pub fn temperature(celsius: f64, fahrenheit: bool) -> String {
    joined(&temperature_reading(celsius, fahrenheit))
}

pub fn temperature_reading(celsius: f64, fahrenheit: bool) -> Reading {
    if !celsius.is_finite() {
        return bare("—");
    }
    if fahrenheit {
        return (whole(celsius * 9.0 / 5.0 + 32.0).to_string(), "°F".into());
    }
    (whole(celsius).to_string(), "°C".into())
}

/// A temperature to a tenth of a degree, for a sensor read on its own: the HID sensors count in
/// steps of about 0.08 °C and the SMC's in finer ones, so a tenth is what they truly resolve.
pub fn temperature_tenths(celsius: f64, fahrenheit: bool) -> String {
    joined(&temperature_tenths_reading(celsius, fahrenheit))
}

pub fn temperature_tenths_reading(celsius: f64, fahrenheit: bool) -> Reading {
    if !celsius.is_finite() {
        return bare("—");
    }
    let (value, unit) = if fahrenheit { (celsius * 9.0 / 5.0 + 32.0, "°F") } else { (celsius, "°C") };
    // Rounded first, so a reading a hair under zero is "0.0", never "-0.0".
    let tenths = (value * 10.0).round() / 10.0 + 0.0;
    (format!("{tenths:.1}"), unit.into())
}

/// Power in watts: two decimals below ten, one above. People compare these with the charger's
/// wattage, so milliwatts are never used.
pub fn power(watts: f64) -> String {
    joined(&power_reading(watts))
}

pub fn power_reading(watts: f64) -> Reading {
    watt_reading(watts, "W")
}

/// Two decimals below ten, one above, judged after rounding: 9.996 is "10.0", never "10.00".
fn watt_reading(value: f64, unit: &str) -> Reading {
    if !value.is_finite() {
        return bare("—");
    }
    let v = value.max(0.0);
    ((if (v * 100.0).round() / 100.0 < 10.0 { format!("{v:.2}") } else { format!("{v:.1}") }), unit.into())
}

/// A clock speed: gigahertz to two decimals from 1 GHz up, whole megahertz below.
pub fn clock(mhz: f64) -> String {
    if !mhz.is_finite() || mhz <= 0.0 {
        return "—".into();
    }
    if mhz.round() >= 1000.0 { format!("{:.2} GHz", mhz / 1000.0) } else { format!("{} MHz", whole(mhz)) }
}

/// Energy in watt-hours, from joules, with the precision `power` uses: two decimals below ten,
/// one above.
pub fn energy(joules: f64) -> String {
    joined(&energy_reading(joules))
}

pub fn energy_reading(joules: f64) -> Reading {
    watt_reading(joules / 3600.0, "Wh")
}

/// Energy in watt-hours from whole nanojoules, to the precision a week of one app's use has:
/// three decimals below 1 Wh, two below 100, one above, and "<1 mWh" for less than that.
pub fn energy_nj(nanojoules: u64) -> String {
    const NJ_PER_WH: f64 = 3.6e12;
    let wh = nanojoules as f64 / NJ_PER_WH;
    match wh {
        _ if nanojoules == 0 => "0 Wh".into(),
        _ if (wh * 1000.0).round() < 1.0 => "<1 mWh".into(),
        _ if (wh * 1000.0).round() < 1000.0 => format!("{wh:.3} Wh"),
        _ if (wh * 100.0).round() < 10000.0 => format!("{wh:.2} Wh"),
        _ => format!("{wh:.1} Wh"),
    }
}

/// A whole number of revolutions per minute, or of anything else that arrives as a float.
pub fn whole(value: f64) -> i64 {
    if value.is_finite() { value.clamp(-1e15, 1e15).round() as i64 } else { 0 }
}

/// A count with thousands grouped: 12,345.
pub fn count(value: impl TryInto<i64>) -> String {
    let value = value.try_into().unwrap_or(i64::MAX);
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if value < 0 { format!("-{out}") } else { out }
}

/// A path with the home folder written as `~`.
pub fn abbreviate_home(path: &str) -> String {
    let home = crate::sys::home_dir();
    if path == home {
        "~".into()
    } else if let Some(rest) = path.strip_prefix(&format!("{home}/")) {
        format!("~/{rest}")
    } else {
        path.into()
    }
}

/// A share of the Mac, always with two decimals.
pub fn percent_text(share: f64) -> String {
    joined(&percent_reading(share, 2))
}

/// A share in percent (100 is all of it) to `decimals`; not known, or below nothing, is nothing.
pub fn percent_reading(share: f64, decimals: usize) -> Reading {
    (fixed(if share.is_finite() { share.max(0.0) } else { 0.0 }, decimals), "%".into())
}

/// Too small to show, or not known.
pub fn is_idle(share: f64) -> bool {
    share.is_nan() || share < 0.005
}

/// Bytes to the byte.
pub fn exact_bytes(n: u64) -> String {
    format!("{} bytes", count(n))
}

/// A size the drive keeps in 128 bits, in the unit a person reads.
pub fn big(b: u128) -> String {
    storage(u64::try_from(b).unwrap_or(u64::MAX))
}

/// Events a second: a tenth under ten, whole numbers above. Judged after rounding, so 9.96 is
/// "10", never "10.0".
pub fn per_second(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        return "0".into();
    }
    let tenths = (v * 10.0).round() / 10.0;
    if tenths < 10.0 { format!("{tenths:.1}") } else { count(whole(v)) }
}

/// Below this, a pair of rates is noise rather than activity.
pub const IDLE_BELOW: f64 = 1024.0;

pub fn flow_idle(a: f64, b: f64) -> bool {
    a + b < IDLE_BELOW
}

type Rate = fn(f64) -> String;

type Parts = fn(f64, f64) -> (String, String, String);

/// The headline: the combined rate. Under a kilobyte a second it reads "<1 KB/s", never a word.
pub fn flow_total(a: f64, b: f64) -> String {
    total_in(a, b, rate, rate_parts)
}

/// Both directions, in the total's unit.
pub fn flow_parts(a: f64, b: f64) -> (String, String) {
    parts_in(a, b, rate, rate_parts)
}

fn total_in(a: f64, b: f64, one: Rate, parts: Parts) -> String {
    if flow_idle(a, b) { one(a + b) } else { parts(a, b).0 }
}

fn parts_in(a: f64, b: f64, one: Rate, parts: Parts) -> (String, String) {
    if flow_idle(a, b) {
        return (one(a), one(b));
    }
    let (_, x, y) = parts(a, b);
    (x, y)
}

#[cfg(test)]
mod rounding_tests {
    use super::*;

    #[test]
    fn cpu_time_carries_a_rounded_up_minute() {
        assert_eq!(cpu_time(59.999), "1:00.00");
        assert_eq!(cpu_time(61.5), "1:01.50");
    }

    #[test]
    fn energy_changes_precision_after_rounding() {
        assert_eq!(energy_nj((0.9996 * 3.6e12) as u64), "1.00 Wh");
        assert_eq!(energy_nj((0.5 * 3.6e12) as u64), "0.500 Wh");
    }

    #[test]
    fn cpu_reads_100_without_a_decimal() {
        assert_eq!(cpu(99.96), "100%");
        assert_eq!(cpu(99.94), "99.9%");
    }
}

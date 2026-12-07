//! Human-readable formatting for every reading Velm shows.

use crate::sys::Date;

/// Decimals shown in each unit, smallest first; the last holds for any unit past the table.
const DECIMALS: [usize; 5] = [0, 0, 1, 2, 2];

fn fixed(value: f64, decimals: usize) -> String {
    format!("{value:.decimals$}")
}

/// Memory-style sizes (binary, 1024-based), with Activity Monitor's precision: whole kilobytes,
/// one decimal for megabytes, two for gigabytes. Each unit always shows the same number of
/// decimals, so a live figure never changes width or jumps between formats.
#[must_use]
pub fn bytes(value: u64) -> String {
    bytes_f(value as f64)
}

#[must_use]
pub fn bytes_f(value: f64) -> String {
    scaled(value, 1024.0, &["B", "KB", "MB", "GB", "TB", "PB"])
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
#[must_use]
pub fn capacity(value: u64) -> String {
    let (v, _, unit) = shrink(value, 1024.0);
    format!("{} {unit}", trimmed(v))
}

/// Storage-style sizes (decimal, 1000-based) the way Finder reports them.
#[must_use]
pub fn storage(value: u64) -> String {
    let (v, i, unit) = shrink(value, 1000.0);
    if i >= 4 { format!("{v:.2} {unit}") } else { format!("{} {unit}", v.round()) }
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
    fn text(self, bytes_per_second: f64) -> String {
        let (factor, base) = self.factor_base();
        let first = self.units().get(1).copied().unwrap_or_default();
        if !(bytes_per_second.is_finite() && bytes_per_second > 0.0) {
            return format!("0 {first}");
        }
        let value = bytes_per_second * factor;
        if value < base {
            return format!("<1 {first}");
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
#[must_use]
pub fn rate(bytes_per_second: f64) -> String {
    RateUnit::Bytes.text(bytes_per_second)
}

#[must_use]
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
#[must_use]
pub fn net_rate(bytes_per_second: f64) -> String {
    network_unit().text(bytes_per_second)
}

/// `rate_parts` for the network, in the unit chosen for it.
#[must_use]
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

fn scaled(value: f64, base: f64, units: &[&str]) -> String {
    let v = if value.is_finite() { value.max(0.0) } else { 0.0 };
    let (i, divisor) = unit_step(v, base, units.len());
    format!("{} {}", fixed(v / divisor, DECIMALS[i.min(DECIMALS.len() - 1)]), units[i])
}

/// Up to three significant figures with no trailing zeros: 24, 9.5, 1.37.
#[must_use]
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
#[must_use]
pub fn percent(fraction: f64) -> String {
    if !fraction.is_finite() {
        return "—".into();
    }
    format!("{}%", (fraction * 100.0).round() as i64)
}

/// CPU usage where 100 means one full core.
#[must_use]
pub fn cpu(percent_of_core: f64) -> String {
    if !percent_of_core.is_finite() {
        return "—".into();
    }
    if percent_of_core < 0.05 {
        return "0.0%".into();
    }
    if percent_of_core < 100.0 {
        return format!("{percent_of_core:.1}%");
    }
    format!("{percent_of_core:.0}%")
}

/// When something happened, the same way everywhere: the clock time to the second today, and
/// the full date before it (2026-11-29 20:31:05). Never "yesterday" or a weekday.
#[must_use]
pub fn when(date: Date, now: Date) -> String {
    stamp(date, now, "%H:%M:%S")
}

/// The same, to the minute, for times that are only known to the minute.
#[must_use]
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

#[must_use]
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
#[must_use]
pub fn cpu_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 || seconds >= 1e12 {
        return "—".into();
    }
    let total = seconds as i64;
    let (h, m) = (total / 3600, (total % 3600) / 60);
    let s = seconds - (h * 3600 + m * 60) as f64;
    if h > 0 {
        return format!("{}:{:02}:{:02}", h, m, s as i64);
    }
    format!("{m}:{s:05.2}")
}

#[must_use]
pub fn temperature(celsius: f64, fahrenheit: bool) -> String {
    if !celsius.is_finite() {
        return "—".into();
    }
    if fahrenheit {
        return format!("{}°F", (celsius * 9.0 / 5.0 + 32.0).round() as i64);
    }
    format!("{}°C", celsius.round() as i64)
}

/// A temperature to a tenth of a degree, for a sensor read on its own: the HID sensors count in
/// steps of about 0.08 °C and the SMC's in finer ones, so a tenth is what they truly resolve.
#[must_use]
pub fn temperature_tenths(celsius: f64, fahrenheit: bool) -> String {
    if !celsius.is_finite() {
        return "—".into();
    }
    let (value, unit) = if fahrenheit { (celsius * 9.0 / 5.0 + 32.0, 'F') } else { (celsius, 'C') };
    // Rounded first, so a reading a hair under zero is "0.0", never "-0.0".
    let tenths = (value * 10.0).round() / 10.0 + 0.0;
    format!("{tenths:.1}°{unit}")
}

/// Power in watts: two decimals below ten, one above. People compare these with the charger's
/// wattage, so milliwatts are never used.
#[must_use]
pub fn power(watts: f64) -> String {
    if !watts.is_finite() {
        return "—".into();
    }
    let w = watts.max(0.0);
    // 9.996 W prints as "10.0 W", never as "10.00 W".
    if (w * 100.0).round() / 100.0 < 10.0 { format!("{w:.2} W") } else { format!("{w:.1} W") }
}

/// A clock speed: gigahertz to two decimals from 1 GHz up, whole megahertz below.
#[must_use]
pub fn clock(mhz: f64) -> String {
    if !mhz.is_finite() || mhz <= 0.0 {
        return "—".into();
    }
    if mhz.round() >= 1000.0 { format!("{:.2} GHz", mhz / 1000.0) } else { format!("{} MHz", mhz.round() as i64) }
}

/// Energy in watt-hours, from joules, with the precision `power` uses: two decimals below ten,
/// one above.
#[must_use]
pub fn energy(joules: f64) -> String {
    if !joules.is_finite() {
        return "—".into();
    }
    let wh = joules.max(0.0) / 3600.0;
    if (wh * 100.0).round() / 100.0 < 10.0 { format!("{wh:.2} Wh") } else { format!("{wh:.1} Wh") }
}

/// Energy in watt-hours from whole nanojoules, to the precision a week of one app's use has:
/// three decimals below 1 Wh, two below 100, one above, and "<1 mWh" for less than that.
#[must_use]
pub fn energy_nj(nanojoules: u64) -> String {
    const NJ_PER_WH: f64 = 3.6e12;
    let wh = nanojoules as f64 / NJ_PER_WH;
    match wh {
        _ if nanojoules == 0 => "0 Wh".into(),
        _ if (wh * 1000.0).round() < 1.0 => "<1 mWh".into(),
        _ if wh < 1.0 => format!("{wh:.3} Wh"),
        _ if wh < 100.0 => format!("{wh:.2} Wh"),
        _ => format!("{wh:.1} Wh"),
    }
}

/// A whole number of revolutions per minute, or of anything else that arrives as a float.
#[must_use]
pub fn whole(value: f64) -> i64 {
    if value.is_finite() { value.clamp(-1e15, 1e15).round() as i64 } else { 0 }
}

/// A count with thousands grouped: 12,345.
#[must_use]
pub fn count(value: i64) -> String {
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
#[must_use]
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

//! Velm's look is Vercel's Geist design system (vercel.com/geist) in its dark theme, followed
//! strictly. Every colour, type style, radius and size here is a Geist token under Geist's own
//! name, with the value taken from vercel.com's stylesheets (the documentation pages name the
//! tokens but don't print them). Nothing outside this file names a colour or a size by its value.
//!
//! - `ds`: the colour scales. Every step has the one job Geist gives it, the same in every hue:
//!   100 a component's background, 200 its hover, 300 while pressed; 400 a border, 500 hovered,
//!   600 pressed; 700 a high-contrast fill, 800 its hover; 900 secondary text and icons, 1000
//!   primary text and icons. Gray alpha is for a border or fill that lets what is behind show.
//! - `Typo`: the type classes, `heading-*`, `label-*`, `copy-*` and `button-*`.
//! - `material`: surfaces, each a radius, a border and a shadow.
//! - `size`: control heights and Geist's 4-point spacing.
//! - States use Geist's meanings for colour: green is healthy, amber a warning, red an error, blue
//!   information and gray neutral. Charts take blue, purple, pink and teal, so no line is ever
//!   read as a state.

use objc2::rc::Retained;
use objc2_app_kit::NSColor;
use velm_core::insights::Severity;
use velm_core::models::MemoryPressure;

/// A colour in each of Geist's two themes, as Display P3 components (red, green, blue, alpha),
/// resolved for the theme on show when it is drawn. A colour that is the same in both themes
/// (`rgba`) holds one value twice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    light: [f64; 4],
    dark: [f64; 4],
}

impl Color {
    pub const fn themed(light: [f64; 4], dark: [f64; 4]) -> Color {
        Color { light, dark }
    }
    /// Display P3 components, the same in both themes.
    pub const fn rgba(r: f64, g: f64, b: f64, a: f64) -> Color {
        Color { light: [r, g, b, a], dark: [r, g, b, a] }
    }
    pub const BLACK: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);

    pub fn alpha(self, a: f64) -> Color {
        let scale = |mut c: [f64; 4]| {
            c[3] *= a;
            c
        };
        Color { light: scale(self.light), dark: scale(self.dark) }
    }
    /// The components for the theme on show.
    pub fn now(self) -> [f64; 4] {
        if is_dark() { self.dark } else { self.light }
    }
    pub fn is_clear(self) -> bool {
        self.now()[3] <= 0.0
    }
    pub fn ns(self) -> Retained<NSColor> {
        let [r, g, b, a] = self.now();
        NSColor::colorWithDisplayP3Red_green_blue_alpha(r, g, b, a)
    }
}

/// Which of Geist's themes is being drawn. Set before each pass from the person's choice and the
/// system's appearance; the menu bar item is drawn for the menu bar's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Appearance {
    Light,
    Dark,
}

thread_local! {
    static APPEARANCE: std::cell::Cell<Appearance> = const { std::cell::Cell::new(Appearance::Dark) };
}

pub fn appearance() -> Appearance {
    APPEARANCE.with(std::cell::Cell::get)
}

pub fn set_appearance(a: Appearance) {
    APPEARANCE.with(|c| c.set(a));
}

pub fn is_dark() -> bool {
    appearance() == Appearance::Dark
}

/// Runs `f` with colours resolved for `a`, then puts the theme back.
pub fn with_appearance<R>(a: Appearance, f: impl FnOnce() -> R) -> R {
    let before = appearance();
    set_appearance(a);
    let r = f();
    set_appearance(before);
    r
}

/// Geist's colour scales, light and dark, in Display P3: the values vercel.com shows on a
/// wide-colour display (its `@media (color-gamut: p3)` oklch tokens; the grays, which have none,
/// from their `hsl` ones). Velm paints into Display P3 surfaces (DECISIONS D1).
pub mod ds {
    // The whole of each scale is kept, used or not, so a step is chosen by its job rather than by
    // which steps already happen to be typed out.
    #![allow(dead_code)]
    use super::Color;
    pub const BACKGROUND_100: Color = Color::themed([1.0000, 1.0000, 1.0000, 1.0000], [0.0400, 0.0400, 0.0400, 1.0000]);
    pub const BACKGROUND_200: Color = Color::themed([0.9800, 0.9800, 0.9800, 1.0000], [0.0000, 0.0000, 0.0000, 1.0000]);
    pub const GRAY_100: Color = Color::themed([0.9500, 0.9500, 0.9500, 1.0000], [0.1000, 0.1000, 0.1000, 1.0000]);
    pub const GRAY_200: Color = Color::themed([0.9200, 0.9200, 0.9200, 1.0000], [0.1200, 0.1200, 0.1200, 1.0000]);
    pub const GRAY_300: Color = Color::themed([0.9000, 0.9000, 0.9000, 1.0000], [0.1600, 0.1600, 0.1600, 1.0000]);
    pub const GRAY_400: Color = Color::themed([0.9200, 0.9200, 0.9200, 1.0000], [0.1800, 0.1800, 0.1800, 1.0000]);
    pub const GRAY_500: Color = Color::themed([0.7900, 0.7900, 0.7900, 1.0000], [0.2700, 0.2700, 0.2700, 1.0000]);
    pub const GRAY_600: Color = Color::themed([0.6600, 0.6600, 0.6600, 1.0000], [0.5300, 0.5300, 0.5300, 1.0000]);
    pub const GRAY_700: Color = Color::themed([0.5600, 0.5600, 0.5600, 1.0000], [0.5600, 0.5600, 0.5600, 1.0000]);
    pub const GRAY_800: Color = Color::themed([0.4900, 0.4900, 0.4900, 1.0000], [0.4900, 0.4900, 0.4900, 1.0000]);
    pub const GRAY_900: Color = Color::themed([0.3000, 0.3000, 0.3000, 1.0000], [0.6300, 0.6300, 0.6300, 1.0000]);
    pub const GRAY_1000: Color = Color::themed([0.0900, 0.0900, 0.0900, 1.0000], [0.9300, 0.9300, 0.9300, 1.0000]);
    pub const BLUE_100: Color = Color::themed([0.9446, 0.9680, 0.9994, 1.0000], [0.0417, 0.0977, 0.2202, 1.0000]);
    pub const BLUE_200: Color = Color::themed([0.9229, 0.9559, 0.9987, 1.0000], [0.0437, 0.1295, 0.2737, 1.0000]);
    pub const BLUE_300: Color = Color::themed([0.8858, 0.9359, 0.9994, 1.0000], [0.0609, 0.1792, 0.3696, 1.0000]);
    pub const BLUE_400: Color = Color::themed([0.8140, 0.9036, 0.9990, 1.0000], [0.0564, 0.2081, 0.4402, 1.0000]);
    pub const BLUE_500: Color = Color::themed([0.6259, 0.7950, 0.9988, 1.0000], [0.0618, 0.2503, 0.5278, 1.0000]);
    pub const BLUE_600: Color = Color::themed([0.3946, 0.6735, 0.9991, 1.0000], [0.2343, 0.5546, 0.9798, 1.0000]);
    pub const BLUE_700: Color = Color::themed([0.1035, 0.4128, 0.9994, 1.0000], [0.1524, 0.4257, 0.9606, 1.0000]);
    pub const BLUE_800: Color = Color::themed([0.0027, 0.3411, 0.8929, 1.0000], [0.0476, 0.3483, 0.8743, 1.0000]);
    pub const BLUE_900: Color = Color::themed([0.0012, 0.3666, 0.9144, 1.0000], [0.3828, 0.6495, 0.9993, 1.0000]);
    pub const BLUE_1000: Color = Color::themed([0.0001, 0.1326, 0.3347, 1.0000], [0.9275, 0.9636, 0.9986, 1.0000]);
    pub const RED_100: Color = Color::themed([0.9990, 0.9351, 0.9385, 1.0000], [0.1822, 0.0513, 0.0678, 1.0000]);
    pub const RED_200: Color = Color::themed([0.9996, 0.9145, 0.9175, 1.0000], [0.2423, 0.0671, 0.0798, 1.0000]);
    pub const RED_300: Color = Color::themed([0.9990, 0.8945, 0.8970, 1.0000], [0.3343, 0.0862, 0.1006, 1.0000]);
    pub const RED_400: Color = Color::themed([0.9820, 0.8502, 0.8434, 1.0000], [0.3979, 0.1016, 0.1196, 1.0000]);
    pub const RED_500: Color = Color::themed([0.9852, 0.7091, 0.7100, 1.0000], [0.4880, 0.1314, 0.1402, 1.0000]);
    pub const RED_600: Color = Color::themed([0.9390, 0.4440, 0.4433, 1.0000], [0.8753, 0.2636, 0.2804, 1.0000]);
    pub const RED_700: Color = Color::themed([0.9070, 0.1980, 0.2463, 1.0000], [0.8697, 0.2730, 0.2861, 1.0000]);
    pub const RED_800: Color = Color::themed([0.8410, 0.1316, 0.1694, 1.0000], [0.8120, 0.1993, 0.2042, 1.0000]);
    pub const RED_900: Color = Color::themed([0.7767, 0.1296, 0.1567, 1.0000], [0.9589, 0.3904, 0.3937, 1.0000]);
    pub const RED_1000: Color = Color::themed([0.2509, 0.0164, 0.0530, 1.0000], [0.9992, 0.9168, 0.9301, 1.0000]);
    pub const AMBER_100: Color = Color::themed([0.9996, 0.9651, 0.8807, 1.0000], [0.1529, 0.0943, 0.0008, 1.0000]);
    pub const AMBER_200: Color = Color::themed([0.9999, 0.9581, 0.8284, 1.0000], [0.1960, 0.1048, 0.0000, 1.0000]);
    pub const AMBER_300: Color = Color::themed([0.9995, 0.9462, 0.7789, 1.0000], [0.2936, 0.1647, 0.0005, 1.0000]);
    pub const AMBER_400: Color = Color::themed([1.0000, 0.8703, 0.5127, 1.0000], [0.3324, 0.1960, 0.0005, 1.0000]);
    pub const AMBER_500: Color = Color::themed([0.9995, 0.7850, 0.3660, 1.0000], [0.4122, 0.2534, 0.0009, 1.0000]);
    pub const AMBER_600: Color = Color::themed([0.9797, 0.6691, 0.0104, 1.0000], [0.8834, 0.6185, 0.1197, 1.0000]);
    pub const AMBER_700: Color = Color::themed([0.9912, 0.6980, 0.0108, 1.0000], [0.9912, 0.6980, 0.0108, 1.0000]);
    pub const AMBER_800: Color = Color::themed([0.9772, 0.5989, 0.0073, 1.0000], [0.9772, 0.5989, 0.0073, 1.0000]);
    pub const AMBER_900: Color = Color::themed([0.6202, 0.3212, 0.0005, 1.0000], [0.9772, 0.5989, 0.0073, 1.0000]);
    pub const AMBER_1000: Color = Color::themed([0.3089, 0.1159, 0.0004, 1.0000], [0.9994, 0.9533, 0.8477, 1.0000]);
    pub const GREEN_100: Color = Color::themed([0.9361, 0.9889, 0.9289, 1.0000], [0.0296, 0.1448, 0.0464, 1.0000]);
    pub const GREEN_200: Color = Color::themed([0.9161, 0.9862, 0.9116, 1.0000], [0.0332, 0.1915, 0.0638, 1.0000]);
    pub const GREEN_300: Color = Color::themed([0.8557, 0.9748, 0.8338, 1.0000], [0.0551, 0.2214, 0.0787, 1.0000]);
    pub const GREEN_400: Color = Color::themed([0.7739, 0.9543, 0.7579, 1.0000], [0.0988, 0.2716, 0.1072, 1.0000]);
    pub const GREEN_500: Color = Color::themed([0.6100, 0.9128, 0.5894, 1.0000], [0.1293, 0.3973, 0.1395, 1.0000]);
    pub const GREEN_600: Color = Color::themed([0.4756, 0.8691, 0.4331, 1.0000], [0.2419, 0.5754, 0.2370, 1.0000]);
    pub const GREEN_700: Color = Color::themed([0.3278, 0.6530, 0.3297, 1.0000], [0.2808, 0.6641, 0.2902, 1.0000]);
    pub const GREEN_800: Color = Color::themed([0.2863, 0.5592, 0.2898, 1.0000], [0.2362, 0.5712, 0.2484, 1.0000]);
    pub const GREEN_900: Color = Color::themed([0.2233, 0.4845, 0.2311, 1.0000], [0.3442, 0.7817, 0.3752, 1.0000]);
    pub const GREEN_1000: Color = Color::themed([0.0012, 0.2214, 0.0230, 1.0000], [0.8783, 0.9999, 0.9006, 1.0000]);
    pub const TEAL_100: Color = Color::themed([0.8950, 0.9997, 0.9851, 1.0000], [0.0011, 0.1323, 0.1073, 1.0000]);
    pub const TEAL_200: Color = Color::themed([0.8919, 0.9904, 0.9667, 1.0000], [0.0006, 0.1642, 0.1350, 1.0000]);
    pub const TEAL_300: Color = Color::themed([0.8356, 0.9727, 0.9437, 1.0000], [0.0011, 0.2360, 0.2036, 1.0000]);
    pub const TEAL_400: Color = Color::themed([0.7523, 0.9627, 0.9260, 1.0000], [0.0173, 0.2456, 0.2106, 1.0000]);
    pub const TEAL_500: Color = Color::themed([0.5107, 0.9301, 0.8600, 1.0000], [0.0034, 0.3788, 0.3303, 1.0000]);
    pub const TEAL_600: Color = Color::themed([0.3542, 0.8776, 0.7735, 1.0000], [0.0096, 0.6064, 0.5278, 1.0000]);
    pub const TEAL_700: Color = Color::themed([0.0060, 0.6629, 0.5894, 1.0000], [0.1819, 0.6534, 0.5863, 1.0000]);
    pub const TEAL_800: Color = Color::themed([0.0103, 0.5623, 0.4975, 1.0000], [0.0103, 0.5623, 0.4975, 1.0000]);
    pub const TEAL_900: Color = Color::themed([0.0060, 0.4893, 0.4387, 1.0000], [0.0799, 0.7959, 0.7166, 1.0000]);
    pub const TEAL_1000: Color = Color::themed([0.0014, 0.2435, 0.2068, 1.0000], [0.8390, 0.9996, 0.9611, 1.0000]);
    pub const PURPLE_100: Color = Color::themed([0.9719, 0.9409, 0.9999, 1.0000], [0.1476, 0.0539, 0.1914, 1.0000]);
    pub const PURPLE_200: Color = Color::themed([0.9701, 0.9435, 0.9997, 1.0000], [0.1856, 0.0758, 0.2486, 1.0000]);
    pub const PURPLE_300: Color = Color::themed([0.9536, 0.9106, 0.9996, 1.0000], [0.2573, 0.1068, 0.3554, 1.0000]);
    pub const PURPLE_400: Color = Color::themed([0.9332, 0.8530, 0.9992, 1.0000], [0.3046, 0.1160, 0.4459, 1.0000]);
    pub const PURPLE_500: Color = Color::themed([0.8396, 0.6626, 0.9993, 1.0000], [0.3623, 0.1490, 0.5435, 1.0000]);
    pub const PURPLE_600: Color = Color::themed([0.7459, 0.4895, 0.9995, 1.0000], [0.5387, 0.2698, 0.8068, 1.0000]);
    pub const PURPLE_700: Color = Color::themed([0.5740, 0.0049, 0.9365, 1.0000], [0.5385, 0.2705, 0.8060, 1.0000]);
    pub const PURPLE_800: Color = Color::themed([0.4755, 0.0023, 0.7875, 1.0000], [0.4534, 0.1912, 0.7047, 1.0000]);
    pub const PURPLE_900: Color = Color::themed([0.4476, 0.0017, 0.7695, 1.0000], [0.7235, 0.4642, 0.9554, 1.0000]);
    pub const PURPLE_1000: Color = Color::themed([0.1641, 0.0005, 0.2933, 1.0000], [0.9730, 0.9286, 0.9991, 1.0000]);
    pub const PINK_100: Color = Color::themed([0.9999, 0.9125, 0.9634, 1.0000], [0.1769, 0.0602, 0.1147, 1.0000]);
    pub const PINK_200: Color = Color::themed([0.9998, 0.9155, 0.9496, 1.0000], [0.2371, 0.0658, 0.1441, 1.0000]);
    pub const PINK_300: Color = Color::themed([0.9991, 0.8792, 0.9212, 1.0000], [0.3114, 0.0881, 0.1949, 1.0000]);
    pub const PINK_400: Color = Color::themed([0.9858, 0.8330, 0.8802, 1.0000], [0.3338, 0.0809, 0.2020, 1.0000]);
    pub const PINK_500: Color = Color::themed([0.9485, 0.7134, 0.7978, 1.0000], [0.4213, 0.0850, 0.2433, 1.0000]);
    pub const PINK_600: Color = Color::themed([0.9129, 0.5207, 0.6536, 1.0000], [0.6673, 0.1116, 0.3353, 1.0000]);
    pub const PINK_700: Color = Color::themed([0.8736, 0.2465, 0.5067, 1.0000], [0.8695, 0.2545, 0.5072, 1.0000]);
    pub const PINK_800: Color = Color::themed([0.8200, 0.1927, 0.4311, 1.0000], [0.8306, 0.1650, 0.4285, 1.0000]);
    pub const PINK_900: Color = Color::themed([0.7035, 0.1744, 0.3828, 1.0000], [0.9412, 0.3588, 0.5513, 1.0000]);
    pub const PINK_1000: Color = Color::themed([0.2478, 0.0437, 0.1352, 1.0000], [0.9992, 0.9156, 0.9545, 1.0000]);
    pub const GRAY_ALPHA_100: Color = Color::themed([0.0000, 0.0000, 0.0000, 0.0510], [1.0000, 1.0000, 1.0000, 0.0588]);
    pub const GRAY_ALPHA_200: Color = Color::themed([0.0000, 0.0000, 0.0000, 0.0784], [1.0000, 1.0000, 1.0000, 0.0902]);
    pub const GRAY_ALPHA_300: Color = Color::themed([0.0000, 0.0000, 0.0000, 0.1020], [1.0000, 1.0000, 1.0000, 0.1294]);
    pub const GRAY_ALPHA_400: Color = Color::themed([0.0000, 0.0000, 0.0000, 0.0784], [1.0000, 1.0000, 1.0000, 0.1412]);
    pub const GRAY_ALPHA_500: Color = Color::themed([0.0000, 0.0000, 0.0000, 0.2118], [1.0000, 1.0000, 1.0000, 0.2392]);
    pub const GRAY_ALPHA_600: Color = Color::themed([0.0000, 0.0000, 0.0000, 0.3412], [1.0000, 1.0000, 1.0000, 0.5098]);
    pub const GRAY_ALPHA_700: Color = Color::themed([0.0000, 0.0000, 0.0000, 0.4392], [1.0000, 1.0000, 1.0000, 0.5412]);
    pub const GRAY_ALPHA_800: Color = Color::themed([0.0000, 0.0000, 0.0000, 0.5098], [1.0000, 1.0000, 1.0000, 0.4706]);
    pub const GRAY_ALPHA_900: Color = Color::themed([0.0000, 0.0000, 0.0000, 0.7020], [1.0000, 1.0000, 1.0000, 0.6118]);
    pub const GRAY_ALPHA_1000: Color = Color::themed([0.0000, 0.0000, 0.0000, 0.9098], [1.0000, 1.0000, 1.0000, 0.9216]);
    /// `--geist-foreground`: black in the light theme, white in the dark.
    pub const GEIST_FOREGROUND: Color = Color::themed([0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]);
    /// `--geist-background`: white in the light theme, black in the dark.
    pub const GEIST_BACKGROUND: Color = Color::themed([1.0, 1.0, 1.0, 1.0], [0.0, 0.0, 0.0, 1.0]);
}

/// What a colour says. Every hue has one job across the whole app, so a colour never means two
/// things on one screen:
///
/// - Green, amber and red are states, and nothing else: healthy, a warning, an error.
/// - Blue is information (an informational alert, something worth knowing such as space Mole can
///   free), and Geist's accent on a control that is on.
/// - Purple, pink and teal are the kinds in a breakdown (`kind`), and nothing else.
/// - Everything that is data is gray: a chart's line, a meter's lit ticks, something at work.
///
/// A reading in its normal range is not news, so its dot is a quiet gray; green is kept for a
/// real all-clear.
pub mod role {
    use super::{ds, Color};
    /// A healthy state worth saying: no alerts, a listener only this Mac can reach, a job done.
    pub const HEALTHY: Color = ds::GREEN_700;
    /// A warning (Geist's amber badge and gauge).
    pub const WARNING: Color = ds::AMBER_700;
    /// An error: Geist's gauge, error button and dark badge all use red 800.
    pub const ERROR: Color = ds::RED_800;
    /// Information.
    pub const INFO: Color = ds::BLUE_700;
    /// Nothing to report: a reading in its normal range, idle, waiting, unknown (Geist's queued
    /// gray).
    pub const QUIET: Color = ds::GRAY_500;
    /// Something at work, with no judgement in it: a transfer, an agent running, power on a port.
    pub const LIVE: Color = ds::GRAY_1000;
    /// A reading's line in its normal range.
    pub const LINE: Color = ds::GRAY_1000;
    /// A meter's lit ticks in its normal range: neutral, as Geist's progress bar is by default.
    pub const METER: Color = ds::GRAY_1000;
}

/// A state's mark: its dot or badge.
pub fn severity_color(s: Severity) -> Color {
    match s {
        Severity::Good => role::HEALTHY,
        Severity::Info => role::INFO,
        Severity::Warning => role::WARNING,
        Severity::Serious | Severity::Critical => role::ERROR,
    }
}

/// A state's words, when they are written in its colour: Geist's text step of the same hue.
pub fn severity_text(s: Severity) -> Color {
    match s {
        Severity::Good => ds::GREEN_900,
        Severity::Info => ds::BLUE_900,
        Severity::Warning => ds::AMBER_900,
        Severity::Serious | Severity::Critical => ds::RED_900,
    }
}

pub fn pressure_severity(p: MemoryPressure) -> Severity {
    match p {
        MemoryPressure::Normal => Severity::Good,
        MemoryPressure::Warning => Severity::Warning,
        MemoryPressure::Critical => Severity::Critical,
    }
}

/// The lines of a chart that draws two (all disk traffic and the reading in it; all network
/// traffic and the downloading in it): data, so gray, told apart by how light they are. The
/// label says which is which.
pub mod series {
    use super::{ds, Color};
    /// The whole, or a chart's only line.
    pub const ONE: Color = super::role::LINE;
    /// The part drawn over it.
    pub const TWO: Color = ds::GRAY_600;
}

/// The kinds in a breakdown (memory, a disk, the battery's use), in order: the three hues no state
/// or data uses, then gray for what can be handed back and a border's gray for what is free, just
/// darker than a meter's empty track.
pub mod kind {
    use super::{ds, Color};
    pub const FIRST: Color = ds::PURPLE_700;
    pub const SECOND: Color = ds::PINK_700;
    pub const THIRD: Color = ds::TEAL_700;
    pub const RECLAIMABLE: Color = ds::GRAY_600;
    pub const FREE: Color = ds::GRAY_400;
}

/// Icons, at Geist's size and stroke (`--geist-icon-size`, its 1.5-point line).
pub mod icon {
    /// Every icon's box, Geist's 16 points.
    pub const SIZE: f64 = 16.0;
    /// An icon inside a badge or beside small text (`size-3.5`).
    pub const SMALL: f64 = 14.0;
    /// The line of an icon drawn `SIZE` across.
    pub const STROKE: f64 = 1.5;
}

/// The two Geist typefaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Sans,
    Mono,
}

/// Which group of Geist's type classes a style is from; it decides what `strong` does, and
/// whether figures are tabular. `Figure` is a heading set as a number (see `Typo::figure`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Heading,
    Figure,
    Button,
    Label,
    Copy,
}

/// One of Geist's type classes: a typeface, size, line height, weight and letter spacing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Typo {
    pub family: Family,
    pub kind: Kind,
    pub size: f64,
    /// The line it sits in, as Geist's `line-height`; text is centred in it as CSS centres it.
    pub line: f64,
    /// The `wght` axis of the variable face: 400, 500, 550, 600 or 700.
    pub weight: u16,
    /// Letter spacing in points (`letter-spacing`), negative on headings.
    pub tracking: f64,
}

/// What tells two styles apart for anything cached per style.
pub type TypoKey = (Family, Kind, u64, u16, u64);

const fn style(family: Family, kind: Kind, size: f64, line: f64, weight: u16, tracking: f64) -> Typo {
    Typo { family, kind, size, line, weight, tracking }
}
const fn heading(size: f64, line: f64, tracking: f64) -> Typo {
    style(Family::Sans, Kind::Heading, size, line, 600, tracking)
}
const fn label(size: f64, line: f64) -> Typo {
    style(Family::Sans, Kind::Label, size, line, 400, 0.0)
}
const fn copy(size: f64, line: f64) -> Typo {
    style(Family::Sans, Kind::Copy, size, line, 400, 0.0)
}

// The full set of classes is kept, like the colour scales, so a piece of the interface takes the
// class that fits it.
#[allow(dead_code)]
impl Typo {
    pub const HEADING_72: Typo = heading(72.0, 72.0, -4.32);
    pub const HEADING_64: Typo = heading(64.0, 64.0, -3.84);
    pub const HEADING_56: Typo = heading(56.0, 56.0, -3.36);
    pub const HEADING_48: Typo = heading(48.0, 56.0, -2.88);
    pub const HEADING_40: Typo = heading(40.0, 48.0, -2.4);
    pub const HEADING_32: Typo = heading(32.0, 40.0, -1.28);
    pub const HEADING_24: Typo = heading(24.0, 32.0, -0.96);
    pub const HEADING_20: Typo = heading(20.0, 26.0, -0.4);
    pub const HEADING_16: Typo = heading(16.0, 24.0, -0.32);
    pub const HEADING_14: Typo = heading(14.0, 20.0, -0.28);

    pub const BUTTON_16: Typo = style(Family::Sans, Kind::Button, 16.0, 20.0, 500, 0.0);
    pub const BUTTON_14: Typo = style(Family::Sans, Kind::Button, 14.0, 20.0, 500, 0.0);
    /// Only inside a field.
    pub const BUTTON_12: Typo = style(Family::Sans, Kind::Button, 12.0, 16.0, 500, 0.0);

    pub const LABEL_20: Typo = label(20.0, 32.0);
    pub const LABEL_18: Typo = label(18.0, 20.0);
    pub const LABEL_16: Typo = label(16.0, 20.0);
    /// Geist's most common label, the one menus use.
    pub const LABEL_14: Typo = label(14.0, 20.0);
    pub const LABEL_14_MONO: Typo = style(Family::Mono, Kind::Label, 14.0, 20.0, 400, 0.0);
    pub const LABEL_13: Typo = label(13.0, 16.0);
    pub const LABEL_13_MONO: Typo = style(Family::Mono, Kind::Label, 13.0, 20.0, 400, 0.0);
    pub const LABEL_12: Typo = label(12.0, 16.0);
    pub const LABEL_12_MONO: Typo = style(Family::Mono, Kind::Label, 12.0, 16.0, 400, 0.0);

    pub const COPY_24: Typo = copy(24.0, 36.0);
    pub const COPY_20: Typo = copy(20.0, 36.0);
    pub const COPY_18: Typo = copy(18.0, 28.0);
    pub const COPY_16: Typo = copy(16.0, 24.0);
    /// Geist's most common body text.
    pub const COPY_14: Typo = copy(14.0, 20.0);
    pub const COPY_14_MONO: Typo = style(Family::Mono, Kind::Copy, 14.0, 20.0, 400, 0.0);
    pub const COPY_13: Typo = copy(13.0, 18.0);
    pub const COPY_13_MONO: Typo = style(Family::Mono, Kind::Copy, 13.0, 18.0, 400, 0.0);

    /// Geist's Strong modifier: a label goes to 500, copy to 550, a heading down to 500 (a
    /// heading's Strong is its quieter subtitle, drawn in gray 900).
    pub const fn strong(self) -> Typo {
        let weight = match self.kind {
            Kind::Copy => 550,
            Kind::Label | Kind::Heading => 500,
            Kind::Figure | Kind::Button => self.weight,
        };
        Typo { weight, ..self }
    }

    /// A heading class set as a number (a page's hero figure, a tile's, a stat's): its size, line
    /// height and weight, without its negative letter spacing and with tabular figures. Geist's
    /// heading spacing tightens words; digits and a decimal point collide under it (at
    /// `heading-48`, −0.06 em ran "57.79%" together), and a live number must not shift as it
    /// changes.
    pub const fn figure(self) -> Typo {
        Typo { kind: Kind::Figure, tracking: 0.0, ..self }
    }

    /// The next heading class down, for a headline that must shrink to fit; None at the smallest.
    pub fn smaller_heading(self) -> Option<Typo> {
        const STEPS: [Typo; 10] = [
            Typo::HEADING_72, Typo::HEADING_64, Typo::HEADING_56, Typo::HEADING_48, Typo::HEADING_40,
            Typo::HEADING_32, Typo::HEADING_24, Typo::HEADING_20, Typo::HEADING_16, Typo::HEADING_14,
        ];
        let i = STEPS.iter().position(|t| t.size == self.size && self.kind == Kind::Heading)?;
        STEPS.get(i + 1).map(|t| Typo { weight: self.weight, ..*t })
    }

    pub fn key(self) -> TypoKey {
        (self.family, self.kind, self.size.to_bits(), self.weight, self.tracking.to_bits())
    }
}

/// Geist's materials: a surface's radius, its border, and how far it lifts off the page.
pub mod material {
    use super::{ds, Color};
    /// `material-base` and `material-small`: everyday surfaces, and the radius of a button, a
    /// field and a switch (`rounded-md`).
    pub const BASE_RADIUS: f64 = 6.0;
    /// `material-medium` and `-large`, menus and modals.
    pub const MEDIUM_RADIUS: f64 = 12.0;
    /// The selected option inside a switch.
    pub const SWITCH_OPTION_RADIUS: f64 = 4.0;
    /// `--ds-shadow-border-base`: the one-point ring every material is drawn with.
    pub const BORDER: Color = Color::themed([0.0, 0.0, 0.0, 20.0 / 255.0], [1.0, 1.0, 1.0, 37.0 / 255.0]);
    /// `--ds-shadow-background-border`: a second ring, just outside the first, in the page's
    /// darkest shade, so the edge reads against any background.
    pub const OUTER_BORDER: Color = ds::BACKGROUND_200;
    /// A divider inside a surface, and the line between parts of the window.
    pub const DIVIDER: Color = ds::GRAY_ALPHA_400;
    /// The layers of `--ds-shadow-menu` after its rings: (offset y, blur, spread, alpha of black).
    pub const MENU_SHADOW: [(f64, f64, f64, f64); 3] = [(1.0, 1.0, 0.0, 0.02), (4.0, 8.0, -4.0, 0.04), (16.0, 24.0, -8.0, 0.06)];
    /// The layers of `--ds-shadow-tooltip` after its rings.
    pub const TIP_SHADOW: [(f64, f64, f64, f64); 2] = [(1.0, 1.0, 0.0, 0.02), (4.0, 8.0, 0.0, 0.04)];
}

/// Heights and spacing, on Geist's 4-point grid (`--geist-space`).
pub mod size {
    /// `--geist-space`.
    pub const UNIT: f64 = 4.0;
    /// A tiny button (icon only) and a small badge: `h-6`.
    pub const TINY: f64 = 24.0;
    /// `--ds-size-small`: a small button, field or switch.
    pub const SMALL: f64 = 32.0;
    /// `--ds-size-medium`: the default button, field and switch.
    pub const MEDIUM: f64 = 36.0;
    /// `--geist-gap-quarter`.
    pub const GAP_QUARTER: f64 = 8.0;
    /// `--geist-gap-half`.
    pub const GAP_HALF: f64 = 12.0;
    /// `--geist-gap`.
    pub const GAP: f64 = 24.0;
    /// `--geist-gap-double`.
    pub const GAP_DOUBLE: f64 = 40.0;
}

/// How Velm lays out a page, in Geist's units.
pub mod metrics {
    use super::size;
    /// Inside a card (`p-6` on Geist's own cards).
    pub const CARD_PADDING: f64 = size::GAP;
    /// Between cards.
    pub const GAP: f64 = size::GAP_HALF;
    /// The page's left and right margin, shared by titles and cards.
    pub const PAGE_MARGIN: f64 = size::GAP;
    /// From the top of a page to its first block: the title row and the space under it.
    pub const HEADER_H: f64 = size::SMALL + size::GAP_HALF * 2.0;
    /// A row of a page's table (`--geist-space-medium`), and the step from one row to the next.
    pub const LIST_ROW: f64 = size::MEDIUM;
    pub const LIST_PITCH: f64 = size::MEDIUM + size::UNIT;
    /// Between one block of a page (a sentence, a table) and the next.
    pub const SECTION_GAP: f64 = size::UNIT * 8.0;
    /// Under a page's headline chart, before the tables.
    pub const LEAD_GAP: f64 = size::UNIT * 12.0;
    /// Between two columns of tables, and the least width each needs to stand side by side.
    pub const COLUMN_SPACE: f64 = size::UNIT * 12.0;
    pub const MIN_COLUMN: f64 = 380.0;
}

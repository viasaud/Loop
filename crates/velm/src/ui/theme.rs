//! The palette, type sizes and measures. Nothing outside this file names a colour by its value.
//!
//! - Shade: the neutrals the interface is built from. Surfaces, hairlines, text.
//! - Series: which line is which within one chart, handed out in a fixed order.
//! - Status: what state something is in. Green, amber, orange, red, and nothing else uses them.

use objc2::rc::Retained;
use objc2_app_kit::NSColor;
use velm_core::insights::Severity;
use velm_core::models::MemoryPressure;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Color {
    pub const fn hex(v: u32) -> Color {
        Color {
            r: ((v >> 16) & 0xff) as f64 / 255.0,
            g: ((v >> 8) & 0xff) as f64 / 255.0,
            b: (v & 0xff) as f64 / 255.0,
            a: 1.0,
        }
    }
    pub const fn rgba(r: f64, g: f64, b: f64, a: f64) -> Color {
        Color { r, g, b, a }
    }
    pub const BLACK: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);

    pub fn alpha(self, a: f64) -> Color {
        Color { a: self.a * a, ..self }
    }
    pub fn ns(self) -> Retained<NSColor> {
        NSColor::colorWithSRGBRed_green_blue_alpha(self.r, self.g, self.b, self.a)
    }
}

/// The palette is Vesper's (github.com/raunofreiberg/vesper): near-black surfaces, white text
/// over two greys, and three accents — mint, peach and coral.
///
/// The shades of black the interface is built from. All opaque, each step clearly apart from the
/// next. Hierarchy comes from these steps and from hairlines; colour is kept for data.
pub mod shade {
    use super::Color;
    /// The window and the sidebar.
    pub const BASE: Color = Color::hex(0x101010);
    /// Cards and panels.
    pub const CARD: Color = Color::hex(0x161616);
    /// Control tracks and hovered rows.
    pub const RAISED: Color = Color::hex(0x1c1c1c);
    /// Under the pointer: a step up from a card that can actually be seen.
    pub const HOVER: Color = Color::hex(0x232323);
    /// Selected rows, the active segment, buttons.
    pub const SELECTED: Color = Color::hex(0x282828);
    pub const KEY_HOVER: Color = Color::hex(0x343434);
    pub const KEY_PRESSED: Color = Color::hex(0x3a3a3a);
    pub const KEY_EDGE: Color = Color::hex(0x424242);
    /// A sidebar row held down: between the hover tint and the selection.
    pub const ROW_PRESSED: Color = Color::hex(0x262626);
    pub const SWITCH_TRACK: Color = Color::hex(0x343434);
    pub const SWITCH_EDGE: Color = Color::hex(0x505050);
    /// Hairline borders and rules.
    pub const LINE: Color = Color::hex(0x282828);
    pub const LINE_STRONG: Color = Color::hex(0x343434);
    /// Meter tracks.
    pub const TRACK: Color = Color::hex(0x282828);
    /// Primary text.
    pub const TEXT: Color = Color::hex(0xffffff);
    /// Labels and secondary figures. 7:1 on a card.
    pub const TEXT2: Color = Color::hex(0xa0a0a0);
    /// Captions and axis labels. The least contrast any text may have.
    pub const TEXT3: Color = Color::hex(0x7e7e7e);
}

/// The colours a chart hands to its lines, in this fixed order: Vesper's three accents. No
/// reading owns a colour: colour tells lines apart within a chart, and the label says which
/// reading it is.
pub mod series {
    use super::Color;
    /// Peach, Vesper's main accent.
    pub const ONE: Color = Color::hex(0xffc799);
    /// Mint.
    pub const TWO: Color = Color::hex(0x99ffe4);
    /// Coral.
    pub const THREE: Color = Color::hex(0xff8080);
    /// A line drawn over a mint one, its share of the total.
    pub const OVER: Color = ONE;
}

/// The memory breakdown: the series colours for the three kinds of memory truly in use, grey
/// for what can be handed back.
pub mod memory_hue {
    use super::Color;
    pub const APP: Color = super::series::ONE;
    pub const WIRED: Color = super::series::TWO;
    pub const COMPRESSED: Color = super::series::THREE;
    pub const CACHED: Color = Color::hex(0x7e7e7e);
    /// Free memory's ticks: lit, but quieter than cached.
    pub const FREE: Color = Color::hex(0x505050);
}

/// What state something is in, always beside a word that says it: Vesper's mint for fine, its
/// peach for a warning, its coral for trouble, and between those two a step for serious.
pub mod status {
    use super::Color;
    pub const GOOD: Color = Color::hex(0x99ffe4);
    pub const WARNING: Color = Color::hex(0xffc799);
    pub const SERIOUS: Color = Color::hex(0xffa38c);
    pub const CRITICAL: Color = Color::hex(0xff8080);
}

pub fn severity_color(s: Severity) -> Color {
    match s {
        Severity::Good => status::GOOD,
        Severity::Info => shade::TEXT2,
        Severity::Warning => status::WARNING,
        Severity::Serious => status::SERIOUS,
        Severity::Critical => status::CRITICAL,
    }
}

pub fn severity_symbol(s: Severity) -> &'static str {
    match s {
        Severity::Good => "checkmark.circle.fill",
        Severity::Info => "info.circle.fill",
        Severity::Warning => "exclamationmark.triangle.fill",
        Severity::Serious => "exclamationmark.octagon.fill",
        Severity::Critical => "xmark.octagon.fill",
    }
}

pub fn pressure_severity(p: MemoryPressure) -> Severity {
    match p {
        MemoryPressure::Normal => Severity::Good,
        MemoryPressure::Warning => Severity::Warning,
        MemoryPressure::Critical => Severity::Critical,
    }
}

/// Font weights Victor Mono has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Light,
    Regular,
    Medium,
    Semibold,
    Bold,
}

/// A size and weight: the seven sizes, no half steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Typo {
    pub size: f64,
    pub weight: Weight,
}

impl Typo {
    /// The headline figure of a minimal page, large and light.
    pub const DISPLAY: Typo = Typo { size: 56.0, weight: Weight::Light };
    /// The one big figure on a page.
    pub const HERO: Typo = Typo { size: 28.0, weight: Weight::Medium };
    pub const TITLE: Typo = Typo { size: 20.0, weight: Weight::Semibold };
    /// A tile's figure.
    pub const TILE: Typo = Typo { size: 20.0, weight: Weight::Medium };
    /// Every supporting figure, everywhere.
    pub const VALUE: Typo = Typo { size: 17.0, weight: Weight::Medium };
    pub const HEADING: Typo = Typo { size: 13.0, weight: Weight::Semibold };
    /// Names in lists and the sidebar.
    pub const ROW: Typo = Typo { size: 13.0, weight: Weight::Regular };
    pub const BODY: Typo = Typo { size: 12.0, weight: Weight::Regular };
    pub const BODY_STRONG: Typo = Typo { size: 12.0, weight: Weight::Medium };
    pub const CAPTION: Typo = Typo { size: 11.0, weight: Weight::Regular };
    pub const CAPTION_STRONG: Typo = Typo { size: 11.0, weight: Weight::Medium };
    pub const fn new(size: f64, weight: Weight) -> Typo {
        Typo { size, weight }
    }
}

pub mod metrics {
    pub const CARD_RADIUS: f64 = 14.0;
    pub const INNER_RADIUS: f64 = 10.0;
    pub const CONTROL_RADIUS: f64 = 7.0;
    pub const CHIP_RADIUS: f64 = 5.0;
    pub const CARD_PADDING: f64 = 18.0;
    /// Between cards.
    pub const GAP: f64 = 12.0;
    /// Every list row, in every card.
    pub const ROW_HEIGHT: f64 = 32.0;
    pub const CONTROL_HEIGHT: f64 = 28.0;
    /// The page's left and right margin, shared by titles and cards.
    pub const PAGE_MARGIN: f64 = 22.0;
    /// From the top of a page to its first block: the title row and the space under it.
    pub const HEADER_H: f64 = 40.0;
    /// A row of a page's table, and the step from one row to the next.
    pub const LIST_ROW: f64 = 36.0;
    pub const LIST_PITCH: f64 = 38.0;
    /// Between one block of a page (a sentence, a table) and the next.
    pub const SECTION_GAP: f64 = 30.0;
    /// Under a page's headline chart, before the tables.
    pub const LEAD_GAP: f64 = 44.0;
    /// Between two columns of tables, and the least width each needs to stand side by side.
    pub const COLUMN_SPACE: f64 = 56.0;
    pub const MIN_COLUMN: f64 = 380.0;
}

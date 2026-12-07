//! Velm's look: the Velm color palette (dark only) on Geist's type, sizes, radii and materials.
//! Only the colours are Velm's own; everything else here is a Geist token under Geist's own name
//! (vercel.com/geist, with values from vercel.com's stylesheets). Nothing outside this file names
//! a colour or a size by its value.
//!
//! - `palette`: the colours. Eleven grays from the page's darkest to white, three state accents (mint, yellow, red) and six accents for a breakdown's parts.
//!   Each gray has a job: 0 the page, 1 the sidebar and cards, 2 raised surfaces and inputs,
//!   3 hover, 4 selected, lines and a meter's empty track, 5 a stronger line and a switch's
//!   track, 6 a switch's edge and faint marks, 8 disabled and tertiary text, 9 secondary text
//!   and icons, 10 primary text. Text on an accent fill is gray 0.
//! - `Typo`: the type classes, `heading-*`, `label-*`, `copy-*` and `button-*`.
//! - `text`: Velm's type system, the roles a page's text takes (title, section, body and so on).
//! - `material`: surfaces, each a radius, a border and a shadow.
//! - `depth`: how a control is raised off the page or sunk into it.
//! - `size`: control heights and Geist's 4-point spacing.
//! - `role`: what a colour means, one meaning per accent across the whole app. Gray is the
//!   interface; mint, yellow and red are states, and every chart, meter and figure is drawn in the
//!   state of its reading, never in a colour of its own subject.

use objc2::rc::Retained;
use objc2_app_kit::NSColor;
use velm_core::insights::Severity;
use velm_core::models::MemoryPressure;

/// A colour as Display P3 components (red, green, blue, alpha).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color([f64; 4]);

impl Color {
    /// Display P3 components.
    pub const fn rgba(r: f64, g: f64, b: f64, a: f64) -> Color {
        Color([r, g, b, a])
    }
    pub const BLACK: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);

    pub const fn alpha(self, a: f64) -> Color {
        Color([self.0[0], self.0[1], self.0[2], self.0[3] * a])
    }
    /// The colour `t` of the way from this one to `to`.
    pub const fn mix(self, to: Color, t: f64) -> Color {
        if t <= 0.0 {
            return self;
        }
        if t >= 1.0 {
            return to;
        }
        let (a, b) = (self.0, to.0);
        Color([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t])
    }

    pub fn components(self) -> [f64; 4] {
        self.0
    }
    pub fn is_clear(self) -> bool {
        self.0[3] <= 0.0
    }
    pub fn ns(self) -> Retained<NSColor> {
        let [r, g, b, a] = self.0;
        NSColor::colorWithDisplayP3Red_green_blue_alpha(r, g, b, a)
    }
}

/// The Velm color palette, as Display P3 components converted from the sRGB hex values noted on
/// each line (the grays are the same number in both spaces). Velm paints into Display P3
/// surfaces. Grays run from the darkest to white.
pub mod palette {
    // Every step is kept, used or not, so a gray is chosen by its job.
    #![allow(dead_code)]
    use super::Color;
    pub const GRAY_0: Color = Color::rgba(0.0627, 0.0627, 0.0627, 1.0); // #101010
    pub const GRAY_1: Color = Color::rgba(0.0863, 0.0863, 0.0863, 1.0); // #161616
    pub const GRAY_2: Color = Color::rgba(0.1098, 0.1098, 0.1098, 1.0); // #1c1c1c
    pub const GRAY_3: Color = Color::rgba(0.1373, 0.1373, 0.1373, 1.0); // #232323
    pub const GRAY_4: Color = Color::rgba(0.1569, 0.1569, 0.1569, 1.0); // #282828
    pub const GRAY_5: Color = Color::rgba(0.2039, 0.2039, 0.2039, 1.0); // #343434
    pub const GRAY_6: Color = Color::rgba(0.3137, 0.3137, 0.3137, 1.0); // #505050
    pub const GRAY_7: Color = Color::rgba(0.4000, 0.4000, 0.4000, 1.0); // #666666
    pub const GRAY_8: Color = Color::rgba(0.4941, 0.4941, 0.4941, 1.0); // #7e7e7e
    pub const GRAY_9: Color = Color::rgba(0.6275, 0.6275, 0.6275, 1.0); // #a0a0a0
    pub const GRAY_10: Color = Color::rgba(1.0000, 1.0000, 1.0000, 1.0); // #ffffff
    pub const RED: Color = Color::rgba(0.9362, 0.5290, 0.5161, 1.0); // #ff8080
    pub const YELLOW: Color = Color::rgba(0.9867, 0.9243, 0.6400, 1.0); // #ffeb99
    pub const PEACH: Color = Color::rgba(0.9658, 0.7890, 0.6249, 1.0); // #ffc799
    pub const VIOLET: Color = Color::rgba(0.7120, 0.6050, 0.9740, 1.0); // #bb99ff
    pub const SKY: Color = Color::rgba(0.6579, 0.8595, 0.9858, 1.0); // #99ddff
    pub const PINK: Color = Color::rgba(0.9449, 0.6190, 0.8534, 1.0); // #ff99dd
    pub const BLUE: Color = Color::rgba(0.6197, 0.6989, 0.9770, 1.0); // #99b3ff
    pub const CORAL: Color = Color::rgba(0.9489, 0.6556, 0.5679, 1.0); // #ffa38c
    pub const MINT: Color = Color::rgba(0.6941, 0.9900, 0.8983, 1.0); // #99ffe4

    /// The colours of a breakdown's parts, in order, the same in every breakdown: what makes up a
    /// whole is told apart by these, which no state uses. Only free space stays gray.
    pub const PARTS: [Color; 6] = [SKY, VIOLET, PEACH, PINK, BLUE, CORAL];

    /// An accent at 8% (`#15` alpha) over the surface behind it: a wash, a subtle badge's fill.
    pub const fn tint(accent: Color) -> Color {
        accent.alpha(0x15 as f64 / 255.0)
    }
    /// Selected text's highlight: white at 15% (`#25` alpha).
    pub const SELECTION: Color = Color::rgba(1.0, 1.0, 1.0, 0x25 as f64 / 255.0);
}

/// What a colour says. Every accent has one meaning across the whole app, so a colour never means
/// two things on one screen:
///
/// - Gray is the interface: text, borders, a meter's empty track, an axis, and anything idle,
///   waiting or unknown. A neutral note (`INFO`) is in the interface's strongest ink.
/// - A reading's colour is its state: a chart's lines and the wash under them, a meter's lit
///   ticks and a page's big figure (`HEALTHY_HUE` while healthy). The sidebar around the pages
///   is gray.
/// - A breakdown's parts are told apart by the six other accents (`palette::PARTS`), in the same
///   order in every breakdown; only free space is gray, like a meter's empty track.
/// - Yellow and red are states, a warning and an error, and take over where a reading passes its
///   thresholds. Mint is the healthy state, and the interface's accent (`ACCENT`): what is on or
///   chosen in a control.
/// - A reading of the Mac's condition rather than of its work (a temperature, a fan, the charge)
///   has no subject: it is its state, mint while healthy.
pub mod role {
    use super::{palette, Color};
    /// A healthy state worth saying: no alerts, a listener only this Mac can reach, a job done,
    /// a condition (heat, charge) where it should be.
    pub const HEALTHY: Color = palette::MINT;
    pub const WARNING: Color = palette::YELLOW;
    pub const ERROR: Color = palette::RED;
    /// Something worth knowing with no judgement in it (an informational alert, space Mole can
    /// free): the interface's strongest ink, so it can't be read as a state.
    pub const INFO: Color = palette::GRAY_10;
    /// Nothing to report: idle, waiting, unknown.
    pub const QUIET: Color = palette::GRAY_6;
    /// The interface's one accent: what is on, ticked or chosen in a control (a switch's track, a
    /// checkbox, a chosen segment, a slider's fill) and a link that leads somewhere on the page.
    /// Mint, as the healthy state is: on and well read as one thing. Buttons stay gray.
    pub const ACCENT: Color = palette::MINT;

    /// A colour as a state, for a surface that marks only states (the menu bar item): a warning
    /// or an error, else quiet.
    pub fn state(c: Color) -> Color {
        if c == WARNING || c == ERROR { c } else { QUIET }
    }
}

/// A state colour and the one drawn over it:
///
/// - `main`, the state's colour: a line, a meter's lit ticks, a dot.
/// - `over`, white, for a line drawn over the main one, so the two lines never blur.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hue {
    pub main: Color,
    pub over: Color,
}

const fn hue(accent: Color) -> Hue {
    Hue { main: accent, over: palette::GRAY_10 }
}

/// What every reading is drawn in while it is healthy, in mint: a line, a meter's lit ticks and a
/// page's figure. A reading past a threshold is drawn in the warning or error colour instead (`chart::load_color`).
pub const HEALTHY_HUE: Hue = hue(palette::MINT);

/// Subtle badge backgrounds: gray 4, and the warning accent's tint.
pub mod badge {
    use super::{palette, Color};
    pub const GRAY_FILL: Color = palette::GRAY_4;
    pub const WARNING_FILL: Color = palette::tint(palette::YELLOW);
}

/// What is free in a breakdown, in a line's gray: empty space, like a meter's track.
pub mod kind {
    use super::{palette, Color};
    pub const FREE: Color = palette::GRAY_4;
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

/// A state's words, when they are written in its colour: the accent itself, which reads on dark.
pub fn severity_text(s: Severity) -> Color {
    severity_color(s)
}

/// Memory's colour follows its pressure, not how full it is: mint while normal.
pub fn pressure_color(p: MemoryPressure) -> Color {
    match p {
        MemoryPressure::Normal => HEALTHY_HUE.main,
        MemoryPressure::Warning => role::WARNING,
        MemoryPressure::Critical => role::ERROR,
    }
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

/// Which group of Geist's type classes a style is from; it decides what `strong` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Heading,
    Button,
    Label,
    Copy,
}

/// One of Geist's type classes: a size, line height and weight, all set in OpenMono (`font`).
/// Geist's negative letter spacing on headings is left out: it is drawn for Geist Sans, and a
/// monospaced face's letters and digits run into each other under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Typo {
    pub kind: Kind,
    pub size: f64,
    /// The line it sits in, as Geist's `line-height`; text is centred in it as CSS centres it.
    pub line: f64,
    /// Geist's weight for the class: 400, 500, 550, 600 or 700.
    pub weight: u16,
    /// The width of OpenMono it is drawn in.
    pub width: Width,
}

/// How wide OpenMono's letters are drawn: its Normal width, or one of the narrower files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    Normal,
    SemiCondensed,
    Condensed,
}

/// What tells two styles apart for anything cached per style.
pub type TypoKey = (Kind, u64, u16, Width);

const fn style(kind: Kind, size: f64, line: f64, weight: u16) -> Typo {
    Typo { kind, size, line, weight, width: Width::Normal }
}
const fn heading(size: f64, line: f64) -> Typo {
    style(Kind::Heading, size, line, 600)
}
const fn label(size: f64, line: f64) -> Typo {
    style(Kind::Label, size, line, 400)
}
const fn copy(size: f64, line: f64) -> Typo {
    style(Kind::Copy, size, line, 400)
}

// The full set of classes is kept, like the colour scales, so a piece of the interface takes the
// class that fits it.
#[allow(dead_code)]
impl Typo {
    pub const HEADING_72: Typo = heading(72.0, 72.0);
    pub const HEADING_64: Typo = heading(64.0, 64.0);
    pub const HEADING_56: Typo = heading(56.0, 56.0);
    pub const HEADING_48: Typo = heading(48.0, 56.0);
    pub const HEADING_40: Typo = heading(40.0, 48.0);
    pub const HEADING_32: Typo = heading(32.0, 40.0);
    pub const HEADING_24: Typo = heading(24.0, 32.0);
    pub const HEADING_20: Typo = heading(20.0, 26.0);
    pub const HEADING_16: Typo = heading(16.0, 24.0);
    pub const HEADING_14: Typo = heading(14.0, 20.0);

    pub const BUTTON_16: Typo = style(Kind::Button, 16.0, 20.0, 500);
    pub const BUTTON_14: Typo = style(Kind::Button, 14.0, 20.0, 500);
    /// Only inside a field.
    pub const BUTTON_12: Typo = style(Kind::Button, 12.0, 16.0, 500);

    pub const LABEL_20: Typo = label(20.0, 32.0);
    pub const LABEL_18: Typo = label(18.0, 20.0);
    pub const LABEL_16: Typo = label(16.0, 20.0);
    /// Geist's most common label, the one menus use.
    pub const LABEL_14: Typo = label(14.0, 20.0);
    pub const LABEL_13: Typo = label(13.0, 16.0);
    pub const LABEL_12: Typo = label(12.0, 16.0);

    pub const COPY_24: Typo = copy(24.0, 36.0);
    pub const COPY_20: Typo = copy(20.0, 36.0);
    pub const COPY_18: Typo = copy(18.0, 28.0);
    pub const COPY_16: Typo = copy(16.0, 24.0);
    /// Geist's most common body text.
    pub const COPY_14: Typo = copy(14.0, 20.0);
    pub const COPY_13: Typo = copy(13.0, 18.0);

    /// Geist's Strong modifier: a label goes to 500, copy to 550, a heading down to 500 (a
    /// heading's Strong is its quieter subtitle, drawn in secondary gray).
    pub const fn strong(self) -> Typo {
        let weight = match self.kind {
            Kind::Copy => 550,
            Kind::Label | Kind::Heading => 500,
            Kind::Button => self.weight,
        };
        Typo { weight, ..self }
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
        (self.kind, self.size.to_bits(), self.weight, self.width)
    }
}

/// Velm's type system: every piece of text on a page is one of these roles, each a size, line,
/// weight, width and ink chosen together, so a page names what its text is rather than how it
/// looks. Rank comes from size, width and ink before weight: big light numerals, a medium title,
/// regular body text, and quieter grays for what is read second. Sentence case throughout.
///
/// - `DISPLAY`: a page's name, semi-condensed and light.
/// - `FIGURE`: a number that is read at a glance, condensed and light.
/// - `TITLE`: the name of a tile, a card or a group.
/// - `BODY`: a row's name, a reading, anything read first.
/// - `MUTED`: body text one step back: a row that depends on the one above, a value beside a name.
/// - `META`: a short note under a title or beside a control.
/// - `CONTROL`: the words on a button or a chip.
pub mod text {
    // The whole set is kept, as the classes are, so the next pages take the role that fits.
    #![allow(dead_code)]
    use super::{palette, Color, Kind, Typo, Width};

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Style {
        pub typo: Typo,
        pub ink: Color,
    }

    const fn role(kind: Kind, size: f64, line: f64, weight: u16, width: Width, ink: Color) -> Style {
        Style { typo: Typo { kind, size, line, weight, width }, ink }
    }

    pub const DISPLAY: Style = role(Kind::Heading, 28.0, 34.0, 300, Width::SemiCondensed, palette::GRAY_10);
    pub const FIGURE: Style = role(Kind::Heading, 22.0, 28.0, 300, Width::Condensed, palette::GRAY_10);
    pub const TITLE: Style = role(Kind::Heading, 15.0, 20.0, 500, Width::Normal, palette::GRAY_10);
    pub const BODY: Style = role(Kind::Label, 14.0, 20.0, 400, Width::Normal, palette::GRAY_10);
    pub const MUTED: Style = role(Kind::Label, 14.0, 20.0, 400, Width::Normal, palette::GRAY_9);
    pub const META: Style = role(Kind::Label, 12.0, 16.0, 400, Width::Normal, palette::GRAY_8);
    pub const CONTROL: Style = role(Kind::Button, 13.0, 16.0, 500, Width::Normal, palette::GRAY_10);

    impl Style {
        /// The same role in another ink: a state's colour, or gray 8 when it does nothing.
        pub const fn ink(self, ink: Color) -> Style {
            Style { ink, ..self }
        }
    }
}

/// Geist's materials: a surface's radius, its border, and how far it lifts off the page.
pub mod material {
    use super::{palette, Color};
    /// `material-base` and `material-small`: everyday surfaces, and the radius of a button, a
    /// field and a switch (`rounded-md`).
    pub const BASE_RADIUS: f64 = 6.0;
    /// `material-medium` and `-large`, menus and modals.
    pub const MEDIUM_RADIUS: f64 = 12.0;
    /// `--ds-shadow-border-base`: the one-point ring every material is drawn with, in a line's gray.
    pub const BORDER: Color = palette::GRAY_4;
    /// `--ds-shadow-background-border`: a second ring, just outside the first, in the page's
    /// own shade, so the edge reads against any background.
    pub const OUTER_BORDER: Color = palette::GRAY_1;
    /// A divider inside a surface, and the line between parts of the window.
    pub const DIVIDER: Color = palette::GRAY_4;
    /// The layers of `--ds-shadow-menu` after its rings: (offset y, blur, spread, alpha of black).
    pub const MENU_SHADOW: [(f64, f64, f64, f64); 3] = [(1.0, 1.0, 0.0, 0.02), (4.0, 8.0, -4.0, 0.04), (16.0, 24.0, -8.0, 0.06)];
    /// The layers of `--ds-shadow-tooltip` after its rings.
    pub const TIP_SHADOW: [(f64, f64, f64, f64); 2] = [(1.0, 1.0, 0.0, 0.02), (4.0, 8.0, 0.0, 0.04)];
}

/// Depth, kept quiet: light falls from above, so a control stands a hair off the page or sits a
/// hair into it. Fills stay flat; only the edges say it.
///
/// - Raised (a button, a chip, a switch's thumb, a chosen segment, a select, a slider's thumb):
///   a faint shadow under it and a hairline of light along its top edge. Held down, it sinks.
/// - Sunken (a switch's track while off, a segment's tray, an empty box, a slider's track, a
///   field): a hairline of shade along its top edge.
///
/// The accent is never shaded: a mint fill is flat. Page surfaces (the panel, rows) stay flat.
pub mod depth {
    use super::Color;
    /// A raised control's shadow: copies of its shape below it, each (offset y, alpha of black),
    /// drawn flat rather than blurred, as a blur costs every control a pass of its own.
    pub const SHADOW: [(f64, f64); 2] = [(1.0, 0.22), (2.0, 0.1)];
    /// The light along a raised control's top edge.
    pub const HIGHLIGHT: Color = Color::rgba(1.0, 1.0, 1.0, 0.06);
    /// The shade along a sunken one's top edge.
    pub const INNER_SHADE: Color = Color::rgba(0.0, 0.0, 0.0, 0.3);
    /// A card's shadow on the page: a tight contact layer and a wide soft one, each (offset y,
    /// blur, spread, alpha of black), dark enough to read on the near-black page.
    pub const CARD_SHADOW: [(f64, f64, f64, f64); 2] = [(1.0, 2.0, 0.0, 0.7), (6.0, 16.0, -2.0, 0.8)];
    /// A light shadow, for a surface in the sidebar.
    pub const LIGHT_SHADOW: [(f64, f64, f64, f64); 1] = [(2.0, 6.0, -1.0, 0.4)];
    /// The shadow a card's head row casts on the card under it.
    pub const HEAD_SHADOW: [(f64, f64, f64, f64); 1] = [(4.0, 10.0, -2.0, 0.6)];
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
}

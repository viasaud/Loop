//! Velm's typeface is OpenMono (Anomaly's build of Iosevka), for everything: labels, copy,
//! headings, code and the menu bar item alike, or OpenMono Kinky, the same family with eleven
//! letters given curves, tails and loops. Each has 90 styles (nine weights, five widths, upright
//! and italic), shipped inside the app as WOFF2 files under the SIL Open Font License
//! (Resources/Fonts/OFL.txt), a fifth of the TrueType files' size; each style drawn is copied
//! out as TrueType once, which Core Text maps rather than unpacks (`decoded`). OpenMono Nerd, the
//! third family, is left out: it is OpenMono's letters plus terminal icons, in four styles.
//!
//! Settings chooses everything the font offers (`Style`): the family, the width, the weight of
//! ordinary text (heavier classes keep their step above it), the slant, its code ligatures
//! (`calt`, off unless chosen, so "->" or "!=" in a name stay as typed) and OpenMono's four
//! alternate letters (`cv01` to `cv04`; Kinky draws its own).
//!
//! Neither family has a variable font, so each style is its own file, registered with Core Text
//! the first time a weight of it is drawn: a launch registers the three or four the window uses,
//! not all 180. A Geist weight between two files (Strong copy's 550) takes the lighter. Whatever
//! the face lacks ("⌘") comes from the system font.

mod decoded;

use super::theme::Typo;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::Message;
use objc2_app_kit::{NSFont, NSFontCascadeListAttribute, NSFontDescriptor, NSFontWeight};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;

thread_local! {
    static CACHE: RefCell<HashMap<super::theme::TypoKey, Retained<NSFont>>> = RefCell::new(HashMap::new());
    static STYLE: Cell<Style> = const { Cell::new(Style::DEFAULT) };
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontManagerRegisterFontsForURL(url: *const c_void, scope: u32, error: *mut *const c_void) -> u8;
}

/// The two families: OpenMono, and OpenMono Kinky.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    OpenMono,
    Kinky,
}

impl Family {
    pub const ALL: [Family; 2] = [Family::OpenMono, Family::Kinky];

    /// Its faces' names before the style, its name in the defaults, its own name, and its name
    /// in Settings.
    fn names(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Family::OpenMono => ("OpenMono", "openMono", "OpenMono", "OpenMono"),
            Family::Kinky => ("OpenMonoKinky", "kinky", "OpenMono Kinky", "Kinky"),
        }
    }
    pub fn raw(self) -> &'static str {
        self.names().1
    }
    pub fn label(self) -> &'static str {
        self.names().3
    }
    pub fn parse(s: &str) -> Option<Family> {
        Family::ALL.into_iter().find(|f| f.raw().eq_ignore_ascii_case(s))
    }
    /// Whether it offers OpenMono's alternate letters. Kinky has none: its own shapes for those
    /// letters are among its defaults.
    pub fn has_alternates(self) -> bool {
        self == Family::OpenMono
    }
}

/// OpenMono's widths, widest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    Normal,
    SemiCondensed,
    Condensed,
    ExtraCondensed,
    UltraCondensed,
}

impl Width {
    pub const ALL: [Width; 5] = [Width::Normal, Width::SemiCondensed, Width::Condensed, Width::ExtraCondensed, Width::UltraCondensed];

    /// Its part of a face's name ("" for Normal), its name in the defaults, and in Settings.
    fn names(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Width::Normal => ("", "normal", "Normal"),
            Width::SemiCondensed => ("SemiCondensed", "semiCondensed", "Semi-condensed"),
            Width::Condensed => ("Condensed", "condensed", "Condensed"),
            Width::ExtraCondensed => ("ExtraCondensed", "extraCondensed", "Extra-condensed"),
            Width::UltraCondensed => ("UltraCondensed", "ultraCondensed", "Ultra-condensed"),
        }
    }
    pub fn raw(self) -> &'static str {
        self.names().1
    }
    pub fn label(self) -> &'static str {
        self.names().2
    }
    pub fn parse(s: &str) -> Option<Width> {
        Width::ALL.into_iter().find(|w| w.raw().eq_ignore_ascii_case(s))
    }
}

/// OpenMono's weights: the `wght` value, its part of a face's name, and its name in Settings.
pub const WEIGHTS: [(u16, &str, &str); 9] = [
    (100, "Thin", "Thin"),
    (200, "ExtraLight", "Extra light"),
    (300, "Light", "Light"),
    (400, "", "Regular"),
    (500, "Medium", "Medium"),
    (600, "SemiBold", "Semibold"),
    (700, "Bold", "Bold"),
    (800, "ExtraBold", "Extra bold"),
    (900, "Black", "Black"),
];

/// OpenMono's alternate letters, each off by default: its feature tag, its name in Settings, and
/// what it changes.
pub const ALTERNATES: [(&str, &str, &str); 4] = [
    ("cv01", "Slashed zero", "A zero with a tall slash, not a dot"),
    ("cv02", "Single-storey a", "An a drawn as one bowl"),
    ("cv03", "Tailed f", "An f with a tail, its bar at the height of an x"),
    ("cv04", "Double-storey g", "A g with two bowls"),
];

/// Which of OpenMono's styles the window is set in. `weight` is ordinary text's (Geist's 400);
/// a class Geist sets heavier is drawn that much heavier, up to Black. `alternates` follows
/// `ALTERNATES`, and counts only in a family that has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub family: Family,
    pub width: Width,
    pub weight: u16,
    pub italic: bool,
    pub ligatures: bool,
    pub alternates: [bool; 4],
}

impl Style {
    pub const DEFAULT: Style =
        Style { family: Family::OpenMono, width: Width::Normal, weight: 400, italic: false, ligatures: false, alternates: [false; 4] };

    /// The weight a Geist class of `wght` is drawn at in this style: one of the nine files.
    fn weight_for(self, wght: u16) -> u16 {
        ((i32::from(wght) + i32::from(self.weight) - 400) / 100 * 100).clamp(100, 900) as u16
    }

    /// The style part of a face's name for a Geist class of `wght`, its words in order
    /// ("Condensed", "Light", "Italic"); empty for the regular face.
    fn words(self, wght: u16) -> Vec<&'static str> {
        let weight = self.weight_for(wght);
        let part = WEIGHTS.iter().find(|w| w.0 == weight).map_or("", |w| w.1);
        [self.width.names().0, part, if self.italic { "Italic" } else { "" }].into_iter().filter(|w| !w.is_empty()).collect()
    }

    /// The PostScript name, and file name, of the face a Geist class of `wght` is drawn in.
    fn face(self, wght: u16) -> String {
        let words = self.words(wght).concat();
        format!("{}-{}", self.family.names().0, if words.is_empty() { "Regular" } else { &words })
    }

    /// The style's own name, as the font names it, for ordinary text: "OpenMono Kinky
    /// Condensed Light Italic", "OpenMono Regular".
    pub fn name(self) -> String {
        let words = self.words(400);
        format!("{} {}", self.family.names().2, if words.is_empty() { "Regular".to_string() } else { words.join(" ") })
    }

    /// The OpenType features set on every face: ligatures on or off, and the alternate letters
    /// chosen, in a family that has them.
    fn features(self) -> Vec<(&'static str, i32)> {
        let mut features = vec![("calt", i32::from(self.ligatures))];
        if self.family.has_alternates() {
            features.extend(ALTERNATES.iter().zip(self.alternates).filter(|(_, on)| *on).map(|(a, _)| (a.0, 1)));
        }
        features
    }
}

/// Sets the style every font after this is drawn in, forgetting fonts and text measured in
/// another.
pub fn set_style(style: Style) {
    if STYLE.with(Cell::get) == style {
        return;
    }
    STYLE.with(|s| s.set(style));
    CACHE.with(|c| c.borrow_mut().clear());
    super::paint::forget_text();
}

/// Velm.app keeps the fonts in Contents/Resources/Fonts. A build run straight from Cargo has no
/// bundle, so it reads the copies checked into the repository.
fn font_folders() -> Vec<std::path::PathBuf> {
    let mut folders = Vec::new();
    if let Ok(exe) = std::env::current_exe() && let Some(contents) = exe.parent().and_then(|p| p.parent()) {
        folders.push(contents.join("Resources/Fonts"));
    }
    folders.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Resources/Fonts"));
    folders
}

/// The face by its name, registering it first if this is its first use: its TrueType copy
/// (`decoded`), or failing that the WOFF2 file itself. None only if the file is missing.
fn registered_face(name: &str, size: f64) -> Option<Retained<NSFont>> {
    let ns_name = NSString::from_str(name);
    if let Some(f) = NSFont::fontWithName_size(&ns_name, size) {
        return Some(f);
    }
    let woff2 = font_folders().into_iter().map(|d| d.join(format!("{name}.woff2"))).find(|f| f.exists())?;
    let file = decoded::truetype(name, &woff2).unwrap_or(woff2);
    let url = velm_core::cf::file_url(&file.to_string_lossy(), false)?;
    unsafe { CTFontManagerRegisterFontsForURL(url.0, 1 /* process */, std::ptr::null_mut()) };
    NSFont::fontWithName_size(&ns_name, size)
}

/// The system font's weight nearest an OpenMono one, for whatever OpenMono lacks.
fn system_weight_for(wght: u16) -> NSFontWeight {
    unsafe {
        use objc2_app_kit::*;
        match wght {
            0..=149 => NSFontWeightUltraLight,
            150..=249 => NSFontWeightThin,
            250..=349 => NSFontWeightLight,
            350..=449 => NSFontWeightRegular,
            450..=549 => NSFontWeightMedium,
            550..=649 => NSFontWeightSemibold,
            650..=749 => NSFontWeightBold,
            750..=849 => NSFontWeightHeavy,
            _ => NSFontWeightBlack,
        }
    }
}

/// The OpenMono face a style names, in the family, width, weight, slant and features chosen.
pub fn font(typo: Typo) -> Retained<NSFont> {
    let key = typo.key();
    if let Some(f) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return f;
    }
    let style = STYLE.with(Cell::get);
    let weight = system_weight_for(style.weight_for(typo.weight));
    let font = match registered_face(&style.face(typo.weight), typo.size) {
        Some(base) => styled(&base, &NSFont::systemFontOfSize_weight(typo.size, weight), typo.size, &style.features()),
        None => NSFont::monospacedSystemFontOfSize_weight(typo.size, weight),
    };
    CACHE.with(|c| c.borrow_mut().insert(key, font.clone()));
    font
}

/// `base` with OpenType `features` set, falling back to `system` for what it lacks.
fn styled(base: &NSFont, system: &NSFont, size: f64, features: &[(&str, i32)]) -> Retained<NSFont> {
    let tag_key = NSString::from_str("CTFeatureOpenTypeTag");
    let value_key = NSString::from_str("CTFeatureOpenTypeValue");
    let settings: Vec<Retained<NSDictionary<NSString, AnyObject>>> = features
        .iter()
        .map(|(tag, value)| {
            let (tag, value) = (NSString::from_str(tag), NSNumber::new_i32(*value));
            NSDictionary::from_slices(&[&*tag_key, &*value_key], &[tag.as_ref() as &AnyObject, value.as_ref() as &AnyObject])
        })
        .collect();
    let refs: Vec<&NSDictionary<NSString, AnyObject>> = settings.iter().map(|f| &**f).collect();
    let features = NSArray::from_slice(&refs);
    let cascade = NSArray::from_slice(&[&*system.fontDescriptor()]);
    let settings_key = NSString::from_str("NSCTFontFeatureSettingsAttribute");
    let attrs: Retained<NSDictionary<NSString, AnyObject>> = unsafe {
        NSDictionary::from_slices(&[&*settings_key, NSFontCascadeListAttribute], &[features.as_ref() as &AnyObject, cascade.as_ref() as &AnyObject])
    };
    let descriptor: Retained<NSFontDescriptor> = unsafe { base.fontDescriptor().fontDescriptorByAddingAttributes(&attrs) };
    NSFont::fontWithDescriptor_size(&descriptor, size).unwrap_or_else(|| base.retain())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_are_named_as_their_files() {
        assert_eq!(Style::DEFAULT.face(400), "OpenMono-Regular");
        assert_eq!(Style::DEFAULT.face(550), "OpenMono-Medium");
        assert_eq!(Style { italic: true, ..Style::DEFAULT }.face(400), "OpenMono-Italic");
        let condensed = Style { width: Width::Condensed, weight: 300, italic: true, ..Style::DEFAULT };
        assert_eq!(condensed.face(400), "OpenMono-CondensedLightItalic");
        assert_eq!(condensed.face(600), "OpenMono-CondensedMediumItalic");
        assert_eq!(Style { width: Width::UltraCondensed, ..Style::DEFAULT }.face(400), "OpenMono-UltraCondensed");
        let kinky = Style { family: Family::Kinky, ..condensed };
        assert_eq!(kinky.face(400), "OpenMonoKinky-CondensedLightItalic");
        assert_eq!(Style { family: Family::Kinky, ..Style::DEFAULT }.face(400), "OpenMonoKinky-Regular");
    }

    #[test]
    fn styles_are_named_as_the_font_names_them() {
        assert_eq!(Style::DEFAULT.name(), "OpenMono Regular");
        let kinky = Style { family: Family::Kinky, width: Width::SemiCondensed, weight: 200, italic: true, ..Style::DEFAULT };
        assert_eq!(kinky.name(), "OpenMono Kinky SemiCondensed ExtraLight Italic");
    }

    #[test]
    fn alternates_count_only_where_the_family_has_them() {
        let chosen = Style { ligatures: true, alternates: [true, false, false, true], ..Style::DEFAULT };
        assert_eq!(chosen.features(), [("calt", 1), ("cv01", 1), ("cv04", 1)]);
        assert_eq!(Style { family: Family::Kinky, ..chosen }.features(), [("calt", 1)]);
        assert_eq!(Style::DEFAULT.features(), [("calt", 0)]);
    }

    #[test]
    fn weights_stay_within_the_family() {
        let black = Style { weight: 900, ..Style::DEFAULT };
        assert_eq!(black.face(700), "OpenMono-Black");
        let thin = Style { weight: 100, ..Style::DEFAULT };
        assert_eq!(thin.face(400), "OpenMono-Thin");
        assert_eq!(thin.face(600), "OpenMono-Light");
    }

    #[test]
    fn every_face_ships() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Resources/Fonts");
        for family in Family::ALL {
            for width in Width::ALL {
                for (weight, _, _) in WEIGHTS {
                    for italic in [false, true] {
                        let name = Style { family, width, weight, italic, ..Style::DEFAULT }.face(400);
                        assert!(dir.join(format!("{name}.woff2")).exists(), "{name} is missing");
                    }
                }
            }
        }
    }
}

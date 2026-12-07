//! Velm's typeface is `OpenMono` (Anomaly's build of Iosevka), for everything: labels, copy,
//! headings, code and the menu bar item alike, in one fixed style: upright, with
//! code ligatures (`calt`), the slashed zero (`cv01`) and the single-storey a (`cv02`). It comes
//! in nine weights and several widths (a role asks for one, `Typo::width`), shipped inside the app as WOFF2 files under the SIL Open Font License
//! (Resources/Fonts/OFL.txt), a fifth of the TrueType files' size; each weight drawn is copied
//! out as TrueType once, which Core Text maps rather than unpacks (`decoded`).
//!
//! There is no variable font, so each weight is its own file, registered with Core Text the
//! first time it is drawn: a launch registers the three or four the window uses, not all nine.
//! A Geist weight between two files (Strong copy's 550) takes the lighter. Whatever the face
//! lacks ("⌘") comes from the system font.

mod decoded;

use super::theme::{Typo, Width};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::Message;
use objc2_app_kit::{NSFont, NSFontCascadeListAttribute, NSFontDescriptor, NSFontWeight};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

thread_local! {
    static CACHE: RefCell<HashMap<super::theme::TypoKey, Retained<NSFont>>> = RefCell::new(HashMap::new());
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontManagerRegisterFontsForURL(url: *const c_void, scope: u32, error: *mut *const c_void) -> u8;
}

/// `OpenMono`'s weights: the `wght` value and its part of a face's name.
const WEIGHTS: [(u16, &str); 9] = [
    (100, "Thin"),
    (200, "ExtraLight"),
    (300, "Light"),
    (400, ""),
    (500, "Medium"),
    (600, "SemiBold"),
    (700, "Bold"),
    (800, "ExtraBold"),
    (900, "Black"),
];

/// The OpenType features set on every face: code ligatures (`calt`), the slashed zero (`cv01`)
/// and the single-storey a (`cv02`).
const FEATURES: [(&str, i32); 3] = [("calt", 1), ("cv01", 1), ("cv02", 1)];

/// The weight a Geist class of `wght` is drawn at: rounded down to one of the nine files.
fn weight_for(wght: u16) -> u16 {
    (wght / 100 * 100).clamp(100, 900)
}

/// The part of a face's name that says its width: Normal has none.
fn width_part(width: Width) -> &'static str {
    match width {
        Width::Normal => "",
        Width::SemiCondensed => "SemiCondensed",
        Width::Condensed => "Condensed",
    }
}

/// The PostScript name, and file name, of the face a Geist class of `wght` is drawn in, at a
/// width: `OpenMono-<Width><Weight>`, with Regular named only where neither is part of it.
fn face(wght: u16, width: Width) -> String {
    let weight = weight_for(wght);
    let part = WEIGHTS.iter().find(|w| w.0 == weight).map_or("", |w| w.1);
    let name = format!("{}{}", width_part(width), part);
    format!("OpenMono-{}", if name.is_empty() { "Regular" } else { &name })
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

/// The system font's weight nearest an `OpenMono` one, for whatever `OpenMono` lacks.
fn system_weight_for(wght: u16) -> NSFontWeight {
    unsafe {
        use objc2_app_kit::{NSFontWeightUltraLight, NSFontWeightThin, NSFontWeightLight, NSFontWeightRegular, NSFontWeightMedium, NSFontWeightSemibold, NSFontWeightBold, NSFontWeightHeavy, NSFontWeightBlack};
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

/// The `OpenMono` face for a type style, in the fixed features.
pub fn font(typo: Typo) -> Retained<NSFont> {
    let key = typo.key();
    if let Some(f) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return f;
    }
    let weight = system_weight_for(weight_for(typo.weight));
    let font = match registered_face(&face(typo.weight, typo.width), typo.size) {
        Some(base) => styled(&base, &NSFont::systemFontOfSize_weight(typo.size, weight), typo.size, &FEATURES),
        None => NSFont::monospacedSystemFontOfSize_weight(typo.size, weight),
    };
    CACHE.with(|c| c.borrow_mut().insert(key, font.clone()));
    font
}

/// The system face at a type style's size and weight, for the Mac's key symbols (`paint`):
/// `OpenMono` draws ⇧ as a tall outline filling the line, unlike the menus' own.
pub fn key_font(typo: Typo) -> Retained<NSFont> {
    NSFont::systemFontOfSize_weight(typo.size, system_weight_for(weight_for(typo.weight)))
}

/// `base` with OpenType `features` set, falling back to `system` for what it lacks.
fn styled(base: &NSFont, system: &NSFont, size: f64, features: &[(&str, i32)]) -> Retained<NSFont> {
    let tag_key = NSString::from_str("CTFeatureOpenTypeTag");
    let value_key = NSString::from_str("CTFeatureOpenTypeValue");
    let settings: Vec<Retained<NSDictionary<NSString, AnyObject>>> = features
        .iter()
        .map(|(tag, value)| {
            let (tag, value) = (NSString::from_str(tag), NSNumber::new_i32(*value));
            let values: [&AnyObject; 2] = [&tag, &value];
            NSDictionary::from_slices(&[&*tag_key, &*value_key], &values)
        })
        .collect();
    let refs: Vec<&NSDictionary<NSString, AnyObject>> = settings.iter().map(|f| &**f).collect();
    let features = NSArray::from_slice(&refs);
    let cascade = NSArray::from_slice(&[&*system.fontDescriptor()]);
    let settings_key = NSString::from_str("NSCTFontFeatureSettingsAttribute");
    let attrs: Retained<NSDictionary<NSString, AnyObject>> = unsafe {
        let values: [&AnyObject; 2] = [&features, &cascade];
        NSDictionary::from_slices(&[&*settings_key, NSFontCascadeListAttribute], &values)
    };
    let descriptor: Retained<NSFontDescriptor> = unsafe { base.fontDescriptor().fontDescriptorByAddingAttributes(&attrs) };
    NSFont::fontWithDescriptor_size(&descriptor, size).unwrap_or_else(|| base.retain())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_are_named_as_their_files() {
        assert_eq!(face(400, Width::Normal), "OpenMono-Regular");
        assert_eq!(face(550, Width::Normal), "OpenMono-Medium");
        assert_eq!(face(600, Width::Normal), "OpenMono-SemiBold");
        assert_eq!(face(700, Width::Normal), "OpenMono-Bold");
    }

    #[test]
    fn faces_name_their_width() {
        assert_eq!(face(400, Width::Condensed), "OpenMono-Condensed");
        assert_eq!(face(300, Width::Condensed), "OpenMono-CondensedLight");
        assert_eq!(face(300, Width::SemiCondensed), "OpenMono-SemiCondensedLight");
    }

    #[test]
    fn weights_are_clamped_to_the_files() {
        assert_eq!(face(50, Width::Normal), "OpenMono-Thin");
        assert_eq!(face(1200, Width::Normal), "OpenMono-Black");
    }

    #[test]
    fn every_face_ships() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Resources/Fonts");
        for width in [Width::Normal, Width::SemiCondensed, Width::Condensed] {
            for (weight, _) in WEIGHTS {
                let name = face(weight, width);
                assert!(dir.join(format!("{name}.woff2")).exists(), "{name} is missing");
            }
        }
    }
}

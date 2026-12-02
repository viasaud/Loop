//! Velm's typefaces are Geist's: Geist Sans for everything, Geist Mono where the text is code (a
//! command, a path, a process's output). Both ship inside the app as variable fonts (SIL Open
//! Font License, Resources/Fonts/OFL.txt), so every Geist weight is exact: 400, 500, the 550 of
//! Strong copy, 600 and 700. Whatever a face lacks ("⌘") comes from the system font.
//!
//! The features are the ones vercel.com sets on its root element (`rlig`, no `calt`, `ss11`),
//! plus Geist's `tnum` on labels, copy and buttons, where figures line up in columns or change in
//! place and tabular ones keep them still. Headings keep Geist's proportional figures: their tight
//! letter spacing is drawn for them, and fixed-width digits crowd under it.

use super::theme::{Family, Kind, Typo, TypoKey};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::Message;
use objc2_app_kit::{NSFont, NSFontCascadeListAttribute, NSFontDescriptor, NSFontVariationAttribute, NSFontWeight};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;

thread_local! {
    static CACHE: RefCell<HashMap<TypoKey, Retained<NSFont>>> = RefCell::new(HashMap::new());
    static AVAILABLE: Cell<Option<bool>> = const { Cell::new(None) };
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontManagerRegisterFontsForURL(url: *const c_void, scope: u32, error: *mut *const c_void) -> u8;
}

/// The two variable faces, by file and by the name the font gives its default instance.
const FACES: [(&str, &str); 2] = [("Geist-Variable.ttf", "Geist-Regular"), ("GeistMono-Variable.ttf", "GeistMono-Regular")];

/// The `wght` axis, as Core Text names an axis: its tag read as a number.
const WGHT: u32 = u32::from_be_bytes(*b"wght");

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

fn registered() -> bool {
    FACES.iter().all(|(_, name)| NSFont::fontWithName_size(&NSString::from_str(name), 12.0).is_some())
}

/// True once both Geist faces are registered; false only if their files are missing.
pub fn available() -> bool {
    if let Some(a) = AVAILABLE.with(Cell::get) {
        return a;
    }
    let mut ok = registered();
    if !ok {
        for folder in font_folders() {
            let files: Vec<_> = FACES.iter().map(|(file, _)| folder.join(file)).collect();
            if !files.iter().all(|f| f.exists()) {
                continue;
            }
            for file in files {
                if let Some(url) = velm_core::cf::file_url(&file.to_string_lossy(), false) {
                    unsafe { CTFontManagerRegisterFontsForURL(url.0, 1 /* process */, std::ptr::null_mut()) };
                }
            }
            ok = registered();
            if ok {
                break;
            }
        }
    }
    AVAILABLE.with(|a| a.set(Some(ok)));
    ok
}

/// The system font's weight nearest a Geist weight, for whatever Geist lacks.
fn system_weight_for(wght: u16) -> NSFontWeight {
    unsafe {
        match wght {
            0..=449 => objc2_app_kit::NSFontWeightRegular,
            450..=574 => objc2_app_kit::NSFontWeightMedium,
            575..=649 => objc2_app_kit::NSFontWeightSemibold,
            _ => objc2_app_kit::NSFontWeightBold,
        }
    }
}

/// The Geist face a style names, at its weight, with Geist's features.
pub fn font(typo: Typo) -> Retained<NSFont> {
    let key = typo.key();
    if let Some(f) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return f;
    }
    let system = NSFont::systemFontOfSize_weight(typo.size, system_weight_for(typo.weight));
    let name = FACES[usize::from(typo.family == Family::Mono)].1;
    let font = match available().then(|| NSFont::fontWithName_size(&NSString::from_str(name), typo.size)).flatten() {
        Some(base) => styled(&base, &system, typo),
        None => system,
    };
    CACHE.with(|c| c.borrow_mut().insert(key, font.clone()));
    font
}

fn styled(base: &NSFont, system: &NSFont, typo: Typo) -> Retained<NSFont> {
    let features: &[(&str, i32)] = match (typo.family, typo.kind) {
        (Family::Sans, Kind::Heading) | (Family::Mono, _) => &[("rlig", 1), ("calt", 0), ("ss11", 1)],
        (Family::Sans, _) => &[("rlig", 1), ("calt", 0), ("ss11", 1), ("tnum", 1)],
    };
    let tag_key = NSString::from_str("CTFeatureOpenTypeTag");
    let value_key = NSString::from_str("CTFeatureOpenTypeValue");
    let settings: Vec<Retained<NSDictionary<NSString, AnyObject>>> = features
        .iter()
        .map(|(tag, value)| {
            let tag = NSString::from_str(tag);
            let value = NSNumber::new_i32(*value);
            NSDictionary::from_slices(&[&*tag_key, &*value_key], &[tag.as_ref() as &AnyObject, value.as_ref() as &AnyObject])
        })
        .collect();
    let setting_refs: Vec<&NSDictionary<NSString, AnyObject>> = settings.iter().map(|f| &**f).collect();
    let feature_array = NSArray::from_slice(&setting_refs);
    let axis = NSNumber::new_u32(WGHT);
    let value = NSNumber::new_f64(f64::from(typo.weight));
    let variation: Retained<NSDictionary<NSNumber, NSNumber>> = NSDictionary::from_slices(&[&*axis], &[&*value]);
    let cascade = NSArray::from_slice(&[&*system.fontDescriptor()]);
    let settings_key = NSString::from_str("NSCTFontFeatureSettingsAttribute");
    let attrs: Retained<NSDictionary<NSString, AnyObject>> = unsafe {
        NSDictionary::from_slices(
            &[&*settings_key, NSFontVariationAttribute, NSFontCascadeListAttribute],
            &[feature_array.as_ref() as &AnyObject, variation.as_ref() as &AnyObject, cascade.as_ref() as &AnyObject],
        )
    };
    let descriptor: Retained<NSFontDescriptor> = unsafe { base.fontDescriptor().fontDescriptorByAddingAttributes(&attrs) };
    NSFont::fontWithDescriptor_size(&descriptor, typo.size).unwrap_or_else(|| base.retain())
}

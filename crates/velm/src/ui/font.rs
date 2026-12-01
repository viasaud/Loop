//! Velm's one typeface: Victor Mono, in its upright weights, shipped inside the app (SIL Open
//! Font License, Resources/Fonts/OFL.txt). Every figure is one width, so numbers never shift as
//! they change. Whatever it lacks ("⌘") comes from the system font.

use super::theme::{Typo, Weight};
use objc2::rc::Retained;
use objc2::Message;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSFont, NSFontCascadeListAttribute, NSFontDescriptor, NSFontWeight};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;

/// The five zeros Victor Mono draws: its own dotted one, and `ss02` to `ss05`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zero {
    Dot,
    Slash,
    LongSlash,
    Bar,
    ShortSlash,
}

impl Zero {
    pub const ALL: [Zero; 5] = [Zero::Dot, Zero::Slash, Zero::LongSlash, Zero::Bar, Zero::ShortSlash];
    pub fn raw(self) -> &'static str {
        match self {
            Zero::Dot => "dot",
            Zero::Slash => "slash",
            Zero::LongSlash => "longSlash",
            Zero::Bar => "bar",
            Zero::ShortSlash => "shortSlash",
        }
    }
    pub fn parse(s: &str) -> Option<Zero> {
        Zero::ALL.iter().copied().find(|z| z.raw() == s)
    }
    pub fn label(self) -> &'static str {
        match self {
            Zero::Dot => "Dot",
            Zero::Slash => "Slash",
            Zero::LongSlash => "Long slash",
            Zero::Bar => "Bar",
            Zero::ShortSlash => "Short slash",
        }
    }
    fn feature(self) -> Option<&'static str> {
        match self {
            Zero::Dot => None,
            Zero::Slash => Some("ss02"),
            Zero::LongSlash => Some("ss03"),
            Zero::Bar => Some("ss04"),
            Zero::ShortSlash => Some("ss05"),
        }
    }
}

/// The typeface choices a person can make in Settings: Victor Mono's stylistic sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypeOptions {
    pub zero: Zero,
    /// `ss01`: the single-storey a.
    pub round_a: bool,
    /// `ss06`: the 7 with a bar across.
    pub crossed_seven: bool,
    /// `ss07`: the 6 and 9 with straight stems.
    pub straight_six_nine: bool,
}

impl Default for TypeOptions {
    fn default() -> Self {
        TypeOptions { zero: Zero::Dot, round_a: false, crossed_seven: false, straight_six_nine: false }
    }
}

thread_local! {
    static OPTIONS: Cell<TypeOptions> = Cell::new(TypeOptions::default());
    static CACHE: RefCell<HashMap<(u64, Weight), Retained<NSFont>>> = RefCell::new(HashMap::new());
    static AVAILABLE: Cell<Option<bool>> = const { Cell::new(None) };
    static GENERATION: Cell<u32> = const { Cell::new(0) };
}

pub fn set_options(options: TypeOptions) {
    if OPTIONS.with(|o| o.get()) != options {
        OPTIONS.with(|o| o.set(options));
        CACHE.with(|c| c.borrow_mut().clear());
        GENERATION.with(|g| g.set(g.get() + 1));
    }
}

/// Moves on whenever the fonts change, so anything measured in the old ones is measured again.
pub fn generation() -> u32 {
    GENERATION.with(|g| g.get())
}

pub fn options() -> TypeOptions {
    OPTIONS.with(|o| o.get())
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontManagerRegisterFontsForURL(url: *const c_void, scope: u32, error: *mut *const c_void) -> u8;
}

/// The weights Velm draws in, and so registers: the bundle's Thin and ExtraLight are never used,
/// and each face registered is loaded into memory.
const FACES: [&str; 5] = ["Light", "Regular", "Medium", "SemiBold", "Bold"];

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

/// True once Victor Mono is registered; false only if its files are missing.
pub fn available() -> bool {
    if let Some(a) = AVAILABLE.with(|a| a.get()) {
        return a;
    }
    let name = NSString::from_str("VictorMono-Regular");
    let mut ok = NSFont::fontWithName_size(&name, 12.0).is_some();
    if !ok {
        for folder in font_folders() {
            let files: Vec<_> = FACES.iter().map(|f| folder.join(format!("VictorMono-{f}.ttf"))).collect();
            if !files.iter().all(|f| f.exists()) {
                continue;
            }
            for file in files {
                if let Some(url) = velm_core::cf::file_url(&file.to_string_lossy(), false) {
                    unsafe { CTFontManagerRegisterFontsForURL(url.0, 1 /* process */, std::ptr::null_mut()) };
                }
            }
            ok = NSFont::fontWithName_size(&name, 12.0).is_some();
            if ok {
                break;
            }
        }
    }
    AVAILABLE.with(|a| a.set(Some(ok)));
    ok
}

fn face(weight: Weight) -> &'static str {
    match weight {
        Weight::Light => "VictorMono-Light",
        Weight::Regular => "VictorMono-Regular",
        Weight::Medium => "VictorMono-Medium",
        Weight::Semibold => "VictorMono-SemiBold",
        Weight::Bold => "VictorMono-Bold",
    }
}

pub fn system_weight(weight: Weight) -> NSFontWeight {
    unsafe {
        match weight {
            Weight::Light => objc2_app_kit::NSFontWeightLight,
            Weight::Regular => objc2_app_kit::NSFontWeightRegular,
            Weight::Medium => objc2_app_kit::NSFontWeightMedium,
            Weight::Semibold => objc2_app_kit::NSFontWeightSemibold,
            Weight::Bold => objc2_app_kit::NSFontWeightBold,
        }
    }
}

/// Victor Mono at a size and weight, with the chosen stylistic sets.
pub fn font(typo: Typo) -> Retained<NSFont> {
    let key = (typo.size.to_bits(), typo.weight);
    if let Some(f) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return f;
    }
    let system = NSFont::systemFontOfSize_weight(typo.size, system_weight(typo.weight));
    let font = if available() {
        match NSFont::fontWithName_size(&NSString::from_str(face(typo.weight)), typo.size) {
            Some(base) => with_features(&base, &system, typo.size),
            None => system.clone(),
        }
    } else {
        system.clone()
    };
    CACHE.with(|c| c.borrow_mut().insert(key, font.clone()));
    font
}

fn with_features(base: &NSFont, system: &NSFont, size: f64) -> Retained<NSFont> {
    let o = options();
    let tags: Vec<&str> = [
        o.zero.feature(),
        o.round_a.then_some("ss01"),
        o.crossed_seven.then_some("ss06"),
        o.straight_six_nine.then_some("ss07"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let tag_key = NSString::from_str("CTFeatureOpenTypeTag");
    let value_key = NSString::from_str("CTFeatureOpenTypeValue");
    let one = NSNumber::new_i32(1);
    let features: Vec<Retained<NSDictionary<NSString, AnyObject>>> = tags
        .iter()
        .map(|t| {
            let tag = NSString::from_str(t);
            NSDictionary::from_slices(&[&*tag_key, &*value_key], &[tag.as_ref() as &AnyObject, one.as_ref() as &AnyObject])
        })
        .collect();
    let feature_refs: Vec<&NSDictionary<NSString, AnyObject>> = features.iter().map(|f| &**f).collect();
    let feature_array = NSArray::from_slice(&feature_refs);
    let cascade = NSArray::from_slice(&[&*system.fontDescriptor()]);
    let settings_key = NSString::from_str("NSCTFontFeatureSettingsAttribute");
    let attrs: Retained<NSDictionary<NSString, AnyObject>> = unsafe {
        NSDictionary::from_slices(
            &[&*settings_key, NSFontCascadeListAttribute],
            &[feature_array.as_ref() as &AnyObject, cascade.as_ref() as &AnyObject],
        )
    };
    let descriptor: Retained<NSFontDescriptor> = unsafe { base.fontDescriptor().fontDescriptorByAddingAttributes(&attrs) };
    NSFont::fontWithDescriptor_size(&descriptor, size).unwrap_or_else(|| base.retain())
}

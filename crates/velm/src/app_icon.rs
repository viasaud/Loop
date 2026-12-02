//! The app icon: the bundle carries White on ink; Settings offers the others, and Velm shows the
//! one chosen in the Dock while it runs. `make-icon` draws every one of them from the table here.

use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::NSString;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

/// One icon: the spark in one colour on a tile of another. The colours are read by `make-icon`.
#[allow(dead_code)]
pub struct Variant {
    /// Kept in the user defaults, and the name of its picture in Resources/Icons.
    pub key: &'static str,
    pub name: &'static str,
    pub tile: u32,
    pub spark: u32,
}

/// Geist's dark page (background 100) and its light one.
const INK: u32 = 0x0a0a0a;
const WHITE: u32 = 0xffffff;

/// Three of the hues Velm draws its readings in (`theme::subject`), the three furthest apart:
/// each its 700 step in the theme of the tile it sits on, as near as sRGB comes to Display P3.
const BLUE_ON_INK: u32 = 0x006efe;
const TEAL_ON_INK: u32 = 0x00aa95;
const PINK_ON_INK: u32 = 0xf12b82;
const BLUE_ON_WHITE: u32 = 0x006bff;
const TEAL_ON_WHITE: u32 = 0x00ac96;
const PINK_ON_WHITE: u32 = 0xf22782;

/// The icon the bundle carries, and so the one Finder and Launchpad always show.
pub const DEFAULT: &str = "ink";

pub const VARIANTS: [Variant; 8] = [
    // Four on ink, then the same four on white: the theme's own ink, then the three hues.
    Variant { key: "ink", name: "White on ink", tile: INK, spark: WHITE },
    Variant { key: "ink-blue", name: "Blue on ink", tile: INK, spark: BLUE_ON_INK },
    Variant { key: "ink-teal", name: "Teal on ink", tile: INK, spark: TEAL_ON_INK },
    Variant { key: "ink-pink", name: "Pink on ink", tile: INK, spark: PINK_ON_INK },
    Variant { key: "white", name: "Ink on white", tile: WHITE, spark: INK },
    Variant { key: "white-blue", name: "Blue on white", tile: WHITE, spark: BLUE_ON_WHITE },
    Variant { key: "white-teal", name: "Teal on white", tile: WHITE, spark: TEAL_ON_WHITE },
    Variant { key: "white-pink", name: "Pink on white", tile: WHITE, spark: PINK_ON_WHITE },
];

pub fn variant(key: &str) -> Option<&'static Variant> {
    VARIANTS.iter().find(|v| v.key == key)
}

/// Velm.app keeps the pictures in Contents/Resources/Icons. A build run straight from Cargo has
/// no bundle, so it reads the copies checked into the repository.
fn picture(key: &str) -> Option<PathBuf> {
    let mut folders = Vec::new();
    if let Ok(exe) = std::env::current_exe() && let Some(contents) = exe.parent().and_then(|p| p.parent()) {
        folders.push(contents.join("Resources/Icons"));
    }
    folders.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Resources/Icons"));
    folders.into_iter().map(|f| f.join(format!("{key}.png"))).find(|p| p.exists())
}

thread_local! {
    static IMAGES: RefCell<HashMap<String, Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
    static SHOWN: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The icon's picture, with the margin and shadow macOS icons have, loaded once.
pub fn image(key: &str) -> Option<Retained<NSImage>> {
    IMAGES.with(|m| {
        m.borrow_mut()
            .entry(key.to_string())
            .or_insert_with(|| {
                let path = picture(key)?;
                NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(&path.display().to_string()))
            })
            .clone()
    })
}

/// Puts the icon in the Dock. The bundle's own icon needs nothing set, so macOS draws it as it
/// draws every icon. `again` sets it even when it is already shown, as the Dock forgets it when
/// Velm leaves and comes back.
pub fn show(key: &str, again: bool) {
    let key = if variant(key).is_some() { key } else { DEFAULT };
    if !again && SHOWN.with(|s| s.borrow().as_deref() == Some(key)) {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    let image = if key == DEFAULT { None } else { image(key) };
    // Setting none brings back the bundle's icon.
    unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(image.as_deref()) };
    SHOWN.with(|s| *s.borrow_mut() = Some(key.to_string()));
}

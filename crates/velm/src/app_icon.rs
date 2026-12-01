//! The app icon. The bundle carries Ink on mint; Settings offers the others, and Velm shows the one
//! chosen in the Dock while it runs. `make-icon` draws every one of them from the table here.

use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::NSString;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

/// One icon: the spark on a tile, each part in a Vesper colour. The colours are read by `make-icon`.
#[allow(dead_code)]
pub struct Variant {
    /// Kept in the user defaults, and the name of its picture in Resources/Icons.
    pub key: &'static str,
    pub name: &'static str,
    pub tile: u32,
    pub top: u32,
    pub bottom: u32,
    pub rays: u32,
}

const INK: u32 = 0x101010;
const WHITE: u32 = 0xffffff;
const PEACH: u32 = 0xffc799;
const MINT: u32 = 0x99ffe4;

/// The icon the bundle carries, and so the one Finder and Launchpad always show.
pub const DEFAULT: &str = "mint";

pub const VARIANTS: [Variant; 6] = [
    // Ink on a light tile, then the same three colours on ink.
    Variant { key: "mint", name: "Ink on mint", tile: MINT, top: INK, bottom: INK, rays: INK },
    Variant { key: "peach", name: "Ink on peach", tile: PEACH, top: INK, bottom: INK, rays: INK },
    Variant { key: "white", name: "Ink on white", tile: WHITE, top: INK, bottom: INK, rays: INK },
    Variant { key: "ink-mint", name: "Mint on ink", tile: INK, top: MINT, bottom: MINT, rays: MINT },
    Variant { key: "ink-peach", name: "Peach on ink", tile: INK, top: PEACH, bottom: PEACH, rays: PEACH },
    Variant { key: "ink", name: "White on ink", tile: INK, top: WHITE, bottom: WHITE, rays: WHITE },
];

/// The icon's stroke on the mark's 1024-point grid, lighter than the menu bar's (`mark::STROKE`).
#[allow(dead_code)]
pub const STROKE: f64 = 50.0;
/// How much larger than the mark's grid the icon draws the spark.
#[allow(dead_code)]
pub const SCALE: f64 = 1.1;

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

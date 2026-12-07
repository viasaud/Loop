//! Builds Velm's icon files from the layered icon document, Resources/AppIcon.icon (the burst,
//! checked in as source; edit it in Icon Composer).
//!
//! It compiles the document with Xcode's `actool` into Resources/Assets.car, the icon macOS 26
//! and later draw. It renders it with Icon Composer's own renderer, as macOS 27 draws it, into
//! Docs/icon.png for the README, and at each size into Resources/AppIcon.icns, up to 1024 pixels,
//! for anything that still reads one.
//!
//! Usage: cargo run --bin make-icon      (needs Xcode 26 or later)

// A tool run by hand that drives Xcode's own tools to the end, so it runs them itself.
#![allow(clippy::disallowed_methods, reason = "a build tool that runs its own child processes")]

use objc2::AnyThread;
use objc2_app_kit::{NSAffineTransformNSAppKitAdditions, NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSCompositingOperation, NSDeviceRGBColorSpace, NSGraphicsContext, NSImage, NSShadow};
use objc2_foundation::{NSAffineTransform, NSDictionary, NSPoint, NSRect, NSSize, NSString};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The tile within an icon's 1024-point canvas, as macOS lays icons out.
const TILE: f64 = 824.0;

fn fail(message: &str) -> ! {
    eprintln!("make-icon: {message}");
    std::process::exit(1);
}

/// Icon Composer's renderer, which draws a document as macOS does.
fn ictool() -> PathBuf {
    let out = Command::new("/usr/bin/xcode-select").arg("-p").output().unwrap_or_else(|e| fail(&format!("could not find Xcode: {e}")));
    let developer = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let tool = developer.join("../Applications/Icon Composer.app/Contents/Executables/ictool");
    if !tool.exists() {
        fail("Icon Composer's ictool is missing; install Xcode 26 or later");
    }
    tool
}

/// Renders a document as macOS 27 draws it: the tile alone, `side` pixels square.
fn render(tool: &Path, document: &Path, out: &Path, side: usize) {
    let side = side.to_string();
    let status = Command::new(tool)
        .args([&document.display().to_string(), "--export-image", "--output-file", &out.display().to_string(), "--platform", "macOS", "--rendition", "Default"])
        .args(["--width", &side, "--height", &side, "--scale", "1", "--design-generation", "27"])
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap_or_else(|e| fail(&format!("could not run ictool: {e}")));
    if !status.success() || !out.exists() {
        fail(&format!("ictool failed to render {}", document.display()));
    }
}

/// Draws into a new `side`-pixel bitmap, its coordinates on the 1024-point icon canvas with y
/// growing downwards, as in the SVG, and returns it as a PNG.
fn bitmap(side: usize, draw: impl FnOnce()) -> Option<Vec<u8>> {
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), side as isize, side as isize, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0,
        )
    }?;
    let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&ctx));
    let scale = side as f64 / 1024.0;
    // Unflipped, y upwards: the image is drawn the right way up and a shadow's negative offset falls.
    let t = NSAffineTransform::transform();
    t.scaleXBy_yBy(scale, scale);
    t.concat();
    draw();
    NSGraphicsContext::restoreGraphicsState_class();
    let data = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
    Some(data.to_vec())
}

/// A rendered tile set on the icon canvas with the margin and soft shadow macOS gives icons, as
/// the Dock shows a picture exactly as it is given.
fn framed(tile: &Path, side: usize) -> Vec<u8> {
    let image = NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(&tile.display().to_string()))
        .unwrap_or_else(|| fail(&format!("could not read {}", tile.display())));
    bitmap(side, || {
        let shadow = NSShadow::new();
        shadow.setShadowOffset(NSSize::new(0.0, -10.0 * side as f64 / 1024.0));
        shadow.setShadowBlurRadius(20.0 * side as f64 / 1024.0);
        shadow.setShadowColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.3)));
        shadow.set();
        let margin = (1024.0 - TILE) / 2.0;
        unsafe {
            image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                NSRect::new(NSPoint::new(margin, margin), NSSize::new(TILE, TILE)),
                NSRect::ZERO,
                NSCompositingOperation::SourceOver,
                1.0,
                false,
                None,
            );
        }
    })
    .unwrap_or_else(|| fail("could not frame an icon"))
}

fn write(path: &Path, data: &[u8]) {
    std::fs::write(path, data).unwrap_or_else(|e| fail(&format!("could not write {}: {e}", path.display())));
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap_or_else(|_| fail("no repository"));
    let resources = root.join("Resources");
    let document = resources.join("AppIcon.icon");
    let output: PathBuf = std::env::temp_dir().join(format!("velm-icon-{}", std::process::id()));
    std::fs::create_dir_all(&output).unwrap_or_else(|e| fail(&e.to_string()));

    // Compiled for macOS 26 and later.
    let status = Command::new("/usr/bin/xcrun")
        .args(["actool", &document.display().to_string(), "--compile", &output.display().to_string(), "--app-icon", "AppIcon", "--platform", "macosx", "--minimum-deployment-target", "26.0", "--output-partial-info-plist", &output.join("partial.plist").display().to_string()])
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap_or_else(|e| fail(&format!("could not run actool (is Xcode installed?): {e}")));
    if !status.success() {
        fail(&format!("actool failed with status {status}"));
    }
    std::fs::copy(output.join("Assets.car"), resources.join("Assets.car")).unwrap_or_else(|e| fail(&format!("actool did not produce Assets.car: {e}")));

    // As macOS 27 draws it, framed like the icons in the Dock.
    let tool = ictool();
    let tile = output.join("tile.png");
    render(&tool, &document, &tile, TILE as usize);
    write(&root.join("Docs/icon.png"), &framed(&tile, 256));

    // The .icns that actool writes stops at 256 pixels, so it is built here instead.
    let iconset = output.join("AppIcon.iconset");
    std::fs::create_dir_all(&iconset).unwrap_or_else(|e| fail(&e.to_string()));
    for (name, side) in [("16x16", 16), ("16x16@2x", 32), ("32x32", 32), ("32x32@2x", 64), ("128x128", 128), ("128x128@2x", 256), ("256x256", 256), ("256x256@2x", 512), ("512x512", 512), ("512x512@2x", 1024)] {
        // Each size is rendered at its own size, so its lines stay sharp.
        let tile = output.join(format!("tile-{side}.png"));
        render(&tool, &document, &tile, (side as f64 * TILE / 1024.0).round().max(1.0) as usize);
        write(&iconset.join(format!("icon_{name}.png")), &framed(&tile, side));
    }
    let status = Command::new("/usr/bin/iconutil")
        .args(["-c", "icns", &iconset.display().to_string(), "-o", &resources.join("AppIcon.icns").display().to_string()])
        .status()
        .unwrap_or_else(|e| fail(&format!("could not run iconutil: {e}")));
    if !status.success() {
        fail(&format!("iconutil failed with status {status}"));
    }
    std::fs::remove_dir_all(&output).ok();
    println!("Wrote Resources/Assets.car, Resources/AppIcon.icns and Docs/icon.png");
}

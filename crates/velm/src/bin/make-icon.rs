//! Builds Velm's app icon: a white spark, two zigzag strokes and two rays turning round a centre
//! and set at 45 degrees, on a pure black tile.
//!
//! It writes the layered icon document (Resources/AppIcon.icon) and compiles it with Xcode's
//! `actool` into Resources/Assets.car (the icon macOS 26 and later draw, in every appearance). It
//! also draws Resources/AppIcon.icns itself, up to 1024 pixels, for anything that still reads one.
//!
//! Usage: cargo run --bin make-icon      (needs Xcode 26 or later for actool)

use objc2::AnyThread;
use objc2_app_kit::{
    NSAffineTransformNSAppKitAdditions, NSBezierPath, NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace,
    NSGraphicsContext, NSLineCapStyle, NSLineJoinStyle,
};
use objc2_foundation::{NSAffineTransform, NSDictionary, NSPoint, NSRect, NSSize};
use std::path::{Path, PathBuf};
use std::process::Command;

// Shared with the app, which uses parts of it this tool does not.
#[allow(dead_code)]
#[path = "../mark.rs"]
mod mark;
use mark::{RAYS, STROKE, TURN_DEGREES, ZIGZAGS};

fn fail(message: &str) -> ! {
    eprintln!("make-icon: {message}");
    std::process::exit(1);
}

fn png(side: usize) -> Option<Vec<u8>> {
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), side as isize, side as isize, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0,
        )
    }?;
    let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&ctx));
    let scale = side as f64 / 1024.0;
    // Flipped, so the coordinates match the SVG's: y grows downwards.
    let t = NSAffineTransform::transform();
    t.translateXBy_yBy(0.0, side as f64);
    t.scaleXBy_yBy(scale, -scale);
    t.concat();
    NSColor::blackColor().setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(NSRect::new(NSPoint::new(100.0, 100.0), NSSize::new(824.0, 824.0)), 186.0, 186.0).fill();
    // The mark is drawn for the full canvas; here it is fitted to the tile and turned 45 degrees.
    let m = NSAffineTransform::transform();
    m.translateXBy_yBy(512.0, 512.0);
    m.scaleBy(824.0 / 1024.0);
    m.rotateByDegrees(TURN_DEGREES);
    m.translateXBy_yBy(-512.0, -512.0);
    m.concat();
    NSColor::whiteColor().setStroke();
    for pts in mark::strokes() {
        let path = NSBezierPath::bezierPath();
        path.setLineWidth(STROKE);
        path.setLineCapStyle(NSLineCapStyle::Round);
        path.setLineJoinStyle(NSLineJoinStyle::Round);
        path.moveToPoint(NSPoint::new(pts[0].0, pts[0].1));
        for &(x, y) in &pts[1..] {
            path.lineToPoint(NSPoint::new(x, y));
        }
        path.stroke();
    }
    NSGraphicsContext::restoreGraphicsState_class();
    let data = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
    Some(data.to_vec())
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap_or_else(|_| fail("no repository"));
    let resources = root.join("Resources");
    let document = resources.join("AppIcon.icon");
    let assets = document.join("Assets");
    let header = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">"#;
    let paths: String = RAYS.iter().chain(ZIGZAGS.iter()).map(|p| format!("<path d=\"{p}\"/>")).collect();
    let mark = format!(
        "{header}<g transform=\"rotate({} 512 512)\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{paths}</g></svg>\n",
        TURN_DEGREES as i64,
        STROKE as i64
    );
    // Pure black, with no gradient and no glow.
    let icon = serde_json::json!({
        "fill": {"linear-gradient": ["srgb:0,0,0,1.0", "srgb:0,0,0,1.0"]},
        "groups": [{
            "name": "Mark",
            "layers": [{"image-name": "mark.svg", "name": "mark", "glass": false}],
            "shadow": {"kind": "none", "opacity": 0},
            "translucency": {"enabled": false, "value": 0.5},
        }],
        "supported-platforms": {"squares": ["macOS"]},
    });
    let _ = std::fs::remove_dir_all(&document);
    std::fs::create_dir_all(&assets).unwrap_or_else(|e| fail(&format!("could not write {}: {e}", document.display())));
    std::fs::write(assets.join("mark.svg"), mark).unwrap_or_else(|e| fail(&e.to_string()));
    std::fs::write(document.join("icon.json"), serde_json::to_string_pretty(&icon).unwrap().replace("\": ", "\" : ")).unwrap_or_else(|e| fail(&e.to_string()));

    let output: PathBuf = std::env::temp_dir().join(format!("velm-icon-{}", std::process::id()));
    std::fs::create_dir_all(&output).unwrap_or_else(|e| fail(&e.to_string()));
    let status = Command::new("/usr/bin/xcrun")
        .args(["actool", &document.display().to_string(), "--compile", &output.display().to_string(), "--app-icon", "AppIcon", "--platform", "macosx", "--minimum-deployment-target", "26.0", "--output-partial-info-plist", &output.join("partial.plist").display().to_string()])
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap_or_else(|e| fail(&format!("could not run actool (is Xcode installed?): {e}")));
    if !status.success() {
        fail(&format!("actool failed with status {status}"));
    }
    std::fs::copy(output.join("Assets.car"), resources.join("Assets.car")).unwrap_or_else(|e| fail(&format!("actool did not produce Assets.car: {e}")));

    // The .icns that actool writes stops at 256 pixels, so it is drawn here instead.
    let iconset = output.join("AppIcon.iconset");
    std::fs::create_dir_all(&iconset).unwrap_or_else(|e| fail(&e.to_string()));
    for (name, side) in [("16x16", 16), ("16x16@2x", 32), ("32x32", 32), ("32x32@2x", 64), ("128x128", 128), ("128x128@2x", 256), ("256x256", 256), ("256x256@2x", 512), ("512x512", 512), ("512x512@2x", 1024)] {
        let data = png(side).unwrap_or_else(|| fail(&format!("could not draw the {side}-pixel icon")));
        std::fs::write(iconset.join(format!("icon_{name}.png")), data).unwrap_or_else(|e| fail(&e.to_string()));
    }
    let status = Command::new("/usr/bin/iconutil")
        .args(["-c", "icns", &iconset.display().to_string(), "-o", &resources.join("AppIcon.icns").display().to_string()])
        .status()
        .unwrap_or_else(|e| fail(&format!("could not run iconutil: {e}")));
    if !status.success() {
        fail(&format!("iconutil failed with status {status}"));
    }
    let _ = std::fs::remove_dir_all(&output);
    println!("Wrote Resources/AppIcon.icon, Resources/Assets.car and Resources/AppIcon.icns");
}

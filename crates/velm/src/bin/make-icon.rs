//! Builds Velm's app icons: the spark, two zigzag strokes and two rays turning round a centre and
//! set at 45 degrees, each part a layer of Liquid Glass on a tile of solid colour.
//!
//! It writes the layered icon document for the bundle's icon, White on ink (Resources/AppIcon.icon),
//! and compiles it with Xcode's `actool` into Resources/Assets.car, the icon macOS 26 and later
//! draw. It renders every icon Settings offers with Icon Composer's own renderer, as macOS 27
//! draws them, into Resources/Icons for Velm to put in the Dock, and the bundle's into
//! Docs/icon.png for the README. And it draws Resources/AppIcon.icns, up to 1024 pixels, for
//! anything that still reads one.
//!
//! Usage: cargo run --bin make-icon      (needs Xcode 26 or later)

// A tool run by hand that drives Xcode's own tools to the end, so it runs them itself.
#![allow(clippy::disallowed_methods)]

use objc2::AnyThread;
use objc2_app_kit::{
    NSAffineTransformNSAppKitAdditions, NSBezierPath, NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSCompositingOperation,
    NSDeviceRGBColorSpace, NSGraphicsContext, NSImage, NSLineCapStyle, NSLineJoinStyle, NSShadow,
};
use objc2_foundation::{NSAffineTransform, NSDictionary, NSPoint, NSRect, NSSize, NSString};
use std::path::{Path, PathBuf};
use std::process::Command;

// Shared with the app, which uses parts of them this tool does not.
#[allow(dead_code)]
#[path = "../mark.rs"]
mod mark;
#[allow(dead_code)]
#[path = "../app_icon.rs"]
mod app_icon;
use app_icon::{Variant, VARIANTS};
use mark::{RAYS, RAY_STROKE, STROKE, TURN_DEGREES, ZIGZAGS};

/// The tile within an icon's 1024-point canvas, as macOS lays icons out.
const TILE: f64 = 824.0;
/// How much larger than the mark's grid the icon draws the spark.
const SCALE: f64 = 1.1;
/// Half the tile, and its corner radius, on the icon canvas.
const TILE_HALF: f64 = TILE / 2.0;
const TILE_CORNER: f64 = 186.0;

fn fail(message: &str) -> ! {
    eprintln!("make-icon: {message}");
    std::process::exit(1);
}

fn rgb(hex: u32) -> (f64, f64, f64) {
    (((hex >> 16) & 0xff) as f64 / 255.0, ((hex >> 8) & 0xff) as f64 / 255.0, (hex & 0xff) as f64 / 255.0)
}

fn color(hex: u32) -> objc2::rc::Retained<NSColor> {
    let (r, g, b) = rgb(hex);
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0)
}

/// Thin lines, icon only: each outer end of the spark carried on, straight, past the tile's edge.
/// The menu bar item draws the spark alone.
const LINE_STROKE: f64 = 10.0;
/// How far past the spark each line runs; the tile's edge cuts it short.
const LINE_LENGTH: f64 = 600.0;

/// The spark's outer ends, each carried on in the direction its stroke was going, as paths.
/// An end counts as outer when it lies beyond the spark's inner ring, so the inner ends stay put.
fn edge_lines() -> Vec<String> {
    let mut lines = Vec::new();
    let strokes = ZIGZAGS.iter().map(|p| (*p, STROKE)).chain(RAYS.iter().map(|p| (*p, RAY_STROKE)));
    for (path, width) in strokes {
        let pts = mark::points(path);
        let last = pts.len() - 1;
        for (end, before) in [(pts[0], pts[1]), (pts[last], pts[last - 1])] {
            let (dx, dy) = (end.0 - before.0, end.1 - before.1);
            let len = dx.hypot(dy);
            if (end.0 - 512.0).hypot(end.1 - 512.0) > 300.0 {
                // One line either side of the stroke, continuing its edges out to the tile.
                let (ux, uy) = (dx / len, dy / len);
                let (nx, ny) = (-uy * width / 2.0, ux * width / 2.0);
                for side in [-1.0, 1.0] {
                    let start = (end.0 + side * nx, end.1 + side * ny);
                    let far = (start.0 + ux * LINE_LENGTH, start.1 + uy * LINE_LENGTH);
                    lines.push(format!("M {} {} L {} {}", start.0, start.1, far.0, far.1));
                }
            }
        }
    }
    lines
}

/// The icon's layers, top zigzag, bottom zigzag, rays and the thin lines, with their colours and strokes.
fn layers(v: &Variant) -> [(&'static str, Vec<String>, u32, f64); 4] {
    [
        ("top", vec![ZIGZAGS[0].to_string()], v.spark, STROKE),
        ("bottom", vec![ZIGZAGS[1].to_string()], v.spark, STROKE),
        ("rays", RAYS.iter().map(|p| p.to_string()).collect(), v.spark, RAY_STROKE),
        ("lines", edge_lines(), v.spark, LINE_STROKE),
    ]
}

/// Writes the layered icon document Icon Composer and `actool` read.
fn document(folder: &Path, v: &Variant) {
    let assets = folder.join("Assets");
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(&assets).unwrap_or_else(|e| fail(&format!("could not write {}: {e}", folder.display())));
    let header = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">"#;
    let mut entries = Vec::new();
    for (name, paths, hex, width) in layers(v) {
        let paths: String = paths.iter().map(|p| format!("<path d=\"{p}\"/>")).collect();
        let svg = format!(
            "{header}<g transform=\"rotate({} 512 512)\" fill=\"none\" stroke=\"#{hex:06x}\" stroke-width=\"{}\" stroke-linecap=\"square\" stroke-linejoin=\"miter\">{paths}</g></svg>\n",
            TURN_DEGREES as i64, width as i64
        );
        std::fs::write(assets.join(format!("{name}.svg")), svg).unwrap_or_else(|e| fail(&e.to_string()));
        entries.push(serde_json::json!({
            "image-name": format!("{name}.svg"),
            "name": name,
            "glass": true,
            "position": {"scale": SCALE, "translation-in-points": [0, 0]},
        }));
    }
    // The border, its stroke the same as the thin lines, set just inside the tile's edge. Unturned,
    // so its corners stay square to the icon: the tile's corner radius, on the layer's own scale.
    let half = TILE_HALF * SCALE - LINE_STROKE / 2.0;
    let radius = TILE_CORNER * SCALE - LINE_STROKE / 2.0;
    let border = format!(
        "{header}<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{radius}\" fill=\"none\" stroke=\"#{:06x}\" stroke-width=\"{LINE_STROKE}\"/></svg>\n",
        512.0 - half, 512.0 - half, 2.0 * half, 2.0 * half, v.spark
    );
    std::fs::write(assets.join("border.svg"), border).unwrap_or_else(|e| fail(&e.to_string()));
    entries.push(serde_json::json!({
        "image-name": "border.svg",
        "name": "border",
        "glass": true,
        "position": {"scale": SCALE, "translation-in-points": [0, 0]},
    }));
    let (r, g, b) = rgb(v.tile);
    // A solid tile; the strokes are glass, each lit on its own, with little translucency so
    // their colours stay true.
    let icon = serde_json::json!({
        "fill": {"solid": format!("srgb:{r:.5},{g:.5},{b:.5},1.00000")},
        "groups": [{
            "name": "Spark",
            "layers": entries,
            "shadow": {"kind": "neutral", "opacity": 0.5},
            "translucency": {"enabled": true, "value": 0.1},
            "specular": true,
            "lighting": "individual",
        }],
        "supported-platforms": {"squares": ["macOS"]},
    });
    std::fs::write(folder.join("icon.json"), serde_json::to_string_pretty(&icon).unwrap().replace("\": ", "\" : ")).unwrap_or_else(|e| fail(&e.to_string()));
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
    let t = NSAffineTransform::transform();
    t.translateXBy_yBy(0.0, side as f64);
    t.scaleXBy_yBy(scale, -scale);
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
        // The canvas is flipped, and shadows ignore that: a negative height falls downwards.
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
                true,
                None,
            );
        }
    })
    .unwrap_or_else(|| fail("could not frame an icon"))
}

/// The bundle's icon drawn flat, for the .icns.
fn flat(v: &Variant, side: usize) -> Option<Vec<u8>> {
    bitmap(side, || {
        color(v.tile).setFill();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(NSRect::new(NSPoint::new(100.0, 100.0), NSSize::new(TILE, TILE)), TILE_CORNER, TILE_CORNER).fill();
        // The border, drawn before the mark's turn so its corners stay square; as wide as the thin lines.
        let w = LINE_STROKE * SCALE * TILE / 1024.0;
        color(v.spark).setStroke();
        let border = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
            NSRect::new(NSPoint::new(100.0 + w / 2.0, 100.0 + w / 2.0), NSSize::new(TILE - w, TILE - w)),
            TILE_CORNER - w / 2.0,
            TILE_CORNER - w / 2.0,
        );
        border.setLineWidth(w);
        border.stroke();
        // The mark is drawn for the full canvas; here it is fitted to the tile, enlarged and turned.
        let m = NSAffineTransform::transform();
        m.translateXBy_yBy(512.0, 512.0);
        m.scaleBy(TILE / 1024.0 * SCALE);
        m.rotateByDegrees(TURN_DEGREES);
        m.translateXBy_yBy(-512.0, -512.0);
        m.concat();
        for (_, paths, hex, width) in layers(v) {
            color(hex).setStroke();
            for p in paths {
                let pts = mark::points(&p);
                let path = NSBezierPath::bezierPath();
                path.setLineWidth(width);
                path.setLineCapStyle(NSLineCapStyle::Square);
                path.setLineJoinStyle(NSLineJoinStyle::Miter);
                path.moveToPoint(NSPoint::new(pts[0].0, pts[0].1));
                for &(x, y) in &pts[1..] {
                    path.lineToPoint(NSPoint::new(x, y));
                }
                path.stroke();
            }
        }
    })
}

fn write(path: &Path, data: &[u8]) {
    std::fs::write(path, data).unwrap_or_else(|e| fail(&format!("could not write {}: {e}", path.display())));
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap_or_else(|_| fail("no repository"));
    let resources = root.join("Resources");
    let default = app_icon::variant(app_icon::DEFAULT).unwrap_or_else(|| fail("the default icon is not in the table"));
    let output: PathBuf = std::env::temp_dir().join(format!("velm-icon-{}", std::process::id()));
    std::fs::create_dir_all(&output).unwrap_or_else(|e| fail(&e.to_string()));

    // The bundle's icon, compiled for macOS 26 and later.
    let bundle_doc = resources.join("AppIcon.icon");
    document(&bundle_doc, default);
    let status = Command::new("/usr/bin/xcrun")
        .args(["actool", &bundle_doc.display().to_string(), "--compile", &output.display().to_string(), "--app-icon", "AppIcon", "--platform", "macosx", "--minimum-deployment-target", "26.0", "--output-partial-info-plist", &output.join("partial.plist").display().to_string()])
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap_or_else(|e| fail(&format!("could not run actool (is Xcode installed?): {e}")));
    if !status.success() {
        fail(&format!("actool failed with status {status}"));
    }
    std::fs::copy(output.join("Assets.car"), resources.join("Assets.car")).unwrap_or_else(|e| fail(&format!("actool did not produce Assets.car: {e}")));

    // Every icon Settings offers, as macOS 27 draws it, framed for the Dock.
    let tool = ictool();
    let icons = resources.join("Icons");
    let _ = std::fs::remove_dir_all(&icons);
    std::fs::create_dir_all(&icons).unwrap_or_else(|e| fail(&e.to_string()));
    for v in &VARIANTS {
        let doc = output.join(format!("{}.icon", v.key));
        document(&doc, v);
        let tile = output.join(format!("{}.png", v.key));
        render(&tool, &doc, &tile, 824);
        write(&icons.join(format!("{}.png", v.key)), &framed(&tile, 512));
        if v.key == app_icon::DEFAULT {
            write(&root.join("Docs/icon.png"), &framed(&tile, 256));
        }
    }

    // The .icns that actool writes stops at 256 pixels, so it is drawn here instead.
    let iconset = output.join("AppIcon.iconset");
    std::fs::create_dir_all(&iconset).unwrap_or_else(|e| fail(&e.to_string()));
    for (name, side) in [("16x16", 16), ("16x16@2x", 32), ("32x32", 32), ("32x32@2x", 64), ("128x128", 128), ("128x128@2x", 256), ("256x256", 256), ("256x256@2x", 512), ("512x512", 512), ("512x512@2x", 1024)] {
        let data = flat(default, side).unwrap_or_else(|| fail(&format!("could not draw the {side}-pixel icon")));
        write(&iconset.join(format!("icon_{name}.png")), &data);
    }
    let status = Command::new("/usr/bin/iconutil")
        .args(["-c", "icns", &iconset.display().to_string(), "-o", &resources.join("AppIcon.icns").display().to_string()])
        .status()
        .unwrap_or_else(|e| fail(&format!("could not run iconutil: {e}")));
    if !status.success() {
        fail(&format!("iconutil failed with status {status}"));
    }
    let _ = std::fs::remove_dir_all(&output);
    println!("Wrote Resources/AppIcon.icon, Assets.car, AppIcon.icns, Icons/ and Docs/icon.png");
}

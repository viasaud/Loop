//! Capture Text and Scan QR Code: the person drags a rectangle on the screen (macOS's own
//! `screencapture -i`), Vision reads the text or the code in it on this Mac, and the result goes
//! to the clipboard. Escape while picking leaves nothing behind and does nothing. The picture
//! lives in a private temporary folder for as long as the reading takes. Both need the Screen
//! Recording permission, asked for the first time they are used.

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSString, NSURL};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {
    static VNBarcodeSymbologyQR: &'static NSString;
    static VNBarcodeSymbologyMicroQR: &'static NSString;
    static VNBarcodeSymbologyAztec: &'static NSString;
    static VNBarcodeSymbologyDataMatrix: &'static NSString;
    static VNBarcodeSymbologyPDF417: &'static NSString;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

/// What came of one capture.
enum Outcome {
    /// Escape, or no picture was made.
    Cancelled,
    Found(String),
    Nothing,
}

/// Lets the person pick an area, then copies the text in it. Main thread.
pub fn text() {
    start(false);
}

/// Lets the person pick an area, then copies the QR code in it. Main thread.
pub fn qr_code() {
    start(true);
}

fn start(qr: bool) {
    // SAFETY: both only read or ask for the permission; the request shows macOS's own prompt.
    if !unsafe { CGPreflightScreenCaptureAccess() } {
        unsafe { CGRequestScreenCaptureAccess() };
        return;
    }
    static BUSY: AtomicBool = AtomicBool::new(false);
    super::job_once(&BUSY, move || capture(qr), move |_, outcome| match outcome {
        Outcome::Cancelled => {}
        Outcome::Found(text) => super::copy_and_chime(&text),
        Outcome::Nothing => {
            let (title, what) = if qr { ("No QR code found", "a QR code") } else { ("No text found", "any text") };
            let message = format!("Palm didn't find {what} in the area you picked.");
            crate::app::run_free(move || crate::app::notice(title, &message));
        }
    });
}

/// Picks an area into a private folder, reads it, and deletes the folder. Off the main thread,
/// since it waits for the person.
fn capture(qr: bool) -> Outcome {
    let Some(dir) = private_dir() else { return Outcome::Cancelled };
    let file = dir.join("area.png");
    let picked = pick_area(&file);
    let outcome = if picked && file.exists() {
        match read(&file, qr) {
            text if text.is_empty() => Outcome::Nothing,
            text => Outcome::Found(text),
        }
    } else {
        Outcome::Cancelled
    };
    std::fs::remove_dir_all(&dir).ok();
    outcome
}

/// A new folder only the user can open, in the user's own temporary folder.
fn private_dir() -> Option<PathBuf> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let dir = std::env::temp_dir().join(format!("palm-capture-{}-{nanos}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
    Some(dir)
}

/// Runs macOS's area picker, writing the picture to `file`; nothing is written if the person
/// presses Escape.
#[allow(clippy::disallowed_methods, reason = "this waits for as long as the person takes to drag out an area, which no deadline should cut short")]
fn pick_area(file: &Path) -> bool {
    std::process::Command::new("/usr/sbin/screencapture").args(["-i", "-x"]).arg(file).status().is_ok_and(|s| s.success())
}

/// The text, or the code's contents, Vision finds in the picture, with a line for each.
fn read(file: &Path, qr: bool) -> String {
    let Some(path) = file.to_str() else { return String::new() };
    // SAFETY: plain Objective-C calls on Vision's own classes with the argument types its headers
    // declare; every object is owned for the duration, and Vision may run on any thread.
    unsafe {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let options = NSDictionary::<NSString, AnyObject>::new();
        let handler: Allocated<AnyObject> = msg_send![class!(VNImageRequestHandler), alloc];
        let handler: Retained<AnyObject> = msg_send![handler, initWithURL: &*url, options: &*options];
        let request: Retained<AnyObject> = if qr {
            let request: Retained<AnyObject> = msg_send![class!(VNDetectBarcodesRequest), new];
            let kinds = NSArray::from_slice(&[VNBarcodeSymbologyQR, VNBarcodeSymbologyMicroQR, VNBarcodeSymbologyAztec, VNBarcodeSymbologyDataMatrix, VNBarcodeSymbologyPDF417]);
            let _: () = msg_send![&*request, setSymbologies: &*kinds];
            request
        } else {
            let request: Retained<AnyObject> = msg_send![class!(VNRecognizeTextRequest), new];
            // VNRequestTextRecognitionLevelAccurate.
            let _: () = msg_send![&*request, setRecognitionLevel: 0isize];
            let _: () = msg_send![&*request, setUsesLanguageCorrection: true];
            request
        };
        let requests = NSArray::from_slice(&[&*request]);
        let done: Result<(), Retained<NSError>> = msg_send![&*handler, performRequests: &*requests, error: _];
        let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&*request, results];
        if done.is_err() {
            return String::new();
        }
        // Vision lists lines from the top down already.
        let mut found: Vec<String> = Vec::new();
        for item in results.iter().flat_map(|r| r.iter()) {
            let text: Option<Retained<NSString>> = if qr {
                msg_send![&*item, payloadStringValue]
            } else {
                let top: Retained<NSArray<AnyObject>> = msg_send![&*item, topCandidates: 1usize];
                top.firstObject().and_then(|c| msg_send![&*c, string])
            };
            found.extend(text.map(|t| t.to_string()).filter(|t| !t.is_empty()));
        }
        found.join("\n")
    }
}

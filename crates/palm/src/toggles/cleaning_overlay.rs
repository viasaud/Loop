//! Cleaning mode's overlay: on every display a dark, borderless window above everything, saying
//! what is happening, with an Unlock button. Rebuilt when the displays change.

use crate::ui::font::font;
use crate::ui::theme::{palette, Color, Typo};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{define_class, msg_send, sel, MainThreadOnly};
use objc2_app_kit::{
    NSApplicationDidChangeScreenParametersNotification, NSBackingStoreType, NSButton, NSScreen, NSScreenSaverWindowLevel, NSTextAlignment,
    NSTextField, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;

const TITLE: &str = "Cleaning mode";
const HINT: &str = "Press Escape five times, or click Unlock.";
const BUTTON: &str = "Unlock";
const BUTTON_SIZE: NSSize = NSSize::new(96.0, 32.0);

define_class!(
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    struct OverlayWindow;

    impl OverlayWindow {
        /// A borderless window can't take clicks as the key window unless it says it may.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> Bool {
            Bool::YES
        }
    }
);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        /// Later, so this object isn't freed while it is still running.
        #[unsafe(method(unlock:))]
        fn unlock(&self, _sender: Option<&AnyObject>) {
            dispatch2::DispatchQueue::main().exec_async(super::end);
        }

        #[unsafe(method(screensChanged:))]
        fn screens_changed(&self, _n: &NSNotification) {
            dispatch2::DispatchQueue::main().exec_async(rebuild);
        }
    }
);

struct Overlay {
    target: Retained<Target>,
    windows: Vec<Retained<OverlayWindow>>,
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

/// Covers every display. Main thread.
pub fn show() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    hide();
    let target: Retained<Target> = unsafe { msg_send![super(mtm.alloc::<Target>().set_ivars(())), init] };
    // SAFETY: the target is retained by the overlay until `hide` removes it as the observer.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &target,
            sel!(screensChanged:),
            Some(NSApplicationDidChangeScreenParametersNotification),
            None,
        );
    }
    let windows = windows(mtm, &target);
    OVERLAY.with(|o| *o.borrow_mut() = Some(Overlay { target, windows }));
}

/// Takes the overlay down. Main thread.
pub fn hide() {
    if let Some(o) = OVERLAY.with(|o| o.borrow_mut().take()) {
        // SAFETY: the target was added as an observer by `show`.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(&o.target) };
        close(&o.windows);
    }
}

/// The displays changed: new windows for the new set.
fn rebuild() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    OVERLAY.with(|o| {
        if let Some(o) = o.borrow_mut().as_mut() {
            close(&std::mem::take(&mut o.windows));
            o.windows = windows(mtm, &o.target);
        }
    });
}

fn close(windows: &[Retained<OverlayWindow>]) {
    for w in windows {
        w.orderOut(None);
        w.close();
    }
}

fn windows(mtm: MainThreadMarker, target: &Target) -> Vec<Retained<OverlayWindow>> {
    NSScreen::screens(mtm).iter().map(|s| window(mtm, s.frame(), target)).collect()
}

fn label(mtm: MainThreadMarker, text: &str, typo: Typo, color: Color, frame: NSRect) -> Retained<NSTextField> {
    let l = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    l.setFont(Some(&font(typo)));
    l.setTextColor(Some(&color.ns()));
    l.setAlignment(NSTextAlignment::Center);
    l.setFrame(frame);
    l
}

fn window(mtm: MainThreadMarker, frame: NSRect, target: &Target) -> Retained<OverlayWindow> {
    let w: Retained<OverlayWindow> = unsafe {
        msg_send![
            super(mtm.alloc::<OverlayWindow>().set_ivars(())),
            initWithContentRect: frame,
            styleMask: NSWindowStyleMask::Borderless,
            backing: NSBackingStoreType::Buffered,
            defer: false
        ]
    };
    // SAFETY: the window is owned here and closed by `close`, never by AppKit on its own.
    unsafe { w.setReleasedWhenClosed(false) };
    w.setFrame_display(frame, false);
    w.setLevel(NSScreenSaverWindowLevel);
    // Solid black, so smudges show on the screen being wiped and nothing behind distracts.
    w.setOpaque(true);
    w.setHasShadow(false);
    w.setBackgroundColor(Some(&Color::BLACK.ns()));
    w.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::FullScreenAuxiliary);
    if let Some(content) = w.contentView() {
        let (width, mid) = (frame.size.width, frame.size.height / 2.0);
        let at = |y: f64, h: f64| NSRect::new(NSPoint::new(0.0, y), NSSize::new(width, h));
        content.addSubview(&label(mtm, TITLE, Typo::HEADING_32, palette::GRAY_10, at(mid + 8.0, 40.0)));
        content.addSubview(&label(mtm, HINT, Typo::COPY_16, palette::GRAY_10.alpha(0.7), at(mid - 28.0, 24.0)));
        let target: &AnyObject = target;
        // SAFETY: `unlock:` takes the sender, as a button's action does.
        let button = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(BUTTON), Some(target), Some(sel!(unlock:)), mtm) };
        button.setFont(Some(&font(Typo::BUTTON_14)));
        button.setFrame(NSRect::new(NSPoint::new((width - BUTTON_SIZE.width) / 2.0, mid - 84.0), BUTTON_SIZE));
        content.addSubview(&button);
    }
    w.orderFrontRegardless();
    w.makeKeyWindow();
    w
}

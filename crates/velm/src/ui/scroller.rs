//! The page's scroll knob: a thin rounded bar along the panel's trailing edge, drawn in place of
//! AppKit's overlay scroller, whose width, gap from the edge and ends it keeps to itself. It shows
//! while the page scrolls or the pointer is over it, fades a moment after, and can be dragged.

use super::theme::{ds, material};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSBezierPath, NSEvent, NSResponder, NSScrollView, NSTrackingArea, NSTrackingAreaOptions, NSView,
    NSViewBoundsDidChangeNotification, NSViewFrameDidChangeNotification,
};
use objc2_foundation::{MainThreadMarker, NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize};
use std::cell::Cell;

/// How wide the knob is, and its gap from the panel's trailing edge and its ends.
const KNOB_W: f64 = 3.0;
const SIDE_GAP: f64 = 2.0;
/// The strip along the edge that takes the pointer: a little wider than the knob, to grab.
const RAIL_W: f64 = 10.0;
/// The knob's shortest length, however long the page.
const MIN_LENGTH: f64 = 24.0;
/// How long the knob stays after the page stops scrolling, in seconds.
const LINGER: f64 = 1.0;

pub struct KnobIvars {
    scroll: Weak<NSScrollView>,
    hovering: Cell<bool>,
    /// While dragging, where on the knob it was taken, from its top.
    grab: Cell<Option<f64>>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[ivars = KnobIvars]
    pub struct ScrollKnob;

    impl ScrollKnob {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> Bool {
            Bool::YES
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(k) = self.knob() {
                // At the ends the knob is cut by the panel's rounded corner, kept the same gap
                // inside it as from the edge.
                let b = self.bounds();
                let r = material::MEDIUM_RADIUS - SIDE_GAP;
                let inner = NSRect::new(NSPoint::new(b.size.width - SIDE_GAP - r * 4.0, SIDE_GAP), NSSize::new(r * 4.0, b.size.height - SIDE_GAP * 2.0));
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(inner, r, r).addClip();
                // Between Geist's gray alpha 500, too faint on so thin a bar, and 600, too bright.
                ds::GRAY_ALPHA_500.mix(ds::GRAY_ALPHA_600, 0.5).ns().setFill();
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(k, KNOB_W / 2.0, KNOB_W / 2.0).fill();
            }
        }

        /// The page scrolled: the knob moves and shows.
        #[unsafe(method(pageScrolled:))]
        fn page_scrolled(&self, _n: &NSNotification) {
            self.setNeedsDisplay(true);
            self.show();
        }

        /// The page changed length: the knob changes with it, without showing.
        #[unsafe(method(pageResized:))]
        fn page_resized(&self, _n: &NSNotification) {
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(fade))]
        fn fade(&self) {
            if self.ivars().hovering.get() || self.ivars().grab.get().is_some() {
                return;
            }
            let animator: Retained<AnyObject> = unsafe { msg_send![self, animator] };
            let _: () = unsafe { msg_send![&animator, setAlphaValue: 0.0f64] };
        }

        /// Only where the page can scroll does the strip take the pointer.
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> *mut NSView {
            if self.knob().is_none() {
                return std::ptr::null_mut();
            }
            unsafe { msg_send![super(self), hitTest: point] }
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _e: &NSEvent) {
            self.ivars().hovering.set(true);
            if self.knob().is_some() {
                self.show();
            }
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _e: &NSEvent) {
            self.ivars().hovering.set(false);
            self.linger();
        }

        /// On the knob it is taken where pressed; elsewhere on the strip it jumps there first.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            let Some(k) = self.knob() else { return };
            let y = self.convertPoint_fromView(e.locationInWindow(), None).y;
            let grab = if y >= k.origin.y && y <= k.origin.y + k.size.height { y - k.origin.y } else { k.size.height / 2.0 };
            self.ivars().grab.set(Some(grab));
            self.show();
            self.drag_to(y);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            self.drag_to(self.convertPoint_fromView(e.locationInWindow(), None).y);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _e: &NSEvent) {
            self.ivars().grab.set(None);
            self.linger();
        }
    }
);

impl ScrollKnob {
    /// Puts the knob in `parent` over `scroll`'s trailing edge, in place of its own scroller.
    /// A scroll view lays out only its own parts, so the knob sits beside it, placed by `place`.
    pub fn attach(mtm: MainThreadMarker, scroll: &NSScrollView, parent: &NSView) -> Retained<ScrollKnob> {
        let this = Self::alloc(mtm).set_ivars(KnobIvars { scroll: Weak::new(scroll), hovering: Cell::new(false), grab: Cell::new(None) });
        let this: Retained<ScrollKnob> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.setAlphaValue(0.0);
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                <NSTrackingArea as objc2::AnyThread>::alloc(),
                NSRect::ZERO,
                NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveInKeyWindow | NSTrackingAreaOptions::InVisibleRect,
                Some(&this),
                None,
            )
        };
        this.addTrackingArea(&area);
        scroll.setHasVerticalScroller(false);
        parent.addSubview(&this);
        this.place(scroll.frame());
        let clip = scroll.contentView();
        clip.setPostsBoundsChangedNotifications(true);
        let center = NSNotificationCenter::defaultCenter();
        unsafe {
            center.addObserver_selector_name_object(&this, sel!(pageScrolled:), Some(NSViewBoundsDidChangeNotification), Some(&clip));
            if let Some(doc) = scroll.documentView() {
                doc.setPostsFrameChangedNotifications(true);
                center.addObserver_selector_name_object(&this, sel!(pageResized:), Some(NSViewFrameDidChangeNotification), Some(&doc));
            }
        }
        this
    }

    /// Along the trailing edge of the panel at `panel`, in the parent's coordinates.
    pub fn place(&self, panel: NSRect) {
        let x = panel.origin.x + panel.size.width - RAIL_W;
        self.setFrame(NSRect::new(NSPoint::new(x, panel.origin.y), NSSize::new(RAIL_W, panel.size.height)));
        self.setNeedsDisplay(true);
    }

    /// The page's length, the length on show, and how far down it is scrolled.
    fn extent(&self) -> Option<(f64, f64, f64)> {
        let scroll = self.ivars().scroll.load()?;
        let doc = scroll.documentView()?.frame().size.height;
        let clip = scroll.contentView().bounds();
        (doc > clip.size.height + 0.5).then_some((doc, clip.size.height, clip.origin.y))
    }

    /// The track the knob runs along, from its top, and its length.
    fn track(&self) -> (f64, f64) {
        (SIDE_GAP, (self.bounds().size.height - SIDE_GAP * 2.0).max(0.0))
    }

    /// Where the knob is, or nothing when the page fits.
    fn knob(&self) -> Option<NSRect> {
        let (doc, shown, offset) = self.extent()?;
        let (top, track) = self.track();
        let h = (shown / doc * track).clamp(MIN_LENGTH.min(track), track);
        let y = top + (offset / (doc - shown)).clamp(0.0, 1.0) * (track - h);
        let x = self.bounds().size.width - SIDE_GAP - KNOB_W;
        Some(NSRect::new(NSPoint::new(x, y), NSSize::new(KNOB_W, h)))
    }

    /// Scrolls the page so the knob's grabbed point sits at `y`.
    fn drag_to(&self, y: f64) {
        let (Some(grab), Some(k), Some((doc, shown, _)), Some(scroll)) = (self.ivars().grab.get(), self.knob(), self.extent(), self.ivars().scroll.load()) else {
            return;
        };
        let (top, track) = self.track();
        let travel = (track - k.size.height).max(1.0);
        let offset = ((y - grab - top) / travel).clamp(0.0, 1.0) * (doc - shown);
        let clip = scroll.contentView();
        clip.scrollToPoint(NSPoint::new(clip.bounds().origin.x, offset.round()));
        scroll.reflectScrolledClipView(&clip);
    }

    fn show(&self) {
        unsafe {
            let _: () = msg_send![objc2::class!(NSObject), cancelPreviousPerformRequestsWithTarget: self, selector: sel!(fade), object: std::ptr::null::<AnyObject>()];
        }
        self.setAlphaValue(1.0);
        self.linger();
    }

    /// Fades the knob a moment from now, unless the pointer is still on it then.
    fn linger(&self) {
        unsafe {
            let _: () = msg_send![objc2::class!(NSObject), cancelPreviousPerformRequestsWithTarget: self, selector: sel!(fade), object: std::ptr::null::<AnyObject>()];
            let _: () = msg_send![self, performSelector: sel!(fade), withObject: std::ptr::null::<AnyObject>(), afterDelay: LINGER];
        }
    }
}

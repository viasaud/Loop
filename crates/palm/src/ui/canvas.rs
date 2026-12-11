//! The one custom view everything is drawn in: a flipped `NSView` that hands its drawing, mouse and
//! key events to the app, tagged with which surface it is.

use super::num::{fl, index};
use super::geom::{Point, Rect};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventPhase, NSGraphicsContext, NSResponder, NSTrackingArea, NSTrackingAreaOptions, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect};
use std::cell::{Cell, RefCell};

/// Which of the app's drawing surfaces a canvas is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    Sidebar,
    Page,
    /// A menu or tooltip floating over the window (`app::overlay`), its canvas only as big as it.
    Overlay,
    /// The summary over the camera notch (`app::notch`).
    Notch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Down,
    Up,
    Drag,
    Move,
    Exit,
    Right,
}

pub struct CanvasIvars {
    pub surface: Cell<Surface>,
    tracking: RefCell<Option<Retained<NSTrackingArea>>>,
    /// Lets clicks through to what is under it: an overlay showing a tooltip, which can't be
    /// clicked.
    passes_clicks: Cell<bool>,
    /// The pixel buffers the view paints into and the layer shows: one on screen, one to paint,
    /// and a third while the window server is still letting go of an older one.
    buffers: RefCell<Vec<bitmap::Buffer>>,
    /// Which buffer the layer shows.
    shown: Cell<Option<usize>>,
    /// A later look at the buffers off screen is due, to let macOS reclaim them once free.
    settle_pending: Cell<bool>,
    /// A menu or tooltip's first frame fades in, starting this many points below where it ends.
    appear: Cell<Option<(f64, bool)>>,
    /// A closed menu or tooltip fading out: it takes no more pointer events.
    leaving: Cell<bool>,
    /// While something on the surface is moving (`ui::motion`), the display's own clock, which
    /// asks for a frame each time the screen is about to show one; none while nothing moves.
    ticker: RefCell<Option<Retained<objc2_quartz_core::CADisplayLink>>>,
}

define_class!(
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[ivars = CanvasIvars]
    pub struct CanvasView;

    impl CanvasView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        /// Only for drawing into something other than the layer (a snapshot of the view):
        /// on screen the view paints its own bitmap in `updateLayer`.
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = Rect::from_ns(self.bounds());
            crate::app::draw(self.ivars().surface.get(), bounds);
        }

        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            true
        }

        /// Paints the view into an 8-bit bitmap of exactly its size and hands that to the layer.
        /// Left to AppKit, a view on a wide-colour display is drawn through Core Animation's GPU
        /// path into half-float surfaces, two of them, plus caches: tens of megabytes a window.
        #[unsafe(method(updateLayer))]
        fn update_layer(&self) {
            self.paint_layer();
        }

        /// Moved to a screen of another resolution: painted again at the new one.
        #[unsafe(method(viewDidChangeBackingProperties))]
        fn view_did_change_backing_properties(&self) {
            unsafe { msg_send![super(self), viewDidChangeBackingProperties] }
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            if let Some(old) = self.ivars().tracking.borrow_mut().take() {
                self.removeTrackingArea(&old);
            }
            let options = NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    <NSTrackingArea as objc2::AnyThread>::alloc(),
                    NSRect::ZERO,
                    options,
                    Some(self),
                    None,
                )
            };
            self.addTrackingArea(&area);
            *self.ivars().tracking.borrow_mut() = Some(area);
            unsafe { msg_send![super(self), updateTrackingAreas] }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            // A click in the window's sidebar or page takes the keyboard there, out of any field.
            if let Some(w) = self.window() {
                w.makeFirstResponder(Some(self));
            }
            self.mouse(MouseKind::Down, event);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.mouse(MouseKind::Up, event);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.mouse(MouseKind::Drag, event);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            if self.ivars().surface.get() == Surface::Notch {
                let began = event.phase().contains(NSEventPhase::Began);
                let dy = if event.hasPreciseScrollingDeltas() { event.scrollingDeltaY() } else { event.scrollingDeltaY().signum() * crate::app::NOTCH_SCROLL_STEP };
                crate::app::notch_scroll(dy, began);
            } else {
                // SAFETY: the same event, handed on up the responder chain as before.
                unsafe { msg_send![super(self), scrollWheel: event] }
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.mouse(MouseKind::Move, event);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            self.mouse(MouseKind::Move, event);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, event: &NSEvent) {
            self.mouse(MouseKind::Exit, event);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.mouse(MouseKind::Right, event);
        }

        #[unsafe(method(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> *mut NSView {
            if self.ivars().passes_clicks.get() || (self.ivars().surface.get() == Surface::Overlay && on_anchor(self, point)) {
                return std::ptr::null_mut();
            }
            unsafe { msg_send![super(self), hitTest: point] }
        }

        /// The display is about to show a frame, and something on the surface is moving.
        #[unsafe(method(tick:))]
        fn tick(&self, _link: &AnyObject) {
            crate::app::frame_due(self.ivars().surface.get());
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if !crate::app::key(self.ivars().surface.get(), event) {
                unsafe { msg_send![super(self), keyDown: event] }
            }
        }
    }
);

impl CanvasView {
    pub fn new(mtm: MainThreadMarker, surface: Surface) -> Retained<CanvasView> {
        let this = Self::alloc(mtm).set_ivars(CanvasIvars {
            surface: Cell::new(surface),
            tracking: RefCell::new(None),
            passes_clicks: Cell::new(false),
            buffers: RefCell::new(Vec::new()),
            shown: Cell::new(None),
            settle_pending: Cell::new(false),
            appear: Cell::new(None),
            leaving: Cell::new(false),
            ticker: RefCell::new(None),
        });
        let view: Retained<CanvasView> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        // Painted again as the window is resized, never shown stretched.
        view.setLayerContentsRedrawPolicy(objc2_app_kit::NSViewLayerContentsRedrawPolicy::DuringViewResize);
        view
    }

    pub fn set_passes_clicks(&self, passes: bool) {
        self.ivars().passes_clicks.set(passes);
    }

    /// Asks for a frame at each of the display's frames while `moving`, at up to 60 a second (the
    /// notch's, 120), and
    /// stops asking when not. The clock holds the view, so it is let go, not paused, when still.
    pub fn keep_moving(&self, moving: bool) {
        let mut ticker = self.ivars().ticker.borrow_mut();
        match (moving, ticker.is_some()) {
            (true, false) => {
                let link: Option<Retained<objc2_quartz_core::CADisplayLink>> = unsafe { msg_send![self, displayLinkWithTarget: self, selector: objc2::sel!(tick:)] };
                if let Some(link) = link {
                    // The notch's panel is a large shape changing size, on a 120 Hz display on every
                    // Mac that has a notch: at 60 it judders, so it alone may take every frame.
                    let most = if self.ivars().surface.get() == Surface::Notch { 120.0 } else { 60.0 };
                    link.setPreferredFrameRateRange(objc2_quartz_core::CAFrameRateRange { minimum: 30.0, maximum: most, preferred: most });
                    unsafe { link.addToRunLoop_forMode(&objc2_foundation::NSRunLoop::mainRunLoop(), objc2_foundation::NSRunLoopCommonModes) };
                    *ticker = Some(link);
                }
            }
            (false, true) => {
                if let Some(link) = ticker.take() {
                    link.invalidate();
                }
            }
            _ => {}
        }
    }

    /// Fades the first frame in, starting `from_y` points below where it ends (above when
    /// negative); a `menu` grows too.
    pub fn appear_from(&self, from_y: f64, menu: bool) {
        self.ivars().appear.set(Some((from_y, menu)));
    }

    /// Fades the view out where it is, deaf to the pointer; its owner takes it away after
    /// `motion::VANISH`.
    pub fn vanish(&self) {
        self.ivars().leaving.set(true);
        self.ivars().passes_clicks.set(true);
        let layer: *mut AnyObject = unsafe { msg_send![self, layer] };
        if !layer.is_null() {
            unsafe { super::motion::vanish(layer) };
        }
    }

    fn paint_layer(&self) {
        let started = std::time::Instant::now();
        self.paint_layer_timed();
        if crate::perf::enabled() {
            crate::perf::slow(&format!("{:?} layer paint", self.ivars().surface.get()), started.elapsed());
        }
    }

    fn paint_layer_timed(&self) {
        let layer: *mut AnyObject = unsafe { msg_send![self, layer] };
        if layer.is_null() {
            return;
        }
        let bounds = self.bounds();
        let scale = self.window().map_or(2.0, |w| w.backingScaleFactor());
        let (w, h) = (index((bounds.size.width * scale).round().max(1.0)), index((bounds.size.height * scale).round().max(1.0)));
        let mut buffers = self.ivars().buffers.borrow_mut();
        if buffers.iter().any(|b| b.width != w || b.height != h) {
            buffers.clear();
            self.ivars().shown.set(None);
        }
        // A frame is only ever painted into a buffer nobody is showing: not the layer's, and
        // not one the window server still holds from a frame before. Painting into either is
        // seen, half drawn, as a flicker.
        let shown = self.ivars().shown.get();
        let free = buffers.iter().enumerate().find(|(at, buffer)| Some(*at) != shown && !buffer.in_use()).map(|(at, _)| at);
        let index = match free {
            Some(i) => i,
            None if buffers.len() < 3 => match bitmap::Buffer::new(w, h) {
                Some(b) => {
                    buffers.push(b);
                    buffers.len() - 1
                }
                None => return,
            },
            None => {
                // Every buffer is still on its way off screen: this frame waits for the next.
                let surface = self.ivars().surface.get();
                crate::perf::frame_waited(surface);
                crate::app::dispatch_after(1.0 / 120.0, move || crate::app::post(move |app| app.redraw(surface)));
                return;
            }
        };
        let Some(buffer) = buffers.get(index) else { return };
        // The sidebar and page paint every pixel with their opaque background, so they are
        // neither cleared first nor blended over what is behind them; an overlay is mostly
        // shadow, so it starts clear and is blended.
        let overlay = matches!(self.ivars().surface.get(), Surface::Overlay | Surface::Notch);
        buffer.paint(overlay, |ctx| unsafe {
            // Flipped, in points: the top-left of the view's bounds at the top-left pixel.
            bitmap::CGContextTranslateCTM(ctx, 0.0, fl(h));
            bitmap::CGContextScaleCTM(ctx, scale, -scale);
            bitmap::CGContextTranslateCTM(ctx, -bounds.origin.x, -bounds.origin.y);
            let ns: Option<Retained<NSGraphicsContext>> =
                msg_send![objc2::class!(NSGraphicsContext), graphicsContextWithCGContext: ctx.cast::<bitmap::CGContext>(), flipped: true];
            if let Some(ns) = ns {
                NSGraphicsContext::saveGraphicsState_class();
                NSGraphicsContext::setCurrentContext(Some(&ns));
                crate::app::draw(self.ivars().surface.get(), Rect::from_ns(bounds));
                NSGraphicsContext::restoreGraphicsState_class();
            }
        });
        unsafe {
            let _: () = msg_send![layer, setContentsScale: scale];
            let _: () = msg_send![layer, setOpaque: !overlay];
            let _: () = msg_send![layer, setContents: buffer.surface.cast::<AnyObject>()];
            if let Some((from_y, menu)) = self.ivars().appear.take() {
                super::motion::appear(layer, from_y, menu);
            }
        }
        self.ivars().shown.set(Some(index));
        if crate::perf::enabled() {
            let bytes: usize = buffers.iter().map(|b| b.width * b.height * 4).sum();
            crate::perf::buffers(self.ivars().surface.get(), buffers.len(), bytes);
        }
        drop(buffers);
        self.settle();
    }

    /// Lets macOS reclaim the buffers off screen, once the window server has let go of them;
    /// looks again shortly for any it still holds.
    pub fn settle(&self) {
        let shown = self.ivars().shown.get();
        let mut held = false;
        for (i, b) in self.ivars().buffers.borrow().iter().enumerate() {
            if Some(i) == shown {
                continue;
            }
            if b.in_use() {
                held = true;
            } else {
                b.set_volatile(true);
            }
        }
        if held && !self.ivars().settle_pending.replace(true) {
            let surface = self.ivars().surface.get();
            crate::app::dispatch_after(0.5, move || crate::app::post(move |app| app.settle_buffers(surface)));
        }
    }

    pub fn settle_done(&self) {
        self.ivars().settle_pending.set(false);
        self.settle();
    }

    fn mouse(&self, kind: MouseKind, event: &NSEvent) {
        if self.ivars().leaving.get() {
            return;
        }
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        crate::app::pointer(self.ivars().surface.get(), kind, Point::new(p.x, p.y));
    }
}

define_class!(
    /// The page's document view in the scroll view: as tall as the whole page, drawing nothing.
    /// The page's canvas lies in it in tiles round what is on show (`app::tiles`), so that a
    /// very tall page never needs pixels past what Core Animation takes.
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    pub struct DocumentView;

    impl DocumentView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl DocumentView {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<DocumentView> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

define_class!(
    /// Under an open menu, over the rest of the window: a click anywhere else closes the menu,
    /// and goes no further, as a click outside any menu does. It draws nothing, so it has no
    /// pixels of its own.
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    pub struct CatcherView;

    impl CatcherView {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            crate::app::dismiss_overlay();
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {
            crate::app::dismiss_overlay();
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, _event: &NSEvent) {
            crate::app::dismiss_overlay();
        }

        #[unsafe(method(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> *mut NSView {
            if on_anchor(self, point) {
                return std::ptr::null_mut();
            }
            unsafe { msg_send![super(self), hitTest: point] }
        }
    }
);

/// Whether `point`, in `view`'s superview's space (the window's content), is on the control an
/// open menu came from: a press there goes through whatever floats over it to the control, which
/// closes its menu, whether the press lands on the menu's shadow or beside it.
fn on_anchor(view: &NSView, point: NSPoint) -> bool {
    let Some(content) = (unsafe { view.superview() }) else { return false };
    crate::app::on_menu_anchor(Point::new(point.x, point.y), content.bounds().size.height)
}

impl CatcherView {
    pub fn new(mtm: MainThreadMarker) -> Retained<CatcherView> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }
}

/// A view's pixels: an `IOSurface`, which Core Animation shows as it is, without copying, painted
/// through Core Graphics as 8-bit premultiplied BGRA in Display P3, the format the display takes
/// as it is.
mod bitmap {
    use objc2_foundation::{NSDictionary, NSNumber, NSString};
    use std::ffi::c_void;

    pub type Ref = *mut c_void;

    const PREMULTIPLIED_FIRST: u32 = 2;
    const BYTE_ORDER_32_LITTLE: u32 = 2 << 12;

    /// Core Graphics' context, opaque, typed only so the Objective-C runtime accepts it.
    #[repr(C)]
    pub struct CGContext {
        _private: [u8; 0],
    }

    unsafe impl objc2::encode::RefEncode for CGContext {
        const ENCODING_REF: objc2::encode::Encoding = objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("CGContext", &[]));
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static kCGColorSpaceDisplayP3: *const c_void;
        fn CGColorSpaceCreateWithName(name: *const c_void) -> Ref;
        fn CGBitmapContextCreate(data: *mut c_void, w: usize, h: usize, bits: usize, row: usize, space: Ref, info: u32) -> Ref;
        fn CGContextClearRect(ctx: Ref, rect: objc2_foundation::NSRect);
        pub fn CGContextTranslateCTM(ctx: Ref, x: f64, y: f64);
        pub fn CGContextScaleCTM(ctx: Ref, x: f64, y: f64);
        fn CGContextRelease(ctx: Ref);
    }

    #[link(name = "IOSurface", kind = "framework")]
    unsafe extern "C" {
        fn IOSurfaceCreate(properties: *const c_void) -> Ref;
        fn IOSurfaceLock(surface: Ref, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceUnlock(surface: Ref, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceGetBaseAddress(surface: Ref) -> *mut c_void;
        fn IOSurfaceGetBytesPerRow(surface: Ref) -> usize;
        fn IOSurfaceIsInUse(surface: Ref) -> bool;
        fn IOSurfaceSetPurgeable(surface: Ref, state: u32, old: *mut u32) -> i32;
        fn IOSurfaceSetValue(surface: Ref, key: *const c_void, value: *const c_void);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
    }

    thread_local! {
        /// Display P3, the space Palm paints in and a Mac's display shows.
        static P3: Ref = unsafe { CGColorSpaceCreateWithName(kCGColorSpaceDisplayP3) };
    }

    pub struct Buffer {
        pub surface: Ref,
        pub width: usize,
        pub height: usize,
    }

    impl Buffer {
        pub fn new(width: usize, height: usize) -> Option<Buffer> {
            let n = |v: usize| NSNumber::numberWithUnsignedInteger(v);
            let keys = ["IOSurfaceWidth", "IOSurfaceHeight", "IOSurfaceBytesPerElement", "IOSurfaceBytesPerRow", "IOSurfacePixelFormat"].map(NSString::from_str);
            // Rows on 64-byte boundaries, as the GPU reads them.
            let row = (width * 4).div_ceil(64) * 64;
            let values = [n(width), n(height), n(4), n(row), n(usize::try_from(u32::from_be_bytes(*b"BGRA")).unwrap_or(0))];
            let keys: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
            let properties = NSDictionary::from_retained_objects(&keys, &values);
            let surface = unsafe { IOSurfaceCreate((&raw const *properties).cast::<c_void>()) };
            if surface.is_null() {
                return None;
            }
            // Tagged, so the pixels are colour-matched to the display like everything else.
            unsafe { IOSurfaceSetValue(surface, (&raw const *NSString::from_str("IOSurfaceColorSpace")).cast::<c_void>(), kCGColorSpaceDisplayP3) };
            Some(Buffer { surface, width, height })
        }

        pub fn in_use(&self) -> bool {
            unsafe { IOSurfaceIsInUse(self.surface) }
        }

        pub fn set_volatile(&self, volatile: bool) {
            unsafe { IOSurfaceSetPurgeable(self.surface, u32::from(volatile), std::ptr::null_mut()) };
        }

        /// Paints the buffer, clearing it first when asked.
        pub fn paint(&self, clear: bool, f: impl FnOnce(Ref)) {
            self.set_volatile(false);
            unsafe {
                if IOSurfaceLock(self.surface, 0, std::ptr::null_mut()) != 0 {
                    return;
                }
                let ctx = P3.with(|space| {
                    CGBitmapContextCreate(
                        IOSurfaceGetBaseAddress(self.surface),
                        self.width,
                        self.height,
                        8,
                        IOSurfaceGetBytesPerRow(self.surface),
                        *space,
                        PREMULTIPLIED_FIRST | BYTE_ORDER_32_LITTLE,
                    )
                });
                if !ctx.is_null() {
                    if clear {
                        CGContextClearRect(ctx, objc2_foundation::NSRect::new(objc2_foundation::NSPoint::ZERO, objc2_foundation::NSSize::new(crate::ui::num::fl(self.width), crate::ui::num::fl(self.height))));
                    }
                    f(ctx);
                    CGContextRelease(ctx);
                }
                IOSurfaceUnlock(self.surface, 0, std::ptr::null_mut());
            }
        }
    }

    impl Drop for Buffer {
        fn drop(&mut self) {
            unsafe { CFRelease(self.surface) };
        }
    }
}

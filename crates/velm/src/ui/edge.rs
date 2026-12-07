//! The page panel's edge: a one-point ring in a line's gray, even all round, and a soft shade the
//! window casts inside it from the top: the panel sits inside the window, sunk into it, never
//! above it. A view of its own over the panel, a point past it, so the shade stays put as the
//! page scrolls, a snapshot shows it, and it never takes a click.

use super::theme::material;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2::{define_class, msg_send, MainThreadOnly};
use objc2_app_kit::{NSBezierPath, NSGraphicsContext, NSResponder, NSShadow, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};

/// The shade cast inside the panel, (offset y down, blur, alpha of black).
const SHADE: (f64, f64, f64) = (2.0, 10.0, 0.6);

define_class!(
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    pub struct PanelEdge;

    impl PanelEdge {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let ring = self.bounds();
            let radius = material::MEDIUM_RADIUS + 1.0;
            let inset = NSRect::new(NSPoint::new(ring.origin.x + 1.0, ring.origin.y + 1.0), NSSize::new(ring.size.width - 2.0, ring.size.height - 2.0));

            // The shade: the window around the panel, cut out by the panel's shape, casts its
            // shadow inward; only what falls inside the panel is drawn.
            NSGraphicsContext::saveGraphicsState_class();
            let inner = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(inset, radius - 1.0, radius - 1.0);
            inner.addClip();
            let around = NSBezierPath::bezierPathWithRect(NSRect::new(NSPoint::new(-40.0, -40.0), NSSize::new(ring.size.width + 80.0, ring.size.height + 80.0)));
            around.appendBezierPath(&inner);
            around.setWindingRule(objc2_app_kit::NSWindingRule::EvenOdd);
            let shadow = NSShadow::new();
            let (dy, blur, alpha) = SHADE;
            // Not flipped: down is negative.
            shadow.setShadowOffset(NSSize::new(0.0, -dy));
            shadow.setShadowBlurRadius(blur);
            shadow.setShadowColor(Some(&super::theme::Color::BLACK.alpha(alpha).ns()));
            shadow.set();
            super::theme::Color::BLACK.ns().setFill();
            around.fill();
            NSGraphicsContext::restoreGraphicsState_class();

            // The ring: the band between the outer shape and one a point inside it, one line's
            // gray all round.
            let band = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(ring, radius, radius);
            band.appendBezierPath(&NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(inset, radius - 1.0, radius - 1.0));
            band.setWindingRule(objc2_app_kit::NSWindingRule::EvenOdd);
            material::BORDER.ns().setFill();
            band.fill();
        }

        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }

        #[unsafe(method(isOpaque))]
        fn is_opaque(&self) -> Bool {
            Bool::NO
        }
    }
);

impl PanelEdge {
    pub fn new(mtm: MainThreadMarker) -> Retained<PanelEdge> {
        let this = PanelEdge::alloc(mtm).set_ivars(());
        let edge: Retained<PanelEdge> = unsafe { msg_send![super(this), init] };
        // A layer of its own, so it stays over the layer-backed scroll view under it.
        edge.setWantsLayer(true);
        edge
    }

    /// Places the edge round the panel's frame `panel`.
    pub fn place(&self, panel: NSRect) {
        self.setFrame(NSRect::new(NSPoint::new(panel.origin.x - 1.0, panel.origin.y - 1.0), NSSize::new(panel.size.width + 2.0, panel.size.height + 2.0)));
        self.setNeedsDisplay(true);
    }
}

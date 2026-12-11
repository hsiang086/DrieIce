use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBox, NSBoxType, NSColor, NSCursor, NSEvent, NSTitlePosition, NSView};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize};

pub const SPLIT_DIVIDER_HIT_WIDTH: f64 = 9.0;
const SPLIT_DIVIDER_HAIRLINE_WIDTH: f64 = 1.0;
const SPLIT_DIVIDER_HAIRLINE_X: f64 = 4.0;
const MIN_SPLIT_RATIO: f64 = 0.25;
const MAX_SPLIT_RATIO: f64 = 0.75;

pub struct SplitDividerIvars {
    hairline: Retained<NSBox>,
    on_drag: Box<dyn Fn(f64)>,
    on_reset: Box<dyn Fn()>,
    dragging: Cell<bool>,
}

define_class!(
    // SAFETY:
    // - `NSView` has no special subclassing requirements beyond main-thread-only access.
    // - `SplitDividerView` does not implement `Drop` and holds no strong reference to any
    //   window or window controller (zero retain cycles).
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DrieIceSplitDividerView"]
    #[ivars = SplitDividerIvars]
    pub struct SplitDividerView;

    impl SplitDividerView {
        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, new_size: NSSize) {
            // SAFETY: Forwarding `setFrameSize:` to `NSView` superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), setFrameSize: new_size];
            }
            let x = ((new_size.width - SPLIT_DIVIDER_HAIRLINE_WIDTH) * 0.5)
                .floor()
                .max(0.0);
            self.ivars().hairline.setFrame(NSRect::new(
                NSPoint::new(x, 0.0),
                NSSize::new(SPLIT_DIVIDER_HAIRLINE_WIDTH, new_size.height.max(0.0)),
            ));
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            #[allow(deprecated)]
            let cursor = NSCursor::resizeLeftRightCursor();
            self.addCursorRect_cursor(self.bounds(), &cursor);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if event.clickCount() == 2 {
                self.ivars().dragging.set(false);
                (self.ivars().on_reset)();
            } else {
                self.ivars().dragging.set(true);
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if !self.ivars().dragging.get() {
                return;
            }
            // SAFETY: Reading `NSView.superview` on the main thread inside `mouseDragged:`.
            let Some(superview) = (unsafe { self.superview() }) else {
                return;
            };
            let loc = event.locationInWindow();
            let pt = superview.convertPoint_fromView(loc, None);
            let width = superview.bounds().size.width;
            if let Some(ratio) = compute_split_ratio(pt.x, width) {
                (self.ivars().on_drag)(ratio);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.ivars().dragging.set(false);
        }
    }

    unsafe impl NSObjectProtocol for SplitDividerView {}
);

impl SplitDividerView {
    /// Creates a `9px`-wide draggable split-view divider containing a centered `1px` Swiss hairline.
    /// Double-clicking invokes `on_reset`; dragging emits clamped ratios in `0.25..=0.75`.
    pub fn new(
        mtm: MainThreadMarker,
        hairline_color: &NSColor,
        on_drag: impl Fn(f64) + 'static,
        on_reset: impl Fn() + 'static,
    ) -> Retained<Self> {
        let hairline = NSBox::initWithFrame(
            mtm.alloc(),
            NSRect::new(
                NSPoint::new(SPLIT_DIVIDER_HAIRLINE_X, 0.0),
                NSSize::new(SPLIT_DIVIDER_HAIRLINE_WIDTH, 1.0),
            ),
        );
        hairline.setBoxType(NSBoxType::Custom);
        hairline.setTitlePosition(NSTitlePosition::NoTitle);
        hairline.setContentViewMargins(NSSize::new(0.0, 0.0));
        hairline.setCornerRadius(0.0);
        hairline.setBorderWidth(0.0);
        hairline.setFillColor(hairline_color);

        let initial_frame = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(SPLIT_DIVIDER_HIT_WIDTH, 1.0),
        );
        let this = mtm.alloc::<Self>().set_ivars(SplitDividerIvars {
            hairline,
            on_drag: Box::new(on_drag),
            on_reset: Box::new(on_reset),
            dragging: Cell::new(false),
        });
        // SAFETY: Standard `-[NSView initWithFrame:]` on allocated `SplitDividerView`.
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: initial_frame] };
        view.addSubview(&view.ivars().hairline);
        view
    }

    /// Positions the `9px` hit target centered at `x_center` (`x = x_center - 4.0`)
    /// and updates the inner `1px` hairline at `x = 4.0` spanning `height`.
    pub fn set_divider_frame(&self, x_center: f64, height: f64) {
        let h = height.max(0.0);
        self.setFrame(NSRect::new(
            NSPoint::new(x_center - SPLIT_DIVIDER_HAIRLINE_X, 0.0),
            NSSize::new(SPLIT_DIVIDER_HIT_WIDTH, h),
        ));
        self.ivars().hairline.setFrame(NSRect::new(
            NSPoint::new(SPLIT_DIVIDER_HAIRLINE_X, 0.0),
            NSSize::new(SPLIT_DIVIDER_HAIRLINE_WIDTH, h),
        ));
        if let Some(window) = self.window() {
            window.invalidateCursorRectsForView(self);
        }
    }

    /// Updates the `1px` Swiss hairline fill color (e.g. on Parchment/Obsidian theme switch).
    pub fn set_hairline_color(&self, color: &NSColor) {
        self.ivars().hairline.setFillColor(color);
    }
}

fn compute_split_ratio(x: f64, width: f64) -> Option<f64> {
    if !x.is_finite() || !width.is_finite() || width <= 1.0 {
        return None;
    }
    Some((x / width).clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_split_ratio_and_guards_invalid_widths() {
        assert_eq!(compute_split_ratio(500.0, 1000.0), Some(0.5));
        assert_eq!(compute_split_ratio(50.0, 1000.0), Some(0.25));
        assert_eq!(compute_split_ratio(-100.0, 1000.0), Some(0.25));
        assert_eq!(compute_split_ratio(950.0, 1000.0), Some(0.75));
        assert_eq!(compute_split_ratio(1200.0, 1000.0), Some(0.75));
        assert_eq!(compute_split_ratio(10.0, 1.0), None);
        assert_eq!(compute_split_ratio(10.0, 0.0), None);
        assert_eq!(compute_split_ratio(f64::NAN, 1000.0), None);
    }
}

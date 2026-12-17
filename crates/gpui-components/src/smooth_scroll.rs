//! Smooth (animated) scrolling for GPUI scroll containers.
//!
//! GPUI applies mouse-wheel deltas to a scroll offset instantly, and
//! `ScrollHandle::set_offset` jumps straight to its target, so scrolling
//! feels steppy. `SmoothScroller` owns a `ScrollHandle` plus the
//! animation state needed to chase a target offset over successive frames:
//! each frame moves a fraction of the remaining distance (capped per frame),
//! eased by construction, until the target is reached.
//!
//! Wheel events need care: a container's user `on_scroll` listener runs
//! *after* GPUI's built-in scroll listener in the bubble phase, so by the
//! time the event is seen the native delta has already been applied to the
//! offset. `SmoothScroller::wheel_event` undoes that delta (within the
//! same event dispatch, before the next frame is painted, so no jump is
//! ever shown) and records the intended destination as the new target.
//! Callers then schedule `SmoothScroller::tick` once per frame while it
//! reports still running; see `schedule_tick`.

use gpui::*;

/// Fraction of the remaining distance covered per animation frame.
const STEP_FRACTION: f32 = 0.4;
/// Cap on pixels moved in a single frame, so large jumps (scrolling back
/// to the top on a new query) glide instead of teleporting.
const MAX_STEP: f32 = 120.0;
/// Distance below which the scroll position snaps to its target.
const SNAP_DISTANCE: f32 = 0.5;

#[derive(Debug)]
pub struct SmoothScroller {
    handle: ScrollHandle,
    /// Destination scroll position (pixels scrolled down from the top)
    /// while an animation is in flight.
    target: Option<Pixels>,
    /// Last position this scroller set on the handle. A deviation means
    /// something else moved the offset (scrollbar drag, relayout clamp)
    /// and the chase is cancelled in favour of that change.
    last_set_position: Option<Pixels>,
    /// Whether a tick callback is already queued or looping.
    scheduled: bool,
    /// Waste no frames animating when the user prefers reduced motion:
    /// ticks snap straight to the target.
    reduced_motion: bool,
}

impl SmoothScroller {
    #[must_use]
    pub fn new() -> Self {
        Self {
            handle: ScrollHandle::new(),
            target: None,
            last_set_position: None,
            scheduled: false,
            reduced_motion: false,
        }
    }

    /// Mirrors the platform reduced-motion preference (see
    /// `App::reduce_motion`); views refresh it from render.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }

    #[must_use]
    pub fn handle(&self) -> &ScrollHandle {
        &self.handle
    }

    #[must_use]
    pub fn offset(&self) -> Point<Pixels> {
        self.handle.offset()
    }

    #[must_use]
    pub fn max_offset(&self) -> Point<Pixels> {
        self.handle.max_offset()
    }

    #[must_use]
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.handle.bounds()
    }

    /// Current scroll position: pixels scrolled down from the top.
    #[must_use]
    pub fn position(&self) -> Pixels {
        -self.handle.offset().y
    }

    /// Position this scroller will settle at: the in-flight animation
    /// target when one is running, otherwise the current position.
    /// Visibility checks must use this instead of `position`: while an
    /// animation is chasing its target, a row can be inside the lagging
    /// current viewport yet outside the viewport at the destination.
    #[must_use]
    pub fn destination_position(&self) -> Pixels {
        self.target
            .map_or_else(|| self.position(), |target| self.clamp_position(target))
    }

    fn max_position(&self) -> Pixels {
        self.handle.max_offset().y.max(px(0.))
    }

    fn clamp_position(&self, position: Pixels) -> Pixels {
        let position = position.max(px(0.));
        // `max_offset` stays zero until the first layout, so only clamp
        // against it once the container has bounds.
        if self.handle.bounds().size.height > px(0.) {
            position.min(self.max_position())
        } else {
            position
        }
    }

    fn set_position(&mut self, position: Pixels) {
        self.handle.set_offset(point(px(0.), -position));
        self.last_set_position = Some(position);
    }

    /// Animates towards `target` (pixels scrolled down from the top) over
    /// the following frames. Schedule ticks with `request_tick` (from a
    /// render or event handler, where a window is available) via the
    /// `schedule_tick` helper.
    pub fn scroll_to(&mut self, target: Pixels) {
        let target = self.clamp_position(target);
        if (target - self.position()).abs() <= px(SNAP_DISTANCE) {
            self.target = None;
            self.set_position(target);
            return;
        }
        self.target = Some(target);
    }

    /// Records the destination of a wheel delta that GPUI's built-in
    /// scroll handling has already applied, restores the pre-delta
    /// position, and lets the animation chase the destination. Returns
    /// true when this scroller consumed the delta (it is animating
    /// towards a destination past the current position), so nested
    /// containers can stop the event reaching ancestors while still
    /// chaining at the scroll limits.
    pub fn wheel_event(&mut self, event: &ScrollEvent, window: &Window) -> bool {
        let delta = event.delta.pixel_delta(window.line_height());
        // A vertical-only container: GPUI remaps a horizontal-only delta
        // onto the vertical axis.
        let delta_y = if delta.y == px(0.) { delta.x } else { delta.y };
        self.wheel(delta_y)
    }

    pub fn wheel(&mut self, delta_y: Pixels) -> bool {
        if delta_y == px(0.) {
            return false;
        }
        // GPUI added `delta_y` to `offset.y`, so the saved position went
        // from `before` to `before - delta_y`. Undo it for this frame and
        // animate to where the wheel was headed, accumulating onto any
        // animation already in flight.
        let before_native = self.position() + delta_y;
        let base = self.target.unwrap_or(before_native);
        let target = self.clamp_position(base - delta_y);
        let before = before_native.max(px(0.));
        self.set_position(before);
        if (target - before).abs() <= px(SNAP_DISTANCE) {
            self.target = None;
            false
        } else {
            self.target = Some(target);
            true
        }
    }

    /// Returns true when the caller should queue a tick loop (through
    /// `schedule_tick`). Only the first caller after the scroller goes
    /// idle gets true; later calls find the loop already queued.
    pub fn request_tick(&mut self) -> bool {
        if self.scheduled || self.target.is_none() {
            return false;
        }
        self.scheduled = true;
        true
    }

    /// Advances the animation by one frame. Returns true while still
    /// chasing the target; the caller should notify and queue the next
    /// frame for as long as it returns true.
    pub fn tick(&mut self) -> bool {
        let Some(target) = self.target else {
            self.scheduled = false;
            return false;
        };

        let current = self.position();
        if let Some(last) = self.last_set_position
            && (current - last).abs() > px(SNAP_DISTANCE)
        {
            // The offset moved without us (scrollbar drag, relayout
            // clamping the content): the user's change wins.
            self.target = None;
            self.scheduled = false;
            self.last_set_position = None;
            return false;
        }

        let target = self.clamp_position(target);
        let remaining = target - current;
        if self.reduced_motion || remaining.abs() <= px(SNAP_DISTANCE) {
            self.set_position(target);
            self.target = None;
            self.scheduled = false;
            return false;
        }

        let step = (remaining * STEP_FRACTION).clamp(px(-MAX_STEP), px(MAX_STEP));
        self.set_position(current + step);
        true
    }
}

impl Default for SmoothScroller {
    fn default() -> Self {
        Self::new()
    }
}

/// Queues `tick` to run on the next frame, re-queuing itself while it
/// returns true. Drives `SmoothScroller::tick` loops from any view
/// without each view hand-rolling the frame callback.
pub fn schedule_tick<V>(
    cx: &mut Context<'_, V>,
    window: &mut Window,
    mut tick: impl FnMut(&mut V, &mut Window, &mut Context<'_, V>) -> bool + 'static,
) where
    V: 'static,
{
    cx.on_next_frame(window, move |this, window, cx| {
        if tick(this, window, cx) {
            schedule_tick(cx, window, tick);
        }
    });
}

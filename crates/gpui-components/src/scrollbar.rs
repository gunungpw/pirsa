//! Local vertical scrollbar, replacing gpui-kit's `base::Scrollbar`.
//!
//! A trimmed copy of the kit's behavior: an absolute overlay that draws a
//! track and a draggable thumb over a [`ScrollHandle`]'s viewport. Visible
//! always (`.always()`) or on hover/scroll when the system auto-hides
//! scrollbars; fades in/out and expands the thumb on hover.

use std::cell::Cell;
use std::panic::Location;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::*;

use super::Theme;

const WIDTH: Pixels = px(4. * 2. + 8.);
const MIN_THUMB_SIZE: Pixels = px(48.);
const THUMB_WIDTH: Pixels = px(6.);
const THUMB_INSET: Pixels = px(4.);
const THUMB_ACTIVE_WIDTH: Pixels = px(8.);
const THUMB_ACTIVE_INSET: Pixels = px(4.);

const IDLE: Duration = Duration::from_secs(2);
const ENTER: Duration = Duration::from_millis(300);
const EXIT: Duration = Duration::from_millis(500);
const EXPAND: Duration = Duration::from_millis(300);

fn ease_in_cubic(t: f32) -> f32 {
    t * t * t
}

fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

#[derive(Clone, Copy)]
struct ScalarTransition {
    from: f32,
    target: f32,
    started_at: Instant,
    duration: Duration,
}

impl ScalarTransition {
    fn settled(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            target: value,
            started_at: now,
            duration: Duration::ZERO,
        }
    }

    fn sample(&self, now: Instant, ease: impl FnOnce(f32) -> f32) -> (f32, bool) {
        if (self.from - self.target).abs() <= f32::EPSILON || self.duration.is_zero() {
            return (self.target, false);
        }
        let linear = now.saturating_duration_since(self.started_at).as_secs_f32()
            / self.duration.as_secs_f32();
        if linear >= 1.0 {
            (self.target, false)
        } else {
            (
                self.from + (self.target - self.from) * ease(linear.clamp(0.0, 1.0)),
                true,
            )
        }
    }

    fn start(&mut self, from: f32, target: f32, duration: Duration, now: Instant) {
        self.from = from;
        self.target = target;
        self.started_at = now;
        self.duration = duration;
    }

    fn settle(&mut self, target: f32, now: Instant) {
        self.start(target, target, Duration::ZERO, now);
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // independent hover/drag/visibility flags
struct StateInner {
    hovered: bool,
    hovered_thumb: bool,
    dragging: Option<Pixels>,
    last_scroll_offset: Point<Pixels>,
    last_scroll_time: Option<Instant>,
    idle_scheduled: bool,
    visible: bool,
    fade: ScalarTransition,
    thumb_width: Pixels,
    width: ScalarTransition,
}

impl Default for StateInner {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            hovered: false,
            hovered_thumb: false,
            dragging: None,
            last_scroll_offset: point(px(0.), px(0.)),
            last_scroll_time: None,
            idle_scheduled: false,
            visible: false,
            fade: ScalarTransition::settled(0.0, now),
            thumb_width: THUMB_WIDTH,
            width: ScalarTransition::settled(THUMB_WIDTH.as_f32(), now),
        }
    }
}

#[derive(Clone)]
struct ScrollbarState(Rc<Cell<StateInner>>);

impl Default for ScrollbarState {
    fn default() -> Self {
        Self(Rc::new(Cell::new(StateInner::default())))
    }
}

impl ScrollbarState {
    fn get(&self) -> StateInner {
        self.0.get()
    }

    fn set(&self, inner: StateInner) {
        self.0.set(inner);
    }
}

/// The longitudinal thumb geometry (same math as the kit's scrollbar).
#[derive(Clone, Copy)]
struct ThumbGeometry {
    origin: Pixels,
    inset: Pixels,
    length: Pixels,
    travel: Pixels,
    extent: Pixels,
}

impl ThumbGeometry {
    fn new(
        origin: Pixels,
        track: Pixels,
        viewport: Pixels,
        content: Pixels,
        inset: Pixels,
        min_length: Pixels,
    ) -> Self {
        let logical_length = (viewport / content * track).max(min_length).min(track);
        let inset = inset.clamp(px(0.), logical_length / 2.);
        Self {
            origin,
            inset,
            length: logical_length - inset * 2.,
            travel: track - logical_length,
            extent: content - viewport,
        }
    }

    fn start(self, offset: Pixels) -> Pixels {
        self.origin + self.inset + (-offset / self.extent).clamp(0., 1.) * self.travel
    }

    fn offset(self, position: Pixels, grab: Pixels) -> Pixels {
        if self.travel <= px(0.) {
            return px(0.);
        }
        -self.extent * ((position - self.origin - self.inset - grab) / self.travel).clamp(0., 1.)
    }
}

/// A vertical scrollbar overlay for `handle`, styled from `theme`.
#[allow(missing_debug_implementations)]
pub struct Scrollbar {
    id: ElementId,
    handle: ScrollHandle,
    theme: Theme,
    always: bool,
    track: Option<Hsla>,
    thumb: Option<Hsla>,
}

impl Scrollbar {
    #[track_caller]
    #[must_use]
    pub fn vertical(handle: &ScrollHandle, theme: Theme) -> Self {
        let caller = Location::caller();
        Self {
            id: ElementId::CodeLocation(*caller),
            handle: handle.clone(),
            theme,
            always: false,
            track: None,
            thumb: None,
        }
    }

    #[must_use]
    pub fn always(mut self) -> Self {
        self.always = true;
        self
    }

    #[must_use]
    pub fn track(mut self, color: Hsla) -> Self {
        self.track = Some(color);
        self
    }

    #[must_use]
    pub fn thumb(mut self, color: Hsla) -> Self {
        self.thumb = Some(color);
        self
    }
}

#[allow(missing_debug_implementations)]
pub struct Prepared {
    state: ScrollbarState,
    viewport: Bounds<Pixels>,
    bar_hitbox: Hitbox,
    track_bounds: Bounds<Pixels>,
    thumb_bounds: Bounds<Pixels>,
    geometry: ThumbGeometry,
    active_geometry: ThumbGeometry,
    track_bg: Hsla,
    thumb_bg: Hsla,
    opacity: f32,
    radius: Pixels,
    visible: bool,
}

impl Element for Scrollbar {
    type RequestLayoutState = ();
    type PrepaintState = Option<Prepared>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style {
            position: Position::Absolute,
            flex_grow: 1.0,
            flex_shrink: 1.0,
            ..Style::default()
        };
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();

        (window.request_layout(style, None, cx), ())
    }

    #[allow(clippy::too_many_lines)] // one cohesive element pass
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let viewport = self.handle.bounds();
        let viewport_height = viewport.size.height;
        let content_height = self.handle.max_offset().y + viewport_height;
        if viewport_height <= px(0.) || content_height <= viewport_height {
            return None;
        }

        let state = window
            .use_state(cx, |_, _| ScrollbarState::default())
            .read(cx)
            .clone();

        let now = Instant::now();
        let always = self.always || !cx.should_auto_hide_scrollbars();
        let reduce_motion = cx.reduce_motion();

        let mut inner = state.get();
        let current_offset = self.handle.offset();
        if current_offset != inner.last_scroll_offset {
            inner.last_scroll_offset = current_offset;
            inner.last_scroll_time = Some(now);
        }
        let is_hovered = inner.hovered || inner.hovered_thumb;
        let is_dragging = inner.dragging.is_some();
        let recent_scroll = inner
            .last_scroll_time
            .is_some_and(|t| now.saturating_duration_since(t) < IDLE);
        let visible = always || is_hovered || is_dragging || recent_scroll;

        let target_opacity = if visible { 1.0 } else { 0.0 };
        if always || reduce_motion {
            inner.fade.settle(target_opacity, now);
        } else if (inner.fade.target - target_opacity).abs() > f32::EPSILON {
            let current = inner.fade.sample(now, |linear| linear).0;
            let full = if visible { ENTER } else { EXIT };
            let distance = (target_opacity - current).abs();
            let duration = full.mul_f32(distance);
            inner.fade.start(current, target_opacity, duration, now);
        }
        let (opacity, fade_running) = inner
            .fade
            .sample(now, if visible { |t| t } else { ease_in_cubic });
        if fade_running {
            window.request_animation_frame();
        }
        inner.visible = visible || opacity > 0.0;

        // Idle timer so the hold expires even without another event.
        if !is_hovered
            && !is_dragging
            && let Some(last) = inner.last_scroll_time
        {
            let elapsed = now.saturating_duration_since(last);
            if elapsed < IDLE && !inner.idle_scheduled {
                inner.idle_scheduled = true;
                let state = state.clone();
                let view_id = window.current_view();
                let delay = IDLE.saturating_sub(elapsed);
                window
                    .spawn(cx, async move |cx| {
                        cx.background_executor().timer(delay).await;
                        let mut inner = state.get();
                        inner.idle_scheduled = false;
                        state.set(inner);
                        cx.update(|_, cx| cx.notify(view_id)).ok();
                    })
                    .detach();
            }
        }

        let active_dimensions = is_dragging || (is_hovered && inner.hovered_thumb);
        let target_width = if active_dimensions {
            THUMB_ACTIVE_WIDTH
        } else {
            THUMB_WIDTH
        };
        if reduce_motion {
            inner.width.settle(target_width.as_f32(), now);
        } else if (inner.width.target - target_width.as_f32()).abs() > f32::EPSILON {
            let current = inner.width.sample(now, ease_out_cubic).0;
            inner
                .width
                .start(current, target_width.as_f32(), EXPAND, now);
        }
        let (width_value, width_running) = inner.width.sample(now, ease_out_cubic);
        if width_running {
            window.request_animation_frame();
        }
        inner.thumb_width = px(width_value);
        state.set(inner);

        let inset = if active_dimensions {
            THUMB_ACTIVE_INSET
        } else {
            THUMB_INSET
        };
        let scroll_position = self.handle.offset().y;
        let geometry = ThumbGeometry::new(
            viewport.origin.y,
            viewport_height,
            viewport_height,
            content_height,
            inset,
            MIN_THUMB_SIZE,
        );
        let active_geometry = ThumbGeometry::new(
            viewport.origin.y,
            viewport_height,
            viewport_height,
            content_height,
            THUMB_ACTIVE_INSET,
            MIN_THUMB_SIZE,
        );

        let track_x = viewport.origin.x + viewport.size.width - WIDTH;
        let track_bounds = Bounds::new(
            point(track_x, viewport.origin.y),
            size(WIDTH, viewport_height),
        );

        let thumb_top = geometry.start(scroll_position);
        let thumb_left = viewport.origin.x + viewport.size.width - inset - inner.thumb_width;
        let thumb_bounds = Bounds::new(
            point(thumb_left, thumb_top),
            size(inner.thumb_width, geometry.length),
        );

        let bar_hitbox = window
            .with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
                window.insert_hitbox(track_bounds, HitboxBehavior::Normal)
            });

        let radius = self
            .theme
            .radius_md
            .min(thumb_bounds.size.width / 2.)
            .min(thumb_bounds.size.height / 2.);

        let track_bg = self.track.unwrap_or(Hsla {
            a: 0.,
            ..self.theme.background
        });
        let thumb_bg = self.thumb.unwrap_or(Hsla {
            a: 0.9,
            ..self.theme.muted_foreground
        });

        Some(Prepared {
            state: state.clone(),
            viewport,
            bar_hitbox,
            track_bounds,
            thumb_bounds,
            geometry,
            active_geometry,
            track_bg,
            thumb_bg,
            opacity,
            radius,
            visible: inner.visible,
        })
    }

    #[allow(clippy::too_many_lines)] // one cohesive element pass
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let Some(prepaint) = prepaint.take() else {
            return;
        };
        let view_id = window.current_view();
        let state = prepaint.state.clone();

        window.with_content_mask(
            Some(ContentMask {
                bounds: prepaint.viewport,
            }),
            |window| {
                let track_bg = prepaint.track_bg.opacity(prepaint.opacity);
                let thumb_bg = prepaint.thumb_bg.opacity(prepaint.opacity);
                let track_bounds = prepaint.track_bounds;
                let thumb_bounds = prepaint.thumb_bounds;
                let radius = prepaint.radius;

                window.paint_layer(|window| {
                    if track_bg.a > 0.0 {
                        window.paint_quad(fill(track_bounds, track_bg));
                    }
                    window.paint_quad(fill(thumb_bounds, thumb_bg).corner_radii(radius));
                });

                // Wheel scrolling updates the last-scroll time while inside the bar.
                window.on_mouse_event({
                    let state = state.clone();
                    let handle = self.handle.clone();
                    let viewport = prepaint.viewport;
                    move |event: &ScrollEvent, phase, _, cx| {
                        if phase.bubble()
                            && viewport.contains(&event.position)
                            && handle.offset() != state.get().last_scroll_offset
                        {
                            let mut inner = state.get();
                            inner.last_scroll_offset = handle.offset();
                            inner.last_scroll_time = Some(Instant::now());
                            state.set(inner);
                            cx.notify(view_id);
                        }
                    }
                });

                // Hover tracking (reveals the bar in Hover mode, widens the thumb).
                window.on_mouse_event({
                    let state = state.clone();
                    let hitbox = prepaint.bar_hitbox.clone();
                    let thumb_bounds = prepaint.thumb_bounds;
                    move |event: &MouseMoveEvent, _, window, cx| {
                        let mut inner = state.get();
                        let mut changed = false;
                        let bar_hovered = hitbox.is_hovered(window);
                        if inner.hovered != bar_hovered {
                            inner.hovered = bar_hovered;
                            changed = true;
                        }
                        let thumb_hovered = bar_hovered && thumb_bounds.contains(&event.position);
                        if inner.hovered_thumb != thumb_hovered {
                            inner.hovered_thumb = thumb_hovered;
                            changed = true;
                        }
                        if changed {
                            state.set(inner);
                            cx.notify(view_id);
                        }
                    }
                });

                // Press: grab the thumb, or jump so the thumb centers on the click.
                if prepaint.visible {
                    window.on_mouse_event({
                        let state = state.clone();
                        let handle = self.handle.clone();
                        let hitbox = prepaint.bar_hitbox.clone();
                        let thumb_bounds = prepaint.thumb_bounds;
                        let geometry = prepaint.geometry;
                        let active_geometry = prepaint.active_geometry;
                        move |event: &MouseDownEvent, phase, window, cx| {
                            if phase.bubble()
                                && event.button == MouseButton::Left
                                && hitbox.is_hovered(window)
                            {
                                cx.stop_propagation();
                                let mut inner = state.get();
                                if thumb_bounds.contains(&event.position) {
                                    let grab = event.position.y - thumb_bounds.origin.y;
                                    inner.dragging = Some(grab);
                                    let offset_y = active_geometry.offset(event.position.y, grab);
                                    handle.set_offset(point(handle.offset().x, offset_y));
                                } else {
                                    let center = geometry.length / 2.;
                                    let offset_y = geometry.offset(event.position.y, center);
                                    handle.set_offset(point(handle.offset().x, offset_y));
                                }
                                state.set(inner);
                                cx.notify(view_id);
                            }
                        }
                    });
                }

                // Drag the thumb.
                window.on_mouse_event({
                    let state = state.clone();
                    let handle = self.handle.clone();
                    let active_geometry = prepaint.active_geometry;
                    move |event: &MouseMoveEvent, _, _, cx| {
                        let Some(grab) = state.get().dragging else {
                            return;
                        };
                        if !event.dragging() {
                            return;
                        }
                        cx.stop_propagation();
                        let offset_y = active_geometry.offset(event.position.y, grab);
                        let current = handle.offset();
                        if current.y != offset_y {
                            handle.set_offset(point(current.x, offset_y));
                            cx.notify(view_id);
                        }
                    }
                });

                // Release ends the drag.
                window.on_mouse_event({
                    let state = state.clone();
                    let handle = self.handle.clone();
                    let active_geometry = prepaint.active_geometry;
                    move |event: &MouseUpEvent, phase, _, cx| {
                        let Some(grab) = state.get().dragging else {
                            return;
                        };
                        if phase.bubble() && event.button == MouseButton::Left {
                            let offset_y = active_geometry.offset(event.position.y, grab);
                            let current = handle.offset();
                            handle.set_offset(point(current.x, offset_y));
                            let mut inner = state.get();
                            inner.dragging = None;
                            state.set(inner);
                            cx.notify(view_id);
                        }
                    }
                });
            },
        );
    }
}

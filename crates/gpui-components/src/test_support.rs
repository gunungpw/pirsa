//! Minimal headless UI observation and test-driving helpers, local to Pirsa
//! (replaces gpui-kit's `gpui_base::test_support` / `gpui_kit::test`).
//!
//! `TestSupportExt::test_support()` wraps an identified GPUI element in a
//! transparent forwarding element that records its last-painted bounds and
//! visibility in a thread-local registry. `TestWindowExt` adds `find`,
//! `click`, `press`, `input`, and `scroll` helpers built on public GPUI
//! event-dispatch APIs.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, Hitbox, InputEvent as _, InspectorElementId,
    InteractiveElement, Keystroke, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, ScrollDelta, ScrollEvent, SharedString, Styled, Visibility, Window, px,
};

/// Owned facts from the last paint of an observed element.
#[derive(Clone, Debug)]
pub struct ElementSnapshot {
    path: Vec<ElementId>,
    bounds: Bounds<Pixels>,
    visible: bool,
    font_family: SharedString,
}

impl ElementSnapshot {
    #[must_use]
    pub fn path(&self) -> &[ElementId] {
        &self.path
    }

    #[must_use]
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    #[must_use]
    pub fn visible(&self) -> bool {
        self.visible
    }

    /// The text font family in effect for this element when it painted.
    #[must_use]
    pub fn font_family(&self) -> &SharedString {
        &self.font_family
    }
}

#[allow(missing_debug_implementations)]
pub struct Registration {
    window: usize,
    global_id: GlobalElementId,
    facts: RefCell<ElementSnapshot>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let _ = REGISTRY.try_with(|registry| {
            if let Ok(mut registry) = registry.try_borrow_mut()
                && let Some(entries) = registry.get_mut(&self.window)
            {
                entries.remove(&self.global_id);
                if entries.is_empty() {
                    registry.remove(&self.window);
                }
            }
        });
    }
}

type Registry = HashMap<usize, HashMap<GlobalElementId, Weak<Registration>>>;

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(HashMap::new());
}

fn window_key(window: &Window) -> usize {
    Rc::as_ptr(window.text_system()) as usize
}

/// Look up the element with `id` in the window's last drawn frame.
pub fn try_find(window: &Window, id: &ElementId) -> Option<ElementSnapshot> {
    let key = window_key(window);
    let mut matches: Vec<ElementSnapshot> = REGISTRY.with(|registry| {
        let registry = registry.borrow();
        let entries = registry.get(&key)?;
        Some(
            entries
                .values()
                .filter_map(Weak::upgrade)
                .filter(|entry| entry.global_id.last() == Some(id))
                .map(|entry| entry.facts.borrow().clone())
                .collect(),
        )
    })?;
    matches.sort_unstable_by_key(|entry| (entry.bounds.origin.y, entry.bounds.origin.x));
    assert!(
        matches.len() <= 1,
        "ambiguous ElementId {id:?}; matches: {:?}",
        matches.iter().map(|entry| &entry.path).collect::<Vec<_>>()
    );
    matches.pop()
}

/// Like [`try_find`], panicking with the reported problem when absent.
#[track_caller]
pub fn find(window: &Window, id: &ElementId) -> ElementSnapshot {
    try_find(window, id).unwrap_or_else(|| panic!("missing ElementId {id:?}"))
}

/// Observes identified elements for `find`/`try_find` queries.
pub trait TestSupportExt:
    Element<PrepaintState = Option<Hitbox>> + InteractiveElement + Sized
{
    fn test_support(self) -> Observed<Self> {
        Observed::new(self)
    }
}

impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement> TestSupportExt for E {}

/// Transparent forwarding element that records its bounds and visibility in
/// the frame it paints.
#[allow(missing_debug_implementations)]
pub struct Observed<E> {
    inner: E,
}

impl<E: Element> Observed<E> {
    pub fn test_support(self) -> Self {
        self
    }

    fn new(inner: E) -> Self {
        assert!(
            Element::id(&inner).is_some(),
            "test_support requires an existing ElementId"
        );
        Self { inner }
    }
}

impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement> Element for Observed<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = (Option<Hitbox>, Rc<Registration>);

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.inner)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let global_id = id.expect("observed elements have an ID");
        let facts = ElementSnapshot {
            path: global_id.to_vec(),
            bounds,
            visible: false,
            font_family: window.text_style().font_family,
        };
        let registration =
            window.with_element_state(global_id, |state: Option<Rc<Registration>>, window| {
                let registration = state.unwrap_or_else(|| {
                    Rc::new(Registration {
                        window: window_key(window),
                        global_id: global_id.clone(),
                        facts: RefCell::new(facts.clone()),
                    })
                });
                *registration.facts.borrow_mut() = facts;
                REGISTRY.with(|registry| {
                    registry
                        .borrow_mut()
                        .entry(registration.window)
                        .or_default()
                        .insert(global_id.clone(), Rc::downgrade(&registration));
                });
                (registration.clone(), registration)
            });
        (
            self.inner
                .prepaint(id, inspector, bounds, layout, window, cx),
            registration,
        )
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        paint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let style = self
            .inner
            .interactivity()
            .compute_style(id, paint.0.as_ref(), window, cx);
        let clipped = bounds
            .intersect(&window.content_mask().bounds)
            .intersect(&Bounds::new(gpui::Point::default(), window.viewport_size()));
        {
            let mut facts = paint.1.facts.borrow_mut();
            facts.visible = style.visibility != Visibility::Hidden
                && style.opacity.unwrap_or(1.) > 0.
                && clipped.size.width > px(0.)
                && clipped.size.height > px(0.);
            facts.font_family = window.text_style().font_family;
        }
        self.inner
            .paint(id, inspector, bounds, layout, &mut paint.0, window, cx);
    }
}

impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement + Styled> Styled
    for Observed<E>
{
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        self.inner.style()
    }
}

impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement> InteractiveElement
    for Observed<E>
{
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.inner.interactivity()
    }

    fn track_focus(mut self, focus: &gpui::FocusHandle) -> Self {
        self.inner = self.inner.track_focus(focus);
        self
    }
}

impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement + gpui::ParentElement>
    gpui::ParentElement for Observed<E>
{
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.inner.extend(elements);
    }
}

impl<E: Element<PrepaintState = Option<Hitbox>> + gpui::StatefulInteractiveElement>
    gpui::StatefulInteractiveElement for Observed<E>
{
}

/// Headless interaction helpers on a test [`Window`].
pub trait TestWindowExt {
    fn find(&self, id: impl Into<ElementId>) -> ElementSnapshot;
    fn try_find(&self, id: impl Into<ElementId>) -> Option<ElementSnapshot>;
    /// Invalidates cached facts and completes a frame.
    fn render_frame(&mut self, cx: &mut App);
    fn click(&mut self, id: impl Into<ElementId>, cx: &mut App);
    fn scroll(&mut self, id: impl Into<ElementId>, delta: ScrollDelta, cx: &mut App);
    fn press(&mut self, key: &str, cx: &mut App);
    fn input(&mut self, text: &str, cx: &mut App);
}

impl TestWindowExt for Window {
    fn find(&self, id: impl Into<ElementId>) -> ElementSnapshot {
        let id = id.into();
        find(self, &id)
    }

    fn try_find(&self, id: impl Into<ElementId>) -> Option<ElementSnapshot> {
        try_find(self, &id.into())
    }

    fn render_frame(&mut self, cx: &mut App) {
        self.refresh();
        self.draw(cx).clear(cx);
    }

    fn click(&mut self, id: impl Into<ElementId>, cx: &mut App) {
        let id = id.into();
        self.render_frame(cx);
        let position = find(self, &id).bounds.center();
        let modifiers = self.modifiers();
        window_move_pointer(self, position, None, modifiers, cx);
        window_mouse_down(self, position, MouseButton::Left, modifiers, cx);
        window_mouse_up(self, position, MouseButton::Left, modifiers, cx);
    }

    fn scroll(&mut self, id: impl Into<ElementId>, delta: ScrollDelta, cx: &mut App) {
        let id = id.into();
        self.render_frame(cx);
        let position = find(self, &id).bounds.center();
        let modifiers = self.modifiers();
        window_move_pointer(self, position, None, modifiers, cx);
        self.dispatch_event(
            ScrollEvent {
                position,
                delta,
                modifiers,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        self.render_frame(cx);
    }

    fn press(&mut self, key: &str, cx: &mut App) {
        let key = Keystroke::parse_with_os(key, cx.platform_info().os)
            .unwrap_or_else(|error| panic!("invalid test keystroke: {error}"));
        self.render_frame(cx);
        // Native control keys should only dispatch their bindings: a
        // propagated submit/completion action must not insert text afterward.
        let key = if matches!(key.key.as_str(), "enter" | "tab") {
            self.dispatch_event(
                gpui::KeyDownEvent {
                    keystroke: key.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                cx,
            );
            key
        } else {
            let key = key.with_simulated_ime();
            self.dispatch_keystroke(key.clone(), cx);
            key
        };
        self.dispatch_event(gpui::KeyUpEvent { keystroke: key }.to_platform_input(), cx);
        self.render_frame(cx);
    }

    fn input(&mut self, text: &str, cx: &mut App) {
        self.render_frame(cx);
        for character in text.chars() {
            let text = character.to_string();
            let mut key = Keystroke::parse_with_os(&text, cx.platform_info().os)
                .expect("a Unicode character is a valid GPUI keystroke");
            key.key_char = Some(text);
            self.dispatch_keystroke(key, cx);
            self.render_frame(cx);
        }
    }
}

fn window_move_pointer(
    window: &mut Window,
    position: gpui::Point<Pixels>,
    pressed_button: Option<MouseButton>,
    modifiers: gpui::Modifiers,
    cx: &mut App,
) {
    window.dispatch_event(
        MouseMoveEvent {
            position,
            pressed_button,
            modifiers,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

fn window_mouse_down(
    window: &mut Window,
    position: gpui::Point<Pixels>,
    button: MouseButton,
    modifiers: gpui::Modifiers,
    cx: &mut App,
) {
    window.dispatch_event(
        MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

fn window_mouse_up(
    window: &mut Window,
    position: gpui::Point<Pixels>,
    button: MouseButton,
    modifiers: gpui::Modifiers,
    cx: &mut App,
) {
    window.dispatch_event(
        MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

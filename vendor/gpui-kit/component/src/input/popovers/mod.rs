mod caret_anchored;
mod code_action_menu;
mod completion_menu;
mod diagnostic_popover;
mod hover_popover;

pub(crate) use caret_anchored::*;
pub(crate) use code_action_menu::*;
pub(crate) use completion_menu::*;
pub(crate) use diagnostic_popover::*;
pub(crate) use hover_popover::*;

use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Stateful, StyleRefinement, Styled as _, Window, div,
};

use crate::{ActiveTheme, ThemeStyled as _};

pub(super) fn render_markdown(
    id: impl Into<ElementId>,
    markdown: impl Into<SharedString>,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    // Vendored prune (Phase 3a): component::text (TextView) was pruned, so
    // hover/completion documentation renders as plain text. Pirsa's plain
    // single-line inputs never trigger these popovers.
    div()
        .id(id)
        .text_xs()
        .child(markdown.into().to_string())
        .into_any_element()
}

pub(super) fn editor_popover(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .occlude()
        .popover_style(cx)
        .text_xs()
        .p_1()
}

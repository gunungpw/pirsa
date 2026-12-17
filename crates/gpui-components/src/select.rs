//! Local font-picker dropdown, replacing gpui-kit's `Select` /
//! `SearchableVec` / `IndexPath` for Pirsa's three Settings font pickers.
//!
//! Keeps the kit API shape used by the settings view (`SelectState::new`,
//! `.searchable(true)`, `Select::new(state).w(px(320.))`, and
//! `SelectEvent::Confirm(Some(name))`) while implementing a compact popup:
//! trigger, search-by-typing filter, arrow navigation, Enter to confirm,
//! Escape/click-outside to dismiss.

use gpui::prelude::FluentBuilder as _;
use gpui::*;

use super::{TestSupportExt, Theme};

/// One position in a selectable list (kept as a distinct type to preserve the
/// kit call shape).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexPath(usize);

impl IndexPath {
    #[must_use]
    pub fn new(index: usize) -> Self {
        Self(index)
    }
}

/// The string list a [`SelectState`] chooses from.
#[derive(Debug, Clone)]
pub struct SearchableVec<T> {
    items: Vec<T>,
}

impl<T> SearchableVec<T> {
    #[must_use]
    pub fn new(items: Vec<T>) -> Self {
        Self { items }
    }
}

/// Source of select labels. Only `SearchableVec<String>` exists today.
pub trait SelectSource {
    type Value: Clone + PartialEq;
    fn items(&self) -> &[Self::Value];
    fn label(value: &Self::Value) -> &str;
    fn matches(value: &Self::Value, query: &str) -> bool;
}

impl SelectSource for SearchableVec<String> {
    type Value = String;

    fn items(&self) -> &[String] {
        &self.items
    }

    fn label(value: &String) -> &str {
        value.as_str()
    }

    fn matches(value: &String, query: &str) -> bool {
        value.to_lowercase().contains(query)
    }
}

/// Events emitted by a [`SelectState`].
#[allow(missing_debug_implementations)]
pub enum SelectEvent<D: SelectSource> {
    Confirm(Option<D::Value>),
}

impl<D: SelectSource> Clone for SelectEvent<D> {
    fn clone(&self) -> Self {
        match self {
            Self::Confirm(value) => Self::Confirm(value.clone()),
        }
    }
}

/// Select state: committed selection, popup state, and filter query.
#[allow(missing_debug_implementations)]
pub struct SelectState<D: SelectSource> {
    source: D,
    selected: Option<usize>,
    searchable: bool,
    open: bool,
    query: String,
    /// Index into `source` of the keyboard-highlighted row while open.
    highlighted: Option<usize>,
    focus_handle: FocusHandle,
    list_focus: FocusHandle,
    bounds: Bounds<Pixels>,
}

impl<D: SelectSource + 'static> SelectState<D> {
    pub fn new(
        source: D,
        selected: Option<IndexPath>,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let len = source.items().len();
        let selected = selected.map(|index| index.0).filter(|index| *index < len);
        Self {
            source,
            selected,
            searchable: false,
            open: false,
            query: String::new(),
            highlighted: selected,
            focus_handle: cx.focus_handle(),
            list_focus: cx.focus_handle(),
            bounds: Bounds::default(),
        }
    }

    #[must_use]
    pub fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    fn selected_label(&self) -> String {
        self.selected
            .and_then(|index| self.source.items().get(index))
            .map_or_else(
                || "Please select".to_owned(),
                |value| D::label(value).to_owned(),
            )
    }

    /// Indices into `source` matching the current query, in source order.
    fn filtered(&self) -> Vec<usize> {
        let query = self.query.trim().to_lowercase();
        self.source
            .items()
            .iter()
            .enumerate()
            .filter(|(_, value)| query.is_empty() || D::matches(value, &query))
            .map(|(index, _)| index)
            .collect()
    }

    fn open_menu(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = true;
        self.query.clear();
        self.highlighted = self.selected;
        let focus = self.list_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open = false;
        self.query.clear();
        let focus = self.focus_handle.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn confirm(&mut self, index: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(value) = self.source.items().get(index).cloned() else {
            return;
        };
        self.selected = Some(index);
        self.open = false;
        self.query.clear();
        let focus = self.focus_handle.clone();
        window.focus(&focus, cx);
        cx.emit(SelectEvent::Confirm(Some(value)));
        cx.notify();
    }

    fn move_highlight(&mut self, delta: isize) {
        let filtered = self.filtered();
        if filtered.is_empty() {
            self.highlighted = None;
            return;
        }
        let current = self
            .highlighted
            .and_then(|index| filtered.iter().position(|candidate| *candidate == index));
        let next = match (current, delta) {
            (Some(position), 1) => (position + 1) % filtered.len(),
            (Some(position), _) => (position + filtered.len() - 1) % filtered.len(),
            (None, 1) => 0,
            (None, _) => filtered.len() - 1,
        };
        self.highlighted = Some(filtered[next]);
    }

    fn reset_highlight(&mut self) {
        self.highlighted = self.filtered().first().copied();
    }

    fn on_trigger_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.open
            && !event.keystroke.modifiers.modified()
            && matches!(event.keystroke.key.as_str(), "enter" | "space" | "down")
        {
            cx.stop_propagation();
            self.open_menu(window, cx);
        }
    }

    fn on_list_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let modified = event.keystroke.modifiers.modified();
        match key {
            "escape" => {
                cx.stop_propagation();
                self.close_menu(window, cx);
            }
            "enter" => {
                if let Some(index) = self.highlighted {
                    cx.stop_propagation();
                    self.confirm(index, window, cx);
                }
            }
            "down" => {
                cx.stop_propagation();
                self.move_highlight(1);
                cx.notify();
            }
            "up" => {
                cx.stop_propagation();
                self.move_highlight(-1);
                cx.notify();
            }
            "backspace" => {
                cx.stop_propagation();
                self.query.pop();
                self.reset_highlight();
                cx.notify();
            }
            _ if !modified && self.searchable => {
                let typed = event
                    .keystroke
                    .key_char
                    .clone()
                    .or_else(|| (key.chars().count() == 1).then(|| key.to_owned()));
                if let Some(text) = typed {
                    cx.stop_propagation();
                    self.query.push_str(&text);
                    self.reset_highlight();
                    cx.notify();
                }
            }
            _ => {}
        }
    }
}

impl<D: SelectSource + 'static> EventEmitter<SelectEvent<D>> for SelectState<D> {}

#[allow(clippy::too_many_lines)] // one cohesive view render
impl<D: SelectSource + 'static> Render for SelectState<D> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme = Theme::global(cx);
        let open = self.open;
        let focused = self.focus_handle.is_focused(window);
        let selected_label = self.selected_label();
        let entity_id = cx.entity_id();

        let trigger = div()
            .id(("select-trigger", entity_id))
            .test_support()
            .track_focus(&self.focus_handle)
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .h_8()
            .w_full()
            .px_2p5()
            .rounded(theme.radius_md)
            .border_1()
            .border_color(if open || focused {
                theme.accent
            } else {
                theme.border
            })
            .bg(theme.secondary)
            .text_sm()
            .text_color(theme.foreground)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_menu(window, cx);
            }))
            .on_key_down(cx.listener(Self::on_trigger_key_down))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .truncate()
                    .child(selected_label),
            )
            .child(div().text_color(theme.muted_foreground).child(if open {
                "▴"
            } else {
                "▾"
            }));

        let popup = open.then(|| {
            let filtered = self.filtered();
            let query_empty = self.query.is_empty();
            let search_label = if query_empty {
                "Search…".to_owned()
            } else {
                self.query.clone()
            };
            let list_focus = self.list_focus.clone();
            let entity_id_for_list = entity_id;
            let panel = div()
                .id(("select-popup", entity_id))
                .occlude()
                .track_focus(&list_focus)
                .on_key_down(cx.listener(Self::on_list_key_down))
                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    this.close_menu(window, cx);
                }))
                .w(px(320.))
                .flex()
                .flex_col()
                .bg(theme.background)
                .border_1()
                .border_color(theme.border)
                .rounded(theme.radius_md)
                .shadow_md()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h_8()
                        .px_2p5()
                        .border_b_1()
                        .border_color(theme.border)
                        .text_sm()
                        .text_color(if query_empty {
                            theme.muted_foreground
                        } else {
                            theme.foreground
                        })
                        .child(search_label),
                )
                .child(
                    div()
                        .id(("select-list", entity_id_for_list))
                        .flex()
                        .flex_col()
                        .max_h(px(280.))
                        .overflow_y_scroll()
                        .when(filtered.is_empty(), |this| {
                            this.child(
                                div()
                                    .px_2p5()
                                    .py_2()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child("No matches"),
                            )
                        })
                        .children(filtered.into_iter().map(|index| {
                            let label = D::label(&self.source.items()[index]).to_owned();
                            let selected = self.selected == Some(index);
                            let highlighted = self.highlighted == Some(index);
                            div()
                                .id(("select-option", index))
                                .flex()
                                .items_center()
                                .h_8()
                                .px_2p5()
                                .text_sm()
                                .text_color(if selected {
                                    theme.accent
                                } else {
                                    theme.foreground
                                })
                                .when(highlighted, |this| this.bg(theme.secondary))
                                .hover(|style| style.bg(theme.secondary))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.confirm(index, window, cx);
                                }))
                                .child(label)
                        })),
                );

            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .attach(self.bounds, Anchor::BottomLeft)
                    .offset(point(px(0.), px(4.)))
                    .child(panel),
            )
        });

        div()
            .relative()
            .w_full()
            .child(
                canvas(
                    {
                        let entity = cx.entity();
                        move |bounds, _, cx| {
                            entity.update(cx, |state, _| state.bounds = bounds);
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(trigger)
            .children(popup)
    }
}

/// Builder element wrapping a `SelectState` at a fixed width.
#[derive(IntoElement)]
#[allow(missing_debug_implementations)]
pub struct Select<D: SelectSource + 'static> {
    state: Entity<SelectState<D>>,
    width: Option<Pixels>,
}

impl<D: SelectSource + 'static> Select<D> {
    #[must_use]
    pub fn new(state: &Entity<SelectState<D>>) -> Self {
        Self {
            state: state.clone(),
            width: None,
        }
    }

    #[must_use]
    pub fn w(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }
}

impl<D: SelectSource + 'static> RenderOnce for Select<D> {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .w(self.width.unwrap_or(px(320.)))
            .relative()
            .child(self.state)
    }
}

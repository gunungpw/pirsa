//! Local single-line text input, replacing gpui-kit's `Input` /
//! `InputState` for Pirsa's launcher search box and Settings text fields.
//!
//! Built on GPUI's `EntityInputHandler` (IME/marked text + typed characters)
//! plus a small action set for editing keys, clipboard, and Enter. Keeps the
//! kit API shape Pirsa uses: `InputState::new`, `.placeholder`,
//! `.default_value`, `.value()`, `.focus_handle(cx)`, `.set_value(...)`,
//! `Input::new(&state)`, and `InputEvent::{Change, PressEnter, Focus, Blur}`.

use std::ops::Range;

use gpui::*;

use super::{TestSupportExt, Theme};

actions!(
    pirsa_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        WordLeft,
        WordRight,
        DeleteWordLeft,
        DeleteWordRight,
        Paste,
        Cut,
        Copy,
        Enter
    ]
);

const CONTEXT: &str = "PirsaInput";

/// Keys bound for the input context. Called from `bind_default_keys`.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("ctrl-h", Backspace, Some(CONTEXT)),
        KeyBinding::new("ctrl-backspace", DeleteWordLeft, Some(CONTEXT)),
        KeyBinding::new("delete", Delete, Some(CONTEXT)),
        KeyBinding::new("ctrl-delete", DeleteWordRight, Some(CONTEXT)),
        KeyBinding::new("left", Left, Some(CONTEXT)),
        KeyBinding::new("ctrl-left", WordLeft, Some(CONTEXT)),
        KeyBinding::new("right", Right, Some(CONTEXT)),
        KeyBinding::new("ctrl-right", WordRight, Some(CONTEXT)),
        KeyBinding::new("shift-left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("shift-right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("home", Home, Some(CONTEXT)),
        KeyBinding::new("end", End, Some(CONTEXT)),
        KeyBinding::new("ctrl-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("ctrl-c", Copy, Some(CONTEXT)),
        KeyBinding::new("ctrl-x", Cut, Some(CONTEXT)),
        KeyBinding::new("ctrl-v", Paste, Some(CONTEXT)),
        KeyBinding::new("enter", Enter, Some(CONTEXT)),
    ]);
}

/// Events emitted by an [`InputState`].
#[derive(Clone, Debug)]
#[allow(dead_code)] // kit-shaped event surface; Focus/Blur and PressEnter payload are unused by Pirsa today
#[allow(missing_debug_implementations)]
pub enum InputEvent {
    Change,
    PressEnter { secondary: bool, shift: bool },
    Focus,
    Blur,
}

/// Single-line input state: text, selection, IME marked range, and layout
/// info captured during paint for hit testing.
#[allow(missing_debug_implementations)]
pub struct InputState {
    focus_handle: FocusHandle,
    value: String,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
}

impl InputState {
    pub fn new(_window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle().tab_stop(true).tab_index(0),
            value: String::new(),
            placeholder: SharedString::default(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
        }
    }

    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub fn default_value(mut self, value: impl Into<String>) -> Self {
        self.value = sanitize_single_line(&value.into());
        let end = self.value.len();
        self.selected_range = end..end;
        self
    }

    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }

    /// Programmatically replaces the text without emitting `Change` (so the
    /// state machine's `sync_input` cannot loop).
    pub fn set_value(
        &mut self,
        value: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let value = sanitize_single_line(&value.into());
        self.value = value;
        let end = self.value.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn char_before(&self, offset: usize) -> Option<(usize, char)> {
        self.value[..offset].char_indices().next_back()
    }

    fn char_after(&self, offset: usize) -> Option<(usize, char)> {
        self.value[offset..]
            .char_indices()
            .next()
            .map(|(i, c)| (offset + i, c))
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.char_before(offset).map_or(0, |(index, _)| index)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.char_after(offset)
            .map_or(self.value.len(), |(index, c)| index + c.len_utf8())
    }

    fn previous_word_boundary(&self, offset: usize) -> usize {
        let mut cursor = offset;
        while let Some((index, c)) = self.char_before(cursor) {
            if !c.is_whitespace() {
                break;
            }
            cursor = index;
        }
        while let Some((index, c)) = self.char_before(cursor) {
            if c.is_whitespace() {
                break;
            }
            cursor = index;
        }
        cursor
    }

    fn next_word_boundary(&self, offset: usize) -> usize {
        let mut cursor = offset;
        while let Some((index, c)) = self.char_after(cursor) {
            if !c.is_whitespace() {
                break;
            }
            cursor = index + c.len_utf8();
        }
        while let Some((index, c)) = self.char_after(cursor) {
            if c.is_whitespace() {
                break;
            }
            cursor = index + c.len_utf8();
        }
        cursor
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<'_, Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<'_, Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.selected_range.is_empty() {
            let target = self.previous_boundary(self.cursor_offset());
            self.move_to(target, window, cx);
        } else {
            let start = self.selected_range.start;
            self.move_to(start, window, cx);
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.selected_range.is_empty() {
            let target = self.next_boundary(self.selected_range.end);
            self.move_to(target, window, cx);
        } else {
            let end = self.selected_range.end;
            self.move_to(end, window, cx);
        }
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<'_, Self>) {
        let target = self.previous_word_boundary(self.cursor_offset());
        self.move_to(target, window, cx);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<'_, Self>) {
        let target = self.next_word_boundary(self.cursor_offset());
        self.move_to(target, window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<'_, Self>) {
        let target = self.previous_boundary(self.cursor_offset());
        self.select_to(target, window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<'_, Self>) {
        let target = self.next_boundary(self.cursor_offset());
        self.select_to(target, window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.selected_range = 0..self.value.len();
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<'_, Self>) {
        let end = self.value.len();
        self.move_to(end, window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if prev == self.cursor_offset() {
                // Nothing to delete here: let an enclosing binding handle it.
                cx.propagate();
                return;
            }
            self.select_to(prev, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if next == self.cursor_offset() {
                // Nothing to delete here: let an enclosing binding (e.g. the
                // launcher's DeleteClipboard) handle it.
                cx.propagate();
                return;
            }
            self.select_to(next, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.selected_range.is_empty() {
            let prev = self.previous_word_boundary(self.cursor_offset());
            if prev == self.cursor_offset() {
                cx.propagate();
                return;
            }
            self.select_to(prev, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.selected_range.is_empty() {
            let next = self.next_word_boundary(self.cursor_offset());
            if next == self.cursor_offset() {
                cx.propagate();
                return;
            }
            self.select_to(next, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.value[self.selected_range.clone()].to_owned(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.value[self.selected_range.clone()].to_owned(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    #[allow(clippy::unused_self)]
    fn enter(&mut self, _: &Enter, _window: &mut Window, cx: &mut Context<'_, Self>) {
        cx.emit(InputEvent::PressEnter {
            secondary: false,
            shift: false,
        });
        cx.propagate();
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.value.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.value.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.value.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.value.len();
        }
        line.closest_index_for_x(position.x - bounds.left())
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.is_selecting = true;
        let focus = self.focus_handle.clone();
        window.focus(&focus, cx);
        let offset = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(offset, window, cx);
        } else {
            self.move_to(offset, window, cx);
        }
    }

    fn on_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.is_selecting && event.dragging() {
            let offset = self.index_for_mouse_position(event.position);
            self.select_to(offset, window, cx);
        }
    }

    fn apply_replacement(&mut self, range: Range<usize>, new_text: &str) -> (usize, String) {
        let new_text = sanitize_single_line(new_text);
        let old = self.value.clone();
        self.value = format!("{}{}{}", &old[..range.start], new_text, &old[range.end..]);
        let cursor = range.start + new_text.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range.take();
        (new_text.len(), old)
    }
}

impl Focusable for InputState {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<InputEvent> for InputState {}

/// Replaces line breaks with spaces (single-line input behavior).
fn sanitize_single_line(text: &str) -> String {
    if text.contains(['\r', '\n']) {
        text.replace("\r\n", " ").replace(['\r', '\n'], " ")
    } else {
        text.to_owned()
    }
}

impl EntityInputHandler for InputState {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.value[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<usize> {
        Some(self.value.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let (_, old) = self.apply_replacement(range, new_text);
        if old != self.value {
            cx.emit(InputEvent::Change);
        }
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let (inserted_len, old) = self.apply_replacement(range.clone(), new_text);
        self.marked_range = (!new_text.is_empty()).then(|| range.start..range.start + inserted_len);
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = self.value[range.start..range.start + inserted_len]
            .encode_utf16()
            .count();
        self.selected_range = new_selected_range_utf16.map_or_else(
            || range.start + inserted_len..range.start + inserted_len,
            |selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            },
        );
        self.selection_reversed = false;
        if old != self.value {
            cx.emit(InputEvent::Change);
        }
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.value {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(range.start),
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(range.end),
                bounds.bottom(),
            ),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&position)?;
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.value {
            return None;
        }
        let utf8_index = last_layout.closest_index_for_x(line_point.x);
        Some(self.offset_to_utf16(utf8_index))
    }
}

struct PrePaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

/// Draws the input text, selection, cursor, and registers the platform input
/// handler for IME / typed text.
struct TextElement {
    input: Entity<InputState>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrePaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let theme = Theme::global(cx);
        let input = self.input.read(cx);
        let content = input.value.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();

        let (display_text, text_color) = if content.is_empty() {
            (input.placeholder.clone(), theme.muted_foreground)
        } else {
            (SharedString::from(content), style.color)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(marked_range) = input.marked_range.as_ref() {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let cursor_x = line.x_for_index(cursor);
        let (selection, cursor_quad) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_x, bounds.top()),
                        size(px(1.5), bounds.bottom() - bounds.top()),
                    ),
                    theme.accent,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(
                            bounds.left() + line.x_for_index(selected_range.start),
                            bounds.top(),
                        ),
                        point(
                            bounds.left() + line.x_for_index(selected_range.end),
                            bounds.bottom(),
                        ),
                    ),
                    theme.accent.opacity(0.25),
                )),
                None,
            )
        };
        PrePaintState {
            line: Some(line),
            cursor: cursor_quad,
            selection,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        if let Some(line) = prepaint.line.take() {
            let _ = line.paint(
                bounds.origin,
                window.line_height(),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            if focus_handle.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
            self.input.update(cx, |input, _| {
                input.last_layout = Some(line);
                input.last_bounds = Some(bounds);
            });
        }
    }
}

/// Builder element rendering an [`InputState`] with optional box styling.
#[derive(IntoElement)]
#[allow(missing_debug_implementations)]
pub struct Input {
    state: Entity<InputState>,
    id: Option<ElementId>,
    style: StyleRefinement,
    appearance: bool,
    bordered: bool,
    focus_bordered: bool,
}

impl Input {
    #[must_use]
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            id: None,
            style: StyleRefinement::default(),
            appearance: true,
            bordered: true,
            focus_bordered: true,
        }
    }

    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    #[must_use]
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }

    #[must_use]
    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    #[must_use]
    pub fn focus_bordered(mut self, focus_bordered: bool) -> Self {
        self.focus_bordered = focus_bordered;
        self
    }
}

impl Styled for Input {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Input {
    #[allow(clippy::too_many_lines)]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::global(cx);
        let state = self.state;
        let focus_handle = state.read(cx).focus_handle.clone();
        let focused = focus_handle.is_focused(window);
        let element_id = self
            .id
            .unwrap_or_else(|| ElementId::View(state.entity_id()));

        let mut root = div()
            .id(element_id)
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&focus_handle)
            .cursor(CursorStyle::IBeam)
            .flex()
            .items_center();

        if self.appearance {
            root = root
                .h_8()
                .px_2p5()
                .rounded(theme.radius_md)
                .bg(theme.secondary)
                .border_1()
                .border_color(if focused && self.focus_bordered {
                    theme.accent
                } else if self.bordered {
                    theme.border
                } else {
                    transparent_black()
                })
                .text_sm();
        }
        root = root
            .text_color(theme.foreground)
            .font_weight(FontWeight::SEMIBOLD);

        let on_mouse_down_state = state.clone();
        let on_mouse_up_state = state.clone();
        let on_mouse_up_out_state = state.clone();
        let on_mouse_move_state = state.clone();
        root = root
            .child(TextElement {
                input: state.clone(),
            })
            .on_action(send_action(&state, InputState::backspace))
            .on_action(send_action(&state, InputState::delete))
            .on_action(send_action(&state, InputState::left))
            .on_action(send_action(&state, InputState::right))
            .on_action(send_action(&state, InputState::select_left))
            .on_action(send_action(&state, InputState::select_right))
            .on_action(send_action(&state, InputState::select_all))
            .on_action(send_action(&state, InputState::home))
            .on_action(send_action(&state, InputState::end))
            .on_action(send_action(&state, InputState::word_left))
            .on_action(send_action(&state, InputState::word_right))
            .on_action(send_action(&state, InputState::delete_word_left))
            .on_action(send_action(&state, InputState::delete_word_right))
            .on_action(send_action(&state, InputState::paste))
            .on_action(send_action(&state, InputState::cut))
            .on_action(send_action(&state, InputState::copy))
            .on_action(send_action(&state, InputState::enter))
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                on_mouse_down_state.update(cx, |input, cx| {
                    input.on_mouse_down(event, window, cx);
                });
            })
            .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                on_mouse_up_state.update(cx, |input, cx| {
                    input.on_mouse_up(event, window, cx);
                });
            })
            .on_mouse_up_out(MouseButton::Left, move |event, window, cx| {
                on_mouse_up_out_state.update(cx, |input, cx| {
                    input.on_mouse_up(event, window, cx);
                });
            })
            .on_mouse_move(move |event, window, cx| {
                on_mouse_move_state.update(cx, |input, cx| {
                    input.on_mouse_move(event, window, cx);
                });
            });

        root.style().refine(&self.style);
        root
    }
}

/// Builds an action handler that forwards `action` to the state entity.
fn send_action<A: Action + 'static>(
    state: &Entity<InputState>,
    handler: fn(&mut InputState, &A, &mut Window, &mut Context<'_, InputState>),
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |action, window, cx| {
        state.update(cx, |input, cx| handler(input, action, window, cx));
    }
}

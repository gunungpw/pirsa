//! Row, footer-hint, and inline text rendering helpers.

use super::*;

pub(super) fn footer_hint(
    id: &'static str,
    label: &'static str,
    color: Hsla,
    shortcut: Option<String>,
    palette: Palette,
    action: AppAction,
    cx: &mut Context<'_, LauncherView>,
) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .flex()
        .items_center()
        .gap_1()
        .px_1()
        .py_1()
        .rounded(palette.radius_sm)
        .cursor_pointer()
        .hover(|style| style.bg(palette.secondary))
        .when_some(shortcut, |row, key| row.child(kbd_combo(&key, palette)))
        .child(div().text_color(color).child(label))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.apply_action(action.clone(), window, cx);
        }))
        .into_any_element()
}
impl Render for LauncherView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if self.focus_input {
            let focus = self.input.read(cx).focus_handle(cx).clone();
            window.focus(&focus, cx);
            self.focus_input = false;
        }

        let palette = Self::palette(cx);
        let show_empty =
            self.launcher.mode != LauncherMode::Calculator && self.launcher.rows.is_empty();
        let has_scroll = if self.launcher.mode == LauncherMode::Calculator {
            !self.launcher.calculator.history.is_empty()
        } else {
            !self.launcher.rows.is_empty()
        };
        // Only fade an edge that actually hides content, so the first row is
        // not dimmed while the list sits at the top.
        let offset = self.scroll.offset().y;
        let max_offset = self.scroll.max_offset().y;
        self.fade_top = offset < px(-0.5);
        self.fade_bottom = max_offset > px(0.5) && offset > -max_offset + px(0.5);
        let (fade_top, fade_bottom) = (self.fade_top, self.fade_bottom);

        if has_scroll && max_offset <= px(0.) {
            // The handle has no layout yet on the first frame; check again once
            // this frame's layout has run so the bottom fade can appear.
            cx.defer_in(window, |this, _, cx| {
                if this.scroll.max_offset().y > px(0.5) {
                    cx.notify();
                }
            });
        }

        div()
            .id("launcher-root")
            .key_context("Pirsa")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NavigateUp, window, cx| {
                this.apply_action(AppAction::Navigate(-1), window, cx);
            }))
            .on_action(cx.listener(|this, _: &NavigateDown, window, cx| {
                this.apply_action(AppAction::Navigate(1), window, cx);
            }))
            .on_action(cx.listener(|this, _: &Activate, window, cx| {
                this.apply_action(AppAction::ActivateSelected, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Hide, window, cx| {
                this.apply_action(AppAction::Hide, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.apply_action(AppAction::OpenSettings, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Refresh, window, cx| {
                this.apply_action(AppAction::Refresh, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleFiles, window, cx| {
                this.apply_action(AppAction::ToggleFiles, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleClipboard, window, cx| {
                this.apply_action(AppAction::ToggleClipboard, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteClipboard, window, cx| {
                this.apply_action(AppAction::DeleteClipboardSelected, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RevealSelected, window, cx| {
                this.apply_action(AppAction::RevealSelected, window, cx);
            }))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.background)
            .rounded(palette.window_radius)
            .overflow_hidden()
            .text_color(palette.foreground)
            .child(self.search_row(cx))
            .child(div().h(px(1.)).w_full().bg(palette.border))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .py_3()
                    .when(self.launcher.mode == LauncherMode::Calculator, |body| {
                        body.pt_0().gap_0()
                    })
                    .when(
                        self.launcher.mode != LauncherMode::Files
                            && self.launcher.mode != LauncherMode::Calculator
                            && self.launcher.mode != LauncherMode::Clipboard,
                        |body| body.child(self.section_label(cx)),
                    )
                    .when(self.launcher.mode == LauncherMode::Files, |body| {
                        body.child(self.file_filter_bar(cx))
                    })
                    .when(self.launcher.mode == LauncherMode::Calculator, |body| {
                        body.child(self.calculator_card(window, cx))
                            .child(Self::history_header(cx))
                    })
                    .when(!show_empty, |body| {
                        body.child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .child(
                                    div()
                                        .id("results-scroll")
                                        .absolute()
                                        .inset_0()
                                        .overflow_y_scroll()
                                        .scrollbar_width(if has_scroll { px(8.) } else { px(0.) })
                                        .track_scroll(&self.scroll)
                                        .on_scroll({
                                            let view = cx.entity().downgrade();
                                            move |_, _, cx| {
                                                view.update(cx, |this, cx| {
                                                    let offset = this.scroll.offset().y;
                                                    let max = this.scroll.max_offset().y;
                                                    let top = offset < px(-0.5);
                                                    let bottom =
                                                        max > px(0.5) && offset > -max + px(0.5);

                                                    if top != this.fade_top
                                                        || bottom != this.fade_bottom
                                                    {
                                                        cx.notify();
                                                    }
                                                })
                                                .ok();
                                            }
                                        })
                                        .child(self.body(window, cx)),
                                )
                                .when(has_scroll, |area| {
                                    area.when(fade_top, |area| {
                                        area.child(scroll_fade(palette, true))
                                    })
                                    .when(fade_bottom, |area| {
                                        area.child(scroll_fade(palette, false))
                                    })
                                    .child(
                                        base::Scrollbar::vertical(&self.scroll)
                                            .mode(base::ScrollbarMode::Always)
                                            .styles(|styles| {
                                                styles
                                                    .track(|style| style.bg(palette.background))
                                                    .thumb(|style| style.bg(palette.border))
                                            }),
                                    )
                                }),
                        )
                    })
                    .when(show_empty, |body| body.child(self.empty_state(cx))),
            )
            .child(div().h(px(1.)).w_full().bg(palette.border))
            .child(Self::footer(self.launcher.mode, cx))
    }
}

/// A soft edge over the results viewport, so rows fade instead of clipping.
fn scroll_fade(palette: Palette, top: bool) -> AnyElement {
    // GPUI angles follow CSS: 0 points up and 180 points down. Both edges
    // start solid at the window edge and fade into the list.
    let angle = if top { 180. } else { 0. };
    let from = linear_color_stop(palette.background, 0.);
    let to = linear_color_stop(palette.background.opacity(0.), 1.);
    let edge = div()
        .id(if top {
            "scroll-fade-top"
        } else {
            "scroll-fade-bottom"
        })
        .test_support()
        .absolute()
        .left_0()
        .w_full()
        .h(px(16.))
        .bg(linear_gradient(angle, from, to));

    if top {
        edge.top_0().into_any_element()
    } else {
        edge.bottom_0().into_any_element()
    }
}
pub(super) fn app_row(
    app: &AppEntry,
    position: usize,
    selected: bool,
    palette: Palette,
    name_font: &'static str,
    cx: &mut Context<'_, LauncherView>,
) -> AnyElement {
    div()
        .id(format!("result-{position}"))
        .test_support()
        .aria_label(app.name().to_owned())
        .flex()
        .items_center()
        .justify_between()
        .h(px(RESULT_ROW_HEIGHT))
        .px_4()
        .text_color(palette.foreground)
        .when(position % 2 == 1, |row| {
            row.bg(palette.secondary.opacity(0.35))
        })
        .when(selected, |row| {
            row.bg(palette.border)
                .border_l(px(3.))
                .border_color(palette.accent)
        })
        .hover(|style| style.bg(palette.secondary))
        .on_click(cx.listener(move |this, _, window, cx| {
            // Resolve the key on click instead of allocating one per row per
            // frame; the row may have moved since it was painted.
            let key = match this.launcher.rows.get(position) {
                Some(ResultRow::App(index)) => this
                    .launcher
                    .apps
                    .get(*index)
                    .map(|app| app.search_key().to_owned()),
                _ => None,
            };

            if let Some(key) = key {
                this.apply_action(AppAction::Activate(key), window, cx);
            }
        }))
        .child(
            div()
                .text_sm()
                .font_family(name_font)
                .child(app.name().to_owned()),
        )
        .child(
            div()
                .text_sm()
                .text_color(palette.muted)
                .child(entry_kind(app.target())),
        )
        .into_any_element()
}

pub(super) fn file_row(
    file: &pirsa_core::FileEntry,
    position: usize,
    selected: bool,
    palette: Palette,
    cx: &mut Context<'_, LauncherView>,
) -> AnyElement {
    let parent = file_parent_label(file.path());
    let kind = file.kind_label();

    div()
        .id(format!("file-{position}"))
        .test_support()
        .aria_label(file.name().to_owned())
        .flex()
        .items_center()
        .gap_3()
        .h(px(RESULT_ROW_HEIGHT))
        .px_4()
        .text_color(palette.foreground)
        .when(position % 2 == 1, |row| {
            row.bg(palette.secondary.opacity(0.35))
        })
        .when(selected, |row| {
            row.bg(palette.border)
                .border_l(px(3.))
                .border_color(palette.accent)
        })
        .hover(|style| style.bg(palette.secondary))
        .on_click(cx.listener(move |this, _, window, cx| {
            // Resolve the path on click instead of allocating one per row per
            // frame; the row may have moved since it was painted.
            let path = match this.launcher.rows.get(position) {
                Some(ResultRow::File(index)) => this
                    .launcher
                    .file_search
                    .entries
                    .get(*index)
                    .map(|file| file.path().to_path_buf()),
                _ => None,
            };

            if let Some(path) = path {
                this.apply_action(AppAction::ActivateFile(path), window, cx);
            }
        }))
        .child(
            div()
                .id(format!("file-name-{position}"))
                .test_support()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .child(file.name().to_owned()),
        )
        .child(
            div()
                .id(format!("file-path-{position}"))
                .test_support()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(palette.muted)
                .child(parent),
        )
        .child(
            div()
                .w(px(FILE_TYPE_WIDTH))
                .flex_shrink_0()
                .truncate()
                .text_xs()
                .text_right()
                .text_color(palette.muted)
                .child(kind),
        )
        .into_any_element()
}

pub(super) fn clipboard_row(
    entry: &pirsa::app::ClipboardEntry,
    position: usize,
    selected: bool,
    palette: Palette,
    cx: &mut Context<'_, LauncherView>,
) -> AnyElement {
    let preview: String = entry.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let aria = preview.clone();

    div()
        .id(format!("clipboard-{position}"))
        .test_support()
        .aria_label(aria)
        .flex()
        .items_center()
        .gap_3()
        .h(px(RESULT_ROW_HEIGHT))
        .px_4()
        .text_color(palette.foreground)
        .when(position % 2 == 1, |row| {
            row.bg(palette.secondary.opacity(0.35))
        })
        .when(selected, |row| {
            row.bg(palette.border)
                .border_l(px(3.))
                .border_color(palette.accent)
        })
        .hover(|style| style.bg(palette.secondary))
        .on_click(cx.listener(move |this, _, window, cx| {
            let entry_index = match this.launcher.rows.get(position) {
                Some(ResultRow::Clipboard(index)) => Some(*index),
                _ => None,
            };

            if let Some(index) = entry_index {
                this.apply_action(AppAction::CopyClipboardEntry(index), window, cx);
            }
        }))
        .child(div().flex_1().min_w_0().truncate().text_sm().child(preview))
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(palette.muted)
                .child(clipboard_time_label(entry.copied_at)),
        )
        .into_any_element()
}

/// Short relative age for a clipboard entry, like "just now" or "5m ago".
fn clipboard_time_label(copied_at: i64) -> String {
    let elapsed = (pirsa_config::util::now_secs() - copied_at).max(0);

    match elapsed {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{}m ago", elapsed / 60),
        3600..86_400 => format!("{}h ago", elapsed / 3600),
        _ => format!("{}d ago", elapsed / 86_400),
    }
}
pub(super) fn home_dir() -> Option<&'static str> {
    static HOME: OnceLock<Option<String>> = OnceLock::new();

    HOME.get_or_init(|| {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(|value| value.to_string_lossy().into_owned())
    })
    .as_deref()
}

/// Shows the parent folder with the home directory shortened to `~`.
pub(super) fn file_parent_label(path: &std::path::Path) -> String {
    let Some(parent) = path.parent() else {
        return String::new();
    };
    let parent = parent.display().to_string();

    if let Some(home) = home_dir()
        && let Some(rest) = parent.strip_prefix(home)
    {
        let rest = rest.trim_start_matches(['\\', '/']);

        return if rest.is_empty() {
            "~".to_owned()
        } else {
            format!("~\\{rest}")
        };
    }

    parent
}
pub(super) fn expression_element(
    calc: &pirsa_calc::CalcResult,
    palette: Palette,
    _window: &Window,
) -> AnyElement {
    div()
        .text_xl()
        .text_color(palette.foreground)
        .child(calc.expression.clone())
        .into_any_element()
}

pub(super) fn value_with_tag_element(
    tag: &'static str,
    value: AnyElement,
    tag_color: Hsla,
    palette: Palette,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .child(value)
        .child(
            div()
                .id(format!("calc-tag-{tag}"))
                .test_support()
                .aria_label(tag)
                .text_xs()
                .px_2()
                .py_1()
                .rounded(palette.radius_sm)
                .bg(tag_color.opacity(0.15))
                .text_color(tag_color)
                .child(tag),
        )
        .into_any_element()
}

impl LauncherView {
    fn palette(cx: &App) -> Palette {
        Palette::new(cx)
    }

    fn search_row(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let clear = (!self.launcher.query.is_empty()).then(|| {
            div()
                .id("clear")
                .test_support()
                .p_1()
                .rounded(palette.radius_md)
                .cursor_pointer()
                .hover(|style| style.bg(palette.secondary))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_action(AppAction::ClearQuery, window, cx);
                }))
                .child(settings::material_icon(ICON_CLOSE, palette.muted, 16.))
        });

        let row = div()
            .id("search-row")
            .flex()
            .items_center()
            .gap_2()
            .px_6()
            .py_4()
            .child(
                Input::new(&self.input)
                    .id("search")
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .italic()
                    .text_xl()
                    // The default 32px input is too short for 20px italic
                    // text, which clips the descenders (the "y" in "Type").
                    .h_10()
                    .flex_1(),
            );

        match clear {
            Some(button) => row.child(button).into_any_element(),
            None => row.into_any_element(),
        }
    }

    fn section_label(&self, cx: &App) -> AnyElement {
        let palette = Self::palette(cx);
        let title = if self.launcher.indexing && self.launcher.apps.is_empty() {
            "Indexing…".to_owned()
        } else if self.launcher.query.trim().is_empty() {
            format!("Applications ({})", self.launcher.apps.len())
        } else {
            format!("Results ({})", self.launcher.rows.len())
        };

        div()
            .id("section-label")
            .test_support()
            .flex()
            .items_center()
            .px_4()
            .py_1()
            .child(
                div()
                    .text_xs()
                    .text_color(palette.muted)
                    .font_family(self.launcher.settings.category_font.name().to_owned())
                    .child(title),
            )
            .into_any_element()
    }

    fn file_filter_bar(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let mut bar = div().flex().items_center().gap_1().px_4().pb_2();

        for filter in FileFilter::ALL {
            let filter = *filter;
            let selected = self.launcher.file_search.filter == filter;

            bar = bar.child(
                div()
                    .id(format!("file-filter-{}", filter.label()))
                    .test_support()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .rounded(palette.radius_sm)
                    .bg(if selected {
                        palette.foreground
                    } else {
                        palette.background
                    })
                    .text_color(if selected {
                        palette.background
                    } else {
                        palette.muted
                    })
                    .cursor_pointer()
                    .hover(|style| {
                        if selected {
                            style
                        } else {
                            style.bg(palette.secondary).text_color(palette.foreground)
                        }
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_action(AppAction::FileFilterChanged(filter), window, cx);
                    }))
                    .child(filter.label()),
            );
        }

        bar.into_any_element()
    }

    fn body(&self, _window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        if self.launcher.mode == LauncherMode::Calculator {
            return self.calculator_history(cx);
        }

        if self.launcher.rows.is_empty() {
            return self.empty_state(cx);
        }

        self.result_list(cx)
    }

    fn result_list(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let mut list = div().flex().flex_col().gap(px(RESULT_ROW_GAP));

        for (position, row) in self
            .launcher
            .rows
            .iter()
            .take(self.launcher.result_limit())
            .enumerate()
        {
            let selected = position == self.launcher.selected;

            let row = match *row {
                ResultRow::App(index) => self.launcher.apps.get(index).map(|app| {
                    app_row(
                        app,
                        position,
                        selected,
                        palette,
                        self.launcher.settings.app_name_font.name(),
                        cx,
                    )
                }),
                ResultRow::File(index) => self
                    .launcher
                    .file_search
                    .entries
                    .get(index)
                    .map(|file| file_row(file, position, selected, palette, cx)),
                ResultRow::Clipboard(index) => self
                    .launcher
                    .clipboard
                    .entries
                    .get(index)
                    .map(|entry| clipboard_row(entry, position, selected, palette, cx)),
            };

            if let Some(row) = row {
                list = list.child(row);
            }
        }

        list.into_any_element()
    }

    fn empty_state(&self, cx: &App) -> AnyElement {
        let palette = Self::palette(cx);
        let (title, subtitle) = if self.launcher.mode == LauncherMode::Files {
            if self.launcher.indexing && self.launcher.file_search.entries.is_empty() {
                (
                    "Indexing files…".to_owned(),
                    "Results will appear in a moment.".to_owned(),
                )
            } else if self.launcher.query.trim().is_empty() {
                (
                    "Search files and folders".to_owned(),
                    "Type a name to search your indexed files.".to_owned(),
                )
            } else if !self.hint_ready {
                // Still within the debounce window: show nothing rather than
                // flashing a no-match message before results arrive.
                return div()
                    .id("empty-files-waiting")
                    .test_support()
                    .h(px(320.))
                    .into_any_element();
            } else {
                (
                    format!("No files match “{}”", self.launcher.query.trim()),
                    "Try a different name or filter.".to_owned(),
                )
            }
        } else if self.launcher.mode == LauncherMode::Clipboard {
            if self.launcher.clipboard.entries.is_empty() {
                (
                    "No clipboard history yet".to_owned(),
                    "Copy some text and it will appear here.".to_owned(),
                )
            } else {
                (
                    format!("No entries match “{}”", self.launcher.query.trim()),
                    "Try a different search.".to_owned(),
                )
            }
        } else if self.launcher.indexing {
            (
                "Indexing Start Menu…".to_owned(),
                "Apps will appear in a moment.".to_owned(),
            )
        } else if self.launcher.apps.is_empty() {
            (
                "No apps indexed".to_owned(),
                "Press F5 to scan the Start Menu again.".to_owned(),
            )
        } else {
            (
                format!("No matches for “{}”", self.launcher.query.trim()),
                "Try a different name, or press Esc to close.".to_owned(),
            )
        };

        let id = if self.launcher.mode == LauncherMode::Files {
            if self.launcher.query.trim().is_empty() {
                "empty-files-idle"
            } else {
                "empty-files-no-match"
            }
        } else if self.launcher.mode == LauncherMode::Clipboard {
            if self.launcher.clipboard.entries.is_empty() {
                "empty-clipboard-idle"
            } else {
                "empty-clipboard-no-match"
            }
        } else {
            "empty-apps"
        };

        div()
            .id(id)
            .test_support()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .h(px(320.))
            .gap_2()
            .child(div().text_lg().child(title))
            .child(div().text_sm().text_color(palette.muted).child(subtitle))
            .into_any_element()
    }
    /// Fixed calculator card: expression and result with badges, edge to edge.
    fn calculator_card(&self, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let card_id = if self.launcher.calculator.result.is_some() {
            "calc-result"
        } else {
            "calc-placeholder"
        };

        let mut card = div()
            .id(card_id)
            .test_support()
            .flex()
            .items_center()
            .justify_between()
            .py_4()
            .px_4()
            .bg(palette.secondary)
            .border_1()
            .border_color(palette.border);

        if let Some(calc) = &self.launcher.calculator.result {
            card = card
                .aria_label(calc.primary.clone())
                .child(div().flex_1().child(value_with_tag_element(
                    "Expression",
                    expression_element(calc, palette, window).into_any_element(),
                    palette.warning,
                    palette,
                )))
                .child(div().text_xl().text_color(palette.muted).child("→"))
                .child(
                    div().flex_1().justify_end().child(value_with_tag_element(
                        "Result",
                        div()
                            .text_2xl()
                            .child(calc.primary.clone())
                            .into_any_element(),
                        palette.foreground,
                        palette,
                    )),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_action(AppAction::CopyCalc, window, cx);
                }));
        } else {
            card = card
                .child(
                    div().flex_1().child(value_with_tag_element(
                        "Expression",
                        div()
                            .text_2xl()
                            .text_color(palette.muted)
                            .child("...")
                            .into_any_element(),
                        palette.muted,
                        palette,
                    )),
                )
                .child(div().text_xl().text_color(palette.muted).child("→"))
                .child(
                    div().flex_1().justify_end().child(value_with_tag_element(
                        "Result",
                        div()
                            .text_2xl()
                            .text_color(palette.muted)
                            .child("...")
                            .into_any_element(),
                        palette.muted,
                        palette,
                    )),
                );
        }

        card.into_any_element()
    }

    /// Fixed label above the scrolling history list.
    fn history_header(cx: &App) -> AnyElement {
        let palette = Self::palette(cx);

        div()
            .px_4()
            .pt_2()
            .pb_2()
            .text_sm()
            .text_color(palette.muted)
            .child("History")
            .into_any_element()
    }

    /// Scrollable calculator history with the same row rhythm as the lists.
    fn calculator_history(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);
        let mut body = div().flex().flex_col();

        if !self.launcher.calculator.history.is_empty() {
            for (index, entry) in self
                .launcher
                .calculator
                .history
                .iter()
                .take(self.launcher.result_limit())
                .enumerate()
            {
                body = body.child(
                    div()
                        .id(format!("history-{index}"))
                        .test_support()
                        .aria_label(entry.expression.clone())
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .h(px(RESULT_ROW_HEIGHT))
                        .px_4()
                        .text_color(palette.foreground)
                        .when(index % 2 == 1, |row| {
                            row.bg(palette.secondary.opacity(0.35))
                        })
                        .hover(|style| style.bg(palette.secondary))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_action(AppAction::CopyCalcHistory(index), window, cx);
                        }))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .child(entry.expression.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_sm()
                                .text_color(palette.muted)
                                .child(entry.primary.clone()),
                        ),
                );
            }
        }

        body.into_any_element()
    }
    fn footer(mode: LauncherMode, cx: &mut Context<'_, Self>) -> AnyElement {
        let palette = Self::palette(cx);

        let mut actions = div().flex().items_center().gap_3();

        match mode {
            LauncherMode::Files => {
                actions = actions
                    .child(footer_hint(
                        "footer-primary",
                        "Open",
                        palette.foreground,
                        Some("↩".to_owned()),
                        palette,
                        AppAction::ActivateSelected,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-reveal",
                        "Reveal",
                        palette.muted,
                        Some("Ctrl+↩".to_owned()),
                        palette,
                        AppAction::RevealSelected,
                        cx,
                    ));
            }
            LauncherMode::Calculator => {
                actions = actions.child(footer_hint(
                    "footer-primary",
                    "Copy Answer",
                    palette.foreground,
                    Some("↩".to_owned()),
                    palette,
                    AppAction::CopyCalc,
                    cx,
                ));
            }
            LauncherMode::Clipboard => {
                actions = actions
                    .child(footer_hint(
                        "footer-primary",
                        "Copy",
                        palette.foreground,
                        Some("↩".to_owned()),
                        palette,
                        AppAction::ActivateSelected,
                        cx,
                    ))
                    .child(footer_hint(
                        "footer-delete-clipboard",
                        "Delete",
                        palette.muted,
                        Some("Del".to_owned()),
                        palette,
                        AppAction::DeleteClipboardSelected,
                        cx,
                    ));
            }
            LauncherMode::Search => {
                actions = actions.child(footer_hint(
                    "footer-primary",
                    "Open",
                    palette.foreground,
                    Some("↩".to_owned()),
                    palette,
                    AppAction::ActivateSelected,
                    cx,
                ));
            }
        }

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_5()
            .py_2()
            .text_xs()
            .text_color(palette.muted)
            .child(actions)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .id("footer-settings")
                            .test_support()
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded(palette.radius_sm)
                            .cursor_pointer()
                            .hover(|style| style.bg(palette.secondary))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_action(AppAction::OpenSettings, window, cx);
                            }))
                            .child(settings::material_icon(ICON_SETTINGS, palette.muted, 14.)),
                    )
                    .child(
                        div()
                            .id("footer-quit")
                            .test_support()
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded(palette.radius_sm)
                            .cursor_pointer()
                            .hover(|style| style.bg(palette.secondary))
                            .on_click(cx.listener(|_, _, _, cx| cx.quit()))
                            .child(settings::material_icon(ICON_QUIT, palette.muted, 14.)),
                    ),
            )
            .into_any_element()
    }
}

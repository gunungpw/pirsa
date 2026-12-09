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
        .rounded_sm()
        .cursor_pointer()
        .hover(|style| style.bg(palette.secondary))
        .when_some(shortcut, |row, key| row.child(Kbd::label(key)))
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
            !self.launcher.calculator_history.is_empty()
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
            .on_action(cx.listener(|this, _: &RevealSelected, window, cx| {
                this.apply_action(AppAction::RevealSelected, window, cx);
            }))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.background)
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
                            && self.launcher.mode != LauncherMode::Calculator,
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
    name_font: String,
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
                    .files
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
    window: &Window,
) -> AnyElement {
    if calc.expression_spans.is_empty() {
        return div()
            .text_xl()
            .text_color(palette.foreground)
            .child(calc.expression.clone())
            .into_any_element();
    }

    let base = window.text_style();
    let runs = calc
        .expression_spans
        .iter()
        .map(|span| TextRun {
            len: span.text.len(),
            font: base.font(),
            color: match span.kind {
                CalcSpanKind::Value => palette.warning,
                CalcSpanKind::Unit | CalcSpanKind::Identifier | CalcSpanKind::Keyword => {
                    palette.accent
                }
                CalcSpanKind::Operator | CalcSpanKind::Text => palette.foreground,
            },
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();

    div()
        .text_xl()
        .child(StyledText::new(calc.expression.clone()).with_runs(runs))
        .into_any_element()
}

pub(super) fn value_with_tag_element(
    tag: &'static str,
    value: AnyElement,
    tag_color: Hsla,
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
                .rounded_sm()
                .bg(tag_color.opacity(0.15))
                .text_color(tag_color)
                .child(tag),
        )
        .into_any_element()
}

use super::*;

impl SettingsView {
    pub(super) fn file_search(&self, palette: Palette, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut pane = div().flex().flex_col().gap_4().flex_1();

        pane = pane.child(section_title("Included folders", palette));
        pane = pane.child(
            Button::new("add-folder")
                .label("Add folder…")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.apply_action(SettingsAction::AddFolderRequested, window, cx);
                })),
        );

        let mut includes = div().flex().flex_col().gap_1();
        for path in &self.launcher.scope.include {
            let path = path.clone();
            includes = includes.child(
                div()
                    .id(format!("include-{}", path.display()))
                    .test_support()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(palette.secondary)
                    .child(path.display().to_string())
                    .child(
                        Button::new(format!("remove-include-{}", path.display()))
                            .label("Remove")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_action(
                                    SettingsAction::IncludeRemoved(path.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            );
        }
        pane = pane.child(includes);

        pane = pane.child(section_title("Excluded names", palette));
        pane = pane.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Input::new(&self.exclude_input)
                        .id("exclude-input")
                        .w(px(280.)),
                )
                .child(
                    Button::new("exclude-add")
                        .label("Add")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.apply_action(SettingsAction::ExcludeAdded, window, cx);
                        })),
                ),
        );
        let mut excludes = div().flex().flex_wrap().gap_1();
        for rule in &self.launcher.scope.exclude {
            let rule = rule.clone();
            excludes = excludes.child(
                div()
                    .id(format!("exclude-{rule}"))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(palette.secondary)
                    .child(rule.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_action(SettingsAction::ExcludeRemoved(rule.clone()), window, cx);
                    })),
            );
        }
        pane = pane.child(excludes);

        pane = pane.child(section_title("Dot and tool artifacts", palette));
        pane = pane.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("dotfiles-toggle")
                        .label(if self.launcher.scope.skip_dotfiles {
                            "Skip dot files: on"
                        } else {
                            "Skip dot files: off"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            let enabled = !this.launcher.scope.skip_dotfiles;
                            this.apply_action(SettingsAction::DotFilesToggled(enabled), window, cx);
                        })),
                )
                .child(Input::new(&self.dot_input).id("dot-input").w(px(200.)))
                .child(Button::new("dot-add").label("Add").on_click(cx.listener(
                    |this, _, window, cx| {
                        this.apply_action(SettingsAction::DotNameAdded, window, cx);
                    },
                ))),
        );
        pane = pane.child(
            div()
                .text_xs()
                .text_color(palette.muted)
                .child("Names match with or without the leading dot."),
        );
        let mut dots = div().flex().flex_wrap().gap_1();
        for name in &self.launcher.scope.dot_names {
            let name = name.clone();
            dots = dots.child(
                div()
                    .id(format!("dot-{name}"))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(palette.secondary)
                    .child(name.clone())
                    .child(
                        Button::new(format!("remove-dot-{name}"))
                            .label("Remove")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_action(
                                    SettingsAction::DotNameRemoved(name.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            );
        }
        pane = pane.child(dots);

        pane = pane.child(section_title("Depth", palette));
        pane = pane.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Button::new("depth-minus").label("−").on_click(cx.listener(
                    |this, _, window, cx| {
                        let depth = this.launcher.scope.depth.saturating_sub(1);
                        this.apply_action(SettingsAction::DepthChanged(depth as u8), window, cx);
                    },
                )))
                .child(div().child(self.launcher.scope.depth.to_string()))
                .child(Button::new("depth-plus").label("+").on_click(cx.listener(
                    |this, _, window, cx| {
                        let depth = this.launcher.scope.depth.saturating_add(1);
                        this.apply_action(SettingsAction::DepthChanged(depth as u8), window, cx);
                    },
                ))),
        );

        pane = pane.child(section_title("File-search trigger", palette));
        pane = pane.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Input::new(&self.trigger_input)
                        .id("trigger-input")
                        .w(px(120.)),
                )
                .child(
                    Button::new("trigger-apply")
                        .label("Apply")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.apply_action(SettingsAction::TriggerCommitted, window, cx);
                        })),
                ),
        );

        pane.into_any_element()
    }
}

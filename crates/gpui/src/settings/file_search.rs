use super::*;

impl SettingsView {
    pub(super) fn file_search(&self, palette: Palette, cx: &mut Context<'_, Self>) -> AnyElement {
        let mut pane = div().flex().flex_col().gap_4().flex_1();

        pane = pane.child(section_title("Scope", palette));
        let mut presets = div().flex().flex_wrap().gap_2();
        for preset in ScopePreset::ALL {
            let preset = *preset;
            let selected = preset_of(&self.launcher.scope.drives) == preset;
            presets = presets.child(
                div()
                    .id(format!("preset-{}", preset.label()))
                    .test_support()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(if selected {
                        palette.accent
                    } else {
                        palette.background
                    })
                    .hover(|style| style.bg(palette.border))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_action(SettingsAction::ScopePresetChanged(preset), window, cx);
                    }))
                    .child(preset.label()),
            );
        }
        pane = pane.child(presets);

        if !self.launcher.drives.is_empty() {
            pane = pane.child(section_title("Drives", palette));
            let mut drives = div().flex().flex_wrap().gap_1();
            for drive in &self.launcher.drives {
                let letter = drive.info.letter;
                let checked = selected_letters(&self.launcher.scope.drives).contains(&letter);
                drives = drives.child(
                    div()
                        .id(format!("drive-{letter}"))
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(if checked {
                            palette.accent
                        } else {
                            palette.background
                        })
                        .hover(|style| style.bg(palette.border))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_action(
                                SettingsAction::DriveToggled(letter, !checked),
                                window,
                                cx,
                            );
                        }))
                        .child(drive.summary()),
                );
            }
            pane = pane.child(drives);
        }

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
                )))
                .child(
                    Button::new("hidden-toggle")
                        .label(if self.launcher.scope.include_hidden {
                            "Hidden: on"
                        } else {
                            "Hidden: off"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            let hidden = !this.launcher.scope.include_hidden;
                            this.apply_action(SettingsAction::HiddenToggled(hidden), window, cx);
                        })),
                ),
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

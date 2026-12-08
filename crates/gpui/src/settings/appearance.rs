use super::*;

impl SettingsView {
    pub(super) fn appearance(&self, palette: Palette, _cx: &mut Context<'_, Self>) -> AnyElement {
        let mut pane = div().flex().flex_col().gap_5().flex_1();

        pane = pane.child(section_title("Theme", palette));
        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .rounded_lg()
                .bg(palette.background)
                .border_1()
                .border_color(palette.border)
                .child(setting_row(
                    "Theme",
                    "Choose the launcher color theme.",
                    dropdown("theme-select", &self.theme_select),
                    palette,
                )),
        );

        pane = pane.child(section_title("Fonts", palette));
        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .rounded_lg()
                .bg(palette.background)
                .border_1()
                .border_color(palette.border)
                .child(setting_row(
                    "App font",
                    "Base font used for launcher text.",
                    dropdown("font-select", &self.font_select),
                    palette,
                ))
                .child(divider(palette))
                .child(setting_row(
                    "App name font",
                    "Font used for application names.",
                    dropdown("app-name-font-select", &self.app_name_font_select),
                    palette,
                ))
                .child(divider(palette))
                .child(setting_row(
                    "Category font",
                    "Font used for section labels and categories.",
                    dropdown("category-font-select", &self.category_font_select),
                    palette,
                )),
        );

        pane.into_any_element()
    }
}

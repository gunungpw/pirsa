//! Files toolbar: type tabs (left) and sort controls (right) above
//! the Files list. The selected tab is a fused flat tab: its
//! background matches the results surface and its bottom edge covers
//! the bar hairline.

use pirsa::app::{AppAction, FileFilter, FileSortKey, Message};
use rune::{Color, El, TextStyle, Tx, el, row, text};

use super::palette::Palette;
use super::{State, hover_press};

/// Type tabs (left) and sort controls (right) above the Files list.
/// The selected tab is a fused flat tab: its background matches the
/// results surface and its bottom edge covers the bar's hairline.
#[allow(clippy::too_many_lines)]
pub(crate) fn file_filter_bar(s: &State, palette: Palette) -> El {
    let launcher = &s.launcher;
    let active_filter = launcher.file_search().filter();
    let sort_key = launcher.file_search().sort_key();
    let sort_descending = launcher.file_search().sort_descending();
    let active_border = palette.border.mix(palette.foreground, 0.12);

    let mut tabs = row().items_center().gap(6.0);
    for filter in FileFilter::ALL {
        let filter = *filter;
        let selected = filter == active_filter;
        let fill = if selected {
            palette.background
        } else {
            Color::TRANSPARENT
        };
        let base = el()
            .key(format!("file-filter-{}", filter.label()))
            .label(filter.label())
            .h(33.0)
            .px(10.0)
            .corners([5.0, 5.0, 0.0, 0.0])
            .fill(fill)
            .border_sides(
                [1.0, 1.0, 0.0, 1.0],
                if selected {
                    active_border
                } else {
                    Color::TRANSPARENT
                },
            )
            .items_center()
            .justify_center()
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.apply(Message::Ui(AppAction::FileFilterChanged(filter)));
                // A tab switch replaces the whole row set; snap the commit
                // instead of exit-fading the removed rows (the fade reads
                // as a torn cut between tab and list).
                tx.instant();
            });
        let mut chip = if selected {
            base
        } else {
            hover_press(base, fill, palette).hover_group().press_group()
        };
        chip = chip.child(
            text(filter.label().to_uppercase())
                .font(TextStyle::new(11.5, if selected { 700.0 } else { 600.0 }).tracking(0.5))
                .color(if selected {
                    palette.foreground
                } else {
                    palette.muted
                }),
        );
        if selected {
            // Square connector carrying the tab's side borders through the
            // bar's bottom padding to meet the results hairline, so the
            // active filter reads as a bookmark hung from the list.
            chip = chip.child(
                el().pin(Some(0.0), Some(33.0), Some(0.0), None)
                    .h(4.0)
                    .fill(palette.background)
                    .border_sides([0.0, 1.0, 0.0, 1.0], active_border),
            );
        } else {
            // The hover/press wash continues down to the hairline too, so
            // hovered filters read as bookmarks instead of floating chips.
            chip = chip.child(
                el().pin(Some(0.0), Some(33.0), Some(0.0), None)
                    .h(4.0)
                    .fill(Color::TRANSPARENT)
                    .group_fill(palette.foreground.alpha(0.10))
                    .group_press()
                    .press_fill(palette.foreground.alpha(0.20)),
            );
        }
        tabs = tabs.child(chip);
    }

    let mut sort_bar = row().items_center().gap(8.0).child(
        text("SORT")
            .font(TextStyle::new(11.0, 600.0).tracking(0.4))
            .color(palette.muted),
    );
    for key in FileSortKey::ALL {
        let key = *key;
        sort_bar = sort_bar.child(file_sort_button(
            palette,
            key,
            key == sort_key,
            sort_descending,
        ));
    }

    let content = row()
        .w_full()
        .items_center()
        .gap(14.0)
        .px(16.0)
        .child(tabs)
        .child(el().grow(1.0))
        .child(sort_bar);

    el().key("file-filters")
        .w_full()
        .pt(4.0)
        .pb(4.0)
        .fill(palette.secondary.alpha(0.22))
        // Hairline painted first so the active tab's connector covers it.
        .child(
            el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(1.0)
                .fill(palette.border),
        )
        .child(content)
}

fn file_sort_button(palette: Palette, key: FileSortKey, active: bool, descending: bool) -> El {
    let fill = if active {
        palette.accent.alpha(0.12)
    } else {
        Color::TRANSPARENT
    };
    let border = if active {
        palette.accent.alpha(0.36)
    } else {
        Color::TRANSPARENT
    };
    let text_color = if active {
        palette.accent.mix(palette.foreground, 0.30)
    } else {
        palette.muted
    };
    let triangle = if active {
        if descending { "▾" } else { "▴" }
    } else if key == FileSortKey::Name {
        "▴"
    } else {
        "▾"
    };
    let button = hover_press(
        el().key(format!("file-sort-{}", key.key()))
            .label(format!("Sort by {}", key.label()))
            .items_center()
            .gap(5.0)
            .px(8.0)
            .py(3.0)
            .radius(5.0)
            .fill(fill)
            .border(1.0, border)
            .on_press(move |s: &mut State| {
                s.apply(Message::Ui(AppAction::FileSortChanged(key)));
            }),
        fill,
        palette,
    );
    button
        .child(
            text(key.label().to_owned())
                .font(TextStyle::new(11.5, 600.0))
                .color(text_color),
        )
        .child(
            text(triangle.to_owned())
                .font(TextStyle::new(10.0, 400.0))
                .color(if active {
                    text_color
                } else {
                    palette.muted.alpha(0.55)
                }),
        )
}

//! Pirsa launcher shell on the Rune UI framework (prototype).
//!
//! Branch scaffold (`rune-ui`): proves windowing, text input,
//! filtering, and row selection on Rune, following Rune's
//! `examples/hello` shape (`AppSpec` + plain `view` fn + headless
//! `Runtime` tests). The framework-free `pirsa` state machine
//! (`Launcher`, hotkey/tray activation, effects, settings) is NOT
//! wired in yet — `CANDIDATES` is stand-in data. See README.md in
//! this crate for what the real port has to connect.
//!
//! `cargo run -p pirsa-rune` opens the window;
//! `cargo run -p pirsa-rune -- --snap pirsa-rune.png --scene demo`
//! renders it headlessly to PNG (no display needed).

#![forbid(unsafe_code)]

use rune::tok::{self, type_};
use rune::{AppSpec, Cx, El, TextEdit, TextStyle, col, el, text, text_input};

/// Stand-in result data until the `pirsa` state machine is wired in.
const CANDIDATES: &[&str] = &[
    "Calculator",
    "Calendar",
    "Camera",
    "Terminal",
    "Text Editor",
    "Visual Studio Code",
    "Firefox",
    "File Explorer",
];

#[derive(Default)]
struct State {
    query: TextEdit,
    selected: usize,
}

impl State {
    fn filtered(&self) -> Vec<&'static str> {
        let needle = self.query.text.trim().to_lowercase();
        CANDIDATES
            .iter()
            .copied()
            .filter(|name| needle.is_empty() || name.to_lowercase().contains(&needle))
            .collect()
    }
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let matches = s.filtered();

    let input = text_input(&s.query, TextStyle::new(15.0, 400.0).lh(22.0))
        .key("query")
        .label("Search")
        .w_full()
        .single_line()
        .on_edit(|s: &mut State| &mut s.query);

    let mut list = col().key("results").w_full().gap(4.0);
    for (index, name) in matches.iter().enumerate() {
        let selected = index == s.selected;
        let row = el()
            .key(format!("row-{index}"))
            .w_full()
            .px(12.0)
            .py(8.0)
            .radius(6.0)
            .fill(if selected { tok::accent(0, true) } else { t.bg })
            .on_press(move |s: &mut State| s.selected = index)
            .child(text((*name).to_owned()).color(if selected { t.bg } else { t.text }));
        list = list.child(row);
    }

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .px(20.0)
        .py(16.0)
        .gap(12.0)
        .child(text("Pirsa").font(type_::TITLE).color(t.text))
        .child(
            text(
                "Rune prototype: the search box filters stand-in data; \
                  the launcher state machine is not wired in yet.",
            )
            .color(t.text),
        )
        .child(input)
        .child(list)
        .child(text(format!("{} result(s)", matches.len())).color(t.text))
}

fn main() {
    rune::run(AppSpec::<State> {
        scenes: &[("demo", |s| {
            s.query = TextEdit::new("cal");
            s.selected = 0;
        })],
        ..AppSpec::new("Pirsa", (720.0, 480.0), State::default, view)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn runtime() -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        Runtime::new(State::default(), view, (720.0, 480.0), env)
    }

    #[test]
    fn clicking_a_row_selects_it() {
        let mut rt = runtime();
        rt.frame(0.0);
        let (x, y) = rt.find("row-2").expect("third candidate row is present");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(rt.state.selected, 2);
    }

    #[test]
    fn query_filters_candidates() {
        let mut rt = runtime();
        rt.state.query = TextEdit::new("cal");
        rt.frame(0.0);
        // "cal" matches Calculator and Calendar (not Camera).
        assert!(rt.find("row-0").is_some(), "first match is present");
        assert!(rt.find("row-1").is_some(), "second match is present");
        assert!(rt.find("row-2").is_none(), "no third match");
    }
}

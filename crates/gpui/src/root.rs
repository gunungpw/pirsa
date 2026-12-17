//! Local window root and window-opening helper, replacing gpui-kit's
//! `base::Root` and `gpui_kit::open_window`.
//!
//! The root wraps the application view, provides the `PirsaRoot` key context
//! and the Tab/Shift-Tab focus traversal bindings (including the unfocused
//! fallback the kit root provided).

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::*;

actions!(pirsa_root, [Tab, TabPrev]);
const CONTEXT: &str = "PirsaRoot";

#[allow(missing_debug_implementations)]
pub struct Root {
    view: AnyView,
    /// Runs Tab/Shift-Tab while nothing in the window is focused: GPUI then
    /// dispatches from the window root, above this root's key context.
    _unfocused_tab: Subscription,
}

impl Root {
    pub fn new(view: impl Into<AnyView>, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let window_handle = window.window_handle();
        let unfocused_tab = cx.observe_keystrokes(move |_, event, window, cx| {
            if event.action.is_some()
                || window.window_handle() != window_handle
                || window.focused(cx).is_some()
            {
                return;
            }
            let bound_to = |action: &dyn Action, cx: &App| {
                cx.key_bindings()
                    .borrow()
                    .bindings_for_action(action)
                    .any(|binding| {
                        binding.match_keystrokes(std::slice::from_ref(&event.keystroke))
                            == Some(false)
                    })
            };
            if bound_to(&Tab, cx) {
                window.focus_next(cx);
            } else if bound_to(&TabPrev, cx) {
                window.focus_prev(cx);
            }
        });
        Self {
            view: view.into(),
            _unfocused_tab: unfocused_tab,
        }
    }

    #[allow(clippy::unused_self)]
    fn on_action_tab(&mut self, _: &Tab, window: &mut Window, cx: &mut Context<'_, Self>) {
        window.focus_next(cx);
    }

    #[allow(clippy::unused_self)]
    fn on_action_tab_prev(&mut self, _: &TabPrev, window: &mut Window, cx: &mut Context<'_, Self>) {
        window.focus_prev(cx);
    }
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .id("root")
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::on_action_tab))
            .on_action(cx.listener(Self::on_action_tab_prev))
            .relative()
            .size_full()
            .child(self.view.clone())
    }
}

/// Opens a window whose root view is [`Root`], returning the window handle
/// and the built application view once the window exists.
pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<Result<(AnyWindowHandle, Entity<V>)>> {
    let slot = Rc::new(RefCell::new(None));
    let window = cx.open_window(options, {
        let slot = Rc::clone(&slot);
        move |window, cx| {
            let content = build(window, cx);
            *slot.borrow_mut() = Some(content.clone());
            cx.new(|cx| Root::new(content, window, cx))
        }
    });
    cx.spawn(async move |_| {
        let window = window.await?;
        let content = slot
            .borrow_mut()
            .take()
            .expect("open_window ran its build closure");
        Ok((window.into(), content))
    })
}

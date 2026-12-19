//! GPUI application shell: launcher/settings windows and platform requests.

use std::sync::Mutex;
use std::time::Duration;

use gpui::*;
use gpui_platform::application;

use pirsa::app::{AppAction, Launcher, Message, Task, WindowId};
use pirsa_config::SearchScope;
use pirsa_config::settings::Settings;

use super::{LauncherView, Root, SettingsView, init, open_window};

pub enum ShellCommand {
    OpenSettings(WindowId),
    HideLauncher,
    FocusLauncher,
    CloseSettings,
}

static COMMANDS: Mutex<Vec<ShellCommand>> = Mutex::new(Vec::new());

pub(crate) fn request(command: ShellCommand) {
    pirsa_config::util::lock_recover(&COMMANDS).push(command);
    pirsa_activation::wake_waiters();
}

fn take_commands() -> Vec<ShellCommand> {
    std::mem::take(&mut *pirsa_config::util::lock_recover(&COMMANDS))
}

pub struct Shell {
    launcher_view: Entity<LauncherView>,
    launcher: Option<WindowHandle<Root>>,
    settings_window: Option<WindowHandle<Root>>,
    /// True while the async settings-window open is in flight, so a
    /// second open request cannot spawn a duplicate window.
    settings_opening: bool,
    launcher_hwnd: isize,
    settings_hwnd: isize,
    start_visible: bool,
    /// Sequence number of the last clipboard change handled, so coalesced
    /// listener events for one copy are captured once.
    clipboard_capture: super::clipboard_capture::ClipboardCapture,
}

impl Shell {
    fn new(launcher_view: Entity<LauncherView>, start_visible: bool) -> Self {
        Self {
            launcher_view,
            launcher: None,
            settings_window: None,
            settings_opening: false,
            launcher_hwnd: 0,
            settings_hwnd: 0,
            start_visible,
            clipboard_capture: super::clipboard_capture::ClipboardCapture::new(),
        }
    }

    fn attach(&mut self, handle: WindowHandle<Root>, boot: Task, cx: &mut Context<'_, Self>) {
        self.launcher = Some(handle);
        self.launcher_hwnd = window_hwnd(handle, cx).unwrap_or_default();

        let hwnd = self.launcher_hwnd;
        let visible = self.start_visible;

        self.launcher_view.update(cx, |view, cx| {
            view.launcher_mut().set_hwnd(Some(hwnd));
            view.set_visible(visible, cx);
        });

        let _ = handle.update(cx, |_, window, cx| {
            self.launcher_view
                .update(cx, |view, cx| view.start(boot, window, cx));
        });

        if hwnd != 0 {
            nudger::follow_system_corners(hwnd);
            nudger::hide_from_taskbar(hwnd);
        }

        if visible {
            if hwnd != 0 {
                nudger::show(hwnd);
            }
        } else if hwnd != 0 {
            nudger::hide(hwnd);
        }

        // Process hotkeys and queued window commands on the main thread. The
        // launcher can be hidden and therefore render no frames, so wait on
        // the activation notifier instead of polling: hotkey/tray requests
        // and locally queued shell commands (via wake_waiters) wake this
        // task immediately, with no idle wakeups while hidden. App launches
        // run on the Tokio runtime, so this never re-enters the App borrow
        // during ShellExecuteW.
        cx.spawn(async move |shell, cx| {
            loop {
                pirsa_activation::subscribe().notified().await;

                shell
                    .update(cx, |shell, cx| {
                        shell.drain_commands(cx);
                        shell.handle_requests(cx);
                    })
                    .ok();
            }
        })
        .detach();

        // Safety net: if a notification is ever lost, still drain regularly.
        cx.spawn(async move |_shell, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                pirsa_activation::wake_waiters();
            }
        })
        .detach();

        // The tray window registers AddClipboardFormatListener and posts a
        // request on WM_CLIPBOARDUPDATE; read the new text on the UI thread
        // when that request is drained (no polling loop).
        self.clipboard_capture.reset();
        self.drain_commands(cx);
        self.handle_requests(cx);
    }

    fn drain_commands(&mut self, cx: &mut Context<'_, Self>) {
        for command in take_commands() {
            match command {
                ShellCommand::OpenSettings(id) => self.open_settings(id, cx),
                ShellCommand::HideLauncher => self.hide(cx),
                ShellCommand::FocusLauncher => self.show(cx),
                ShellCommand::CloseSettings => self.hide_settings(),
            }
        }
    }

    fn handle_requests(&mut self, cx: &mut Context<'_, Self>) {
        let requests = pirsa_activation::take_requests();

        if requests.quit {
            self.dispatch(AppAction::Quit, cx);
            return;
        }

        if requests.settings {
            self.open_settings(WindowId::next(), cx);
        }

        if requests.clipboard_changed {
            let paused = self
                .launcher_view
                .read(cx)
                .launcher()
                .settings()
                .clipboard_paused;
            if let Some((text, sequence)) = self.clipboard_capture.take_new_text(cx, paused) {
                self.launcher_view.update(cx, |view, cx| {
                    view.apply_captured_clipboard(text, sequence, cx);
                });
            }
        }

        if requests.toggle {
            self.dispatch(AppAction::ToggleLauncher, cx);
        } else if requests.show {
            self.dispatch(AppAction::ShowLauncher, cx);
        }

        if requests.calculator {
            self.open_calculator(cx);
        }

        if requests.files {
            self.open_files(cx);
        }

        if requests.clipboard {
            self.open_clipboard(cx);
        }
    }

    /// Runs a launcher action in the state machine, which decides what
    /// should happen and emits the window commands the shell then executes.
    fn dispatch(&mut self, action: AppAction, cx: &mut Context<'_, Self>) {
        let Some(handle) = self.launcher else {
            return;
        };

        handle
            .update(cx, |_, window, cx| {
                self.launcher_view
                    .update(cx, |view, cx| view.apply_action(action, window, cx));
            })
            .ok();
    }

    fn show(&mut self, cx: &mut Context<'_, Self>) {
        // Mirror the native result into visible state (a zero handle in
        // tests counts as shown: there is no native window to fail).
        let shown = self.launcher_hwnd == 0 || nudger::show(self.launcher_hwnd);
        if shown && self.launcher_hwnd != 0 {
            nudger::focus(self.launcher_hwnd);
        }

        self.launcher_view
            .update(cx, |view, cx| view.set_visible(shown, cx));

        if shown {
            self.resize_to_current_mode(cx);
        }
    }

    fn hide(&mut self, cx: &mut Context<'_, Self>) {
        let hidden = self.launcher_hwnd == 0 || nudger::hide(self.launcher_hwnd);

        self.launcher_view
            .update(cx, |view, cx| view.set_visible(!hidden, cx));
    }

    /// Resizes the launcher window to the current mode's size. Called
    /// after a shell-driven show so a show that reset the state machine
    /// to Search mode (from any previous mode) restores the Search size
    /// instead of keeping the previous mode's.
    fn resize_to_current_mode(&mut self, cx: &mut App) {
        let Some(handle) = self.launcher else {
            return;
        };
        let _ = handle.update(cx, |_, window, cx| {
            self.launcher_view
                .update(cx, |view, cx| view.resize_for_mode(window, cx));
        });
    }

    fn open_calculator(&mut self, cx: &mut Context<'_, Self>) {
        self.show(cx);
        self.dispatch(AppAction::OpenCalculator, cx);
    }

    fn open_files(&mut self, cx: &mut Context<'_, Self>) {
        self.dispatch(AppAction::OpenFiles, cx);
    }

    fn open_clipboard(&mut self, cx: &mut Context<'_, Self>) {
        self.dispatch(AppAction::OpenClipboard, cx);
    }

    /// Tells the shared launcher state that the settings window exists
    /// under `id`, clearing its pending-open flag.
    fn notify_settings_opened(&mut self, cx: &mut App, id: WindowId) {
        self.launcher_view.update(cx, |view, _cx| {
            let _ = view.launcher_mut().update(Message::SettingsOpened(id));
        });
    }

    fn open_settings(&mut self, id: WindowId, cx: &mut Context<'_, Self>) {
        if let Some(handle) = self.settings_window {
            self.settings_hwnd = window_hwnd(handle, cx).unwrap_or(self.settings_hwnd);

            if self.settings_hwnd != 0 {
                nudger::show(self.settings_hwnd);
                nudger::focus(self.settings_hwnd);
            }
            self.notify_settings_opened(cx, id);
            return;
        }

        if self.settings_opening {
            return;
        }
        self.settings_opening = true;

        // Both windows reference the one shared launcher state; Settings
        // renders and updates that state directly instead of keeping a copy.
        let shared = self.launcher_view.read(cx).launcher_state();
        let weak_launcher = self.launcher_view.downgrade();
        let opened = open_window(settings_options(cx), cx, |window, cx| {
            cx.new(|cx| SettingsView::with_shared_launcher(shared, window, cx))
        });

        // GPUI opens windows asynchronously; the detached task completes
        // the wiring once the window exists.
        cx.spawn(async move |this, cx| {
            match opened.await {
                Ok((handle, view)) => {
                    let Some(handle) = handle.downcast::<Root>() else {
                        pirsa_config::util::log("settings window root view has unexpected type");
                        let _ = this.update(cx, |this, _cx| this.settings_opening = false);
                        return;
                    };
                    view.update(cx, |view, _cx| view.attach_launcher(weak_launcher));
                    let _ = this.update(cx, |this, cx| {
                        this.settings_opening = false;
                        this.settings_hwnd = window_hwnd(handle, cx).unwrap_or_default();
                        if this.settings_hwnd != 0 {
                            nudger::follow_system_corners(this.settings_hwnd);
                        }
                        this.settings_window = Some(handle);
                        this.notify_settings_opened(cx, id);
                    });
                }
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.settings_opening = false;
                        this.launcher_view.update(cx, |view, cx| {
                            // The pending-open flag guards the launcher from hiding on
                            // focus loss; clear it when there is no window to focus.
                            let mut launcher = view.launcher_mut();
                            launcher.set_settings_ui_opening(false);
                            launcher.set_settings_ui_notice(Some(format!(
                                "Could not open Settings: {error}"
                            )));
                            cx.notify();
                        });
                    });
                }
            }
        })
        .detach();
    }

    fn hide_settings(&mut self) {
        if self.settings_hwnd != 0 {
            nudger::hide(self.settings_hwnd);
        }
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().child(self.launcher_view.clone())
    }
}

pub fn run_app(settings: Settings, scope: SearchScope, start_visible: bool) {
    let theme = settings.theme;
    let corner_radius = settings.corner_radius;
    let font = settings.font;
    let key_settings = settings.clone();
    let (state, boot) = Launcher::boot_with_scope(settings, scope);

    application().run(move |cx| {
        init(cx);
        super::bind_configured_keys(&key_settings, cx);
        super::apply_theme(theme, cx);
        super::apply_corner_radius(corner_radius, cx);
        // Registering a custom font reads/parses font files; do it off
        // the UI thread like font changes (`load_font`) so startup does
        // not stall on the user's font collection. The first frames
        // fall back until the files land.
        if matches!(font, pirsa_config::settings::FontChoice::Custom { .. }) {
            let name = font.name();
            cx.spawn(async move |cx| {
                let files = super::runtime()
                    .spawn_blocking(move || pirsa_platform::local_fonts().files_for_family(name))
                    .await
                    .unwrap_or_default();

                if !files.is_empty() {
                    cx.update(|cx| {
                        let _ = cx
                            .text_system()
                            .add_fonts(files.into_iter().map(std::borrow::Cow::Owned).collect());
                    });
                }
            })
            .detach();
        }
        // Warm the font-family cache off-thread so the first Settings open
        // does not stall the UI thread parsing every local font file.
        let _ = std::thread::Builder::new()
            .name("pirsa-fonts".to_owned())
            .spawn(|| {
                let _ = pirsa::app::available_fonts();
            });

        let opened = open_window(
            launcher_options(start_visible, cx),
            cx,
            move |window, cx| {
                let launcher_view = cx.new(|cx| LauncherView::with_launcher(state, window, cx));
                cx.new(|_| Shell::new(launcher_view, start_visible))
            },
        );

        // GPUI opens windows asynchronously; attach the shell once the
        // launcher window exists.
        cx.spawn(async move |cx| match opened.await {
            Ok((handle, shell)) => {
                if let Some(handle) = handle.downcast::<Root>() {
                    shell.update(cx, |shell, cx| shell.attach(handle, boot, cx));
                } else {
                    eprintln!("pirsa: launcher root view has unexpected type");
                    cx.update(|cx| cx.quit());
                }
            }
            Err(error) => {
                eprintln!("pirsa: could not open launcher window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

fn window_hwnd(handle: WindowHandle<Root>, cx: &mut App) -> Option<isize> {
    handle
        .update(cx, |_, window, _| super::window_hwnd_raw(window))
        .ok()
        .flatten()
}

fn launcher_options(_visible: bool, cx: &App) -> WindowOptions {
    // Always create the window as visible so GPUI applies `window_bounds`.
    // With `show: false` the bounds are skipped and Win32 keeps GPUI's
    // default size (1440x753 here); `Shell::attach` hides it via the native
    // hwnd when the launcher should start in the background.
    window_options(
        super::LAUNCHER_WINDOW_SIZE.0,
        super::LAUNCHER_WINDOW_SIZE.1,
        true,
        false,
        cx,
    )
}

fn settings_options(cx: &App) -> WindowOptions {
    window_options(980.0, 680.0, true, true, cx)
}

fn window_options(width: f32, height: f32, visible: bool, focus: bool, cx: &App) -> WindowOptions {
    let (width, height) = super::clamped_window_size(width, height, cx);

    WindowOptions {
        window_bounds: Some(WindowBounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        )),
        titlebar: Some(TitlebarOptions {
            appears_transparent: true,
            ..Default::default()
        }),
        window_decorations: Some(WindowDecorations::Client),
        // Opaque (ClearType subpixel text): the content fills the window
        // square and DWM clips/rounds the corners to the system setting
        // (`follow_system_corners`), so no clear color ever shows at the
        // corners and no app-painted arc can slice the background colors.
        window_background: WindowBackgroundAppearance::Opaque,
        // Not user-resizable: window sizes are fixed per mode and only
        // ever changed programmatically (`resize_for_mode`, clamped to
        // the display in `window_options`). Minimizing stays off: Pirsa
        // is a tray launcher without a taskbar presence to restore from.
        is_resizable: false,
        is_minimizable: false,
        focus,
        show: visible,
        ..Default::default()
    }
}

mod nudger {
    pub fn show(hwnd: isize) -> bool {
        pirsa_platform::window::show(hwnd)
    }

    pub fn hide(hwnd: isize) -> bool {
        pirsa_platform::window::hide(hwnd)
    }

    pub fn hide_from_taskbar(hwnd: isize) {
        pirsa_platform::window::hide_from_taskbar(hwnd);
    }

    pub fn follow_system_corners(hwnd: isize) {
        pirsa_platform::window::follow_system_corners(hwnd);
    }

    pub fn focus(hwnd: isize) -> bool {
        pirsa_platform::window::focus(hwnd)
    }
}

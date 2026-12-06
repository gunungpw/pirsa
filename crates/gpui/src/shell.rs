//! GPUI application shell: launcher/settings windows and platform requests.

use std::sync::Mutex;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use pirsa::app::{Launcher, Task};
use pirsa_config::settings::Settings;

use super::{LauncherView, SettingsView, init};

pub enum ShellCommand {
    OpenSettings,
    HideLauncher,
    FocusLauncher,
    CloseSettings,
}

static COMMANDS: Mutex<Vec<ShellCommand>> = Mutex::new(Vec::new());

pub(crate) fn request(command: ShellCommand) {
    COMMANDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(command);
}

fn take_commands() -> Vec<ShellCommand> {
    std::mem::take(
        &mut *COMMANDS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

pub struct Shell {
    launcher_view: Entity<LauncherView>,
    launcher: Option<WindowHandle<Root>>,
    settings_window: Option<WindowHandle<Root>>,
    launcher_hwnd: isize,
    settings_hwnd: isize,
    start_visible: bool,
}

impl Shell {
    fn new(launcher_view: Entity<LauncherView>, start_visible: bool) -> Self {
        Self {
            launcher_view,
            launcher: None,
            settings_window: None,
            launcher_hwnd: 0,
            settings_hwnd: 0,
            start_visible,
        }
    }

    fn attach(&mut self, handle: WindowHandle<Root>, boot: Task, cx: &mut Context<'_, Self>) {
        self.launcher = Some(handle);
        self.launcher_hwnd = window_hwnd(handle, cx).unwrap_or_default();

        let hwnd = self.launcher_hwnd;
        let visible = self.start_visible;

        self.launcher_view.update(cx, |view, cx| {
            view.launcher.hwnd = Some(hwnd);
            view.set_visible(visible, cx);
        });

        let _ = handle.update(cx, |_, window, cx| {
            self.launcher_view
                .update(cx, |view, cx| view.start(boot, window, cx));
        });

        if hwnd != 0 {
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
        // launcher can be hidden and therefore render no frames, so this is a
        // timer rather than a frame callback. App launches run on the Tokio
        // runtime, so this never re-enters the App borrow during ShellExecuteW.
        cx.spawn(async move |shell, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;

                shell
                    .update(cx, |shell, cx| {
                        shell.drain_commands(cx);
                        shell.handle_requests(cx);
                    })
                    .ok();
            }
        })
        .detach();

        self.drain_commands(cx);
        self.handle_requests(cx);
    }

    fn drain_commands(&mut self, cx: &mut Context<'_, Self>) {
        for command in take_commands() {
            match command {
                ShellCommand::OpenSettings => self.open_settings(cx),
                ShellCommand::HideLauncher => self.hide(cx),
                ShellCommand::FocusLauncher => self.show(cx),
                ShellCommand::CloseSettings => self.hide_settings(),
            }
        }
    }

    fn handle_requests(&mut self, cx: &mut Context<'_, Self>) {
        let requests = pirsa_activation::take_requests();

        if requests.quit {
            cx.quit();
            return;
        }

        if requests.settings {
            self.open_settings(cx);
        }

        if requests.toggle {
            self.toggle(cx);
        } else if requests.show {
            self.show(cx);
        }

        if requests.calculator {
            self.open_calculator(cx);
        }

        if requests.files {
            self.open_files(cx);
        }
    }

    fn toggle(&mut self, cx: &mut Context<'_, Self>) {
        let visible = self.launcher_hwnd != 0 && nudger::is_visible(self.launcher_hwnd);
        let foreground = self.launcher_hwnd != 0 && nudger::is_foreground(self.launcher_hwnd);
        pirsa_config::util::log(format!(
            "toggle: visible={visible}, foreground={foreground}"
        ));

        if visible && foreground {
            self.hide(cx);
        } else {
            self.show(cx);
        }
    }

    fn show(&mut self, cx: &mut Context<'_, Self>) {
        if self.launcher_hwnd != 0 {
            nudger::show(self.launcher_hwnd);
            nudger::focus(self.launcher_hwnd);
        }

        self.launcher_view
            .update(cx, |view, cx| view.set_visible(true, cx));
    }

    fn hide(&mut self, cx: &mut Context<'_, Self>) {
        if self.launcher_hwnd != 0 {
            nudger::hide(self.launcher_hwnd);
        }

        self.launcher_view
            .update(cx, |view, cx| view.set_visible(false, cx));
    }

    fn open_calculator(&mut self, cx: &mut Context<'_, Self>) {
        self.show(cx);
        self.launcher_view.update(cx, LauncherView::open_calculator);
    }

    fn open_files(&mut self, cx: &mut Context<'_, Self>) {
        let Some(handle) = self.launcher else {
            return;
        };

        handle
            .update(cx, |_, window, cx| {
                self.launcher_view
                    .update(cx, |view, cx| view.open_files(window, cx));
            })
            .ok();
    }

    fn open_settings(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(handle) = self.settings_window {
            self.settings_hwnd = window_hwnd(handle, cx).unwrap_or(self.settings_hwnd);

            if self.settings_hwnd != 0 {
                nudger::show(self.settings_hwnd);
                nudger::focus(self.settings_hwnd);
            }
            return;
        }

        let settings = self.launcher_view.read(cx).launcher.settings.clone();
        let opened = open_window(settings_options(cx), cx, |window, cx| {
            cx.new(|cx| SettingsView::new(settings, window, cx))
        });

        match opened {
            Ok((handle, view)) => {
                let weak = self.launcher_view.downgrade();
                view.update(cx, |view, _cx| view.attach_launcher(weak));
                let handle = handle.downcast::<Root>().expect("Base Root");
                self.settings_window = Some(handle);
                self.settings_hwnd = window_hwnd(handle, cx).unwrap_or_default();
            }
            Err(error) => {
                self.launcher_view.update(cx, |view, cx| {
                    view.launcher.settings_notice =
                        Some(format!("Could not open Settings: {error}"));
                    cx.notify();
                });
            }
        }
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

pub fn run_app(settings: Settings, start_visible: bool) {
    let theme = settings.theme;
    let font = settings.font;
    let key_settings = settings.clone();
    let (state, boot) = Launcher::boot(settings);

    application().with_assets(assets::Assets).run(move |cx| {
        init(cx);
        super::bind_configured_keys(&key_settings, cx);
        super::apply_theme(theme, cx);
        super::register_font(font, cx);
        super::apply_font(font, cx);

        let opened = open_window(launcher_options(start_visible, cx), cx, |window, cx| {
            let launcher_view = cx.new(|cx| LauncherView::with_launcher(state, window, cx));
            cx.new(|_| Shell::new(launcher_view, start_visible))
        });

        match opened {
            Ok((handle, shell)) => {
                let handle = handle.downcast::<Root>().expect("Base Root");
                shell.update(cx, |shell, cx| shell.attach(handle, boot, cx));
            }
            Err(error) => {
                eprintln!("pirsa: could not open launcher window: {error}");
                cx.quit();
            }
        }
    });
}

fn window_hwnd(handle: WindowHandle<Root>, cx: &mut App) -> Option<isize> {
    handle
        .update(cx, |_, window, _| window_hwnd_raw(window))
        .ok()
        .flatten()
}

fn window_hwnd_raw(window: &Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(window).ok()?;

    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}

fn launcher_options(_visible: bool, cx: &App) -> WindowOptions {
    // Always create the window as visible so GPUI applies `window_bounds`.
    // With `show: false` the bounds are skipped and Win32 keeps GPUI's
    // default size (1440x753 here); `Shell::attach` hides it via the native
    // hwnd when the launcher should start in the background.
    window_options(780.0, 480.0, true, false, cx)
}

fn settings_options(cx: &App) -> WindowOptions {
    window_options(980.0, 680.0, true, true, cx)
}

fn window_options(width: f32, height: f32, visible: bool, focus: bool, cx: &App) -> WindowOptions {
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
        window_background: WindowBackgroundAppearance::Transparent,
        is_resizable: false,
        is_minimizable: false,
        focus,
        show: visible,
        ..Default::default()
    }
}

mod nudger {
    pub fn show(hwnd: isize) {
        let _ = pirsa_platform::window::show(hwnd);
    }

    pub fn hide(hwnd: isize) {
        let _ = pirsa_platform::window::hide(hwnd);
    }

    pub fn hide_from_taskbar(hwnd: isize) {
        pirsa_platform::window::hide_from_taskbar(hwnd);
    }

    pub fn focus(hwnd: isize) {
        let _ = pirsa_platform::window::focus(hwnd);
    }

    pub fn is_visible(hwnd: isize) -> bool {
        pirsa_platform::window::is_visible(hwnd)
    }

    pub fn is_foreground(hwnd: isize) -> bool {
        pirsa_platform::window::is_foreground(hwnd)
    }
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("Pirsa only supports Windows.");

mod app;
mod cli;

use iced::{Font, window};
use pirsa_config::settings::{FontChoice, Settings};
use pirsa_config::util;
use pirsa_platform as platform;

use crate::app::Launcher;

fn main() -> iced::Result {
    if let Some(code) = cli::run_from_args() {
        std::process::exit(code);
    }

    std::panic::set_hook(Box::new(|info| {
        let profile = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };
        let version = env!("CARGO_PKG_VERSION");
        let backtrace = std::backtrace::Backtrace::force_capture();

        util::log(format!(
            "panic in Pirsa {version} ({profile}): {info}\n{backtrace}"
        ));

        // Release builds abort on panic, so show why before dying. Debug builds
        // keep the terminal backtrace instead of a modal dialog.
        #[cfg(not(debug_assertions))]
        platform::show_fatal_error(&format!(
            "Pirsa {version} crashed and must close.\n\n{info}\n\nDetails were written to:\n%LOCALAPPDATA%\\Pirsa\\launcher.log"
        ));
    }));

    if let Some(directory) = util::data_directory() {
        util::log(format!("data directory: {}", directory.display()));
    }

    let settings = Settings::load();
    let hotkey = platform::init(
        settings
            .binding(pirsa_config::BindingAction::ToggleLauncher)
            .cloned()
            .expect("default launcher binding is always present"),
        settings
            .binding(pirsa_config::BindingAction::Calculator)
            .cloned(),
    );
    let show_on_start =
        std::env::args().any(|argument| argument == "--show") || !hotkey.available();
    platform::set_start_visible(show_on_start);

    let default_font = Font::with_name(settings.font.name());
    let boot_settings = settings.clone();
    let custom_fonts: Vec<FontChoice> = [
        settings.font,
        settings.app_name_font,
        settings.category_font,
    ]
    .into_iter()
    .filter(|font| matches!(font, FontChoice::Custom { .. }))
    .collect();

    let mut daemon = iced::daemon(
        move || Launcher::boot(boot_settings.clone()),
        Launcher::update,
        Launcher::view,
    )
    .title(|state: &Launcher, window| state.title(window))
    .subscription(Launcher::subscription)
    .theme(|state: &Launcher, _window: window::Id| Some(state.window_theme()))
    .default_font(default_font)
    .antialiasing(true);

    // Load only the configured custom families, and only when one is selected.
    // The default system-font setup does not read the local font directory.
    if !custom_fonts.is_empty() {
        for font in platform::local_fonts().files_for(&custom_fonts) {
            daemon = daemon.font(font);
        }
    }

    daemon.run()
}

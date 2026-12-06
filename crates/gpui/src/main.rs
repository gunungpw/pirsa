#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("Pirsa only supports Windows.");

use pirsa::cli;
use pirsa_config::settings::Settings;
use pirsa_config::util;
use pirsa_platform as platform;

fn main() {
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
        settings
            .binding(pirsa_config::BindingAction::FileSearch)
            .cloned(),
    );
    let show_on_start =
        std::env::args().any(|argument| argument == "--show") || !hotkey.available();
    platform::set_start_visible(show_on_start);

    pirsa_gpui::run_app(settings, show_on_start);
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("Pirsa only supports Windows.");

use pirsa::cli;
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

    let (settings, scope) = pirsa_config::load_settings_and_scope();
    // A hand-edited settings file could drop the toggle binding;
    // fall back to the built-in default (present by construction).
    let toggle_binding = settings
        .binding(pirsa_config::BindingAction::ToggleLauncher)
        .cloned()
        .or_else(|| {
            pirsa_config::settings::Settings::default()
                .binding(pirsa_config::BindingAction::ToggleLauncher)
                .cloned()
        })
        .expect("built-in default toggle binding");
    let hotkey = platform::init(
        toggle_binding,
        settings
            .binding(pirsa_config::BindingAction::Calculator)
            .cloned(),
        settings
            .binding(pirsa_config::BindingAction::FileSearch)
            .cloned(),
        settings
            .binding(pirsa_config::BindingAction::Clipboard)
            .cloned(),
    );
    let show_on_start =
        std::env::args().any(|argument| argument == "--show") || !hotkey.available();
    platform::set_start_visible(show_on_start);

    pirsa_gpui::run_app(settings, scope, show_on_start);
}

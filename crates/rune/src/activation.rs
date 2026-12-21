//! Activation shell built on Rune's native APIs: system tray
//! (`rune::Tray`), global shortcuts (`AppHandle::register_shortcut`)
//! and single-instance (`rune::single_instance`). Replaces
//! `pirsa-activation` for the Rune port; the state-machine actions
//! stay the same.

use pirsa_config::keybind::{BindingAction, KeyChord};
use pirsa_config::util;
use rune::{AppHandle, ShortcutId, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use super::State;

/// Reverse-DNS id for `rune::single_instance`.
pub(super) const INSTANCE_ID: &str = "com.pirsa.launcher";

/// Whether this process is a Rune headless tooling run (`--snap`,
/// `--tree`, `--script`, `--trace`, ...): those must not claim the
/// single-instance name, register global shortcuts, or show a tray
/// icon.
pub(super) fn headless_tooling() -> bool {
    std::env::args().any(|argument| {
        matches!(
            argument.as_str(),
            "--snap"
                | "--strip"
                | "--tree"
                | "--trace"
                | "--trace-all"
                | "--script"
                | "--settle"
                | "--doc"
                | "--window"
                | "--playground"
        )
    })
}

/// Translates a Pirsa `KeyChord` into a Rune `Shortcut` accelerator
/// string (`alt+space`, `ctrl+w`, `ctrl+alt+shift+k`, ...).
pub(super) fn chord_to_accelerator(chord: &KeyChord) -> String {
    let mut parts = Vec::with_capacity(5);
    if chord.ctrl {
        parts.push("ctrl".to_owned());
    }
    if chord.alt {
        parts.push("alt".to_owned());
    }
    if chord.shift {
        parts.push("shift".to_owned());
    }
    if chord.logo {
        parts.push("super".to_owned());
    }
    let key = chord.key.to_ascii_lowercase();
    parts.push(if key == "esc" {
        "escape".to_owned()
    } else {
        key
    });
    parts.join("+")
}

/// Handler registered for one global action. Rune runs it on the
/// app thread with the shared state.
pub(super) fn shortcut_handler(
    action: BindingAction,
) -> impl Fn(&mut State, &mut rune::Tx) + Send + Sync + 'static {
    move |state, _tx| state.dispatch_global(action)
}

fn tray_icon() -> Option<TrayIcon> {
    let bytes = include_bytes!("../../../assets/icon.png");
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (color_type, _bit_depth) = reader.output_color_type();
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).ok()?;
    let pixels = &buffer[..info.buffer_size()];
    let rgba: Vec<u8> = match color_type {
        png::ColorType::Rgba => pixels.to_vec(),
        png::ColorType::Rgb => pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 0xff])
            .collect(),
        png::ColorType::GrayscaleAlpha => pixels
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[0], pixel[0], pixel[1]])
            .collect(),
        png::ColorType::Grayscale => pixels
            .iter()
            .flat_map(|&gray| [gray, gray, gray, 0xff])
            .collect(),
        png::ColorType::Indexed => return None,
    };
    Some(TrayIcon::rgba(info.width, info.height, rgba))
}

/// Starts the tray icon with the GPUI tray's menu (Open Pirsa,
/// Settings…, separator, Quit Pirsa). Left click shows the launcher.
pub(super) fn start_tray(handle: AppHandle<State>, tooltip: String) -> Option<Tray> {
    let icon = tray_icon()?;
    let spec = TraySpec::new("pirsa", "Pirsa", icon)
        .tooltip(tooltip)
        .menu(vec![
            TrayItem::action("open", "Open Pirsa"),
            TrayItem::action("settings", "Settings…"),
            TrayItem::Separator,
            TrayItem::action("quit", "Quit Pirsa"),
        ]);
    let event_handle = handle.clone();
    match Tray::new(spec, move |event| match event {
        TrayEvent::Activate { .. } => {
            event_handle.update(|state, _tx| {
                state.apply(pirsa::app::Message::Ui(pirsa::app::AppAction::ShowLauncher));
            });
        }
        TrayEvent::Menu(id) => match id.as_str() {
            "open" => {
                event_handle.update(|state, _tx| {
                    state.apply(pirsa::app::Message::Ui(pirsa::app::AppAction::ShowLauncher));
                });
            }
            "settings" => {
                event_handle.update(|state, _tx| {
                    state.apply(pirsa::app::Message::Ui(pirsa::app::AppAction::OpenSettings));
                });
            }
            "quit" => {
                event_handle.update(|state, _tx| {
                    state.apply(pirsa::app::Message::Ui(pirsa::app::AppAction::Quit));
                });
            }
            _ => {}
        },
        _ => {}
    }) {
        Ok(tray) => Some(tray),
        Err(error) => {
            util::log(format!("could not start the tray icon: {error}"));
            None
        }
    }
}

/// Watches the Win32 clipboard sequence off the UI thread and wakes
/// the app even while the launcher window is hidden, so captures
/// keep landing in clipboard history while Pirsa sits in the tray.
pub(super) fn start_clipboard_watcher(handle: AppHandle<State>) {
    let mut last = pirsa_platform::clipboard::sequence();
    let spawned = std::thread::Builder::new()
        .name("pirsa-clipboard-watch".to_owned())
        .spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_millis(150));
                let sequence = pirsa_platform::clipboard::sequence();
                if sequence == last {
                    continue;
                }
                last = sequence;
                handle.update(move |state, tx| {
                    state.poll_clipboard_sequence(sequence, tx);
                });
            }
        });
    if let Err(error) = spawned {
        util::log(format!("could not start the clipboard watcher: {error}"));
    }
}

/// The registration id for one bound action, kept in `State` so a
/// rebind can unregister the old chord before registering the new.
pub(super) type ShortcutRegistration = (String, ShortcutId);

#[cfg(test)]
mod tests {
    use rune::Shortcut;

    use super::*;

    #[test]
    fn bundled_icon_decodes_to_a_tray_icon() {
        assert!(tray_icon().is_some(), "assets/icon.png must decode");
    }

    #[test]
    fn chords_translate_to_rune_shortcut_accelerators() {
        let cases = [
            (KeyChord::new("Space").with_alt(), "alt+space"),
            (KeyChord::new("K").with_alt(), "alt+k"),
            (KeyChord::new("U").with_alt(), "alt+u"),
            (KeyChord::new("W").with_ctrl(), "ctrl+w"),
            (KeyChord::new(",").with_alt(), "alt+,"),
            (KeyChord::new("F5"), "f5"),
            (
                KeyChord::new("K").with_ctrl().with_alt().with_shift(),
                "ctrl+alt+shift+k",
            ),
        ];
        for (chord, expected) in cases {
            assert_eq!(chord_to_accelerator(&chord), expected);
            let accelerator = chord_to_accelerator(&chord);
            let parsed: Result<Shortcut, _> = accelerator.parse();
            if expected != "f5" {
                assert!(parsed.is_ok(), "parse {accelerator}: {parsed:?}");
            }
        }
    }
}

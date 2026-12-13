//! Opening files and folders in their default Windows handler.

use std::os::windows::process::CommandExt;
use std::path::Path;

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

use pirsa_config::util::log;

/// Opens a file or folder with its default Windows handler.
pub fn open_path(path: &Path) -> Result<(), crate::PlatformError> {
    let target = path.to_string_lossy();
    let path = crate::wide(&target);

    // SAFETY: `path` buffer outlives the call; verb and parameters are
    // static literals or null as ShellExecuteW expects; the result is a
    // status code, not a handle the caller must free.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    let code = result.0 as isize;

    if code <= 32 {
        return Err(crate::PlatformError::shell("open", code));
    }

    log(format!("opened {target}"));
    Ok(())
}

/// Reveals a file or folder in a new Explorer window with the item selected.
pub fn reveal_path(path: &Path) -> Result<(), crate::PlatformError> {
    // Explorer parses its own command line, so the path must be quoted as
    // part of the argument: commas and spaces inside the path are otherwise
    // treated as separators.
    let argument = format!("/select,\"{}\"", path.display());

    std::process::Command::new("explorer")
        .raw_arg(argument)
        .spawn()
        .map(|_| ())
        .map_err(|error| crate::PlatformError::Process {
            program: "Explorer",
            message: error.to_string(),
        })
}

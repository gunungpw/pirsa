//! Console attachment for the maintenance commands in the GUI binary.

use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole};

/// Attaches maintenance output to the invoking terminal.
///
/// The release binary uses the Windows GUI subsystem, so it has no console of
/// its own. When a command-line switch is present, attach to the parent
/// terminal; if none exists, create one so help and errors are still visible.
pub fn attach_console() {
    // SAFETY: both calls only affect the calling process's console attachment.
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            let _ = AllocConsole();
        }
    }
}

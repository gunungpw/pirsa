//! Timestamp formatting helpers for result rows.

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows::Win32::System::Time::FileTimeToSystemTime;

/// Seconds between 1601-01-01 (FILETIME epoch) and 1970-01-01 (Unix).
const WINDOWS_EPOCH_OFFSET_SECS: i64 = 11_644_473_600;

/// Formats a Unix timestamp as the local calendar date (`YYYY-MM-DD`).
#[must_use]
pub fn local_date(epoch_secs: i64) -> String {
    if epoch_secs <= 0 {
        return "—".to_owned();
    }
    let ticks = (epoch_secs + WINDOWS_EPOCH_OFFSET_SECS).unsigned_abs() * 10_000_000;
    let utc = FILETIME {
        dwLowDateTime: u32::try_from(ticks & 0xffff_ffff).unwrap_or(0),
        dwHighDateTime: u32::try_from(ticks >> 32).unwrap_or(0),
    };
    let mut local = FILETIME::default();
    let mut system = SYSTEMTIME::default();

    // SAFETY: both pointers reference valid stack locals for the duration
    // of the calls; failures fall through to the placeholder date.
    let converted = unsafe {
        FileTimeToLocalFileTime(std::ptr::from_ref(&utc), &raw mut local).is_ok()
            && FileTimeToSystemTime(std::ptr::from_ref(&local), &raw mut system).is_ok()
    };
    if !converted {
        return "—".to_owned();
    }
    format!(
        "{:04}-{:02}-{:02}",
        system.wYear, system.wMonth, system.wDay
    )
}

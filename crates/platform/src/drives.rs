//! Drive enumeration for callers that need attached volumes.

use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::core::PCWSTR;

use pirsa_config::{DriveDetails, DriveInfo, DriveKind};

// The Win32 drive-type values returned by GetDriveTypeW.
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;

/// Lists attached drives with their labels and free space.
///
/// This queries volume metadata, so it can block on absent or network drives
/// and must not run on the UI thread.
#[must_use]
pub fn list() -> Vec<DriveDetails> {
    let mut drives = Vec::new();

    for (letter, wide_root, kind) in drive_roots() {
        let (free_bytes, total_bytes) = free_space(&wide_root);

        drives.push(DriveDetails {
            info: DriveInfo { letter, kind },
            label: volume_label(&wide_root),
            free_bytes,
            total_bytes,
        });
    }

    drives.sort_by_key(|drive| drive.info.letter);
    drives
}

/// The minimal drive list the scope needs for root expansion.
///
/// Only reads the drive mask and type, never volume metadata, so it is safe
/// to call before the first frame.
#[must_use]
pub fn infos() -> Vec<DriveInfo> {
    let mut drives: Vec<DriveInfo> = drive_roots()
        .map(|(letter, _root, kind)| DriveInfo { letter, kind })
        .collect();

    drives.sort_by_key(|drive| drive.letter);
    drives
}

/// Attached drive letters, wide root paths, and kinds, excluding CD-ROM
/// and unknown device types that cannot be searched. The kind is sampled
/// once here and carried along, so a drive changing type between calls
/// cannot race the callers.
fn drive_roots() -> impl Iterator<Item = (char, Vec<u16>, DriveKind)> {
    // SAFETY: GetLogicalDrives returns a bitmask by value; no pointers.
    let mask = unsafe { GetLogicalDrives() };

    (0..26_u32).filter_map(move |bit| {
        if mask & (1 << bit) == 0 {
            return None;
        }

        let letter = char::from(b'A' + bit as u8);
        let root = crate::wide(&format!("{letter}:\\"));

        drive_kind(&root).map(|kind| (letter, root, kind))
    })
}

fn drive_kind(root: &[u16]) -> Option<DriveKind> {
    // SAFETY: `root` is a NUL-terminated wide buffer from `crate::wide`
    // owned by the caller and outliving the call.
    match unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } {
        DRIVE_FIXED => Some(DriveKind::Fixed),
        DRIVE_REMOVABLE => Some(DriveKind::Removable),
        DRIVE_REMOTE => Some(DriveKind::Remote),
        _ => None,
    }
}

fn free_space(root: &[u16]) -> (u64, u64) {
    let mut free = 0_u64;
    let mut total = 0_u64;

    // SAFETY: `root` outlives the call (see drive_kind); the two u64
    // out-pointers reference locals initialized to 0.
    let result = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(root.as_ptr()),
            Some(&raw mut free),
            Some(&raw mut total),
            None,
        )
    };

    if result.is_ok() {
        (free, total)
    } else {
        (0, 0)
    }
}

fn volume_label(root: &[u16]) -> String {
    let mut label = [0_u16; 64];
    let mut filesystem = [0_u16; 16];

    // SAFETY: `root` outlives the call; label/filesystem buffers are
    // zero-initialized locals passed with their true capacities.
    let result = unsafe {
        GetVolumeInformationW(
            PCWSTR(root.as_ptr()),
            Some(&mut label),
            None,
            None,
            None,
            Some(&mut filesystem),
        )
    };

    if result.is_err() {
        return String::new();
    }

    let length = label
        .iter()
        .position(|character| *character == 0)
        .unwrap_or(label.len());

    String::from_utf16_lossy(&label[..length]).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "depends on the host machine's drive list"]
    fn listing_has_unique_uppercase_letters_with_kind_labels() {
        // The concrete drives depend on the machine, but the shape is
        // invariant: at most 26 drives, each a unique uppercase letter
        // with a non-empty kind label, sorted by letter (list() sorts).
        let drives = list();

        assert!(drives.len() <= 26);
        assert!(
            drives
                .iter()
                .all(|drive| drive.info.letter.is_ascii_uppercase())
        );
        assert!(
            drives
                .iter()
                .all(|drive| !drive.info.kind.label().is_empty())
        );

        let mut letters: Vec<char> = drives.iter().map(|drive| drive.info.letter).collect();
        let count = letters.len();
        letters.dedup();
        assert_eq!(letters.len(), count, "drive letters are unique");
        assert!(
            drives
                .windows(2)
                .all(|pair| pair[0].info.letter < pair[1].info.letter),
            "drives are sorted by letter"
        );
    }

    #[test]
    #[ignore = "depends on the host machine's drive list"]
    fn infos_mirror_the_details() {
        let details = list();
        let infos = infos();

        assert_eq!(details.len(), infos.len());
    }
}

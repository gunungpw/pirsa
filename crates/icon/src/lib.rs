//! Windows shell icon extraction and its background worker.
//!
//! Icons are requested from the shell through `IShellItemImageFactory`, which
//! resolves both Start Menu shortcuts and packaged AppUserModelIDs to their
//! real icon. Extraction is best-effort: an app whose icon cannot be read
//! simply keeps the generated initial tile.

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ, SelectObject,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY,
};
use windows::core::PCWSTR;

use pirsa_config::util::log;
use pirsa_core::{AppEntry, Icon, LaunchTarget};

pub mod com;
mod worker;

pub use worker::extract_icons;

use crate::com::ComApartment;

/// Size requested from the shell. Larger than the 30 px row tile so the icon
/// stays crisp on scaled displays.
const ICON_SIZE: i32 = 64;
/// Sanity bound for a bitmap the shell reports back.
const MAX_ICON_SIDE: i32 = 512;

/// Extracts an icon for every app the shell can provide one for.
///
/// Normally called by the icon worker; the COM guard also supports direct
/// callers such as tests. Icons come from the on-disk cache when possible so a
/// launch does not re-ask the shell for every app.
#[must_use]
pub fn extract(apps: &[AppEntry]) -> Vec<(String, Icon)> {
    let _com = ComApartment::new();
    // Tests must not read or write the installed launcher's cache directory.
    let use_cache = !cfg!(test);

    let icons: Vec<(String, Icon)> = apps
        .iter()
        .filter_map(|app| {
            let key = app.search_key();

            if key.is_empty() {
                return None;
            }

            let icon = if use_cache {
                cache::load(app.target()).or_else(|| extract_and_cache(app.target()))
            } else {
                icon_for(app.target())
            }?;

            Some((key.to_owned(), icon))
        })
        .collect();

    if !cfg!(test) {
        log(format!(
            "loaded {} app icons for {} apps",
            icons.len(),
            apps.len()
        ));
    }

    icons
}

fn extract_and_cache(target: &LaunchTarget) -> Option<Icon> {
    let icon = icon_for(target)?;
    cache::store(target, &icon);
    Some(icon)
}

fn icon_for(target: &LaunchTarget) -> Option<Icon> {
    let path = match target {
        LaunchTarget::Shortcut(path) | LaunchTarget::Executable(path) => {
            path.to_string_lossy().into_owned()
        }
        LaunchTarget::Shell(target) => target.clone(),
    };
    let path = wide(&path);

    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None) }.ok()?;

    let bitmap = unsafe {
        factory.GetImage(
            SIZE {
                cx: ICON_SIZE,
                cy: ICON_SIZE,
            },
            SIIGBF_ICONONLY,
        )
    }
    .ok()?;

    let icon = unsafe { bitmap_to_icon(bitmap) };
    unsafe {
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
    };

    icon
}

/// Reads a shell icon bitmap into straight RGBA pixels.
///
/// # Safety
///
/// `bitmap` must be a valid bitmap handle owned by the caller.
unsafe fn bitmap_to_icon(bitmap: HBITMAP) -> Option<Icon> {
    let hdc = unsafe { CreateCompatibleDC(None) };

    if hdc.is_invalid() {
        return None;
    }

    let previous = unsafe { SelectObject(hdc, HGDIOBJ(bitmap.0)) };
    let icon = unsafe { read_bitmap(hdc, bitmap) };

    unsafe {
        SelectObject(hdc, previous);
        let _ = DeleteDC(hdc);
    }

    icon
}

unsafe fn read_bitmap(hdc: HDC, bitmap: HBITMAP) -> Option<Icon> {
    let mut description = BITMAP::default();
    let copied = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            size_of::<BITMAP>() as i32,
            Some((&raw mut description).cast::<c_void>()),
        )
    };

    if copied == 0 {
        return None;
    }

    let width = description.bmWidth;
    let height = description.bmHeight.unsigned_abs() as i32;

    if width <= 0 || height <= 0 || width > MAX_ICON_SIDE || height > MAX_ICON_SIDE {
        return None;
    }

    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = width;
    // Negative height asks for top-down rows, matching iced's RGBA layout.
    info.bmiHeader.biHeight = -height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB.0;

    let mut pixels = vec![0_u8; width as usize * height as usize * 4];

    let lines = unsafe {
        GetDIBits(
            hdc,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &raw mut info,
            DIB_RGB_COLORS,
        )
    };

    if lines == 0 {
        return None;
    }

    // A 32-bit DIB stores pixels as B, G, R, A; iced expects R, G, B, A.
    // This only reorders the channels, it never adjusts their values.
    bgra_to_rgba(&mut pixels);

    ensure_alpha(&mut pixels);

    Some(Icon {
        width: width as u32,
        height: height as u32,
        rgba: pixels,
    })
}

/// Reorders 32-bit DIB pixels from BGRA to RGBA, preserving every value.
fn bgra_to_rgba(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

/// Makes sure the bitmap has a usable alpha channel.
///
/// Some shell icons come back without alpha at all. In that case the mask is
/// reconstructed from the luminance, so an all-transparent icon does not turn
/// into an invisible (or solid black) square.
fn ensure_alpha(pixels: &mut [u8]) {
    let (chunks, _) = pixels.as_chunks_mut::<4>();

    if chunks.iter().any(|pixel| pixel[3] != 0) {
        return;
    }

    for pixel in chunks {
        let opaque = pixel[0] | pixel[1] | pixel[2] != 0;
        pixel[3] = if opaque { 255 } else { 0 };
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// On-disk icon cache.
///
/// Every icon costs a shell round-trip, so re-extracting the whole Start Menu
/// on each launch is the slowest part of startup. Entries are keyed by the
/// launch target plus, for file targets, its size and modification time, so an
/// updated app misses the cache instead of showing its previous icon.
mod cache {
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use pirsa_config::util::{data_directory, log};
    use pirsa_core::{Icon, LaunchTarget};

    const MAGIC: &[u8; 8] = b"PIRSAIC1";
    const HEADER_LEN: usize = MAGIC.len() + 4 + 4;
    const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
    const MAX_ENTRIES: usize = 512;

    static PRUNED: OnceLock<()> = OnceLock::new();

    pub(super) fn load(target: &LaunchTarget) -> Option<Icon> {
        let path = entry_path(target)?;

        decode(&std::fs::read(path).ok()?)
    }

    pub(super) fn store(target: &LaunchTarget, icon: &Icon) {
        let Some(path) = entry_path(target) else {
            return;
        };

        let Some(directory) = path.parent() else {
            return;
        };

        if std::fs::create_dir_all(directory).is_err() {
            return;
        }

        maybe_prune(directory);

        if let Err(error) = std::fs::write(&path, encode(icon)) {
            log(format!("could not cache an icon: {error}"));
        }
    }

    fn encode(icon: &Icon) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER_LEN + icon.rgba.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&icon.width.to_le_bytes());
        bytes.extend_from_slice(&icon.height.to_le_bytes());
        bytes.extend_from_slice(&icon.rgba);
        bytes
    }

    fn decode(bytes: &[u8]) -> Option<Icon> {
        if bytes.len() < HEADER_LEN || &bytes[..MAGIC.len()] != MAGIC {
            return None;
        }

        let width = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
        let height = u32::from_le_bytes(bytes[12..16].try_into().ok()?);
        let rgba = &bytes[HEADER_LEN..];

        if rgba.len() != width as usize * height as usize * 4 {
            return None;
        }

        Some(Icon {
            width,
            height,
            rgba: rgba.to_vec(),
        })
    }

    fn entry_path(target: &LaunchTarget) -> Option<PathBuf> {
        let (text, stamp) = key_parts(target)?;
        let directory = data_directory()?.join("icons");

        Some(directory.join(format!("{:016x}.ico", hash(&text, stamp))))
    }

    fn key_parts(target: &LaunchTarget) -> Option<(String, u64)> {
        match target {
            LaunchTarget::Shortcut(path) | LaunchTarget::Executable(path) => {
                let metadata = std::fs::metadata(path).ok()?;
                let modified = metadata
                    .modified()
                    .ok()?
                    .duration_since(UNIX_EPOCH)
                    .ok()?
                    .as_secs();

                Some((
                    path.to_string_lossy().into_owned(),
                    modified ^ metadata.len(),
                ))
            }
            // Shell targets have no file to stat; the AppUserModelID changes
            // only when the package itself does.
            LaunchTarget::Shell(shell) => Some((shell.clone(), 0)),
        }
    }

    fn hash(text: &str, stamp: u64) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;

        for byte in text.bytes().chain(stamp.to_le_bytes()) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }

        hash
    }

    /// Keeps the cache bounded. Runs at most once per process, when the first
    /// icon of the run is stored.
    fn maybe_prune(directory: &Path) {
        PRUNED.get_or_init(|| prune(directory));
    }

    fn prune(directory: &Path) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };

        let now = SystemTime::now();
        let mut files: Vec<(SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let modified = entry.metadata().ok()?.modified().ok()?;
                Some((modified, entry.path()))
            })
            .collect();

        files.sort_by_key(|entry| entry.0);

        for (modified, path) in &files {
            if now.duration_since(*modified).is_ok_and(|age| age > MAX_AGE) {
                let _ = std::fs::remove_file(path);
            }
        }

        let excess = files.len().saturating_sub(MAX_ENTRIES);

        for (_, path) in files.iter().take(excess) {
            let _ = std::fs::remove_file(path);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn icon() -> Icon {
            Icon {
                width: 2,
                height: 1,
                rgba: vec![1, 2, 3, 4, 5, 6, 7, 8],
            }
        }

        #[test]
        fn cache_round_trips() {
            let original = icon();
            let decoded = decode(&encode(&original)).expect("encoded icon should decode");

            assert_eq!(decoded.width, original.width);
            assert_eq!(decoded.height, original.height);
            assert_eq!(decoded.rgba, original.rgba);
        }

        #[test]
        fn damaged_entries_are_ignored() {
            assert!(decode(b"PIRSAIC1").is_none());
            assert!(decode(b"not an icon at all").is_none());

            let mut bytes = encode(&icon());
            bytes.push(0);

            assert!(decode(&bytes).is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system_executable(name: &str) -> Option<LaunchTarget> {
        let root = std::env::var_os("SystemRoot")?;
        let path = std::path::PathBuf::from(root).join("System32").join(name);

        path.is_file().then_some(LaunchTarget::Executable(path))
    }

    #[test]
    fn extracts_a_system_icon() {
        let Some(target) = system_executable("notepad.exe") else {
            return;
        };

        let apps = vec![AppEntry::new(
            "Notepad".to_owned(),
            "Test".to_owned(),
            target,
        )];
        let icons = extract(&apps);

        assert_eq!(icons.len(), 1, "notepad.exe should have an icon");

        let (key, icon) = &icons[0];
        assert_eq!(key, "notepad", "icons are keyed by the search key");
        assert!(icon.width > 0 && icon.height > 0);
        assert_eq!(
            icon.rgba.len(),
            icon.width as usize * icon.height as usize * 4
        );
        assert!(
            icon.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] != 0)
        );
    }

    #[test]
    fn channels_are_reordered_without_changing_values() {
        let mut pixels = vec![10, 20, 30, 40, 50, 60, 70, 80];

        bgra_to_rgba(&mut pixels);

        assert_eq!(pixels, vec![30, 20, 10, 40, 70, 60, 50, 80]);
    }

    #[test]
    fn missing_alpha_is_reconstructed() {
        let mut pixels = vec![0_u8, 0, 0, 0, 255, 128, 0, 0];

        ensure_alpha(&mut pixels);

        assert_eq!(pixels[3], 0);
        assert_eq!(pixels[7], 255);
    }

    #[test]
    fn existing_alpha_is_kept() {
        let mut pixels = vec![10_u8, 20, 30, 40, 50, 60, 70, 80];

        ensure_alpha(&mut pixels);

        assert_eq!(pixels[3], 40);
        assert_eq!(pixels[7], 80);
    }
}

//! Application discovery (Start Menu shortcuts and `shell:AppsFolder`) and
//! launching.

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SHGetKnownFolderItem, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

use pirsa_config::util::{is_noise_name, log, normalize_name};
use pirsa_core::{AppEntry, LaunchTarget, ScanResult};

use crate::com::ComApartment;

/// Discovers applications from the per-user and all-user Start Menu shortcut
/// folders, then adds packaged apps from `shell:AppsFolder`.
///
/// Normally called by the scan worker; it is also safe to call directly from
/// tests.
pub(crate) fn scan() -> ScanResult {
    let mut apps = Vec::new();
    let mut seen = HashSet::new();
    let mut warnings = Vec::new();

    for (root, source) in shortcut_roots() {
        if !root.is_dir() {
            continue;
        }

        collect_shortcuts(&root, &root, 0, &mut apps, &mut seen, &mut warnings);
        log(format!(
            "scanned shortcut root {} ({source})",
            root.display()
        ));
    }

    let before = apps.len();
    collect_apps_folder(&mut apps, &mut seen, &mut warnings);
    log(format!(
        "shell:AppsFolder added {} apps",
        apps.len() - before
    ));

    apps.sort_by(|left, right| {
        left.search_key()
            .cmp(right.search_key())
            .then_with(|| left.name().cmp(right.name()))
    });

    ScanResult {
        apps,
        warning: if warnings.is_empty() {
            None
        } else {
            Some(warnings.join(" "))
        },
    }
}

/// Launches an application through the Windows shell.
pub fn launch(app: &AppEntry) -> Result<(), crate::PlatformError> {
    let target = match app.target() {
        LaunchTarget::Shortcut(path) | LaunchTarget::Executable(path) => {
            path.to_string_lossy().into_owned()
        }
        LaunchTarget::Shell(target) => target.clone(),
    };

    let operation = crate::wide("open");
    let file = crate::wide(&target);

    // SAFETY: `operation`/`file` buffers outlive the call; parameters are
    // null as ShellExecuteW expects; the result is a status code, not a
    // handle the caller must free.
    let result = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            PCWSTR(operation.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    let code = result.0 as isize;
    if code <= 32 {
        return Err(crate::PlatformError::shell("start", code));
    }

    log(format!("launched {} via {}", app.name(), target));
    Ok(())
}

fn shortcut_roots() -> Vec<(PathBuf, &'static str)> {
    let mut roots = Vec::new();

    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push((
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
            "user",
        ));
    }

    if let Some(programdata) = std::env::var_os("PROGRAMDATA") {
        roots.push((
            PathBuf::from(programdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
            "common",
        ));
    }

    roots
}

fn collect_shortcuts(
    directory: &Path,
    root: &Path,
    depth: usize,
    apps: &mut Vec<AppEntry>,
    seen: &mut HashSet<String>,
    warnings: &mut Vec<String>,
) {
    if depth > 6 {
        return;
    }

    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) => {
            warnings.push(format!("Could not read {}: {error}", directory.display()));
            return;
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_dir() {
            collect_shortcuts(&path, root, depth + 1, apps, seen, warnings);
            continue;
        }

        if !file_type.is_file() {
            continue;
        }

        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();

        if !extension.eq_ignore_ascii_case("lnk") && !extension.eq_ignore_ascii_case("url") {
            continue;
        }

        let Some(name) = path
            .file_stem()
            .and_then(|name| name.to_str())
            .map(str::trim)
            .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("desktop"))
        else {
            continue;
        };

        let key = normalize_name(name);

        // "Uninstall Steam", "Readme", "Website" and friends are support
        // material, not applications worth a row.
        if key.is_empty() || is_noise_name(&key) || !seen.insert(key) {
            continue;
        }

        let category = path
            .parent()
            .and_then(|parent| parent.strip_prefix(root).ok())
            .and_then(|relative| relative.components().next_back())
            .and_then(|component| component.as_os_str().to_str())
            .filter(|category| !category.is_empty())
            .map_or_else(
                || "Start Menu".to_owned(),
                |category| format!("Start Menu · {category}"),
            );

        apps.push(AppEntry::new(
            name.to_owned(),
            category,
            LaunchTarget::Shortcut(path),
        ));
    }
}

/// Adds applications from the shell's virtual `shell:AppsFolder`.
///
/// The folder includes packaged (UWP/MSIX) apps and Win32 apps registered with
/// the shell, many of which have no Start Menu shortcut. Items that are really
/// website links, documentation, or duplicates of an already-scanned shortcut
/// are skipped.
fn collect_apps_folder(
    apps: &mut Vec<AppEntry>,
    seen: &mut HashSet<String>,
    warnings: &mut Vec<String>,
) {
    // SAFETY (whole fn): the COM apartment is initialized above; folder
    // and enumerator are COM objects owned by locals for the loop; Next
    // writes into the initialized `buffer` slot and `fetched` is checked
    // before the item is taken.
    let com = ComApartment::new();
    if !com.is_initialized() {
        warnings.push("COM is unavailable on this thread; shell:AppsFolder skipped".to_owned());
        return;
    }

    let folder: IShellItem =
        match unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) } {
            Ok(folder) => folder,
            Err(error) => {
                warnings.push(format!("Could not open shell:AppsFolder: {error}"));
                return;
            }
        };

    let enumerator: IEnumShellItems = match unsafe { folder.BindToHandler(None, &BHID_EnumItems) } {
        Ok(enumerator) => enumerator,
        Err(error) => {
            warnings.push(format!("Could not list shell:AppsFolder: {error}"));
            return;
        }
    };

    let mut buffer = [None];

    loop {
        let mut fetched = 0u32;
        let step = unsafe { enumerator.Next(&mut buffer, Some(&raw mut fetched)) };

        if step.is_err() || fetched == 0 {
            break;
        }

        let Some(item) = buffer[0].take() else {
            break;
        };

        let Some(name) = shell_item_name(&item, SIGDN_NORMALDISPLAY) else {
            continue;
        };
        let Some(parsing) = shell_item_name(&item, SIGDN_DESKTOPABSOLUTEPARSING) else {
            continue;
        };

        let key = normalize_name(&name);
        if key.is_empty() || is_noise_name(&key) || seen.contains(&key) {
            continue;
        }

        let Some(target) = apps_folder_target(&parsing) else {
            continue;
        };

        seen.insert(key);
        apps.push(AppEntry::new(name, "Apps folder".to_owned(), target));
    }
}

fn shell_item_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    // SAFETY: GetDisplayName returns a CoTaskMem PWSTR owned by the
    // caller; it is converted to a String and freed below on all paths.
    let name = unsafe { item.GetDisplayName(kind) }.ok()?;
    let text = unsafe { name.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(name.0 as *const c_void)) };
    text
}

/// Turns an AppsFolder parsing name into a launch target.
///
/// Filesystem entries launch directly. AppUserModelIDs and other shell ids
/// launch through the AppsFolder namespace, which is the same path Explorer
/// uses. Web links and documentation shortcuts are ignored.
fn apps_folder_target(parsing: &str) -> Option<LaunchTarget> {
    let parsing = parsing.trim();

    if parsing.is_empty() {
        return None;
    }

    let lower = parsing.to_ascii_lowercase();

    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || Path::new(&lower)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("url"))
    {
        return None;
    }

    if parsing.starts_with("::{") {
        return Some(LaunchTarget::Shell(parsing.to_owned()));
    }

    // Leave URI-style targets such as `shell:` and `ms-settings:` alone.
    // A single-letter scheme is a drive letter, not a protocol.
    if let Some((scheme, _)) = parsing.split_once(':')
        && is_uri_scheme(scheme)
    {
        return Some(LaunchTarget::Shell(parsing.to_owned()));
    }

    if Path::new(parsing).is_absolute() {
        return Some(LaunchTarget::Executable(PathBuf::from(parsing)));
    }

    Some(LaunchTarget::Shell(format!("shell:AppsFolder\\{parsing}")))
}

/// RFC 3986-ish scheme check. A single letter is a Windows drive, not a
/// protocol, so it is deliberately rejected here.
fn is_uri_scheme(scheme: &str) -> bool {
    let mut characters = scheme.chars();
    let Some(first) = characters.next() else {
        return false;
    };

    first.is_ascii_alphabetic()
        && scheme.len() > 1
        && characters.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_folder_targets_files_and_app_ids() {
        assert_eq!(
            apps_folder_target(r"C:\Program Files\App\app.exe"),
            Some(LaunchTarget::Executable(PathBuf::from(
                r"C:\Program Files\App\app.exe"
            )))
        );
        assert_eq!(
            apps_folder_target("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            Some(LaunchTarget::Shell(
                r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".to_owned()
            ))
        );
        assert_eq!(
            apps_folder_target(r"shell:AppsFolder\some-app"),
            Some(LaunchTarget::Shell(r"shell:AppsFolder\some-app".to_owned()))
        );
        assert_eq!(
            apps_folder_target(r"::{031E4825-7B94-4DC3-B131-E946B44C8DD5}"),
            Some(LaunchTarget::Shell(
                r"::{031E4825-7B94-4DC3-B131-E946B44C8DD5}".to_owned()
            ))
        );
        assert_eq!(
            apps_folder_target("ms-settings:privacy"),
            Some(LaunchTarget::Shell("ms-settings:privacy".to_owned()))
        );
        assert_eq!(apps_folder_target("https://example.com"), None);
        assert_eq!(apps_folder_target(r"C:\Docs\manual.url"), None);
        assert_eq!(apps_folder_target("   "), None);
    }

    #[test]
    #[ignore = "scans the host's real Start Menu and shell:AppsFolder"]
    fn apps_folder_scan_returns_well_formed_entries() {
        // The host's app count varies (clean installs may have few), so
        // assert the invariants scan() guarantees instead of a count:
        // every entry is named and search keys are unique (deduped).
        let result = scan();
        let from_folder = result
            .apps
            .iter()
            .filter(|app| app.detail() == "Apps folder")
            .count();

        println!(
            "apps={} from_apps_folder={} warning={:?}",
            result.apps.len(),
            from_folder,
            result.warning
        );

        assert!(
            result.apps.iter().all(|app| !app.name().trim().is_empty()),
            "every scanned app has a name"
        );

        let mut keys: Vec<String> = result
            .apps
            .iter()
            .map(|app| app.search_key().to_owned())
            .collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), result.apps.len(), "search keys are unique");
    }

    #[test]
    fn collect_shortcuts_filters_dedupes_and_buckets_by_folder() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("Programs");
        let tools = root.join("Tools");
        std::fs::create_dir_all(&tools).unwrap();
        for relative in ["Alpha.lnk", "notes.txt", "Desktop.lnk"] {
            std::fs::write(root.join(relative), b"").unwrap();
        }
        std::fs::write(tools.join("Beta.url"), b"").unwrap();
        std::fs::write(tools.join("Alpha.lnk"), b"").unwrap();

        let mut apps = Vec::new();
        let mut seen = HashSet::new();
        let mut warnings = Vec::new();
        collect_shortcuts(&root, &root, 0, &mut apps, &mut seen, &mut warnings);

        let mut names: Vec<&str> = apps.iter().map(AppEntry::name).collect();
        names.sort_unstable();
        assert_eq!(names, ["Alpha", "Beta"]);
        assert!(warnings.is_empty(), "warnings: {warnings:?}");

        let beta = apps.iter().find(|app| app.name() == "Beta").unwrap();
        assert_eq!(beta.detail(), "Start Menu · Tools");
    }

    #[test]
    fn collect_shortcuts_respects_the_depth_cap() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("Programs");
        let deep = root
            .join("a")
            .join("b")
            .join("c")
            .join("d")
            .join("e")
            .join("f")
            .join("g");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(root.join("Shallow.lnk"), b"").unwrap();
        std::fs::write(deep.join("Deep.lnk"), b"").unwrap();

        let mut apps = Vec::new();
        let mut seen = HashSet::new();
        let mut warnings = Vec::new();
        collect_shortcuts(&root, &root, 0, &mut apps, &mut seen, &mut warnings);

        let names: Vec<&str> = apps.iter().map(AppEntry::name).collect();
        assert_eq!(names, ["Shallow"]);
    }

    #[test]
    fn collect_shortcuts_reports_an_unreadable_directory() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing");

        let mut apps = Vec::new();
        let mut seen = HashSet::new();
        let mut warnings = Vec::new();
        collect_shortcuts(&missing, &missing, 0, &mut apps, &mut seen, &mut warnings);

        assert!(apps.is_empty());
        assert_eq!(warnings.len(), 1);
    }
}

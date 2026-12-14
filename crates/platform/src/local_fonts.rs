//! Fonts stored in the user's local font directory.
//!
//! The directory is the XDG user font directory. On native Windows the home
//! directory resolves from USERPROFILE (with HOME as a fallback for
//! environments that set it), so the directory is usually
//! %USERPROFILE%\.local\share\fonts.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pirsa_config::settings::FontChoice;
use pirsa_config::util::log;

const MAX_DEPTH: u8 = 3;

/// A font file and the families it contains.
#[derive(Debug)]
struct LocalFontFile {
    path: PathBuf,
    families: Vec<String>,
}

/// Font files and the families they contain, discovered once at startup.
///
/// The file contents are intentionally not retained: a user font directory can
/// contain gigabytes of fonts, and the GUI keeps its own copy of every file it
/// loads. LocalFonts::files_for reads only the families the launcher needs.
#[derive(Debug, Default)]
pub struct LocalFonts {
    files: Vec<LocalFontFile>,
    /// One choice per family found in the directory.
    pub choices: Vec<FontChoice>,
}

impl LocalFonts {
    /// Reads the font files that contain any of the requested families.
    ///
    /// System font families usually have no local files, so this returns an
    /// empty vector for them.
    #[must_use]
    pub fn files_for(&self, choices: &[FontChoice]) -> Vec<Vec<u8>> {
        self.files
            .iter()
            .filter(|file| {
                choices.iter().any(|choice| {
                    file.families
                        .iter()
                        .any(|family| family.eq_ignore_ascii_case(choice.name()))
                })
            })
            .filter(|file| is_needed_weight(&file.path))
            .filter_map(|file| read_font(&file.path))
            .collect()
    }

    /// Reads the font files for one family.
    #[must_use]
    pub fn files_for_family(&self, family: &str) -> Vec<Vec<u8>> {
        self.files
            .iter()
            .filter(|file| {
                file.families
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(family))
            })
            .filter(|file| is_needed_weight(&file.path))
            .filter_map(|file| read_font(&file.path))
            .collect()
    }
}

/// Only the weights the launcher paints are worth keeping in memory. Variable
/// and unlabelled files are kept, but Medium/SemiBold/Light/Thin/etc. are not.
fn is_needed_weight(path: &Path) -> bool {
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    ![
        "medium",
        "semibold",
        "demibold",
        "light",
        "thin",
        "extrabold",
        "black",
        "semilight",
    ]
    .iter()
    .any(|weight| name.contains(weight))
}

fn read_font(path: &Path) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            log(format!(
                "could not read local font {}: {error}",
                path.display()
            ));
            None
        }
    }
}

/// Returns the fonts found in the user's local font directory, scanning once.
pub fn local_fonts() -> &'static LocalFonts {
    static FONTS: OnceLock<LocalFonts> = OnceLock::new();

    FONTS.get_or_init(load)
}

/// The directory scanned for local fonts.
#[must_use]
pub fn directory() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var_os("HOME").filter(|value| !value.is_empty()))?;

    Some(
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("fonts"),
    )
}

fn load() -> LocalFonts {
    directory().map_or_else(LocalFonts::default, |directory| load_from(&directory))
}

fn load_from(directory: &Path) -> LocalFonts {
    if !directory.is_dir() {
        return LocalFonts::default();
    }

    let mut paths = Vec::new();
    collect_font_files(directory, 0, &mut paths);
    paths.sort();

    let mut files = Vec::with_capacity(paths.len());
    let mut families = BTreeSet::new();

    for path in paths {
        let font_families = families_in_file(&path);

        if font_families.is_empty() {
            log(format!(
                "skipping unsupported local font {}",
                path.display()
            ));
            continue;
        }

        families.extend(font_families.iter().cloned());
        files.push(LocalFontFile {
            path,
            families: font_families,
        });
    }

    let choices: Vec<FontChoice> = families
        .into_iter()
        .map(|family| FontChoice::custom(&family))
        .collect();

    log(format!(
        "loaded {} local font file(s) with {} families from {}",
        files.len(),
        choices.len(),
        directory.display()
    ));

    LocalFonts { files, choices }
}

fn collect_font_files(directory: &Path, depth: u8, paths: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };

    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();

        if file_type.is_dir() {
            if depth < MAX_DEPTH {
                collect_font_files(&path, depth + 1, paths);
            }
        } else if file_type.is_file() && is_font_file(&path) {
            paths.push(path);
        }
    }
}

fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["ttf", "otf", "ttc", "otc"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

fn families_in_file(path: &Path) -> Vec<String> {
    let mut database = fontdb::Database::new();
    // Source::File memory-maps the font while it is parsed and drops the
    // mapping afterward, instead of keeping every font file in memory.
    let ids = database.load_font_source(fontdb::Source::File(path.to_path_buf()));

    ids.iter()
        .filter_map(|id| database.face(*id))
        .filter_map(|face| face.families.first())
        .map(|(family, _)| family.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_files_are_recognized_by_extension() {
        assert!(is_font_file(Path::new("regular.ttf")));
        assert!(is_font_file(Path::new("Regular.OTF")));
        assert!(is_font_file(Path::new("collection.ttc")));
        assert!(!is_font_file(Path::new("readme.txt")));
        assert!(!is_font_file(Path::new("font")));
    }

    #[test]
    fn invalid_font_data_has_no_families() {
        let path =
            std::env::temp_dir().join(format!("pirsa-invalid-font-{}.ttf", std::process::id()));
        std::fs::write(&path, b"not a font").unwrap();

        assert!(families_in_file(&path).is_empty());

        let _ = std::fs::remove_file(path);
    }

    #[test]
    #[ignore = "requires the host's Windows font directory and segoeui.ttf"]
    fn a_real_font_yields_its_family() {
        let windows = std::env::var_os("WINDIR").expect("WINDIR is set on Windows test hosts");
        let path = PathBuf::from(windows).join("Fonts").join("segoeui.ttf");

        assert!(
            path.is_file(),
            "segoeui.ttf ships with every Windows client: {}",
            path.display()
        );

        assert!(
            families_in_file(&path)
                .iter()
                .any(|family| family == "Segoe UI")
        );
    }

    #[test]
    #[ignore = "requires the host's Windows font directory and segoeui.ttf"]
    fn nested_font_files_are_discovered() {
        let windows = std::env::var_os("WINDIR").expect("WINDIR is set on Windows test hosts");
        let source = PathBuf::from(windows).join("Fonts").join("segoeui.ttf");
        assert!(
            source.is_file(),
            "segoeui.ttf ships with every Windows client: {}",
            source.display()
        );

        let directory =
            std::env::temp_dir().join(format!("pirsa-local-fonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(directory.join("nested")).unwrap();
        std::fs::copy(source, directory.join("nested").join("segoeui.ttf")).unwrap();

        let fonts = load_from(&directory);

        assert_eq!(fonts.files.len(), 1);
        assert!(
            fonts
                .choices
                .iter()
                .any(|choice| choice.name() == "Segoe UI")
        );
        assert_eq!(fonts.files_for(&[FontChoice::SegoeUi]).len(), 1);
        assert!(fonts.files_for(&[FontChoice::Arial]).is_empty());
        assert_eq!(fonts.files_for_family("Segoe UI").len(), 1);
        assert!(fonts.files_for_family("Arial").is_empty());

        let _ = std::fs::remove_dir_all(directory);
    }
}

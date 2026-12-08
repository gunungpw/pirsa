//! Shared application models used by the core, platform, and UI crates.

use std::path::PathBuf;
use std::sync::Arc;

use pirsa_config::util::SearchText;
use pirsa_rank::ids::app_item_id;

/// Where an application should be launched from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchTarget {
    /// A `.lnk` or `.url` file in a Start Menu folder.
    Shortcut(PathBuf),
    /// An executable path.
    Executable(PathBuf),
    /// A shell target, such as an AppUserModelID or `shell:` path.
    Shell(String),
}

/// A searchable application.
#[derive(Debug, Clone)]
pub struct AppEntry {
    name: String,
    detail: String,
    target: LaunchTarget,
    /// Stable usage-table id, built once at scan time.
    item_id: Arc<str>,
    /// Lowercased display name for cheap match-tier checks.
    name_lower: String,
    name_search: SearchText,
    detail_search: SearchText,
}

impl AppEntry {
    /// Builds an entry and precomputes the text used by search.
    #[must_use]
    pub fn new(name: String, detail: String, target: LaunchTarget) -> Self {
        let name_search = SearchText::new(&name);
        let detail_search = SearchText::new(&detail);
        let item_id = Arc::from(app_item_id(name_search.normalized()).as_str());
        let name_lower = name.to_lowercase();

        Self {
            name,
            detail,
            target,
            item_id,
            name_lower,
            name_search,
            detail_search,
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    #[must_use]
    pub fn target(&self) -> &LaunchTarget {
        &self.target
    }

    /// Stable usage-table id for this app.
    #[must_use]
    pub fn item_id(&self) -> &str {
        &self.item_id
    }

    /// Lowercased display name used for match tiers.
    #[must_use]
    pub fn name_lower(&self) -> &str {
        &self.name_lower
    }

    /// Normalized name used for de-duplication, usage history, and searching.
    #[must_use]
    pub fn search_key(&self) -> &str {
        self.name_search.normalized()
    }

    /// Precomputed text for the display name.
    #[must_use]
    pub fn name_search(&self) -> &SearchText {
        &self.name_search
    }

    /// Precomputed text for the category/kind detail.
    #[must_use]
    pub fn detail_search(&self) -> &SearchText {
        &self.detail_search
    }
}

/// A file or folder returned by the durable file index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    path: PathBuf,
    name: String,
    is_dir: bool,
    size: u64,
    modified: u64,
    usage_key: String,
}

impl FileEntry {
    #[must_use]
    pub fn new(
        path: PathBuf,
        name: String,
        is_dir: bool,
        size: u64,
        modified: u64,
        usage_key: String,
    ) -> Self {
        Self {
            path,
            name,
            is_dir,
            size,
            modified,
            usage_key,
        }
    }

    #[must_use]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn is_dir(&self) -> bool {
        self.is_dir
    }

    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }

    #[must_use]
    pub fn modified(&self) -> u64 {
        self.modified
    }

    /// Stable key used by the persistent usage table.
    #[must_use]
    pub fn usage_key(&self) -> &str {
        &self.usage_key
    }
}

/// The broad category used by the file-search filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileCategory {
    Folder,
    Document,
    Image,
    Code,
    Other,
}

impl FileEntry {
    fn extension(&self) -> Option<&str> {
        self.path.extension().and_then(std::ffi::OsStr::to_str)
    }

    /// The filter bucket this entry belongs to.
    #[must_use]
    pub fn category(&self) -> FileCategory {
        const DOCUMENTS: &[&str] = &[
            "pdf", "doc", "docx", "odt", "rtf", "txt", "md", "markdown", "log", "csv", "xls",
            "xlsx", "ppt", "pptx",
        ];
        const IMAGES: &[&str] = &[
            "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico", "tif", "tiff", "heic", "avif",
        ];
        const CODE: &[&str] = &[
            "rs", "ts", "tsx", "js", "jsx", "py", "go", "java", "c", "h", "cpp", "hpp", "cc", "hh",
            "cs", "rb", "php", "sh", "bash", "ps1", "bat", "cmd", "json", "jsonc", "toml", "yaml",
            "yml", "xml", "html", "htm", "css", "scss", "sass", "less", "sql", "kt", "kts",
            "swift", "lua", "r", "dart", "vue", "svelte",
        ];

        if self.is_dir {
            return FileCategory::Folder;
        }

        let Some(extension) = self.extension() else {
            return FileCategory::Other;
        };

        if has_extension(DOCUMENTS, extension) {
            FileCategory::Document
        } else if has_extension(IMAGES, extension) {
            FileCategory::Image
        } else if has_extension(CODE, extension) {
            FileCategory::Code
        } else {
            FileCategory::Other
        }
    }

    /// A short human-readable type for the file list.
    #[must_use]
    pub fn kind_label(&self) -> &'static str {
        const LABELS: &[(&str, &str)] = &[
            ("pdf", "PDF Document"),
            ("doc", "Word Document"),
            ("docx", "Word Document"),
            ("xls", "Spreadsheet"),
            ("xlsx", "Spreadsheet"),
            ("csv", "Spreadsheet"),
            ("ppt", "Presentation"),
            ("pptx", "Presentation"),
            ("md", "Markdown"),
            ("markdown", "Markdown"),
            ("txt", "Text File"),
            ("log", "Text File"),
            ("png", "Image"),
            ("jpg", "Image"),
            ("jpeg", "Image"),
            ("gif", "Image"),
            ("webp", "Image"),
            ("svg", "Image"),
            ("bmp", "Image"),
            ("ico", "Image"),
            ("tif", "Image"),
            ("tiff", "Image"),
            ("heic", "Image"),
            ("avif", "Image"),
            ("mp4", "Video"),
            ("mkv", "Video"),
            ("avi", "Video"),
            ("mov", "Video"),
            ("webm", "Video"),
            ("mp3", "Audio"),
            ("wav", "Audio"),
            ("flac", "Audio"),
            ("ogg", "Audio"),
            ("m4a", "Audio"),
            ("zip", "Archive"),
            ("7z", "Archive"),
            ("rar", "Archive"),
            ("tar", "Archive"),
            ("gz", "Archive"),
            ("bz2", "Archive"),
            ("xz", "Archive"),
            ("json", "JSON File"),
            ("jsonc", "JSON File"),
            ("toml", "TOML File"),
            ("yaml", "YAML File"),
            ("yml", "YAML File"),
            ("xml", "XML File"),
            ("html", "HTML File"),
            ("htm", "HTML File"),
            ("css", "Stylesheet"),
            ("scss", "Stylesheet"),
            ("sass", "Stylesheet"),
            ("less", "Stylesheet"),
            ("rs", "Rust Source"),
            ("ts", "TypeScript"),
            ("tsx", "TypeScript"),
            ("js", "JavaScript"),
            ("jsx", "JavaScript"),
            ("py", "Python"),
            ("go", "Go Source"),
            ("java", "Java Source"),
            ("kt", "Java Source"),
            ("kts", "Java Source"),
            ("c", "C Source"),
            ("h", "C Source"),
            ("cpp", "C++ Source"),
            ("hpp", "C++ Source"),
            ("cc", "C++ Source"),
            ("hh", "C++ Source"),
            ("cs", "C# Source"),
            ("rb", "Ruby"),
            ("php", "PHP"),
            ("sh", "Shell Script"),
            ("bash", "Shell Script"),
            ("ps1", "PowerShell Script"),
            ("bat", "Batch File"),
            ("cmd", "Batch File"),
            ("exe", "Application"),
        ];

        if self.is_dir {
            return "Folder";
        }

        let Some(extension) = self.extension() else {
            return "File";
        };

        // First match wins, so keep specific labels before generic ones.
        LABELS
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(extension))
            .map_or("File", |(_, label)| label)
    }
}

fn has_extension(candidates: &[&str], extension: &str) -> bool {
    candidates
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(extension))
}
/// Result of an application scan (Start Menu plus `shell:AppsFolder`).
#[derive(Debug, Default, Clone)]
pub struct ScanResult {
    pub apps: Vec<AppEntry>,
    pub warning: Option<String>,
}

/// Whether the global hotkey could be installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum HotkeyStatus {
    Pending = 0,
    Ready = 1,
    Unavailable = 2,
}

impl HotkeyStatus {
    #[must_use]
    pub fn available(self) -> bool {
        self == Self::Ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn file(name: &str, is_dir: bool) -> FileEntry {
        FileEntry::new(
            PathBuf::from(format!(r"C:\work\{name}")),
            name.to_owned(),
            is_dir,
            0,
            0,
            name.to_owned(),
        )
    }

    #[test]
    fn file_categories_and_labels() {
        assert_eq!(file("Projects", true).category(), FileCategory::Folder);
        assert_eq!(file("report.pdf", false).category(), FileCategory::Document);
        assert_eq!(file("shot.png", false).category(), FileCategory::Image);
        assert_eq!(file("main.rs", false).category(), FileCategory::Code);
        assert_eq!(file("data.bin", false).category(), FileCategory::Other);
        assert_eq!(file("report.pdf", false).kind_label(), "PDF Document");
        assert_eq!(file("main.rs", false).kind_label(), "Rust Source");
        assert_eq!(file("Projects", true).kind_label(), "Folder");

        // Extensions are matched case-insensitively without allocating.
        assert_eq!(file("SHOT.PNG", false).category(), FileCategory::Image);
        assert_eq!(file("MAIN.RS", false).kind_label(), "Rust Source");
        assert_eq!(file("Readme", false).kind_label(), "File");
    }
}

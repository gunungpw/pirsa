//! Stable identifiers used by the usage table and the durable index.

use std::path::Path;

/// Stable usage id for an application.
#[must_use]
pub fn app_item_id(key: &str) -> String {
    format!("app:{key}")
}

/// Stable usage id for a file, built from a normalized path key.
#[must_use]
pub fn file_item_id(path_key: &str) -> String {
    format!("file:{path_key}")
}

/// Normalized path key: lower case, backslash separators, no trailing slash.
#[must_use]
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_stable_across_case_and_separators() {
        let path = Path::new("C:/Work/Reports/");

        assert_eq!(path_key(path), "c:\\work\\reports");
        assert_eq!(file_item_id(&path_key(path)), "file:c:\\work\\reports");
        assert_eq!(app_item_id("Notepad"), "app:Notepad");
    }
}

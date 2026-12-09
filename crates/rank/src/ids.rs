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

/// Stable usage id for a file, built directly from a display path in one
/// allocation. Equivalent to `file_item_id(&path_key(path))` for the path
/// the display was derived from, without the intermediate strings.
#[must_use]
pub fn file_item_id_from_display(display: &str) -> String {
    let trimmed = display.trim_end_matches(['\\', '/']);
    let mut id = String::with_capacity(trimmed.len() + 5);
    id.push_str("file:");
    for character in trimmed.chars() {
        if character == '/' {
            id.push('\\');
        } else {
            id.extend(character.to_lowercase());
        }
    }
    id
}

/// Normalized path key: lower case, backslash separators, no trailing slash.
/// Delegates to the single implementation in `pirsa-config::util` so the
/// fingerprint and item-id builders can never drift apart.
#[must_use]
pub fn path_key(path: &Path) -> String {
    pirsa_config::util::path_key(path)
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
        assert_eq!(
            file_item_id_from_display("C:/Work/Reports/"),
            "file:c:\\work\\reports"
        );
    }
}

//! Stable identifiers used by the usage table and the durable index.

use std::borrow::Borrow;
use std::fmt;
use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;

/// Stable item identifier: an app key (`app:...`) or a file path key
/// (`file:...`).
///
/// Wraps a shared `Arc<str>` so ids can be map keys, cloned cheaply, and
/// shared between an entry and the snapshot index without copying the
/// text. Serialization delegates to `str`, so the on-disk bincode
/// encoding is byte-identical to the previous plain-`String` form.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId(Arc<str>);

impl ItemId {
    /// The id text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes the id into an owned `String`.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0.to_string()
    }
}

impl Deref for ItemId {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for ItemId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for ItemId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<String> for ItemId {
    fn from(value: String) -> Self {
        Self(Arc::from(value))
    }
}

impl From<&str> for ItemId {
    fn from(value: &str) -> Self {
        Self(Arc::from(value))
    }
}

impl From<Arc<str>> for ItemId {
    fn from(value: Arc<str>) -> Self {
        Self(value)
    }
}

impl From<&Arc<str>> for ItemId {
    fn from(value: &Arc<str>) -> Self {
        Self(Arc::clone(value))
    }
}

impl From<ItemId> for String {
    fn from(value: ItemId) -> Self {
        value.into_string()
    }
}

impl PartialEq<str> for ItemId {
    fn eq(&self, other: &str) -> bool {
        &*self.0 == other
    }
}

impl PartialEq<&str> for ItemId {
    fn eq(&self, other: &&str) -> bool {
        &*self.0 == *other
    }
}

impl PartialEq<String> for ItemId {
    fn eq(&self, other: &String) -> bool {
        &*self.0 == other.as_str()
    }
}

impl serde::Serialize for ItemId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for ItemId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        <String as serde::Deserialize>::deserialize(deserializer).map(Into::into)
    }
}

/// Stable usage id for an application.
#[must_use]
pub fn app_item_id(key: &str) -> ItemId {
    ItemId(Arc::from(format!("app:{key}")))
}

/// Stable usage id for a file, built from a normalized path key.
#[must_use]
pub fn file_item_id(path_key: &str) -> ItemId {
    ItemId(Arc::from(format!("file:{path_key}")))
}

/// Stable usage id for a file, built directly from a display path.
///
/// Delegates to the same normalization used by [`path_key`], so the id
/// recorded at insert time and the id used to remove a path can never
/// differ (for example on non-ASCII case folding).
#[must_use]
pub fn file_item_id_from_display(display: &str) -> ItemId {
    file_item_id(&pirsa_config::util::path_key_text(display))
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

    #[test]
    fn display_and_path_ids_agree_on_non_ascii_case_folding() {
        let display = "C:/ΟΔΟΣ/Straße.txt";
        let path = Path::new(display);

        assert_eq!(
            file_item_id_from_display(display),
            file_item_id(&path_key(path))
        );
    }
}

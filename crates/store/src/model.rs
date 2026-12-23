//! Entry records and their on-disk file layouts.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use pirsa_core::{FileCategory, file_category, file_kind_label};
use pirsa_rank::frecency::UsageStats;
use pirsa_rank::ids::{ItemId, file_item_id_from_display};

/// One indexed file or directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryMeta {
    /// Shared with the snapshot's id index so the path is not stored twice.
    pub item_id: ItemId,
    pub display: String,
    pub name: String,
    pub is_dir: bool,
    /// File size in bytes; 0 for directories.
    pub size: u64,
    pub mtime: i64,
    pub indexed_at: i64,
}

impl EntryMeta {
    /// Builds file metadata from a path.
    #[must_use]
    pub fn from_path(path: &Path, metadata: &fs::Metadata, now: i64) -> Self {
        let display = path.to_string_lossy().into_owned();
        let name = path.file_name().map_or_else(
            || display.clone(),
            |name| name.to_string_lossy().into_owned(),
        );
        let mtime = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |duration| duration.as_secs() as i64);

        let is_dir = metadata.is_dir();
        Self {
            item_id: file_item_id_from_display(&display),
            display,
            name,
            is_dir,
            size: if is_dir { 0 } else { metadata.len() },
            mtime,
            indexed_at: now,
        }
    }

    /// Normalized path key, derived from the stable item id.
    #[must_use]
    pub fn path_key(&self) -> &str {
        self.item_id
            .strip_prefix("file:")
            .unwrap_or(self.item_id.as_str())
    }

    /// The display path as a filesystem path (no allocation).
    #[must_use]
    pub fn path(&self) -> &Path {
        Path::new(&self.display)
    }

    /// The file extension (without the dot), when the name has one.
    #[must_use]
    pub fn extension(&self) -> Option<&str> {
        self.path().extension().and_then(std::ffi::OsStr::to_str)
    }

    /// The filter bucket this entry belongs to.
    #[must_use]
    pub fn category(&self) -> FileCategory {
        file_category(self.is_dir, self.extension())
    }

    /// A short human-readable type for the file list.
    #[must_use]
    pub fn kind_label(&self) -> &'static str {
        file_kind_label(self.is_dir, self.extension())
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct EntriesFile {
    pub(crate) magic: [u8; 4],
    pub(crate) format: u32,
    pub(crate) generation: u64,
    pub(crate) entries: Vec<EntryMeta>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct UsageFile {
    pub(crate) magic: [u8; 4],
    pub(crate) format: u32,
    pub(crate) generation: u64,
    pub(crate) usage: Vec<(ItemId, UsageStats)>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct MetaFile {
    pub(crate) magic: [u8; 4],
    pub(crate) format: u32,
    pub(crate) generation: u64,
    pub(crate) meta: HashMap<String, String>,
}

// Borrowed serialize-only views of the file structs above. Bincode encodes
// references transparently, so these produce byte-identical files without
// cloning every entry and usage key first.
#[derive(Serialize)]
pub(crate) struct EntriesRef<'a> {
    pub(crate) magic: [u8; 4],
    pub(crate) format: u32,
    pub(crate) generation: u64,
    pub(crate) entries: &'a [&'a EntryMeta],
}

#[derive(Serialize)]
pub(crate) struct UsageRef<'a> {
    pub(crate) magic: [u8; 4],
    pub(crate) format: u32,
    pub(crate) generation: u64,
    pub(crate) usage: &'a [(&'a ItemId, &'a UsageStats)],
}

#[derive(Serialize)]
pub(crate) struct MetaRef<'a> {
    pub(crate) magic: [u8; 4],
    pub(crate) format: u32,
    pub(crate) generation: u64,
    pub(crate) meta: &'a HashMap<String, String>,
}

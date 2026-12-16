//! Snapshot files: atomic writes, reads, and generation loading.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::path::Path;

use anyhow::Result;
use serde::Serialize;
use serde::de::DeserializeOwned;

use pirsa_config::util;
use pirsa_rank::frecency::UsageStats;
use pirsa_rank::ids::ItemId;

use super::journal::replay;
use super::model::{EntriesFile, MetaFile, UsageFile};
use super::{META_INDEX_COMPLETE, META_SCHEMA_VERSION, SCHEMA_VERSION, Store};

/// Truncates the journal back to a known-good length. Windows denies
/// `SetEndOfFile` on an append-mode handle, so a fresh write handle is used.
pub(crate) fn truncate_journal(path: &Path, len: u64) -> Result<()> {
    let file = OpenOptions::new().write(true).open(path)?;
    file.set_len(len)?;
    Ok(())
}

pub(crate) const MAGIC: [u8; 4] = *b"PRSA";
/// On-disk record format v3: bincode 2 standard config. v2 files
/// (bincode 1) fail the format check on load, entries are rescanned,
/// and usage rows in the old encoding are discarded with a log line.
pub(crate) const FORMAT_VERSION: u32 = 3;
pub(crate) const MAX_READ_BYTES: usize = 1 << 30;
pub(crate) const JOURNAL_COMPACT_BYTES: u64 = 1024 * 1024;

/// Streams a bincode value to a temporary file, syncs it, and renames it
/// over `path`, so a crash never leaves a torn snapshot at `path`.
pub(crate) fn write_bincode_atomic(path: &Path, value: &impl Serialize) -> Result<()> {
    let temporary = path.with_extension("tmp");
    let result = (|| -> Result<()> {
        {
            let mut file = File::create(&temporary)?;
            bincode::serde::encode_into_std_write(value, &mut file, bincode::config::standard())?;
            file.sync_all()?;
        }
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub(crate) fn read_bincode<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    // Check the size before reading: the decode limit below never sees
    // the allocation, so an oversized file must be rejected up front and
    // treated like a missing/corrupt one (forcing a rescan).
    if let Ok(metadata) = fs::metadata(path)
        && metadata.len() > MAX_READ_BYTES as u64
    {
        util::log(format!(
            "ignoring oversized store file {} ({} bytes)",
            path.display(),
            metadata.len()
        ));
        return Ok(None);
    }

    match fs::read(path) {
        Ok(bytes) => match bincode::serde::decode_from_slice(
            &bytes,
            bincode::config::standard().with_limit::<MAX_READ_BYTES>(),
        ) {
            Ok((value, _)) => Ok(Some(value)),
            Err(error) => {
                // A structurally corrupt snapshot must behave like a missing
                // one: force a rescan instead of refusing to open the store.
                util::log(format!(
                    "ignoring unreadable store file {}: {error}",
                    path.display()
                ));
                Ok(None)
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn checksum(bytes: &[u8]) -> u32 {
    let mut hash = 0x811c_9dc5_u32;

    for byte in bytes {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }

    hash
}

pub(crate) fn fresh_store(directory: &Path) -> Result<Store> {
    let journal_path = directory.join("journal-0.bin");
    let journal = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&journal_path)?;

    Ok(Store {
        generation: 0,
        entries: HashMap::new(),
        usage: HashMap::new(),
        meta: HashMap::from([
            (META_SCHEMA_VERSION.to_owned(), SCHEMA_VERSION.to_string()),
            (META_INDEX_COMPLETE.to_owned(), "0".to_owned()),
        ]),
        journal,
        journal_path,
        journal_len: 0,
        snapshot_len: 0,
        #[cfg(test)]
        fault: None,
    })
}

/// Finds the newest valid usage snapshot in `directory`, preferring the
/// highest generation suffix. Used when `meta.bin` is missing/corrupt or
/// describes an old format: the usage file may still be intact even
/// though the meta pointer to it is not.
fn salvage_usage(directory: &Path) -> HashMap<ItemId, UsageStats> {
    let Ok(entries) = fs::read_dir(directory) else {
        return HashMap::new();
    };

    let mut generations: Vec<u64> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let suffix = name.strip_prefix("usage-")?.strip_suffix(".bin")?;
            suffix.parse().ok()
        })
        .collect();
    generations.sort_unstable_by(|a, b| b.cmp(a));

    for generation in generations {
        let path = directory.join(format!("usage-{generation}.bin"));
        if let Ok(Some(usage)) = read_bincode::<UsageFile>(&path)
            && usage.magic == MAGIC
            && usage.format == FORMAT_VERSION
            && usage.generation == generation
        {
            return usage.usage.into_iter().collect();
        }
    }

    HashMap::new()
}

pub(crate) fn load_state(directory: &Path) -> Result<Store> {
    let Some(meta_file) = read_bincode::<MetaFile>(&directory.join("meta.bin"))? else {
        // Missing/corrupt meta: entries are rescanned anyway, but launch
        // history in a surviving usage snapshot must not be discarded
        // just because the pointer file is unreadable.
        let mut store = fresh_store(directory)?;
        store.usage = salvage_usage(directory);
        return Ok(store);
    };

    let generation = meta_file.generation;
    // Every generation file must carry this generation's magic, format
    // version, and generation number to be usable.
    let valid = |magic: &[u8; 4], format: u32, file_gen: u64| {
        magic == &MAGIC && format == FORMAT_VERSION && file_gen == generation
    };

    if !valid(&meta_file.magic, meta_file.format, meta_file.generation) {
        // A changed on-disk record layout makes old entries unreadable. Start
        // a fresh generation so the next scan rebuilds them, but keep any
        // usage rows, which have their own stable encoding. Generation 0 makes
        // `Database::open` persist the new generation before any old files are
        // cleaned up, so a crash here still leaves a consistent store.
        util::log("file index format changed; starting a fresh generation");
        let mut store = fresh_store(directory)?;
        store.usage = salvage_usage(directory);

        return Ok(store);
    }

    let entries_file =
        read_bincode::<EntriesFile>(&directory.join(format!("entries-{generation}.bin")))?;
    let entries_valid = entries_file
        .as_ref()
        .is_some_and(|file| valid(&file.magic, file.format, file.generation));
    if !entries_valid {
        util::log("file index snapshot is missing or unsupported; forcing a rescan");
    }
    let entries = entries_file
        .filter(|file| valid(&file.magic, file.format, file.generation))
        .map_or_else(Vec::new, |file| file.entries);

    let usage_file = read_bincode::<UsageFile>(&directory.join(format!("usage-{generation}.bin")))?;
    if usage_file
        .as_ref()
        .is_some_and(|file| !valid(&file.magic, file.format, file.generation))
    {
        util::log("file index usage snapshot is unsupported; discarding it");
    }
    let usage = usage_file
        .filter(|file| valid(&file.magic, file.format, file.generation))
        .map_or_else(Vec::new, |file| file.usage);

    let journal_path = directory.join(format!("journal-{generation}.bin"));
    let journal = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&journal_path)?;
    let snapshot_len = fs::metadata(directory.join(format!("entries-{generation}.bin")))
        .map_or(0, |metadata| metadata.len());

    let actual = journal.metadata().map_or(0, |metadata| metadata.len());
    let mut meta = meta_file.meta;
    if !entries_valid {
        // Never report a usable index when its snapshot could not be read;
        // the caller keying off `index_complete` will rescan instead.
        meta.insert(META_INDEX_COMPLETE.to_owned(), "0".to_owned());
    }
    let mut store = Store {
        generation,
        entries: entries
            .into_iter()
            .map(|entry| (entry.item_id.clone(), std::sync::Arc::new(entry)))
            .collect(),
        usage: usage.into_iter().collect(),
        meta,
        journal,
        journal_path: journal_path.clone(),
        journal_len: 0,
        snapshot_len,
        #[cfg(test)]
        fault: None,
    };

    let valid = replay(&journal_path, &mut store)?;

    if valid < actual {
        // Ignore a torn tail left by a crash.
        util::log(format!(
            "truncating file index journal after {valid} of {actual} bytes"
        ));
        truncate_journal(&journal_path, valid)?;
    }
    store.journal_len = valid;

    Ok(store)
}

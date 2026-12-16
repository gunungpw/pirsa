//! Append-only journal: framing, replay, and record application.

use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use pirsa_rank::frecency::UsageStats;
use pirsa_rank::ids::ItemId;

use super::Store;
use super::model::EntryMeta;
use super::snapshot::{MAX_READ_BYTES, checksum, truncate_journal};

#[derive(Serialize, Deserialize)]
pub(crate) enum JournalRecord {
    Insert(Vec<std::sync::Arc<EntryMeta>>),
    Remove(Vec<ItemId>),
    Usage(Vec<(ItemId, UsageStats)>),
    RemoveUsage(Vec<ItemId>),
    ClearUsage,
    Meta(String, String),
}

pub(crate) fn append(state: &mut Store, record: &JournalRecord) -> Result<()> {
    let payload = bincode::serde::encode_to_vec(record, bincode::config::standard())?;
    let len = u32::try_from(payload.len())
        .map_err(|_| anyhow::anyhow!("journal record is too large to encode"))?;
    let mut header = [0u8; 8];
    header[..4].copy_from_slice(&len.to_le_bytes());
    header[4..].copy_from_slice(&checksum(&payload).to_le_bytes());

    let start_len = state.journal_len;
    let written = (|| -> Result<()> {
        state.journal.write_all(&header)?;
        state.journal.write_all(&payload)?;
        state.journal.flush()?;
        state.journal.sync_data()?;
        Ok(())
    })();

    #[cfg(test)]
    let written = match written {
        Ok(()) if state.fault == Some(super::Fault::AppendAfterWrite) => {
            state.fault = None;
            Err(anyhow::anyhow!("injected journal append failure"))
        }
        other => other,
    };

    if let Err(error) = written {
        // A failed append must not leave a frame (or a torn tail) behind:
        // otherwise later records land after corrupt bytes and are lost on
        // replay, or a record the caller was told failed gets replayed.
        if let Err(rollback) = truncate_journal(&state.journal_path, start_len) {
            pirsa_config::util::log(format!(
                "could not roll back journal after append failure: {rollback}"
            ));
        }
        return Err(error);
    }

    state.journal_len = start_len + header.len() as u64 + payload.len() as u64;

    Ok(())
}

pub(crate) fn replay(path: &Path, store: &mut Store) -> Result<u64> {
    // An oversized journal is treated as empty (the caller truncates it
    // to the valid length, here zero) instead of allocating it whole.
    if let Ok(metadata) = fs::metadata(path)
        && metadata.len() > MAX_READ_BYTES as u64
    {
        pirsa_config::util::log(format!(
            "ignoring oversized journal {} ({} bytes)",
            path.display(),
            metadata.len()
        ));
        return Ok(0);
    }

    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };

    let mut position = 0;

    while position + 8 <= bytes.len() {
        let Some(len_bytes) = bytes
            .get(position..position + 4)
            .and_then(|slice| slice.try_into().ok())
        else {
            break;
        };
        let Some(crc_bytes) = bytes
            .get(position + 4..position + 8)
            .and_then(|slice| slice.try_into().ok())
        else {
            break;
        };
        let len = u32::from_le_bytes(len_bytes) as usize;
        let crc = u32::from_le_bytes(crc_bytes);
        let start = position + 8;
        let end = start + len;

        if end > bytes.len() {
            break;
        }

        let payload = &bytes[start..end];
        if checksum(payload) != crc {
            break;
        }

        let Ok((record, _)) = bincode::serde::decode_from_slice(
            payload,
            bincode::config::standard().with_limit::<MAX_READ_BYTES>(),
        ) else {
            break;
        };

        apply(store, record);
        position = end;
    }

    Ok(position as u64)
}

fn apply(store: &mut Store, record: JournalRecord) {
    match record {
        JournalRecord::Insert(entries) => {
            for entry in entries {
                store.entries.insert(entry.item_id.clone(), entry);
            }
        }
        JournalRecord::Remove(ids) => {
            for id in ids {
                store.entries.remove(id.as_str());
            }
        }
        JournalRecord::Usage(rows) => {
            for (key, stats) in rows {
                store.usage.insert(key, stats);
            }
        }
        JournalRecord::RemoveUsage(ids) => {
            for id in ids {
                store.usage.remove(&id);
            }
        }
        JournalRecord::ClearUsage => store.usage.clear(),
        JournalRecord::Meta(key, value) => {
            store.meta.insert(key, value);
        }
    }
}

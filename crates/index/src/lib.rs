//! Durable redb file index with an in-memory nucleo search snapshot.
//!
//! One background worker owns redb writes. File search runs against a
//! read-only in-memory snapshot, so the UI never waits for disk or locks.

mod schema;
mod search;
mod service;
mod walker;
mod watcher;

pub use schema::{EntryMeta, app_item_id};
pub use service::{
    IndexConfig, IndexHandle, clear_usage, load_entries, load_usage, open_database, reindex, start,
};

pub use pirsa_core::FileEntry;

//! Durable file index with an in-memory search snapshot.
//!
//! One background worker owns index writes. File search runs against a
//! read-only in-memory snapshot, so the UI never waits for disk or locks.

mod search;
mod service;

pub use service::{
    IndexConfig, IndexHandle, clear_usage, load_entries, load_usage, open_database, reindex, start,
};

pub use pirsa_core::FileEntry;
pub use search::Snapshot;

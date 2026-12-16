//! Durable file index with an in-memory search snapshot.
//!
//! One background worker owns index writes. File search runs against a
//! read-only in-memory snapshot, so the UI never waits for disk or locks.

mod scan;
mod search;
mod service;

pub use scan::{clear_usage, load_entries, load_usage, open_database, reindex};
pub use service::{IndexConfig, IndexHandle, start};

pub use pirsa_store::EntryMeta;
pub use search::Snapshot;

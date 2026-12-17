//! The persistent index status.

/// Build state of the persistent file index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IndexPhase {
    /// Never built (fresh start, or the index worker is not running).
    #[default]
    Idle,
    /// A scan is running (initial build or rebuild).
    Building,
    /// Built and serving searches.
    Ready,
    /// The last build attempt failed; `entries` counts whatever partial
    /// snapshot remains loaded.
    Failed,
}

/// Build state of the persistent file index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndexStatus {
    pub phase: IndexPhase,
    pub entries: u64,
    /// Monotonic progress counter bumped by the index worker while a scan
    /// runs (throttled during the walk, and around the snapshot write).
    /// A heartbeat that stops advancing while the worker stays alive means
    /// a slow-but-healthy build, not a stuck one — the UI stall decision
    /// ages on this counter, not on `entries` alone.
    pub heartbeat: u64,
}

impl IndexStatus {
    #[must_use]
    pub const fn is_building(self) -> bool {
        matches!(self.phase, IndexPhase::Building)
    }

    #[must_use]
    pub const fn is_ready(self) -> bool {
        matches!(self.phase, IndexPhase::Ready)
    }
}

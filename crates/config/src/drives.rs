//! Drive models and the persistent index status.

/// How a drive is classified by Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Remote,
    Other,
}

impl DriveKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fixed => "Fixed",
            Self::Removable => "Removable",
            Self::Remote => "Network",
            Self::Other => "Other",
        }
    }
}

/// A drive the scope can search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveInfo {
    pub letter: char,
    pub kind: DriveKind,
}

/// A drive with the details the settings window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveDetails {
    pub info: DriveInfo,
    pub label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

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

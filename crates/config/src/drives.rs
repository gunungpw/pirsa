//! Drive models shared by the scope and the settings window.

use std::path::PathBuf;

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

impl DriveInfo {
    #[must_use]
    pub fn root(&self) -> PathBuf {
        PathBuf::from(format!("{letter}:\\", letter = self.letter))
    }
}

/// A drive with the details the settings window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveDetails {
    pub info: DriveInfo,
    pub label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

impl DriveDetails {
    /// `"C: · Local Disk · 123 GB free"`, used by the settings checkboxes.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut summary = format!("{}:", self.info.letter);

        if !self.label.is_empty() {
            summary.push_str(" · ");
            summary.push_str(&self.label);
        }

        if self.total_bytes > 0 {
            summary.push_str(&format!(" · {} free", format_bytes(self.free_bytes)));
        }

        summary
    }
}

fn format_bytes(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;

    let bytes = bytes as f64;

    if bytes >= GIB {
        format!("{:.0} GB", bytes / GIB)
    } else {
        format!("{:.0} MB", (bytes / MIB).max(1.0))
    }
}

/// Build state of the persistent file index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndexStatus {
    pub ready: bool,
    pub building: bool,
    pub entries: u64,
}

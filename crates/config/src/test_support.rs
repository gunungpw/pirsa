//! Test-only temporary paths shared by the config modules.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

static CONFIG_TEST_LOCK: Mutex<()> = Mutex::new(());

/// Redirects configuration I/O to a unique temporary file for the lifetime of
/// the guard. Serialises tests that change settings so the process-wide path
/// override cannot be swapped by a concurrent test.
#[derive(Debug)]
#[must_use = "the guard resets the config path when dropped"]
pub struct ConfigTestGuard {
    path: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl ConfigTestGuard {
    pub fn new() -> Self {
        let lock = CONFIG_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = temp_path("pirsa-test-settings");
        let _ = std::fs::remove_file(&path);
        crate::config::set_test_config_path(Some(path.clone()));

        Self { path, _lock: lock }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Default for ConfigTestGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ConfigTestGuard {
    fn drop(&mut self) {
        crate::config::set_test_config_path(None);
        let _ = std::fs::remove_file(&self.path);
    }
}
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A unique, unused file path in the system temp directory.
pub(crate) fn temp_path(prefix: &str) -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{unique}.toml", std::process::id()))
}

/// A unique, empty directory in the system temp directory.
#[cfg(test)]
pub(crate) fn temp_dir() -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("pirsa-config-{}-{unique}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create temp dir");
    path
}

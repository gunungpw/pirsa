//! One TOML configuration file for every user-editable setting.

use std::fmt;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

use fs2::FileExt;
use toml::{Table, Value};

use crate::search_scope::SearchScope;
use crate::settings::Settings;
use crate::util;

const FILE_NAME: &str = "settings.toml";
const VERSION: i64 = 1;

/// A failure to read or write the shared configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    Read(String),
    Parse(String),
    Write(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(message) => write!(formatter, "could not read settings: {message}"),
            Self::Parse(message) => write!(formatter, "could not parse settings: {message}"),
            Self::Write(message) => write!(formatter, "could not save settings: {message}"),
        }
    }
}

impl std::error::Error for ConfigError {}

pub(crate) fn load_settings() -> Settings {
    Settings::from_table(&load_table())
}

pub(crate) fn load_scope() -> SearchScope {
    SearchScope::from_table(&load_table())
}

pub(crate) fn save_settings(settings: &Settings) -> Result<(), ConfigError> {
    update_table(&config_path(), |table| settings.write_table(table))
}

pub(crate) fn save_scope(scope: &SearchScope) -> Result<(), ConfigError> {
    update_table(&config_path(), |table| scope.write_table(table))
}

pub(crate) fn load_settings_from(path: &Path) -> Settings {
    Settings::from_table(&read_table_or_default(path))
}

pub(crate) fn load_scope_from(path: &Path) -> SearchScope {
    SearchScope::from_table(&read_table_or_default(path))
}

pub(crate) fn save_settings_to(path: &Path, settings: &Settings) -> Result<(), ConfigError> {
    update_table(path, |table| settings.write_table(table))
}

pub(crate) fn save_scope_to(path: &Path, scope: &SearchScope) -> Result<(), ConfigError> {
    update_table(path, |table| scope.write_table(table))
}

fn load_table() -> Table {
    read_table_or_default(&config_path())
}

fn read_table_or_default(path: &Path) -> Table {
    match read_table(path) {
        Ok(table) => table,
        Err(error) => {
            util::log(format!("{error}"));
            Table::new()
        }
    }
}

/// Cross-process lock around the shared TOML file.
///
/// The lock is advisory and released when the process exits, so a crash cannot
/// leave a stale lock file behind. The lock file itself is only a rendezvous
/// for `LockFileEx`; the configuration lives in `path`.
#[allow(dead_code)] // the file handle holds the OS lock until drop
struct ConfigLock(std::fs::File);

impl ConfigLock {
    fn acquire(path: &Path) -> Result<Self, ConfigError> {
        let lock_path = path.with_extension("lock");

        if let Some(parent) = lock_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| ConfigError::Write(format!("{}: {error}", parent.display())))?;
        }

        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&lock_path)
            .map_err(|error| ConfigError::Write(format!("{}: {error}", lock_path.display())))?;

        file.lock_exclusive()
            .map_err(|error| ConfigError::Write(format!("{}: {error}", lock_path.display())))?;

        Ok(Self(file))
    }
}

fn update_table(path: &Path, update: impl FnOnce(&mut Table)) -> Result<(), ConfigError> {
    let _lock = ConfigLock::acquire(path)?;

    let mut table = read_table(path)?;
    update(&mut table);
    table.insert("version".to_owned(), Value::Integer(VERSION));
    write_table(path, &table)
}

fn read_table(path: &Path) -> Result<Table, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Table::new()),
        Err(error) => {
            return Err(ConfigError::Read(format!("{}: {error}", path.display())));
        }
    };

    toml::from_str::<Table>(&text)
        .map_err(|error| ConfigError::Parse(format!("{}: {error}", path.display())))
}

fn write_table(path: &Path, table: &Table) -> Result<(), ConfigError> {
    let body = toml::to_string_pretty(table)
        .map_err(|error| ConfigError::Write(format!("{}: {error}", path.display())))?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| ConfigError::Write(format!("{}: {error}", parent.display())))?;
    }

    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    util::write_atomic(&temporary, path, body.as_bytes())
        .map_err(|error| ConfigError::Write(format!("{}: {error}", path.display())))
}

fn config_path() -> PathBuf {
    data_path(FILE_NAME).unwrap_or_else(|| PathBuf::from(FILE_NAME))
}

fn data_path(name: &str) -> Option<PathBuf> {
    util::data_directory().map(|directory| directory.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir() -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("pirsa-config-{}-{unique}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn settings_and_scope_round_trip_in_one_file() {
        let directory = temp_dir();
        let path = directory.join(FILE_NAME);
        let settings = Settings {
            theme: crate::settings::ThemeChoice::Nord,
            ..Settings::default()
        };
        let mut scope = SearchScope::default()
            .with_drives(crate::search_scope::DriveMode::Selected(vec!['C', 'D']));
        scope.include.push(PathBuf::from(r"D:\Work"));
        scope.add_exclude("*.bak");
        scope.depth = 9;
        scope.frecency_boost = 0.75;

        save_settings_to(&path, &settings).unwrap();
        save_scope_to(&path, &scope).unwrap();

        assert_eq!(load_settings_from(&path), settings);
        assert_eq!(load_scope_from(&path), scope);

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[appearance]"));
        assert!(text.contains("[file-search]"));
        assert!(text.contains("theme = \"nord\""));

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn lock_blocks_a_second_writer() {
        let path = temp_dir().join(FILE_NAME);
        let first = ConfigLock::acquire(&path).unwrap();
        let lock_path = path.with_extension("lock");
        let other = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .unwrap();

        assert!(other.try_lock_exclusive().is_err());

        drop(first);
        assert!(other.try_lock_exclusive().is_ok());
    }

    #[test]
    fn malformed_toml_returns_an_error() {
        let directory = temp_dir();
        let path = directory.join(FILE_NAME);
        std::fs::write(&path, "this is not [toml").unwrap();

        assert!(read_table(&path).is_err());
        assert_eq!(load_settings_from(&path), Settings::default());
        assert_eq!(load_scope_from(&path), SearchScope::default());

        let _ = std::fs::remove_dir_all(directory);
    }
}

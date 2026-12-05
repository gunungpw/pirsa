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

/// Remembered window placement, stored in the shared configuration file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WindowMemory {
    pub last: Option<String>,
    pub offsets: Vec<(String, i32, i32)>,
}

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

#[must_use]
pub fn load_window() -> WindowMemory {
    let path = config_path();

    match read_table(&path) {
        Ok(table) if table.contains_key("window") => WindowMemory::from_table(&table),
        Ok(_) => WindowMemory::default(),
        Err(error) => {
            util::log(format!("{error}"));
            WindowMemory::default()
        }
    }
}

pub fn save_window(memory: &WindowMemory) -> Result<(), ConfigError> {
    update_table(&config_path(), |table| memory.write_table(table))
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

impl WindowMemory {
    fn from_table(table: &Table) -> Self {
        let Some(Value::Table(window)) = table.get("window") else {
            return Self::default();
        };

        let last = match window.get("last") {
            Some(Value::String(value)) if !value.is_empty() => Some(value.clone()),
            _ => None,
        };

        let mut offsets = Vec::new();

        if let Some(Value::Table(values)) = window.get("offsets") {
            for (name, value) in values {
                if let Value::Array(pair) = value
                    && let [Value::Integer(x), Value::Integer(y)] = pair.as_slice()
                {
                    offsets.push((name.clone(), *x as i32, *y as i32));
                }
            }
        }

        offsets.sort_by(|left, right| left.0.cmp(&right.0));

        Self { last, offsets }
    }

    fn write_table(&self, table: &mut Table) {
        let mut window = Table::new();

        if let Some(last) = &self.last {
            let _ = window.insert("last".to_owned(), Value::String(last.clone()));
        }

        let mut offsets = Table::new();
        let mut sorted = self.offsets.clone();
        sorted.sort_by(|left, right| left.0.cmp(&right.0));

        for (name, x, y) in sorted {
            let _ = offsets.insert(
                name,
                Value::Array(vec![Value::Integer(x.into()), Value::Integer(y.into())]),
            );
        }

        let _ = window.insert("offsets".to_owned(), Value::Table(offsets));
        let _ = table.insert("window".to_owned(), Value::Table(window));
    }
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
    fn settings_scope_and_window_round_trip_in_one_file() {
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
        let window = WindowMemory {
            last: Some(r"\\.\DISPLAY1".to_owned()),
            offsets: vec![(r"\\.\DISPLAY1".to_owned(), 120, 80)],
        };

        save_settings_to(&path, &settings).unwrap();
        save_scope_to(&path, &scope).unwrap();

        let mut table = read_table(&path).unwrap();
        window.write_table(&mut table);
        write_table(&path, &table).unwrap();

        assert_eq!(load_settings_from(&path), settings);
        assert_eq!(load_scope_from(&path), scope);
        assert_eq!(
            WindowMemory::from_table(&read_table(&path).unwrap()),
            window
        );

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[appearance]"));
        assert!(text.contains("[file-search]"));
        assert!(text.contains("[window]"));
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

    #[test]
    fn damaged_window_values_fall_back() {
        let mut table = Table::new();
        let mut window = Table::new();
        let _ = window.insert("last".to_owned(), Value::Integer(5));
        let mut offsets = Table::new();
        let _ = offsets.insert(
            r"\\.\DISPLAY1".to_owned(),
            Value::Array(vec![Value::Integer(1)]),
        );
        let _ = window.insert("offsets".to_owned(), Value::Table(offsets));
        let _ = table.insert("window".to_owned(), Value::Table(window));

        assert_eq!(WindowMemory::from_table(&table), WindowMemory::default());
    }
}

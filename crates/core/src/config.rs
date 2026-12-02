//! One TOML configuration file for every user-editable setting.

use std::fmt;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::search_scope::SearchScope;
use crate::settings::Settings;
use crate::util;

const FILE_NAME: &str = "settings.toml";
const LEGACY_SETTINGS: &str = "settings.txt";
const LEGACY_SCOPE: &str = "search.txt";
const LEGACY_WINDOW: &str = "window.txt";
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

    if path.is_file() {
        match read_table(&path) {
            Ok(table) if table.contains_key("window") => {
                return WindowMemory::from_table(&table);
            }
            Ok(_) => {}
            Err(error) => util::log(format!("{error}")),
        }
    }

    let legacy = legacy_path(LEGACY_WINDOW);
    let Some(path) = legacy.filter(|path| path.is_file()) else {
        return WindowMemory::default();
    };

    let memory = std::fs::read_to_string(&path)
        .map(|text| WindowMemory::parse_legacy(&text))
        .unwrap_or_default();

    if save_window(&memory).is_ok() {
        remove_legacy(Some(&path));
    }

    memory
}

pub fn save_window(memory: &WindowMemory) -> Result<(), ConfigError> {
    update_table(&config_path(), |table| memory.write_table(table))
}

fn load_table() -> Table {
    let path = config_path();

    if path.is_file() {
        return read_table_or_default(&path);
    }

    match migrate_legacy() {
        Ok(table) => table,
        Err(error) => {
            util::log(format!("{error}"));
            Table::new()
        }
    }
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

fn existing_table(path: &Path) -> Result<Table, ConfigError> {
    if path.is_file() {
        return read_table(path);
    }

    migrate_legacy()
}

fn update_table(path: &Path, update: impl FnOnce(&mut Table)) -> Result<(), ConfigError> {
    let mut table = existing_table(path)?;
    update(&mut table);
    table.insert("version".to_owned(), Value::Integer(VERSION));
    write_table(path, &table)
}

fn migrate_legacy() -> Result<Table, ConfigError> {
    let settings_path = legacy_path(LEGACY_SETTINGS);
    let scope_path = legacy_path(LEGACY_SCOPE);
    let window_path = legacy_path(LEGACY_WINDOW);
    migrate_legacy_from(
        settings_path.as_deref(),
        scope_path.as_deref(),
        window_path.as_deref(),
    )
}

fn migrate_legacy_from(
    settings_path: Option<&Path>,
    scope_path: Option<&Path>,
    window_path: Option<&Path>,
) -> Result<Table, ConfigError> {
    let mut table = Table::new();
    let mut migrated = false;

    if let Some(path) = settings_path.filter(|path| path.is_file()) {
        let text = std::fs::read_to_string(path)
            .map_err(|error| ConfigError::Read(format!("{}: {error}", path.display())))?;

        Settings::parse_legacy(&text).write_table(&mut table);
        migrated = true;
    }

    if let Some(path) = scope_path.filter(|path| path.is_file()) {
        let text = std::fs::read_to_string(path)
            .map_err(|error| ConfigError::Read(format!("{}: {error}", path.display())))?;

        SearchScope::parse_legacy(&text).write_table(&mut table);
        migrated = true;
    }

    if let Some(path) = window_path.filter(|path| path.is_file()) {
        let text = std::fs::read_to_string(path)
            .map_err(|error| ConfigError::Read(format!("{}: {error}", path.display())))?;

        WindowMemory::parse_legacy(&text).write_table(&mut table);
        migrated = true;
    }

    table.insert("version".to_owned(), Value::Integer(VERSION));

    if !migrated {
        return Ok(Table::new());
    }

    let path = config_path();

    if write_table(&path, &table).is_ok() {
        remove_legacy(settings_path);
        remove_legacy(scope_path);
        remove_legacy(window_path);
        util::log("migrated legacy configuration files into settings.toml");
    }

    Ok(table)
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

    let temporary = path.with_extension("tmp");
    util::write_atomic(&temporary, path, body.as_bytes())
        .map_err(|error| ConfigError::Write(format!("{}: {error}", path.display())))
}

fn remove_legacy(path: Option<&Path>) {
    if let Some(path) = path
        && let Err(error) = std::fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        util::log(format!(
            "could not remove legacy {}: {error}",
            path.display()
        ));
    }
}

fn config_path() -> PathBuf {
    legacy_path(FILE_NAME).unwrap_or_else(|| PathBuf::from(FILE_NAME))
}

fn legacy_path(name: &str) -> Option<PathBuf> {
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

    fn parse_legacy(contents: &str) -> Self {
        let mut memory = Self::default();

        for line in contents.lines() {
            let line = line.trim();

            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            let Some((key, value)) = line.split_once('=') else {
                continue;
            };

            let key = key.trim();

            if key == "version" {
                continue;
            }

            if key == "last" {
                let value = value.trim();

                if !value.is_empty() {
                    memory.last = Some(value.to_owned());
                }

                continue;
            }

            let Some((x, y)) = value.trim().split_once(',') else {
                continue;
            };

            let (Ok(x), Ok(y)) = (x.trim().parse::<i32>(), y.trim().parse::<i32>()) else {
                continue;
            };

            memory.offsets.push((key.to_owned(), x, y));
        }

        memory.offsets.sort_by(|left, right| left.0.cmp(&right.0));
        memory
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn damaged_window_lines_are_ignored() {
        let memory = WindowMemory::parse_legacy(
            "garbage\nlast=\n\\\\.\\DISPLAY1=oops\n\\\\.\\DISPLAY2=-4,9\n",
        );

        assert!(memory.last.is_none());
        assert_eq!(memory.offsets, vec![(r"\\.\DISPLAY2".to_owned(), -4, 9)]);
    }

    #[test]
    fn legacy_files_migrate_into_one_table() {
        let directory = temp_dir();
        let settings_path = directory.join(LEGACY_SETTINGS);
        let scope_path = directory.join(LEGACY_SCOPE);
        let window_path = directory.join(LEGACY_WINDOW);
        std::fs::write(
            &settings_path,
            "font=consolas
theme=nord
hotkey=ctrl-space
",
        )
        .unwrap();
        std::fs::write(
            &scope_path,
            "version=1
trigger=>
drives=selected:C,D
depth=9
include-hidden=true
",
        )
        .unwrap();
        std::fs::write(
            &window_path,
            "version=1
last=\\\\.\\DISPLAY1
\\\\.\\DISPLAY1=120,80
",
        )
        .unwrap();

        let table =
            migrate_legacy_from(Some(&settings_path), Some(&scope_path), Some(&window_path))
                .unwrap();
        let settings = Settings::from_table(&table);
        let scope = SearchScope::from_table(&table);
        let window = WindowMemory::from_table(&table);

        assert_eq!(settings.font, crate::settings::FontChoice::Consolas);
        assert_eq!(settings.theme, crate::settings::ThemeChoice::Nord);
        assert_eq!(settings.hotkey, crate::settings::HotkeyChoice::CtrlSpace);
        assert_eq!(scope.trigger, ">");
        assert_eq!(
            scope.drives,
            crate::search_scope::DriveMode::Selected(vec!['C', 'D'])
        );
        assert_eq!(scope.depth, 9);
        assert!(scope.include_hidden);
        assert_eq!(window.last.as_deref(), Some(r"\\.\DISPLAY1"));
        assert_eq!(window.offsets, vec![(r"\\.\DISPLAY1".to_owned(), 120, 80)]);

        let _ = std::fs::remove_dir_all(directory);
    }
}

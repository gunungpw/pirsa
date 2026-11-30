//! One TOML configuration file for every user-editable setting.

use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::search_scope::SearchScope;
use crate::settings::Settings;
use crate::util;

const FILE_NAME: &str = "settings.toml";
const LEGACY_SETTINGS: &str = "settings.txt";
const LEGACY_SCOPE: &str = "search.txt";
const VERSION: i64 = 1;

pub(crate) fn load_settings() -> Settings {
    Settings::from_table(&load_table())
}

pub(crate) fn load_scope() -> SearchScope {
    SearchScope::from_table(&load_table())
}

pub(crate) fn save_settings(settings: &Settings) {
    let path = config_path();
    let mut table = load_table();
    settings.write_table(&mut table);
    table.insert("version".to_owned(), Value::Integer(VERSION));
    let _ = write_table(&path, &table);
}

pub(crate) fn save_scope(scope: &SearchScope) {
    let path = config_path();
    let mut table = load_table();
    scope.write_table(&mut table);
    table.insert("version".to_owned(), Value::Integer(VERSION));
    let _ = write_table(&path, &table);
}

pub(crate) fn load_settings_from(path: &Path) -> Settings {
    Settings::from_table(&read_table(path))
}

pub(crate) fn load_scope_from(path: &Path) -> SearchScope {
    SearchScope::from_table(&read_table(path))
}

pub(crate) fn save_settings_to(path: &Path, settings: &Settings) {
    let mut table = read_table(path);
    settings.write_table(&mut table);
    table.insert("version".to_owned(), Value::Integer(VERSION));
    let _ = write_table(path, &table);
}

pub(crate) fn save_scope_to(path: &Path, scope: &SearchScope) {
    let mut table = read_table(path);
    scope.write_table(&mut table);
    table.insert("version".to_owned(), Value::Integer(VERSION));
    let _ = write_table(path, &table);
}

fn load_table() -> Table {
    let path = config_path();

    if path.is_file() {
        return read_table(&path);
    }

    let legacy_settings = legacy_path(LEGACY_SETTINGS);
    let legacy_scope = legacy_path(LEGACY_SCOPE);
    let table = migrate_legacy_from(legacy_settings.as_deref(), legacy_scope.as_deref());

    if table.is_empty() {
        return table;
    }

    if write_table(&path, &table).is_ok() {
        remove_legacy(legacy_settings.as_deref());
        remove_legacy(legacy_scope.as_deref());
        util::log("migrated settings.txt and search.txt into settings.toml");
    }

    table
}

fn migrate_legacy_from(settings_path: Option<&Path>, scope_path: Option<&Path>) -> Table {
    let has_settings = settings_path.is_some_and(Path::is_file);
    let has_scope = scope_path.is_some_and(Path::is_file);

    if !has_settings && !has_scope {
        return Table::new();
    }

    let settings = settings_path
        .filter(|path| path.is_file())
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map_or_else(Settings::default, |text| Settings::parse_legacy(&text));
    let scope = scope_path
        .filter(|path| path.is_file())
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map_or_else(SearchScope::default, |text| {
            SearchScope::parse_legacy(&text)
        });

    let mut table = Table::new();
    table.insert("version".to_owned(), Value::Integer(VERSION));
    settings.write_table(&mut table);
    scope.write_table(&mut table);
    table
}

fn read_table(path: &Path) -> Table {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Table::new(),
        Err(error) => {
            util::log(format!("could not read {}: {error}", path.display()));
            return Table::new();
        }
    };

    match toml::from_str::<Table>(&text) {
        Ok(table) => table,
        Err(error) => {
            util::log(format!("could not parse {}: {error}", path.display()));
            Table::new()
        }
    }
}

fn write_table(path: &Path, table: &Table) -> std::io::Result<()> {
    let body = match toml::to_string_pretty(table) {
        Ok(body) => body,
        Err(error) => {
            util::log(format!("could not serialize {}: {error}", path.display()));
            return Err(std::io::Error::other("could not serialize settings"));
        }
    };

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let temporary = path.with_extension("tmp");
    util::write_atomic(&temporary, path, body.as_bytes()).inspect_err(|error| {
        util::log(format!("could not save {}: {error}", path.display()));
    })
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
        scope.include.push(PathBuf::from("D:\\Work"));
        scope.add_exclude("*.bak");
        scope.depth = 9;
        scope.frecency_boost = 0.75;

        save_settings_to(&path, &settings);
        save_scope_to(&path, &scope);

        assert_eq!(load_settings_from(&path), settings);
        assert_eq!(load_scope_from(&path), scope);

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[appearance]"));
        assert!(text.contains("[file-search]"));
        assert!(text.contains("theme = \"nord\""));

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn malformed_toml_falls_back_to_defaults() {
        let directory = temp_dir();
        let path = directory.join(FILE_NAME);
        std::fs::write(&path, "this is not [toml").unwrap();

        assert_eq!(load_settings_from(&path), Settings::default());
        assert_eq!(load_scope_from(&path), SearchScope::default());

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn legacy_files_migrate_into_one_table() {
        let directory = temp_dir();
        let settings_path = directory.join(LEGACY_SETTINGS);
        let scope_path = directory.join(LEGACY_SCOPE);
        std::fs::write(
            &settings_path,
            "font=consolas\ntheme=nord\nhotkey=ctrl-space\n",
        )
        .unwrap();
        std::fs::write(
            &scope_path,
            "version=1\ntrigger=>\ndrives=selected:C,D\ndepth=9\ninclude-hidden=true\n",
        )
        .unwrap();

        let table = migrate_legacy_from(Some(&settings_path), Some(&scope_path));
        let settings = Settings::from_table(&table);
        let scope = SearchScope::from_table(&table);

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

        let _ = std::fs::remove_dir_all(directory);
    }
}

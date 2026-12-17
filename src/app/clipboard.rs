//! Clipboard mode: history capture, filtering, copying, and persistence.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

/// File name of the persisted clipboard history, beside the file index.
const CLIPBOARD_HISTORY_FILE: &str = "clipboard-history.toml";

/// Distinguishes concurrent save temp files (async persistence can have
/// more than one write in flight).
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

impl Launcher {
    /// Merges history loaded at boot behind anything captured meanwhile
    /// (those entries are newer), de-duplicated by text. Entries deleted
    /// before the load landed stay deleted.
    pub(super) fn apply_loaded_clipboard(&mut self, loaded: Vec<ClipboardEntry>) {
        let deleted = std::mem::take(&mut self.clipboard.deleted_before_load);
        self.clipboard.loaded = true;

        if self.clipboard.discard_loaded {
            self.clipboard.discard_loaded = false;
            if self.mode == Mode::Clipboard {
                self.refilter_clipboard();
            }
            return;
        }

        let mut merged = std::mem::take(&mut self.clipboard.entries);

        for entry in loaded {
            if deleted.contains(&entry.text) {
                continue;
            }
            if !merged.iter().any(|existing| existing.text == entry.text) {
                merged.push(entry);
            }
        }

        merged.truncate(CLIPBOARD_LIMIT);
        self.clipboard.entries = merged;

        if self.mode == Mode::Clipboard {
            self.refilter_clipboard();
        }
    }

    /// Builds the clipboard-write effect for text Pirsa itself copies,
    /// remembering it so the resulting capture is not recorded back
    /// into history. The sequence half is filled in by the shell right
    /// after the write (see `record_clipboard_own_write`); clearing any
    /// stale sequence first keeps the text/sequence pair from mismatching
    /// when copies happen in quick succession.
    pub(super) fn clipboard_copy_effect(&mut self, text: String) -> Effect {
        self.clipboard.own_write = Some(text.clone());
        self.clipboard.own_write_sequence = None;
        Effect::Clipboard(text)
    }

    pub(super) fn finish_clipboard_persist(
        &mut self,
        generation: u64,
        result: Result<(), String>,
    ) -> Task {
        if let Err(error) = &result {
            util::log(format!("could not save clipboard history: {error}"));
            self.settings_ui.notice = Some(format!("Could not save clipboard history: {error}"));
        }
        let next = match self.clipboard_persist.complete(generation) {
            Some(next) => self.start_clipboard_write(next),
            None => Task::none(),
        };
        Task::batch([next, self.finish_quit()])
    }

    pub(super) fn enter_clipboard(&mut self) -> Task {
        let persist = self.remember_calc();
        self.switch_mode(Mode::Clipboard);
        self.refilter_clipboard();
        persist
    }

    pub(super) fn leave_clipboard(&mut self) -> Task {
        self.switch_mode(Mode::Search);
        self.recompute();
        Task::from(Effect::FocusInput)
    }

    pub(super) fn toggle_clipboard(&mut self) -> Task {
        if self.mode == Mode::Clipboard {
            self.leave_clipboard()
        } else {
            let enter = self.enter_clipboard();
            Task::batch([enter, Task::from(Effect::FocusInput)])
        }
    }

    /// Global clipboard chord: show the launcher in Clipboard mode. Unlike
    /// the in-app chord it never toggles back out (like Calculator).
    pub(super) fn open_clipboard(&mut self) -> Task {
        let show = if self.visible {
            Task::none()
        } else {
            self.show()
        };
        let enter = self.enter_clipboard();
        Task::batch([show, enter, Task::from(Effect::FocusInput)])
    }

    /// Rebuilds the visible clipboard rows from the current query.
    pub(super) fn refilter_clipboard(&mut self) {
        self.rows.clear();
        let needle = self.query.trim().to_lowercase();

        for (index, entry) in self.clipboard.entries.iter().enumerate() {
            if needle.is_empty() || entry.contains_lowercase(&needle) {
                self.rows.push(ResultRow::Clipboard(index));
            }
        }

        self.clamp_selected();
    }

    /// Records text placed on the system clipboard by another application.
    /// Re-copying an existing text moves it to the front; Pirsa's own
    /// writes and oversized or blank texts are ignored.
    pub(super) fn record_clipboard(&mut self, text: String, sequence: u32) -> Task {
        let own_write = self.clipboard.own_write.as_ref() == Some(&text)
            && self.clipboard.own_write_sequence == Some(sequence);

        if own_write {
            self.clipboard.own_write = None;
            self.clipboard.own_write_sequence = None;
            return Task::none();
        }

        if text.trim().is_empty() || text.len() > CLIPBOARD_MAX_TEXT_BYTES {
            return Task::none();
        }

        let now = util::now_secs();
        if let Some(position) = self
            .clipboard
            .entries
            .iter()
            .position(|entry| entry.text == text)
        {
            let mut entry = self.clipboard.entries.remove(position);
            entry.copied_at = now;
            self.clipboard.entries.insert(0, entry);
        } else {
            self.clipboard
                .entries
                .insert(0, ClipboardEntry::new(text, now));
        }

        self.clipboard.entries.truncate(CLIPBOARD_LIMIT);
        let persist = self.persist_clipboard();

        if self.mode == Mode::Clipboard {
            self.refilter_clipboard();
        }
        persist
    }

    /// Copies the history entry at `index` back to the system clipboard.
    pub(super) fn copy_clipboard_entry(&mut self, index: usize) -> Task {
        let Some(entry) = self.clipboard.entries.get(index) else {
            return Task::none();
        };

        let text = entry.text.clone();
        let effect = self.clipboard_copy_effect(text);
        util::log("copied clipboard history entry");

        Task::batch([Task::from(effect), self.hide()])
    }

    /// Clears all clipboard history and persists the empty list. A clear
    /// before the boot load lands discards the loaded file entries (see
    /// `discard_loaded`) instead of resurrecting them; entries captured
    /// after the clear are kept.
    pub(super) fn clear_clipboard_history(&mut self) -> Task {
        self.clipboard.entries.clear();
        self.clipboard.deleted_before_load.clear();
        if !self.clipboard.loaded {
            self.clipboard.discard_loaded = true;
        }
        let persist = self.persist_clipboard();

        if self.mode == Mode::Clipboard {
            self.refilter_clipboard();
        }
        persist
    }

    /// Deletes the selected clipboard entry, if any.
    pub(super) fn delete_selected_clipboard(&mut self) -> Task {
        let Some(ResultRow::Clipboard(index)) = self.rows.get(self.selected).copied() else {
            return Task::none();
        };

        let mut persist = Task::none();
        if index < self.clipboard.entries.len() {
            let removed = self.clipboard.entries.remove(index);
            if !self.clipboard.loaded {
                self.clipboard.deleted_before_load.push(removed.text);
            }
            persist = self.persist_clipboard();
            self.refilter_clipboard();
        }

        persist
    }

    /// Persists the history off the UI thread through the serialized
    /// [`PersistState`] writer: capture bursts coalesce into at most one
    /// follow-up write instead of a synchronous multi-hundred-KiB TOML
    /// serialize on every clipboard poll hit.
    pub(super) fn persist_clipboard(&mut self) -> Task {
        if self
            .clipboard_path
            .clone()
            .or_else(default_clipboard_path)
            .is_none()
        {
            util::log("could not save clipboard history: no data directory");
            self.settings_ui.notice =
                Some("Could not save clipboard history: no data directory".to_owned());
            return Task::none();
        }

        match self.clipboard_persist.request() {
            Some(generation) => self.start_clipboard_write(generation),
            None => Task::none(),
        }
    }

    pub(super) fn start_clipboard_write(&mut self, generation: u64) -> Task {
        let Some(path) = self.clipboard_path.clone().or_else(default_clipboard_path) else {
            // The data directory vanished between request and follow-up:
            // clear the in-flight marker so later saves can still start.
            self.clipboard_persist.in_flight = None;
            return Task::none();
        };
        let entries = self.clipboard.entries.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    save_clipboard_to(&path, &entries).map_err(|error| error.to_string())
                })
                .await
                .unwrap_or_else(|_| Err("clipboard save task failed".to_owned()))
            },
            move |result| Message::ClipboardPersistComplete { generation, result },
        )
    }
}

/// Loads the persisted history at startup. `override_path` is the explicit
/// path injected for test/preview launchers (a unique temp file that does
/// not exist yet, so they start empty and never read the real clipboard
/// history); production passes `None` for the default per-user location.
pub(super) fn load_clipboard_history(override_path: Option<&Path>) -> Vec<ClipboardEntry> {
    let path = override_path.map_or_else(default_clipboard_path, |path| Some(path.to_path_buf()));
    path.map_or_else(Vec::new, |path| load_clipboard_from(&path))
}

fn default_clipboard_path() -> Option<PathBuf> {
    util::data_directory().map(|directory| directory.join(CLIPBOARD_HISTORY_FILE))
}

pub(super) fn load_clipboard_from(path: &Path) -> Vec<ClipboardEntry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        util::log("ignoring unreadable clipboard history");
        return Vec::new();
    };

    let mut entries = Vec::new();
    if let Some(toml::Value::Array(items)) = table.get("entries") {
        for item in items {
            let toml::Value::Table(item) = item else {
                continue;
            };
            let Some(toml::Value::String(text)) = item.get("text") else {
                continue;
            };
            if text.trim().is_empty() || text.len() > CLIPBOARD_MAX_TEXT_BYTES {
                continue;
            }
            let copied_at = match item.get("copied_at") {
                Some(toml::Value::Integer(value)) => *value,
                _ => 0,
            };
            entries.push(ClipboardEntry::new(text.clone(), copied_at));
        }
    }

    entries.truncate(CLIPBOARD_LIMIT);
    entries
}

pub(super) fn save_clipboard_to(path: &Path, entries: &[ClipboardEntry]) -> std::io::Result<()> {
    let mut table = toml::Table::new();
    let _ = table.insert("version".to_owned(), toml::Value::Integer(1));

    let items: Vec<toml::Value> = entries
        .iter()
        .take(CLIPBOARD_LIMIT)
        .map(|entry| {
            let mut item = toml::Table::new();
            let _ = item.insert("text".to_owned(), toml::Value::String(entry.text.clone()));
            let _ = item.insert(
                "copied_at".to_owned(),
                toml::Value::Integer(entry.copied_at),
            );
            toml::Value::Table(item)
        })
        .collect();
    let _ = table.insert("entries".to_owned(), toml::Value::Array(items));

    let body = toml::to_string_pretty(&table)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let temporary = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    util::write_atomic(&temporary, path, body.as_bytes())
}
#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "pirsa-clipboard-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ))
    }

    #[test]
    fn history_round_trips_through_disk() {
        let entries = vec![
            ClipboardEntry::new("first \"quoted\" text\nsecond line".to_owned(), 42),
            ClipboardEntry::new("older".to_owned(), 7),
        ];
        let path = temp_path();

        save_clipboard_to(&path, &entries).unwrap();
        assert_eq!(load_clipboard_from(&path), entries);

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn corrupt_or_missing_history_loads_empty() {
        let path = temp_path();
        assert!(load_clipboard_from(&path).is_empty());

        std::fs::write(&path, "not = [valid").unwrap();
        assert!(load_clipboard_from(&path).is_empty());

        let _ = std::fs::remove_file(path);
    }
}

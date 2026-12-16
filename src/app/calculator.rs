//! Calculator mode: Fend evaluation, history, and mode switching.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

/// File name of the persisted calculator history, beside the clipboard
/// history and file index.
const CALCULATOR_HISTORY_FILE: &str = "calculator-history.toml";
/// Reject oversized entries from a hand-edited or corrupt history file.
const CALC_EXPRESSION_MAX_BYTES: usize = 1024;
const CALC_RESULT_MAX_BYTES: usize = 64 * 1024;

/// Distinguishes concurrent save temp files, like the clipboard writer.
static CALC_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

impl Launcher {
    /// Merges history loaded at boot behind anything completed meanwhile
    /// (those entries are newer), deduplicated by expression and result.
    /// Entries from the file stay dropped when history was cleared before
    /// the load landed; any pending change is then written out.
    pub(super) fn apply_loaded_calculator_history(&mut self, loaded: Vec<CalcResult>) -> Task {
        let discard_loaded = std::mem::take(&mut self.calculator.discard_loaded);
        self.calculator.loaded = true;

        if !discard_loaded {
            let mut merged = std::mem::take(&mut self.calculator.history);
            merged.truncate(CALC_HISTORY_LIMIT);

            for entry in loaded {
                if merged.len() >= CALC_HISTORY_LIMIT {
                    break;
                }
                if !merged.iter().any(|existing| {
                    existing.expression == entry.expression && existing.primary == entry.primary
                }) {
                    merged.push(entry);
                }
            }

            merged.truncate(CALC_HISTORY_LIMIT);
            self.calculator.history = merged;
        }

        if std::mem::take(&mut self.calculator.pending_save) {
            self.persist_calculator_history()
        } else {
            Task::none()
        }
    }

    pub(super) fn finish_calculator_persist(
        &mut self,
        generation: u64,
        result: Result<(), String>,
    ) -> Task {
        if let Err(error) = &result {
            util::log(format!("could not save calculator history: {error}"));
            self.settings_ui.notice = Some(format!("Could not save calculator history: {error}"));
        }
        let next = match self.calculator_persist.complete(generation) {
            Some(next) => self.start_calculator_write(next),
            None => Task::none(),
        };
        Task::batch([next, self.finish_quit()])
    }

    /// Creates the Fend engine on first use, so leaving calculator mode
    /// untouched keeps launcher startup cheap.
    pub(super) fn ensure_calculator(&mut self) {
        if self.calculator.engine.is_none() {
            self.calculator.engine = Some(Calculator::new());
        }
    }

    pub(super) fn evaluate_calculator(&mut self) -> Task {
        self.calculator.result = None;
        self.calculator.error = None;
        self.calculator.history_selected = None;
        self.selected = 0;

        if self.query.trim().is_empty() {
            return Task::none();
        }

        self.ensure_calculator();

        if let Some(calculator) = self.calculator.engine.as_mut() {
            match calculator.evaluate(&self.query) {
                CalcOutcome::Empty => {}
                CalcOutcome::Result(result) => self.calculator.result = Some(result),
                CalcOutcome::Error(error) => self.calculator.error = Some(error),
            }
        }

        Task::none()
    }

    pub(super) fn copy_calc(&mut self) -> Task {
        if let Some(index) = self.calculator.history_selected {
            return self.copy_calc_history(index);
        }

        let Some(calc) = &self.calculator.result else {
            return Task::none();
        };

        let text = calc.primary.clone();
        let effect = self.clipboard_copy_effect(text);
        let persist = self.remember_calc();
        util::log("copied calculation result");

        Task::batch([Task::from(effect), persist, self.hide()])
    }

    /// Moves the history selection by delta: Down walks from the live
    /// result (position -1, history_selected is None) to the newest
    /// entry and on to older ones; Up walks back toward the live
    /// result. Clamped at both ends, like the result lists.
    pub(super) fn navigate_calc_history(&mut self, delta: i32) {
        let count = self.calculator.history.len();

        if count == 0 {
            self.calculator.history_selected = None;
            return;
        }

        let position = self
            .calculator
            .history_selected
            .map_or(-1, |index| index as i32);
        let position = position.saturating_add(delta).clamp(-1, count as i32 - 1);

        self.calculator.history_selected = (position >= 0).then_some(position as usize);
    }

    /// Copies a result selected from the calculator history.
    pub(super) fn copy_calc_history(&mut self, index: usize) -> Task {
        let Some(calc) = self.calculator.history.get(index) else {
            return Task::none();
        };

        let text = calc.primary.clone();
        let effect = self.clipboard_copy_effect(text);
        util::log("copied calculation from history");

        Task::batch([Task::from(effect), self.hide()])
    }

    /// Moves the live result into the history list. Called when a calculation
    /// is copied or when calculator mode closes, so typing partial expressions
    /// never fills the list with noise. Persists the updated list off the UI
    /// thread once the boot-time load has landed; before then the save is
    /// deferred so it cannot overwrite the file with a partial history.
    pub(super) fn remember_calc(&mut self) -> Task {
        let Some(calc) = self.calculator.result.clone() else {
            return Task::none();
        };

        if self
            .calculator
            .history
            .first()
            .is_some_and(|last| last.expression == calc.expression && last.primary == calc.primary)
        {
            return Task::none();
        }

        self.calculator.history.insert(0, calc);
        self.calculator.history.truncate(CALC_HISTORY_LIMIT);

        if self.calculator.loaded {
            self.persist_calculator_history()
        } else {
            self.calculator.pending_save = true;
            Task::none()
        }
    }

    /// Clears the in-memory history and persists the empty list; a clear
    /// before the boot load lands suppresses merging the old file entries.
    pub(super) fn clear_calculator_history(&mut self) -> Task {
        self.calculator.history.clear();
        self.calculator.history_selected = None;

        if self.calculator.loaded {
            self.persist_calculator_history()
        } else {
            self.calculator.discard_loaded = true;
            self.calculator.pending_save = true;
            Task::none()
        }
    }

    /// Persists the history off the UI thread through the serialized
    /// [`PersistState`] writer, matching the clipboard history path.
    pub(super) fn persist_calculator_history(&mut self) -> Task {
        if self
            .calculator_path
            .clone()
            .or_else(default_calculator_path)
            .is_none()
        {
            util::log("could not save calculator history: no data directory");
            self.settings_ui.notice =
                Some("Could not save calculator history: no data directory".to_owned());
            return Task::none();
        }

        match self.calculator_persist.request() {
            Some(generation) => self.start_calculator_write(generation),
            None => Task::none(),
        }
    }

    pub(super) fn start_calculator_write(&mut self, generation: u64) -> Task {
        let Some(path) = self
            .calculator_path
            .clone()
            .or_else(default_calculator_path)
        else {
            // The data directory vanished between request and follow-up:
            // clear the in-flight marker so later saves can still start.
            self.calculator_persist.in_flight = None;
            return Task::none();
        };
        let entries = self.calculator.history.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    save_calculator_to(&path, &entries).map_err(|error| error.to_string())
                })
                .await
                .unwrap_or_else(|_| Err("calculator history save task failed".to_owned()))
            },
            move |result| Message::CalculatorPersistComplete { generation, result },
        )
    }

    pub(super) fn enter_calculator(&mut self) {
        self.switch_mode(Mode::Calculator);
        self.ensure_calculator();
    }

    pub(super) fn leave_calculator(&mut self) -> Task {
        let persist = self.remember_calc();
        self.switch_mode(Mode::Search);
        self.recompute();
        persist
    }

    pub(super) fn toggle_calculator(&mut self) -> Task {
        let switch = if self.mode == Mode::Calculator {
            self.leave_calculator()
        } else {
            self.enter_calculator();
            Task::none()
        };

        Task::batch([switch, Task::from(Effect::FocusInput)])
    }

    /// Handles the global calculator chord: reveal the launcher when hidden,
    /// then enter calculator mode instead of toggling out of it.
    pub(super) fn open_calculator(&mut self) -> Task {
        let show = if self.visible {
            Task::none()
        } else {
            self.show()
        };

        self.enter_calculator();

        Task::batch([show, Task::from(Effect::FocusInput)])
    }
}

/// Loads the persisted history at startup. `override_path` is the explicit
/// path injected for test/preview launchers; production passes `None` for the
/// default per-user location.
pub(super) fn load_calculator_history(override_path: Option<&Path>) -> Vec<CalcResult> {
    let path = override_path.map_or_else(default_calculator_path, |path| Some(path.to_path_buf()));
    path.map_or_else(Vec::new, |path| load_calculator_from(&path))
}

fn default_calculator_path() -> Option<PathBuf> {
    util::data_directory().map(|directory| directory.join(CALCULATOR_HISTORY_FILE))
}

pub(super) fn load_calculator_from(path: &Path) -> Vec<CalcResult> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        util::log("ignoring unreadable calculator history");
        return Vec::new();
    };

    let mut entries = Vec::new();
    if let Some(toml::Value::Array(items)) = table.get("entries") {
        for item in items {
            let toml::Value::Table(item) = item else {
                continue;
            };
            let (Some(toml::Value::String(expression)), Some(toml::Value::String(result))) =
                (item.get("expression"), item.get("result"))
            else {
                continue;
            };
            if expression.trim().is_empty()
                || result.trim().is_empty()
                || expression.len() > CALC_EXPRESSION_MAX_BYTES
                || result.len() > CALC_RESULT_MAX_BYTES
            {
                continue;
            }
            entries.push(CalcResult {
                expression: expression.clone(),
                primary: result.clone(),
            });
        }
    }

    entries.truncate(CALC_HISTORY_LIMIT);
    entries
}

pub(super) fn save_calculator_to(path: &Path, entries: &[CalcResult]) -> std::io::Result<()> {
    let mut table = toml::Table::new();
    let _ = table.insert("version".to_owned(), toml::Value::Integer(1));

    let items: Vec<toml::Value> = entries
        .iter()
        .take(CALC_HISTORY_LIMIT)
        .map(|entry| {
            let mut item = toml::Table::new();
            let _ = item.insert(
                "expression".to_owned(),
                toml::Value::String(entry.expression.clone()),
            );
            let _ = item.insert(
                "result".to_owned(),
                toml::Value::String(entry.primary.clone()),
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
        CALC_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    util::write_atomic(&temporary, path, body.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "pirsa-calculator-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ))
    }

    #[test]
    fn history_round_trips_through_disk() {
        let entries = vec![
            CalcResult {
                expression: "1 inch to cm".to_owned(),
                primary: "2.54 cm".to_owned(),
            },
            CalcResult {
                expression: "x = \"quoted\"\n+ 1".to_owned(),
                primary: "4".to_owned(),
            },
        ];
        let path = temp_path();

        save_calculator_to(&path, &entries).unwrap();
        assert_eq!(load_calculator_from(&path), entries);

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn corrupt_or_missing_history_loads_empty() {
        let path = temp_path();
        assert!(load_calculator_from(&path).is_empty());

        std::fs::write(&path, "not = [valid").unwrap();
        assert!(load_calculator_from(&path).is_empty());

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn loaded_history_is_bounded_and_skips_invalid_entries() {
        let path = temp_path();
        let body = toml::to_string_pretty(&toml::Value::Table({
            let mut table = toml::Table::new();
            let _ = table.insert("version".to_owned(), toml::Value::Integer(1));
            let _ = table.insert(
                "entries".to_owned(),
                toml::Value::Array(vec![
                    toml::Value::String("not a table".to_owned()),
                    toml::Value::Table({
                        let mut item = toml::Table::new();
                        let _ = item.insert(
                            "expression".to_owned(),
                            toml::Value::String("  ".to_owned()),
                        );
                        let _ =
                            item.insert("result".to_owned(), toml::Value::String("1".to_owned()));
                        item
                    }),
                    toml::Value::Table({
                        let mut item = toml::Table::new();
                        let _ = item.insert(
                            "expression".to_owned(),
                            toml::Value::String("x".repeat(CALC_EXPRESSION_MAX_BYTES + 1)),
                        );
                        let _ =
                            item.insert("result".to_owned(), toml::Value::String("1".to_owned()));
                        item
                    }),
                ]),
            );
            table
        }))
        .unwrap();
        std::fs::write(&path, body).unwrap();

        assert!(load_calculator_from(&path).is_empty());
        let _ = std::fs::remove_file(&path);

        let entries: Vec<CalcResult> = (0..CALC_HISTORY_LIMIT + 10)
            .map(|index| CalcResult {
                expression: format!("{index} + 1"),
                primary: (index + 1).to_string(),
            })
            .collect();
        save_calculator_to(&path, &entries).unwrap();
        let loaded = load_calculator_from(&path);
        assert_eq!(loaded.len(), CALC_HISTORY_LIMIT);
        assert_eq!(loaded[0], entries[0]);

        let _ = std::fs::remove_file(path);
    }
}

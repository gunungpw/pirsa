//! Calculator mode: Numbat evaluation, history, and mode switching.

use super::*;

impl Launcher {
    /// Creates the Numbat engine on first use. The prelude takes about 100 ms
    /// in release, so leaving calculator mode untouched keeps launcher startup
    /// cheap.
    pub(super) fn ensure_calculator(&mut self) -> bool {
        if self.calculator.is_some() {
            return true;
        }

        if let Some(error) = &self.calculator_failed {
            self.calc_error = Some(error.clone());
            return false;
        }

        match Calculator::new() {
            Ok(calculator) => {
                self.calculator = Some(calculator);
                true
            }
            Err(error) => {
                util::log(format!("could not start the calculator: {error}"));
                self.calculator_failed = Some(error);
                self.calc_error = self.calculator_failed.clone();
                false
            }
        }
    }

    pub(super) fn evaluate_calculator(&mut self) -> Task<Message> {
        self.calc = None;
        self.calc_error = self.calculator_failed.clone();
        self.selected = 0;

        if self.query.trim().is_empty() {
            return Task::none();
        }

        if !self.ensure_calculator() {
            return Task::none();
        }

        if let Some(calculator) = self.calculator.as_mut() {
            match calculator.evaluate(&self.query) {
                CalcOutcome::Empty => {}
                CalcOutcome::Result(result) => self.calc = Some(result),
                CalcOutcome::Error(error) => self.calc_error = Some(error),
            }
        }

        Task::none()
    }

    pub(super) fn copy_calc(&mut self) -> Task<Message> {
        let Some(calc) = &self.calc else {
            return Task::none();
        };

        let text = calc.copy_text.clone();
        self.remember_calc();
        util::log("copied calculation result");

        Task::batch([Task::from(Effect::Clipboard(text)), self.hide()])
    }

    /// Copies a result selected from the calculator history.
    pub(super) fn copy_calc_history(&mut self, index: usize) -> Task<Message> {
        let Some(calc) = self.calculator_history.get(index) else {
            return Task::none();
        };

        let text = calc.copy_text.clone();
        util::log("copied calculation from history");

        Task::batch([Task::from(Effect::Clipboard(text)), self.hide()])
    }

    /// Moves the live result into the history list. Called when a calculation
    /// is copied or when calculator mode closes, so typing partial expressions
    /// never fills the list with noise.
    pub(super) fn remember_calc(&mut self) {
        let Some(calc) = self.calc.as_ref() else {
            return;
        };

        if self
            .calculator_history
            .first()
            .is_some_and(|last| last.expression == calc.expression && last.primary == calc.primary)
        {
            return;
        }

        self.calculator_history.insert(0, calc.clone());
        self.calculator_history.truncate(CALC_HISTORY_LIMIT);
    }

    pub(super) fn enter_calculator(&mut self) {
        self.mode = Mode::Calculator;
        self.query.clear();
        self.calc = None;
        self.calc_error = None;
        self.cancel_file_search();
        self.rows.clear();
        self.selected = 0;
        let _ = self.ensure_calculator();
    }

    pub(super) fn leave_calculator(&mut self) {
        self.remember_calc();
        self.mode = Mode::Search;
        self.query.clear();
        self.calc = None;
        self.calc_error = None;
        self.cancel_file_search();
        self.recompute();
        self.selected = 0;
    }

    pub(super) fn toggle_calculator(&mut self) -> Task<Message> {
        if self.mode == Mode::Calculator {
            self.leave_calculator();
        } else {
            self.enter_calculator();
        }

        Task::from(Effect::FocusInput)
    }

    /// Handles the global calculator chord: reveal the launcher when hidden,
    /// then enter calculator mode instead of toggling out of it.
    pub(super) fn open_calculator(&mut self) -> Task<Message> {
        let show = if self.visible {
            Task::none()
        } else {
            self.show()
        };

        self.enter_calculator();

        Task::batch([show, Task::from(Effect::FocusInput)])
    }
}

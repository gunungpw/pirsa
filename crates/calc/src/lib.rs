//! Fend-backed calculator for Pirsa.
//!
//! The launcher's normal search never evaluates expressions. This crate is
//! only used by the dedicated calculator mode, so fend's native syntax and
//! semantics are preserved exactly.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use fend_core::Context;

/// Per-keystroke evaluation budget. Calculator mode evaluates on every
/// keystroke on the UI thread; without a bound, an expression like
/// `10^10^10` makes fend compute a number with ten billion digits and
/// freezes the launcher forever (verified by probe). 50 ms is still
/// orders of magnitude over normal expressions (microseconds) while
/// keeping the worst-case hitch to a few dropped frames per keystroke.
const EVALUATE_BUDGET: Duration = Duration::from_millis(50);

/// Inputs longer than this are rejected without evaluating: no realistic
/// launcher expression needs more, and the bound keeps pathological
/// pastes off the UI thread entirely.
const MAX_INPUT_BYTES: usize = 512;

/// fend interrupt that trips once the evaluation deadline passes.
struct DeadlineInterrupt {
    deadline: Instant,
    tripped: AtomicBool,
}

impl fend_core::Interrupt for DeadlineInterrupt {
    fn should_interrupt(&self) -> bool {
        let hit = Instant::now() >= self.deadline;
        if hit {
            self.tripped.store(true, Ordering::Relaxed);
        }
        hit
    }
}

/// What kind of result the calculator produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalcKind {
    Math,
    Unit,
}

/// One successful calculator result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalcResult {
    pub kind: CalcKind,
    /// The expression as typed.
    pub expression: String,
    pub primary: String,
    pub copy_text: String,
}

/// Numbers (including percentage output) are math; anything that keeps a
/// unit is a unit result.
fn kind_for(primary: &str) -> CalcKind {
    let number = primary.strip_suffix('%').unwrap_or(primary);

    if number.trim().parse::<f64>().is_ok() {
        CalcKind::Math
    } else {
        CalcKind::Unit
    }
}

/// The outcome of one evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalcOutcome {
    /// Empty input or a statement that changes the context without producing
    /// a display value.
    Empty,
    Result(CalcResult),
    Error(String),
}

/// A stateful fend calculator.
///
/// The context is kept across evaluations so variables and units behave like
/// a normal fend session. Pirsa creates one instance for the lifetime of the
/// app.
pub struct Calculator {
    context: Context,
}

impl std::fmt::Debug for Calculator {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Calculator").finish_non_exhaustive()
    }
}

impl Default for Calculator {
    fn default() -> Self {
        Self::new()
    }
}

impl Calculator {
    #[must_use]
    pub fn new() -> Self {
        Self {
            context: Context::new(),
        }
    }

    /// Evaluates one calculator expression using native fend behavior.
    pub fn evaluate(&mut self, input: &str) -> CalcOutcome {
        let input = input.trim();

        if input.is_empty() {
            return CalcOutcome::Empty;
        }

        if input.len() > MAX_INPUT_BYTES {
            return CalcOutcome::Error(
                "That calculation took too long and was stopped.".to_owned(),
            );
        }

        let interrupt = DeadlineInterrupt {
            deadline: Instant::now() + EVALUATE_BUDGET,
            tripped: AtomicBool::new(false),
        };
        match fend_core::evaluate_with_interrupt(input, &mut self.context, &interrupt) {
            Ok(result) => {
                let raw = result.get_main_result().trim().to_owned();
                // Fend prefixes inexact results with "approx. "; Pirsa shows
                // and copies the plain value without the marker.
                let primary = match raw.strip_prefix("approx. ") {
                    Some(stripped) => stripped.to_owned(),
                    None => raw,
                };

                if primary.is_empty() || result.output_is_empty() {
                    return CalcOutcome::Empty;
                }

                let kind = kind_for(&primary);

                CalcOutcome::Result(CalcResult {
                    kind,
                    expression: input.to_owned(),
                    primary: primary.clone(),
                    copy_text: primary,
                })
            }
            Err(error) => CalcOutcome::Error(if interrupt.tripped.load(Ordering::Relaxed) {
                "That calculation took too long and was stopped.".to_owned()
            } else {
                error
            }),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn value(calculator: &mut Calculator, input: &str) -> String {
        match calculator.evaluate(input) {
            CalcOutcome::Result(result) => result.primary,
            other => panic!("expected a result for {input:?}, got {other:?}"),
        }
    }

    #[test]
    fn evaluates_fend_natively() {
        let mut calculator = Calculator::new();

        assert_eq!(value(&mut calculator, "2 + 2"), "4");
        assert_eq!(value(&mut calculator, "sqrt(16)"), "4");
        assert_eq!(value(&mut calculator, "1 inch"), "1 inch");
        assert_eq!(value(&mut calculator, "1 inch to cm"), "2.54 cm");
        assert_eq!(value(&mut calculator, "1 m + 2 ft"), "1.6096 m");
        assert_eq!(
            value(&mut calculator, "100 km/h to mph"),
            "62.1371192237 mph"
        );
        assert_eq!(value(&mut calculator, "1 GiB to MB"), "1073.741824 MB");
        assert_eq!(value(&mut calculator, "1 kg to lb"), "2.2046226218 lbs");
        assert_eq!(value(&mut calculator, "1 cup to ml"), "236.5882365 ml");
        assert_eq!(value(&mut calculator, "1 lightyear"), "1 lightyear");
        assert_eq!(value(&mut calculator, "4K"), "4 K");
        assert_eq!(value(&mut calculator, "log(100)"), "2");
        assert_eq!(value(&mut calculator, "sin(pi)"), "0");
        assert_eq!(value(&mut calculator, "2^3"), "8");
    }

    #[test]
    fn keeps_fend_state_between_evaluations() {
        let mut calculator = Calculator::new();

        let _ = calculator.evaluate("x = 5");
        assert_eq!(value(&mut calculator, "x + 1"), "6");
    }

    #[test]
    fn reports_fend_errors() {
        let mut calculator = Calculator::new();

        assert!(matches!(
            calculator.evaluate("2 / 0"),
            CalcOutcome::Error(message) if message.contains("division by zero")
        ));
        assert!(matches!(calculator.evaluate("1 +"), CalcOutcome::Error(_)));
        assert!(matches!(
            calculator.evaluate("1 inch to bananas"),
            CalcOutcome::Error(message) if message.contains("bananas")
        ));
    }

    #[test]
    fn blank_input_produces_nothing() {
        let mut calculator = Calculator::new();

        assert_eq!(calculator.evaluate("   "), CalcOutcome::Empty);
    }

    #[test]
    fn marks_unit_results() {
        let mut calculator = Calculator::new();

        let unit = match calculator.evaluate("1 m") {
            CalcOutcome::Result(result) => result,
            other => panic!("expected a unit result, got {other:?}"),
        };
        assert_eq!(unit.kind, CalcKind::Unit);
        assert_eq!(unit.copy_text, "1 m");

        let math = match calculator.evaluate("2 + 2") {
            CalcOutcome::Result(result) => result,
            other => panic!("expected a math result, got {other:?}"),
        };
        assert_eq!(math.kind, CalcKind::Math);
        assert_eq!(math.expression, "2 + 2");

        // An approximate plain number is still math, not a unit.
        let approximate = match calculator.evaluate("log(100)") {
            CalcOutcome::Result(result) => result,
            other => panic!("expected a math result, got {other:?}"),
        };
        assert_eq!(approximate.kind, CalcKind::Math);
    }

    #[test]
    fn approx_prefix_is_stripped_from_the_display_value() {
        let mut calculator = Calculator::new();

        // sin(1) is irrational, so fend reports it with an "approx. "
        // prefix that Pirsa must strip before showing/copying.
        let result = match calculator.evaluate("sin(1)") {
            CalcOutcome::Result(result) => result,
            other => panic!("expected a result, got {other:?}"),
        };

        assert!(
            !result.primary.starts_with("approx."),
            "primary: {}",
            result.primary
        );
        assert!(
            result.primary.parse::<f64>().is_ok(),
            "primary should be a plain number: {}",
            result.primary
        );
        assert_eq!(result.kind, CalcKind::Math);
    }

    #[test]
    fn percentage_output_is_math_not_a_unit() {
        let mut calculator = Calculator::new();

        let result = match calculator.evaluate("50%") {
            CalcOutcome::Result(result) => result,
            other => panic!("expected a result, got {other:?}"),
        };

        assert_eq!(result.kind, CalcKind::Math);
    }

    #[test]
    fn assignment_returns_the_value_and_binds_it() {
        let mut calculator = Calculator::new();

        // fend reports the assigned value as the main result, so an
        // assignment statement is a normal Math result here (and the
        // variable stays bound for later expressions).
        assert_eq!(value(&mut calculator, "answer = 42"), "42");
        assert_eq!(value(&mut calculator, "answer"), "42");
    }

    #[test]
    fn large_exponents_evaluate_exactly() {
        let mut calculator = Calculator::new();

        assert_eq!(value(&mut calculator, "2^64"), "18446744073709551616");
    }

    #[test]
    fn pathological_exponent_is_interrupted_by_the_deadline() {
        let mut calculator = Calculator::new();

        // 10^(10^10) has ten billion digits; unbounded evaluation would
        // never return. The deadline interrupt must stop it promptly
        // and leave the calculator usable for the next expression.
        assert!(matches!(
            calculator.evaluate("10^10^10"),
            CalcOutcome::Error(message) if message.contains("too long")
        ));
        assert_eq!(value(&mut calculator, "2 + 2"), "4");
    }

    #[test]
    fn overlong_input_is_rejected_without_evaluating() {
        let mut calculator = Calculator::new();
        let long = "1+".repeat(300);

        assert!(matches!(
            calculator.evaluate(&long),
            CalcOutcome::Error(message) if message.contains("too long")
        ));
        assert_eq!(value(&mut calculator, "2 + 2"), "4");
    }
}

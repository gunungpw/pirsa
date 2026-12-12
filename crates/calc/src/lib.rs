//! Fend-backed calculator for Pirsa.
//!
//! The launcher's normal search never evaluates expressions. This crate is
//! only used by the dedicated calculator mode, so fend's native syntax and
//! semantics are preserved exactly.

use fend_core::Context;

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

        match fend_core::evaluate(input, &mut self.context) {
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
            Err(error) => CalcOutcome::Error(error),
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
}

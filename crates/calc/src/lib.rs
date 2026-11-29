//! Numbat-backed calculator for Pirsa.
//!
//! The launcher's normal search never evaluates expressions. This crate is
//! only used by the dedicated calculator mode, so Numbat's native syntax and
//! semantics are preserved exactly.

use numbat::module_importer::BuiltinModuleImporter;
use numbat::resolver::CodeSource;
use numbat::value::Value;
use numbat::{Context, InterpreterResult, InterpreterSettings};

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
    pub expression: String,
    pub primary: String,
    pub detail: String,
    pub copy_text: String,
}

/// The outcome of one evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalcOutcome {
    /// Empty input or a statement such as `let x = 5`, which changes the
    /// persistent Numbat context but does not produce a display value.
    Empty,
    Result(CalcResult),
    Error(String),
}

/// A stateful Numbat calculator.
///
/// The context is kept across evaluations so variables, functions, and units
/// behave like a normal Numbat session. Pirsa creates one instance for the
/// lifetime of the app.
pub struct Calculator {
    context: Context,
}

impl std::fmt::Debug for Calculator {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Calculator").finish_non_exhaustive()
    }
}

impl Calculator {
    /// Loads the built-in Numbat prelude. This takes about 100 ms in release.
    pub fn new() -> Result<Self, String> {
        let mut context = Context::new(BuiltinModuleImporter::default());
        let mut settings = InterpreterSettings {
            print_fn: Box::new(|_| {}),
        };

        let _prelude = context
            .interpret_with_settings(&mut settings, "use prelude", CodeSource::Internal)
            .map_err(|error| error.to_string())?;

        Ok(Self { context })
    }

    /// Evaluates one calculator expression using native Numbat behavior.
    pub fn evaluate(&mut self, input: &str) -> CalcOutcome {
        let input = input.trim();

        if input.is_empty() {
            return CalcOutcome::Empty;
        }

        let mut settings = InterpreterSettings {
            print_fn: Box::new(|_| {}),
        };

        match self
            .context
            .interpret_with_settings(&mut settings, input, CodeSource::Text)
        {
            Ok((_statements, result)) => {
                let Some(primary) = result.value_as_string() else {
                    return CalcOutcome::Empty;
                };
                let primary = primary.trim().to_owned();

                if primary.is_empty() {
                    return CalcOutcome::Empty;
                }

                let kind = match &result {
                    InterpreterResult::Value(Value::Quantity(_))
                        if primary.parse::<f64>().is_err() =>
                    {
                        CalcKind::Unit
                    }
                    _ => CalcKind::Math,
                };

                CalcOutcome::Result(CalcResult {
                    kind,
                    expression: input.to_owned(),
                    primary: primary.clone(),
                    detail: String::new(),
                    copy_text: primary,
                })
            }
            Err(error) => CalcOutcome::Error(error.to_string()),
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
    fn evaluates_numbat_natively() {
        let mut calculator = Calculator::new().unwrap();

        assert_eq!(value(&mut calculator, "2 + 2"), "4");
        assert_eq!(value(&mut calculator, "sqrt(16)"), "4");
        assert_eq!(value(&mut calculator, "1 inch"), "1 in");
        assert_eq!(value(&mut calculator, "1 inch to cm"), "2.54 cm");
        assert_eq!(value(&mut calculator, "1 m + 2 ft"), "5.28084 ft");
        assert_eq!(value(&mut calculator, "100 km/h to mph"), "62.1371 mph");
        assert_eq!(value(&mut calculator, "1 GiB to MB"), "1073.74 MB");
        assert_eq!(value(&mut calculator, "1 kg to lb"), "2.20462 lb");
        assert_eq!(value(&mut calculator, "1 cup to ml"), "236.588 mL");
        assert_eq!(value(&mut calculator, "50% * 80"), "40");
        assert_eq!(value(&mut calculator, "1 lightyear"), "1 ly");
        assert_eq!(value(&mut calculator, "4K"), "4 K");
        assert_eq!(value(&mut calculator, "log(100)"), "4.60517");
        assert_eq!(value(&mut calculator, "log10(100)"), "2");
        assert_eq!(value(&mut calculator, "sin(pi)"), "1.22465e-16");
        assert_eq!(value(&mut calculator, "sqrt(-1)"), "NaN");
    }

    #[test]
    fn keeps_numbat_state_between_evaluations() {
        let mut calculator = Calculator::new().unwrap();

        assert_eq!(calculator.evaluate("let x = 5"), CalcOutcome::Empty);
        assert_eq!(value(&mut calculator, "x + 1"), "6");
    }

    #[test]
    fn reports_numbat_errors() {
        let mut calculator = Calculator::new().unwrap();

        assert!(matches!(
            calculator.evaluate("2 / 0"),
            CalcOutcome::Error(message) if message.contains("Division by zero")
        ));
        assert!(matches!(calculator.evaluate("1\""), CalcOutcome::Error(_)));
        assert!(matches!(
            calculator.evaluate("1 inch to bananas"),
            CalcOutcome::Error(message) if message.contains("bananas")
        ));
    }

    #[test]
    fn marks_unit_results() {
        let mut calculator = Calculator::new().unwrap();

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
    }
}

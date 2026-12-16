//! Fend-backed calculator for Pirsa.
//!
//! The launcher's normal search never evaluates expressions. This crate is
//! only used by the dedicated calculator mode, so fend's native syntax and
//! semantics are preserved — with one correction: fend binds a trailing
//! unit to the whole preceding expression, so `2 inch / 7 inch` would
//! parse as `((2 inch) / 7) inch`. Quantity operands around `/` are
//! parenthesized first (see `parenthesize_division_quantities`).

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

/// Parenthesizes `<number> <unit>` operands on both sides of each `/` or
/// `÷`, so a trailing unit binds to its own number instead of the whole
/// quotient: `2 inch / 7 inch` becomes `(2 inch) / (7 inch)`. Only a
/// division whose both operands are plain quantities is rewritten;
/// anything else (bare numbers, units with exponents, function calls)
/// keeps fend's native parse. Returns the input unchanged when nothing
/// matches.
fn parenthesize_division_quantities(input: &str) -> std::borrow::Cow<'_, str> {
    let chars: Vec<char> = input.chars().collect();
    let mut spans: Vec<(usize, usize)> = Vec::new();

    for (slash, &c) in chars.iter().enumerate() {
        if c != '/' && c != '÷' {
            continue;
        }
        let (Some(lhs), Some(rhs)) = (
            quantity_before(&chars, slash),
            quantity_after(&chars, skip_spaces_fwd(&chars, slash + 1)),
        ) else {
            continue;
        };
        // A unit exponent on the right (`7 inch^2`) keeps fend's native
        // whole-expression binding; do not rewrite.
        if chars.get(skip_spaces_fwd(&chars, rhs.1)) == Some(&'^') {
            continue;
        }
        spans.push(lhs);
        spans.push(rhs);
    }

    if spans.is_empty() {
        return std::borrow::Cow::Borrowed(input);
    }

    spans.sort_unstable();
    spans.dedup();
    let mut opens: Vec<usize> = spans.iter().map(|(start, _)| *start).collect();
    let mut closes: Vec<usize> = spans.iter().map(|(_, end)| *end).collect();
    opens.sort_unstable();
    closes.sort_unstable();

    let mut out = String::with_capacity(input.len() + spans.len() * 2);
    let (mut oi, mut ci) = (0, 0);
    for (i, &ch) in chars.iter().enumerate() {
        while ci < closes.len() && closes[ci] == i {
            out.push(')');
            ci += 1;
        }
        while oi < opens.len() && opens[oi] == i {
            out.push('(');
            oi += 1;
        }
        out.push(ch);
    }
    while ci < closes.len() {
        out.push(')');
        ci += 1;
    }
    std::borrow::Cow::Owned(out)
}

fn skip_spaces_fwd(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && chars[i] == ' ' {
        i += 1;
    }
    i
}

fn is_unit_char(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

/// Number token starting at `start` (already space-skipped); returns the
/// index just past it.
fn number_end_from(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start;
    let mut seen_digit = false;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
        seen_digit = true;
    }
    if i < chars.len() && chars[i] == '.' {
        i += 1;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
            seen_digit = true;
        }
    }
    if !seen_digit {
        return None;
    }
    if i < chars.len() && matches!(chars[i], 'e' | 'E') {
        let mut j = i + 1;
        if j < chars.len() && matches!(chars[j], '+' | '-') {
            j += 1;
        }
        if j < chars.len() && chars[j].is_ascii_digit() {
            i = j;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
        }
    }
    Some(i)
}

/// Number token ending just before `end` (already space-skipped); returns
/// its start index.
fn number_start_before(chars: &[char], end: usize) -> Option<usize> {
    let mut i = end;
    while i > 0 && (chars[i - 1].is_ascii_digit() || chars[i - 1] == '.') {
        i -= 1;
    }
    if i == end {
        return None;
    }
    // Exponent marker belonging to the digits before it, if any.
    if i >= 2 && matches!(chars[i - 1], 'e' | 'E') && chars[i - 2].is_ascii_digit() {
        i -= 1;
        if i >= 2 && matches!(chars[i - 1], '+' | '-') && chars[i - 2].is_ascii_digit() {
            i -= 1;
        }
        while i > 0 && (chars[i - 1].is_ascii_digit() || chars[i - 1] == '.') {
            i -= 1;
        }
    }
    Some(i)
}

/// Quantity (`<number> <unit>`) starting at or after `start`; returns its
/// (start, end) char span.
fn quantity_after(chars: &[char], start: usize) -> Option<(usize, usize)> {
    let num_end = number_end_from(chars, start)?;
    let unit_start = skip_spaces_fwd(chars, num_end);
    let mut unit_end = unit_start;
    while unit_end < chars.len() && is_unit_char(chars[unit_end]) {
        unit_end += 1;
    }
    if unit_end == unit_start {
        return None;
    }
    Some((start, unit_end))
}

/// Quantity ending at or before `end` (the `/` position); returns its
/// (start, end) char span.
fn quantity_before(chars: &[char], end: usize) -> Option<(usize, usize)> {
    let mut unit_end = end;
    while unit_end > 0 && chars[unit_end - 1] == ' ' {
        unit_end -= 1;
    }
    let mut unit_start = unit_end;
    while unit_start > 0 && is_unit_char(chars[unit_start - 1]) {
        unit_start -= 1;
    }
    if unit_start == unit_end {
        return None;
    }
    let mut num_end = unit_start;
    while num_end > 0 && chars[num_end - 1] == ' ' {
        num_end -= 1;
    }
    let num_start = number_start_before(chars, num_end)?;
    Some((num_start, unit_end))
}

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
        let fend_input = parenthesize_division_quantities(input);
        match fend_core::evaluate_with_interrupt(&fend_input, &mut self.context, &interrupt) {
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
    fn division_of_quantities_cancels_units() {
        // Fend binds a trailing unit to the whole preceding expression,
        // so without parenthesization `2 inch / 7 inch` would parse as
        // `((2 inch) / 7) inch`. Quantities around `/` and `÷` are
        // parenthesized before evaluation.
        let mut calculator = Calculator::new();

        assert_eq!(value(&mut calculator, "2 inch / 7 inch"), "0.2857142857");
        assert_eq!(value(&mut calculator, "2 inch ÷ 7 inch"), "0.2857142857");
        assert_eq!(value(&mut calculator, "6 m / 2 m"), "3");
        assert_eq!(value(&mut calculator, "10 km / 2 h"), "5 km / h");
        // Divisions without a quantity on both sides keep fend's parse.
        assert_eq!(value(&mut calculator, "2 inch / 7"), "0.2857142857 inches");
        assert_eq!(value(&mut calculator, "2 / 7 inch"), "0.2857142857 inches");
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

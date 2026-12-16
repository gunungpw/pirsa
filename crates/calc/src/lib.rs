//! Fend-backed calculator for Pirsa.
//!
//! The launcher's normal search never evaluates expressions. This crate is
//! only used by the dedicated calculator mode, so fend's native syntax and
//! semantics are preserved — with one correction: fend binds a trailing
//! unit to the whole preceding expression, so `2 inch / 7 inch` would
//! parse as `((2 inch) / 7) inch`. Denominator quantities after `/` are
//! parenthesized first when the left side ends in a quantity (see
//! `parenthesize_division_quantities`).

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

/// Parenthesizes the denominator quantity after `/` or `÷` when the
/// left-hand side already ends in a quantity: `2 inch / 7 inch` becomes
/// `2 inch / (7 inch)`, and `(1ly * 2ly) / 1ly` becomes
/// `(1ly * 2ly) / (1ly)`. Without this, fend's trailing-unit binding
/// would apply the denominator unit to the whole quotient. A bare
/// quantity on the left already binds correctly, so only the
/// denominator needs wrapping. Divisions whose left side does not end
/// in a quantity (e.g. `3/8 inches`) keep fend's native parse, as does
/// a denominator quantity followed by another `*` or `/` into a bare
/// unit in the same multiplicative chain. Returns the input unchanged
/// when nothing matches.
fn parenthesize_division_quantities(input: &str) -> std::borrow::Cow<'_, str> {
    let chars: Vec<char> = input.chars().collect();
    let tokens = tokenize(&chars);
    let mut spans: Vec<(usize, usize)> = Vec::new();

    for (idx, tok) in tokens.iter().enumerate() {
        if !matches!(tok.0, TokKind::Sym('/' | '÷')) {
            continue;
        }
        if !lhs_ends_with_quantity(&tokens, idx) {
            continue;
        }
        let Some(rhs_end) = rhs_quantity(&tokens, idx + 1) else {
            continue;
        };
        // A following `*`/`/` into a bare unit keeps fend's
        // whole-expression unit binding for this division (e.g.
        // `5i/18 m / s` re-parses as itself); a following quantity
        // operand still gets wrapped (`8 inch / 2 inch / 2 inch`).
        let followed_by_bare_unit = matches!(
            tokens.get(rhs_end).map(|t| t.0),
            Some(TokKind::Sym('/' | '÷' | '*'))
        ) && tokens
            .get(rhs_end + 1)
            .is_some_and(|t| t.0 == TokKind::Ident);
        if followed_by_bare_unit {
            continue;
        }
        spans.push((tokens[idx + 1].1, tokens[rhs_end - 1].2));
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum TokKind {
    Num,
    Ident,
    Sym(char),
}

fn tokenize(chars: &[char]) -> Vec<(TokKind, usize, usize)> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == ' ' || c == '\t' {
            i += 1;
            continue;
        }
        let start = i;
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i < chars.len() && chars[i] == '.' {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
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
            tokens.push((TokKind::Num, start, i));
        } else if c.is_alphabetic() || c == '_' {
            while i < chars.len()
                && (chars[i].is_alphabetic() || chars[i] == '_' || chars[i].is_ascii_digit())
            {
                i += 1;
            }
            tokens.push((TokKind::Ident, start, i));
        } else {
            i += 1;
            tokens.push((TokKind::Sym(c), start, i));
        }
    }
    tokens
}

fn is_num(tokens: &[(TokKind, usize, usize)], i: usize) -> bool {
    tokens.get(i).is_some_and(|t| t.0 == TokKind::Num)
}

fn is_ident(tokens: &[(TokKind, usize, usize)], i: usize) -> bool {
    tokens.get(i).is_some_and(|t| t.0 == TokKind::Ident)
}

fn is_sym(tokens: &[(TokKind, usize, usize)], i: usize, c: char) -> bool {
    tokens.get(i).is_some_and(|t| t.0 == TokKind::Sym(c))
}

/// Matches a denominator quantity at `start`: a number followed by one
/// or more unit groups (`ident` with optional `^[-]num` exponent).
/// Returns the token index just past the quantity.
fn rhs_quantity(tokens: &[(TokKind, usize, usize)], start: usize) -> Option<usize> {
    if !is_num(tokens, start) {
        return None;
    }
    let mut i = start + 1;
    let mut groups = 0;
    while is_ident(tokens, i) {
        i += 1;
        groups += 1;
        if is_sym(tokens, i, '^') {
            i += 1;
            if is_sym(tokens, i, '-') {
                i += 1;
            }
            if is_num(tokens, i) {
                i += 1;
            } else {
                return None;
            }
        }
    }
    if groups >= 1 { Some(i) } else { None }
}

/// Whether the tokens before `end` (exclusive) end with a quantity: a
/// number followed by one or more unit groups.
fn ends_with_quantity(tokens: &[(TokKind, usize, usize)], end: usize) -> bool {
    let mut i = end;
    let mut groups = 0;
    while i > 0 {
        // Optional exponent suffix, consumed backward: `^[-]num`.
        let mut j = i;
        if is_num(tokens, j - 1)
            && j >= 3
            && is_sym(tokens, j - 2, '-')
            && is_sym(tokens, j - 3, '^')
        {
            j -= 3;
        } else if is_num(tokens, j - 1) && j >= 2 && is_sym(tokens, j - 2, '^') {
            j -= 2;
        }
        if j >= 1 && is_ident(tokens, j - 1) {
            j -= 1;
            groups += 1;
            i = j;
            if i >= 1 && is_num(tokens, i - 1) {
                return true;
            }
            continue;
        }
        break;
    }
    groups >= 1 && i >= 1 && is_num(tokens, i - 1)
}

/// Whether the expression before the `/` at `slash` ends with a
/// quantity, bare (`2 inch`) or parenthesized (`(1ly * 2ly)`).
fn lhs_ends_with_quantity(tokens: &[(TokKind, usize, usize)], slash: usize) -> bool {
    if slash == 0 {
        return false;
    }
    if is_sym(tokens, slash - 1, ')') {
        // Find the matching `(` and check the quantity suffix inside.
        let mut depth = 0usize;
        let mut i = slash - 1;
        loop {
            if is_sym(tokens, i, ')') {
                depth += 1;
            } else if is_sym(tokens, i, '(') {
                depth -= 1;
                if depth == 0 {
                    return ends_with_quantity(tokens, slash - 1);
                }
            }
            if i == 0 {
                return false;
            }
            i -= 1;
        }
    }
    ends_with_quantity(tokens, slash)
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
    fn division_of_parenthesized_and_chained_quantities() {
        let mut calculator = Calculator::new();

        // Compound or parenthesized numerators ending in a quantity.
        assert_eq!(value(&mut calculator, "(2 inch) / 7 inch"), "0.2857142857");
        assert_eq!(value(&mut calculator, "(1ly * 2ly) / 1ly"), "2 ly");
        assert_eq!(value(&mut calculator, "1ly * 2ly / 1ly"), "2 ly");
        // Chained divisions of quantities.
        assert_eq!(
            value(&mut calculator, "8 inch / 2 inch / 2 inch"),
            "2 inch^-1"
        );
        assert_eq!(
            value(&mut calculator, "2 inch / 7 inch / 2"),
            "0.1428571429"
        );
        // Multi-unit and exponent denominators.
        assert_eq!(
            value(&mut calculator, "2 inch / 3 kg m"),
            "0.0169333333 kg^-1"
        );
        assert_eq!(
            value(&mut calculator, "2 inch^2 / 7 inch^2"),
            "0.2857142857"
        );
        assert_eq!(
            value(&mut calculator, "2 inch / 7 inch^2"),
            "0.2857142857 inch^-1"
        );
        // A denominator quantity followed by `/` into a bare unit keeps
        // fend's whole-expression binding, so fend-formatted output
        // such as this still re-parses as itself.
        assert_eq!(value(&mut calculator, "5i/18 m / s"), "5i/18 m / s");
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

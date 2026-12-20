//! Unicode symbol search mode: official Unicode names from
//! `assets/unicode-symbols.tsv` (symbol categories plus Greek,
//! letterlike, and number forms), filtered by name words or a
//! `U+XXXX` code point, and copied to the clipboard on activation.

use std::sync::OnceLock;

use super::*;

/// TSV of `HEX<TAB>OFFICIAL NAME` generated from Unicode 17.
const UNICODE_SYMBOLS_TSV: &str = include_str!("../../assets/unicode-symbols.tsv");

/// One searchable Unicode symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnicodeSymbol {
    pub symbol: char,
    pub codepoint: u32,
    pub name: &'static str,
}

impl UnicodeSymbol {
    /// `U+2192` style code point label.
    #[must_use]
    pub fn code_label(&self) -> String {
        format!("U+{:04X}", self.codepoint)
    }
}

fn all_symbols() -> &'static [UnicodeSymbol] {
    static ALL: OnceLock<Vec<UnicodeSymbol>> = OnceLock::new();
    ALL.get_or_init(|| {
        UNICODE_SYMBOLS_TSV
            .lines()
            .filter_map(|line| {
                let (hex, name) = line.split_once('\t')?;
                let codepoint = u32::from_str_radix(hex, 16).ok()?;
                let symbol = char::from_u32(codepoint)?;
                Some(UnicodeSymbol {
                    symbol,
                    codepoint,
                    name,
                })
            })
            .collect()
    })
}

/// Filters the symbol table: empty query returns all symbols in code
/// point order; `U+XXXX`/`0xXXXX` matches one code point; otherwise
/// every whitespace word must occur in the uppercase official name,
/// with exact / prefix / word-prefix matches ranked first.
#[must_use]
pub fn search_symbols(query: &str) -> Vec<UnicodeSymbol> {
    let trimmed = query.trim();
    let all = all_symbols();
    if trimmed.is_empty() {
        return all.to_vec();
    }

    let hex = trimmed
        .strip_prefix("U+")
        .or_else(|| trimmed.strip_prefix("u+"))
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"));
    if let Some(hex) = hex
        && let Ok(codepoint) = u32::from_str_radix(hex, 16)
    {
        return all
            .iter()
            .copied()
            .filter(|symbol| symbol.codepoint == codepoint)
            .collect();
    }

    let upper = trimmed.to_ascii_uppercase();
    let tokens: Vec<&str> = upper.split_whitespace().collect();
    let mut matches: Vec<(u8, UnicodeSymbol)> = all
        .iter()
        .filter(|symbol| tokens.iter().all(|token| symbol.name.contains(token)))
        .map(|symbol| {
            let score = if symbol.name == upper {
                0
            } else if symbol.name.starts_with(&upper) {
                1
            } else if symbol
                .name
                .split([' ', '-'])
                .any(|word| word.starts_with(&upper))
            {
                2
            } else {
                3
            };
            (score, *symbol)
        })
        .collect();
    matches.sort_by_key(|(score, symbol)| (*score, symbol.codepoint));
    matches.into_iter().map(|(_, symbol)| symbol).collect()
}

/// Unicode mode state: the symbols matching the current query, indexed
/// by [`ResultRow::Unicode`].
#[derive(Debug, Default)]
pub struct UnicodeState {
    matches: Vec<UnicodeSymbol>,
}

impl UnicodeState {
    #[must_use]
    pub fn matches(&self) -> &[UnicodeSymbol] {
        &self.matches
    }
}

impl Launcher {
    /// Rebuilds the visible symbol rows from the current query.
    pub(super) fn refilter_unicode(&mut self) {
        self.rows.clear();
        self.unicode.matches = search_symbols(&self.query);
        self.rows
            .extend((0..self.unicode.matches.len()).map(ResultRow::Unicode));
        self.clamp_selected();
    }

    pub(super) fn enter_unicode(&mut self) -> Task {
        let persist = self.remember_calc();
        self.switch_mode(Mode::Unicode);
        self.refilter_unicode();
        persist
    }

    /// Global Unicode chord: show the launcher in Unicode mode. Never
    /// toggles back out (like Calculator and Clipboard).
    pub(super) fn open_unicode(&mut self) -> Task {
        let show = if self.visible {
            Task::none()
        } else {
            self.show()
        };
        let enter = self.enter_unicode();
        Task::batch([show, enter, Task::from(Effect::FocusInput)])
    }

    /// Copies the matched symbol at `index` to the clipboard and hides.
    pub(super) fn copy_unicode(&mut self, index: usize) -> Task {
        let Some(symbol) = self.unicode.matches.get(index).copied() else {
            return Task::none();
        };
        let effect = self.clipboard_copy_effect(symbol.symbol.to_string());
        util::log(format!("copied unicode symbol {}", symbol.code_label()));
        Task::batch([Task::from(effect), self.hide()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_table_loads_and_searches_by_name_and_codepoint() {
        let all = all_symbols();
        assert!(all.len() > 8000, "expected the full symbol table");

        let arrows = search_symbols("rightwards arrow");
        assert!(
            arrows.iter().any(|s| s.symbol == '→'),
            "U+2192 found by name"
        );

        let exact = search_symbols("U+2192");
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].symbol, '→');

        let hearts = search_symbols("heart");
        assert!(hearts.iter().any(|s| s.symbol == '♥'));
        assert!(search_symbols("definitely-not-a-symbol-name").is_empty());
    }
}

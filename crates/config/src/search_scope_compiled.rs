//! Compiled file-search scope: exclusion rules pre-folded once so path
//! checks do not lowercase or rebuild suffix strings per ancestor.

use std::path::Path;

use super::SearchScope;

/// One exclusion rule with its case folding and matching done up front.
#[derive(Debug, Clone)]
enum CompiledRule {
    Name(String),
    Suffix(String),
    Glob(String),
}

/// A file-search scope compiled once for repeated path checks.
///
/// The raw SearchScope is convenient to edit and persist, but checking every
/// path during a scan would otherwise lowercase the full path and rebuild
/// suffix strings per rule on every ancestor. This form keeps that work out
/// of the hot loop.
#[derive(Debug, Clone)]
pub struct CompiledScope {
    skip_dotfiles: bool,
    dot_names: Vec<String>,
    depth: usize,
    rules: Vec<CompiledRule>,
}

impl CompiledScope {
    #[must_use]
    pub fn new(scope: &SearchScope) -> Self {
        let mut rules = Vec::with_capacity(scope.exclude.len());

        for rule in &scope.exclude {
            if let Some(suffix) = rule.strip_prefix("*\\") {
                rules.push(CompiledRule::Suffix(suffix.to_ascii_lowercase()));
            } else if rule.contains('*') {
                rules.push(CompiledRule::Glob(rule.to_ascii_lowercase()));
            } else {
                rules.push(CompiledRule::Name(rule.to_ascii_lowercase()));
            }
        }

        Self {
            skip_dotfiles: scope.skip_dotfiles,
            dot_names: scope
                .dot_names
                .iter()
                .map(|name| name.trim_start_matches('.').to_ascii_lowercase())
                .collect(),
            depth: scope.depth,
            rules,
        }
    }

    #[must_use]
    pub const fn skip_dotfiles(&self) -> bool {
        self.skip_dotfiles
    }

    #[must_use]
    pub const fn depth(&self) -> usize {
        self.depth
    }

    #[must_use]
    pub fn is_dot_name_skipped(&self, name: &str) -> bool {
        let name = name.trim_start_matches('.');

        self.skip_dotfiles
            && self
                .dot_names
                .iter()
                .any(|dot| name.eq_ignore_ascii_case(dot))
    }

    /// Whether path is excluded by one of the precompiled rules.
    #[must_use]
    pub fn is_excluded(&self, path: &Path) -> bool {
        let Some(file_name) = path.file_name() else {
            return false;
        };

        let name = file_name.to_string_lossy();
        let name_lower;
        let name: &str = if name.is_ascii() {
            &name
        } else {
            name_lower = name.to_lowercase();
            &name_lower
        };

        let path_text = path.to_string_lossy();
        let path_lower;
        let path_text: &str = if path_text.is_ascii() {
            &path_text
        } else {
            path_lower = path_text.to_lowercase();
            &path_lower
        };

        self.rules.iter().any(|rule| match rule {
            CompiledRule::Name(rule) => name.eq_ignore_ascii_case(rule),
            CompiledRule::Suffix(suffix) => {
                let bytes = path_text.as_bytes();
                let needed = suffix.len() + 1;

                bytes.len() >= needed
                    && bytes[bytes.len() - needed] == b'\\'
                    && path_text.is_char_boundary(path_text.len() - suffix.len())
                    && path_text[path_text.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
            }
            // Byte-wise matching is exact for `*` wildcards on UTF-8:
            // 0x2A never occurs inside a multibyte sequence, so byte
            // boundaries here are always character boundaries. The
            // pattern was ASCII-lowercased at compile time; the name is
            // compared case-insensitively so `FILE.TMP` matches `*.tmp`.
            CompiledRule::Glob(pattern) => glob_match_ascii(pattern.as_bytes(), name.as_bytes()),
        })
    }
}

/// Allocation-free wildcard matcher over ASCII bytes. `pattern` is
/// already ASCII-lowercased; `text` bytes compare case-insensitively.
pub(super) fn glob_match_ascii(pattern: &[u8], text: &[u8]) -> bool {
    let (mut pattern_index, mut text_index) = (0_usize, 0_usize);
    let mut star: Option<(usize, usize)> = None;

    while text_index < text.len() {
        if pattern_index < pattern.len()
            && pattern[pattern_index].eq_ignore_ascii_case(&text[text_index])
        {
            pattern_index += 1;
            text_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == b'*' {
            star = Some((pattern_index, text_index));
            pattern_index += 1;
        } else if let Some((star_index, star_text)) = star {
            pattern_index = star_index + 1;
            text_index = star_text + 1;
            star = Some((star_index, star_text + 1));
        } else {
            return false;
        }
    }

    while pattern_index < pattern.len() && pattern[pattern_index] == b'*' {
        pattern_index += 1;
    }

    pattern_index == pattern.len()
}

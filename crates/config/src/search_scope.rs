//! Where file search looks and what it skips.
//!
//! The scope is stored in the shared `settings.toml` under `[file-search]`.
//! The default scope is exactly the launcher's original behaviour: the user
//! profile, six levels deep, with development and shell noise excluded.

use std::path::{Path, PathBuf};

use crate::config::ConfigError;
use toml::{Table, Value};

pub const MIN_DEPTH: usize = 1;
pub const MAX_DEPTH: usize = 12;
pub const DEFAULT_DEPTH: usize = 6;
/// The default prefix that switches a query into file search.
pub const DEFAULT_TRIGGER: &str = ":";
/// Longest accepted trigger, in characters.
pub const MAX_TRIGGER_LEN: usize = 8;

/// How a drive is classified by Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Remote,
    Other,
}

impl DriveKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fixed => "Fixed",
            Self::Removable => "Removable",
            Self::Remote => "Network",
            Self::Other => "Other",
        }
    }
}

/// A drive the scope can search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveInfo {
    pub letter: char,
    pub kind: DriveKind,
}

impl DriveInfo {
    #[must_use]
    pub fn root(&self) -> PathBuf {
        PathBuf::from(format!("{letter}:\\", letter = self.letter))
    }
}

/// A drive with the details the settings window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveDetails {
    pub info: DriveInfo,
    pub label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

impl DriveDetails {
    /// `"C: · Local Disk · 123 GB free"`, used by the settings checkboxes.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut summary = format!("{}:", self.info.letter);

        if !self.label.is_empty() {
            summary.push_str(" · ");
            summary.push_str(&self.label);
        }

        if self.total_bytes > 0 {
            summary.push_str(&format!(" · {} free", format_bytes(self.free_bytes)));
        }

        summary
    }
}

fn format_bytes(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;

    let bytes = bytes as f64;

    if bytes >= GIB {
        format!("{:.0} GB", bytes / GIB)
    } else {
        format!("{:.0} MB", (bytes / MIB).max(1.0))
    }
}

/// Build state of the persistent file index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndexStatus {
    pub ready: bool,
    pub building: bool,
    pub entries: u64,
}

/// Which drives participate in the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveMode {
    /// The user profile only: the launcher's original behaviour.
    Profile,
    /// Every attached drive.
    All,
    /// Local fixed drives only.
    Fixed,
    /// The listed drive letters, in the order the user chose them.
    Selected(Vec<char>),
}

impl DriveMode {
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Profile => "Profile only",
            Self::All => "All drives",
            Self::Fixed => "Fixed drives",
            Self::Selected(_) => "Selected drives",
        }
    }

    pub fn key(&self) -> String {
        match self {
            Self::Profile => "profile".to_owned(),
            Self::All => "all".to_owned(),
            Self::Fixed => "fixed".to_owned(),
            Self::Selected(letters) => {
                let list: Vec<String> = letters.iter().map(char::to_string).collect();
                format!("selected:{}", list.join(","))
            }
        }
    }

    pub(crate) fn from_key(value: &str) -> Option<Self> {
        match value.trim() {
            "profile" => Some(Self::Profile),
            "all" => Some(Self::All),
            "fixed" => Some(Self::Fixed),
            other => {
                let letters = other.strip_prefix("selected:")?;
                let letters: Vec<char> = letters
                    .split(',')
                    .filter_map(|letter| letter.trim().chars().next())
                    .map(|letter| letter.to_ascii_uppercase())
                    .filter(char::is_ascii_uppercase)
                    .collect();

                if letters.is_empty() {
                    None
                } else {
                    Some(Self::Selected(letters))
                }
            }
        }
    }
}

/// A configured file-search scope.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchScope {
    /// Prefix that makes a query search files and folders instead of apps.
    pub trigger: String,
    pub drives: DriveMode,
    /// Extra roots searched in addition to the drive selection.
    pub include: Vec<PathBuf>,
    /// Name globs (`node_modules`, `temp*`) and path suffixes (`*\bin`).
    pub exclude: Vec<String>,
    pub depth: usize,
    pub include_hidden: bool,
    /// Frecency half-life in days. Ranking-only; changing it does not rebuild.
    pub frecency_half_life_days: f64,
    /// Scale for the additive frecency boost (0.5 means up to 5,000 points).
    pub frecency_boost: f64,
    /// Items shown for an empty file query.
    pub empty_query_top_n: usize,
}

impl Default for SearchScope {
    fn default() -> Self {
        Self {
            trigger: DEFAULT_TRIGGER.to_owned(),
            drives: DriveMode::Fixed,
            include: Vec::new(),
            exclude: default_excludes(),
            depth: DEFAULT_DEPTH,
            include_hidden: false,
            frecency_half_life_days: 30.0,
            frecency_boost: 0.5,
            empty_query_top_n: 20,
        }
    }
}

impl SearchScope {
    /// Replaces the drive selection, keeping every other rule.
    #[must_use]
    pub fn with_drives(mut self, drives: DriveMode) -> Self {
        self.drives = drives;
        self
    }

    pub fn set_depth(&mut self, depth: usize) {
        self.depth = depth.clamp(MIN_DEPTH, MAX_DEPTH);
    }

    /// Sets the prefix that switches a query into file search.
    ///
    /// Returns false for an empty, overlong, whitespace-containing, or
    /// equals-containing value; the current trigger is left unchanged.
    pub fn set_trigger(&mut self, value: &str) -> bool {
        let Some(trigger) = normalize_trigger(value) else {
            return false;
        };

        self.trigger = trigger;
        true
    }

    pub fn add_include(&mut self, path: PathBuf) {
        if path.as_os_str().is_empty() {
            return;
        }

        let key = path_key(&path);

        if self
            .include
            .iter()
            .any(|existing| path_key(existing) == key)
        {
            return;
        }

        self.include.push(path);
        self.include.sort_by_key(|path| path_key(path));
    }

    pub fn remove_include(&mut self, path: &Path) {
        let key = path_key(path);
        self.include.retain(|existing| path_key(existing) != key);
    }

    /// Adds one exclusion rule. Returns whether it was new.
    pub fn add_exclude(&mut self, rule: &str) -> bool {
        let rule = rule.trim().to_lowercase();

        if rule.is_empty() || self.exclude.contains(&rule) {
            return false;
        }

        self.exclude.push(rule);
        self.exclude.sort();
        true
    }

    pub fn remove_exclude(&mut self, rule: &str) {
        self.exclude.retain(|existing| existing != rule);
    }

    /// Whether `path` is excluded by name or by a `*\suffix` rule.
    #[must_use]
    pub fn is_excluded(&self, path: &Path) -> bool {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let lower_path = path.to_string_lossy().to_lowercase();

        self.exclude.iter().any(|rule| {
            if let Some(suffix) = rule.strip_prefix("*\\") {
                let suffix = format!("\\{suffix}");
                lower_path.ends_with(&suffix)
            } else {
                glob_match(rule, &name)
            }
        })
    }

    /// Whether a hidden entry should be skipped.
    #[must_use]
    pub fn is_hidden_skipped(&self, name: &str) -> bool {
        !self.include_hidden && name.starts_with('.')
    }

    /// Expands the selection into concrete roots, dropping nested duplicates
    /// and preserving a stable order.
    pub fn roots(&self, profile: &Path, drives: &[DriveInfo]) -> Vec<PathBuf> {
        let mut roots = Vec::new();

        match &self.drives {
            DriveMode::Profile => roots.push(profile.to_path_buf()),
            DriveMode::All => roots.extend(drives.iter().map(DriveInfo::root)),
            DriveMode::Fixed => roots.extend(
                drives
                    .iter()
                    .filter(|drive| drive.kind == DriveKind::Fixed)
                    .map(DriveInfo::root),
            ),
            DriveMode::Selected(letters) => roots.extend(
                drives
                    .iter()
                    .filter(|drive| letters.contains(&drive.letter))
                    .map(DriveInfo::root),
            ),
        }

        roots.extend(self.include.iter().cloned());

        dedupe_roots(roots)
    }

    /// Stable hash of everything that changes what the index contains.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut feed = |text: &str| {
            for byte in text.bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            // Separator so adjacent fields cannot collide.
            hash ^= 0xff;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        };

        feed(&self.drives.key());
        feed(&self.depth.to_string());
        feed(if self.include_hidden {
            "hidden"
        } else {
            "visible"
        });

        for path in &self.include {
            feed(&path_key(path));
        }

        for rule in &self.exclude {
            feed(rule);
        }

        hash
    }

    /// Loads the scope from the shared TOML configuration file.
    #[must_use]
    pub fn load() -> Self {
        crate::config::load_scope()
    }

    /// Loads the scope from an explicit TOML path.
    #[must_use]
    pub fn load_from(path: &Path) -> Self {
        crate::config::load_scope_from(path)
    }

    pub(crate) fn from_table(table: &Table) -> Self {
        let mut scope = Self {
            // Start with an empty exclusion list so the file's rules replace the
            // defaults instead of being merged with them.
            exclude: Vec::new(),
            ..Self::default()
        };
        let mut saw_exclude = false;

        if let Some(Value::Table(search)) = table.get("file-search") {
            if let Some(Value::String(value)) = search.get("trigger")
                && let Some(trigger) = normalize_trigger(value)
            {
                scope.trigger = trigger;
            }

            if let Some(Value::String(value)) = search.get("drives")
                && let Some(mode) = DriveMode::from_key(value)
            {
                scope.drives = mode;
            }

            if let Some(Value::Array(values)) = search.get("include") {
                for value in values {
                    if let Value::String(path) = value
                        && !path.is_empty()
                    {
                        scope.include.push(PathBuf::from(path));
                    }
                }
            }

            if let Some(Value::Array(values)) = search.get("exclude") {
                saw_exclude = true;

                for value in values {
                    if let Value::String(rule) = value {
                        let rule = rule.trim().to_lowercase();

                        if !rule.is_empty() && !scope.exclude.contains(&rule) {
                            scope.exclude.push(rule);
                        }
                    }
                }
            }

            if let Some(Value::Integer(depth)) = search.get("depth")
                && let Ok(depth) = usize::try_from(*depth)
            {
                scope.set_depth(depth);
            }

            if let Some(Value::Boolean(hidden)) = search.get("include-hidden") {
                scope.include_hidden = *hidden;
            }

            let days = match search.get("frecency-half-life-days") {
                Some(Value::Float(days)) => Some(*days),
                Some(Value::Integer(days)) => Some(*days as f64),
                _ => None,
            };
            if let Some(days) = days
                && days > 0.0
            {
                scope.frecency_half_life_days = days.clamp(0.01, 3_650.0);
            }

            let boost = match search.get("frecency-boost") {
                Some(Value::Float(boost)) => Some(*boost),
                Some(Value::Integer(boost)) => Some(*boost as f64),
                _ => None,
            };
            if let Some(boost) = boost
                && boost >= 0.0
            {
                scope.frecency_boost = boost.clamp(0.0, 10.0);
            }

            if let Some(Value::Integer(count)) = search.get("empty-query-top-n")
                && let Ok(count) = usize::try_from(*count)
            {
                scope.empty_query_top_n = count.clamp(1, 500);
            }
        }

        if !saw_exclude {
            scope.exclude = default_excludes();
        }

        scope.include.sort_by_key(|path| path_key(path));
        scope.exclude.sort();

        scope
    }

    pub(crate) fn write_table(&self, table: &mut Table) {
        let mut search = Table::new();
        let _ = search.insert("trigger".to_owned(), Value::String(self.trigger.clone()));
        let _ = search.insert("drives".to_owned(), Value::String(self.drives.key()));
        let _ = search.insert(
            "include".to_owned(),
            Value::Array(
                self.include
                    .iter()
                    .map(|path| Value::String(path.to_string_lossy().into_owned()))
                    .collect(),
            ),
        );
        let _ = search.insert(
            "exclude".to_owned(),
            Value::Array(
                self.exclude
                    .iter()
                    .map(|rule| Value::String(rule.clone()))
                    .collect(),
            ),
        );
        let _ = search.insert("depth".to_owned(), Value::Integer(self.depth as i64));
        let _ = search.insert(
            "include-hidden".to_owned(),
            Value::Boolean(self.include_hidden),
        );
        let _ = search.insert(
            "frecency-half-life-days".to_owned(),
            Value::Float(self.frecency_half_life_days),
        );
        let _ = search.insert(
            "frecency-boost".to_owned(),
            Value::Float(self.frecency_boost),
        );
        let _ = search.insert(
            "empty-query-top-n".to_owned(),
            Value::Integer(self.empty_query_top_n as i64),
        );

        let _ = table.insert("file-search".to_owned(), Value::Table(search));
    }

    /// Persists to the shared TOML configuration file.
    pub fn save(&self) -> Result<(), ConfigError> {
        // Unit tests share the real user data directory; never overwrite the
        // installed launcher's scope from a test run.
        if cfg!(test) {
            return Ok(());
        }

        crate::config::save_scope(self)
    }

    /// Persists to an explicit TOML path, merging other sections.
    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        crate::config::save_scope_to(path, self)
    }
}

/// Trims and validates a trigger. None means the value cannot be stored
/// unambiguously in settings.toml or used as a prefix.
fn normalize_trigger(value: &str) -> Option<String> {
    let value = value.trim();

    if value.is_empty()
        || value.chars().count() > MAX_TRIGGER_LEN
        || value.contains('=')
        || value.chars().any(char::is_whitespace)
        || value.chars().any(char::is_control)
    {
        return None;
    }

    Some(value.to_owned())
}

fn default_excludes() -> Vec<String> {
    let mut excludes: Vec<String> = [
        "node_modules",
        ".git",
        "target",
        ".cargo",
        ".rustup",
        ".nuget",
        ".gradle",
        "appdata",
        "application data",
        "local settings",
        "onedrivetemp",
        "$recycle.bin",
        "system volume information",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();

    excludes.sort();

    excludes
}

/// Case-insensitive key used for comparisons and the index fingerprint.
fn path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn dedupe_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let keyed: Vec<(String, PathBuf)> = roots
        .into_iter()
        .map(|path| (path_key(&path), path))
        .collect();

    let mut kept: Vec<(String, PathBuf)> = Vec::new();

    for (key, path) in keyed {
        if key.is_empty() || kept.iter().any(|(parent, _)| is_within(parent, &key)) {
            continue;
        }

        // A later, broader root replaces anything it now covers.
        kept.retain(|(child, _)| !is_within(&key, child));
        kept.push((key, path));
    }

    kept.into_iter().map(|(_, path)| path).collect()
}

/// Component-aware containment check so `C:\work` does not swallow `C:\workshop`.
fn is_within(parent: &str, child: &str) -> bool {
    if parent.is_empty() {
        return false;
    }

    if child == parent {
        return true;
    }

    if parent.ends_with('\\') {
        return child.starts_with(parent);
    }

    child.starts_with(parent) && child.as_bytes().get(parent.len()) == Some(&b'\\')
}

/// Glob match with `*` as the only wildcard.
fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();

    let (mut pattern_index, mut text_index) = (0_usize, 0_usize);
    let mut star: Option<(usize, usize)> = None;

    while text_index < text.len() {
        if pattern_index < pattern.len() && pattern[pattern_index] == text[text_index] {
            pattern_index += 1;
            text_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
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

    while pattern_index < pattern.len() && pattern[pattern_index] == '*' {
        pattern_index += 1;
    }

    pattern_index == pattern.len()
}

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
    include_hidden: bool,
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
            include_hidden: scope.include_hidden,
            depth: scope.depth,
            rules,
        }
    }

    #[must_use]
    pub const fn include_hidden(&self) -> bool {
        self.include_hidden
    }

    #[must_use]
    pub const fn depth(&self) -> usize {
        self.depth
    }

    #[must_use]
    pub fn is_hidden_skipped(&self, name: &str) -> bool {
        !self.include_hidden && name.starts_with('.')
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
                    && path_text[path_text.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
            }
            CompiledRule::Glob(pattern) => {
                if name.is_ascii() {
                    glob_match_ascii(pattern.as_bytes(), name.as_bytes())
                } else {
                    glob_match(pattern, name)
                }
            }
        })
    }
}

/// Allocation-free wildcard matcher over already-lowercased ASCII bytes.
fn glob_match_ascii(pattern: &[u8], text: &[u8]) -> bool {
    let (mut pattern_index, mut text_index) = (0_usize, 0_usize);
    let mut star: Option<(usize, usize)> = None;

    while text_index < text.len() {
        if pattern_index < pattern.len() && pattern[pattern_index] == text[text_index] {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn drives() -> Vec<DriveInfo> {
        vec![
            DriveInfo {
                letter: 'C',
                kind: DriveKind::Fixed,
            },
            DriveInfo {
                letter: 'D',
                kind: DriveKind::Fixed,
            },
            DriveInfo {
                letter: 'E',
                kind: DriveKind::Removable,
            },
        ]
    }

    fn profile() -> PathBuf {
        PathBuf::from("C:\\Users\\me")
    }

    fn temp_path() -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::env::temp_dir().join(format!("pirsa-scope-{}-{unique}.toml", std::process::id()))
    }

    #[test]
    fn compiled_scope_matches_raw_exclusions() {
        let scope = SearchScope {
            exclude: vec![
                "node_modules".to_owned(),
                "*\\temp".to_owned(),
                "*.tmp".to_owned(),
            ],
            include_hidden: false,
            depth: 8,
            ..SearchScope::default()
        };
        let compiled = CompiledScope::new(&scope);

        for text in [
            "C:\\work\\node_modules",
            "C:\\work\\node_modules\\a.txt",
            "C:\\work\\temp",
            "C:\\work\\sub\\temp\\a.txt",
            "C:\\work\\a.tmp",
            "C:\\work\\notes.txt",
        ] {
            let path = Path::new(text);
            assert_eq!(
                compiled.is_excluded(path),
                scope.is_excluded(path),
                "exclusion mismatch for {text}"
            );
        }

        assert_eq!(compiled.depth(), scope.depth);
        assert_eq!(compiled.include_hidden(), scope.include_hidden);
    }
    #[test]
    fn defaults_cover_fixed_drives() {
        let scope = SearchScope::default();

        assert_eq!(scope.trigger, DEFAULT_TRIGGER);
        assert_eq!(scope.drives, DriveMode::Fixed);
        assert_eq!(scope.depth, DEFAULT_DEPTH);
        assert_eq!(
            scope.roots(&profile(), &drives()),
            vec![PathBuf::from("C:\\"), PathBuf::from("D:\\")]
        );
        assert!(scope.is_excluded(Path::new("C:\\Users\\me\\node_modules")));
        assert!(!scope.is_excluded(Path::new("C:\\Users\\me\\my.git")));
    }

    #[test]
    fn drive_modes_expand_to_roots() {
        let profile = profile();

        assert_eq!(
            SearchScope {
                drives: DriveMode::Profile,
                ..SearchScope::default()
            }
            .roots(&profile, &drives()),
            vec![profile.clone()]
        );

        let fixed = SearchScope::default().with_drives(DriveMode::Fixed);
        assert_eq!(
            fixed.roots(&profile, &drives()),
            vec![PathBuf::from("C:\\"), PathBuf::from("D:\\")]
        );

        let all = SearchScope::default().with_drives(DriveMode::All);
        assert_eq!(all.roots(&profile, &drives()).len(), 3);

        let selected = SearchScope::default().with_drives(DriveMode::Selected(vec!['D', 'E']));
        assert_eq!(
            selected.roots(&profile, &drives()),
            vec![PathBuf::from("D:\\"), PathBuf::from("E:\\")]
        );
    }

    #[test]
    fn nested_roots_are_deduplicated() {
        let scope = SearchScope {
            drives: DriveMode::Fixed,
            include: vec![PathBuf::from("C:\\Users\\me\\Projects")],
            ..SearchScope::default()
        };

        // C:\ already covers the include.
        assert_eq!(
            scope.roots(&profile(), &drives()),
            vec![PathBuf::from("C:\\"), PathBuf::from("D:\\")]
        );
    }

    #[test]
    fn includes_are_added_after_drive_roots() {
        let scope = SearchScope {
            drives: DriveMode::Profile,
            include: vec![PathBuf::from("D:\\Work")],
            ..SearchScope::default()
        };

        assert_eq!(
            scope.roots(&profile(), &drives()),
            vec![profile(), PathBuf::from("D:\\Work")]
        );
    }

    #[test]
    fn include_add_ignores_duplicates() {
        let mut scope = SearchScope::default();
        scope.add_include(PathBuf::from("D:\\Work"));
        scope.add_include(PathBuf::from("d:\\work\\"));

        assert_eq!(scope.include.len(), 1);

        scope.remove_include(Path::new("D:\\WORK"));

        assert!(scope.include.is_empty());
    }

    #[test]
    fn exclusion_rules_cover_names_globs_and_suffixes() {
        let mut scope = SearchScope {
            exclude: Vec::new(),
            ..SearchScope::default()
        };
        scope.add_exclude("node_modules");
        scope.add_exclude("temp*");
        scope.add_exclude("*\\bin");

        assert!(scope.is_excluded(Path::new("C:\\work\\node_modules")));
        assert!(scope.is_excluded(Path::new("C:\\work\\temporary")));
        assert!(scope.is_excluded(Path::new("D:\\repo\\bin")));
        assert!(!scope.is_excluded(Path::new("D:\\repo\\binary")));
        assert!(!scope.is_excluded(Path::new("D:\\repo\\src")));
    }

    #[test]
    fn hidden_entries_are_skipped_unless_requested() {
        let scope = SearchScope::default();
        assert!(scope.is_hidden_skipped(".config"));

        let scope = SearchScope {
            include_hidden: true,
            ..SearchScope::default()
        };
        assert!(!scope.is_hidden_skipped(".config"));
    }

    #[test]
    fn round_trip_preserves_every_field() {
        let mut scope = SearchScope::default().with_drives(DriveMode::Selected(vec!['C', 'D']));
        scope.trigger = ">>".to_owned();
        scope.include.push(PathBuf::from("D:\\Work"));
        scope.add_exclude("*.bak");
        scope.set_depth(9);
        scope.include_hidden = true;
        scope.frecency_half_life_days = 45.0;
        scope.frecency_boost = 0.75;
        scope.empty_query_top_n = 30;

        let path = temp_path();
        scope.save_to(&path).unwrap();
        let parsed = SearchScope::load_from(&path);

        assert_eq!(parsed, scope);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn trigger_validation_accepts_short_tokens() {
        let mut scope = SearchScope::default();

        assert_eq!(scope.trigger, DEFAULT_TRIGGER);
        assert!(scope.set_trigger(">"));
        assert_eq!(scope.trigger, ">");
        assert!(scope.set_trigger("  ::  "));
        assert_eq!(scope.trigger, "::");
        assert!(scope.set_trigger("🚀"));
        assert_eq!(scope.trigger, "🚀");

        assert!(!scope.set_trigger(""));
        assert!(!scope.set_trigger("   "));
        assert!(!scope.set_trigger("two words"));
        assert!(!scope.set_trigger("a=b"));
        assert!(!scope.set_trigger("123456789"));
        assert_eq!(scope.trigger, "🚀");
    }

    #[test]
    fn depth_is_clamped() {
        let mut scope = SearchScope::default();
        scope.set_depth(0);
        assert_eq!(scope.depth, MIN_DEPTH);

        scope.set_depth(999);
        assert_eq!(scope.depth, MAX_DEPTH);
    }

    #[test]
    fn fingerprint_changes_with_the_scope() {
        let base = SearchScope::default();

        let mut deeper = base.clone();
        deeper.set_depth(base.depth + 1);

        let mut excluded = base.clone();
        excluded.add_exclude("scratch");

        let mut driven = base.clone();
        driven.drives = DriveMode::Profile;

        assert_ne!(base.fingerprint(), deeper.fingerprint());
        assert_ne!(base.fingerprint(), excluded.fingerprint());
        assert_ne!(base.fingerprint(), driven.fingerprint());
        assert_eq!(base.fingerprint(), SearchScope::default().fingerprint());
    }

    #[test]
    fn glob_matching_handles_stars() {
        assert!(glob_match("temp*", "temporary"));
        assert!(glob_match("*cache*", "mycacheold"));
        assert!(glob_match("a*b*c", "axxbyyc"));
        assert!(!glob_match("temp*", "attempt"));
        assert!(!glob_match("a*b", "abx"));
    }

    #[test]
    fn drive_summaries_are_human_readable() {
        let details = DriveDetails {
            info: DriveInfo {
                letter: 'C',
                kind: DriveKind::Fixed,
            },
            label: "System".to_owned(),
            free_bytes: 100 * 1024 * 1024 * 1024,
            total_bytes: 500 * 1024 * 1024 * 1024,
        };

        let summary = details.summary();

        assert!(summary.starts_with("C:"));
        assert!(summary.contains("System"));
        assert!(summary.contains("100 GB free"));

        let unlabelled = DriveDetails {
            label: String::new(),
            ..details
        };

        assert_eq!(unlabelled.summary(), "C: · 100 GB free");
    }
}

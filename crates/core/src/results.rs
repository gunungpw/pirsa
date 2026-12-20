//! The launcher's result list.
//!
//! App queries rank the Start Menu index; file-mode queries build their rows
//! from the file index, in ranked order; clipboard mode lists the captured
//! history. Each row indexes the matching list.

/// One row of the launcher's result list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultRow {
    /// Index into the indexed app list.
    App(usize),
    /// Index into the current file-index matches.
    File(usize),
    /// Index into the clipboard history.
    Clipboard(usize),
    /// Index into the filtered Unicode symbol matches.
    Unicode(usize),
}

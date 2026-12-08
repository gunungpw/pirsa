//! Query tokenization shared with the Tantivy indexes.

/// Splits text the way Tantivy's default tokenizer does: on any
/// non-alphanumeric character, dropping empty pieces.
///
/// The index lowercases tokens, so callers lowercase the text first.
#[must_use]
pub fn words(text: &str) -> Vec<&str> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_like_the_default_tokenizer() {
        assert_eq!(words("watcher-probe.txt"), ["watcher", "probe", "txt"]);
        assert_eq!(words("  OpenCode (Rune) "), ["OpenCode", "Rune"]);
        assert!(words("---").is_empty());
    }
}

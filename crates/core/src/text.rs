//! Query tokenization shared with the in-memory search index.

pub use pirsa_search::words;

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

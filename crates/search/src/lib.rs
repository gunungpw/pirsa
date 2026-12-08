//! Small in-memory text index used by app and file search.
//!
//! The launcher keeps every searchable name in memory, so this crate provides
//! just enough matching to replace a full search engine: tokenization, exact,
//! prefix and one-edit fuzzy lookups, and multi-word intersection.

use std::collections::{BTreeMap, Bound, HashMap, HashSet};

/// A stable slot in the caller's item array.
pub type Slot = u32;

/// Splits text the way the launcher always has: on any non-alphanumeric
/// character, dropping empty pieces. Callers lowercase before indexing.
#[must_use]
pub fn words(text: &str) -> Vec<&str> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect()
}

/// One matching item and its text score.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub slot: Slot,
    pub score: u32,
}

/// An inverted index over item names or paths.
#[derive(Debug, Default)]
pub struct TextIndex {
    tokens: Vec<Box<str>>,
    token_ids: BTreeMap<Box<str>, u32>,
    postings: Vec<Vec<Slot>>,
    item_tokens: Vec<Option<Box<[u32]>>>,
    live: usize,
}

impl TextIndex {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn live_len(&self) -> usize {
        self.live
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    fn ensure_slot(&mut self, slot: Slot) {
        let needed = slot as usize + 1;
        if self.item_tokens.len() < needed {
            self.item_tokens.resize(needed, None);
        }
    }

    /// Indexes one item. Replacing an existing slot removes its old tokens.
    pub fn insert(&mut self, slot: Slot, text: &str) {
        self.ensure_slot(slot);

        if self.item_tokens[slot as usize].is_some() {
            self.remove(slot);
        }

        let mut ids: Vec<u32> = Vec::new();
        let lowered = text.to_lowercase();

        for word in words(&lowered) {
            let id = if let Some(&id) = self.token_ids.get(word) {
                id
            } else {
                let id = self.tokens.len() as u32;
                let token: Box<str> = word.into();
                self.tokens.push(token.clone());
                self.token_ids.insert(token, id);
                self.postings.push(Vec::new());
                id
            };

            if !ids.contains(&id) {
                ids.push(id);
            }
        }

        for &id in &ids {
            self.postings[id as usize].push(slot);
        }

        self.item_tokens[slot as usize] = Some(ids.into_boxed_slice());
        self.live += 1;
    }

    /// Removes one item from the index.
    pub fn remove(&mut self, slot: Slot) {
        let Some(tokens) = self
            .item_tokens
            .get_mut(slot as usize)
            .and_then(Option::take)
        else {
            return;
        };

        for id in &tokens {
            let postings = &mut self.postings[*id as usize];
            if let Some(position) = postings.iter().position(|candidate| *candidate == slot) {
                let _ = postings.swap_remove(position);
            }
        }

        self.live = self.live.saturating_sub(1);
    }

    fn is_live(&self, slot: Slot) -> bool {
        self.item_tokens
            .get(slot as usize)
            .is_some_and(Option::is_some)
    }

    /// Finds items where every query word matches. A word matches an exact
    /// token, a token prefix, or a token within one edit.
    #[must_use]
    pub fn search(&self, needle: &str, max_candidates: usize) -> Vec<Candidate> {
        let lowered = needle.to_lowercase();
        let words = words(&lowered);

        if words.is_empty() || max_candidates == 0 {
            return Vec::new();
        }

        let mut accumulated: Option<HashMap<Slot, u32>> = None;

        for word in words {
            let mut scores: HashMap<Slot, u32> = HashMap::new();
            self.score_exact(word, &mut scores);
            self.score_prefix(word, &mut scores, max_candidates);
            self.score_fuzzy(word, &mut scores);

            if scores.is_empty() {
                return Vec::new();
            }

            match &mut accumulated {
                None => accumulated = Some(scores),
                Some(accumulated) => {
                    accumulated.retain(|slot, total| match scores.get(slot) {
                        Some(score) => {
                            *total = total.saturating_add(*score);
                            true
                        }
                        None => false,
                    });
                }
            }

            if accumulated.as_ref().is_some_and(HashMap::is_empty) {
                return Vec::new();
            }
        }

        let mut candidates: Vec<Candidate> = accumulated
            .unwrap_or_default()
            .into_iter()
            .map(|(slot, score)| Candidate { slot, score })
            .collect();

        candidates.sort_unstable_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.slot.cmp(&right.slot))
        });
        candidates.truncate(max_candidates);

        candidates
    }

    fn score_exact(&self, word: &str, scores: &mut HashMap<Slot, u32>) {
        let Some(&id) = self.token_ids.get(word) else {
            return;
        };

        for &slot in &self.postings[id as usize] {
            if self.is_live(slot) {
                scores
                    .entry(slot)
                    .and_modify(|score| *score = (*score).max(3))
                    .or_insert(3);
            }
        }
    }

    fn score_prefix(&self, word: &str, scores: &mut HashMap<Slot, u32>, limit: usize) {
        for (token, &id) in self
            .token_ids
            .range::<str, _>((Bound::Included(word), Bound::Unbounded))
        {
            if !token.starts_with(word) {
                break;
            }

            for &slot in &self.postings[id as usize] {
                if self.is_live(slot) {
                    scores
                        .entry(slot)
                        .and_modify(|score| *score = (*score).max(2))
                        .or_insert(2);
                }
            }

            if scores.len() >= limit {
                break;
            }
        }
    }

    fn score_fuzzy(&self, word: &str, scores: &mut HashMap<Slot, u32>) {
        let mut looked_up = HashSet::new();

        for variant in fuzzy_variants(word) {
            if !looked_up.insert(variant.clone()) {
                continue;
            }

            if let Some(&id) = self.token_ids.get(variant.as_str()) {
                for &slot in &self.postings[id as usize] {
                    if self.is_live(slot) {
                        scores
                            .entry(slot)
                            .and_modify(|score| *score = (*score).max(1))
                            .or_insert(1);
                    }
                }
            }
        }

        if !word.is_ascii() {
            for (token, &id) in &self.token_ids {
                if token.len().abs_diff(word.len()) <= 1 && within_one_edit(word, token) {
                    for &slot in &self.postings[id as usize] {
                        if self.is_live(slot) {
                            scores
                                .entry(slot)
                                .and_modify(|score| *score = (*score).max(1))
                                .or_insert(1);
                        }
                    }
                }
            }
        }
    }
}

fn fuzzy_variants(word: &str) -> Vec<String> {
    const EXTRA: &str = "abcdefghijklmnopqrstuvwxyz0123456789";

    if word.len() > 32 || !word.is_ascii() {
        return Vec::new();
    }

    let characters: Vec<char> = word.chars().collect();
    let mut variants = Vec::new();

    for index in 0..characters.len() {
        let mut deletion = characters.clone();
        let _ = deletion.remove(index);
        variants.push(deletion.iter().collect());

        if index + 1 < characters.len() {
            let mut swapped = characters.clone();
            swapped.swap(index, index + 1);
            variants.push(swapped.iter().collect());
        }

        for extra in EXTRA.chars() {
            let mut substitution = characters.clone();
            substitution[index] = extra;
            variants.push(substitution.iter().collect());

            let mut insertion = characters.clone();
            insertion.insert(index, extra);
            variants.push(insertion.iter().collect());
        }
    }

    for extra in EXTRA.chars() {
        let mut appended = characters.clone();
        appended.push(extra);
        variants.push(appended.iter().collect());
    }

    variants
}

fn within_one_edit(left: &str, right: &str) -> bool {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();

    match left.len().cmp(&right.len()) {
        std::cmp::Ordering::Equal => left.iter().zip(&right).filter(|(a, b)| a != b).count() <= 1,
        std::cmp::Ordering::Greater => equal_with_one_insertion(&left, &right),
        std::cmp::Ordering::Less => equal_with_one_insertion(&right, &left),
    }
}

// Whether removing one character from the longer slice yields the shorter one.
fn equal_with_one_insertion(longer: &[char], shorter: &[char]) -> bool {
    let mut left = 0;
    let mut right = 0;
    let mut skipped = false;

    while left < longer.len() && right < shorter.len() {
        if longer[left] == shorter[right] {
            left += 1;
            right += 1;
        } else if skipped {
            return false;
        } else {
            skipped = true;
            left += 1;
        }
    }

    true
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

    #[test]
    fn exact_prefix_and_fuzzy_match() {
        let mut index = TextIndex::new();
        index.insert(0, "reports 2025");
        index.insert(1, "alpha.txt");
        index.insert(2, "bravo.txt");

        let exact = index.search("reports", 10);
        assert_eq!(exact[0].slot, 0);

        let prefix = index.search("rep", 10);
        assert!(prefix.iter().any(|candidate| candidate.slot == 0));

        let fuzzy = index.search("reprts", 10);
        assert!(fuzzy.iter().any(|candidate| candidate.slot == 0));
    }

    #[test]
    fn all_words_must_match() {
        let mut index = TextIndex::new();
        index.insert(0, "annual report");
        index.insert(1, "annual summary");

        assert_eq!(index.search("annual report", 10).len(), 1);
        assert!(index.search("annual missing", 10).is_empty());
    }

    #[test]
    fn removal_stops_matches() {
        let mut index = TextIndex::new();
        index.insert(0, "notes.txt");
        index.remove(0);
        assert!(index.search("notes", 10).is_empty());
        assert_eq!(index.live_len(), 0);
    }

    #[test]
    fn replacing_a_slot_updates_tokens() {
        let mut index = TextIndex::new();
        index.insert(0, "alpha.txt");
        index.insert(0, "beta.txt");
        assert!(index.search("alpha", 10).is_empty());
        assert_eq!(index.search("beta", 10)[0].slot, 0);
        assert_eq!(index.live_len(), 1);
    }
}

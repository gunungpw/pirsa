//! Small in-memory text index used by app and file search.
//!
//! The launcher keeps every searchable name in memory, so this crate provides
//! just enough matching to replace a full search engine: tokenization, exact,
//! prefix, substring and one-edit fuzzy lookups, and multi-word intersection.

use std::borrow::Cow;
use std::collections::{BTreeMap, Bound, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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
    tokens: Vec<Arc<str>>,
    token_ids: BTreeMap<Arc<str>, u32>,
    postings: Vec<Vec<(Slot, u32)>>,
    /// Token ids per character trigram, for substring lookups: a token
    /// containing the query contains every query trigram, so checking the
    /// rarest trigram's list (then verifying with `contains`) replaces a
    /// whole-vocabulary scan. Tokens are never removed from the vocabulary,
    /// matching `tokens`/`postings`; stale slots are filtered by generation.
    trigrams: HashMap<[char; 3], Vec<u32>>,
    item_tokens: Vec<Option<Box<[u32]>>>,
    generations: Vec<u32>,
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
            self.generations.resize(needed, 0);
        }
    }

    fn generation(&self, slot: Slot) -> u32 {
        self.generations.get(slot as usize).copied().unwrap_or(0)
    }

    /// Returns the id for `word`, registering the token (and its trigrams)
    /// on first sight.
    fn token_id(&mut self, word: &str) -> u32 {
        if let Some(&id) = self.token_ids.get(word) {
            return id;
        }

        let id = self.tokens.len() as u32;
        let token: Arc<str> = Arc::from(word);
        self.tokens.push(Arc::clone(&token));
        self.token_ids.insert(token, id);
        self.postings.push(Vec::new());

        let chars: Vec<char> = word.chars().collect();
        if chars.len() >= 3 {
            let mut seen: Vec<[char; 3]> = Vec::new();
            for window in chars.windows(3) {
                let trigram = [window[0], window[1], window[2]];
                if !seen.contains(&trigram) {
                    seen.push(trigram);
                    self.trigrams.entry(trigram).or_default().push(id);
                }
            }
        }

        id
    }

    /// Indexes one item. Replacing an existing slot removes its old tokens.
    pub fn insert(&mut self, slot: Slot, text: &str) {
        let lowered = text.to_lowercase();
        self.insert_inner(slot, &lowered, text);
    }

    /// Indexes one item whose text is already lowercase (for example a
    /// normalized path key), avoiding a second lowercase copy. Replacing an
    /// existing slot removes its old tokens.
    pub fn insert_lowercased(&mut self, slot: Slot, text: &str) {
        self.insert_inner(slot, text, text);
    }

    /// Like [`Self::insert`], but takes the lowercase form the caller
    /// already computed (and keeps for match-tier scoring) instead of
    /// lowercasing `text` a second time. `lowered_text` must be
    /// `text.to_lowercase()`; the acronym token is still derived from
    /// `text`, exactly as in [`Self::insert`].
    pub fn insert_with_lowercase(&mut self, slot: Slot, text: &str, lowered_text: &str) {
        self.insert_inner(slot, lowered_text, text);
    }

    fn insert_inner(&mut self, slot: Slot, lowered: &str, acronym_text: &str) {
        self.ensure_slot(slot);

        if self.item_tokens[slot as usize].is_some() {
            self.remove(slot);
        }

        let mut ids: Vec<u32> = Vec::new();

        for word in lowered
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
        {
            let id = self.token_id(word);

            if !ids.contains(&id) {
                ids.push(id);
            }
        }

        // Acronym token: the first letter of each word, so "Visual Studio
        // Code" also matches the query "vsc". Single-word items would only
        // reproduce their own first letter, which prefix matching covers.
        let acronym: String = acronym_text
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .filter_map(|word| word.chars().next())
            .flat_map(char::to_lowercase)
            .collect();

        if acronym.chars().count() >= 2
            && !ids
                .iter()
                .any(|&id| self.tokens[id as usize].as_ref() == acronym)
        {
            let id = self.token_id(&acronym);

            if !ids.contains(&id) {
                ids.push(id);
            }
        }

        let generation = self.generation(slot);
        for &id in &ids {
            self.postings[id as usize].push((slot, generation));
        }

        self.item_tokens[slot as usize] = Some(ids.into_boxed_slice());
        self.live += 1;
    }

    /// Removes one item from the index.
    ///
    /// Removal is lazy: the slot's generation is bumped so its stale
    /// postings stop matching, instead of scanning every posting list to
    /// excise the slot. Stale entries are dropped when the caller rebuilds
    /// the index (snapshot compaction does this periodically).
    pub fn remove(&mut self, slot: Slot) {
        let was_present = self
            .item_tokens
            .get_mut(slot as usize)
            .and_then(Option::take)
            .is_some();

        if !was_present {
            return;
        }

        if let Some(generation) = self.generations.get_mut(slot as usize) {
            *generation = generation.wrapping_add(1);
        }
        self.live = self.live.saturating_sub(1);
    }

    fn is_live(&self, slot: Slot, generation: u32) -> bool {
        self.generation(slot) == generation
            && self
                .item_tokens
                .get(slot as usize)
                .is_some_and(Option::is_some)
    }

    fn cancelled(cancel: Option<&AtomicBool>) -> bool {
        cancel.is_some_and(|flag| flag.load(Ordering::Relaxed))
    }

    /// Finds items where every query word matches. A word matches an exact
    /// token, a token prefix, a token containing it, or a token within one
    /// edit.
    #[must_use]
    pub fn search(&self, needle: &str, max_candidates: usize) -> Vec<Candidate> {
        self.search_with_cancel(needle, max_candidates, None)
    }

    /// Like [`Self::search`], but returns promptly (with no candidates) when
    /// `cancel` is set, so a superseded keystroke stops paying for the
    /// exact/prefix/fuzzy phases.
    #[must_use]
    pub fn search_with_cancel(
        &self,
        needle: &str,
        max_candidates: usize,
        cancel: Option<&AtomicBool>,
    ) -> Vec<Candidate> {
        // Callers often pass an already-lowercased needle; avoid allocating
        // a second copy in that common case.
        let lowered: Cow<'_, str> = if needle.chars().any(char::is_uppercase) {
            Cow::Owned(needle.to_lowercase())
        } else {
            Cow::Borrowed(needle)
        };
        let words = words(&lowered);

        if words.is_empty() || max_candidates == 0 {
            return Vec::new();
        }

        let mut accumulated: Option<HashMap<Slot, u32>> = None;
        let single_word = words.len() == 1;

        for word in words {
            if Self::cancelled(cancel) {
                return Vec::new();
            }

            let mut scores: HashMap<Slot, u32> = HashMap::new();
            if self.score_exact(word, &mut scores, max_candidates, cancel)
                || self.score_prefix(word, &mut scores, max_candidates, cancel)
            {
                return Vec::new();
            }

            // Single-word queries whose exact/prefix phases already filled
            // the candidate cap cannot be changed by the score-1 phases:
            // substring/fuzzy only add new slots at score 1 (or leave
            // existing scores untouched), all ranking below the kept
            // capful of score>=2 slots, so the top-K result is identical
            // with or without them — skipping saves a whole-vocabulary
            // scan per keystroke on common tokens. Multi-word queries
            // keep the full phases: a score-1 hit on one word can still
            // win the summed-score intersection.
            let saturated = single_word && scores.len() >= max_candidates;
            if !saturated
                && (self.score_substring(word, &mut scores, max_candidates, cancel)
                    || self.score_fuzzy(word, &mut scores, cancel))
            {
                return Vec::new();
            }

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

        let order = |left: &Candidate, right: &Candidate| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.slot.cmp(&right.slot))
        };
        if candidates.len() > max_candidates {
            // Keep only the top `max_candidates` before sorting them;
            // common tokens can accumulate far more candidates than needed.
            candidates.select_nth_unstable_by(max_candidates, order);
            candidates.truncate(max_candidates);
        }
        candidates.sort_unstable_by(order);

        candidates
    }

    /// Scores exact matches. Returns true when the search was cancelled.
    fn score_exact(
        &self,
        word: &str,
        scores: &mut HashMap<Slot, u32>,
        limit: usize,
        cancel: Option<&AtomicBool>,
    ) -> bool {
        let Some(&id) = self.token_ids.get(word) else {
            return false;
        };

        for (position, &(slot, generation)) in self.postings[id as usize].iter().enumerate() {
            if position % 1024 == 0 && Self::cancelled(cancel) {
                return true;
            }
            if self.is_live(slot, generation) {
                scores
                    .entry(slot)
                    .and_modify(|score| *score = (*score).max(3))
                    .or_insert(3);

                if scores.len() >= limit {
                    break;
                }
            }
        }
        false
    }

    /// Scores prefix matches. Returns true when the search was cancelled.
    fn score_prefix(
        &self,
        word: &str,
        scores: &mut HashMap<Slot, u32>,
        limit: usize,
        cancel: Option<&AtomicBool>,
    ) -> bool {
        for (token, &id) in self
            .token_ids
            .range::<str, _>((Bound::Included(word), Bound::Unbounded))
        {
            if !token.starts_with(word) {
                break;
            }
            if Self::cancelled(cancel) {
                return true;
            }

            for &(slot, generation) in &self.postings[id as usize] {
                if self.is_live(slot, generation) {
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
        false
    }

    /// Scores tokens that contain the word without starting with it, such as
    /// "slinger" inside "taskslinger". Returns true when cancelled.
    ///
    /// Words of three or more characters go through the trigram index: any
    /// token containing the word appears in every query trigram's posting
    /// list, so the rarest list plus a `contains` check suffices. Two
    /// characters have no trigrams and fall back to a vocabulary scan;
    /// single characters skip the phase entirely (they match broadly either
    /// way and the prefix phase already covers their hits).
    fn score_substring(
        &self,
        word: &str,
        scores: &mut HashMap<Slot, u32>,
        limit: usize,
        cancel: Option<&AtomicBool>,
    ) -> bool {
        let word_chars: Vec<char> = word.chars().collect();
        if word_chars.len() < 2 {
            return false;
        }

        if word_chars.len() >= 3 {
            let rarest = word_chars
                .windows(3)
                .filter_map(|window| self.trigrams.get(&[window[0], window[1], window[2]]))
                .min_by_key(|ids| ids.len());

            let Some(ids) = rarest else {
                return false;
            };

            for (position, &id) in ids.iter().enumerate() {
                if position % 1024 == 0 && Self::cancelled(cancel) {
                    return true;
                }
                let token = &self.tokens[id as usize];
                // Exact and prefix hits were already scored higher above.
                if token.starts_with(word) || !token.contains(word) {
                    continue;
                }

                for &(slot, generation) in &self.postings[id as usize] {
                    if self.is_live(slot, generation) {
                        scores.entry(slot).or_insert(1);
                    }
                }

                if scores.len() >= limit {
                    break;
                }
            }
            return false;
        }

        for (position, (token, &id)) in self.token_ids.iter().enumerate() {
            if position % 1024 == 0 && Self::cancelled(cancel) {
                return true;
            }
            // Exact and prefix hits were already scored higher above.
            if token.starts_with(word) || !token.contains(word) {
                continue;
            }

            for &(slot, generation) in &self.postings[id as usize] {
                if self.is_live(slot, generation) {
                    scores.entry(slot).or_insert(1);
                }
            }

            if scores.len() >= limit {
                break;
            }
        }
        false
    }
    /// Scores one-edit matches. Returns true when the search was cancelled.
    fn score_fuzzy(
        &self,
        word: &str,
        scores: &mut HashMap<Slot, u32>,
        cancel: Option<&AtomicBool>,
    ) -> bool {
        if word.is_ascii() {
            if word.len() > 32 {
                return false;
            }

            // Variants are generated into one reused buffer and looked up by
            // token id, so a keystroke allocates no variant strings. Token
            // ids are deduped instead of the (far more numerous) variants.
            let mut seen_ids: HashSet<u32> = HashSet::new();
            let mut cancelled = false;
            for_each_ascii_variant(word.as_bytes(), &mut |variant| {
                if Self::cancelled(cancel) {
                    cancelled = true;
                    return false;
                }
                if let Some(&id) = self.token_ids.get(variant)
                    && seen_ids.insert(id)
                {
                    for &(slot, generation) in &self.postings[id as usize] {
                        if self.is_live(slot, generation) {
                            scores
                                .entry(slot)
                                .and_modify(|score| *score = (*score).max(1))
                                .or_insert(1);
                        }
                    }
                }
                true
            });
            return cancelled;
        }

        // Non-ASCII words get no variant expansion; compare against the
        // vocabulary directly, without allocating per token.
        let query: Vec<char> = word.chars().collect();
        for (token, &id) in &self.token_ids {
            if Self::cancelled(cancel) {
                return true;
            }
            // One edit can change the byte length by more than one
            // (inserting a multibyte char), so guard on char counts,
            // matching `within_one_edit`'s own comparison.
            if token.chars().count().abs_diff(query.len()) <= 1 && within_one_edit(&query, token) {
                for &(slot, generation) in &self.postings[id as usize] {
                    if self.is_live(slot, generation) {
                        scores
                            .entry(slot)
                            .and_modify(|score| *score = (*score).max(1))
                            .or_insert(1);
                    }
                }
            }
        }
        false
    }
}

const EXTRA_BYTES: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

/// Calls visit for every one-edit variant of an ASCII word (deletions,
/// swaps, substitutions, insertions, appends), reusing one buffer instead
/// of allocating a String per variant. Stops early when visit returns
/// false. The word and alphabet are ASCII, so every buffer is valid UTF-8.
fn for_each_ascii_variant(word: &[u8], visit: &mut dyn FnMut(&str) -> bool) {
    let mut buffer: Vec<u8> = Vec::with_capacity(word.len() + 1);

    for index in 0..word.len() {
        buffer.clear();
        buffer.extend_from_slice(&word[..index]);
        buffer.extend_from_slice(&word[index + 1..]);
        if !visit(std::str::from_utf8(&buffer).unwrap_or_default()) {
            return;
        }

        if index + 1 < word.len() {
            buffer.clear();
            buffer.extend_from_slice(&word[..index]);
            buffer.push(word[index + 1]);
            buffer.push(word[index]);
            buffer.extend_from_slice(&word[index + 2..]);
            if !visit(std::str::from_utf8(&buffer).unwrap_or_default()) {
                return;
            }
        }

        for &extra in EXTRA_BYTES {
            // Substituting a character with itself reproduces the word,
            // which the exact phase already scored higher.
            if extra != word[index] {
                buffer.clear();
                buffer.extend_from_slice(&word[..index]);
                buffer.push(extra);
                buffer.extend_from_slice(&word[index + 1..]);
                if !visit(std::str::from_utf8(&buffer).unwrap_or_default()) {
                    return;
                }
            }

            buffer.clear();
            buffer.extend_from_slice(&word[..index]);
            buffer.push(extra);
            buffer.extend_from_slice(&word[index..]);
            if !visit(std::str::from_utf8(&buffer).unwrap_or_default()) {
                return;
            }
        }
    }

    for &extra in EXTRA_BYTES {
        buffer.clear();
        buffer.extend_from_slice(word);
        buffer.push(extra);
        if !visit(std::str::from_utf8(&buffer).unwrap_or_default()) {
            return;
        }
    }
}

fn within_one_edit(query: &[char], token: &str) -> bool {
    let token_len = token.chars().count();

    match query.len().cmp(&token_len) {
        std::cmp::Ordering::Equal => {
            // Zero or one substitution, or one adjacent transposition
            // (matching the ASCII variant generator's swap case).
            let token_chars: Vec<char> = token.chars().collect();
            let mut first_mismatch: Option<usize> = None;
            let mut mismatches = 0;

            for (index, (query_char, token_char)) in query.iter().zip(&token_chars).enumerate() {
                if query_char == token_char {
                    continue;
                }
                mismatches += 1;
                match (first_mismatch, mismatches) {
                    (None, 1) => first_mismatch = Some(index),
                    (Some(first), 2) => {
                        return first + 1 == index
                            && query[first] == token_chars[index]
                            && query[index] == token_chars[first];
                    }
                    _ => return false,
                }
            }

            true
        }
        std::cmp::Ordering::Greater => {
            equal_with_one_insertion(query.iter().copied(), token.chars())
        }
        std::cmp::Ordering::Less => equal_with_one_insertion(token.chars(), query.iter().copied()),
    }
}

// Whether removing one character from the longer sequence yields the shorter one.
fn equal_with_one_insertion(
    longer: impl Iterator<Item = char>,
    shorter: impl Iterator<Item = char>,
) -> bool {
    let mut longer = longer.peekable();
    let mut shorter = shorter.peekable();
    let mut skipped = false;

    while longer.peek().is_some() && shorter.peek().is_some() {
        if longer.peek() == shorter.peek() {
            longer.next();
            shorter.next();
        } else if skipped {
            return false;
        } else {
            skipped = true;
            longer.next();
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
    fn non_ascii_fuzzy_match_handles_transposition() {
        let mut index = TextIndex::new();
        index.insert(0, "café");

        // `caéf` swaps the last two chars of `café` (one transposition).
        let hits = index.search("caéf", 10);
        assert!(hits.iter().any(|candidate| candidate.slot == 0));
    }

    #[test]
    fn non_ascii_fuzzy_match_ignores_byte_length() {
        let mut index = TextIndex::new();
        index.insert(0, "résumé");

        // Deleting `é` is one edit but a two-byte difference; the old
        // byte-length guard skipped this token before the char check.
        let hits = index.search("rsumé", 10);
        assert!(hits.iter().any(|candidate| candidate.slot == 0));
    }

    #[test]
    fn substring_matches_inside_a_token() {
        let mut index = TextIndex::new();
        index.insert(0, "TaskSlinger");
        index.insert(1, "Calculator");

        let hits = index.search("slinger", 10);
        assert!(
            hits.iter().any(|candidate| candidate.slot == 0),
            "a query inside one token should still find the item"
        );

        let hits = index.search("linger", 10);
        assert!(hits.iter().any(|candidate| candidate.slot == 0));

        let hits = index.search("task slinger", 10);
        assert!(hits.iter().any(|candidate| candidate.slot == 0));
    }

    #[test]
    fn two_character_substring_still_matches() {
        let mut index = TextIndex::new();
        index.insert(0, "TaskSlinger");
        index.insert(1, "Calculator");

        // Two characters have no trigrams; the vocabulary-scan fallback
        // must still find the inside-of-token hit.
        let hits = index.search("li", 10);
        assert!(hits.iter().any(|candidate| candidate.slot == 0));
    }

    #[test]
    fn substring_lookup_ignores_removed_and_absent() {
        let mut index = TextIndex::new();
        index.insert(0, "TaskSlinger");
        index.remove(0);

        assert!(index.search("slinger", 10).is_empty());
        assert!(index.search("zzzz", 10).is_empty());
    }

    #[test]
    fn saturated_single_word_keeps_only_exact_and_prefix_hits() {
        let mut index = TextIndex::new();
        index.insert(0, "alpha one");
        index.insert(1, "alpha two");
        index.insert(2, "xalpha three");

        // Cap of 2 is already filled by the two exact hits, so the
        // substring-only hit (score 1) cannot enter the result either way.
        let hits = index.search("alpha", 2);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|candidate| candidate.score >= 3));
        assert!(!hits.iter().any(|candidate| candidate.slot == 2));

        // With room to spare, the substring hit still shows up.
        let hits = index.search("alpha", 10);
        assert!(hits.iter().any(|candidate| candidate.slot == 2));
    }
    #[test]
    fn acronym_token_matches_initials() {
        let mut index = TextIndex::new();
        index.insert(0, "Visual Studio Code");
        index.insert(1, "Calculator");

        let hits = index.search("vsc", 10);
        assert!(
            hits.iter().any(|candidate| candidate.slot == 0),
            "the initials of a multi-word name should match as a token"
        );
    }

    #[test]
    fn insert_with_lowercase_matches_insert() {
        let mut index = TextIndex::new();
        index.insert_with_lowercase(0, "Visual Studio Code", "visual studio code");

        let acronym = index.search("vsc", 10);
        assert!(acronym.iter().any(|candidate| candidate.slot == 0));
        let word = index.search("visual", 10);
        assert!(word.iter().any(|candidate| candidate.slot == 0));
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
    fn cancelled_search_returns_no_candidates() {
        let mut index = TextIndex::new();
        index.insert(0, "reports 2025");

        let cancel = AtomicBool::new(true);
        assert!(
            index
                .search_with_cancel("reports", 10, Some(&cancel))
                .is_empty()
        );
        assert!(!index.search("reports", 10).is_empty());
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

    #[test]
    fn exact_matches_stop_at_the_candidate_limit() {
        let mut index = TextIndex::new();
        for slot in 0..200 {
            index.insert(slot, &format!("shared {slot}"));
        }

        assert!(index.search("shared", 10).len() <= 10);
        assert_eq!(index.search("shared", 1).len(), 1);
    }
}

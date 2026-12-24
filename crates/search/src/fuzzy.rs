//! One-edit matching helpers for the text index: ASCII variant
//! generation and Unicode-tolerant edit distance.

const EXTRA_BYTES: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

/// Calls visit for every one-edit variant of an ASCII word (deletions,
/// swaps, substitutions, insertions, appends), reusing one buffer instead
/// of allocating a String per variant. Stops early when visit returns
/// false. The word and alphabet are ASCII, so every buffer is valid UTF-8.
pub(super) fn for_each_ascii_variant(word: &[u8], visit: &mut dyn FnMut(&str) -> bool) {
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

pub(super) fn within_one_edit(query: &[char], token: &str) -> bool {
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

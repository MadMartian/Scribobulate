//! Where words begin and end in plain text — the one rule a table cell's double-click
//! selection, the status bar's word count and the spell checker (`crate::spell`) share.
//!
//! A word is a run of letters and digits. An apostrophe or hyphen between two of them
//! stays inside the word, so `don't` and `well-known` are one word each, as a reader
//! expects (GTK4Rs/AP-162). So does a mark on the letter before it, or a character that
//! only shapes the letters around it: `é` typed as `e` and an accent, the vowel signs of
//! Hindi, the zero-width non-joiner of Persian. Everything else separates words, the
//! underscore included, and so do the same characters holding an emoji together: `snake_case` is two words, as `snake case` is. Pango's own word attributes
//! (`pango_layout_get_log_attrs`) have no Rust binding, which is why this exists.
//!
//! Find's whole-word option is deliberately NOT this rule: it must agree with the
//! editor's search engine, whose `\b` counts `_` as a word character
//! (`window::find::matcher`).

/// How many marks on one letter are followed back to it. Real text stacks a few; the bound
/// keeps a run of thousands from being walked once for each of them.
pub(crate) const MAX_MARKS: usize = 32;

/// Whether the character at `i` belongs to a word.
pub(crate) fn is_word_char_at(chars: &[char], i: usize) -> bool {
    let c = chars[i];
    // Marks count only on a letter or digit: an emoji is held together by the same ones.
    let after_word = || {
        let mut before = chars[..i].iter().rev().take(MAX_MARKS + 1);
        before
            .find(|c| !is_attached(**c))
            .is_some_and(|c| c.is_alphanumeric())
    };
    c.is_alphanumeric()
        || (is_joiner(c) && after_word() && chars.get(i + 1).is_some_and(|n| n.is_alphanumeric()))
        || (is_attached(c) && after_word())
}

/// Whether `c` joins two letters into one word and is nothing without them.
pub(crate) fn is_joiner(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '-')
}

/// Whether `c` belongs to the letter before it: a combining mark, or one of the invisible
/// characters that say how or where letters join (soft hyphen, zero-width non-joiner and
/// joiner).
pub(crate) fn is_attached(c: char) -> bool {
    use glib::Unichar;
    use glib::UnicodeType::{EnclosingMark, NonSpacingMark, SpacingMark};
    !c.is_ascii()
        && (matches!(c, '\u{ad}' | '\u{200c}' | '\u{200d}')
            || matches!(
                c.unicode_type(),
                EnclosingMark | NonSpacingMark | SpacingMark
            ))
}

/// Whether a word starts and/or ends at one position between characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WordEdge {
    pub(crate) start: bool,
    pub(crate) end: bool,
}

/// Word edges for every position of `text` (its character count plus one).
pub(crate) fn word_edges(text: &str) -> Vec<WordEdge> {
    let chars: Vec<char> = text.chars().collect();
    let is_word: Vec<bool> = (0..chars.len())
        .map(|i| is_word_char_at(&chars, i))
        .collect();
    (0..=chars.len())
        .map(|i| {
            let before = i > 0 && is_word[i - 1];
            let after = i < chars.len() && is_word[i];
            WordEdge {
                start: after && !before,
                end: before && !after,
            }
        })
        .collect()
}

/// How many words `text` holds by [`word_edges`].
pub(crate) fn word_count(text: &str) -> usize {
    word_edges(text).iter().filter(|e| e.start).count()
}

#[cfg(test)]
mod tests {
    use super::word_count;

    /// The joiners stay inside a word only between two letters or digits, and an
    /// underscore separates, as a space does (operator decision, 2026-10-02).
    #[test]
    fn words_are_letter_runs_joined_only_by_inner_apostrophes_and_hyphens() {
        assert_eq!(word_count("don't stop"), 2);
        assert_eq!(word_count("well-known fact"), 2);
        assert_eq!(word_count("snake_case"), 2);
        assert_eq!(word_count("a - b"), 2);
        assert_eq!(word_count("'quoted'"), 1);
        assert_eq!(word_count(""), 0);
        assert_eq!(word_count("über naïve 42"), 3);
    }

    /// A letter written as several characters is one letter.
    #[test]
    fn a_mark_belongs_to_the_word_it_is_on() {
        assert_eq!(word_count("nai\u{308}ve cafe\u{301}"), 2);
        assert_eq!(word_count("l'e\u{301}te\u{301}"), 1);
        assert_eq!(word_count("e\u{301}-a"), 1);
        assert_eq!(word_count("नमस्ते दुनिया"), 2);
        assert_eq!(word_count("می\u{200c}خواهم"), 1);
        assert_eq!(word_count("co\u{ad}operate"), 1);
        assert_eq!(word_count("\u{301} \u{200d}"), 0, "marks on nothing");
        assert_eq!(word_count("❤\u{fe0f}\u{200d}🔥 🏳\u{fe0f}\u{200d}🌈"), 0);
        assert_eq!(word_count("🏳\u{fe0f}\u{200d}🌈 flag"), 1);
        assert_eq!(word_count("❤\u{fe0f}-a"), 1, "no joiner on an emoji");
    }
}

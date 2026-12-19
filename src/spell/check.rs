//! Judging the words of one stretch of text (TDD 31.1).

use super::ranges::Ranges;
use crate::words;
use std::ops::Range;

/// The longest run of word characters judged at all. It bounds the cost of finding a
/// word's ends, and of judging it: for a language that joins words freely that cost
/// doubles with every few letters. The worst found at this length was 300 ms (Hungarian);
/// at 100 it was 20 s (MEASURED, `spellbook` 0.4, words built to be slow).
pub(crate) const MAX_WORD_CHARS: usize = 40;

/// Whether `c` can be part of a word, judged without its neighbours: what the caller
/// widens a range over, so that the text it passes to [`misspelled`] starts and ends
/// between words.
pub(crate) fn may_join_word(c: char) -> bool {
    c.is_alphanumeric() || words::is_joiner(c) || words::is_attached(c)
}

/// How much of `text` is a word that began before it, where `text` starts part-way through
/// a run the caller gave up following. 0 where the run is itself too long to be a word, so
/// that it is marked as one. The same for a cut end, given the characters in reverse.
pub(crate) fn cut_word(text: impl Iterator<Item = char>) -> usize {
    let mut length = 0;
    let mut after_joiner = false;
    for c in text {
        let joiner = words::is_joiner(c);
        if !may_join_word(c) || (joiner && after_joiner) {
            break;
        }
        after_joiner = joiner;
        length += 1;
    }
    if length > MAX_WORD_CHARS {
        0
    } else {
        length
    }
}

/// Whether `c` is of a script written without spaces between words (Chinese, Japanese,
/// Thai, Lao, Burmese, Khmer). A run of these is a phrase, which no word list holds.
fn is_unspaced(c: char) -> bool {
    matches!(u32::from(c),
        0x0e00..=0x0eff | 0x1000..=0x109f | 0x1780..=0x17ff
        | 0x2e80..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x3ffff)
}

/// The misspelled words of `text`, which begins at character `start` of the document.
///
/// Words are [`crate::words`]' words, so `don't` and `well-known` are judged whole. One
/// that is not wholly prose is not judged, nor one holding a digit (`x86`, `v2`), which
/// is a name or a number rather than a spelling, nor one of a script that does not space
/// its words.
pub(crate) fn misspelled(
    text: &str,
    start: usize,
    prose: &Ranges,
    correct: impl Fn(&str) -> bool,
) -> Vec<Range<usize>> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !words::is_word_char_at(&chars, i) {
            i += 1;
            continue;
        }
        let from = i;
        while i < chars.len() && words::is_word_char_at(&chars, i) {
            i += 1;
        }
        let word = &chars[from..i];
        let at = start + from..start + i;
        let judged = word.len() <= MAX_WORD_CHARS
            && !word.iter().any(|c| c.is_numeric() || is_unspaced(*c))
            && prose.covers(&at);
        if judged && !correct(&word.iter().collect::<String>()) {
            found.push(at);
        }
    }
    found
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)] // one-range lists, not ranges to collect
mod tests {
    use super::*;

    /// The words judged wrong when every word is, so the result is what was judged.
    fn judged(text: &str, prose: std::ops::Range<usize>) -> Vec<String> {
        let mut map = Ranges::default();
        map.add(prose);
        let chars: Vec<char> = text.chars().collect();
        misspelled(text, 0, &map, |_| false)
            .into_iter()
            .map(|r| chars[r].iter().collect())
            .collect()
    }

    /// The boundary table: what is one word, two, or none (TDD 31.1).
    #[test]
    fn words_are_judged_whole() {
        for (text, words) in [
            ("don't", &["don't"][..]),
            ("don\u{2019}t", &["don\u{2019}t"]),
            ("well-known", &["well-known"]),
            ("rock'n'roll", &["rock'n'roll"]),
            ("wait\u{2014}what", &["wait", "what"]),
            ("a--b", &["a", "b"]),
            ("the students' work", &["the", "students", "work"]),
            ("'quoted'", &["quoted"]),
            ("snake_case", &["snake", "case"]),
            ("x86 and v2", &["and"]),
            ("naïve über", &["naïve", "über"]),
            ("nai\u{308}ve", &["nai\u{308}ve"]),
            ("नमस्ते", &["नमस्ते"]),
            ("see 你好 and สวัสดี", &["see", "and"]),
            ("", &[]),
        ] {
            assert_eq!(judged(text, 0..100), words, "{text:?}");
        }
    }

    #[test]
    fn a_word_not_wholly_prose_is_not_judged() {
        assert_eq!(judged("one two three", 0..5), ["one"]);
        assert_eq!(judged("one two three", 4..7), ["two"]);
    }

    #[test]
    fn a_run_too_long_to_be_a_word_is_not_judged() {
        assert_eq!(judged(&"a".repeat(MAX_WORD_CHARS), 0..1000).len(), 1);
        assert_eq!(judged(&"a".repeat(MAX_WORD_CHARS + 1), 0..1000).len(), 0);
    }

    /// A word cut by the limit on how far back its start is sought is left alone; a run
    /// too long to be a word is not mistaken for one.
    #[test]
    fn a_word_cut_short_is_measured() {
        assert_eq!(cut_word("llo-----x".chars()), 4);
        assert_eq!(cut_word("lo world".chars()), 2);
        assert_eq!(cut_word(" world".chars()), 0);
        assert_eq!(cut_word("a".repeat(MAX_WORD_CHARS + 1).chars()), 0);
    }

    #[test]
    fn positions_are_the_documents_and_correct_words_are_left_out() {
        let mut map = Ranges::default();
        map.add(0..100);
        let found = misspelled("é teh cat", 40, &map, |w| w != "teh");
        assert_eq!(found, [42..45]);
    }
}

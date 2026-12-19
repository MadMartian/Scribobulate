//! Corrections for one misspelled word (TDD 31.12).

use super::dictionary::Loaded;

/// The most corrections offered.
pub(crate) const MAX_SUGGESTIONS: usize = 5;

/// Up to [`MAX_SUGGESTIONS`] corrections for `word`, best first; none for a word of more
/// than `max_chars` characters.
///
/// The cap exists because these are computed while the context menu opens and their cost
/// grows with the word: 15–50 ms for a typical slip, about 100 ms at 20 characters and
/// 750 ms past 100 (MEASURED, `spellbook` 0.4, `en_US`).
pub(crate) fn corrections(dictionary: &Loaded, word: &str, max_chars: usize) -> Vec<String> {
    if word.chars().count() > max_chars {
        return Vec::new();
    }
    let curly = word.contains('\u{2019}');
    let mut found = dictionary.suggest(&super::canonical(word));
    if curly {
        // The reader's document uses typographic apostrophes; a correction keeps to them.
        for s in &mut found {
            *s = s.replace('\'', "\u{2019}");
        }
    }
    found.retain(|s| s != word);
    found.truncate(MAX_SUGGESTIONS);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spell::dictionary::testing::{of_words, small};

    #[test]
    fn a_slip_is_offered_the_word_it_meant() {
        assert_eq!(corrections(&small(), "helo", 20)[0], "hello");
    }

    #[test]
    fn no_more_than_the_limit_is_offered() {
        let near = of_words(&["belo", "celo", "delo", "felo", "gelo", "kelo", "melo"]);
        assert!(near.suggest("helo").len() > MAX_SUGGESTIONS, "control");
        assert_eq!(corrections(&near, "helo", 20).len(), MAX_SUGGESTIONS);
    }

    #[test]
    fn a_word_over_the_cap_is_offered_nothing() {
        assert!(!corrections(&small(), "helo", 4).is_empty());
        assert!(corrections(&small(), "helo", 3).is_empty());
    }

    #[test]
    fn a_typographic_apostrophe_is_kept_in_the_correction() {
        assert!(corrections(&small(), "dno\u{2019}t", 20).contains(&"don\u{2019}t".to_owned()));
    }
}

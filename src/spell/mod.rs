//! Spell checking without a display (TDD §31): what is checked, against which
//! dictionary, and what the reader has asked to be left alone. Text and ranges in,
//! ranges out, so every rule here is tested with plain `cargo test`.
//!
//! | Submodule | Owns |
//! |---|---|
//! | [`ranges`] | character ranges that follow edits: the work list and the prose map |
//! | [`skip`] | which text is prose, and so checked at all |
//! | [`check`] | judging the words of one stretch of text |
//! | [`dictionary`] | finding, choosing, loading and dropping dictionaries |
//! | [`ignore`] | the reader's two ignore lists |
//! | [`suggest`] | corrections for one word |
//!
//! `window::spelling` is the only code that puts any of this on screen. Everything runs
//! on the main thread: a check is done in slices of a few milliseconds, and only over
//! what changed (operator decision, 2026-12-19).
//!
//! **"Is spell checking on?" has one answer: whether a dictionary is in use**
//! ([`dictionary::in_use`]). Off holds none, and neither does on-with-no-dictionary, which
//! has nothing to check with.
//!
//! Every position is a CHARACTER offset, as `GtkTextBuffer` counts them.

pub(crate) mod check;
pub(crate) mod dictionary;
pub(crate) mod ignore;
pub(crate) mod langname;
pub(crate) mod ranges;
pub(crate) mod skip;
pub(crate) mod suggest;

/// `word` as dictionaries write it: each accented letter one character, no soft hyphens,
/// and a typographic apostrophe as the plain one (dictionaries spell `don't` with `'`, and
/// only some declare that `’` means the same). The ignore lists keep this form too, so
/// every way of writing a word is the same entry.
pub(crate) fn canonical(word: &str) -> std::borrow::Cow<'_, str> {
    if word.is_ascii() {
        return word.into();
    }
    let word = word.replace('\u{ad}', "").replace('\u{2019}', "'");
    String::from(glib::normalize(word, glib::NormalizeMode::DefaultCompose)).into()
}

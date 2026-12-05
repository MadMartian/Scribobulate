//! The search-and-replace seam over `GtkSourceSearchContext`.
//!
//! # Contract
//!
//! [`replace`] and [`replace_all`] call GtkSourceView directly and report what it
//! returned. They exist because the `sourceview5` 0.10 binding asserts something the C
//! API does not promise, and the assertion's failure ends the process:
//!
//! - `SearchContext::replace_all` asserts `(count == 0) == (error is set)`
//!   (`sourceview5-0.10.0/src/search_context.rs:16`). The C function returns the NUMBER
//!   of replacements (`guint`), so nothing to replace is `0` with no error, and the
//!   assertion fails. A failing replacement part-way returns a non-zero count WITH an
//!   error, and fails it the other way. Reached from a button's `clicked`, the panic
//!   cannot unwind through GTK and the application aborts.
//! - `SearchContext::replace` `debug_assert`s `(returned == FALSE) == (error is set)`.
//!   The C function returns `FALSE` with no error when the iterators no longer bound a
//!   match, so a debug build aborts and a release build reports a replacement that was
//!   never made.
//!
//! Both raw methods are banned in `clippy.toml`; the two calls below are the only
//! sanctioned route, and neither carries the binding's assertion.

use gtk::glib;
use gtk::glib::translate::{from_glib, from_glib_full, ToGlibPtr, ToGlibPtrMut};

/// What a whole-buffer Replace All did. Both fields can be set at once: a replacement
/// that fails on a later match leaves the earlier ones made.
pub(crate) struct ReplaceAllOutcome {
    /// How many matches were replaced. `0` when nothing matched.
    pub(crate) replaced: u32,
    /// Why it stopped early, if it did.
    pub(crate) error: Option<glib::Error>,
}

/// The length GtkSourceView is told the replacement has: its byte length, or `-1`
/// (NUL-terminated) for one too long for a C `int`, which reads the same bytes because a
/// replacement typed into an entry holds no NUL.
fn c_length(replacement: &str) -> std::ffi::c_int {
    std::ffi::c_int::try_from(replacement.len()).unwrap_or(-1)
}

/// Replace the match `match_start..match_end` with `replacement`.
///
/// `Ok(true)`: it was replaced, and the iterators now bound the replacement. `Ok(false)`:
/// the range is not a match in the engine's reading of the buffer as it is NOW (a
/// lookaround whose context an earlier replacement changed, or a stale selection), and
/// nothing changed. `Err`: a malformed replacement, and nothing changed.
pub(crate) fn replace(
    sc: &sourceview::SearchContext,
    match_start: &mut gtk::TextIter,
    match_end: &mut gtk::TextIter,
    replacement: &str,
) -> Result<bool, glib::Error> {
    // SAFETY: every pointer comes from a live gtk-rs value borrowed for the call; the
    // replacement's temporary NUL-terminated copy outlives it; `error` is either left
    // NULL or set to a GError this function then owns.
    unsafe {
        let mut error = std::ptr::null_mut();
        let replaced = sourceview::ffi::gtk_source_search_context_replace(
            sc.to_glib_none().0,
            match_start.to_glib_none_mut().0,
            match_end.to_glib_none_mut().0,
            replacement.to_glib_none().0,
            c_length(replacement),
            &mut error,
        );
        if error.is_null() {
            Ok(from_glib(replaced))
        } else {
            Err(from_glib_full(error))
        }
    }
}

/// Replace every match in the whole buffer, as one undo step, and report how many.
///
/// Nothing to replace is `replaced == 0` with no error, an ordinary outcome.
pub(crate) fn replace_all(sc: &sourceview::SearchContext, replacement: &str) -> ReplaceAllOutcome {
    // SAFETY: as in `replace`.
    unsafe {
        let mut error = std::ptr::null_mut();
        let replaced = sourceview::ffi::gtk_source_search_context_replace_all(
            sc.to_glib_none().0,
            replacement.to_glib_none().0,
            c_length(replacement),
            &mut error,
        );
        ReplaceAllOutcome {
            replaced,
            error: (!error.is_null()).then(|| from_glib_full(error)),
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use gtk::prelude::*;
    use sourceview::prelude::*;

    /// A buffer holding `text`, searched for `pattern`, with the engine's first scan
    /// finished so a replacement reads a settled match set.
    fn searched(
        text: &str,
        pattern: &str,
        regex: bool,
    ) -> (sourceview::Buffer, sourceview::SearchContext) {
        let buf = sourceview::Buffer::new(None);
        buf.set_text(text);
        let settings = sourceview::SearchSettings::new();
        settings.set_regex_enabled(regex);
        settings.set_search_text(Some(pattern));
        let sc = sourceview::SearchContext::new(&buf, Some(&settings));
        crate::testpump::until(
            crate::testpump::Clock::Idle,
            "the search context to finish its first scan",
            || sc.occurrences_count() >= 0,
        );
        (buf, sc)
    }

    fn text(buf: &sourceview::Buffer) -> String {
        crate::saferizer::BufferText::of(buf).into_string()
    }

    /// TDD 11.22: Replace All with nothing to replace is a count of zero, not an abort.
    ///
    /// The binding's `SearchContext::replace_all` fails this case with its `left == right`
    /// assertion: measured through `replace_all_matches` before it used this seam
    /// (`window::find::replacetests`).
    #[gtktest::test]
    fn replace_all_with_nothing_to_replace_reports_zero() {
        let (buf, sc) = searched("alpha beta\n", "zzqqxx", false);
        let outcome = replace_all(&sc, "anything");
        assert_eq!(
            outcome.replaced, 0,
            "nothing matched, so nothing was replaced"
        );
        assert!(
            outcome.error.is_none(),
            "nothing to replace is not an error"
        );
        assert_eq!(text(&buf), "alpha beta\n", "the document is unchanged");
    }

    /// The count is GtkSourceView's own, and a second Replace All finds nothing left.
    #[gtktest::test]
    fn replace_all_reports_the_count_and_a_second_one_finds_nothing() {
        let (buf, sc) = searched("a x a x a\n", "a", false);
        let first = replace_all(&sc, "b");
        assert_eq!(first.replaced, 3);
        assert!(first.error.is_none());
        assert_eq!(text(&buf), "b x b x b\n");
        let second = replace_all(&sc, "b");
        assert_eq!(second.replaced, 0, "the first one left nothing to replace");
        assert!(second.error.is_none());
    }

    /// A malformed replacement is the error, with nothing replaced.
    #[gtktest::test]
    fn a_malformed_replacement_is_an_error_from_replace_all() {
        let (buf, sc) = searched("alpha beta\n", r"(\w+)", true);
        let outcome = replace_all(&sc, "\\");
        assert_eq!(outcome.replaced, 0);
        assert!(
            outcome.error.is_some(),
            "a trailing lone backslash is malformed"
        );
        assert_eq!(text(&buf), "alpha beta\n");
    }

    /// `replace` on a range that is not a match answers `Ok(false)` and changes nothing.
    ///
    /// MUTATION-CHECKED: the binding's `SearchContext::replace` on this same range
    /// panicked in a debug build (its `debug_assert_eq`, `left: true, right: false`). In
    /// a release build that assertion is compiled out and it answers `Ok(())` for a
    /// replacement it did not make (read from its source, not run).
    #[gtktest::test]
    fn replace_on_a_range_that_is_not_a_match_answers_false() {
        let (buf, sc) = searched("alpha beta\n", "beta", false);
        let (mut ms, mut me) = (buf.iter_at_offset(0), buf.iter_at_offset(5));
        assert_eq!(
            replace(&sc, &mut ms, &mut me, "gamma").map_err(|e| e.to_string()),
            Ok(false),
            "\"alpha\" is not a match for \"beta\""
        );
        assert_eq!(text(&buf), "alpha beta\n");

        let (mut ms, mut me) = (buf.iter_at_offset(6), buf.iter_at_offset(10));
        assert_eq!(
            replace(&sc, &mut ms, &mut me, "gamma").map_err(|e| e.to_string()),
            Ok(true)
        );
        assert_eq!(text(&buf), "alpha gamma\n");
    }
}

//! How the preview wraps prose, and the one decision that depends on the GTK it runs on.
//!
//! # The mechanism, and why the answer depends on the GTK version
//!
//! The mode the preview wants is `WordChar`: break at the spaces between words, and
//! inside a word only when that word cannot fit, so a long URL or identifier never makes
//! a line wider than the pane (the no-overflow invariant GTK4Rs/AP-22 and GTK4Rs/AP-23 depend
//! on). GTK before 4.7 cannot carry it. Its AT-SPI text-attribute path
//! (`gtkatspitextbuffer.c`) casts a raw `GtkWrapMode` to `PangoWrapMode` with no
//! translation, and the two enums disagree past the first value: `GtkWrapMode` is
//! NONE, CHAR, WORD, WORD_CHAR (0..3), `PangoWrapMode` is WORD, CHAR, WORD_CHAR (0..2).
//! `WordChar`(3) is out of range, so `pango_wrap_mode_to_string` hits
//! `g_assert_not_reached()` and the whole app aborts the moment a screen reader reads the
//! view's default attributes, or any offset inside a tag that sets the mode
//! (GTK4Rs/AP-136). The conversion this needs (`gtk_wrap_mode_to_string`) first appears
//! in 4.7.0, so 4.7 is the floor.
//!
//! Below it, `Word` and `Char` are the only safe modes, and each fails one way: `Word`
//! lets a run with no break opportunity overflow the pane, `Char` breaks prose in the
//! middle of words. So below 4.7 the view and its tags stay at `Word`, and a PARAGRAPH
//! holding a run too wide to be sure of fitting is given `Char` instead.
//!
//! # Why it is chosen per paragraph
//!
//! GTK takes one wrap mode per paragraph (`GtkTextLine`), from the style at the
//! paragraph's FIRST visible segment (`set_para_values`, `gtktextlayout.c`); a tag that
//! starts mid-paragraph does nothing. So the mode is carried by a tag over the
//! paragraph's first character, and the trade-off is stated plainly: below GTK 4.7, a
//! paragraph whose widest unbreakable run does not fit the pane breaks its other words
//! too. Every other paragraph breaks at spaces.
//!
//! # Why the tag's name states a width
//!
//! Whether a run fits depends on the pane, which changes under a finished render: the
//! window is resized, the outline opens, the split is dragged. Deciding once, for the
//! narrowest pane, broke a title inside its words in a window twice as wide as it needed.
//! So a render records what each paragraph NEEDS and the view decides at each width. The
//! need is held in the name of the tag on the paragraph ([`tag_for_need`]), so it moves
//! with the text through an edit or a splice, and no position is kept beside the buffer.
//! [`fit_to_pane`] then switches the tags, not the paragraphs.
//!
//! # What counts as unbreakable, and how long is too long
//!
//! A run is the text between two line-break opportunities as Pango reports them
//! (`pango_get_log_attrs`, `is_line_break`, Unicode UAX #14 as Pango implements it). That
//! is the rule `Word` wrapping itself breaks by, so a run this module calls unbreakable
//! is exactly one the layout cannot split: a slash or a hyphen ends a run, an underscore
//! does not, and ideographs each end one. There is no Rust binding for the attribute, so
//! it is one small FFI call, checked against those cases in the tests below.
//!
//! Two tests, a cheap one first. A run of at most [`run_limit`] characters fits any pane,
//! so its paragraph is left alone. A longer one is measured, character by character in the
//! face its tags give it (`renderer::wrapchar`), whatever theme stated that face.
//!
//! The limit is derived so that any run of at most that many characters fits the
//! narrowest pane. No face this application sets text in has a glyph advance wider than
//! the em (a full-width ideograph is exactly one em, Latin capitals are narrower, and a
//! monospace face's Latin advance is about 0.6 em), so a run of `n` characters is at most
//! `n` em wide. The narrowest pane is the preview alone at the window's width floor
//! (`MIN_WINDOW_WIDTH`), less the paragraph's own left and right margins, which already
//! include any list or quote indent. The em is the desktop's font size at the render's
//! zoom, times the paragraph's own scale (a heading's). That gives
//! `limit = floor(available_width / em)`.

use gtk::pango;
use gtk::prelude::*;
use std::ops::Range;
use std::os::raw::{c_char, c_int};

/// The first GTK minor version of 4 whose AT-SPI layer translates `WordChar`.
pub(crate) const WORD_CHAR_FLOOR: (u32, u32) = (4, 7);

/// What the preview does about wrapping on one GTK version: the view's mode, and whether
/// paragraphs holding a wide unbreakable run are switched to `Char`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WrapPolicy {
    pub(crate) mode: gtk::WrapMode,
    pub(crate) char_for_wide_runs: bool,
}

/// [`policy`]'s decision over a runtime GTK version. Never answers `Char` or `WordChar`
/// for the view below [`WORD_CHAR_FLOOR`].
pub(crate) fn policy_for(major: u32, minor: u32) -> WrapPolicy {
    if (major, minor) >= WORD_CHAR_FLOOR {
        WrapPolicy {
            mode: gtk::WrapMode::WordChar,
            char_for_wide_runs: false,
        }
    } else {
        WrapPolicy {
            mode: gtk::WrapMode::Word,
            char_for_wide_runs: true,
        }
    }
}

/// The policy for the GTK this process runs on.
pub(crate) fn policy() -> WrapPolicy {
    policy_for(gtk::major_version(), gtk::minor_version())
}

/// Every run of `text` with no line-break opportunity inside it that is longer than
/// `limit` characters, as character ranges. A run includes the space that ends it.
pub(crate) fn runs_longer_than(text: &str, limit: usize) -> Vec<Range<usize>> {
    let n = text.chars().count();
    if n <= limit {
        return Vec::new();
    }
    // `PangoLogAttr` is a 32-bit bitfield whose first bit is `is_line_break`; the tests
    // pin that reading against known break and non-break positions.
    let mut attrs = vec![0u32; n + 1];
    let language = pango::Language::from_string("en");
    // SAFETY: `text` is valid UTF-8 of `text.len()` bytes; `attrs` holds the `n + 1`
    // entries Pango writes for `n` characters, each at least as large as a log attr.
    unsafe {
        use gtk::glib::translate::ToGlibPtr;
        pango::ffi::pango_get_log_attrs(
            text.as_ptr().cast::<c_char>(),
            text.len() as c_int,
            -1,
            language.to_glib_none().0,
            attrs.as_mut_ptr().cast(),
            (n + 1) as c_int,
        );
    }
    let mut runs = Vec::new();
    let mut start = 0;
    for (i, a) in attrs.iter().enumerate().skip(1) {
        if a & 1 != 0 || i == n {
            if i - start > limit {
                runs.push(start..i);
            }
            start = i;
        }
    }
    runs
}

/// The most characters a run may hold and still be sure to fit `available_px`, at
/// `em_px` per character (see the module's derivation). Never below one.
pub(crate) fn run_limit(available_px: f64, em_px: f64) -> usize {
    if em_px <= 0.0 || available_px <= 0.0 {
        return 1;
    }
    ((available_px / em_px).floor() as usize).max(1)
}

/// How finely the pane width a paragraph needs is remembered, in pixels: one tag serves
/// every paragraph within a step, so the tag count is bounded by [`MAX_STEPPED_PX`] over
/// this whatever the document holds. The width is rounded UP, so the error is to break a
/// word that would have fitted by less than a step, never to overflow.
const STEP_PX: i32 = 8;

/// The widest need worth a tag of its own. Past it no pane will do, and the paragraph
/// takes the plain [`TagName::WrapChar`](super::TagName::WrapChar), which never switches.
const MAX_STEPPED_PX: i32 = 8192;

/// The name of a stepped tag is this, then the pane width it needs in pixels.
const STEPPED_PREFIX: &str = "wrap-char-";

/// `need_px` rounded up to a step, or `None` past [`MAX_STEPPED_PX`].
fn step_for(need_px: i32) -> Option<i32> {
    (need_px <= MAX_STEPPED_PX).then(|| (need_px.max(1) + STEP_PX - 1) / STEP_PX * STEP_PX)
}

/// The pane width a stepped tag's name states, or `None` for any other tag.
fn stepped_need(name: &str) -> Option<i32> {
    name.strip_prefix(STEPPED_PREFIX)?.parse().ok()
}

/// Whether `name` is one of the tags this module switches a paragraph with.
pub(crate) fn is_wrap_char(name: &str) -> bool {
    name == super::TagName::WrapChar.name() || stepped_need(name).is_some()
}

/// The tag for a paragraph whose widest run needs a pane of `need_px`. Made on first use,
/// so a document without such a paragraph has the usual tag table. A new one starts as
/// `Char`, the mode that cannot overflow, until [`fit_to_pane`] learns the pane.
pub(crate) fn tag_for_need(table: &gtk::TextTagTable, need_px: i32) -> Option<gtk::TextTag> {
    let Some(step) = step_for(need_px) else {
        return table.lookup(super::TagName::WrapChar.name());
    };
    let name = format!("{STEPPED_PREFIX}{step}");
    table.lookup(&name).or_else(|| {
        let made = gtk::TextTag::new(Some(&name));
        made.set_wrap_mode(gtk::WrapMode::Char);
        table.add(&made);
        // Lowest, so the tags raised to the top of the table at setup stay there.
        made.set_priority(0);
        Some(made)
    })
}

/// Set every stepped tag for a pane `pane_px` wide: `Char` where the pane is narrower than
/// the tag's paragraphs need, no mode of its own (so the view's `Word`) where they fit.
///
/// Called from the preview's `size_allocate`, before it chains up. A switch invalidates
/// only the paragraphs carrying that tag, and only happens when the pane's width crosses
/// what they need, which has every paragraph re-wrapped anyway.
pub(crate) fn fit_to_pane(table: &gtk::TextTagTable, pane_px: i32) {
    // Gathered first: a tag may not be changed from inside the table's own walk.
    let mut stepped = Vec::new();
    table.foreach(|tag| {
        if let Some(need) = tag.name().and_then(|n| stepped_need(&n)) {
            stepped.push((tag.clone(), need));
        }
    });
    for (tag, need) in stepped {
        let narrow = pane_px < need;
        if narrow == tag.property::<bool>("wrap-mode-set") {
            continue;
        }
        if narrow {
            tag.set_wrap_mode(gtk::WrapMode::Char);
        } else {
            tag.set_property("wrap-mode-set", false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::WrapMode;

    fn longest_unbreakable_run(text: &str) -> usize {
        let runs = runs_longer_than(text, 0);
        runs.iter().map(|r| r.len()).max().unwrap_or(0)
    }

    /// TDD 2.2·a11y: `WordChar` only where AT-SPI translates it (GTK 4.7+). Below, the
    /// view is `Word`, never `Char` or `WordChar`, and wide-run paragraphs go to `Char`.
    #[test]
    fn the_preview_breaks_words_only_where_gtk_can_report_it() {
        for minor in [0, 4, 6] {
            let p = policy_for(4, minor);
            assert_eq!(p.mode, WrapMode::Word, "4.{minor}");
            assert!(p.char_for_wide_runs, "4.{minor}");
        }
        for (major, minor) in [(4, 7), (4, 8), (4, 24), (5, 0)] {
            let p = policy_for(major, minor);
            assert_eq!(p.mode, WrapMode::WordChar, "{major}.{minor}");
            assert!(!p.char_for_wide_runs, "{major}.{minor}");
        }
    }

    /// TDD 2.2·wrap: the detector reads UAX #14 as Pango applies it.
    #[test]
    fn the_run_detector_follows_the_line_break_rule() {
        assert_eq!(longest_unbreakable_run(""), 0);
        assert_eq!(longest_unbreakable_run("a"), 1);
        // A space ends a run, and is counted with the word before it.
        assert_eq!(longest_unbreakable_run("ab cdef gh"), 5);
        // A slash and a hyphen are break opportunities: a path or a compound breaks.
        assert_eq!(longest_unbreakable_run("aaaa/bbbbbb/cc"), 7);
        assert_eq!(longest_unbreakable_run("aaaa-bbbbbbb-cc"), 8);
        // An underscore is not: an identifier is one run.
        assert_eq!(longest_unbreakable_run("snake_case_name"), 15);
        // No opportunity at all.
        assert_eq!(longest_unbreakable_run(&"a".repeat(200)), 200);
        // Ideographs break between each other.
        assert_eq!(longest_unbreakable_run("漢字漢字漢字漢字"), 1);
    }

    /// TDD 2.2·wrap: the limit is the pane over the em, floored, and never zero.
    #[test]
    fn the_run_limit_is_the_pane_over_the_em() {
        assert_eq!(run_limit(320.0, 16.0), 20);
        assert_eq!(run_limit(319.0, 16.0), 19);
        assert_eq!(run_limit(10.0, 16.0), 1);
        assert_eq!(run_limit(-5.0, 16.0), 1);
        assert_eq!(run_limit(320.0, 0.0), 1);
    }

    #[test]
    fn only_the_runs_past_the_limit_are_returned() {
        assert_eq!(runs_longer_than("ab cdefgh ij klmnopq", 5), [3..10, 13..20]);
        assert!(runs_longer_than("ab cd ef", 3).is_empty());
    }

    /// TDD 2.2·wrap: a need rounds up to a step, never down, and one past every pane has
    /// no step.
    #[test]
    fn a_need_rounds_up_to_a_step() {
        assert_eq!(step_for(400), Some(400));
        assert_eq!(step_for(401), Some(408));
        assert_eq!(step_for(MAX_STEPPED_PX), Some(MAX_STEPPED_PX));
        assert_eq!(step_for(MAX_STEPPED_PX + 1), None);
        assert_eq!(stepped_need("wrap-char-408"), Some(408));
        assert_eq!(stepped_need("wrap-char"), None);
        assert!(is_wrap_char("wrap-char") && is_wrap_char("wrap-char-408"));
        assert!(!is_wrap_char("h1"));
    }
}

//! What the preview's find highlight PAINTS, decided from the hit list alone.
//!
//! `apply_preview_highlights` interleaved this decision with the GTK mutation that
//! carries it out, inside a file the coverage gate cannot see — so the mapping was
//! invisible to the test suite and to the ratchet at once (F-HIGHLIGHT-001). It is a
//! pure function of `(hits, current)` and nothing else, and it is where every rule that
//! could be *wrong* lives: which body ranges take the all-matches tag, which single range
//! is the current match, and which colour each cell span gets.
//!
//! GTK-free by construction: a cell is identified by an OPAQUE KEY rather than by a
//! `GtkLabel`, so this module can be exercised at every shape the applier can be handed
//! without a display. The applier supplies the key (a label pointer) and looks the label
//! back up; nothing here can dereference it.
//!
//! `sdd/POLICY.md`'s coverage scope rule is the reason it is a module rather than a
//! private function: `src/window/*.rs` is excluded from the gate, and extracting the
//! decision core into its own file is the mechanism by which the floor rises.

use std::collections::HashMap;

/// How many times the query occurs in the text a collapsed disclosure's body would
/// render as.
///
/// **Two rules meet here and neither owns the other.** The reduction to plain text is
/// `renderer::disclosure`'s — it is knowledge about a disclosure body. What counts as
/// an occurrence is the matcher's. This function is the composition, and it lives in
/// this module for the reason the module header already gives: it is a pure decision,
/// and `src/window/*.rs` is outside the gate.
///
/// **It used to be its own third matcher, and that was the defect.** The count here
/// folded case with `char::to_lowercase().next()` while a BODY match was decided by
/// `GtkTextIter::forward_search` under `CASE_INSENSITIVE` — GLib's Unicode casefold —
/// so the two disagreed on any character whose lowering is longer than one character
/// (`İ`, U+0130, was the standing example) and one document could be counted two ways
/// by one search. Taking the [`Matcher`](super::matcher::Matcher) as an argument is
/// what removes that: there is now one rule, and a caller cannot supply a different one
/// to this path than it used for the buffer.
///
/// `None` when `body` does not index `md`. `texts` is the reader for that one `md`, kept
/// by the caller across a document's blocks.
pub(super) fn hidden_match_count(
    texts: &crate::renderer::disclosure::BodyTexts,
    md: &str,
    body: &std::ops::Range<usize>,
    matcher: &super::matcher::Matcher,
) -> Option<usize> {
    Some(matcher.count(&texts.text(md, body)?))
}

/// A cell's identity for the purposes of this decision. The applier's key is a label
/// pointer; nothing here does anything with it but compare and group.
pub(super) type CellKey = usize;

/// One hit, reduced to what the highlight decision needs.
///
/// A projection of `PreviewHit` rather than the type itself: `PreviewHit::Cell` carries a
/// live `GtkLabel`, which would drag GTK into every test of this mapping and buy nothing —
/// the decision never touches the widget, only groups by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    /// Body-text match — buffer character offsets.
    Body { start: i32, end: i32 },
    /// Table-cell match — the cell's key and the match's BYTE range within the cell's
    /// plain text, which is the index space Pango attributes use.
    Cell {
        cell: CellKey,
        byte_start: u32,
        byte_end: u32,
    },
    /// A match inside a **collapsed disclosure**, which this render did not draw.
    ///
    /// It carries no coordinates because it names text that is on no page: nothing
    /// can be washed, and the decision below deliberately produces no span for it.
    /// It is still a hit — it holds a POSITION in the document-ordered list, which is
    /// what keeps the "N of M" counter and Next/Prev agreeing about how many matches
    /// the document has rather than only how many are currently visible.
    Hidden,
}

/// Which of the two find washes a span carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wash {
    /// Every match but the one the reader is on.
    All,
    /// The occurrence Find-Next has landed on.
    Current,
}

/// One background span inside one cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CellSpan {
    pub(super) byte_start: u32,
    pub(super) byte_end: u32,
    pub(super) wash: Wash,
}

/// Everything one call to the applier will paint.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Plan {
    /// Body character ranges that take the all-matches tag. **Every** body hit is here,
    /// including the current one — the current hit is marked by a second tag over
    /// this one, so the yellow wash never has a gap in it.
    pub(super) tagged: Vec<(i32, i32)>,
    /// The body range that also takes the current-match tag, when the current hit is a
    /// body one.
    pub(super) current: Option<(i32, i32)>,
    /// Per cell, the spans to paint. A cell absent from this map is cleared.
    pub(super) cells: HashMap<CellKey, Vec<CellSpan>>,
}

/// Decide the whole highlight from the hit list.
///
/// `current` is **1-based**, and `0` means "no current marker" — the search-changed and
/// clear paths. That encoding is the caller's and is preserved rather than normalised,
/// because every one of the four call sites already speaks it and a second convention
/// here would be one more thing to get wrong at the boundary.
pub(super) fn plan(hits: &[Hit], current: usize) -> Plan {
    let current_index = current.checked_sub(1);
    let mut out = Plan::default();

    for (idx, hit) in hits.iter().enumerate() {
        let is_current = current_index == Some(idx);
        match *hit {
            Hit::Body { start, end } => {
                out.tagged.push((start, end));
                if is_current {
                    out.current = Some((start, end));
                }
            }
            Hit::Cell {
                cell,
                byte_start,
                byte_end,
            } => out.cells.entry(cell).or_default().push(CellSpan {
                byte_start,
                byte_end,
                wash: if is_current { Wash::Current } else { Wash::All },
            }),
            // **Deliberately paints nothing, current or not.** The match is inside a
            // collapsed block, so there is no span on the page to wash — and being
            // the current hit is precisely the moment the caller expands the block
            // and rebuilds this list, at which point the real hit takes this one's
            // place and gets its wash. Occupying an index and producing no span is
            // the whole of its job here.
            Hit::Hidden => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(start: i32, end: i32) -> Hit {
        Hit::Body { start, end }
    }
    fn cell(cell: CellKey, byte_start: u32, byte_end: u32) -> Hit {
        Hit::Cell {
            cell,
            byte_start,
            byte_end,
        }
    }

    /// The all-matches wash covers EVERY body hit, the current one included: the current
    /// one takes a second tag, so the wash has no gap when that tag is taken off.
    /// The count over `body_src` as a whole hidden body.
    fn hidden_match_count(body_src: &str, matcher: &super::super::matcher::Matcher) -> usize {
        let texts = crate::renderer::disclosure::BodyTexts::default();
        super::hidden_match_count(&texts, body_src, &(0..body_src.len()), matcher)
            .expect("the whole string indexes itself")
    }

    #[test]
    fn every_body_hit_is_tagged_and_only_one_is_current() {
        let hits = [body(0, 4), body(10, 14), body(20, 24)];
        let p = plan(&hits, 2);
        assert_eq!(p.tagged, vec![(0, 4), (10, 14), (20, 24)]);
        assert_eq!(p.current, Some((10, 14)));
    }

    /// `current == 0` is the search-changed path: everything washed, nothing current.
    #[test]
    fn no_current_hit_still_washes_every_match() {
        let p = plan(&[body(0, 4), body(10, 14)], 0);
        assert_eq!(p.tagged, vec![(0, 4), (10, 14)]);
        assert_eq!(p.current, None);
    }

    /// A current hit inside a CELL marks no body range, or the reader would see two
    /// current occurrences.
    #[test]
    fn a_current_cell_hit_takes_the_current_wash_and_no_body_range_does() {
        let hits = [body(0, 4), cell(7, 2, 6)];
        let p = plan(&hits, 2);
        assert_eq!(p.tagged, vec![(0, 4)], "the body match is still washed");
        assert_eq!(p.current, None);
        assert_eq!(
            p.cells[&7],
            vec![CellSpan {
                byte_start: 2,
                byte_end: 6,
                wash: Wash::Current
            }]
        );
    }

    /// Several matches in ONE cell group into one span list, and only the current one
    /// takes the current wash.
    ///
    /// Grouping matters because the applier sets a cell's attribute list wholesale: a
    /// second match emitted as its own list would replace the first rather than join it,
    /// so a cell containing two occurrences would show one.
    #[test]
    fn several_matches_in_one_cell_group_into_one_list() {
        let hits = [cell(1, 0, 3), cell(1, 8, 11), cell(2, 0, 3)];
        let p = plan(&hits, 2);
        assert_eq!(p.cells.len(), 2);
        assert_eq!(
            p.cells[&1],
            vec![
                CellSpan {
                    byte_start: 0,
                    byte_end: 3,
                    wash: Wash::All
                },
                CellSpan {
                    byte_start: 8,
                    byte_end: 11,
                    wash: Wash::Current
                },
            ]
        );
        assert_eq!(p.cells[&2][0].wash, Wash::All);
    }

    /// The CLEAR path: an empty hit list paints nothing and clears everything. It is the
    /// same code as an ordinary apply, which is the point — "remove every decoration this
    /// can apply" IS "apply an empty hit list", and the two used to be written out twice.
    #[test]
    fn an_empty_hit_list_is_the_clear_path() {
        let p = plan(&[], 0);
        assert_eq!(p, Plan::default());
    }

    /// A `current` past the end of the hit list — reachable when a hit list shrinks
    /// under a stale index — marks nothing current rather than panicking or indexing.
    #[test]
    fn a_current_index_past_the_end_marks_nothing_current() {
        let p = plan(&[body(0, 4), cell(1, 0, 3)], 99);
        assert_eq!(p.current, None);
        assert_eq!(p.cells[&1][0].wash, Wash::All);
    }

    /// `hidden_match_count`'s edges. It decides whether find REPORTS a match the reader
    /// cannot currently see, so a wrong answer is a match count that disagrees with the
    /// document — and the block has to be expanded before anyone can tell.
    /// The default matcher — a case-insensitive literal, which is what the hidden path
    /// was hard-wired to before it took one.
    fn literal(query: &str) -> super::super::matcher::Matcher {
        super::super::matcher::Matcher::compile(
            query,
            super::super::options::FindOptions::default(),
        )
        .expect("a literal always compiles")
    }

    #[test]
    fn an_empty_needle_finds_nothing_in_a_hidden_body() {
        // Not "every position matches": an empty query is a query with no answer, and
        // the visible path treats it the same way.
        assert_eq!(hidden_match_count("some hidden body text", &literal("")), 0);
    }

    #[test]
    fn an_empty_hidden_body_yields_no_matches() {
        assert_eq!(hidden_match_count("", &literal("anything")), 0);
    }

    #[test]
    fn a_hidden_match_is_case_folded_like_a_visible_one() {
        // The one fact this function adds over its two parts: a hidden match and a
        // visible one must be decided by the same folding, or the count and the document
        // disagree.
        assert_eq!(
            hidden_match_count("Alpha and alpha and ALPHA\n", &literal("alpha")),
            3
        );
    }

    #[test]
    fn a_hidden_match_is_counted_on_the_rendered_text_not_the_source() {
        // `**bold**` renders as `bold`, so a search for the rendered word must find it
        // and a search for the asterisks must not — the reduction is what makes the
        // hidden count agree with what expanding the block would show.
        assert_eq!(hidden_match_count("a **bold** word\n", &literal("bold")), 1);
        assert_eq!(
            hidden_match_count("a **bold** word\n", &literal("**bold**")),
            0
        );
    }

    /// **F-TEST-B-007: `Hit::Hidden` had no test at all**, so its arm could be mutated
    /// freely with the whole suite green — and the two plausible mutations are opposite
    /// mistakes. Painting a span for it would wash a range that belongs to whatever
    /// content follows the collapsed block; dropping it from the list would renumber
    /// every hit after it, so "3 of 7" would name a different match than the reader
    /// stepped to.
    #[test]
    fn a_hidden_hit_occupies_an_index_and_paints_nothing() {
        // Current = 2 is the hidden one (the encoding is 1-based; 0 means "none").
        let p = plan(&[body(0, 4), Hit::Hidden, body(10, 14)], 2);
        assert_eq!(
            p.tagged,
            vec![(0, 4), (10, 14)],
            "the two body hits are washed and the hidden one contributes no span"
        );
        assert_eq!(
            p.current, None,
            "and nothing is marked current: there is no range on the page to mark"
        );
        assert!(p.cells.is_empty(), "and no cell is marked");

        // The index it occupies is the point: the third hit is still the third.
        let p = plan(&[body(0, 4), Hit::Hidden, body(10, 14)], 3);
        assert_eq!(
            p.current,
            Some((10, 14)),
            "hit 3 is the SECOND body match — a hidden hit that vanished from the list \
             would make 3 name something else"
        );
    }

    /// The hidden path counts by the **same** rule as every other preview text, which
    /// is the property that replaced a recorded divergence rather than a new claim.
    ///
    /// This used to pin the opposite: the count here folded case one way and the body
    /// sweep folded it another, so `İ` (U+0130) was one occurrence of `i` to this path
    /// and none to the buffer's, and the test existed to record that one document could
    /// be counted two ways by one search. Handing in the matcher is what collapsed the
    /// two rules into one; asserting against a second matcher built the same way is how
    /// that collapse is held, because a future third folding rule could only reappear
    /// by this function growing its own again.
    #[test]
    fn the_hidden_count_uses_the_matcher_it_is_given() {
        assert_eq!(hidden_match_count("banana", &literal("NA")), 2);
        assert_eq!(hidden_match_count("banana", &literal("q")), 0);
        assert_eq!(hidden_match_count("", &literal("a")), 0);
        // The same text through the matcher directly must give the same answer — this
        // function adds the plain-text reduction and NOTHING about matching.
        let plain = crate::renderer::disclosure::body_plain_text("**bold** banana");
        assert_eq!(
            hidden_match_count("**bold** banana", &literal("na")),
            literal("na").count(&plain)
        );
    }

    /// Case sensitivity reaches this path, which is the whole reason it takes a matcher
    /// rather than a needle.
    #[test]
    fn an_option_set_by_the_reader_reaches_the_hidden_count() {
        use super::super::options::FindOptions;
        let sensitive = super::super::matcher::Matcher::compile(
            "NA",
            FindOptions {
                case_sensitive: true,
                ..FindOptions::default()
            },
        )
        .expect("a literal always compiles");
        assert_eq!(hidden_match_count("banana", &sensitive), 0);
    }
}

//! An editor that already shows the place a hand-off carries is not scrolled there again
//! (TDD 7.5).
//!
//! A hand-off (a change of view mode, a background tab's preview built again) puts a pane
//! back by LINE, which sets that line flush with the top edge. For the editor that is a
//! step backwards when it never left: whatever part of the line was above the edge comes
//! back into view, so the text moved down by up to a line each time. The editor is one
//! widget that stays mounted in every mode, hidden or shown, and keeps its own scroll
//! position; so when the place came from it, there is nothing to do.
//!
//! Except at another width, where a wrapped line at the top holds other text at the same
//! pixel. That is looked at once the editor has been laid out, and the character that was
//! at the edge is put back on the top row (`preview::lineanchor`).

use super::*;
use crate::farscroll::ReaderPlace;
use crate::preview::lineanchor::{is_on_top_row, viewport_anchor};
use crate::readingpos::DocPosition;

/// Whether the editor, asked to show `pos` on `line`, is there already because `pos` was
/// read from it. The caller then issues no scroll.
pub(super) fn already_shows(st: &Rc<TabState>, pos: DocPosition, line: i32) -> bool {
    super::caretcarry::cancel_wait(&st.scroll.stay_check);
    let view: &gtk::TextView = st.editor.upcast_ref();
    if st.scroll.editor_shows.get() != Some(pos)
        || !crate::saferizer::viewport::has_viewport(view)
        || crate::preview::editor_restore_in_flight(view).is_some()
        || crate::saferizer::viewport::ViewportTopIter::of(view).line() != line
    {
        return false;
    }
    check_when_laid_out(st);
    true
}

/// Put the text at the top edge back there if the coming layout wraps it anew.
fn check_when_laid_out(st: &Rc<TabState>) {
    // The character already being kept, while it is still on the top row: the row's own
    // first character is an earlier one, and taking that at every change of width would
    // walk the reader up the paragraph.
    let kept = st.scroll.kept_char.get();
    let at = kept
        .filter(|at| is_on_top_row(st.editor.upcast_ref(), *at))
        .unwrap_or_else(|| viewport_anchor(&st.editor));
    st.scroll.kept_char.set(Some(at));
    let place = ReaderPlace::of(st.editor.upcast_ref());
    super::caretcarry::when_laid_out(
        st,
        |st| &st.scroll.stay_check,
        |_, _| false,
        move |st, view, ready| {
            if ready && place.still_holds(view) && !is_on_top_row(view, at) {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "a reading-position restore: a hand-off re-applies the reader's place and must not lead (Reading-Position Preservation CAM)"
                )]
                crate::preview::restore_preview_scroll_to_line(&st.split.editor_scroller(), at);
            }
        },
    );
}

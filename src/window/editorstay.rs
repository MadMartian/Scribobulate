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
use crate::preview::lineanchor::{viewport_anchor, LineAnchor};
use crate::readingpos::DocPosition;
use gtk::glib;

/// How long the check waits for a layout: a FAILURE bound, never the expected wait
/// (GTK4Rs/AP-122).
const AWAIT_LAYOUT_US: i64 = 10_000_000;

/// Whether the editor, asked to show `pos` on `line`, is there already because `pos` was
/// read from it. The caller then issues no scroll.
pub(super) fn already_shows(st: &Rc<TabState>, pos: DocPosition, line: i32) -> bool {
    if let Some(tick) = st.scroll.stay_check.borrow_mut().take() {
        tick.remove();
    }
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

/// Whether `at` is in the row at the top edge of `view`.
///
/// Asked of the character's own row: reading the character at the edge can name the row
/// above one that is exactly flush, because rows are not whole pixels tall (MEASURED on
/// GTK 4.6.9). The pixel of slack is that rounding; a row showing no more than it still
/// counts when the edge reads as `at` itself.
fn is_on_top_row(view: &gtk::TextView, at: LineAnchor) -> bool {
    let edge = view.visible_rect().y() + 1;
    let row = view.iter_location(&at.iter_in(&view.buffer()));
    (row.y() <= edge && edge < row.y() + row.height()) || viewport_anchor(view) == at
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
    let deadline = glib::monotonic_time() + AWAIT_LAYOUT_US;
    let laid_out = super::caretcarry::laid_out();
    let weak = Rc::downgrade(st);
    let tick = st.editor.add_tick_callback(move |view, _| {
        let Some(st) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let ready = laid_out(view.upcast_ref());
        if !ready && glib::monotonic_time() < deadline {
            return glib::ControlFlow::Continue;
        }
        // Ends by returning `Break`; only the handle is dropped here.
        let _ = st.scroll.stay_check.borrow_mut().take();
        if ready && place.still_holds(view.upcast_ref()) && !is_on_top_row(view.upcast_ref(), at)
        {
            #[expect(
                clippy::disallowed_methods,
                reason = "a reading-position restore: a hand-off re-applies the reader's place and must not lead (Reading-Position Preservation CAM)"
            )]
            crate::preview::restore_preview_scroll_to_line(&st.split.editor_scroller(), at);
        }
        glib::ControlFlow::Break
    });
    *st.scroll.stay_check.borrow_mut() = Some(tick);
}

//! Where the caret is after a switch from Preview into Edit or Side by Side (TDD 7.34).
//!
//! The switch puts the reader's place at the top of the editor, and the editor's caret is
//! wherever it was last left: line 1 in a document only ever read. Typing then went in off
//! screen, and Page Down, which pages from the caret, jumped back to it. So a caret the
//! switch would leave off screen goes to the line put at the top.
//!
//! Two steps, because whether a line near the bottom is on screen depends on how the
//! editor wraps, and an editor the switch has only just shown has no width yet:
//!
//! 1. A caret that is off screen however the text wraps is moved at once, so a key pressed
//!    straight after the switch already acts in the right place.
//! 2. Any other is measured when the pane has been laid out, a few frames later.
//!
//! A caret with a **selection** is left alone: moving it would drop the selection, which is
//! the reader's. So is one the reader went away from and came straight back to.

use super::*;
use crate::farscroll::ReaderPlace;
use crate::readingpos::{self, DocPosition};
use gtk::glib;

/// How long the measurement waits for the editor's first layout: a FAILURE bound, never
/// the expected wait (GTK4Rs/AP-122).
const AWAIT_LAYOUT_US: i64 = 10_000_000;

/// Run `then` once the editor has been laid out, or `give_up` says to wait no longer, or
/// the wait has failed. It is told whether the editor was laid out. The handle is kept in
/// `slot`, so that the wait can be cancelled.
pub(super) fn when_laid_out(
    st: &Rc<TabState>,
    slot: fn(&TabState) -> &RefCell<Option<gtk::TickCallbackId>>,
    give_up: impl Fn(&TabState, &gtk::TextView) -> bool + 'static,
    then: impl Fn(&Rc<TabState>, &gtk::TextView, bool) + 'static,
) {
    let deadline = glib::monotonic_time() + AWAIT_LAYOUT_US;
    let is_laid_out = laid_out();
    let weak = Rc::downgrade(st);
    let tick = st.editor.add_tick_callback(move |view, _| {
        let Some(st) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let view: &gtk::TextView = view.upcast_ref();
        let ready = is_laid_out(view);
        if !ready && !give_up(&st, view) && glib::monotonic_time() < deadline {
            return glib::ControlFlow::Continue;
        }
        // Ends by returning `Break`; only the handle is dropped here.
        let _ = slot(&st).borrow_mut().take();
        then(&st, view, ready);
        glib::ControlFlow::Break
    });
    *slot(st).borrow_mut() = Some(tick);
}

/// Stop the wait `slot` holds. Whether there was one.
pub(super) fn cancel_wait(slot: &RefCell<Option<gtk::TickCallbackId>>) -> bool {
    match slot.borrow_mut().take() {
        Some(tick) => {
            tick.remove();
            true
        }
        None => false,
    }
}

fn caret_offset(buf: &impl IsA<gtk::TextBuffer>) -> i32 {
    let buf = buf.as_ref();
    buf.iter_at_mark(&buf.get_insert()).offset()
}

/// The editor is being hidden with the reader at `pos`: remember it with the caret, so
/// coming straight back leaves the caret where it is, on screen or not.
pub(super) fn note_editor_left(st: &TabState, pos: DocPosition) {
    // A caret whose measurement had not run yet was never settled: judge it next time.
    let unmeasured = cancel_wait(&st.scroll.caret_check);
    st.scroll
        .editor_left
        .set((!unmeasured).then(|| (pos, caret_offset(&st.editor_buf))));
}

/// The editor is being shown with `pos` at its top. Call BEFORE the scroll restore is
/// issued: a deferred restore stands down when the caret moves after it.
pub(super) fn carry_caret(st: &Rc<TabState>, pos: DocPosition) {
    cancel_wait(&st.scroll.caret_check);
    let buf = &st.editor_buf;
    let caret = caret_offset(buf);
    if buf.has_selection() || st.scroll.editor_left.get() == Some((pos, caret)) {
        return;
    }
    let top = buf
        .iter_at_offset(readingpos::to_editor_char(&st.editor_text(), pos))
        .line();
    let caret_line = buf.iter_at_offset(caret).line();
    if buf.iter_at_line(top).is_some_and(|it| it.offset() == caret) {
        return;
    }
    if off_screen_however_wrapped(caret_line, top, buf.line_count(), most_rows(st)) {
        place_at_line(st, top);
    } else {
        measure_when_laid_out(st, top);
    }
}

fn place_at_line(st: &TabState, line: i32) {
    if let Some(at) = st.editor_buf.iter_at_line(line) {
        st.editor_buf.place_cursor(&at);
    }
}

/// The most rows of text the editor can show, from the height of the whole split, which is
/// laid out in every mode. `None` before the window's first layout.
///
/// By the lower of the font's metrics and a row it draws: where the reader's language takes a
/// second face the metrics cover both, and a row of text is only as tall as its own.
fn most_rows(st: &TabState) -> Option<i32> {
    let height = st.split.height();
    let metrics = st.editor.pango_context().metrics(None, None);
    let (_, drawn) = st.editor.create_pango_layout(Some("H")).size();
    let row = drawn.min(metrics.ascent() + metrics.descent()) / gtk::pango::SCALE;
    (height > 0 && row > 0).then(|| height / row + 1)
}

/// Whether a caret on `caret` is off screen with `top` put at the top edge, whatever the
/// wrapping: a line takes at least one row, so `rows` lines below the top are out of view.
/// Above the top is out of view too, unless the document ends so soon after that the view
/// cannot scroll that far.
fn off_screen_however_wrapped(caret: i32, top: i32, lines: i32, rows: Option<i32>) -> bool {
    let Some(rows) = rows else { return false };
    caret > top.saturating_add(rows) || (caret < top && caret.saturating_add(rows) < lines)
}

/// Whether a view a switch has just resized or shown has been laid out, asked once a frame:
/// it has a height, and the size it had on the frame before.
fn laid_out() -> impl Fn(&gtk::TextView) -> bool {
    let last = Cell::new((0, 0));
    move |view| {
        let shown = view.visible_rect();
        let size = (shown.width(), shown.height());
        shown.height() > 0 && last.replace(size) == size
    }
}

/// Decide a caret that may be on screen once the editor has been laid out at its new size.
fn measure_when_laid_out(st: &Rc<TabState>, top: i32) {
    let place = ReaderPlace::of(st.editor.upcast_ref());
    // The reader has put the caret somewhere, or edited: it is theirs.
    let moved_on = move |st: &TabState, view: &gtk::TextView| {
        !place.still_holds(view) || st.editor_buf.has_selection()
    };
    let gives_up = moved_on;
    when_laid_out(
        st,
        |st| &st.scroll.caret_check,
        gives_up,
        move |st, view, laid_out| {
            if !laid_out
                || moved_on(st, view)
                || caret_is_shown(view, top, view.visible_rect().height())
            {
                return;
            }
            place_at_line(st, top);
            // The restore stands down for a caret that moves, so it is issued again.
            if crate::preview::editor_restore_in_flight(view).is_some() {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "a reading-position restore: the same one the mode switch issued, for the caret this has just moved (Reading-Position Preservation CAM)"
                )]
                crate::preview::restore_preview_scroll_to_line(&st.split.editor_scroller(), top);
            }
        },
    );
}

/// Whether the caret's row is on screen when line `top` is put at the top of a viewport
/// `height` pixels tall.
///
/// Read from the lines' own displays and not from where the view is, which is still on its
/// way there; `iter_location` lays a line out at the view's width whether or not GTK has
/// validated it, and only differences within one line are used. At most a viewport's worth
/// of lines is laid out.
pub(super) fn caret_is_shown(view: &gtk::TextView, top: i32, height: i32) -> bool {
    let buf = view.buffer();
    let caret = buf.iter_at_mark(&buf.get_insert());
    let spacing = view.pixels_above_lines() + view.pixels_below_lines();
    // The top and bottom of a line, and the caret's row in the caret's own line.
    let extent = |line: i32| {
        let start = buf.iter_at_line(line).unwrap_or_else(|| buf.end_iter());
        let mut end = start;
        if !end.ends_line() {
            end.forward_to_line_end();
        }
        let last = view.iter_location(&end);
        (view.iter_location(&start).y(), last.y() + last.height())
    };
    let row = view.iter_location(&caret);
    let (line_top, line_bottom) = extent(caret.line());
    // Below the top: the text from the top down to the caret's row has to fit. Above it:
    // the view only stops short of `top` if everything from the caret on fits.
    let below = caret.line() >= top;
    let (mut needed, lines) = if below {
        (row.y() + row.height() - line_top, top..caret.line())
    } else {
        (
            line_bottom - row.y() + view.bottom_margin(),
            caret.line() + 1..buf.line_count(),
        )
    };
    for line in lines {
        if needed > height {
            break;
        }
        let (from, to) = extent(line);
        needed += to - from + spacing;
    }
    needed <= height
}

#[cfg(test)]
mod tests {
    use super::off_screen_however_wrapped;

    #[test]
    fn a_caret_is_off_screen_for_certain_only_beyond_a_screenful_of_single_rows() {
        let off = |caret, top| off_screen_however_wrapped(caret, top, 1000, Some(40));
        assert!(off(0, 300), "above the top");
        assert!(off(341, 300), "more lines below than there are rows");
        assert!(!off(340, 300), "may be on the last row");
        assert!(!off(300, 300), "on the line at the top");
    }

    #[test]
    fn a_caret_above_the_top_may_still_show_near_the_end_of_the_document() {
        let off = |caret, top| off_screen_however_wrapped(caret, top, 1000, Some(40));
        assert!(!off(960, 990), "the view stops at the end, above line 990");
        assert!(off(959, 990));
    }

    #[test]
    fn nothing_is_certain_before_the_first_layout() {
        assert!(!off_screen_however_wrapped(0, 300, 1000, None));
    }
}

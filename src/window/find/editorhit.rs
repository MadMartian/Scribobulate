//! The editor's **current match** — where it is, and the highlight that shows it.
//!
//! It is Find's own mark and never the selection (TDD 11.24). The selection belongs to the
//! reader: it is what *Search in selection* captures, so a Find that selected each match
//! it stepped to replaced the passage the reader had chosen, and made the control come
//! and go as they stepped.
//!
//! Held as a pair of marks, so it follows edits — including Replace, which changes the
//! text between them and leaves them around the replacement, where the next step starts
//! (CAM § Document-Reference row 19). The marks are made once per tab and moved, never
//! remade: a scroll that is still waiting for line heights holds the mark it was given,
//! and a deleted one would strand it.
//!
//! The preview has no counterpart here: its hits carry their own positions
//! (`FindCursor::Preview`) and its painter marks the current one (`plan`).

use super::*;
use crate::saferizer::owned_mark::OwnedMark;

/// Name of the editor's current-match `GtkTextTag`.
pub(in crate::window) const TAG: &str = "scrib-search-current";

pub(crate) struct EditorHit {
    /// Left gravity, and `end` right, so text a Replace inserts lands between them.
    start: OwnedMark,
    end: OwnedMark,
    /// Whether there is a current match at all.
    live: bool,
}

/// Make `[start, end)` the current match and show it.
pub(super) fn set(st: &Rc<TabState>, start: i32, end: i32) {
    let buf: gtk::TextBuffer = st.editor_buf.clone().upcast();
    let (s, e) = (buf.iter_at_offset(start), buf.iter_at_offset(end));
    // Moved outside the borrow: a mark move emits a signal (GTK4Rs/AP-61).
    let held = st.find_editor_hit.borrow_mut().as_mut().map(|hit| {
        hit.live = true;
        (hit.start.mark().clone(), hit.end.mark().clone())
    });
    match held {
        Some((start, end)) => {
            buf.move_mark(&start, &s);
            buf.move_mark(&end, &e);
        }
        None => {
            let hit = EditorHit {
                start: OwnedMark::new(buf.create_mark(None, &s, true)),
                end: OwnedMark::new(buf.create_mark(None, &e, false)),
                live: true,
            };
            st.find_editor_hit.replace(Some(hit));
        }
    }
    paint(st);
}

/// There is no current match: the search changed, or its text was replaced wholesale.
pub(in crate::window) fn clear(st: &TabState) {
    if let Some(hit) = st.find_editor_hit.borrow_mut().as_mut() {
        hit.live = false;
    }
    unpaint(st);
}

/// Where the current match is, or was before an edit: the place a step moves on from.
/// Not evidence that a match is still there — that is [`matching`].
pub(in crate::window) fn range(st: &TabState) -> Option<(i32, i32)> {
    let slot = st.find_editor_hit.borrow();
    let hit = slot.as_ref().filter(|hit| hit.live)?;
    let buf = &st.editor_buf;
    Some((
        buf.iter_at_mark(hit.start.mark()).offset(),
        buf.iter_at_mark(hit.end.mark()).offset(),
    ))
}

/// The current match, if the search still finds exactly it.
pub(super) fn matching(st: &Rc<TabState>) -> Option<(i32, i32)> {
    range(st).filter(|&(start, end)| is_editor_match(st, start, end))
}

/// Bring the current match on screen, where a Find step puts it.
pub(super) fn scroll_to(st: &TabState) {
    let mark = st
        .find_editor_hit
        .borrow()
        .as_ref()
        .filter(|hit| hit.live)
        .map(|hit| hit.start.mark().clone());
    if let Some(mark) = mark {
        crate::window::panescroll::editor_to_mark(st, &mark, FIND_PLACEMENT);
    }
}

/// Show the current match if the bar is open and the search still finds it, and nothing
/// otherwise: the marks outlive an edit that stops the text between them matching.
pub(super) fn paint(st: &Rc<TabState>) {
    unpaint(st);
    if !find_bar_open(st) {
        return;
    }
    let Some((start, end)) = matching(st) else {
        return;
    };
    let buf: gtk::TextBuffer = st.editor_buf.clone().upcast();
    buf.apply_tag(
        &tag(&buf),
        &buf.iter_at_offset(start),
        &buf.iter_at_offset(end),
    );
}

/// Take the highlight off and keep the place, for a bar that closes or a tab that stops
/// being the one shown: a tag outlives both.
pub(in crate::window) fn unpaint(st: &TabState) {
    let buf: gtk::TextBuffer = st.editor_buf.clone().upcast();
    if let Some(tag) = buf.tag_table().lookup(TAG) {
        buf.remove_tag(&tag, &buf.start_iter(), &buf.end_iter());
    }
}

/// The tag, in the theme's current-match colour, above every other tag: the engine lights
/// the same characters as one match among all of them, and syntax colours them too. The
/// ink is stated because the fill is the reading theme's and the editor's ink is the
/// style scheme's, which was not chosen to be read on it.
fn tag(buf: &gtk::TextBuffer) -> gtk::TextTag {
    let table = buf.tag_table();
    let tag = table.lookup(TAG).unwrap_or_else(|| {
        let tag = gtk::TextTag::new(Some(TAG));
        table.add(&tag);
        tag
    });
    let fill = crate::theme::active().find_hl_current_color.rgba();
    tag.set_background_rgba(Some(&fill));
    tag.set_foreground_rgba(Some(&crate::palette::ink_on(fill)));
    tag.set_priority(table.size() - 1);
    tag
}

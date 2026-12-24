//! Keeping both panes of a split where they were across a reload (TDD 3.2c).
//!
//! The split's scroll sync makes one pane follow the other, so a re-render used to place
//! the preview from the editor's top line. That is not where the preview was whenever the
//! editor could not follow it: near the end of a document the editor is at its furthest
//! scroll while the preview still has a section to go. So a reload reads each pane's own
//! place first, puts each back, and holds the sync until both have landed. The hold then
//! ends without a projection, unlike a toggle's (`scrollsync::release_split_sync`): the
//! panes are where the reader had them, and the next scroll in either brings the other.

use super::*;
use crate::preview::{scrib_render_data, OnSettled};
use crate::readingpos;
use crate::saferizer::viewport::{has_viewport, ViewportTopIter};
use crate::winstate::{PreviewPlace, ReloadHold, SplitPlace};

fn preview_view(st: &TabState) -> Option<crate::codeview::CodePreviewView> {
    st.split.preview_scroller()?.child()?.downcast().ok()
}

/// The preview buffer line that shows source line `line`, in the render `view` holds now.
/// `None` when the source has fewer lines.
fn shown_line(view: &crate::codeview::CodePreviewView, line: usize) -> Option<i32> {
    let rd = scrib_render_data(view)?;
    let rd = rd.borrow();
    let start = readingpos::source_line_start(&rd.original_owned, line)?;
    let at = readingpos::line_to_preview_char(
        &rd.waypoint_map_inv,
        &rd.shifts,
        &rd.original_owned,
        start,
    );
    Some(view.buffer().iter_at_offset(at).line())
}

/// Record that the preview has just been rendered again under the editor's lead, and is
/// on its way to the editor's place until it settles.
pub(super) fn note_following(st: &TabState) {
    let Some(view) = preview_view(st) else {
        return;
    };
    let render = scrollsync::next_generation(st);
    st.scroll.following_render.set(Some(render));
    let tab = st.id;
    // Cleared as well when the view goes away before it has settled.
    let settled = OnSettled::new(move || {
        if let Some(st) = crate::winstate::tab_by_id(tab) {
            if st.scroll.following_render.get() == Some(render) {
                st.scroll.following_render.set(None);
            }
        }
    });
    crate::farscroll::after_scroll_settles(view.upcast_ref(), move |_| drop(settled));
}

/// Where both panes are, before the text under them is replaced. `None` outside Split,
/// before the panes have been laid out, and while the preview is still on its way to the
/// editor's place, which is then the only one there is.
pub(super) fn capture(window: &ApplicationWindow, st: &TabState) -> Option<SplitPlace> {
    scrollsync::split_scrollers(window)?;
    // The previous reload has not put the panes back yet: they still belong where it is
    // taking them.
    if let Some(hold) = current_hold(st) {
        return Some(hold.place);
    }
    if st.scroll.following_render.get().is_some() {
        return None;
    }
    let view = preview_view(st)?;
    if !has_viewport(view.upcast_ref()) || !has_viewport(st.editor.upcast_ref()) {
        return None;
    }
    let top = ViewportTopIter::of(&view);
    let source_line = {
        let rd = scrib_render_data(&view)?;
        let rd = rd.borrow();
        let pos = readingpos::from_preview_char(&rd.waypoint_map, &rd.shifts, top.offset());
        readingpos::source_line(&rd.original_owned, pos)
    };
    Some(SplitPlace {
        editor: scrollsync::editor_top(st),
        preview: PreviewPlace {
            source_line,
            lines_below: top.line() - shown_line(&view, source_line)?,
            into: view.visible_rect().y() - view.line_yrange(&top).0,
        },
    })
}

/// Put both panes back at `place` once the new text is in them, and leave `leader` leading
/// the sync, which starts again when they have landed.
pub(super) fn restore(st: &TabState, place: SplitPlace, leader: ScrollDriver) {
    let (Some(view), Some(preview_sw)) = (preview_view(st), st.split.preview_scroller()) else {
        return;
    };
    let generation = scrollsync::hold_split_sync(st);
    st.scroll.driver.set(leader);
    st.scroll.input_since_hold.set(false);
    st.scroll
        .reload_hold
        .set(Some(ReloadHold { generation, place }));

    scrollsync::restore_editor_top(st, place.editor);
    let (line, into) = match shown_line(&view, place.preview.source_line) {
        Some(line) => (line + place.preview.lines_below, place.preview.into),
        // The file is now shorter than the reader's place: its last line, which the
        // restore clamps to.
        None => (view.buffer().line_count() - 1, 0),
    };
    #[expect(
        clippy::disallowed_methods,
        reason = "a reading-position restore: a reload puts the preview back where it was and must not lead (Reading-Position Preservation CAM)"
    )]
    crate::preview::restore_refilled_preview_to_line(&preview_sw, line.max(0), into);

    // Released when the last of the two lets go of it, or is dropped with its view.
    let tab = st.id;
    let landed = Rc::new(OnSettled::new(move || release(tab, generation)));
    for pane in [view.upcast_ref::<gtk::TextView>(), st.editor.upcast_ref()] {
        let landed = Rc::clone(&landed);
        crate::farscroll::after_scroll_settles(pane, move |_| drop(landed));
    }
}

/// The reload hold in force. Anything that ended or replaced the hold ended this too.
fn current_hold(st: &TabState) -> Option<ReloadHold> {
    st.scroll
        .reload_hold
        .get()
        .filter(|hold| st.scroll.held.get() == Some(hold.generation))
}

/// Both panes are back. What GTK reports late about where they stand is not a scroll.
fn release(tab: crate::winstate::TabId, generation: u64) {
    let Some(st) = crate::winstate::tab_by_id(tab) else {
        return;
    };
    if st.scroll.held.get() != Some(generation) {
        return;
    }
    let stand = |sw: &gtk::ScrolledWindow| (sw.vadjustment().value(), sw.vadjustment().upper());
    st.scroll.ed_last.set(stand(&st.split.editor_scroller()));
    if let Some(sw) = st.split.preview_scroller() {
        st.scroll.pv_last.set(stand(&sw));
    }
    end(&st);
}

fn end(st: &TabState) {
    st.scroll.held.set(None);
    st.scroll.reload_hold.set(None);
}

/// End a reload's hold early because the reader has scrolled the pane that leads: they
/// have moved on from the place it was keeping, and the other pane has to follow them.
/// The caller has seen that pane move; no other hold ends this way.
pub(super) fn yield_to_reader(st: &TabState) {
    if current_hold(st).is_none() || !st.scroll.input_since_hold.get() {
        return;
    }
    if let Some(view) = preview_view(st) {
        crate::preview::abandon_far_restore(&view);
    }
    crate::preview::abandon_far_restore(&st.editor);
    end(st);
}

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
use crate::preview::lineanchor::LineAnchor;
use crate::preview::{scrib_render_data, OnSettled};
use crate::readingpos;
use crate::saferizer::viewport::{has_viewport, ViewportTopIter};
use crate::winstate::{EditorTop, HeldPlace, PlaceHold, PreviewPlace, SplitPlace};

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
    scrollsync::mark_until_settled(
        st,
        view.upcast_ref(),
        |st| &st.scroll.following_render,
        |_, _| {},
    );
}

/// Where both panes are, before the text under them is replaced. `None` outside Split,
/// before the panes have been laid out, and while the preview is still on its way to the
/// editor's place, which is then the only one there is.
pub(super) fn capture(window: &ApplicationWindow, st: &TabState) -> Option<SplitPlace> {
    scrollsync::split_scrollers(window)?;
    // The previous reload has not put the panes back yet: they still belong where it is
    // taking them.
    let kept = match current_hold(st).map(|hold| hold.place) {
        Some(HeldPlace::Reload(place)) => return Some(place),
        Some(HeldPlace::SameText(tops)) => Some(tops),
        None => None,
    };
    if st.scroll.following_render.get().is_some() {
        return None;
    }
    let view = preview_view(st)?;
    if !has_viewport(view.upcast_ref()) || !has_viewport(st.editor.upcast_ref()) {
        return None;
    }
    // The line at the top and how much of it is above the edge: of the text a zoom or a
    // resize is still putting back, if one is, and otherwise of what is shown.
    let stands = |view: &gtk::TextView, kept: Option<LineAnchor>| match kept {
        Some(at) => {
            let at = at.iter_in(&view.buffer());
            (at, view.iter_location(&at).y() - view.line_yrange(&at).0)
        }
        None => {
            let top = ViewportTopIter::of(view);
            (top, view.visible_rect().y() - view.line_yrange(&top).0)
        }
    };
    let (top, into) = stands(view.upcast_ref(), kept.and_then(|tops| tops.preview));
    let editor = stands(st.editor.upcast_ref(), kept.and_then(|tops| tops.editor));
    let source_line = {
        let rd = scrib_render_data(&view)?;
        let rd = rd.borrow();
        let pos = readingpos::from_preview_char(&rd.waypoint_map, &rd.shifts, top.offset());
        readingpos::source_line(&rd.original_owned, pos)
    };
    Some(SplitPlace {
        editor: EditorTop {
            line: editor.0.line(),
            into: editor.1.max(0),
        },
        preview: PreviewPlace {
            source_line,
            lines_below: top.line() - shown_line(&view, source_line)?,
            into,
        },
    })
}

/// Put both panes back at `place` once the new text is in them, and leave `leader` leading
/// the sync, which starts again when they have landed.
pub(super) fn restore(st: &TabState, place: SplitPlace, leader: ScrollDriver) {
    let (Some(view), Some(preview_sw)) = (preview_view(st), st.split.preview_scroller()) else {
        return;
    };
    let generation = hold(st, HeldPlace::Reload(place));
    st.scroll.driver.set(leader);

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

    release_when_landed(st, generation);
}

/// Hold the sync over a move that puts the panes back at `place`.
pub(super) fn hold(st: &TabState, place: HeldPlace) -> u64 {
    let generation = scrollsync::hold_split_sync(st);
    st.scroll.input_since_hold.set(false);
    st.scroll.scrolled_early.set(false);
    st.scroll
        .place_hold
        .set(Some(PlaceHold { generation, place }));
    generation
}

/// End hold `generation` once no shown pane is moving any more.
pub(super) fn release_when_landed(st: &TabState, generation: u64) {
    // Released when the last of them lets go of it, or is dropped with its view.
    let tab = st.id;
    let landed = Rc::new(OnSettled::new(move || release(tab, generation)));
    for pane in &landing_panes(st) {
        let landed = Rc::clone(&landed);
        crate::farscroll::after_scroll_settles(pane, move |_| drop(landed));
    }
}

/// The panes a hold waits for.
fn landing_panes(st: &TabState) -> Vec<gtk::TextView> {
    let preview = preview_view(st).map(|view| view.upcast::<gtk::TextView>());
    // Not a hidden editor: it settles only at the wait's deadline, seconds later.
    let editor = st.view_mode.get().is_editor_visible();
    let editor = editor.then(|| st.editor.clone().upcast::<gtk::TextView>());
    preview.into_iter().chain(editor).collect()
}

/// Test-only: the hold's wait ends now, in whatever order the restores' own waits do.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn end_hold_wait(st: &TabState) {
    if let Some(generation) = st.scroll.held.get() {
        release(st.id, generation);
    }
}

/// The place hold in force. Anything that ended or replaced the hold ended this too.
pub(super) fn current_hold(st: &TabState) -> Option<PlaceHold> {
    st.scroll
        .place_hold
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
    // A restore puts back every other write to its pane until its own wait ends, so a sync
    // let loose before then is undone there. The two waits tick apart, and either can end
    // first, so this one asks rather than waits longer (GEP-117).
    let restoring = |view: &gtk::TextView| crate::preview::restore_under_way(view);
    if landing_panes(&st).iter().any(restoring) {
        release_when_landed(&st, generation);
        return;
    }
    if let Some(HeldPlace::SameText(tops)) = current_hold(&st).map(|hold| hold.place) {
        super::panestay::settle(&st, tops);
        if tops.editor.is_none() || tops.preview.is_none() {
            // One pane had no place of its own: it was following the other, and still is.
            st.scroll.place_hold.set(None);
            scrollsync::release_split_sync(tab, generation);
            return;
        }
    }
    let stand = |sw: &gtk::ScrolledWindow| (sw.vadjustment().value(), sw.vadjustment().upper());
    st.scroll.ed_last.set(stand(&st.split.editor_scroller()));
    if let Some(sw) = st.split.preview_scroller() {
        st.scroll.pv_last.set(stand(&sw));
    }
    end(&st);
    if st.scroll.scrolled_early.replace(false) {
        if let Some(window) = super::tabs::window_of_content_box(&st.content_box) {
            if state(&window).is_some_and(|front| front.id == tab) {
                scrollsync::queue_scroll_sync(&window);
            }
        }
    }
}

fn end(st: &TabState) {
    st.scroll.held.set(None);
    st.scroll.place_hold.set(None);
}

/// End a place hold early because the reader has scrolled the pane that leads: they
/// have moved on from the place it was keeping, and the other pane has to follow them.
/// The caller has seen that pane move; no other hold ends this way.
pub(super) fn yield_to_reader(st: &TabState) {
    if current_hold(st).is_some() && st.scroll.input_since_hold.get() {
        give_up(st, Some(st.scroll.driver.get()));
    }
}

/// End a hold over a new layout early because a command is about to go somewhere else.
pub(super) fn yield_to_navigation(st: &TabState) {
    let place = current_hold(st).map(|hold| hold.place);
    if matches!(place, Some(HeldPlace::SameText(_))) {
        give_up(st, None);
    }
}

/// `follow` is the pane the reader is scrolling: a restore there that takes their scroll
/// along goes on, or they would lose their place (`preview::take_over_by_scroll`). So does
/// a reload's while they are still at its place: a key can be waiting for text to be
/// measured, and what moved the pane may only have been the measuring.
fn give_up(st: &TabState, follow: Option<ScrollDriver>) {
    let reload = matches!(
        current_hold(st).map(|hold| hold.place),
        Some(HeldPlace::Reload(_))
    );
    let goes_on = |view: &gtk::TextView| {
        crate::preview::restore_follows_reader(view)
            || (reload && crate::preview::restore_under_way(view))
    };
    let abandon = |view: &gtk::TextView, pane: ScrollDriver| {
        if follow != Some(pane) || !goes_on(view) {
            crate::preview::abandon_far_restore(view);
        }
    };
    if let Some(view) = preview_view(st) {
        abandon(view.upcast_ref(), ScrollDriver::Preview);
        // Its own re-anchor after a change of width, which may not have run yet.
        view.cancel_scheduled_scroll();
    }
    abandon(st.editor.upcast_ref(), ScrollDriver::Editor);
    end(st);
}

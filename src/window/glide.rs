//! The preview's way over a picture the reader scrolls past in the editor (TDD 7.5i).
//!
//! A scroll of the editor across a picture's one line is a single step of the whole
//! picture's height in the preview, which shows nothing of it: the preview is taken there
//! over a few frames instead. Only the reader's own scroll is carried so; every other sync
//! writes the preview at once, and anything that takes either pane elsewhere ends the glide
//! where it stands.

use gtk::glib;
use gtk::prelude::*;

use super::scrollsync;
use crate::pictureglide;
use crate::preview::lineanchor::{anchor_at_y, LineAnchor};
use crate::preview::scrib_render_data;
use crate::saferizer::viewport::ViewportTopIter;
use crate::winstate::{Glide, ScrollDriver, TabState};

/// How soon after the reader's scroll, or after the last movement that was it, the editor's
/// movement is still that scroll, in microseconds: GTK may apply it a few frames later, and
/// a flick coasts on for seconds with no more input.
const HAND_US: i64 = 250_000;

/// The reader has done something in `pane`: scrolled it by hand, or `scrolls` not.
pub(super) fn note_input(st: &TabState, pane: ScrollDriver, scrolls: bool) {
    let by_hand = pane == ScrollDriver::Editor && scrolls;
    st.scroll
        .hand_scrolled
        .set(by_hand.then(glib::monotonic_time));
    if pane != ScrollDriver::Editor {
        stop(st);
    }
}

/// The editor has moved: if by the reader's scroll, that scroll is still going on.
pub(super) fn note_editor_moved(st: &TabState) {
    if by_hand(st) {
        st.scroll.hand_scrolled.set(Some(glib::monotonic_time()));
    }
}

/// Whether what moves the editor now is the reader's scroll of it.
fn by_hand(st: &TabState) -> bool {
    st.scroll
        .hand_scrolled
        .get()
        .is_some_and(|at| glib::monotonic_time() - at < HAND_US)
}

/// Something other than the reader's scroll is placing the panes: the preview stays where it
/// is for that to move, and what follows is written at once. Answers whether a glide was cut
/// short, which leaves the preview nowhere the editor is.
pub(super) fn stop(st: &TabState) -> bool {
    st.scroll.hand_scrolled.set(None);
    st.scroll.glide.take().is_some()
}

/// The text the preview is on its way to.
pub(super) fn bound_for(st: &TabState) -> Option<LineAnchor> {
    st.scroll.glide.get().map(|glide| glide.bound_for)
}

/// Whether the desktop lets the preview be seen to move. Not the Play Animations choice,
/// which is about the document's animated images.
fn motion_allowed(widget: &gtk::Widget) -> bool {
    crate::widgets::motionpref::motion_allowed(&widget.settings())
        && !crate::platform::system_reduced_motion().unwrap_or(false)
}

/// Whether going to `target` would leap over much of a picture in `view`.
fn leaps_a_picture(view: &gtk::TextView, adj: &gtk::Adjustment, target: f64) -> bool {
    let Some(rd) = view
        .downcast_ref::<crate::codeview::CodePreviewView>()
        .and_then(scrib_render_data)
    else {
        return false;
    };
    let buffer = view.buffer();
    let rd = rd.borrow();
    rd.image_tints.iter().any(|(anchor, _)| {
        if anchor.is_deleted() {
            return false;
        }
        let (y, height) = view.line_yrange(&buffer.iter_at_child_anchor(anchor));
        let top = ViewportTopIter::value_for_top_y(view, y);
        pictureglide::leaps_over(
            adj.value(),
            target,
            adj.page_size(),
            (top, top + f64::from(height)),
        )
    })
}

/// Take the preview to `target` over a few frames, if the reader's scroll of the editor is
/// what sends it there and it would otherwise leap a picture, or is already on its way. The
/// caller writes `target` itself when this answers `false`.
pub(super) fn carry(
    st: &TabState,
    preview: &gtk::ScrolledWindow,
    view: &gtk::TextView,
    target: f64,
) -> bool {
    let adj = preview.vadjustment();
    let gliding = st.scroll.glide.get();
    let bound_for = || {
        let top_y = ViewportTopIter::top_y_for_value(view, target);
        anchor_at_y(view, top_y)
    };
    if let Some(glide) = gliding {
        // The same target again is a later frame's projection, not a further scroll.
        if (glide.target - target).abs() >= 0.5 {
            st.scroll.glide.set(Some(Glide {
                target,
                bound_for: bound_for(),
                left: glide.left.max(pictureglide::RETARGETED_US),
                ..glide
            }));
        }
        return true;
    }
    // The size of the step first, so that an ordinary scroll looks at no picture.
    let far = (target - adj.value()).abs() > adj.page_size() / 3.0;
    if !by_hand(st)
        || !far
        || !leaps_a_picture(view, &adj, target)
        || !motion_allowed(preview.upcast_ref())
    {
        return false;
    }
    let Some(clock) = preview.frame_clock() else {
        return false;
    };
    let generation = scrollsync::next_generation(st);
    st.scroll.glide.set(Some(Glide {
        generation,
        target,
        bound_for: bound_for(),
        written: adj.value(),
        frame: clock.frame_time(),
        left: pictureglide::GLIDE_US,
    }));
    let tab = st.id;
    preview.add_tick_callback(move |preview, clock| {
        let Some(st) = crate::winstate::tab_by_id(tab) else {
            return glib::ControlFlow::Break;
        };
        frame(&st, preview, clock.frame_time(), generation)
    });
    true
}

/// One frame of glide `generation`.
pub(super) fn frame(
    st: &TabState,
    preview: &gtk::ScrolledWindow,
    now: i64,
    generation: u64,
) -> glib::ControlFlow {
    let Some(glide) = st.scroll.glide.get().filter(|g| g.generation == generation) else {
        return glib::ControlFlow::Break;
    };
    let adj = preview.vadjustment();
    let interrupted = st.scroll.driver.get() != ScrollDriver::Editor
        || st.scroll.held.get().is_some()
        || st.scroll.navigating.get().is_some()
        || !preview.is_mapped()
        || (adj.value() - glide.written).abs() > 1.0;
    if interrupted {
        st.scroll.glide.set(None);
        // Whatever moved the preview, the editor still leads: left alone it would stand
        // part of the way over the picture until the next scroll.
        if st.scroll.driver.get() == ScrollDriver::Editor {
            scrollsync::queue_sync_of(st);
        }
        return glib::ControlFlow::Break;
    }
    let (at, left) = pictureglide::step(adj.value(), glide.target, now - glide.frame, glide.left);
    // Guarded as the sync's own write is: the echo is not the preview's reader.
    st.scroll.guard.set(true);
    crate::saferizer::scrollpos::jump(&adj, at);
    st.scroll.guard.set(false);
    st.scroll.pv_last.set((adj.value(), adj.upper()));
    if left > 0 {
        st.scroll.glide.set(Some(Glide {
            written: adj.value(),
            frame: now,
            left,
            ..glide
        }));
        return glib::ControlFlow::Continue;
    }
    st.scroll.glide.set(None);
    // Its place was held as the destination; read it now that it is there.
    super::panestay::note_scrolled(st);
    glib::ControlFlow::Break
}

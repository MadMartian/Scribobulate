//! Scroll-position capture and validation-safe restore for the preview/editor
//! scrollers. All restores go through a `GtkTextMark` + `scroll_to_mark` (never a
//! one-shot adjustment `set_value`), the pattern that survives GtkTextView's lazy
//! line-height validation without wedging input (ScrAP-14/22/65).
//!
//! **Every restore here takes a LINE, never a fraction.** The fraction-based pair
//! this module used to carry (`adj_fraction`/`set_adj_fraction` and the
//! `restore_preview_scroll` built on them) is gone: a fraction is a ratio of
//! view-specific content heights, so carrying a reading position across two panes
//! that never share a height lost precision on every crossing and ACCUMULATED it
//! over repeated view-mode round trips. What crosses that boundary now is a
//! `readingpos::DocPosition` — a document coordinate both panes can resolve — and
//! each pane converts it to its own line before calling in here.

use super::lineanchor::LineAnchor;
use super::qdata::scrib_render_data;
use super::refillnav;
use crate::codeview::CodePreviewView;
use crate::saferizer::viewport::ViewportTopIter;
use gtk::prelude::*;
use gtk::{ScrolledWindow, TextView};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// Scroll a preview scroller (a `ScrolledWindow` wrapping the `CodePreviewView`) so
/// the heading at document-order index `doc_index` sits at the top of the view.
///
/// The target comes from the per-render `RenderData.heading_sites` (same document
/// order as `outline::extract_headings`), so the outline's `doc_index` maps straight
/// to a scroll target without re-parsing.  A no-op if the scroller does not wrap a
/// preview view or the index is out of range (e.g. headings changed).
///
/// **Returns the folds that must be expanded**, when the heading is inside a
/// collapsed disclosure (empty otherwise). This function still scrolls in that case — to the
/// disclosure's summary line, the nearest position the reader can see — so the
/// caller that cannot expand (there is no reader fold state to write in the export
/// sink, and none in a test) still lands somewhere honest rather than nowhere. The
/// caller that CAN expand (rubric 12.22) re-issues the scroll afterwards.
///
/// Scrolling goes through a `GtkTextMark` + `scroll_to_mark`, NOT `scroll_to_iter`:
/// `scroll_to_iter` scrolls *immediately* using whatever line heights are computed
/// so far, but line-height validation runs in an idle pass.  Called right after a
/// re-render or while the `GtkPaned` is still settling, it pushed the adjustment
/// into an as-yet-unvalidated region — the preview went blank-gray and GTK spammed
/// "snapshot … without a current allocation" every frame (GTK4Rs/AP-22).  `scroll_to_mark`
/// records the target and defers the scroll until after validation, which is robust.
pub(crate) fn scroll_preview_to_heading(
    sw: &ScrolledWindow,
    doc_index: usize,
) -> Vec<crate::fold::FoldKey> {
    let Some(site) = sw
        .child()
        .and_then(|c| c.downcast::<CodePreviewView>().ok())
        .and_then(|view| {
            let site = scrib_render_data(&view)?
                .borrow()
                .heading_sites
                .get(doc_index)
                .cloned()?;
            // The view owns the coalesced, validation-safe scroll (mark +
            // scroll_to_mark on an idle, with rapid re-targeting collapsed to the
            // latest) — GTK4Rs/AP-22.
            #[expect(
                clippy::disallowed_methods,
                reason = "the heading seam, itself banned: its only caller is panescroll::preview_to_heading, which leads first"
            )]
            view.scroll_to_buffer_offset(site.offset);
            Some(site)
        })
    else {
        return Vec::new();
    };
    site.hidden_by.to_vec()
}

/// Scroll a preview scroller (a `ScrolledWindow` wrapping the `CodePreviewView`)
/// so the heading whose anchor slug matches `fragment` sits at the top of the
/// view, consulting **that view's own** `RenderData.heading_map` — the same map
/// a same-document `#anchor` click reads in `preview/interactions.rs`. Returns
/// whether a match was found; a `false` is not itself an error — the caller
/// decides what "no such heading" means (today, `window::linknav` treats an
/// unmatched cross-document fragment exactly like a same-document anchor that
/// slugs to nothing: silent, the document simply opens at the top).
///
/// Same mark-based `scroll_to_buffer_offset` [`scroll_preview_to_heading`] uses,
/// for the same reason (GTK4Rs/AP-22). This is called right after a fresh render (a
/// just-created tab) or a just-materialized deferred one — exactly the moment
/// line heights are least likely to be validated yet — so a one-shot
/// `scroll_to_iter` here would risk the blank-gray / "without a current
/// allocation" hazard; `scroll_to_mark` defers the actual scroll until
/// validation catches up.
pub(crate) fn scroll_preview_to_fragment(sw: &ScrolledWindow, fragment: &str) -> bool {
    let Some(view) = sw
        .child()
        .and_then(|c| c.downcast::<CodePreviewView>().ok())
    else {
        return false;
    };
    let Some(rd) = scrib_render_data(&view) else {
        return false;
    };
    let offset = rd
        .borrow()
        .heading_map
        .resolve(fragment)
        .map(|(_, offset)| offset);
    match offset {
        Some(offset) => {
            #[expect(
                clippy::disallowed_methods,
                reason = "the fragment seam: its navigating caller is panescroll::preview_to_fragment, which leads first"
            )]
            view.scroll_to_buffer_offset(offset);
            true
        }
        None => false,
    }
}

/// The buffer **line** the heading anchor `slug` sits on in this preview, or
/// `None` when the slug names no heading of the document currently rendered
/// there.
///
/// One caller, in the Back/Forward history (TDD §23), and it needs the *line*
/// rather than the offset `heading_map` stores: it compares this against the
/// reader's live reading line to decide whether they have moved off the heading
/// their current entry already names, and so whether stamping a departure would
/// downgrade a re-establishable slug to a bare line for nothing. Reading it here
/// rather than at that call site keeps `RenderData` a preview concern, exactly as
/// `scroll_preview_to_fragment` does for the scroll itself.
pub(crate) fn preview_heading_line(sw: &ScrolledWindow, slug: &str) -> Option<i32> {
    let view = sw.child()?.downcast::<CodePreviewView>().ok()?;
    let offset = scrib_render_data(&view)?
        .borrow()
        .heading_map
        .resolve(slug)
        .map(|(_, offset)| offset)?;
    Some(view.buffer().iter_at_offset(offset).line())
}

/// The anchor slugs of every heading this preview currently renders, or `None`
/// when it has not rendered a document yet.
///
/// **The `None` and the empty set are different answers and a caller must not
/// collapse them.** Its one consumer degrades Back/Forward entries whose heading
/// the document no longer has (TDD 23.14); reading "no preview built yet" — a
/// deferred tab — as "this document has no headings" would degrade every entry
/// for a tab whose headings are simply not computed, which is the same class of
/// mistake as GTK4Rs/AP-34.
pub(crate) fn preview_heading_slugs(sw: &ScrolledWindow) -> Option<HashSet<String>> {
    let view = sw.child()?.downcast::<CodePreviewView>().ok()?;
    let rd = scrib_render_data(&view)?;
    let slugs = rd.borrow().heading_map.slugs();
    Some(slugs)
}

/// The top visible buffer line of a preview/editor scroller (a `ScrolledWindow`
/// wrapping a `GtkTextView`). A *line* anchor, not a pixel fraction: it is
/// invariant across a zoom re-render (identical content, only rescaled), so a
/// same-buffer restore lands the exact same line back at the top — unlike a
/// `value/(upper−page_size)` fraction, which mixes tall (heading) and short
/// (blank) line heights and therefore drifts upward on a zoom re-render
/// (GTK4Rs/AP-14). Capture BEFORE mutating the buffer,
/// while the old layout is still valid. `None` when the scroller does not wrap a
/// `GtkTextView`.
pub(crate) fn preview_top_line(sw: &ScrolledWindow) -> Option<i32> {
    let child = sw.child()?;
    if let Ok(cpv) = child.clone().downcast::<CodePreviewView>() {
        return Some(cpv.reading_line());
    }
    preview_reading_anchor(sw).map(LineAnchor::line)
}

/// [`preview_top_line`] with the character at the top edge in it: what a re-render puts
/// back (`lineanchor`). Builds the top line's display, so not from `size_allocate`.
pub(crate) fn preview_reading_anchor(sw: &ScrolledWindow) -> Option<LineAnchor> {
    let child = sw.child()?;
    // The preview is a CodePreviewView, which tracks a rapid-zoom-robust reading
    // anchor (its live top line, or the target of a still-settling programmatic
    // scroll) — GTK4Rs/AP-14.
    if let Ok(cpv) = child.clone().downcast::<CodePreviewView>() {
        return Some(cpv.reading_anchor());
    }
    let view = child.downcast::<TextView>().ok()?;
    // Same seam the `CodePreviewView` arm reaches through `reading_line` — a
    // hand-rolled `vadjustment().value()` + `line_at_y` answers with the buffer's
    // LAST line on a view that has not been allocated (GTK4Rs/AP-263).
    Some(LineAnchor::line_start(
        crate::saferizer::viewport::ViewportTopIter::of(&view).line(),
    ))
}

/// Restore a `GtkTextView` scroller to an exact buffer `line`, validation-safe
/// and input-wedge-proof (GTK4Rs/AP-14 — researcher-sourced from
/// gtktextview.c 4.6.9). Deferred to an idle where it:
///   1. scrolls to a left-gravity mark at `line` (yalign 0 = top). The
///      vadjustment's `upper` is finalised by `scroll_to_mark`'s internal
///      `flush_scroll` → `validate_yrange` — the ONLY validation force on this
///      path. (A prior `line_yrange(end)` pre-read used to precede this as a
///      supposed primer; the researcher confirmed against GTK 4.6.9 that
///      `gtk_text_view_get_line_yrange` validates NOTHING on any path — pure
///      cached-height btree read — so it was vestigial and has been removed;
///      ANTI-PATTERNS deferred-work meta-pattern, myth-bust #1.) A stale (too
///      small) `upper` both biases the restore toward the top (the zoom
///      scroll-drift) and lets `scroll_to_mark`'s `animate_to_value` freeze the
///      range collapsed — `size_allocate` skips `set_vadjustment_values` while
///      the adjustment is animating (gtktextview.c:4660), so `upper − page_size`
///      stays ≈ 0 and the wheel + PageUp/PageDown all go dead (the
///      input-wedge);
///   2. applies a NON-animating `set_value` clamp — belt-and-braces that
///      re-enables the size-allocate adjustment refresh a running animation
///      would otherwise keep suppressed, so a collapsed range can never persist.
///
/// This is the exact pattern `CodePreviewView::scroll_to_buffer_offset` already
/// proved for outline navigation (GTK4Rs/AP-22).
///
/// **Deferred-idle discipline (GTK4Rs/AP-128).** The idle must WEAK-capture the view
/// and the scroller, and re-check `is_realized()` after upgrading. A strong
/// capture pins the widget alive as an *unrooted zombie* past `window.destroy()`
/// — unrealize is synchronous, finalize is not — and this idle then drives
/// `scroll_to_mark` on a view whose surface is gone (SIGSEGV). Note that
/// `upgrade()` succeeding is NOT the guard: the zombie upgrades fine, precisely
/// because this closure is what is keeping it alive. `CodePreviewView` gets both
/// halves plus coalescing and a cancel-on-reschedule from its
/// `schedule_scroll_idle` choke point; a base `GtkTextView` (the source editor)
/// has no `imp` slot to cancel through, so the two halves are applied here.
fn restore_textview_scroll_to_line(
    sw: &ScrolledWindow,
    view: &TextView,
    at: impl Into<LineAnchor>,
) {
    let at: LineAnchor = at.into();
    // Newest restore wins: one still waiting for an allocation stands down once a later
    // one has been issued, so a slow first layout can never land an OLD line over the
    // position a later switch or navigation asked for.
    let generation = RESTORE_GENERATION.get(view).unwrap_or(0).wrapping_add(1);
    RESTORE_GENERATION.set(view, generation);
    let current = move |view: &TextView| RESTORE_GENERATION.get(view) == Some(generation);
    // And the reader stands every restore down: the idle below cannot run until GTK has
    // laid the whole document out — seconds, on a large one — and a reader who clicked
    // or pressed a key meanwhile is somewhere this restore must not drag them from
    // (Ctrl+End, a click mid-document, then this restore's line 0).
    let place = crate::farscroll::ReaderPlace::of(view);
    RESTORE_IN_FLIGHT.set(view, Some(at.line().max(0)));
    let settle_or_drop = move |view: &TextView, landed: bool| {
        if current(view) {
            if landed {
                watch_restore_arrival(view, generation, place, at);
            } else {
                RESTORE_IN_FLIGHT.set(view, None);
            }
        }
    };
    let sw_weak = sw.downgrade();
    let view_weak = view.downgrade();
    gtk::glib::idle_add_local_once(move || {
        // Liveness (upgrade) and rootedness (is_realized) are DIFFERENT questions
        // and both must be asked — GTK4Rs/AP-128's whole point.
        let (Some(view), Some(sw)) = (view_weak.upgrade(), sw_weak.upgrade()) else {
            return; // widget dropped before the idle ran
        };
        if !view.is_realized() || !current(&view) || !place.still_holds(&view) {
            settle_or_drop(&view, false);
            return; // torn down, superseded, or the reader has moved — nothing to scroll
        }
        // **The allocation gate the preview's twin has** (`CodePreviewView::run_scroll_work`):
        // mapped is not allocated, and a `scroll_to_mark` issued before the first layout
        // pass is consumed against no viewport. Re-issued on the first frame that has one,
        // bounded by wall clock, with the scroller held weakly because the tick is owned
        // by the view inside it.
        if view.visible_rect().height() <= 0 {
            let deadline = gtk::glib::monotonic_time()
                + i64::try_from(RESTORE_AWAIT_ALLOC.as_micros()).unwrap_or(i64::MAX);
            let sw_weak = sw.downgrade();
            view.add_tick_callback(move |widget, _| {
                let Some(view) = widget.downcast_ref::<TextView>() else {
                    return gtk::glib::ControlFlow::Break;
                };
                let Some(sw) = sw_weak.upgrade() else {
                    return gtk::glib::ControlFlow::Break;
                };
                // Hidden again (the reader switched on before the first layout) or
                // superseded: the next switch into this pane issues its own restore.
                if !view.is_realized()
                    || !view.is_mapped()
                    || !current(view)
                    || !place.still_holds(view)
                    || gtk::glib::monotonic_time() >= deadline
                {
                    settle_or_drop(view, false);
                    return gtk::glib::ControlFlow::Break;
                }
                if view.visible_rect().height() <= 0 {
                    return gtk::glib::ControlFlow::Continue;
                }
                scroll_textview_to_line(&sw, view, at);
                settle_or_drop(view, true);
                gtk::glib::ControlFlow::Break
            });
            return;
        }
        scroll_textview_to_line(&sw, &view, at);
        settle_or_drop(&view, true);
    });
}

/// The line an editor scroll restore is still travelling to, or `None` once it has
/// arrived, stopped, been superseded or been dropped.
///
/// `scroll_to_mark` on a mapped view ANIMATES (`gtk_adjustment_animate_to_value` in
/// gtktextview.c), so for a while after the restore is issued the live top line is
/// still the old one. A view-mode switch in that window that re-reads the live top
/// takes that old line for the reader's position (GTK4Rs/AP-14, here on the editor).
/// MEASURED on a starved Windows runner: the editor restore to line 79 had not yet
/// moved when the next switch read the editor's top, the reader's position became
/// line 0, and every later switch kept it there. The view-mode hand-off asks this
/// before trusting the live top (`window::scrollsync::content_reading_position`).
pub(crate) fn editor_restore_in_flight(view: &TextView) -> Option<i32> {
    RESTORE_IN_FLIGHT.get(view).flatten()
}

/// The reader has scrolled the editor themselves: a restore still on its way there stands
/// down, as it does for a caret they move.
///
/// The wheel and the scrollbar move no caret, and a restore waits until GTK has measured the
/// whole document (seconds on a long one). It then took the reader back from where they had
/// scrolled to, and a view-mode switch in the meantime handed on the place the restore was
/// for instead of theirs.
pub(crate) fn reader_scrolled_editor(view: &TextView, by: HandScroll) {
    if editor_restore_in_flight(view).is_some() {
        let next = RESTORE_GENERATION.get(view).unwrap_or(0).wrapping_add(1);
        RESTORE_GENERATION.set(view, next);
        RESTORE_IN_FLIGHT.set(view, None);
    }
    take_over_by_scroll(view, by);
}

/// Clear [`editor_restore_in_flight`] once the scroll the restore just issued has played
/// out: the top line reached, or the adjustment moved and then held still for two
/// frames. Holding still before it ever moved is NOT arrival, since that is exactly the
/// state of an animation whose first frame has not run yet. Bounded by
/// [`RESTORE_AWAIT_ALLOC`] so a target the view can never show (the last lines of a
/// short document) cannot hold the flag for long.
///
/// A scroll that never starts is issued again. One issued on the frame a view first has a
/// height can be lost: the adjustment is reconfigured once more and never moves (MEASURED, GTK 4.6.9 on X11, a release build: the first switch
/// from Preview to Split left both panes at the top in 3 of 8 launches). The reader's own
/// scroll or caret move ends it, as it does the restore.
fn watch_restore_arrival(
    view: &TextView,
    generation: u64,
    place: crate::farscroll::ReaderPlace,
    at: LineAnchor,
) {
    let target = RESTORE_IN_FLIGHT.get(view).flatten();
    let deadline = gtk::glib::monotonic_time()
        + i64::try_from(RESTORE_AWAIT_ALLOC.as_micros()).unwrap_or(i64::MAX);
    let last = std::cell::Cell::new(view.vadjustment().map(|a| a.value()));
    let moved = std::cell::Cell::new(false);
    let still = std::cell::Cell::new(0u8);
    let unstarted = std::cell::Cell::new(0u8);
    let reissues = std::cell::Cell::new(0u8);
    view.add_tick_callback(move |widget, _| {
        let Some(view) = widget.downcast_ref::<TextView>() else {
            return gtk::glib::ControlFlow::Break;
        };
        if RESTORE_GENERATION.get(view) != Some(generation) {
            return gtk::glib::ControlFlow::Break; // a newer restore owns the flag
        }
        let value = view.vadjustment().map(|a| a.value());
        if value != last.get() {
            moved.set(true);
            still.set(0);
        } else if moved.get() {
            still.set(still.get().saturating_add(1));
        }
        last.set(value);
        let arrived = Some(crate::saferizer::viewport::ViewportTopIter::of(view).line()) == target;
        if arrived
            || still.get() >= 2
            || !view.is_mapped()
            || gtk::glib::monotonic_time() >= deadline
        {
            RESTORE_IN_FLIGHT.set(view, None);
            return gtk::glib::ControlFlow::Break;
        }
        if !moved.get() && reissues.get() < MAX_RESTORE_REISSUES && place.still_holds(view) {
            unstarted.set(unstarted.get() + 1);
            if unstarted.get() >= FRAMES_TO_START {
                unstarted.set(0);
                reissues.set(reissues.get() + 1);
                let sw = view.parent().and_downcast::<ScrolledWindow>();
                if let Some(sw) = sw {
                    scroll_textview_to_line(&sw, view, at);
                }
            }
        }
        gtk::glib::ControlFlow::Continue
    });
}

/// Frames a restore's scroll is given to make its first step before it is issued again.
/// An animation steps on the first frame after the one it was issued in.
const FRAMES_TO_START: u8 = 3;

/// How often an unstarted restore is issued again: a FAILURE bound, for a target the view
/// is already as near to as it can get (the last lines of a document), which never moves.
const MAX_RESTORE_REISSUES: u8 = 5;

/// How long an editor scroll restore waits for the view's first allocation: a FAILURE
/// bound, never the expected wait (GTK4Rs/AP-122). Wall clock, because the allocation
/// arrives with a layout pass on the frame clock.
///
/// It was 1 s, short enough for a starved machine to reach: a dropped restore leaves the
/// editor — the split's scroll driver — at the top, and it drags the preview there too
/// (the shape of the Windows CI failure where a preview to Side by Side switch took the
/// reader from line 79 to 0). The wait ends at the first allocated frame; what keeps a
/// long bound from leaving a stale tick behind is the generation check and the unmapped
/// check, not the deadline.
const RESTORE_AWAIT_ALLOC: std::time::Duration = std::time::Duration::from_secs(10);

/// The generation of the newest editor scroll restore issued on a view (see
/// `restore_textview_scroll_to_line`).
const RESTORE_GENERATION: crate::saferizer::qdata_key::QdataKey<u64> =
    crate::saferizer::qdata_key::QdataKey::new("scrib-scroll-restore-generation");

/// The line the newest editor scroll restore is travelling to (see
/// [`editor_restore_in_flight`]).
const RESTORE_IN_FLIGHT: crate::saferizer::qdata_key::QdataKey<Option<i32>> =
    crate::saferizer::qdata_key::QdataKey::new("scrib-scroll-restore-in-flight");

/// The scroll itself, on an allocated view: see [`restore_textview_scroll_to_line`].
fn scroll_textview_to_line(sw: &ScrolledWindow, view: &TextView, at: LineAnchor) {
    let buffer = view.buffer();
    let iter = at.iter_in(&buffer);
    // Reuse a single persistent mark (moved, never recreated) — mirrors
    // `CodePreviewView::scroll_to_buffer_offset` exactly; a create+delete each
    // call raced GTK's first-paragraph pinning and left the view at the top.
    // The shared idiom lives in `codeview::move_or_create_mark` (QA M-5).
    let mark = crate::codeview::move_or_create_mark(&buffer, "scrib-scroll-restore", &iter);
    // (1) authoritative, validation-safe scroll to the top of `line`;
    // scroll_to_mark's internal flush_scroll finalises `upper` (the only
    // validation force here — see the doc comment's myth-bust #1 note).
    #[expect(clippy::disallowed_methods)] // deliberate raw call — see clippy.toml
    view.scroll_to_mark(&mark, 0.0, true, 0.0, 0.0);
    // (2) non-animating clamp re-enables the size-allocate refresh path.
    let vadj = sw.vadjustment();
    let max = (vadj.upper() - vadj.page_size()).max(0.0);
    if vadj.value() > max {
        crate::saferizer::scrollpos::jump(&vadj, max);
    }
}

/// Restore a scroller to an exact buffer `line` — the *same-buffer* entry point
/// (a zoom re-render, or a Back/Forward traversal onto a recorded reading line),
/// where the rendered content is unchanged and an exact line anchor preserves the
/// reading position with none of the pixel-fraction drift. No-op for a
/// non-`GtkTextView` scroller.
///
/// **Line 0 is a destination like any other, and this function used to drop it.**
/// The early return said "`line <= 0` — already at/above the top", which is a
/// statement about the *caller* that only the zoom caller could make: it re-renders
/// a view that is already sitting where it is being restored to, so scrolling to
/// the top is genuinely redundant there. Back/Forward then reused this seam to
/// travel to a recorded place, where line 0 means "take the reader back to the top
/// of the document" — and the guard silently swallowed exactly the commonest case
/// of the feature, a table of contents at the head of the file: the reader is at
/// line 0 when they follow a TOC link, so Back had nowhere it was willing to go and
/// Forward then re-scrolled to the section they were already on. Both directions
/// looked broken while the history underneath was correct (GEP-53).
///
/// A negative line is still clamped rather than honoured — that is a *bad value*,
/// not a position — but 0 is scrolled to. Note the deliberately different contract
/// of the sibling [`restore_preview_scroll_to_line_fresh`], whose view is brand-new
/// and therefore genuinely at the top; it is not interchangeable with this one.
///
/// `at` is a line, or a line and the character in it at the top edge (`lineanchor`):
/// a zoom or theme change re-wraps a paragraph that fills many screens, and its first
/// row is not where a reader inside it was.
pub(crate) fn restore_preview_scroll_to_line(sw: &ScrolledWindow, at: impl Into<LineAnchor>) {
    let at: LineAnchor = at.into();
    let Some(child) = sw.child() else { return };
    // The preview is a CodePreviewView — reuse its proven, coalesced,
    // validation-forcing scroll (GTK4Rs/AP-22), targeting the buffer offset of `line`.
    if let Ok(cpv) = child.clone().downcast::<CodePreviewView>() {
        // A line past the end clamps to the last line's start, never to the top: the
        // text a re-render restores onto can be shorter than the one the line was read
        // from (an undo that removes the last line, with the reader parked on it).
        let offset = at.offset_in(&cpv.buffer());
        #[expect(
            clippy::disallowed_methods,
            reason = "the line seam, itself banned: its navigating caller is panescroll::preview_to_line, which leads first; its restoring callers preserve a place and must not lead (Reading-Position Preservation CAM)"
        )]
        cpv.scroll_to_buffer_offset(offset);
        return;
    }
    // Any other GtkTextView scroller — generic validation-safe restore.
    if let Ok(view) = child.downcast::<TextView>() {
        restore_textview_scroll_to_line(sw, &view, at);
    }
}

/// Restore a scroller to an exact buffer `line` on a **freshly-rendered** view — the
/// external-reload path rebuilds the whole preview widget, so its line heights are
/// unvalidated. The one-shot [`restore_preview_scroll_to_line`] fails for a FAR
/// target there: on a brand-new `GtkTextView`, `scroll_to_mark` →
/// `get_iter_location` → `find_line_top` sums CACHED (=0) heights from the buffer
/// start, so a mark ~20k lines down lands near the TOP (`flush_scroll`'s local
/// ±2×height validate never reaches the lines above it, and `pending_scroll` is a
/// ONE-SHOT that first-para pinning then defends near the top;
/// researcher-sourced from gtktextview.c/gtktextbtree.c 4.6.9).
///
/// Fix (researcher "pattern A", public API only): keep a left-gravity mark at the
/// target line and PROGRESSIVELY re-apply a NON-animating `set_value(line_yrange.y)`
/// as GTK validates heights top→down. `line_yrange(mark).y` grows monotonically
/// toward the true offset as the heights above the target fill in; each growth fires
/// the vadjustment's `notify::upper`, re-applying until `line_at_y(value)` lands on
/// the target line (or the range clamps at the bottom). Non-animating avoids the
/// `size_allocate` refresh freeze a running scroll animation causes
/// (gtktextview.c:4656-4660), and this is the normal scroll path (not a
/// pre-allocation `scroll_to_iter`), so it never re-enters GTK4Rs/AP-22.
///
/// `at` carries the character in the line as well (`lineanchor`): a paragraph long
/// enough to fill many screens is one line, so its start alone puts a reader deep inside
/// it back on its first row — the top, for a document that is one paragraph (TDD 3.2).
/// The line is landed first, which gives every line above it its height; the character
/// is then a near `scroll_to_mark`.
pub(crate) fn restore_preview_scroll_to_line_fresh(sw: &ScrolledWindow, at: LineAnchor) {
    if at.line() <= 0 && at.is_line_start() {
        return;
    }
    // The preview is a CodePreviewView, but every step here is generic GtkTextView
    // geometry (line_yrange / line_at_y / iter_at_mark), so treat it as its base.
    let Some(view) = sw.child().and_then(|c| c.downcast::<TextView>().ok()) else {
        return;
    };
    let into = Within::Pixels(0);
    restore_textview_scroll_to_line_progressive(sw, &view, at, into, Until::Settled);
}

/// Put the preview back at `at` after it was rendered again from the same text (a zoom, a
/// theme change), from the first frame it paints. [`restore_preview_scroll_to_line`] glides
/// there instead, and the page showed its top, and all it passed on the way, for some 15
/// frames (MEASURED on GTK 4.6.9). It still serves a page that is not on screen.
///
/// `first_line` is what [`FirstLine::of`] read before the render, for a page at its top.
pub(crate) fn restore_rerendered_preview(
    sw: &ScrolledWindow,
    at: LineAnchor,
    first_line: FirstLine,
) {
    if at == LineAnchor::line_start(0) {
        first_line.restore(sw);
        return;
    }
    let view = sw
        .child()
        .and_downcast::<CodePreviewView>()
        .filter(|view| view.is_mapped());
    let Some(view) = view else {
        #[expect(
            clippy::disallowed_methods,
            reason = "a reading-position restore: a re-render preserves the reader's place and must not lead (Reading-Position Preservation CAM)"
        )]
        restore_preview_scroll_to_line(sw, at);
        return;
    };
    view.cancel_scheduled_scroll();
    refillnav::refilled(view.upcast_ref());
    let into = Within::Pixels(0);
    restore_textview_scroll_to_line_progressive(sw, view.upcast_ref(), at, into, Until::Settled);
}

/// The place on its first line a page in the background is put back to when it is shown.
const FIRST_LINE_WHEN_SHOWN: crate::saferizer::qdata_key::QdataKey<FirstLine> =
    crate::saferizer::qdata_key::QdataKey::new("scrib-first-line-when-shown");

/// The reader's place in a preview that is dropped, for the one built instead.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DroppedPlace {
    pub(crate) at: LineAnchor,
    first_line: FirstLine,
}

impl DroppedPlace {
    pub(crate) fn of(sw: &ScrolledWindow) -> Option<Self> {
        Some(Self {
            at: preview_reading_anchor(sw)?,
            first_line: FirstLine::of(sw),
        })
    }

    /// The page's place against its first line, if it was on that line.
    pub(crate) fn on_first_line(self) -> Option<FirstLine> {
        (self.at == LineAnchor::line_start(0)).then_some(self.first_line)
    }
}

/// Where the page stands against its first line, for a restore to that line.
///
/// The line alone is not the place there. Above it is the page's top margin, and a line put
/// back by itself goes flush with the edge: a page at the very top came back one margin down,
/// with the band of its first heading cut (MEASURED on GTK 4.6.9 and 4.22.5: 0 px, then 16,
/// after a theme change, a zoom and a change of view alike).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FirstLine {
    /// Pixels of the line above the edge; negative while some of the margin shows.
    into: i32,
    /// The margin they were read against, which a zoom scales as it does the text.
    margin: i32,
}

impl FirstLine {
    /// The very top of the page, all of its margin showing.
    pub(crate) const VERY_TOP: Self = Self {
        into: -1,
        margin: 1,
    };

    /// As `sw`'s page stands or is being put; the very top for a page showing other text.
    pub(crate) fn of(sw: &ScrolledWindow) -> Self {
        let Some(view) = sw.child().and_downcast::<TextView>() else {
            return Self::VERY_TOP;
        };
        if let Some(waiting) = Self::waiting_for(&view) {
            return waiting;
        }
        let margin = view.top_margin();
        let top = ViewportTopIter::of(&view);
        let into = match place_still_to_come(&view) {
            Some((at, into)) if at == LineAnchor::line_start(0) => into,
            None if crate::saferizer::viewport::has_viewport(&view) && top.line() == 0 => {
                view.visible_rect().y() - view.line_yrange(&top).0
            }
            _ => -margin,
        };
        Self { into, margin }
    }

    /// Put `sw`'s page back there, from the first frame it paints.
    pub(crate) fn restore(self, sw: &ScrolledWindow) {
        let Some(view) = sw.child().and_downcast::<CodePreviewView>() else {
            return;
        };
        view.cancel_scheduled_scroll();
        if !view.is_mapped() {
            self.restore_when_shown(&view);
            return;
        }
        FIRST_LINE_WHEN_SHOWN.steal(&view);
        let into = self.into_of(view.upcast_ref());
        refillnav::refilled(view.upcast_ref());
        restore_textview_scroll_to_line_progressive(
            sw,
            view.upcast_ref(),
            LineAnchor::line_start(0),
            Within::Pixels(into),
            Until::Settled,
        );
    }

    /// [`Self::restore`] `view`'s page once it is shown, and answer [`Self::of`] with this
    /// until then. A page in the background cannot be put there: one never shown has no
    /// height to scroll in, and one shown before is put flush by GTK whenever it is laid out
    /// anew.
    fn restore_when_shown(self, view: &CodePreviewView) {
        view.adopt_programmatic_target(LineAnchor::line_start(0));
        if FIRST_LINE_WHEN_SHOWN.steal(view).is_none() {
            let handler: Rc<RefCell<Option<gtk::glib::SignalHandlerId>>> = Rc::default();
            let this = Rc::clone(&handler);
            let id = view.connect_map(move |view| {
                if let Some(id) = this.borrow_mut().take() {
                    view.disconnect(id);
                }
                let waiting = Self::waiting_for(view.upcast_ref());
                FIRST_LINE_WHEN_SHOWN.steal(view);
                let sw = view.parent().and_downcast::<ScrolledWindow>();
                if let (Some(waiting), Some(sw)) = (waiting, sw) {
                    waiting.restore(&sw);
                }
            });
            *handler.borrow_mut() = Some(id);
        }
        FIRST_LINE_WHEN_SHOWN.set(view, self);
    }

    /// What [`Self::restore_when_shown`] keeps for `view`, unless the page was sent elsewhere
    /// since.
    fn waiting_for(view: &TextView) -> Option<Self> {
        FIRST_LINE_WHEN_SHOWN
            .get(view)
            .filter(|_| !viewport_was_taken(view, LineAnchor::line_start(0)))
    }

    /// Put a page just built in `sw` there, with one scroll that any newer one replaces. A
    /// search or the split's scroll sync may move a new page at once, and a restore that held
    /// on until the page was measured undid that.
    pub(crate) fn restore_new_page(self, sw: &ScrolledWindow) {
        let Some(view) = sw.child().and_downcast::<CodePreviewView>() else {
            return;
        };
        view.adopt_programmatic_target(LineAnchor::line_start(0));
        view.schedule_scroll_idle(move |view| self.jump(view.upcast_ref()));
    }

    fn jump(self, view: &TextView) {
        if let Some(vadj) = view.vadjustment() {
            let value = view.top_margin() + self.into_of(view);
            crate::saferizer::scrollpos::jump(&vadj, f64::from(value.max(0)));
        }
    }

    fn into_of(self, view: &TextView) -> i32 {
        let scale = f64::from(view.top_margin()) / f64::from(self.margin.max(1));
        (f64::from(self.into) * scale).round() as i32
    }
}

/// What a reload in Preview puts back: the line at the top of the page with the character
/// there, and how many of the line's pixels are above the edge: fewer than none on the first
/// line, while some of the page's top margin shows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageTop {
    pub(crate) at: LineAnchor,
    into: i32,
    /// The part of a pixel beyond `into`, which a screen of scale 2 shows.
    fraction: f64,
}

impl PageTop {
    pub(crate) fn of(view: &CodePreviewView) -> Self {
        if let Some((at, into)) = place_still_to_come(view) {
            let sought = PLACE_BEING_MEASURED
                .get(view.upcast_ref::<TextView>())
                .flatten();
            let fraction = sought.map_or(0.0, |place| place.fraction);
            return Self { at, into, fraction };
        }
        let top = ViewportTopIter::of(view);
        let at = if restore_follows_reader(view) {
            LineAnchor::line_start(top.line())
        } else {
            view.resting_anchor()
        };
        // The page can stand elsewhere than the recorded line while a resize wraps it anew;
        // the character is then all there is to go by.
        let (into, fraction) = if top.line() == at.line() {
            (
                view.visible_rect().y() - view.line_yrange(&top).0,
                crate::saferizer::viewport::painted_fraction(view),
            )
        } else {
            (0, 0.0)
        };
        Self { at, into, fraction }
    }
}

/// [`restore_preview_scroll_to_line_fresh`] for a page that a reload has built again at the
/// width it had: to the pixel. By the character alone its row went flush with the edge, and
/// the page moved by the part of that row which had been out of view.
///
/// It holds on until the page is measured. Let go once the line was in place, GTK moved the
/// page off it in the same layout, and a long document showed another part of itself until
/// the measuring ended (MEASURED on GTK 4.6.9: 105438 px, then 1775 for about two seconds).
pub(crate) fn restore_reloaded_preview(sw: &ScrolledWindow, top: PageTop) {
    let Some(view) = sw.child().and_then(|c| c.downcast::<TextView>().ok()) else {
        return;
    };
    // A new page is at the very top already.
    if top.at.line() > 0 || top.into > -view.top_margin() {
        let into = Within::Painted {
            into: top.into,
            fraction: top.fraction,
        };
        restore_textview_scroll_to_line_progressive(sw, &view, top.at, into, Until::Settled);
    }
}

/// Put the editor back on `line` after a reload replaced its text, with `into` pixels of
/// the line above the viewport's top edge, as they were. The line heights are unvalidated,
/// as in a fresh view.
pub(crate) fn restore_reloaded_editor_to_line(sw: &ScrolledWindow, line: i32, into: i32) {
    let Some(view) = sw.child().and_then(|c| c.downcast::<TextView>().ok()) else {
        return;
    };
    if line > 0 || into > 0 {
        let at = LineAnchor::line_start(line);
        let into = Within::Pixels(into);
        restore_textview_scroll_to_line_progressive(sw, &view, at, into, Until::Settled);
    }
}

/// Restore a scroller to `line` after its view's buffer was **emptied and refilled in
/// place** — the full re-render of a disclosure toggle the fold splice refused (TDD
/// 2.26h). Neither restore above fits that shape alone: the widget and its adjustment
/// survive (so [`restore_preview_scroll_to_line_fresh`]'s premise of a brand-new view
/// fails) while every line height is unvalidated (so the warm one-shot
/// [`restore_preview_scroll_to_line`] stops part-way on a far target, GTK4Rs/AP-115,
/// GTK4Rs/AP-260).
///
/// It also owes what a rebuilt widget never needed: a scroll that was parked INSIDE GTK
/// before the rebuild is still parked. An outline jump scrolls to the persistent
/// `scrib-outline-target` mark; GTK keeps that request until the next
/// `scroll_to_mark` replaces it, the whole-buffer delete moved the mark to offset 0, and
/// the request then fires to the TOP of the document once the layout validates — after
/// this restore, which it overwrites. So the mark is moved to the reader's line and
/// scrolled to once, which replaces the stale request with a correct one, and the
/// progressive restore then carries the view the rest of the way.
///
/// `into` is how many pixels of the line were above the viewport's top edge, for a caller
/// that read the place off the pane it is refilling: without them the line is put flush
/// and everything the reader sees moves by up to a row (TDD 2.26i). Negative on the first
/// line when some of the page's top margin was showing, which is where a page not scrolled
/// at all stands; the refill leaves the margin above the edge.
pub(crate) fn restore_refilled_preview_to_line(sw: &ScrolledWindow, line: i32, into: i32) {
    let Some(view) = sw.child().and_then(|c| c.downcast::<TextView>().ok()) else {
        return;
    };
    refillnav::refilled(&view);
    let buffer = view.buffer();
    let target = line.clamp(0, (buffer.line_count() - 1).max(0));
    if let Some(mark) = buffer.mark(crate::codeview::OUTLINE_TARGET_MARK) {
        let iter = buffer
            .iter_at_line(target)
            .unwrap_or_else(|| buffer.end_iter());
        buffer.move_mark(&mark, &iter);
        #[expect(clippy::disallowed_methods)] // deliberate raw call — see clippy.toml
        view.scroll_to_mark(&mark, 0.0, true, 0.0, 0.0);
    }
    if line > 0 || into != 0 {
        let at = LineAnchor::line_start(line);
        let into = Within::Pixels(into);
        restore_textview_scroll_to_line_progressive(sw, &view, at, into, Until::Settled);
    }
}

/// The generation of the newest progressive restore issued on a view: a restore that
/// finds a newer one has superseded it retires itself (GTK4Rs/AP-172 — "am I still
/// current?", never "is the slot empty?").
const FAR_RESTORE_GENERATION: crate::saferizer::qdata_key::QdataKey<u64> =
    crate::saferizer::qdata_key::QdataKey::new("scrib-far-restore-generation");

/// The place the newest progressive restore on a view is travelling to, until it settles.
const FAR_RESTORE_IN_FLIGHT: crate::saferizer::qdata_key::QdataKey<Option<LineAnchor>> =
    crate::saferizer::qdata_key::QdataKey::new("scrib-far-restore-in-flight");

/// The place a progressive restore on `view` is still travelling to, `None` once it has
/// settled or when none was issued. A geometry change that lands meanwhile joins this
/// driver ([`CodePreviewView::reanchor_to_reading_line`]) instead of starting a second
/// writer over the same adjustment.
pub(crate) fn far_restore_in_flight(view: &impl IsA<TextView>) -> Option<LineAnchor> {
    FAR_RESTORE_IN_FLIGHT
        .get(view.upcast_ref::<TextView>())
        .flatten()
}

/// Give up the progressive restore still under way on `view`, if any: the reader has
/// scrolled the other pane of a split, which this one now follows.
pub(crate) fn abandon_far_restore(view: &impl IsA<TextView>) {
    let view = view.upcast_ref::<TextView>();
    let newer = FAR_RESTORE_GENERATION
        .get(view)
        .unwrap_or(0)
        .wrapping_add(1);
    FAR_RESTORE_GENERATION.set(view, newer);
    FAR_RESTORE_IN_FLIGHT.set(view, None);
    PLACE_BEING_MEASURED.set(view, None);
}

/// The place the newest progressive restore on a view is for, until GTK has measured the
/// whole page. It outlasts [`FAR_RESTORE_IN_FLIGHT`]: a restore first counts as landed as
/// soon as the line is at the top, and GTK can still move the page off it and the restore
/// put it back (MEASURED on GTK 4.6.9: 11662 px, then 1528, then 11662 again).
const PLACE_BEING_MEASURED: crate::saferizer::qdata_key::QdataKey<Option<PlaceSought>> =
    crate::saferizer::qdata_key::QdataKey::new("scrib-place-being-measured");

/// See [`PLACE_BEING_MEASURED`].
#[derive(Clone, Copy, Debug)]
struct PlaceSought {
    generation: u64,
    at: LineAnchor,
    /// Pixels of the line above the top edge, where the restore goes by them.
    into: i32,
    /// The part of a pixel beyond `into`.
    fraction: f64,
    /// Where the reader's caret was: once they move it the place is no longer sought.
    reader: crate::farscroll::ReaderPlace,
    /// Whether line and pixels are the whole of it, so that a distance can be added.
    exact: bool,
    /// How far the reader has scrolled by hand since the restore began, and until it is
    /// counted the position the last such scroll set out from, with the distance it asked
    /// for where the range had no room for that.
    scrolled: f64,
    scrolling_from: Option<(f64, Option<f64>)>,
    /// Whether the place has been on screen since the text was replaced.
    shown: bool,
    /// Whether the reader has moved the page here with a key.
    by_key: bool,
    /// Where text was last measured for a key to move over, and whether that is still to
    /// be done ([`measure_for_key`]).
    measured_from: Option<i32>,
    measuring: bool,
}

/// How far the restore of the reader's place on a page has come.
pub(super) enum Stage {
    /// The page has not been laid out with the place on it yet, or not with the text around
    /// it that a key needs.
    Coming,
    /// It has, and GTK is still measuring the rest.
    Shown,
}

/// The stage of the restore under way on `view`, `None` without one.
pub(super) fn restore_stage(view: &TextView) -> Option<Stage> {
    let place = PLACE_BEING_MEASURED.get(view).flatten()?;
    if !reader_stays(view, &place) || viewport_was_taken(view, place.at) {
        return None;
    }
    Some(if place.shown && !place.measuring {
        Stage::Shown
    } else {
        Stage::Coming
    })
}

/// Whether a restore is under way on `view` with the reader still at its place.
pub(crate) fn restore_under_way(view: &TextView) -> bool {
    restore_stage(view).is_some()
}

/// Whether the reader is still where `place` is: their caret has not moved, or only on the
/// page the restore holds. By whole lines, since this is asked during layout too, where a
/// row must not be looked up (GTK4Rs/AP-22).
fn reader_stays(view: &TextView, place: &PlaceSought) -> bool {
    let now = crate::farscroll::ReaderPlace::of(view);
    if place.reader.still_holds(view) {
        return true;
    }
    if !place.shown || !now.same_render(place.reader) {
        return false;
    }
    let buffer = view.buffer();
    let (y, height) = view.line_yrange(&buffer.iter_at_mark(&buffer.get_insert()));
    let start = LineAnchor::line_start(place.at.line()).iter_in(&buffer);
    let (top, _) = view.line_yrange(&start);
    let top = f64::from(top + place.into) + place.scrolled;
    let page = view.vadjustment().map_or(0.0, |adj| adj.page_size());
    height > 0 && f64::from(y + height) > top && f64::from(y) < top + page
}

/// Hold the page with its top edge at buffer coordinate `y` until GTK has measured it all:
/// the reader has just moved there with a key.
pub(super) fn hold_shown_place(sw: &ScrolledWindow, view: &TextView, y: i32) {
    let (line, line_y) = view.line_at_y(y);
    let at = LineAnchor::line_start(line.line());
    let into = Within::Pixels(y - line_y);
    restore_textview_scroll_to_line_progressive(sw, view, at, into, Until::Settled);
    if let Some(place) = PLACE_BEING_MEASURED.get(view).flatten() {
        PLACE_BEING_MEASURED.set(
            view,
            Some(PlaceSought {
                shown: true,
                by_key: true,
                ..place
            }),
        );
    }
}

/// Have the text measured that a key moving the page by `distance` would show, if it is not
/// yet. Returns whether the key has to wait for that, until the next frame is laid out
/// ([`note_place_shown`]).
///
/// GTK moves the caret by pixels, over the heights it knows. Where they end short of the
/// distance it takes the caret to the very end or start of the document, and the page stops
/// there (MEASURED on GTK 4.6.9 and 4.22.5: at the third Page Down after a reload). GTK means
/// to measure that text itself, but passes the bounds the wrong way round
/// (`gtk_text_view_scroll_pages`, the same in 4.6.9 and 4.22.4).
pub(super) fn measure_for_key(view: &TextView, distance: f64) -> bool {
    let Some(place) = PLACE_BEING_MEASURED.get(view).flatten() else {
        return false;
    };
    // Nothing about a line says that its height is of another width, so while a new one is
    // being measured the text around the page is measured whatever its lines say.
    let stale = crate::farscroll::is_rewrapping(view)
        .then(|| view.line_at_y(view.visible_rect().y()).0.offset());
    let from = stale
        .or_else(|| unmeasured_within(view, distance))
        // The same text a second time: it has no height even when measured.
        .filter(|at| place.measured_from != Some(*at));
    let Some(from) = from else {
        return false;
    };
    let generation = place.generation;
    let weak = view.downgrade();
    let arranged = crate::farscroll::place_before_paint(
        view,
        move |view| {
            let place = PLACE_BEING_MEASURED.get(view).flatten();
            let ours = place.is_some_and(|place| place.generation == generation);
            (ours && restore_stage(view).is_some()).then_some(from)
        },
        move || {
            if let Some(view) = weak.upgrade() {
                // The restore holds the page; this ends the scroll that did the measuring.
                if let Some(adj) = view.vadjustment() {
                    crate::saferizer::scrollpos::jump(&adj, adj.value());
                }
                note_place_shown(&view, generation);
            }
        },
    );
    if arranged {
        let place = PlaceSought {
            measured_from: Some(from),
            measuring: true,
            ..place
        };
        PLACE_BEING_MEASURED.set(view, Some(place));
    }
    arranged
}

/// Whether moving the page by `distance` brings text without a height into view.
pub(super) fn is_unmeasured_within(view: &TextView, distance: f64) -> bool {
    unmeasured_within(view, distance).is_some()
}

/// The first text without a height that comes into view when the page moves by `distance`,
/// as a character offset.
fn unmeasured_within(view: &TextView, distance: f64) -> Option<i32> {
    let page = view.visible_rect();
    let (mut line, _) = view.line_at_y(page.y());
    let top = f64::from(page.y()) + distance;
    loop {
        let (y, height) = view.line_yrange(&line);
        if height == 0 {
            return Some(line.offset());
        }
        let more = if distance < 0.0 {
            f64::from(y) > top && line.backward_line()
        } else {
            f64::from(y + height) < top + f64::from(page.height()) && line.forward_line()
        };
        if !more {
            return None;
        }
    }
}

/// Move the place being restored on `view`, a page without a size yet, by `distance`. One
/// that was at the very top has no restore, so it gets one.
pub(super) fn add_to_place(sw: &ScrolledWindow, view: &CodePreviewView, distance: f64) {
    let text = view.upcast_ref::<TextView>();
    if PLACE_BEING_MEASURED.get(text).flatten().is_none() {
        let into = Within::Pixels(-view.top_margin());
        let top = LineAnchor::line_start(0);
        restore_textview_scroll_to_line_progressive(sw, text, top, into, Until::Settled);
    }
    if let Some(mut place) = PLACE_BEING_MEASURED.get(text).flatten().filter(|p| p.exact) {
        place.scrolled += distance;
        PLACE_BEING_MEASURED.set(text, Some(place));
    }
}

/// The restore `generation` has had its first layout.
fn note_place_shown(view: &TextView, generation: u64) {
    match PLACE_BEING_MEASURED.get(view).flatten() {
        Some(place) if place.generation == generation => {
            let place = PlaceSought {
                shown: true,
                measuring: false,
                ..place
            };
            PLACE_BEING_MEASURED.set(view, Some(place));
        }
        Some(place) if !place.shown => return, // a later restore has yet to show its own
        _ => {}
    }
    super::readerinput::press_waiting_keys(view);
}

/// The line the reader is being put back to on a page GTK is still measuring, unless they
/// have moved it since. What the viewport shows meanwhile is a step on the way, read
/// against heights that are not there yet: often the document's last line.
pub(crate) fn line_being_restored(view: &CodePreviewView) -> Option<i32> {
    PLACE_BEING_MEASURED
        .get(view.upcast_ref::<TextView>())
        .flatten()
        .filter(|place| !viewport_was_taken(view.upcast_ref(), place.at))
        .map(|place| place.at.line())
}

/// Test-only: whether GTK is still measuring the page the newest restore on `view` was
/// issued for, so that restore can still write.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn is_place_being_measured(view: &impl IsA<TextView>) -> bool {
    PLACE_BEING_MEASURED
        .get(view.upcast_ref::<TextView>())
        .flatten()
        .is_some()
}

/// The reader's place on a refilled page that does not show it yet, as the line and the
/// pixels of it above the edge. `None` once it is at the top edge, and when no restore is
/// under way. Until then the page stands wherever the heights known so far let it: a scroll
/// would start from there, and a second reload must not take that for the reader's place.
pub(crate) fn place_still_to_come(view: &impl IsA<TextView>) -> Option<(LineAnchor, i32)> {
    let view = view.upcast_ref::<TextView>();
    let place = PLACE_BEING_MEASURED.get(view).flatten()?;
    if !reader_stays(view, &place) || viewport_was_taken(view, place.at) {
        return None;
    }
    // Read off the page, not remembered from the restore's last step: GTK can still move
    // the page off the place.
    let edge = view.visible_rect().y();
    let start = LineAnchor::line_start(place.at.line()).iter_in(&view.buffer());
    let (y, height) = view.line_yrange(&start);
    let depth = place.into.min(height - 1);
    let shown = if place.scrolled == 0.0 {
        let row = view.iter_location(&place.at.iter_in(&view.buffer())).y();
        ViewportTopIter::of(view).line() == place.at.line()
            && row <= edge + 1
            && edge - y >= depth - 1
            && (depth >= 0 || edge - y <= depth + 1)
    } else {
        (f64::from(edge - y - depth) - place.scrolled).abs() < 2.0
    };
    (height == 0 || !shown).then_some((place.at, place.into))
}

/// A scroll by the reader's hand.
#[derive(Clone, Copy)]
pub(crate) enum HandScroll {
    /// The wheel or a touchpad, and the distance it asks for, where that is known.
    Wheel(Option<f64>),
    Scrollbar,
}

/// The reader scrolls `view` by hand; called before the scroll is made. Whether the view is
/// theirs from here on, with no restore under way any more.
///
/// It is not while GTK is still measuring the page a restore was issued on (seconds on a
/// long one). The restore then goes on with the place moved by what the wheel scrolls. Left
/// to its last steps it would take the reader back, and ended it would lose them the place,
/// also once that is on screen: the text above has no height yet, and GTK does not keep the
/// page on its line when it gets one (MEASURED on GTK 4.6.9: from line 804 to line 20).
///
/// The scrollbar goes to a place in the document, not on from this one, so from the
/// reader's place it does end the restore.
pub(crate) fn take_over_by_scroll(view: &impl IsA<TextView>, by: HandScroll) -> bool {
    let view = view.upcast_ref::<TextView>();
    super::readerinput::forget_key_travel(view);
    crate::farscroll::forget_ends_key(view);
    count_early_scroll(view);
    let Some(place) = PLACE_BEING_MEASURED.get(view).flatten() else {
        return true;
    };
    let sought = reader_stays(view, &place) && !viewport_was_taken(view, place.at);
    let goes_on = sought
        && match by {
            HandScroll::Wheel(_) if place.exact => true,
            _ => place_still_to_come(view).is_some(),
        };
    if !goes_on {
        abandon_far_restore(view);
        return true;
    }
    let asked = match by {
        HandScroll::Wheel(asked) => asked,
        HandScroll::Scrollbar => None,
    };
    if let Some(adj) = view.vadjustment().filter(|_| place.exact) {
        let from = adj.value();
        // Now, for the scroll itself has GTK measure the text it shows, and the range has
        // grown by the time the scroll is counted.
        let room = 0.0..=(adj.upper() - adj.page_size()).max(0.0);
        let cut_short = asked.filter(|asked| !room.contains(&(from + asked)));
        PLACE_BEING_MEASURED.set(
            view,
            Some(PlaceSought {
                scrolling_from: Some((from, cut_short)),
                ..place
            }),
        );
        // The scroll is made in this event; this runs before anything after it.
        let weak = view.downgrade();
        gtk::glib::idle_add_local_full(gtk::glib::Priority::HIGH, move || {
            if let Some(view) = weak.upgrade() {
                count_early_scroll(&view);
            }
            gtk::glib::ControlFlow::Break
        });
    }
    false
}

/// Whether the restore under way on `view` is taking the reader's own scroll along
/// ([`take_over_by_scroll`]), so that ending it would lose their place.
pub(crate) fn restore_follows_reader(view: &impl IsA<TextView>) -> bool {
    PLACE_BEING_MEASURED
        .get(view.upcast_ref::<TextView>())
        .flatten()
        .is_some_and(|place| {
            place.by_key || place.scrolled != 0.0 || place.scrolling_from.is_some()
        })
}

/// Add the scroll [`take_over_by_scroll`] was told of to the place, now that it is made.
/// Returns the distance the place has been moved by so far.
fn count_early_scroll(view: &TextView) -> f64 {
    let Some(mut place) = PLACE_BEING_MEASURED.get(view).flatten() else {
        return 0.0;
    };
    if let (Some((from, cut_short)), Some(adj)) = (place.scrolling_from.take(), view.vadjustment())
    {
        let moved = adj.value() - from;
        // While a long document is parsed the page stands at the end of a range far too
        // short (MEASURED on a 2.6 MB file: at 598 of 598 px for 0.9 s), so nothing moves.
        let asked = cut_short.filter(|asked| moved * asked >= 0.0 && moved.abs() < asked.abs());
        place.scrolled += asked.unwrap_or(moved);
        PLACE_BEING_MEASURED.set(view, Some(place));
    }
    place.scrolled
}

/// Whether the reader is still at the place restore `generation` is for. `reader` is where
/// they were when it was issued, which is all there is to go by once the page is measured.
fn place_holds(view: &TextView, generation: u64, reader: crate::farscroll::ReaderPlace) -> bool {
    match PLACE_BEING_MEASURED.get(view).flatten() {
        Some(place) if place.generation == generation => reader_stays(view, &place),
        _ => reader.still_holds(view),
    }
}

/// The page `generation`'s restore was issued on is measured.
fn note_place_measured(view: &TextView, generation: u64) {
    if PLACE_BEING_MEASURED
        .get(view)
        .flatten()
        .map(|p| p.generation)
        == Some(generation)
    {
        let scrolled = count_early_scroll(view) != 0.0;
        PLACE_BEING_MEASURED.set(view, None);
        if let Some(view) = view.downcast_ref::<CodePreviewView>().filter(|_| scrolled) {
            view.record_reading_line();
        }
    }
}

/// Re-issue the progressive restore still travelling to `target` on `sw`'s view, so it
/// re-reads heights a geometry change has just invalidated. The caller learned `target`
/// from [`far_restore_in_flight`]; this is the same restore under a new generation, not a
/// second navigation, hence it is not one of the banned line seams.
///
/// On a pane still laying out a refill it holds on until that is over, as the restore it
/// replaces did: opening a section can give the pane its scrollbar, which narrows it.
pub(crate) fn rejoin_far_restore(sw: &ScrolledWindow, target: LineAnchor) {
    if let Some(view) = sw.child().and_then(|c| c.downcast::<TextView>().ok()) {
        let until = if refillnav::is_settling(&view) {
            Until::Settled
        } else {
            Until::Placed
        };
        let into = if target == LineAnchor::line_start(0) {
            Within::Pixels(FirstLine::of(sw).into)
        } else {
            refillnav::within(&view, target)
        };
        restore_textview_scroll_to_line_progressive(sw, &view, target, into, until);
    }
}

/// Test-only: how many progressive restores have FINISHED on a view with the reader's
/// line placed (at the top, or the range clamped at the bottom). A test that triggers a
/// restore — a live reload above all — waits for this to advance and then reads the view
/// once, instead of reading a quiet period as "the restore has run" (a stalled frame
/// clock gives that reading before the restore has acted). Compiled into the GTK
/// integration-test build only, so the release binary carries none of it.
///
/// **Finished, not first landed.** A restore has two parts that can each write the
/// adjustment: the `notify::upper` handler and the kick-off idle. On a freshly replaced
/// buffer the handler can "land" first on a clamp against a still-tiny `upper`
/// (MEASURED: `upper` 558, `page_size` 527, top line 1 for a target of 444), and the
/// idle, which runs later whatever the handler decided, then writes the real position.
/// So the count moves only when both parts are spent — the handler disconnected and the
/// idle run — and the last step that ran landed. A restore that is superseded, stood
/// down by the reader, or loses its widget does not count.
#[cfg(all(test, feature = "gtk-integration-tests"))]
const RESTORES_LANDED: crate::saferizer::qdata_key::QdataKey<u64> =
    crate::saferizer::qdata_key::QdataKey::new("scrib-test-restores-landed");

/// Test-only: see [`RESTORES_LANDED`]. 0 for a view no restore has finished on.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn restore_generation(view: &impl IsA<TextView>) -> u64 {
    RESTORES_LANDED
        .get(view.upcast_ref::<TextView>())
        .unwrap_or(0)
}

/// Test-only bookkeeping for one progressive restore ([`RESTORES_LANDED`]).
#[cfg(all(test, feature = "gtk-integration-tests"))]
#[derive(Clone)]
struct LandingProbe(Rc<LandingProbeState>);

#[cfg(all(test, feature = "gtk-integration-tests"))]
struct LandingProbeState {
    view: gtk::glib::WeakRef<TextView>,
    /// Whether the last step that ran put the reader's line in place.
    last_landed: std::cell::Cell<bool>,
    /// The parts still able to write: the `notify::upper` handler and the idle.
    parts_left: std::cell::Cell<u8>,
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl std::ops::Deref for LandingProbe {
    type Target = LandingProbeState;
    fn deref(&self) -> &LandingProbeState {
        &self.0
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl LandingProbe {
    fn new(view: &TextView) -> Self {
        Self(Rc::new(LandingProbeState {
            view: view.downgrade(),
            last_landed: std::cell::Cell::new(false),
            parts_left: std::cell::Cell::new(2),
        }))
    }

    /// One part is spent; when both are, count the restore if it landed.
    fn part_done(&self) {
        let left = self.parts_left.get().saturating_sub(1);
        self.parts_left.set(left);
        if left == 0 && self.last_landed.get() {
            if let Some(view) = self.view.upgrade() {
                RESTORES_LANDED.set(&view, restore_generation(&view).wrapping_add(1));
            }
        }
    }
}

/// What a progressive restore puts at the top edge, within its line.
pub(super) enum Within {
    /// The line, this many pixels down it, bounded by the line's own height.
    Pixels(i32),
    /// The same, and the part of a pixel beyond: a page put back as it was painted.
    Painted { into: i32, fraction: f64 },
    /// The row of a cell in the table anchored on the line, once the table has placed it;
    /// the table's top until then.
    CellRow {
        table: gtk::TextChildAnchor,
        cell: gtk::glib::WeakRef<gtk::Label>,
    },
}

impl Within {
    /// The whole pixels down the line and the part of one beyond, where it goes by them.
    fn pixels(&self) -> Option<(i32, f64)> {
        match *self {
            Self::Pixels(into) => Some((into, 0.0)),
            Self::Painted { into, fraction } => Some((into, fraction)),
            Self::CellRow { .. } => None,
        }
    }
}

/// How long a progressive restore keeps hold of the viewport.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Until {
    /// The line is at the top edge, as the heights known so far have it.
    Placed,
    /// Nothing has moved the page for a while (`farscroll::after_scroll_settles`); any move
    /// before that is undone as it happens, before it is painted. For a refill the reader is
    /// watching: text above the line that is measured later moves the page, and a scroll GTK
    /// parked before the refill can still run. A restore that let go on being placed showed
    /// a jump of up to three lines, and so did one that let go when the line heights were
    /// first reported valid (MEASURED on macOS, GTK 4.24.1; TDD 2.26i).
    Settled,
}

/// Whether something newer than a restore to `anchor` now decides where `view` is: the
/// reader scrolled it (which moves no caret), or a navigation set another target.
fn viewport_was_taken(view: &TextView, anchor: LineAnchor) -> bool {
    use gtk::subclass::prelude::*;
    view.downcast_ref::<CodePreviewView>().is_some_and(|cpv| {
        cpv.imp().user_scrolling.get() || cpv.imp().restore_target.get() != Some(anchor)
    })
}

/// Whether the progressive restore holding `mine` is still the newest one issued
/// (`newest`). Split out so the rule is testable without a view.
fn restore_is_current(mine: u64, newest: Option<u64>) -> bool {
    newest == Some(mine)
}

/// The progressive, `notify::upper`-driven far-restore core (see
/// [`restore_preview_scroll_to_line_fresh`]). `into` is what of the line goes at the top
/// edge.
pub(super) fn restore_textview_scroll_to_line_progressive(
    sw: &ScrolledWindow,
    view: &TextView,
    at: LineAnchor,
    into: Within,
    until: Until,
) {
    let buffer = view.buffer();
    let target = at.line().clamp(0, (buffer.line_count() - 1).max(0));
    // A line the shorter text no longer has is clamped to its last, and a depth into
    // the line that was there means nothing on that one.
    let anchor = if target == at.line() {
        at
    } else {
        LineAnchor::line_start(target)
    };
    // Take over from any earlier restore on this view, and tell the view where the
    // reader is going so a resize landing before this settles re-anchors HERE and not
    // at whatever the transiently clamped viewport reads (TDD 7.15).
    let generation = FAR_RESTORE_GENERATION
        .get(view)
        .unwrap_or(0)
        .wrapping_add(1);
    FAR_RESTORE_GENERATION.set(view, generation);
    FAR_RESTORE_IN_FLIGHT.set(view, Some(anchor));
    let (pixels, fraction) = into.pixels().unzip();
    let fraction = fraction.unwrap_or(0.0);
    let sought = PlaceSought {
        generation,
        at: anchor,
        into: pixels.filter(|_| target == at.line()).unwrap_or(0),
        fraction,
        reader: crate::farscroll::ReaderPlace::of(view),
        exact: pixels.is_some_and(|into| into > 0 || anchor.is_line_start()),
        scrolled: 0.0,
        scrolling_from: None,
        shown: until == Until::Placed,
        by_key: false,
        measured_from: None,
        measuring: false,
    };
    PLACE_BEING_MEASURED.set(view, Some(sought));
    if let Some(cpv) = view.downcast_ref::<CodePreviewView>() {
        cpv.adopt_programmatic_target(anchor);
    }
    let iter = buffer
        .iter_at_line(target)
        .unwrap_or_else(|| buffer.end_iter());
    // One persistent left-gravity mark (moved, never recreated) — the shared
    // `codeview::move_or_create_mark` idiom (QA M-5). Same mark name as the
    // one-shot restore, deliberately: both restore the same reading position.
    let mark = crate::codeview::move_or_create_mark(&buffer, "scrib-scroll-restore", &iter);
    // Pair the persisted mark with its owning buffer: this closure fires across many
    // `notify::upper` passes and a `re_render` (`set_buffer`) in between can orphan the
    // mark, so resolution must be membership-gated (GTK4Rs/AP-89) via the one safe path.
    let bmark = Rc::new(crate::saferizer::buffer_mark::BufferMark::new(
        mark, &buffer,
    ));
    let bmark_step = Rc::clone(&bmark);
    // The reader stands it down too: it re-applies on every validation step for as long
    // as the layout takes, and a reader who clicks or presses a key meanwhile must not be
    // dragged on to the line it was issued for.
    let reader = crate::farscroll::ReaderPlace::of(view);

    // `apply` tracks the target line's top-y DOWN as heights validate top→down;
    // returns true once settled (landed on the target, or clamped at the bottom).
    // WEAK captures only: the closure is stored on the vadjustment, which the
    // ScrolledWindow — and, transitively, the view — owns; a strong capture would
    // cycle and strand the whole preview subtree.
    let view_weak = view.downgrade();
    let sw_weak = sw.downgrade();
    let supersession_view = view.downgrade();
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    let probe = LandingProbe::new(view);
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    let (probe_step, probe_apply, probe_notify, probe_idle, probe_measured) = (
        probe.clone(),
        probe.clone(),
        probe.clone(),
        probe.clone(),
        probe,
    );
    // Set once GTK has measured the whole document: only then does a position held back by
    // a missing height mean the document really ends there (see `landed` below).
    let measured = Rc::new(std::cell::Cell::new(false));
    let measured_step = Rc::clone(&measured);
    // How far down its line the anchor's character is, once the lines around it have been
    // measured. Read by `read_row` only, outside `size_allocate` (GTK4Rs/AP-22).
    let row = Rc::new(std::cell::Cell::new(None));
    let row_step = Rc::clone(&row);
    let row_apply = Rc::clone(&row);
    // How far down the line is known in pixels, so its character has nothing to add.
    let to_the_pixel = pixels.is_some_and(|into| into > 0);
    let step = move || -> bool {
        let (Some(view), Some(sw)) = (view_weak.upgrade(), sw_weak.upgrade()) else {
            return true; // widget gone (a later reload replaced it) — stop
        };
        if !view.is_mapped() {
            return false; // not on screen yet — wait for the first allocation
        }
        let vadj = sw.vadjustment();
        // Mapped is not allocated: a fresh view can be measured before it has a height, and
        // a position written then puts the page on its last line. When the whole document
        // fits, nothing afterwards moves it back (MEASURED on GTK 4.22.5; TDD 3.2f).
        if vadj.page_size() <= 0.0 {
            return false;
        }
        let max = (vadj.upper() - vadj.page_size()).max(0.0);
        if max <= 0.0 {
            return false; // it all fits, as far as it has been measured
        }
        // Cross-buffer guard (GTK4Rs/AP-89). The mark was created on the buffer
        // that was live when this restore was scheduled; this closure fires across
        // MANY `notify::upper` passes, and a `re_render` (`set_buffer`) in between
        // finalizes that old buffer, ORPHANING the mark. `iter_at_mark` has NO
        // mark∈buffer check in GTK 4.6 — an orphaned/foreign mark yields an
        // UNINITIALISED iter whose `.line()`/`line_yrange` then aborts the process with
        // the fatal `gtk_text_btree_line_number couldn't find line`. The seam returns
        // `None` unless the mark still belongs to the live buffer; bail then (return
        // `true` = settled → disconnects); a fresh render installs its own restore.
        let Some(iter) = bmark_step.resolve(&view.buffer()) else {
            return true;
        };
        // In ADJUSTMENT space, which is buffer y plus the view's top margin: writing the
        // line's y itself parks it a margin below the top edge, one line into the
        // section above (`ViewportTopIter::value_for_top_y`).
        let (y, height) = view.line_yrange(&iter);
        let margin = if target == 0 { view.top_margin() } else { 0 };
        let (value, depth_fits) = match &into {
            Within::Pixels(into) | Within::Painted { into, .. } => {
                let into = row_step.get().unwrap_or(*into);
                (
                    ViewportTopIter::value_for_top_y(
                        &view,
                        y + into.clamp(-margin, (height - 1).max(0)),
                    ),
                    into < height.max(1),
                )
            }
            Within::CellRow { table, cell } => (
                cell.upgrade()
                    .and_then(|cell| crate::codeview::cell_scroll_value(&view, table, &cell))
                    .unwrap_or_else(|| ViewportTopIter::value_for_top_y(&view, y)),
                true,
            ),
        };
        let scrolled = count_early_scroll(&view);
        let value = value + fraction + scrolled;
        crate::saferizer::scrollpos::jump(&vadj, value.clamp(0.0, max)); // NON-animating
        let (top, _) = view.line_at_y(ViewportTopIter::top_y_for_value(&view, vadj.value()));
        // Held back at the end of the range, or by the line's own height, is an arrival
        // only once those are real. Text not yet measured counts as no height, so after a
        // refill the range can end short of the target and a deep line can look shallow;
        // stopping there left the page up to 61 px off (TDD 2.26i, macOS).
        let there = if scrolled == 0.0 {
            top.line() == target
        } else {
            height > 0 && (vadj.value() - value).abs() < 1.0
        };
        let landed = if measured_step.get() {
            there || vadj.value() >= max
        } else {
            until == Until::Placed && there && depth_fits
        };
        #[cfg(all(test, feature = "gtk-integration-tests"))]
        probe_step.last_landed.set(landed);
        landed
    };
    // The one driver: a newer restore on this view (a resize's re-anchor, a second
    // toggle) retires this one, and a settled one reports itself no longer in flight.
    let apply = Rc::new(move || -> bool {
        #[cfg(all(test, feature = "gtk-integration-tests"))]
        probe_apply.last_landed.set(false);
        let Some(view) = supersession_view.upgrade() else {
            return true;
        };
        if !restore_is_current(generation, FAR_RESTORE_GENERATION.get(&view)) {
            return true; // superseded — its successor owns the adjustment now
        }
        if viewport_was_taken(&view, anchor) || !place_holds(&view, generation, reader) {
            FAR_RESTORE_IN_FLIGHT.set(&view, None);
            return true; // the reader has moved: the viewport is theirs now
        }
        let settled = step();
        if settled {
            FAR_RESTORE_IN_FLIGHT.set(&view, None);
            // The line is at the top and every line above it has its height, so the
            // character inside it is a near scroll now, which GTK's own `scroll_to_mark`
            // makes exactly at any width. On its idle, not here: this runs inside
            // `size_allocate`, where finding the character's row builds the line's
            // display (GTK4Rs/AP-22).
            if !anchor.is_line_start() && !to_the_pixel && row_apply.get().is_none() {
                if let Some(cpv) = view.downcast_ref::<CodePreviewView>() {
                    cpv.scroll_to_reading_anchor(anchor);
                }
            }
        }
        settled
    });

    // Self-disconnecting notify::upper subscription: re-apply on each validation
    // growth until settled (captures `adj` from the param, never a strong external
    // ref — same non-cyclic pattern as `restore_preview_scroll`'s changed handler).
    let handler: Rc<RefCell<Option<gtk::glib::SignalHandlerId>>> = Rc::new(RefCell::new(None));
    let handler_notify = Rc::clone(&handler);
    let apply_notify = Rc::clone(&apply);
    let id = sw.vadjustment().connect_upper_notify(move |adj| {
        if apply_notify() {
            if let Some(hid) = handler_notify.borrow_mut().take() {
                adj.disconnect(hid);
                #[cfg(all(test, feature = "gtk-integration-tests"))]
                probe_notify.part_done();
            }
        }
    });
    *handler.borrow_mut() = Some(id);

    // Kick off after the first layout wave — also settles an already-warm view in
    // one pass (no notify::upper would follow there).
    let apply_idle = Rc::clone(&apply);
    let handler_idle = Rc::clone(&handler);
    let vadj = sw.vadjustment();
    gtk::glib::idle_add_local_once(move || {
        if apply_idle() {
            if let Some(hid) = handler_idle.borrow_mut().take() {
                vadj.disconnect(hid);
                #[cfg(all(test, feature = "gtk-integration-tests"))]
                probe_idle.part_done();
            }
        }
        #[cfg(all(test, feature = "gtk-integration-tests"))]
        probe_idle.part_done();
    });

    let vadj = sw.vadjustment();
    if until == Until::Settled {
        let apply_first = Rc::clone(&apply);
        let row_first = Rc::clone(&row);
        let view_first = view.downgrade();
        let ours = move |view: &TextView| {
            restore_is_current(generation, FAR_RESTORE_GENERATION.get(view))
                && !viewport_was_taken(view, anchor)
                && place_holds(view, generation, reader)
        };
        let read_row = move |view: &TextView| {
            (!anchor.is_line_start() && !to_the_pixel && ours(view)).then(|| {
                let at = anchor.iter_in(&view.buffer());
                view.iter_location(&at).y() - view.line_yrange(&at).0
            })
        };
        let arranged = crate::farscroll::place_before_paint(
            view,
            move |view| {
                // Not for a reader who has moved before the frame: the measuring scrolls too.
                ours(view).then(|| bmark.resolve(&view.buffer()))??;
                Some(anchor.offset_in(&view.buffer()))
            },
            move || {
                if let Some(view) = view_first.upgrade() {
                    row_first.set(read_row(&view));
                }
                apply_first();
                if let Some(view) = view_first.upgrade() {
                    note_place_shown(&view, generation);
                }
            },
        );
        if !arranged {
            note_place_shown(view, generation);
        }
        // Every other write to the position is undone in the emission that reports it. The
        // write that undoes it reports itself too, hence the flag; it also ends a scroll
        // animation in flight.
        let writing = std::cell::Cell::new(false);
        let apply_moved = Rc::clone(&apply);
        let hold = vadj.connect_value_changed(move |_| {
            if !writing.replace(true) {
                apply_moved();
                writing.set(false);
            }
        });
        crate::farscroll::after_scroll_settles(view, move |view| {
            measured.set(true);
            if row.get().is_some() {
                row.set(read_row(view).or(row.get()));
            }
            apply();
            note_place_measured(view, generation);
            vadj.disconnect(hold);
            if let Some(hid) = handler.borrow_mut().take() {
                vadj.disconnect(hid);
                #[cfg(all(test, feature = "gtk-integration-tests"))]
                probe_measured.part_done();
            }
            if restore_is_current(generation, FAR_RESTORE_GENERATION.get(view)) {
                FAR_RESTORE_IN_FLIGHT.set(view, None);
            }
        });
        return;
    }
    // The last word, for a restore still held back when the measuring ends. A settled one
    // has disconnected its handler and is left alone.
    crate::farscroll::after_line_heights_validated(view, move |view| {
        measured.set(true);
        note_place_measured(view, generation);
        if handler.borrow().is_none() {
            return;
        }
        if apply() {
            if let Some(hid) = handler.borrow_mut().take() {
                vadj.disconnect(hid);
                #[cfg(all(test, feature = "gtk-integration-tests"))]
                probe_measured.part_done();
            }
        }
    });
}

/// GTK-object tests: building a `GtkTextView`/`ScrolledWindow` and driving a
/// `GtkTextBuffer` need an initialized GTK, so — like `window/reload.rs` — these
/// use `#[gtktest::test]` behind the `gtk-integration-tests` feature.
///
/// ## Why the snap-to-top *regression* is verified in MANUAL-TEST 3.2a,
/// not here
///
/// The bug is that a fresh (rebuilt) preview widget has UNVALIDATED line heights
/// when the far-restore fires, so the old one-shot `scroll_to_mark` summed cached
/// (=0) heights and landed near the top. Reproducing that condition requires a
/// live, mapped view whose heights are still *draft* at restore time. Attempts to
/// stage it headlessly fail in both directions: pumping the loop until the window
/// is mapped+allocated (below) also VALIDATES the heights, so even the pre-fix
/// one-shot lands correctly (QA Round-4 mutation test confirmed this); not pumping
/// at all leaves `is_mapped()` false so the progressive path never runs either. So
/// the actual snap-to-top settling is a genuinely GUI-only path: POLICY's rule that a
/// regression fix needs BOTH an automated test and a manual-test check that was actually
/// run (§ Manual integration testing) is satisfied by the automated
/// tests below (decidable: mark placement, no-panic on a huge buffer, no-op at the
/// top, and viewport-reaches-target on a *mapped* view) PLUS **MANUAL-TEST 3.2a as
/// the area-2 live regression guard** (POLICY §"Manual integration testing" —
/// live-verify GUI-only behaviour the unit path can't observe). These tests
/// therefore assert what they can honestly prove; none of them claims to be the
/// snap-to-top discriminator.
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    // The pump-until-or-panic helper that used to live here now lives at
    // `crate::testpump::until` under `Clock::Idle` (M31) — this file's copy and the
    // byte-identical one in `codeview/geometry.rs` are the two it replaces.

    /// Huge-buffer robustness (mark placement + no-panic): the fresh far-restore
    /// must run its whole path on a 40k-line buffer without panicking or re-arming
    /// the GTK4Rs/AP-22 blank, and must anchor the persistent restore mark at the FAR
    /// target line (not mis-target it — the mark assert DOES fail under a pre-fix
    /// mutation, so it genuinely guards targeting). It does NOT prove the
    /// snap-to-top settling (see the module doc); that is MANUAL-TEST 3.2a.
    #[gtktest::test]
    fn fresh_far_restore_on_a_huge_buffer_targets_the_far_line_without_panicking() {
        let view = CodePreviewView::new();
        let body: String = (0..40_000).map(|n| format!("line {n}\n")).collect();
        view.buffer().set_text(&body);

        let sw = ScrolledWindow::new();
        sw.set_child(Some(&view));

        let target = 30_000;
        #[expect(
            clippy::disallowed_methods,
            reason = "a test fixture: this test is about the seam itself, not a navigation through it"
        )]
        restore_preview_scroll_to_line_fresh(&sw, LineAnchor::line_start(target));

        let buffer = view.buffer();
        let mark = buffer
            .mark("scrib-scroll-restore")
            .expect("fresh far-restore installs the persistent restore mark");
        assert_eq!(
            buffer.iter_at_mark(&mark).line(),
            target,
            "the restore mark must sit on the far target line, not be mis-targeted"
        );
    }

    /// Positive-path / no-wedge check (NOT the snap-to-top discriminator — see the
    /// module doc): on a real mapped view the fresh far-restore drives the viewport
    /// DOWN to the far target and off the top, without panicking or wedging. Because
    /// mapping+pumping validates heights first, this passes under both the fixed and
    /// the pre-fix restore — its value is proving the live path reaches the target
    /// and leaves input working, not distinguishing the snap-to-top regression.
    #[gtktest::test]
    fn fresh_far_restore_scrolls_a_mapped_view_to_the_far_target() {
        let view = CodePreviewView::new();
        let body: String = (0..4_000).map(|n| format!("line {n}\n")).collect();
        view.buffer().set_text(&body);
        let sw = ScrolledWindow::new();
        sw.set_child(Some(&view));

        let window = gtk::Window::new();
        window.set_default_size(500, 300);
        window.set_child(Some(&sw));
        window.present();

        // Pump until the view is mapped + allocated (a display that never maps fails
        // loudly on the watchdog — reads as an env problem — instead of spinning).
        {
            let view = view.clone();
            let sw = sw.clone();
            crate::testpump::until(
                crate::testpump::Clock::Idle,
                "window never mapped/allocated",
                move || view.is_mapped() && sw.vadjustment().upper() > 0.0,
            );
        }

        let target = 2_000;
        #[expect(
            clippy::disallowed_methods,
            reason = "a test fixture: this test is about the seam itself, not a navigation through it"
        )]
        restore_preview_scroll_to_line_fresh(&sw, LineAnchor::line_start(target));

        // Pump until the viewport reaches the target (tolerance == the assert's).
        let vadj = sw.vadjustment();
        {
            let view = view.clone();
            let vadj = vadj.clone();
            crate::testpump::until(
                crate::testpump::Clock::Idle,
                "viewport never reached the target",
                move || {
                    let (top, _) = view.line_at_y(vadj.value() as i32);
                    top.line() >= target - 50
                },
            );
        }

        let (top, _) = view.line_at_y(vadj.value() as i32);
        let top_line = top.line();
        let value = vadj.value();
        // Destroy BEFORE asserting so a failing run never leaks a mapped window.
        window.destroy();
        assert!(
            top_line >= target - 50,
            "fresh restore should scroll the mapped view near line {target}, got {top_line}"
        );
        assert!(value > 0.0, "viewport moved off the top");
    }

    /// GTK4Rs/AP-128 regression, asserted on the STATE rather than the symptom.
    ///
    /// `restore_textview_scroll_to_line` defers its work to an idle. If that idle
    /// STRONG-captures the view, the view cannot finalize while the idle is
    /// pending — it survives as an unrooted zombie and the idle then drives
    /// `scroll_to_mark` against a torn-down surface (SIGSEGV). The symptom is a
    /// crash, which is a terrible thing to assert on; the *state* that causes it
    /// is "something other than the widget tree still holds a reference", and
    /// that is decidable here with no display, no pumping and no crash.
    ///
    /// Deliberately never realized: the pin is a property of the capture, not of
    /// the widget's lifecycle stage, so leaving it unrealized isolates the one
    /// thing under test. The only candidate owner left after the scroller drops
    /// its child is the pending idle closure.
    ///
    /// Mutation-tested: restoring the `view.clone()`/`sw.clone()` capture makes
    /// this fail (`upgrade()` returns `Some`).
    #[gtktest::test]
    fn the_deferred_restore_idle_does_not_pin_its_view_alive() {
        let view = TextView::new();
        view.buffer().set_text(&"line\n".repeat(200));
        let sw = ScrolledWindow::new();
        sw.set_child(Some(&view));

        restore_textview_scroll_to_line(&sw, &view, 150);

        let weak = view.downgrade();
        drop(view);
        sw.set_child(None::<&gtk::Widget>);
        drop(sw);

        assert!(
            weak.upgrade().is_none(),
            "the pending restore idle is still holding a strong reference to the \
             view — it will fire against an unrooted zombie after the window is \
             destroyed (GTK4Rs/AP-128). Capture weakly."
        );
    }

    /// GTK4Rs/AP-128's second half: `upgrade()` succeeding is NOT the guard.
    ///
    /// A zombie upgrades fine — a co-pending strong reference elsewhere keeps it
    /// upgradable — so the idle must ALSO ask whether the view is still realized
    /// before touching its geometry. This maps a real view, schedules the
    /// restore, destroys the window, and only then pumps: the scheduled work must
    /// decline to run.
    ///
    /// Note for whoever mutation-tests this: removing the `is_realized()` gate
    /// does not make this test FAIL so much as make the process ABORT inside GTK,
    /// which is the finding rather than a flaw in the test.
    #[gtktest::test]
    fn the_deferred_restore_idle_declines_to_run_against_a_destroyed_view() {
        let view = TextView::new();
        view.buffer().set_text(&"line\n".repeat(400));
        let sw = ScrolledWindow::new();
        sw.set_child(Some(&view));
        let window = gtk::Window::new();
        window.set_default_size(400, 300);
        window.set_child(Some(&sw));
        window.present();

        let ctx = gtk::glib::MainContext::default();
        {
            let view = view.clone();
            crate::testpump::until(
                crate::testpump::Clock::Idle,
                "the view never mapped",
                move || view.is_mapped(),
            );
        }

        restore_textview_scroll_to_line(&sw, &view, 300);
        window.destroy();
        // Drain the pending idle against the now-unrealized view.
        while ctx.pending() {
            ctx.iteration(false);
        }

        assert!(
            !view.is_realized(),
            "precondition: destroy() unrealizes synchronously"
        );
        assert_eq!(
            sw.vadjustment().value(),
            0.0,
            "the restore idle scrolled a destroyed view instead of declining"
        );
    }

    /// **A pending editor restore stands down once the reader has moved the caret
    /// (TDD 9.33).**
    ///
    /// The defect: switching to the editor on a large document issues a restore of the
    /// reader's place (the top, on a document just opened), and its idle runs at
    /// `DEFAULT_IDLE`, which GTK's validation idles starve until the whole document is
    /// laid out. MEASURED on Windows (`large-doc.md`, 2026-11-17): the reader pressed
    /// Ctrl+End and clicked mid-document at 0.43 s, the restore ran when the layout
    /// finished at 2.6-3.7 s, and its `scroll_to_mark` took the view to line 1 with
    /// the caret still on the clicked line. Linux lays the document out in under 0.1 s,
    /// so the restore ran before anyone could click.
    ///
    /// Deterministic on every platform: a priority-200 idle cannot run before
    /// validation finishes (`farscroll::after_line_heights_validated` rests on the same
    /// fact), so however fast the platform lays out, the reader's scroll and click land
    /// while the restore is pending — asserted, by its mark not existing yet. Without
    /// the fix the restore then animates the view to the top and the clicked line,
    /// four pages down, leaves the screen.
    #[gtktest::test]
    fn a_pending_editor_restore_stands_down_once_the_reader_has_clicked() {
        use crate::testpump::{drain_for, until_for, Clock};
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let body: String = (0..20_000)
            .map(|i| format!("Line {i} — {}\n", "lorem ipsum dolor sit amet ".repeat(4)))
            .collect();
        let (buffer, view) = crate::window::build_tab_editor(&body);
        let sw = ScrolledWindow::new();
        sw.set_child(Some(&view));
        let window = gtk::Window::new();
        window.set_default_size(800, 600);
        window.set_child(Some(&sw));
        window.present();
        let adjustment = sw.vadjustment();
        // Allocated, NOT laid out: letting validation finish first removes the
        // precondition and the test passes on broken code (GTK4Rs/AP-78).
        let ctx = gtk::glib::MainContext::default();
        for _ in 0..200 {
            ctx.iteration(false);
            if adjustment.page_size() > 0.0 {
                break;
            }
        }
        assert!(
            adjustment.page_size() > 0.0,
            "precondition: the view is allocated"
        );
        let view: TextView = view.upcast();

        // A switch into the editor restores the reader's place: the top.
        restore_textview_scroll_to_line(&sw, &view, 0);
        // While it waits, GTK lays the first pages out; the reader can only scroll into
        // what is laid out. The restore cannot have run yet: its idle is starved until
        // the whole document is, and it has not created its mark.
        let page = adjustment.page_size();
        {
            let adjustment = adjustment.clone();
            until_for(
                Clock::Idle,
                std::time::Duration::from_secs(30),
                "the first pages to be laid out",
                move || adjustment.upper() > page * 8.0,
            );
        }
        assert!(
            buffer.mark("scrib-scroll-restore").is_none(),
            "precondition: the restore is still pending when the reader clicks"
        );
        // The reader scrolls a few pages down and clicks the first line wholly on
        // screen, which sets the caret there and scrolls nothing.
        crate::saferizer::scrollpos::jump(&adjustment, page * 4.0);
        let visible = view.visible_rect();
        let (mut iter, line_top) = view.line_at_y(visible.y());
        if line_top < visible.y() {
            iter.forward_line();
        }
        buffer.place_cursor(&iter);
        let clicked = iter.line();
        assert!(
            adjustment.value() >= page * 2.0,
            "precondition: the clicked line is pages from the top, so a restore to the \
             top takes it off screen (value {:.0}, page {page:.0})",
            adjustment.value()
        );

        // Laid out: the range has stopped changing at a document many pages tall. Quiet
        // for a span of time, not a count of turns (`until_started_then_stable`).
        crate::testpump::until_started_then_stable(
            Clock::Idle,
            "the document to be laid out",
            std::time::Duration::from_secs(30),
            || adjustment.upper() > adjustment.page_size() * 20.0,
            std::time::Duration::from_millis(250),
            || adjustment.upper(),
        );
        // Long past GTK's ~200 ms scroll animation.
        drain_for(Clock::Frame, std::time::Duration::from_millis(1_500));

        let (y, h) = view.line_yrange(&buffer.iter_at_mark(&buffer.get_insert()));
        let visible = view.visible_rect();
        let shown = h > 0 && y < visible.y() + visible.height() && y + h > visible.y();
        let (top, value) = (view.line_at_y(visible.y()).0.line(), adjustment.value());
        window.destroy();
        assert!(
            shown,
            "the reader clicked line {clicked} while a restore to the top was pending; the \
             restore must stand down, but the view shows top line {top} (value {value:.0})"
        );
    }

    /// F-AP3-027: a restore must route a `CodePreviewView` through that subclass's
    /// guarded `scroll_to_buffer_offset`, not through the generic base-`TextView`
    /// fallback.
    ///
    /// The routing used to downcast straight to `TextView`, which a
    /// `CodePreviewView` satisfies — so the preview, the one view a mode switch
    /// destroys and rebuilds, silently skipped the coalescing, cancel-on-reschedule,
    /// weak-capture and realize gate that `schedule_scroll_idle` exists to provide.
    ///
    /// **Retargeted from the deleted `restore_preview_scroll`** (the fraction-based
    /// sibling) onto `restore_preview_scroll_to_line`, which now carries every
    /// restore in the app: the view-mode hand-off, the zoom/theme re-render and the
    /// external reload all end here. The property being guarded is the same one and
    /// it matters more than it did, not less — deleting the test with its old
    /// subject would have retired a live guarantee along with a dead function.
    ///
    /// `reading_line()` is the observable: `scroll_to_buffer_offset` records the
    /// programmatic target in `restore_target` SYNCHRONOUSLY (only the scroll
    /// itself is deferred), and `reading_line()` returns that when set. Under the
    /// unguarded routing it stays unset and `reading_line()` falls back to reading
    /// the live viewport, so the two paths return different lines — which is the
    /// discrimination, without reaching into `imp`.
    ///
    /// Mutation-tested at the retarget: neutering the `CodePreviewView` arm of
    /// `restore_preview_scroll_to_line` makes this fail (the fallback reads
    /// `line_at_y(0)` on a never-allocated view and answers a different line; the
    /// number is not the point, the disagreement is).
    #[gtktest::test]
    fn a_line_restore_routes_a_code_preview_view_through_its_guarded_path() {
        let view = CodePreviewView::new();
        let body: String = (0..1_000).map(|n| format!("line {n}\n")).collect();
        view.buffer().set_text(&body);
        let sw = ScrolledWindow::new();
        sw.set_child(Some(&view));

        #[expect(
            clippy::disallowed_methods,
            reason = "a test fixture: this test is about the seam itself, not a navigation through it"
        )]
        restore_preview_scroll_to_line(&sw, 501);

        assert_eq!(
            view.reading_line(),
            501,
            "the line restore did not go through CodePreviewView's guarded \
             scroll_to_buffer_offset — it took the unguarded base-TextView path"
        );
    }

    /// A `line <= 0` fresh-restore is a no-op (already at/above the top): it must
    /// NOT install a mark or touch the scroller, matching the one-shot restore's
    /// contract.
    #[gtktest::test]
    fn fresh_restore_is_a_noop_at_or_above_the_top() {
        let view = CodePreviewView::new();
        view.buffer().set_text("a\nb\nc\n");
        let sw = ScrolledWindow::new();
        sw.set_child(Some(&view));

        #[expect(
            clippy::disallowed_methods,
            reason = "a test fixture: this test is about the seam itself, not a navigation through it"
        )]
        restore_preview_scroll_to_line_fresh(&sw, LineAnchor::line_start(0));
        assert!(
            view.buffer().mark("scrib-scroll-restore").is_none(),
            "line 0 is a no-op — no restore mark should be created"
        );
    }

    /// GTK4Rs/AP-89 regression — the FATAL cross-buffer path. The
    /// progressive far-restore persists a mark on the buffer live at schedule time,
    /// then re-resolves it across many `notify::upper` passes via
    /// `view.buffer().iter_at_mark(&mark)` + `line_yrange`. If a `re_render`
    /// (`set_buffer`) swaps the view's buffer in between, the old buffer finalizes and
    /// ORPHANS the mark; `iter_at_mark` has NO mark∈buffer check in GTK 4.6
    /// (gtktextbuffer.c:2569 — unlike `scroll_to_mark`, which g_return_if_fails), so it
    /// returns an UNINITIALISED iter whose `line_yrange` aborts the process with
    /// `gtk_text_btree_line_number couldn't find line` (researcher-sourced). The
    /// cross-buffer guard bails on the orphaned mark. This maps the view, schedules the
    /// restore, swaps the buffer, and pumps — reaching the final assert proves the
    /// guarded closure survived resolving the orphaned mark.
    #[gtktest::test]
    fn a_progressive_restore_survives_a_buffer_swap_that_orphans_its_mark() {
        let view = CodePreviewView::new();
        let body_a: String = (0..4_000).map(|n| format!("alpha {n}\n")).collect();
        view.buffer().set_text(&body_a);
        let sw = ScrolledWindow::new();
        sw.set_child(Some(&view));

        let window = gtk::Window::new();
        window.set_default_size(500, 300);
        window.set_child(Some(&sw));
        window.present();

        let ctx = gtk::glib::MainContext::default();
        {
            let view = view.clone();
            let sw = sw.clone();
            crate::testpump::until(
                crate::testpump::Clock::Idle,
                "window never mapped/allocated",
                move || view.is_mapped() && sw.vadjustment().upper() > 0.0,
            );
        }

        // Schedule the progressive far-restore — installs the persistent mark on A.
        #[expect(
            clippy::disallowed_methods,
            reason = "a test fixture: this test is about the seam itself, not a navigation through it"
        )]
        restore_preview_scroll_to_line_fresh(&sw, LineAnchor::line_start(2_000));
        let mark_a = view
            .buffer()
            .mark("scrib-scroll-restore")
            .expect("progressive restore installs the persistent mark on buffer A");

        // Swap to a DIFFERENT, equally-tall buffer so the follower's range stays > 0
        // (so the guarded `apply` actually reaches the iter_at_mark site) — finalizing
        // buffer A and orphaning the mark: the exact fatal condition.
        let buf_b = gtk::TextBuffer::new(None::<&gtk::TextTagTable>);
        let body_b: String = (0..4_000).map(|n| format!("beta {n}\n")).collect();
        buf_b.set_text(&body_b);
        view.set_buffer(Some(&buf_b));
        assert!(
            mark_a.buffer().is_none(),
            "set_buffer finalized buffer A → the restore mark is orphaned"
        );

        // Pump so the pending idle + notify::upper apply() fire under the guard. A
        // watchdog bounds the wait; reaching it without aborting is the assertion.
        let mut spins = 0;
        while ctx.pending() && spins < 2_000 {
            ctx.iteration(false);
            spins += 1;
        }
        window.destroy();
        assert_eq!(
            view.buffer(),
            buf_b,
            "the view still shows buffer B — the guarded restore never resolved the orphaned mark"
        );
    }
}

#[cfg(test)]
mod decision_tests {
    use super::*;

    /// A progressive restore keeps driving only while it is the newest one issued on its
    /// view: a resize's re-anchor or a second toggle starts a successor, and two writers
    /// over one adjustment is the defect (TDD 7.15). A view that never issued one has no
    /// newest, and nothing is current there.
    #[test]
    fn a_progressive_restore_is_current_only_while_it_is_the_newest_on_its_view() {
        assert!(restore_is_current(3, Some(3)));
        assert!(!restore_is_current(3, Some(4)));
        assert!(!restore_is_current(3, None));
    }
}

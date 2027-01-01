//! The preview-side **create** overlay GTK wiring (the preview create card) — the thin
//! GTK shell around the pure selection→source mapping in the parent module.
//!
//! Two coordinated pieces: a non-autohide **action popover** (Annotate, …) shown over a
//! live preview selection, and an in-surface **comment entry** card revealed when
//! Annotate is clicked. See [`wire_annotation_overlay`] for the full rationale (GTK4Rs/AP-83).
//!
//! This file is pure GTK signal/geometry wiring that cannot be exercised headlessly, so
//! it is EXCLUDED from the coverage ratchet (scripts/coverage.sh / POLICY.md), same as
//! `window/editbar/` and `codeview.rs`. The bug-prone arithmetic it depends on lives in
//! the parent module's pure, unit-tested `bar_placement` helper and the shared
//! `saferizer::ViewportRect` anchor gate.

use super::{bar_placement, capture_selection, AnnotateKind, Opening, PendingTarget};
use crate::annotate::suggest::SuggestKind;
use crate::codeview::CodePreviewView;
use crate::preview::cell_sourcemap;
use crate::preview::qdata::RenderData;
use crate::saferizer::{pin_above, Viewport, ViewportRect};
use crate::widgets::comment_entry::CommentEntry;
use crate::widgets::floating_card::{FloatingCard, FloatingCardExt};
use gtk::glib;
use gtk::prelude::*;
use gtk::Label;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// Clear the selection on every table-cell `GtkLabel` that currently has one
/// (table-cell annotation). A cell label's selection is a selection island that a buffer click
/// does not clear on its own; used when the user clicks away into the body so the
/// create overlay can dismiss. A no-op when no cell is selected.
fn clear_cell_selections(view: &CodePreviewView) {
    let Some(labels) = crate::preview::scrib_labels(view) else {
        return;
    };
    for label in labels.borrow().iter() {
        if label.selection_bounds().is_some() {
            label.select_region(0, 0);
        }
    }
}

/// One selection per document: a press anywhere in the preview clears every table cell's
/// selection but the pressed cell's, and a press in a cell also clears the body text's
/// (TDD 17.63). A press in body text leaves the body to GTK, which collapses or extends it.
///
/// Each cell is its own selectable `GtkLabel`, and a label's selection is sticky: nothing
/// in GTK clears it when another label or the view is clicked (GTK4Rs/AP-28). So without
/// this, clicking a different cell left the old cell highlighted, and the Annotate card
/// that the old selection raised stayed up over it (CAM Document Rendering row 11).
///
/// **Raw button presses, not a click gesture.** A `GtkGestureClick` counts presses into
/// double and triple clicks, and a press that follows a double-click within the
/// double-click time but somewhere else can reach the window and never emit `pressed` —
/// measured on macOS (3 of 66 tries, a press ~0.36 s after a double-click in a cell); the
/// text view's own click gesture ignored the same press (GTK4Rs/AP-363). An
/// `EventControllerLegacy` sees every press with no recognition state to lose it in.
/// CAPTURE phase, so it sees the press before the cell does, and it never stops the event:
/// the cell, or the text view, still receives the press and makes its own selection.
/// Primary button only, so a right-click on a selection keeps it for the context menu.
fn wire_cell_press_exclusivity(view: &CodePreviewView) {
    let press = gtk::EventControllerLegacy::new();
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    press.connect_event(|controller, event| {
        let button = event
            .downcast_ref::<gtk::gdk::ButtonEvent>()
            .map(|b| b.button());
        if !super::press::is_primary_press(event.event_type(), button) {
            return glib::Propagation::Proceed;
        }
        let Some(view) = controller
            .widget()
            .and_then(|w| w.downcast::<CodePreviewView>().ok())
        else {
            return glib::Propagation::Proceed;
        };
        if let Some((x, y)) = event_point_in(&view, event) {
            claim_selection_for_press(&view, x, y);
        }
        glib::Propagation::Proceed
    });
    view.add_controller(press);
}

/// Where `event` happened, in `widget`'s coordinates. A raw event carries surface
/// coordinates; the widget's native and its surface transform turn them into the
/// widget's own.
fn event_point_in(widget: &impl IsA<gtk::Widget>, event: &gtk::gdk::Event) -> Option<(f64, f64)> {
    let surface = event.position()?;
    let native = widget.as_ref().native()?;
    let (nx, ny) = super::press::surface_to_native(surface, native.surface_transform());
    native
        .upcast_ref::<gtk::Widget>()
        .translate_coordinates(widget, nx, ny)
}

/// The primary press at `(x, y)` in `view`'s coordinates. See
/// [`wire_cell_press_exclusivity`].
fn claim_selection_for_press(view: &CodePreviewView, x: f64, y: f64) {
    let Some(labels) = crate::preview::scrib_labels(view) else {
        return;
    };
    let labels = labels.borrow().clone();
    let pressed = view.pick(x, y, gtk::PickFlags::DEFAULT).and_then(|hit| {
        labels
            .iter()
            .find(|l| {
                let l: &gtk::Widget = l.upcast_ref();
                &hit == l || hit.is_ancestor(l)
            })
            .cloned()
    });
    for label in labels.iter().filter(|l| Some(*l) != pressed.as_ref()) {
        if label.selection_bounds().is_some() {
            label.select_region(0, 0);
        }
    }
    let other_cell_has_focus = labels
        .iter()
        .any(|l| Some(l) != pressed.as_ref() && l.has_focus());
    if other_cell_has_focus {
        release_cell_focus(view);
    }
    if pressed.is_none() {
        return; // a press in body text: GTK collapses or extends the body selection
    }
    let buffer = view.buffer();
    if buffer.has_selection() {
        let insert = buffer.iter_at_mark(&buffer.get_insert());
        buffer.select_range(&insert, &insert);
    }
}

/// Take keyboard focus off a cell the user has pressed away from.
///
/// A press that GTK denies to every click gesture (GTK4Rs/AP-363) moves focus nowhere, so
/// the old cell kept a blinking text cursor after its selection was cleared. Focus goes to
/// the view, never to a label: a label that grabs focus outside a click selects all of its
/// text (GTK4Rs/AP-107). When the press does reach the pressed cell, that cell's own click
/// takes focus from the view as usual.
fn release_cell_focus(view: &CodePreviewView) {
    if !view.grab_focus() {
        if let Some(root) = view.root() {
            root.set_focus(None::<&gtk::Widget>);
        }
    }
}

/// First table-cell label (if any) that currently has a non-empty selection.
pub(crate) fn selected_cell_label(view: &CodePreviewView) -> Option<(Label, i32, i32)> {
    let labels = crate::preview::scrib_labels(view)?;
    for label in labels.borrow().iter() {
        if let Some((a, b)) = label.selection_bounds() {
            if a != b {
                return Some((label.clone(), a, b));
            }
        }
    }
    None
}

/// Position the action popover / card at a cell-label selection using the label's
/// Pango layout clip region (table-cell annotations). Returns false when the
/// label has no layout or translate fails (GTK4Rs/AP-22/29 unallocated guard).
fn point_at_cell_selection(
    view: &CodePreviewView,
    label: &Label,
    a: i32,
    b: i32,
    pop: &FloatingCard,
) -> bool {
    let layout = label.layout();
    // selection_bounds are character offsets into the label's plain text; Pango
    // index is byte offset into the layout text (UTF-8 plain).
    let plain = label.text();
    let to_byte = |ch: i32| -> i32 {
        plain
            .chars()
            .take(ch.max(0) as usize)
            .map(|c| c.len_utf8() as i32)
            .sum()
    };
    let byte_a = to_byte(a);
    let byte_b = to_byte(b);
    // Use extents of the selection range via `index_to_pos` for the midpoint
    // (table-cell annotation geometry).
    let pos_a = layout.index_to_pos(byte_a);
    let pos_b = layout.index_to_pos(byte_b.max(byte_a));
    let scale = gtk::pango::SCALE;
    let lx = (pos_a.x() + pos_b.x() + pos_b.width()) / 2 / scale;
    let ly = pos_a.y() / scale;
    let lh = (pos_a.height() / scale).max(1);
    // Label-local → view-widget coords.
    let Some((vx, vy)) = label.translate_coordinates(view, f64::from(lx), f64::from(ly)) else {
        return false; // unallocated (GTK4Rs/AP-22/29)
    };
    let Some(vr) = ViewportRect::at(Viewport::of(view), vx as i32, vy as i32, lh) else {
        return false; // off-viewport (GTK4Rs/AP-26) — do not pin to a hidden anchor
    };
    pin_above(pop, &vr);
    true
}

/// Position the entry card over a cell-label selection (overlay-local coords).
fn position_card_on_cell(
    view: &CodePreviewView,
    overlay: &gtk::Overlay,
    bar: &gtk::Widget,
    label: &Label,
    a: i32,
    b: i32,
) -> bool {
    let layout = label.layout();
    let plain = label.text();
    let to_byte = |ch: i32| -> i32 {
        plain
            .chars()
            .take(ch.max(0) as usize)
            .map(|c| c.len_utf8() as i32)
            .sum()
    };
    let pos_a = layout.index_to_pos(to_byte(a));
    let pos_b = layout.index_to_pos(to_byte(b.max(a)));
    let scale = gtk::pango::SCALE;
    let lx = (pos_a.x() + pos_b.x() + pos_b.width()) / 2 / scale;
    let ly = pos_a.y() / scale;
    let lh = (pos_a.height() / scale).max(1);
    let Some((vx, vy)) = label.translate_coordinates(view, f64::from(lx), f64::from(ly)) else {
        return false;
    };
    // Same on-viewport gate the popovers use, through the same constructor — this card is
    // an in-surface GtkOverlay child rather than a popover, so it is not exposed to GTK4Rs/AP-26
    // itself, but "is there a visible anchor here?" is one question and deserves one
    // answer. The rect is discarded: `bar_placement` below places this card, by the
    // floating card's own rule.
    if ViewportRect::at(Viewport::of(view), vx as i32, vy as i32, lh).is_none() {
        return false;
    }
    place_entry_card(view.upcast_ref(), overlay, bar, (vx, vy), lh);
    true
}

/// Place the entry `bar` (a GtkOverlay child) for an anchor at `at` in `view`'s widget
/// coordinates, one line of `line_h` tall, by its start/top margins in **overlay-local**
/// coordinates. The tail both placements share, once each has its anchor and has passed
/// the on-viewport gate.
///
/// The margins are zeroed BEFORE measuring: GTK FOLDS a widget's own margins INTO its
/// `measure()`/`preferred_size()` result, so measuring the bar while it still carries the
/// PREVIOUS placement's margins double-counts them (natural height comes back as
/// content plus the old margin_top), and the next placement compounds the error — the
/// card drifts, and near the bottom the inflated height pins it to the top
/// (GTK4Rs/AP-87). The measure is
/// a fresh one — fine in the event phase this runs in, never from allocate.
///
/// View-widget coords → overlay-local by translation: the overlay wraps the
/// ScrolledWindow whose viewport fills it, so the origins nominally coincide, but
/// translate rather than assume (0,0)==(0,0) (researcher: gtkoverlaylayout copies the
/// child rect verbatim in overlay-local space; don't hard-code the identity).
fn place_entry_card(
    view: &gtk::Widget,
    overlay: &gtk::Overlay,
    bar: &gtk::Widget,
    (vx, vy): (f64, f64),
    line_h: i32,
) {
    let (ox, oy) = view
        .translate_coordinates(overlay, vx, vy)
        .map(|p| (p.0 as i32, p.1 as i32))
        .unwrap_or((vx as i32, vy as i32));
    bar.set_margin_start(0);
    bar.set_margin_top(0);
    let (_, nat) = bar.preferred_size();
    let (x, y) = bar_placement(
        ox,
        oy,
        line_h,
        nat.width(),
        nat.height(),
        overlay.width().max(1),
        view.height(),
    );
    bar.set_margin_start(x);
    bar.set_margin_top(y);
    reveal_card(bar, true);
}

/// Show or conceal a placed comment card without closing it. A card whose text has
/// scrolled out of view is concealed rather than hidden: it stays open, keeps its
/// draft and keeps keyboard focus, and only stops painting and taking clicks — so it
/// never sits over text it does not belong to (TDD 17.25). Placing it again reveals it.
///
/// Through the menu veil, which also conceals the card while a menu of its window is
/// open (TDD 17.82): the card is drawn only when both allow it, so neither can draw a
/// card the other concealed.
fn reveal_card(bar: &gtk::Widget, on: bool) {
    crate::widgets::menuveil::set_shown(bar, on);
}

/// Point `pop`'s arrow at the horizontal midpoint of the preview selection — the same
/// validation-safe geometry as the editor `point_format_overlay` (iter → rect →
/// `buffer_to_window_coords(Widget, …)`, never a position→iter hit-test, so it
/// sidesteps GTK4Rs/AP-15). Returns whether a valid on-screen anchor was set (so the caller
/// can decide to `popup` vs `popdown`).
fn point_at_selection(view: &CodePreviewView, pop: &FloatingCard) -> bool {
    let Some((start, end)) = view.buffer().selection_bounds() else {
        return false;
    };
    let r0 = view.iter_location(&start);
    let r1 = view.iter_location(&end);
    let (x0, y0) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, r0.x(), r0.y());
    let (x1, _y1) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, r1.x(), r1.y());
    let line_h = r0.height().max(1);
    let Some(vr) = ViewportRect::at(Viewport::of(view), (x0 + x1) / 2, y0, line_h) else {
        return false; // off-viewport (GTK4Rs/AP-26) — on EITHER axis (QA round 5, H-1)
    };
    pin_above(pop, &vr);
    true
}

/// Decide whether to show the buffer-selection action popover and place it. MUST be
/// called only from a context where `GtkTextView` geometry is VALIDATED — i.e. the
/// frame clock's `after-paint` phase (see `wire_annotation_overlay`), never a
/// wall-clock timeout or a bare tick callback, because every geometry read
/// (`iter_location`/`buffer_to_window_coords`) reads a lagging `yoffset` + cached
/// `find_line_top` and ONLY a paint validates them (GTK4Rs/AP-142, researcher
/// round 2). At that point `point_at_selection`'s on-viewport read is trustworthy: a
/// genuinely-visible selection reads on-viewport → show; a scrolled-away one reads
/// off-viewport → hide (the legitimate suppression). Marker-popover open → stay down.
/// A decision that `may_raise` nothing (see [`RaiseOwed`]) leaves a hidden card hidden.
fn decide_show_action_popover(view: &CodePreviewView, pop: &FloatingCard, may_raise: bool) {
    if view.annotation_sink().is_some()
        && point_at_selection(view, pop)
        && !view.marker_card_is_showing()
    {
        raise(pop, may_raise);
    } else {
        pop.popdown();
    }
}

/// Whether the action card's next decision may raise it, rather than only keep it up or
/// take it down.
///
/// A selection change owes the reader a raise: they just selected something. A catch-up
/// owes none. When a preview is mapped again (a tab or pane shown again), the selection
/// it still holds is the one the reader left, and they may have left the card down over
/// it (a scroll hides it). The catch-up must still take the card down when the
/// selection went while the preview was hidden (GTK4Rs/AP-120), but raising it would
/// pop it back up unasked. So a selection change sets the debt, the decision that acts
/// on it pays it, and a catch-up re-runs the decision without adding to it. A debt left
/// by a selection change whose decision a catch-up superseded is still honoured.
#[derive(Clone, Default)]
struct RaiseOwed(Rc<Cell<bool>>);

impl RaiseOwed {
    fn owe(&self) {
        self.0.set(true);
    }
    /// Settle the debt for a decision being made now; whether a raise was owed.
    fn pay(&self) -> bool {
        self.0.replace(false)
    }
}

/// Show the action card when a raise is owed. A card already up is left up: the
/// caller has just re-pinned it over the selection (`point_at_selection`,
/// `point_at_cell_selection`), and that re-pin is what moves it, so there is nothing
/// to add here for it.
fn raise(pop: &FloatingCard, may_raise: bool) {
    if may_raise {
        pop.popup();
    }
}

/// Position the floating entry `bar` (a GtkOverlay child) at the selection of any
/// `GtkTextView` (`view`), in **overlay-local** coordinates. Shared by the preview
/// create overlay AND the editor Annotate card (`window/editor_annotate.rs`), which
/// differ only in the concrete view type. Mirrors the editor format overlay's geometry
/// (`iter_location` → `buffer_to_window_coords(Widget, …)`, never a position→iter
/// hit-test, so it sidesteps GTK4Rs/AP-15) but targets an in-surface overlay child rather than
/// a popover (GTK4Rs/AP-83). Returns `false` when the selection is scrolled off-viewport.
///
/// This thin GTK shell (selection → widget coords → overlay-local) delegates the
/// bug-prone above/below + clamp arithmetic to the pure `bar_placement` helper and the
/// shared `saferizer::ViewportRect` gate. Runs ONLY in the event phase (Annotate click / action / coalesced driver),
/// NEVER inside the overlay's `get-child-position`/allocation: it calls
/// `buffer_to_window_coords` and `preferred_size`, which force GtkTextView layout
/// validation and a child measure — doing that from allocate re-enters layout (GTK4Rs/AP-22)
/// and bubbles `alloc_needed` (GTK4Rs/AP-104). The overlay's own layout reads only the plain
/// margins set here.
pub(crate) fn position_card(
    view: &impl IsA<gtk::TextView>,
    overlay: &gtk::Overlay,
    bar: &gtk::Widget,
) -> bool {
    let view = view.as_ref();
    let Some((start, end)) = view.buffer().selection_bounds() else {
        return false;
    };
    position_card_over(view, overlay, bar, &start, &end)
}

/// [`position_card`] for a span held as buffer offsets rather than the live selection:
/// the span the card was RAISED over, which a card holding a draft keeps after the
/// reader has clicked or selected elsewhere (TDD 17.70). Offsets past the end clamp to
/// it, since a reload can shorten the buffer under an open card.
pub(crate) fn position_card_at(
    view: &impl IsA<gtk::TextView>,
    overlay: &gtk::Overlay,
    bar: &gtk::Widget,
    (a, b): (i32, i32),
) -> bool {
    let view = view.as_ref();
    let buf = view.buffer();
    let n = buf.char_count();
    let start = buf.iter_at_offset(a.clamp(0, n));
    let end = buf.iter_at_offset(b.clamp(0, n));
    position_card_over(view, overlay, bar, &start, &end)
}

/// Re-place an open comment card after the view scrolls, so it moves with the text it
/// belongs to (TDD 17.25). The geometry is read in the frame clock's `after-paint`,
/// the one phase where a `GtkTextView` read matches what was painted (GTK4Rs/AP-142):
/// read straight from `value-changed` it lags the scroll and the card trails its text.
/// One handler at a time per card — a newer scroll replaces a pending one — and it
/// disconnects itself on its first fire. `place` returns `false` when the anchor has
/// scrolled out of view; the card is then concealed, still open, until a later scroll
/// places it again: scrolling never closes a card the reader is writing in.
pub(crate) fn follow_scroll_after_paint(
    view: &gtk::Widget,
    bar: &gtk::Widget,
    slot: &AfterPaintSlot,
    place: impl Fn() -> bool + 'static,
) {
    let bar = bar.downgrade();
    let place = move || {
        if !place() {
            if let Some(bar) = bar.upgrade() {
                reveal_card(&bar, false);
            }
        }
    };
    if let Some((clk, id)) = slot.borrow_mut().take() {
        clk.disconnect(id);
    }
    let Some(clock) = view.frame_clock() else {
        place();
        return;
    };
    view.queue_draw();
    let pending = slot.clone();
    let id = clock.connect_after_paint(move |clock| {
        if let Some((_, id)) = pending.borrow_mut().take() {
            clock.disconnect(id);
        }
        place();
    });
    *slot.borrow_mut() = Some((clock, id));
}

/// The one pending `after-paint` handler a card's scroll-follow may hold.
pub(crate) type AfterPaintSlot = Rc<RefCell<Option<(gtk::gdk::FrameClock, glib::SignalHandlerId)>>>;

fn position_card_over(
    view: &gtk::TextView,
    overlay: &gtk::Overlay,
    bar: &gtk::Widget,
    start: &gtk::TextIter,
    end: &gtk::TextIter,
) -> bool {
    let r0 = view.iter_location(start);
    let r1 = view.iter_location(end);
    let (x0, y0) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, r0.x(), r0.y());
    let (x1, _y1) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, r1.x(), r1.y());
    let line_h = r0.height().max(1);
    // See `position_card_on_cell`: one on-viewport question, one gate. The constructed
    // rect is discarded — `bar_placement` owns this card's clamping.
    if ViewportRect::at(Viewport::of(view), (x0 + x1) / 2, y0, line_h).is_none() {
        return false;
    }
    // Anchor on the selection MIDPOINT (x0..x1) at the first-line top y0 — the SAME anchor
    // `point_at_selection` gives the action popover — so `bar_placement` (which centers on
    // it) drops the entry card exactly where the popover's body sat, not at a corner.
    let mx = (x0 + x1) / 2;
    place_entry_card(
        view.upcast_ref(),
        overlay,
        bar,
        (f64::from(mx), f64::from(y0)),
        line_h,
    );
    true
}

/// Which selection the comment card was raised over, in the coordinates a live
/// selection arrives in.
///
/// Held only to answer "has the reader selected something ELSE?", which is a comparison
/// against what is on screen. It is deliberately NOT what Save writes to — that is
/// [`PendingTarget`], which crosses into source space at capture and carries its own
/// text, because the two questions fail differently: a wrong answer here keeps or drops
/// a card, and a wrong answer there edits the document in the wrong place.
#[derive(Clone)]
enum AnchorSel {
    Body(i32, i32),
    Cell(Label, i32, i32),
}

/// The selection popover's title.
pub(crate) const POPOVER_TITLE: &str = "Annotate";

/// The selection popover's buttons, in order, and what each raises (TDD 17.79). Label and
/// icon come from the shared Annotate table, so the pop-up and the toolbar's Annotate
/// section show the same four glyphs (TDD 17.80).
pub(crate) const POPOVER_ACTIONS: [(&crate::app::AnnotateItem, AnnotateKind); 4] = [
    (&crate::app::ANNOTATE_SUBMENU[0], AnnotateKind::Comment),
    (
        &crate::app::ANNOTATE_SUBMENU[1],
        AnnotateKind::Suggest(SuggestKind::Add),
    ),
    (
        &crate::app::ANNOTATE_SUBMENU[2],
        AnnotateKind::Suggest(SuggestKind::Replace),
    ),
    (
        &crate::app::ANNOTATE_SUBMENU[3],
        AnnotateKind::Suggest(SuggestKind::Delete),
    ),
];

/// Hand a new annotation to `v`'s sink. The sink mutates the editor buffer and
/// REBUILDS the preview widget tree, so it runs on an idle turn: running it inside a
/// button's "clicked" handler tears down and re-creates widgets while the press gesture
/// is still active, so GTK loses track of the active state up the
/// ScribCodePreviewView→…→window ancestor chain ("Broken accounting of active state for
/// widget …" — GTK4Rs/AP-30).
///
/// The preview selection is collapsed first, so the new annotation's wash is visible at
/// once: the sink re-tags the preview IN PLACE (never touching its selection), and GTK
/// paints the opaque selection OVER tag backgrounds, so a lingering selection masks the
/// just-applied annotation and makes it look as if it did not render. A cell annotation
/// has no buffer selection, so that is a no-op there.
fn send_create(v: &CodePreviewView, create: crate::codeview::CreateAnnotation) {
    let buf = v.buffer();
    if let Some((_, end)) = buf.selection_bounds() {
        buf.place_cursor(&end);
    }
    // Weak-capture the view across the idle hop (GTK4Rs/AP-63 parity).
    glib::idle_add_local_once(glib::clone!(
        #[weak]
        v,
        move || {
            if let Some(sink) = v.annotation_sink() {
                sink(crate::codeview::AnnotationEdit::Create(create));
            }
        }
    ));
}

/// Wire the create overlay onto a freshly rendered preview `view` (called once per
/// render, like the copy/link wiring). Two coordinated pieces:
///
/// 1. A **selection action popover** (`pop`) — a small non-autohide GtkPopover, styled
///    and behaving like the editor format overlay, shown over a live preview selection.
///    Currently it holds one **Annotate** button, but it is built as a button box so
///    more preview-selection actions can join it later. It is deliberately
///    `autohide(false)`: an autohide popover takes an X11 seat grab whose cross-surface
///    coordinate mis-delivery prelights/steals focus onto the top chrome (GTK4Rs/AP-83,
///    researcher-confirmed against gtk-4-6) — but a *buttons-only* non-autohide popover
///    needs no grab (exactly like the format overlay), so it is immune. Positioned with
///    [`point_at_selection`]; shown/hidden by the coalesced selection driver below.
///
/// 2. A **comment entry bar** (`bar`) — an **in-surface child of the preview's
///    GtkOverlay**, NOT a popover. The typing entry is the one piece that can't safely
///    live in a popover surface: on X11 a popover-surface entry relies on
///    backend-fragile keyboard delivery, and an *autohide* one would re-introduce the
///    focus theft. An in-surface overlay child shares the toplevel surface — ordinary
///    `grab_focus()`, no second origin, no grab. Clicking **Annotate** dismisses the
///    popover and reveals this bar at the selection (positioned via [`position_card`]).
///
/// Because the entry gives up the popover grab, its dismissal is wired explicitly: a
/// focus-leave controller and an Escape key controller on the bar. While the entry is
/// open, the action popover stays down and selection updates are suspended so typing is
/// never interrupted.
pub(crate) fn wire_annotation_overlay(
    view: &CodePreviewView,
    overlay: &gtk::Overlay,
    scroller: &gtk::ScrolledWindow,
    render_data: &Rc<RefCell<RenderData>>,
) {
    // ── 1. selection action popover (non-autohide, like the format overlay) ──────
    view.set_card_host(overlay);
    let pop = FloatingCard::new();
    pop.add_css_class("annotation-overlay");
    pop.attach(overlay, view);
    // Held by the view so opening a marker card can close it (the overlay owns it).
    view.store_overlay_popover(&pop);

    // Titled "Annotate", with what a selection can become: a comment, or a suggested
    // addition, replacement or deletion (TDD 17.79). Each button raises its card through
    // the one trigger below, as the `win.annotate` / `win.suggest` actions do.
    let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let title = gtk::Label::new(Some(POPOVER_TITLE));
    title.add_css_class("heading");
    title.set_xalign(0.0);
    title.set_margin_start(6);
    content.append(&title);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    let kind_buttons: Vec<(gtk::Button, AnnotateKind)> = POPOVER_ACTIONS
        .iter()
        .map(|&(item, kind)| {
            // Icon then label, so the glyph matches the toolbar's and the word still says
            // what it does. The label is the button's accessible name, as with_label's is.
            let button = gtk::Button::new();
            let inner = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            inner.append(&gtk::Image::from_icon_name(item.icon.name()));
            let text = gtk::Label::new(Some(item.label));
            inner.append(&text);
            button.set_child(Some(&inner));
            button.update_relation(&[gtk::accessible::Relation::LabelledBy(&[text.upcast_ref()])]);
            button.set_has_frame(false);
            actions.append(&button);
            (button, kind)
        })
        .collect();
    content.append(&actions);
    pop.set_child(Some(&content));

    // ── 2. comment entry bar (in-surface GtkOverlay child) ───────────────────────
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    // Use the const, not a literal — see the sibling editor card for why: this class is
    // shared with it purely for styling, and a bare literal would couple the two by
    // string coincidence and let them drift silently. It does NOT drive the
    // `win.select-all` standdown; that gates on the focused widget's TYPE
    // (`focus_in_text_entry`), covering every entry in the window rather than this card.
    bar.add_css_class(crate::window::ANNOTATION_CARD_CLASS);
    // It stays on the desktop theme like every other card over the preview, so it is the
    // same colour as the Annotate pop-up that opened it (TDD 17.65).
    // START/START + margin_start/margin_top position it via `position_card`; without an
    // explicit align an overlay child FILLs the overlay.
    bar.set_halign(gtk::Align::Start);
    bar.set_valign(gtk::Align::Start);
    // Shown only once Annotate is clicked.
    bar.set_visible(false);
    overlay.add_overlay(&bar);
    // Clip the bar to the overlay bounds (so a bar near an edge clips rather than
    // enlarging the overlay) and keep it OUT of the overlay's size measurement (the bar
    // must never influence the preview's allocated size).
    overlay.set_clip_overlay(&bar, true);
    overlay.set_measure_overlay(&bar, false);

    // True while the comment entry is showing — suspends the selection-driven popover.
    //
    // `pending` holds the selection captured when "Annotate" was clicked, already
    // crossed into SOURCE space and carrying its own text — see
    // [`super::PendingTarget`]. It used to hold two buffer offsets plus, for a table
    // cell, a second slot with the label and cell-local offsets; both were resolved at
    // Save against a `sourcemap` that any render or fold splice reinstalls wholesale while
    // the card sits open. One slot now, because a cell selection and a body selection
    // produce the same kind of answer once the crossing happens at capture.
    let entry_open = Rc::new(Cell::new(false));
    let pending: Rc<RefCell<Option<PendingTarget>>> = Rc::new(RefCell::new(None));
    // The SELECTION the card was raised over, in the coordinates the live selection
    // arrives in — a different job from `pending`, and the reason both exist. This one
    // answers "has the reader selected something else?", which is a comparison against
    // what is on screen right now and costs nothing if it is wrong; `pending` answers
    // "what does Save write to?", which is an instruction to edit the document and must
    // survive the document moving.
    let anchor_sel: Rc<RefCell<Option<AnchorSel>>> = Rc::new(RefCell::new(None));
    // What the card was raised for — a comment or a suggested edit — read at commit.
    let kind = Rc::new(Cell::new(AnnotateKind::Comment));
    let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));

    // Cancel any pending ~40 ms selection timer when the view unrealizes, so a torn-down
    // view does no selection work (GTK4Rs/AP-128). Captures only the `timer` Rc, never the
    // view, so it adds no reference cycle
    // (GTK4Rs/AP-63). `take()` no-ops if the timer already fired (the slot is cleared on fire), so
    // this never double-removes a stale SourceId.
    view.connect_unrealize({
        let timer = timer.clone();
        move |_| {
            if let Some(id) = timer.borrow_mut().take() {
                id.remove();
            }
        }
    });

    // Hide the entry bar and clear the open flag.
    let hide_entry: Rc<dyn Fn()> = Rc::new({
        // WEAK, not strong. `hide_entry` is captured by closures owned by controllers
        // added to `bar` ITSELF — the `focus` `connect_leave` below and `wire_escape`'s
        // key controller — so a strong `bar` clone here closes an uncollectable cycle
        // (bar → controller → closure → hide_entry(Rc) → bar). That stranded the whole
        // comment card every render — the `GtkEntry` and its internal `GtkText`
        // gestures/controllers (`GtkGestureClick`/`GtkGestureDrag`/`GtkEventControllerKey`),
        // each holding a GHashTable — leaking RSS unbounded per live-reload
        // (GTK4Rs/AP-63; the weak-capture idiom it enforces is GTK4Rs/AP-63). Upgrading is
        // a no-op once the card is gone: nothing to hide.
        let bar = bar.downgrade();
        let entry_open = entry_open.clone();
        move || {
            entry_open.set(false);
            if let Some(bar) = bar.upgrade() {
                bar.set_visible(false);
            }
        }
    });

    // Dismiss the card AND hand the keyboard back to the preview — the one exit both the
    // commit (Enter, Save) and the cancel (Escape, ×) take, so neither can leave the focus
    // behind. Hiding the card that holds the focus does not move it here: GTK defers a
    // successor to after-paint and picks the first focusable ancestor of the card or,
    // failing that, the window's first focusable widget (gtkwindow.c
    // `maybe_unset_focus_and_default`, 4.6.9). Grabbing a visible widget straight after
    // the hide cancels that deferred move (`gtk_window_root_set_focus`). The view is
    // captured weak, as `hide_entry` captures the bar, for the same cycle.
    let dismiss_entry: Rc<dyn Fn()> = Rc::new({
        let hide_entry = hide_entry.clone();
        let view = view.downgrade();
        move || {
            hide_entry();
            if let Some(v) = view.upgrade() {
                v.grab_focus();
            }
        }
    });

    // Commit: read the captured span + comment, create, then hide. `CommentEntry` wires
    // this to BOTH Enter and the Save button, so the two routes cannot diverge — the
    // defect recorded on the third copy of this surface.
    // Set once the field exists (below); the commit only runs after that.
    let refusal: Rc<RefCell<Option<gtk::Label>>> = Rc::new(RefCell::new(None));
    let card = CommentEntry::new("", {
        let view = view.downgrade();
        let pending = pending.clone();
        let dismiss_entry = dismiss_entry.clone();
        let kind = kind.clone();
        let refusal = refusal.clone();
        move |text: &str| {
            let Some(v) = view.upgrade() else { return };
            // A suggestion holding its own closer is refused, not altered (TDD 17.79):
            // nothing is written, the card stays open on the text as typed, and says why.
            if let crate::preview::annotate::AnnotateKind::Suggest(k) = kind.get() {
                if let Some(why) = crate::annotate::suggest::new_suggestion_refusal(k, text) {
                    if let Some(label) = refusal.borrow().as_ref() {
                        crate::widgets::comment_entry::refuse(label, &why);
                    }
                    return;
                }
            }
            // The selection was resolved into source space when the card was RAISED, so
            // nothing here consults a map that may have been replaced since.
            // `apply_annotation_edit` re-locates the target in the live source and
            // routes Create::Highlight through `insert_or_extend_highlight` (overlap
            // union for already-annotated claims).
            let create = pending
                .borrow_mut()
                .take()
                .and_then(|target| target.with_text(kind.get(), text));
            // Dismiss the bar now (cheap; touches no document widgets), but DEFER the
            // sink — which mutates the buffer and REBUILDS the preview widget tree
            // (set_buffer + re-render) — to an idle turn. Running that rebuild
            // synchronously inside the Save button's "clicked" handler tears down and
            // re-creates widgets while the press gesture is still active, so GTK loses
            // track of the active state up the ScribCodePreviewView→…→window ancestor
            // chain ("Broken accounting of active state for widget …" — GTK4Rs/AP-30).
            // Deferring lets the gesture finish first. (Entry `activate` reaches here
            // too and is deferred identically.)
            dismiss_entry();
            if let Some(create) = create {
                send_create(&v, create);
            }
        }
    });
    card.style_as_card();
    let entry = card.field.clone();
    let hint = card.hint();
    // The field with the reason a Save was refused under it (TDD 17.79).
    let refusal_label = crate::widgets::comment_entry::refusal_label(&card.field);
    refusal.replace(Some(refusal_label.clone()));
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.append(&card.area);
    column.append(&refusal_label);
    bar.append(&column);
    bar.append(&card.save);
    bar.append(&card.close);

    // Raise the card over the CURRENT preview selection for the kind asked for: capture
    // the selection, then — as the shared decision (`PendingTarget::opening`) says —
    // refuse it with a notice, write it at once (a deletion), or reveal + position the
    // card and focus it. Stored on the view as the annotate trigger AND called by the
    // popover's buttons, so the `win.annotate` / `win.suggest` actions (keyboard, menu,
    // toolbar) and the buttons share one code path (SSOT). View + overlay are captured
    // WEAK (the view OWNS this closure via `set_annotate_trigger`, so a strong
    // self/ancestor capture would be an uncollectable cycle — GTK4Rs/AP-63);
    // pop/bar/entry/hint are captured weak too and upgraded inside.
    let show_entry: crate::codeview::AnnotateTrigger = Rc::new({
        let view = view.downgrade();
        let overlay = overlay.downgrade();
        let pop = pop.downgrade();
        let bar = bar.downgrade();
        let entry = entry.downgrade();
        let hint = hint.downgrade();
        let entry_open = entry_open.clone();
        let pending = pending.clone();
        let anchor_sel = anchor_sel.clone();
        let kind = kind.clone();
        let render_data = render_data.clone();
        move |asked: AnnotateKind| {
            let (Some(v), Some(ov), Some(pop), Some(bar), Some(entry), Some(hint)) = (
                view.upgrade(),
                overlay.upgrade(),
                pop.upgrade(),
                bar.upgrade(),
                entry.upgrade(),
                hint.upgrade(),
            ) else {
                return;
            };
            // Prefer buffer selection; fall back to a table-cell label selection (table-cell
            // annotation). Either is crossed into SOURCE space HERE, against this render's
            // own map — the map the commit used to consult, at the one moment it is
            // certainly the map the reader is looking at.
            let cell = selected_cell_label(&v);
            let buffer_sel = v.buffer().selection_bounds().filter(|(a, b)| a != b);
            let (target, raised_over) = {
                let rd = render_data.borrow();
                if let Some((label, a, b)) = cell {
                    let target = cell_sourcemap(&label).and_then(|tree| {
                        capture_selection(&tree, &rd.shifts, &rd.md_owned, &rd.original_owned, a, b)
                    });
                    (target, AnchorSel::Cell(label, a, b))
                } else if let Some((a, b)) = buffer_sel {
                    let target = capture_selection(
                        &rd.sourcemap,
                        &rd.shifts,
                        &rd.md_owned,
                        &rd.original_owned,
                        a.offset(),
                        b.offset(),
                    );
                    (target, AnchorSel::Body(a.offset(), b.offset()))
                } else {
                    return;
                }
            };
            // Decided against the LIVE source — what the commit will act on — falling
            // back to the render's own when the view has no window's document (a bare
            // render). Reading the render's offsets against the editor's text would be a
            // second answer to one question, and the two disagree while the reader types.
            let source = crate::window::host_window(&v)
                .and_then(|w| crate::window::document_source(&w))
                .unwrap_or_else(|| render_data.borrow().original_owned.clone());
            let Some(target) = target else { return };
            let (prefill, open_at, hint_text, field_name) = match target.opening(asked, &source) {
                Opening::Refused(notice) => {
                    pop.popdown();
                    crate::window::announce_annotation_refused(&v, notice);
                    return;
                }
                Opening::Write(create) => {
                    pop.popdown();
                    send_create(&v, create);
                    return;
                }
                // A comment opens with the comment(s) it will MERGE:
                // `insert_or_extend_highlight` replaces every intersecting construct,
                // `{>>comment<<}` included, with the union carrying the new comment.
                // Showing them makes the merge visible and user-controlled — what the
                // reader sees is what is written back. A replacement opens with the text
                // it replaces, to be amended.
                Opening::Card {
                    prefill,
                    open_at,
                    hint,
                    name,
                } => (prefill, open_at, hint, name),
            };
            *pending.borrow_mut() = Some(target);
            kind.set(asked);
            hint.set_label(hint_text);
            crate::a11y::name_field(&entry, field_name);
            pop.popdown();
            crate::widgets::comment_entry::open_comment(&entry, &prefill);
            entry_open.set(true);
            // Show the card BEFORE positioning it. `position_card` centers the card on the
            // selection midpoint via `bar.preferred_size()`, but `gtk_widget_measure`
            // early-returns 0 for a NOT-visible widget — so measuring while hidden yields
            // width 0 and the card's LEFT edge (not its centre) lands on the midpoint
            // (GTK4Rs/AP-85 / GTK4Rs/T-2 family). Measure needs visibility, not allocation.
            bar.set_visible(true);
            match &raised_over {
                AnchorSel::Cell(label, a, b) => {
                    position_card_on_cell(&v, &ov, bar.upcast_ref(), label, *a, *b);
                }
                AnchorSel::Body(..) => {
                    position_card(&v, &ov, bar.upcast_ref());
                }
            }
            *anchor_sel.borrow_mut() = Some(raised_over);
            // As the opening decided: a merged comment opens with the caret at the END,
            // unselected, so the first keystroke cannot erase it; a replacement opens on
            // its text SELECTED, so typing replaces it (TDD 17.40, 17.79).
            crate::widgets::comment_entry::focus_field(&entry, open_at);
        }
    });
    view.set_annotate_trigger(show_entry.clone());
    for (button, asked) in kind_buttons {
        let show_entry = show_entry.clone();
        button.connect_clicked(move |_| show_entry(asked));
    }

    wire_action_card_escape(overlay, view, &pop);

    // Escape on the entry bar, or its corner ×, dismisses it and returns focus to the
    // preview (an in-surface overlay child has no popover autohide, so this is wired
    // explicitly).
    card.wire_cancel(&bar, {
        let dismiss_entry = dismiss_entry.clone();
        move || dismiss_entry()
    });

    // Focus leaving the WHOLE bar while the entry is open dismisses it (the entry gave
    // up the popover's outside-click autohide). Focus moving between the entry and Save
    // stays inside the bar subtree, so `leave` fires only for a genuine outside click /
    // focus move. On commit `hide_entry()` has already cleared `entry_open`, so the
    // ensuing leave from the hidden entry is a no-op (no double dismiss).
    //
    // Not while the card holds a draft: a comment the reader has typed or changed closes
    // only when they say so (TDD 17.70).
    let focus = gtk::EventControllerFocus::new();
    focus.connect_leave({
        let hide_entry = hide_entry.clone();
        let entry_open = entry_open.clone();
        let entry = entry.downgrade();
        move |_| {
            let draft = entry
                .upgrade()
                .is_some_and(|e| crate::widgets::comment_entry::holds_draft(&e));
            if entry_open.get() && !draft {
                hide_entry();
            }
        }
    });
    bar.add_controller(focus);

    // Coalesced show / reposition / hide of the ACTION POPOVER, mirroring the editor
    // format overlay: `mark-set` fires on every step of a drag-select, so updates are
    // debounced through one replaceable ~40 ms timer rather than popping up per event.
    // Generation token for the action popover's deferred `after-paint` anchor read
    // (GTK4Rs/AP-142). Bumped on every selection change, so a one-shot
    // `after-paint` handler still pending from an earlier selection cancels itself when
    // a newer selection supersedes its anchor before that paint lands.
    let anchor_gen = Rc::new(Cell::new(0u64));
    // The single in-flight `after-paint` handler (GTK4Rs/AP-142, researcher note 3):
    // a one-shot handler disconnects itself on its first fire, but if a NEWER selection
    // arms before the old one's paint lands, disconnect the old handler up front so a
    // never-firing handler can't dangle on the frame clock. One slot, always the latest.
    let pending_after_paint: Rc<RefCell<Option<(gtk::gdk::FrameClock, glib::SignalHandlerId)>>> =
        Rc::new(RefCell::new(None));
    let raise_owed = RaiseOwed::default();
    // Re-runs the show/hide decision, owing no raise: the map catch-up below.
    let arm = {
        let raise_owed = raise_owed.clone();
        let view = view.downgrade();
        let pop = pop.clone();
        let entry_open = entry_open.clone();
        let timer = timer.clone();
        let hide_entry = hide_entry.clone();
        let anchor_sel = anchor_sel.clone();
        let anchor_gen = anchor_gen.clone();
        let pending_after_paint = pending_after_paint.clone();
        let entry = entry.downgrade();
        move || {
            if let Some(id) = timer.borrow_mut().take() {
                id.remove();
            }
            // A newer selection event: invalidate any anchor poll still in flight.
            anchor_gen.set(anchor_gen.get().wrapping_add(1));
            let view = view.clone();
            // Weak-capture `pop` too, so this deferred closure holds NO strong widget across
            // the ~40 ms wait (GTK4Rs/AP-128).
            let pop = pop.downgrade();
            let entry_open = entry_open.clone();
            let hide_entry = hide_entry.clone();
            let entry = entry.clone();
            let timer_inner = timer.clone();
            let anchor_sel = anchor_sel.clone();
            let anchor_gen = anchor_gen.clone();
            let pending_after_paint = pending_after_paint.clone();
            let raise_owed = raise_owed.clone();
            let id = glib::timeout_add_local_once(Duration::from_millis(40), move || {
                timer_inner.replace(None);
                let Some(v) = view.upgrade() else { return };
                let Some(pop) = pop.upgrade() else { return };
                let buf_sel = v.buffer().selection_bounds().filter(|(a, b)| a != b);
                let cell_sel = selected_cell_label(&v);
                // A selection the app put back is not one the reader made, so the raise
                // it asked for is not owed (TDD 17.81).
                let put_back =
                    &gtk::subclass::prelude::ObjectSubclassIsExt::imp(&v).put_back_selection;
                if put_back.get().is_some()
                    && put_back.get() == buf_sel.as_ref().map(|(a, b)| (a.offset(), b.offset()))
                {
                    raise_owed.pay();
                } else {
                    put_back.set(None);
                }

                // Dismiss the card only when the user has selected something
                // ELSE — and CHECK that, rather than infer it from "a selection signal
                // fired".
                //
                // This used to assume the two were the same thing ("typing in the comment
                // entry moves no buffer marks, so it never fires while the user types").
                // Typing indeed doesn't — but *selecting* does, and destructively.
                // `GtkText` writes every selection change to the display-level PRIMARY
                // clipboard, keyboard included (gtktext.c:3477, gated only on being
                // realized). When the card's entry claims PRIMARY it takes it FROM the
                // preview, and GTK responds by **clearing the preview buffer's selection
                // outright** — which fires `mark-set`. So Ctrl+A or Shift+Home inside the
                // card destroyed the card the user was typing into, discarding the comment.
                //
                // Note this is why muting our own GTK4Rs/AP-28 PRIMARY listener does NOT fix it:
                // the `mark-set` comes from GTK clearing the buffer, not from our listener.
                // Verified live (Xvfb + openbox): Shift+Home fires no accelerator at all
                // and still dismissed — which is what rules out the accelerator collision
                // as the mechanism, and what a fix aimed only at Ctrl+A would have missed.
                //
                // The rule that survives all of it: a selection that is merely GONE is not
                // the user choosing a different anchor. It is either our own PRIMARY theft
                // (above) or a click in the document — and a click moves focus out of the
                // card, which the focus-`leave` controller already dismisses on. Only a
                // different, NON-EMPTY selection supersedes the card's anchor. The commit
                // reads `pending`, never the live selection, so an anchor
                // cleared underneath it costs the card nothing.
                let anchor = anchor_sel.borrow().clone();
                let superseded = match &anchor {
                    // Cell-anchored: a body selection, or a selection in a different cell
                    // (or a different range in this one), supersedes it.
                    Some(AnchorSel::Cell(label, sa, sb)) => {
                        buf_sel.is_some()
                            || cell_sel
                                .as_ref()
                                .is_some_and(|(l, a, b)| l != label || (*a, *b) != (*sa, *sb))
                    }
                    // Body-anchored: a cell selection, or a different body range.
                    Some(AnchorSel::Body(sa, sb)) => {
                        cell_sel.is_some()
                            || buf_sel
                                .as_ref()
                                .map(|(a, b)| (a.offset(), b.offset()))
                                .is_some_and(|s| s != (*sa, *sb))
                    }
                    None => cell_sel.is_some() || buf_sel.is_some(),
                };
                // A draft holds the card through a new selection too: only the reader's
                // own cancel or commit closes a comment they have changed (TDD 17.70).
                let draft = entry
                    .upgrade()
                    .is_some_and(|e| crate::widgets::comment_entry::holds_draft(&e));
                if entry_open.get() && (!superseded || draft) {
                    // Noise, or a draft. Return outright — falling through would also re-evaluate the
                    // action popover and pop it up ON TOP of the still-open card. The
                    // debt is settled all the same: the selection is still the one the
                    // card was opened over, so nothing new was selected, and a debt left
                    // standing here would be paid by the next catch-up, which would pop
                    // the card up over a selection the reader closed the entry on.
                    raise_owed.pay();
                    return;
                }
                if entry_open.get() {
                    hide_entry();
                }
                // Keep the `win.annotate` action's enabled state in step with the
                // preview selection (the action, its accelerator, and — later — its
                // menu/toolbar surfaces all gate on this). Recomputed from the window's
                // single source of truth so the popover and the action never diverge.
                if let Some(win) = crate::window::host_window(&v) {
                    crate::window::update_annotate_action_state(&win);
                    // The same selection change re-derives the status bar's selection
                    // word count, including a table cell's, which no buffer signal
                    // reports (TDD 16.11, GTK4Rs/AP-28).
                    crate::window::note_selection_changed(&win);
                }
                // Marker popover open (table-cell annotation): a table-cell selection stays
                // live when its margin marker is clicked, so the create popover must stay
                // down rather than stack over the marker popover.
                if v.marker_card_is_showing() {
                    raise_owed.pay();
                    pop.popdown();
                    return;
                }
                // Cell-label anchor: a GtkLabel's Pango layout is measured synchronously
                // (it is NOT lazily height-validated like a GtkTextView line), so its
                // geometry is trustworthy in this same turn — decide immediately.
                if let Some((label, a, b)) = cell_sel {
                    let may_raise = raise_owed.pay();
                    if v.annotation_sink().is_some()
                        && point_at_cell_selection(&v, &label, a, b, &pop)
                    {
                        raise(&pop, may_raise);
                    } else {
                        pop.popdown();
                    }
                    return;
                }
                if buf_sel.is_none() {
                    raise_owed.pay();
                    pop.popdown();
                    return;
                }

                // Buffer selection. The DECISION is SHOW — a pointer-drag selection is
                // on-screen by construction, and a keyboard caret the view keeps visible; the
                // only legitimate HIDE is a scrolled-AWAY selection, which the scroll handler
                // below already covers. The hard part is POSITIONING without a stale read.
                //
                // Every GtkTextView geometry read (`iter_location`/`buffer_to_window_coords`,
                // and `get_visible_rect` — which returns `yoffset` verbatim) reads a LAGGING
                // `yoffset` + a cached, possibly-ESTIMATED `find_line_top`. ONLY a PAINT
                // validates them: gtk_text_view paint runs `flush_first_validate` and asserts
                // `onscreen_validated`, then draws at `find_line_top − yoffset` — the identical
                // transform the read uses (researcher round 2, gtk-4.6.9; GTK4Rs/AP-142).
                // So a read agrees with the painted position IFF it happens AFTER a paint of
                // the current scroll state. The earlier fixes read too early: a 40 ms
                // WALL-CLOCK timeout can fire before any paint, and even a bare
                // `add_tick_callback` samples at the frame clock's UPDATE phase — BEFORE paint
                // — so two ticks read the same pre-validation estimate and "converge"
                // stably-WRONG, placing a genuinely-visible selection off-viewport → the guard
                // hid it (live-confirmed on a large doc, real compositor; GTK4Rs/AP-56).
                //
                // Fix: read + decide in the ONE phase where geometry is validated — the frame
                // clock's `after-paint`, which fires AFTER `flush_first_validate`. Queue a draw
                // to guarantee a paint happens, connect a ONE-SHOT `after-paint`, decide there,
                // disconnect immediately. The generation token cancels if a newer selection
                // supersedes before the paint. Nothing strong-captures the view (GTK4Rs/AP-63).
                // Disconnect any still-pending after-paint handler from an EARLIER selection
                // before arming a new one, so a handler whose paint never lands (view
                // unmapped/occluded mid-flight) can't dangle (researcher note 3).
                if let Some((clk, id)) = pending_after_paint.borrow_mut().take() {
                    clk.disconnect(id);
                }
                let Some(clock) = v.frame_clock() else {
                    // Unmapped (no frame clock): best-effort direct decision.
                    decide_show_action_popover(&v, &pop, raise_owed.pay());
                    return;
                };
                v.queue_draw(); // guarantee a paint so `after-paint` fires with validated geometry
                let my_gen = anchor_gen.get();
                let anchor_gen = anchor_gen.clone();
                let v_weak = v.downgrade();
                let pop_weak = pop.downgrade();
                let pap = pending_after_paint.clone();
                let raise_owed = raise_owed.clone();
                let id = clock.connect_after_paint(move |clock| {
                    // One-shot: clear the shared slot + disconnect self on the first fire —
                    // the paint that just ran validated the on-screen band, so this single
                    // frame is enough (no stability race, no cap to tune). Gen-checked INSIDE
                    // the handler: a scroll/new-selection between `queue_draw` and this fire
                    // must not let a stale handler show (researcher note 1).
                    if let Some((_, id)) = pap.borrow_mut().take() {
                        clock.disconnect(id);
                    }
                    let (Some(v), Some(pop)) = (v_weak.upgrade(), pop_weak.upgrade()) else {
                        return;
                    };
                    if anchor_gen.get() != my_gen {
                        return; // a newer selection superseded this one before the paint
                    }
                    decide_show_action_popover(&v, &pop, raise_owed.pay());
                });
                *pending_after_paint.borrow_mut() = Some((clock, id));
            });
            timer.replace(Some(id));
        }
    };
    // The same, for a reflow under an open card (the width hook below).
    let rearm = arm.clone();
    // Every selection change: owes the reader a raise, then decides.
    let schedule = {
        let arm = arm.clone();
        move || {
            raise_owed.owe();
            arm();
        }
    };

    // Selection changes (mark-set on drag/click, the has-selection property) drive
    // show/hide. CRUCIAL: connect on the CURRENT buffer AND re-connect on every buffer
    // swap. `re_render` replaces the preview buffer via `set_buffer` — which the
    // live-refresh after each annotation triggers — silently dropping the old buffer's
    // handlers; without re-wiring, the overlay would work for the FIRST annotation only
    // (GTK4Rs/AP-82). `notify::buffer` fires on the VIEW (which survives the swap) each time
    // the buffer is replaced, so we re-attach to the new buffer.
    let connect_selection: Rc<dyn Fn(&gtk::TextBuffer)> = Rc::new({
        let schedule = schedule.clone();
        let view = view.downgrade();
        move |buffer: &gtk::TextBuffer| {
            buffer.connect_mark_set({
                let schedule = schedule.clone();
                let view = view.clone();
                move |buf, _iter, mark| {
                    let name = mark.name();
                    if name.as_deref() == Some("insert")
                        || name.as_deref() == Some("selection_bound")
                    {
                        // A genuine buffer-cursor placement (a click in the body / empty
                        // area, collapsing to no buffer selection) means the user clicked
                        // AWAY from any table cell. A cell `GtkLabel`'s selection is sticky
                        // — a buffer click does NOT clear it (selection island) — so the
                        // create popover would otherwise linger over a cell "until you
                        // select text outside the table" (table-cell annotation). Clear lingering cell
                        // selections here so the subsequent `schedule` dismisses the
                        // popover, matching the body-selection dismissal.
                        if !buf.has_selection() {
                            if let Some(v) = view.upgrade() {
                                clear_cell_selections(&v);
                            }
                        }
                        schedule();
                    }
                }
            });
            buffer.connect_notify_local(Some("has-selection"), {
                let schedule = schedule.clone();
                move |_buf, _| schedule()
            });
        }
    });
    connect_selection(&view.buffer());
    wire_cell_press_exclusivity(view);
    view.connect_notify_local(Some("buffer"), {
        let connect_selection = connect_selection.clone();
        move |v: &CodePreviewView, _| connect_selection(&v.buffer())
    });

    // Table-cell selection driver (table-cell annotation). A `GtkLabel` cell is a selection island:
    // selecting inside it fires NO buffer signal (no `mark-set`/`has-selection` — the
    // text is not in the buffer), so the buffer-signal wiring above never runs for a
    // cell selection. The one cross-environment signal a selectable label exposes is the
    // DISPLAY-level primary clipboard's `changed` (GTK4Rs/AP-28 — the same signal Copy uses to
    // track cell selections). Route it through the SAME coalesced `schedule` as buffer
    // selections so a cell selection reaches full parity: it re-evaluates the action
    // popover (auto-show/-hide) AND refreshes `win.annotate`'s enabled state
    // (`schedule` calls `update_annotate_action_state`) AND dismisses the entry card
    // when the selection changes — the three things buffer selections already get. The
    // handler is stored on the view and disconnected in `dispose` (the primary clipboard
    // is long-lived; a per-render leak would otherwise accumulate — GTK4Rs/AP-28).
    //
    // NOTE: this listener over-fires badly — `::changed` means "the display's
    // PRIMARY *ownership* changed", NOT "our document's selection changed", and PRIMARY is
    // display-global (another application claiming it lands here too). It is left unguarded
    // on purpose: the dismissal decision is guarded ONCE, at the choke point inside
    // `schedule`'s timer, which is the only place that can distinguish noise from a genuine
    // re-anchor — and which also covers the `mark-set` route this guard could never reach.
    // One choke point, not two half-guards.
    //
    // The same emission re-inks a table cell's selected link text (`widgets::table::
    // linkink`, case 1) — immediately rather than through `schedule`, since it is the
    // paint of the selection itself and must not trail the drag that makes it.
    {
        let clip = view.primary_clipboard();
        let schedule = schedule.clone();
        let weak_view = view.downgrade();
        // PRIMARY is display-global, so every preview of every tab in every window hears
        // each claim: one drag step in one pane woke all of them (57 handlers per step in a
        // session of 11 windows). Only a mapped view can show a bubble or a selection ink,
        // so an unmapped one (a background tab, or a preview the view mode hides) skips
        // the work and catches up once when it is mapped again. A minimized window, or one
        // on another virtual desktop, is NOT unmapped: GTK 4.6.9 on X11 under KWin leaves
        // its widgets mapped (measured; the X window itself is unmapped, GTK4Rs/AP-371), so
        // such a window still does the work. The catch-up is not optional: a claim made elsewhere may
        // have cleared this view's cell selection while it was hidden (GTK4Rs/AP-120). It
        // owes no raise, so it re-inks and takes the card down for a selection that went,
        // and never pops the card back up over one the reader left (`RaiseOwed`).
        let id = clip.connect_changed({
            let schedule = schedule.clone();
            let weak_view = weak_view.clone();
            move |_| {
                let Some(view) = weak_view.upgrade() else {
                    return;
                };
                if !view.is_mapped() {
                    return;
                }
                crate::widgets::table::refresh_cell_selection_ink(&view);
                schedule();
            }
        });
        view.store_primary_sel_handler(&clip, id);
        view.connect_map(move |view| {
            // The find bar may have opened or closed while another tab was shown.
            crate::preview::refresh_selection_marks(view);
            arm();
        });
    }

    // Hide on scroll (unless the entry is open — the anchor scrolls away but the user
    // is mid-comment). The popover's pointing-to rect is in widget coords and goes stale
    // on scroll, so pop it down. The scroller's OWN vadjustment is the live one here —
    // the view's is not yet propagated at wire time (same rationale as
    // wire_scroll_position_tracking / GTK4Rs/AP-55), so drive off the scroller's.
    //
    // Only a scroll that MOVES the text hides it. A wheel step leaves a fractional value
    // and the view paints at the truncated one; showing this popover (parented to the
    // view) allocates the view, which writes the truncated value back — a `value-changed`
    // that moves nothing. Hiding on that closed the popover in the frame it opened: the
    // first selection after a wheel scroll showed no Annotate popover. Same rule as the
    // editor's formatting overlay.
    //
    // Nor does a reflow, which moves the value too: a window resize that re-wraps the
    // lines above the viewport shifts the value to keep the top line where it was, and
    // hiding on that closed the card on every resize. So the test is the text
    // at the top, `PaintedTop`, which covers the fractional write-back as well. A reflow
    // still moves the selection, so a width change re-runs the decision for a card that is
    // up, owing no raise: it re-pins over where the selection now is, and flips there if
    // there is no room above (TDD 17.64).
    {
        use crate::saferizer::viewport::PaintedTop;
        let vadj = scroller.vadjustment();
        let painted = Cell::new(PaintedTop::at(view, vadj.value()));
        let width = Cell::new(view.width());
        let follow = rearm.clone();
        // The comment card, open over the span it was raised for, follows that span.
        let card_slot: AfterPaintSlot = Rc::new(RefCell::new(None));
        let follow_card = {
            let view = view.downgrade();
            let overlay = overlay.downgrade();
            let bar = bar.downgrade();
            let anchor_sel = anchor_sel.clone();
            move || {
                let (Some(v), Some(ov), Some(bar)) =
                    (view.upgrade(), overlay.upgrade(), bar.upgrade())
                else {
                    return;
                };
                let anchor_sel = anchor_sel.clone();
                let (vw, ow, bw) = (v.downgrade(), ov.downgrade(), bar.downgrade());
                follow_scroll_after_paint(
                    v.upcast_ref(),
                    bar.upcast_ref(),
                    &card_slot,
                    move || {
                        let (Some(v), Some(ov), Some(bar)) =
                            (vw.upgrade(), ow.upgrade(), bw.upgrade())
                        else {
                            return false;
                        };
                        match anchor_sel.borrow().clone() {
                            Some(AnchorSel::Body(a, b)) => {
                                position_card_at(&v, &ov, bar.upcast_ref(), (a, b))
                            }
                            Some(AnchorSel::Cell(label, a, b)) => {
                                position_card_on_cell(&v, &ov, bar.upcast_ref(), &label, a, b)
                            }
                            None => false,
                        }
                    },
                );
            }
        };
        let card = bar.downgrade();
        vadj.connect_value_changed(glib::clone!(
            #[weak(rename_to = p)]
            pop,
            #[weak(rename_to = v)]
            view,
            #[strong]
            entry_open,
            move |adj| {
                use gtk::subclass::prelude::ObjectSubclassIsExt;
                let top = PaintedTop::at(&v, adj.value());
                let moved = painted.replace(top) != top;
                // Only the READER's scroll closes the card. GTK 4.6.9 does not hold the
                // top paragraph through a re-wrap: the value lands a line off, and the
                // view's own re-anchor (`reanchor_to_reading_line`) then animates back
                // to the reading line — a run of value changes that move the painted
                // top yet are not the reader's. The first comes with the width change;
                // the rest are programmatic, which `user_scrolling` (set by every
                // hand-scroll input, cleared by every programmatic scroll) tells apart,
                // as the marker card's dismissal does.
                let resized = width.replace(v.width()) != v.width();
                if moved && !resized && v.imp().user_scrolling.get() && !entry_open.get() {
                    p.popdown();
                } else if moved && p.is_visible() && !entry_open.get() {
                    // The view's own travel moved the word under a card that stays up:
                    // re-pin it where the word now is. The width hook's re-pin can land
                    // before the re-anchor's animation ends, leaving the card pinned to
                    // where the word was mid-travel.
                    follow();
                } else if moved
                    && entry_open.get()
                    && card.upgrade().is_some_and(|c| c.is_visible())
                {
                    // The card the reader is writing in stays open and moves with its
                    // text, by any scroll — the reader's or the view's own (TDD 17.25).
                    follow_card();
                }
            }
        ));
        let pop = pop.downgrade();
        scroller
            .hadjustment()
            .connect_notify_local(Some("page-size"), move |_, _| {
                if pop.upgrade().is_some_and(|p| p.is_visible()) {
                    rearm();
                }
            });
    }
    // NB: the scroll handler above deliberately does NOT bump `anchor_gen`. An in-flight
    // anchor poll (GTK4Rs/AP-142) re-reads `selection_start_widget_y` every frame, so it
    // self-corrects to the current scroll position rather than needing cancellation — and
    // cancelling it on each `value-changed` while a pending post-`select`+scroll is still
    // SETTLING (vadj changes over several frames) would abort the poll before it converges,
    // leaving an on-viewport selection with no popover. Only a NEW selection (via
    // `schedule`) supersedes a poll.
}

/// The widget name of the controller [`wire_action_card_escape`] installs.
const ACTION_CARD_ESCAPE_NAME: &str = "scrib-action-card-escape";

/// Escape takes the action card down, as it does the editor's formatting bar (TDD 10.8):
/// a [`FloatingCard`] has no popover's Escape of its own.
///
/// On `overlay`, because the focus is in the view, in one of its table cells, or on one of
/// the card's own buttons, and all three are inside it. Bubble phase, so the comment entry
/// and a marker's card answer first. It claims the key only when it closed something, so
/// the next Escape still reaches the find bar's window-level handler.
fn wire_action_card_escape(overlay: &gtk::Overlay, view: &CodePreviewView, pop: &FloatingCard) {
    let key = gtk::EventControllerKey::new();
    key.set_name(Some(ACTION_CARD_ESCAPE_NAME));
    key.connect_key_pressed(glib::clone!(
        #[weak]
        view,
        #[weak]
        pop,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, keyval, _code, _mods| {
            if keyval != gtk::gdk::Key::Escape || !pop.is_visible() {
                return glib::Propagation::Proceed;
            }
            // Hiding the widget that holds the focus leaves GTK to pick a successor, so
            // hand it back first. Focus in the text or a cell stays where it is.
            let on_card = pop
                .root()
                .and_then(|r| r.focus())
                .is_some_and(|f| f.is_ancestor(&pop));
            pop.popdown();
            if on_card {
                view.grab_focus();
            }
            glib::Propagation::Stop
        }
    ));
    overlay.add_controller(key);
}

/// Live-display tests for the comment card's dismissal contract. Need a real
/// display and a real paint; run with `cargo test --features gtk-integration-tests`, under
/// Xvfb if headless.
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod fracscroll_tests;

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod cellpress_tests;

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod catchup_tests;

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod resizeflip_tests;

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod entryscroll_tests;

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod popover_tests;

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod escape_tests;

/// The action card wired onto `view`, for tests.
#[cfg(all(test, feature = "gtk-integration-tests"))]
fn action_card_of(view: &CodePreviewView) -> Option<FloatingCard> {
    use gtk::subclass::prelude::*;
    view.imp().overlay_popover.borrow().clone()
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod jjj_tests {
    use super::*;

    const MD: &str = "Some prose to select and annotate in the preview.\n";

    fn view_of(pane: gtk::Widget) -> CodePreviewView {
        pane.downcast::<gtk::Overlay>()
            .expect("preview pane is a GtkOverlay")
            .child()
            .and_then(|c| c.downcast::<gtk::ScrolledWindow>().ok())
            .expect("overlay wraps the scroller")
            .child()
            .and_then(|c| c.downcast::<CodePreviewView>().ok())
            .expect("scroller holds the CodePreviewView")
    }

    /// Pump until `done()`, or panic naming `what`. `crate::testpump::until` under
    /// `Clock::Frame`.
    ///
    /// **No turn budget.** This took one and multiplied it by 4 to match "a fixed 4 ms
    /// sleep per turn", which is the substitution GTK4Rs/AP-261 rejects: the macOS seat
    /// MEASURED 200 turns at 74 ms with one live toplevel and 610 ms with three more
    /// alive, so the per-turn cost moves ~8x with load. Use this wherever a timeout is a
    /// bug, and [`drain`] where the test is asserting that nothing happens.
    fn settle(what: &str, done: impl FnMut() -> bool) {
        crate::testpump::until(crate::testpump::Clock::Frame, what, done);
    }

    /// Pump for a fixed span and report whether `done()` came true within it.
    ///
    /// For the case [`settle`] cannot serve: a test asserting a dismissal does **not**
    /// happen. Non-convergence is the expected result there, so the wait must be bounded
    /// and the bound must be a real duration chosen against the mechanism's own timing —
    /// never a turn count reinterpreted as milliseconds.
    fn drain(span: std::time::Duration, done: impl FnMut() -> bool) -> bool {
        crate::testpump::until_or_for(crate::testpump::Clock::Frame, span, done)
    }

    /// The card's dismissal runs through `schedule`'s debounce; a wait that means to
    /// outlast it is expressed against that, not against a turn count.
    const PAST_DISMISS_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(400);

    fn find_descendant<T: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>) -> Option<T> {
        let mut child = root.as_ref().first_child();
        while let Some(c) = child {
            if let Ok(t) = c.clone().downcast::<T>() {
                return Some(t);
            }
            if let Some(found) = find_descendant::<T>(&c) {
                return Some(found);
            }
            child = c.next_sibling();
        }
        None
    }

    /// Raise the card over a preview selection and return `(pane, view, entry)`.
    fn open_card(win: &gtk::Window) -> (gtk::Widget, CodePreviewView, sourceview::View) {
        let pane = crate::preview::render(
            None,
            MD,
            None,
            1.0,
            false,
            &crate::fold::FoldState::default(),
        );
        let view = view_of(pane.clone());
        win.set_default_size(700, 400);
        win.set_child(Some(&pane));
        win.present();
        settle("the preview to render (precondition)", || {
            view.buffer().end_iter().offset() > 0
        });

        // A selection is what `win.annotate` acts on.
        let buf = view.buffer();
        let (a, b) = (buf.iter_at_offset(5), buf.iter_at_offset(10));
        buf.select_range(&a, &b);
        // Let `schedule`'s ~40 ms debounce settle BEFORE raising the card. The selection
        // arms that timer, and it dismisses any open card when it fires — so raising the
        // card in the same instant would have it torn down ~40 ms later by the setup's own
        // timer, and the test would "reproduce" a bug that is purely its own haste. A real
        // user drag-selects and then clicks Annotate, always far more than 40 ms apart.
        let ctx = glib::MainContext::default();
        for _ in 0..25 {
            ctx.iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        assert!(
            view.trigger_annotate(crate::preview::AnnotateKind::Comment),
            "the annotate trigger is wired"
        );

        let entry = pump_find_entry(&pane).expect("the card's entry appears");
        (pane, view, entry)
    }

    fn pump_find_entry(pane: &gtk::Widget) -> Option<sourceview::View> {
        let ctx = glib::MainContext::default();
        for _ in 0..200 {
            if let Some(e) = find_descendant::<sourceview::View>(pane) {
                if WidgetExt::is_visible(&e) {
                    return Some(e);
                }
            }
            ctx.iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        None
    }

    /// Changing the SELECTION inside the card's own entry must not dismiss
    /// the card or discard the typed comment.
    ///
    /// This is the mechanism both reported keystrokes share, and the reason the register's
    /// accelerator hypothesis could not be the whole story. `GtkText` writes its selection
    /// to the display-level PRIMARY clipboard on *any* selection change — pointer or
    /// keyboard, gated only on the widget being realized (gtktext.c:3477, reached from
    /// `gtk_text_set_selection_bounds`; Shift+Home arrives via `move_cursor` at :3935-3938
    /// with `extend_selection`, Ctrl+A via `gtk_text_select_all` at :1401-1404). Our own
    /// GTK4Rs/AP-28 cell-selection listener watches that clipboard's `::changed` and routes it to
    /// `schedule()`, which dismisses the card. The card's entry was tripping our own
    /// listener.
    ///
    /// `select_region` is the faithful trigger: it is the *same* `set_selection_bounds`
    /// path both keystrokes reach, so this reproduces the bug without depending on key
    /// delivery. (The real keystrokes were also driven under Xvfb to confirm the dispatch.)
    #[gtktest::test]
    fn selecting_inside_the_card_entry_does_not_dismiss_it() {
        let win = gtk::Window::new();
        let (_pane, _view, entry) = open_card(&win);

        crate::widgets::comment_entry::set_comment_text(&entry, "a comment I do not want to lose");
        // Exactly what Ctrl+A and Shift+Home both do to the field.
        let fbuf = entry.buffer();
        fbuf.select_range(&fbuf.start_iter(), &fbuf.end_iter());
        // The dismissal runs through `schedule`'s ~40 ms debounce, so give it every
        // chance: this asserts a NON-event, and a bound too short would manufacture the
        // pass. `PAST_DISMISS_DEBOUNCE` is an order of magnitude past that debounce.
        let dismissed = drain(PAST_DISMISS_DEBOUNCE, || !WidgetExt::is_visible(&entry));

        assert!(
            !dismissed,
            "selecting inside the card's own entry must not dismiss the card — the \
             display-level PRIMARY clipboard ::changed listener is ours, and it was \
             eating our own entry's selections"
        );
        assert_eq!(
            crate::widgets::comment_entry::comment_text(&entry),
            "a comment I do not want to lose",
            "and the typed comment must survive"
        );
        win.destroy();
    }

    /// The dismissal the card DOES owe: a selection change in the preview itself (the user
    /// went back to the document) still dismisses. The fix must not buy card stability
    /// by breaking the legitimate dismissal — nor by breaking the GTK4Rs/AP-28 table-cell
    /// tracking the PRIMARY listener exists for. A card holding a draft is the exception
    /// (the next test).
    #[gtktest::test]
    fn a_preview_selection_change_still_dismisses_an_unchanged_card() {
        let win = gtk::Window::new();
        let (_pane, view, entry) = open_card(&win);

        // The user re-selects in the DOCUMENT, not the card, having typed nothing.
        let buf = view.buffer();
        let (a, b) = (buf.iter_at_offset(15), buf.iter_at_offset(25));
        buf.select_range(&a, &b);

        settle(
            "a selection change in the preview to dismiss the card",
            || !WidgetExt::is_visible(&entry),
        );
        win.destroy();
    }

    /// **A card holding a draft stays up through a new selection (TDD 17.70).** Only the
    /// reader's Escape, ×, or a commit closes a comment they have typed. Mutation: without
    /// the `draft` term in the `arm` debounce, the card closes and the draft is lost.
    #[gtktest::test]
    fn a_preview_selection_change_leaves_a_draft_open() {
        let win = gtk::Window::new();
        let (_pane, view, entry) = open_card(&win);
        crate::widgets::comment_entry::set_comment_text(&entry, "draft");

        let buf = view.buffer();
        let (a, b) = (buf.iter_at_offset(15), buf.iter_at_offset(25));
        buf.select_range(&a, &b);

        let dismissed = drain(PAST_DISMISS_DEBOUNCE, || !WidgetExt::is_visible(&entry));
        assert!(
            !dismissed,
            "a draft must survive a new selection in the document"
        );
        assert_eq!(crate::widgets::comment_entry::comment_text(&entry), "draft");
        win.destroy();
    }

    /// **Focus leaving a card closes it only while it holds no draft (TDD 17.70).**
    /// Mutation: without the `draft` term in the focus-leave controller, the draft card
    /// closes too.
    #[gtktest::test]
    fn focus_leaving_the_card_closes_it_unless_it_holds_a_draft() {
        for typed in [false, true] {
            let win = gtk::Window::new();
            let (_pane, view, entry) = open_card(&win);
            if typed {
                crate::widgets::comment_entry::set_comment_text(&entry, "draft");
            }
            // Focus to the document, outside the card.
            view.grab_focus();
            let dismissed = drain(PAST_DISMISS_DEBOUNCE, || !WidgetExt::is_visible(&entry));
            assert_eq!(
                dismissed, !typed,
                "typed={typed}: an unchanged card closes on focus loss, a draft stays"
            );
            win.destroy();
        }
    }

    /// The action card (`.annotation-overlay`) wired onto `view`, if any.
    fn action_popover(view: &CodePreviewView) -> Option<FloatingCard> {
        use gtk::subclass::prelude::*;
        view.imp().overlay_popover.borrow().clone()
    }

    /// GTK4Rs/AP-142: scroll the preview, THEN select on-viewport text
    /// — the Annotate action popover must appear over the selection.
    ///
    /// This is a WIRING / FUNCTIONAL guard, and honest about its limit. The reported bug
    /// is a timing race: the selection→anchor read ran inside a 40 ms WALL-CLOCK timeout
    /// that can fire before the post-scroll validation/paint frame, so
    /// `buffer_to_window_coords` returns a stale (off-viewport) widget-y and the
    /// on-viewport guard SUPPRESSES the popover (researcher-confirmed vs gtk-4.6.9:
    /// only a PAINT validates geometry — `iter_location`/`buffer_to_window_coords`/
    /// `get_visible_rect` all read a lagging yoffset + estimated heights; see the module
    /// fix comment). The fix defaults a fresh selection to SHOW and reads the anchor in the
    /// frame clock's `after-paint` phase (`queue_draw` + one-shot `connect_after_paint`),
    /// the one point where the read is validated — never a wall-clock timeout or a bare
    /// `add_tick_callback` (which samples at UPDATE, before paint).
    ///
    /// The STALE-READ regression itself cannot be caught deterministically headless: to
    /// pick a genuinely on-viewport selection this test must settle the scroll, and once
    /// the region is validated an early read also sees the correct y — the exact
    /// GTK4Rs/AP-78 masking (a prior bare-`add_tick_callback` fix passed this test yet shipped
    /// broken until the LIVE run). So this asserts only that the fix DELIVERS the popover
    /// end-to-end (it guards the after-paint wiring from a future break that stops it ever
    /// showing). The stale-timing gate is the operator's LIVE display (GTK4Rs/AP-56).
    #[gtktest::test]
    fn scroll_then_select_shows_the_annotate_popover() {
        // Tall enough to scroll well past a page.
        let mut md = String::new();
        for i in 0..400 {
            md.push_str(&format!(
                "Paragraph {i} carries some selectable prose here.\n\n"
            ));
        }
        let win = gtk::Window::new();
        let pane = crate::preview::render(
            None,
            &md,
            None,
            1.0,
            false,
            &crate::fold::FoldState::default(),
        );
        let view = view_of(pane.clone());
        // The action popover only shows when the view has an annotation sink (normally
        // wired by the split view). A no-op sink is enough for this geometry test.
        view.set_annotation_sink(std::rc::Rc::new(|_| {}));
        win.set_default_size(600, 400);
        win.set_child(Some(&pane));
        win.present();

        let ctx = glib::MainContext::default();
        settle("the preview to render (precondition)", || {
            view.buffer().end_iter().offset() > 0
        });
        for _ in 0..40 {
            ctx.iteration(false);
            std::thread::sleep(Duration::from_millis(4));
        }

        // Scroll like a mouse-wheel reader: a DISCRETE jump partway down, settle, then
        // select a passage that is genuinely ON-viewport at that position (GTK4Rs/AP-15:
        // visible_rect().y() + line_at_y, never a position hit-test). A discrete jump
        // never validates the skipped region above, so the selection's `find_line_top`
        // stays estimated until a paint validates the band — the staleness the fix's
        // after-paint read sidesteps.
        let buf = view.buffer();
        let scroller = pane
            .downcast_ref::<gtk::Overlay>()
            .unwrap()
            .child()
            .and_downcast::<gtk::ScrolledWindow>()
            .unwrap();
        let vadj = scroller.vadjustment();
        crate::saferizer::scrollpos::jump(&vadj, vadj.upper() * 0.5);
        for _ in 0..30 {
            ctx.iteration(false);
            std::thread::sleep(Duration::from_millis(4));
        }

        let vy = view.visible_rect().y() + WidgetExt::height(&view) / 3;
        let (iter, _) = view.line_at_y(vy);
        let off = iter.offset();
        let sel_a = buf.iter_at_offset(off);
        let sel_b = buf.iter_at_offset((off + 6).min(buf.end_iter().offset()));
        buf.select_range(&sel_a, &sel_b);

        let pop = action_popover(&view).expect("the action popover is wired + parented");
        settle(
            "the Annotate action popover to appear over the on-viewport selection \
             (GTK4Rs/AP-142: the anchor read must ride the frame clock, not the \
             wall-clock debounce)",
            || pop.is_mapped(),
        );

        win.destroy();
    }
}

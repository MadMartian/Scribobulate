//! Geometry & scrolling helpers for [`CodePreviewView`]: cache-free line/cell
//! buffer-Y reads (GTK4Rs/AP-22/GTK4Rs/AP-89), the shared persistent-mark helper, and the
//! validation-safe scroll-to-offset / scroll-to-cell entry points. Split out of
//! the former monolithic `codeview.rs` (F-AP-002).

use super::CodePreviewView;
use gtk::glib;
use gtk::prelude::*;

/// The name of the one persistent mark every preview navigation scrolls to. GTK parks a
/// scroll it cannot yet honour ON the mark, so anything that moves the mark owns the
/// parked request too (see `preview::restore_refilled_preview_to_line`).
pub(crate) const OUTLINE_TARGET_MARK: &str = "scrib-outline-target";

/// The most of the view's height `scroll_to_mark` takes for its `within_margin`, which must
/// be less than half of it.
const MAX_WITHIN_MARGIN: f64 = 0.49;

/// Move a persistent, left-gravity `GtkTextMark` named `name` to `iter`, creating
/// it (left-gravity) on first use. Reusing ONE persistent mark — never a
/// create-then-delete each call — is a documented correctness rule: a
/// create+delete each scroll races GtkTextView's first-paragraph pinning and
/// leaves the view snapped to the top (GTK4Rs/AP-22/GTK4Rs/AP-14). Shared by every
/// validation-safe scroll restore (`preview::scroll`'s one-shot and progressive
/// restores, and this view's own `scroll_to_buffer_offset`) so the idiom stays
/// byte-for-byte identical across all of them (QA M-5).
pub(crate) fn move_or_create_mark(
    buffer: &gtk::TextBuffer,
    name: &str,
    iter: &gtk::TextIter,
) -> gtk::TextMark {
    match buffer.mark(name) {
        Some(m) => {
            buffer.move_mark(&m, iter);
            m
        }
        None => buffer.create_mark(Some(name), iter, true),
    }
}

/// Buffer-y of the TOP of the line containing char `offset`, read via `line_yrange`
/// (a pure cached-btree-height read) — NEVER `iter_location`. Painted extents in
/// `snapshot_layer` must be cache-free: `iter_location` builds+caches a line DISPLAY
/// and inserts it into the view's line-display GSequence (kept sorted by line number);
/// immediately after a `set_buffer` swap that cache still holds displays whose
/// `GtkTextLine`s were freed with the old buffer, so the insert's comparator calls
/// `_gtk_text_line_get_number` on a freed line → SIGSEGV / `gtk_text_btree_line_number
/// couldn't find line` (GTK4Rs/AP-89). `line_yrange` touches no display cache, so
/// it is immune, and on a validated on-screen line returns the same top-y as
/// `iter_location`.
pub(crate) fn line_top_y(
    view: &impl IsA<gtk::TextView>,
    buffer: &gtk::TextBuffer,
    offset: i32,
) -> i32 {
    view.line_yrange(&buffer.iter_at_offset(offset)).0
}

/// Buffer-y of the BOTTOM (top + height) of the line containing char `offset`,
/// cache-free — see [`line_top_y`] (GTK4Rs/AP-89).
pub(crate) fn line_bottom_y(
    view: &impl IsA<gtk::TextView>,
    buffer: &gtk::TextBuffer,
    offset: i32,
) -> i32 {
    let (y, h) = view.line_yrange(&buffer.iter_at_offset(offset));
    y + h
}

/// Vertical `(top, bottom)` buffer-Y extent of a `span`'s self-drawn decoration (a
/// code-block card, a blockquote accent bar), clamped to the viewport edges so no
/// off-screen (unvalidated) iter is ever measured mid-paint (GTK4Rs/AP-22): a boundary whose
/// line is on-screen is read via cache-free `line_top_y`/`line_bottom_y`; a boundary
/// past the viewport edge clamps to that edge instead.
///
/// The extent is EXACTLY the span's own line range —
/// `[line_top_y(start), line_bottom_y(last_content)]` — with **no extra padding**. A
/// code block's inner vertical padding is already inside those lines' `line_yrange`
/// (the `code-block-top`/`code-block-bottom` `pixels_above/below_lines` tags), so
/// adding a further pad here double-counted it AND, on the bottom, reached past the
/// block's last line and bled the card onto the immediately-following line whenever no
/// blank block-separator absorbed it — a loose continuation paragraph abutting a code
/// block inside a list item (GTK4Rs/AP-127). Shared by the code-block
/// and blockquote loops in `snapshot_layer` (identical clamp) and exercised directly by
/// the regression test, so the paint path and the test read the SAME formula.
#[allow(clippy::too_many_arguments)]
pub(crate) fn span_card_y_extent(
    view: &impl IsA<gtk::TextView>,
    buffer: &gtk::TextBuffer,
    span: crate::span::BufferSpan,
    vis_start: i32,
    vis_end: i32,
    vtop: f32,
    vbot: f32,
) -> (f32, f32) {
    let top = if span.start >= vis_start {
        line_top_y(view, buffer, span.start) as f32
    } else {
        vtop
    };
    let bottom = if span.last_content() <= vis_end {
        line_bottom_y(view, buffer, span.last_content()) as f32
    } else {
        vbot
    };
    (top, bottom)
}

/// `(buffer-Y, height)` — in the f32 buffer space `snapshot_layer` paints in — of a
/// table CELL's own row: `table-top + cell-within-table`. Both halves are scroll- AND
/// placeholder-immune (bug C / GTK4Rs/AP-91): `gtk_text_view_allocate_children`
/// parks every anchored child off-screen (x=-w, y=-h, correct SIZE but WRONG POSITION,
/// gtktextview.c:4442) until its line validates, so
///  • table-top = `line_yrange` of the TABLE's OWN child-anchor iter — a cache-free
///    btree read that touches no allocation (NOT the cell→view translate, which reads
///    the poisoned origin → wrong-but-nonzero Y = the stale-chip bug; NOT
///    `get_iter_location`, which VALIDATES the line mid-snapshot → blank view, GTK4Rs/AP-22);
///  • cell offset = cell→TABLE translate, a LOCAL subtree transform that never touches
///    the view-relative (poisoned) origin.
///
/// Falls back to the table's own row `(table_top, table_height)` while the cell
/// transform is unavailable (still-settling / off-screen placeholder) or lands outside
/// the table's extent. Shared single source for the marker-chip refine
/// (`snapshot_layer`) and find's cell scroll-to-hit ([`refine_scroll_to_cell`]) —
/// `preview::cells` was flagged for reuse here.
pub(crate) fn cell_row_y_h(
    view: &impl IsA<gtk::TextView>,
    buffer: &gtk::TextBuffer,
    tanchor: &gtk::TextChildAnchor,
    label: &gtk::Label,
) -> (f32, f32) {
    let (ty, th) = view.line_yrange(&buffer.iter_at_child_anchor(tanchor));
    let mut y = ty as f32;
    let mut h = th as f32;
    if let Some(table) = label.ancestor(crate::widgets::table::ScribTableWidget::static_type()) {
        if let Some((_cx, cy)) = label.translate_coordinates(&table, 0.0, 0.0) {
            let ch = label.height();
            // Sanity band: the cell offset must land within the table's own extent
            // (guards a still-settling transform; a positive height alone is NOT
            // enough — the off-screen placeholder has a size too).
            if ch > 0 && cy >= 0.0 && cy as i32 <= table.height() {
                y = ty as f32 + cy as f32;
                h = ch as f32;
            }
        }
    }
    (y, h)
}

/// Buffer-space `[top, bottom)` of the table ROW a cell sits on: the cell's border box,
/// padding and border included. `None` while the cell has no placed box inside its table
/// (the same still-settling state [`cell_row_y_h`] falls back on).
///
/// Not [`cell_row_y_h`]'s `(y, h)`, which is the cell's CONTENT box: a widget's
/// coordinates start inside its padding and border, so a themed table's rows leave a
/// band between one row's text and the next — 10 px of every 29 under the default
/// theme (4 px padding and a 1 px border, top and bottom; MEASURED, GTK 4.6.9). A
/// position in that band is on a row the reader can see, and the content boxes say it
/// is on none. The table lays its cells' boxes edge to edge, so these bands do not
/// leave one.
fn cell_row_band(
    view: &impl IsA<gtk::TextView>,
    buffer: &gtk::TextBuffer,
    tanchor: &gtk::TextChildAnchor,
    label: &gtk::Label,
) -> Option<(f32, f32)> {
    let table = label.ancestor(crate::widgets::table::ScribTableWidget::static_type())?;
    let bounds = label.compute_bounds(&table)?;
    // The same sanity band as `cell_row_y_h`: a box outside the table's extent is a
    // still-settling transform, not a row.
    if bounds.height() <= 0.0 || bounds.y() < 0.0 || bounds.y() > table.height() as f32 {
        return None;
    }
    let (table_top, _) = view.line_yrange(&buffer.iter_at_child_anchor(tanchor));
    let top = table_top as f32 + bounds.y();
    Some((top, top + bounds.height()))
}

/// Buffer-space `(y, height)` of ONE comment marker's chip row: the marker's anchor
/// line, refined to the exact table row when the marker belongs to a table cell.
///
/// **The single source of truth for where a chip sits vertically**, shared by the
/// painter (`snapshot_layer(AboveText)`, which draws the chip) and by the annotation
/// card (which anchors itself to that chip). They MUST agree: the card points at the
/// chip, so a second implementation is free to drift and the drift is visible as a
/// card floating away from the chip it belongs to. Same shared-extent-helper reflex as
/// [`span_card_y_extent`] — one formula, two callers, one test.
///
/// Cache-free by construction: the base row is [`gtk::prelude::TextViewExt::line_yrange`]
/// (a btree height read that touches no line-display cache — GTK4Rs/AP-22/GTK4Rs/AP-89), never
/// `iter_location`. The cell refinement delegates to the placeholder-immune
/// [`cell_row_y_h`] (GTK4Rs/AP-91); while a table's cells have not allocated it falls back
/// to the table's own top, so the chip stays visible and snaps to the exact row on a
/// later frame.
pub(crate) fn marker_row_y_h(
    view: &impl IsA<gtk::TextView>,
    buffer: &gtk::TextBuffer,
    m: &super::MarkerData,
) -> (f32, f32) {
    // Base Y: the buffer line of the marker's anchor (the table's U+FFFC for a cell
    // claim; the body line for a prose claim).
    let (my, mh) = view.line_yrange(&buffer.iter_at_offset(m.anchor));
    let Some(tanchor) = &m.cell_table_anchor else {
        return (my as f32, mh as f32);
    };
    match m.cell_widget.as_ref().and_then(|w| w.upgrade()) {
        Some(label) => cell_row_y_h(view, buffer, tanchor, &label),
        // Weak cell ref dead (pre-allocation): the table's own top row directly.
        None => {
            let (ty, th) = view.line_yrange(&buffer.iter_at_child_anchor(tanchor));
            (ty as f32, th as f32)
        }
    }
}

/// The chip rectangle for a marker row, in the view's reserved RIGHT-MARGIN column —
/// `(x, y, width, height)` with `y` still in **buffer** space (the caller converts to
/// widget space with `buffer_to_window_coords` when it needs a hit-box or a popover
/// anchor).
///
/// Pure arithmetic over plain numbers, so it is unit-testable without a display — the
/// other half of the [`marker_row_y_h`] sharing. The chip is a fixed-ish glyph centred
/// vertically on its row: a tall row (a table cell, a wrapped paragraph) gets the chip
/// in the middle rather than a chip stretched down the whole row.
pub(crate) fn chip_rect(
    view_width: f32,
    right_margin: f32,
    row_y: f32,
    row_h: f32,
) -> (f32, f32, f32, f32) {
    let w = (right_margin - 4.0).clamp(6.0, 14.0);
    let x = view_width - right_margin + 2.0;
    let h = row_h.clamp(8.0, 18.0);
    let y = row_y + (row_h - h) / 2.0;
    (x, y, w, h)
}

/// Step-2 refine of [`CodePreviewView::scroll_to_cell_offset`]: nudge `view`'s
/// vadjustment so table `label`'s own row sits at the viewport top (matching the
/// `yalign 0.0` a body hit gets). Resolves the row through the shared, placeholder-
/// immune [`cell_row_y_h`]; while the cell transform is still unavailable that yields
/// the table top, so this lands on the same place step 1 already scrolled to (a safe
/// no-op) and a later navigation step re-refines once the cells allocate.
fn refine_scroll_to_cell(
    view: &CodePreviewView,
    tanchor: &gtk::TextChildAnchor,
    label: &gtk::Label,
) {
    let (Some(vadj), Some(value)) = (view.vadjustment(), cell_scroll_value(view, tanchor, label))
    else {
        return;
    };
    let max = (vadj.upper() - vadj.page_size()).max(vadj.lower());
    crate::saferizer::scrollpos::jump(&vadj, value.clamp(vadj.lower(), max));
}

/// The scroll position that puts table `label`'s own row at the top of the viewport, not
/// clamped to the range; the table's own top while the cell is not placed yet. `None` once
/// a re-render has deleted the table's anchor, which GTK then cannot look up.
pub(crate) fn cell_scroll_value(
    view: &impl IsA<gtk::TextView>,
    tanchor: &gtk::TextChildAnchor,
    label: &gtk::Label,
) -> Option<f64> {
    if tanchor.is_deleted() {
        return None;
    }
    let buffer = view.as_ref().buffer();
    let (cell_y, _h) = cell_row_y_h(view, &buffer, tanchor, label);
    Some(f64::from(cell_y))
}

impl CodePreviewView {
    /// Schedule `work` on the next main-loop idle, guarded against the
    /// deferred-idle-outlives-the-view SIGSEGV class (GTK4Rs/AP-128 / GTK4Rs/AP-63).
    /// This is the ONE place the discipline every deferred view-scroll needs is
    /// spelled out, so a new call site cannot silently omit a facet of it:
    ///
    /// 1. **Coalesce** — cancel any idle already pending in `scroll_idle` (only the
    ///    latest target survives; no stacked scrolls re-triggering validation churn,
    ///    GTK4Rs/AP-22).
    /// 2. **Weak capture** — the view is captured weakly, never a strong clone. A
    ///    strong capture would pin the view alive as an unrooted *zombie* after
    ///    `window.destroy()` unrealizes-but-does-not-finalize the subtree
    ///    (gtkwindow.c:6717-6744), and the still-pending idle would fire against it.
    /// 3. **Clear the slot FIRST** — on fire, `scroll_idle` is set to `None` before
    ///    anything else, because a fired one-shot's `SourceId` must never be
    ///    `.remove()`d (glib 0.21.5 panics on an already-fired id, source.rs:34-46)
    ///    and ids are recycled — so `unrealize`/coalescing must never `.remove()`
    ///    this now-fired source.
    /// 4. **`is_realized()` gate** — `work` runs ONLY if the view is still realized.
    ///    `upgrade()` is liveness-only (a zombie is alive-but-unrealized), so the
    ///    real precondition — a `scroll_to_mark` on an unrealized view drives a
    ///    popover realize whose parent surface is NULL → `GDK_IS_SURFACE` assert
    ///    (gtkpopover.c:944-947 / gdksurface.c:885) — is gated on `is_realized()`,
    ///    the exact rooted/realized test. NOT the stricter `is_mapped()`: a
    ///    realized-but-unmapped fresh tab (fragment-link scroll) is still realized
    ///    and must NOT be skipped.
    ///
    /// 5. **Allocation gate** — `work` runs ONLY once the view has been allocated.
    ///    A freshly mounted preview is realized and mapped a frame before its first
    ///    `size_allocate`, and this idle (DEFAULT_IDLE) can win that race. Every `work`
    ///    here is a `scroll_to_mark(…, use_align = true, xalign 0, yalign 0)`, which
    ///    against a zero-sized viewport targets the mark's own position — the left and
    ///    top margins, (20, 16) — and animates BOTH adjustments there. Nothing clamps
    ///    it back once the allocation lands, so the preview is drawn scrolled right by
    ///    its left padding under a horizontal scrollbar. MEASURED 2026-09-25 on Linux
    ///    in the real app: every shifted rebuild's hadjustment animated to 20.0 at
    ///    `page_size` 0; every clean one had been allocated first. So an unallocated
    ///    fire parks `work` in `scroll_await_alloc` and the first `size_allocate`
    ///    re-schedules it. "Allocated" is `visible_rect().height() > 0`, the gate
    ///    GTK4Rs/AP-263 prescribes for the same "no layout yet" question.
    ///
    /// `work` may itself call `schedule_scroll_idle` (same slot) to chain a follow-up
    /// pass (the cell-scroll two-step) — the step-3 slot-clear makes that re-entry
    /// safe. Pairs with the synchronous cancel in `unrealize` (codeview/mod.rs):
    /// that facet + this closure guard are defense-in-depth, either alone preventing
    /// the crash (the sourced verdict).
    pub(crate) fn schedule_scroll_idle(&self, work: impl FnOnce(&CodePreviewView) + 'static) {
        use gtk::subclass::prelude::*;
        self.cancel_scheduled_scroll();
        let id = glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move || {
                view.imp().scroll_idle.replace(None);
                view.run_scroll_work(Box::new(work));
            }
        ));
        self.imp().scroll_idle.replace(Some(id));
    }

    /// Drop a scroll that has not run yet, a newer target having superseded it: the pending
    /// idle, or one still waiting for the first allocation.
    pub(crate) fn cancel_scheduled_scroll(&self) {
        use gtk::subclass::prelude::*;
        if let Some(id) = self.imp().scroll_idle.borrow_mut().take() {
            id.remove();
        }
        self.imp().scroll_await_alloc.borrow_mut().take();
    }

    /// The body of a fired scroll idle: facets 4 and 5 of
    /// [`schedule_scroll_idle`](Self::schedule_scroll_idle). Separate so a test can put
    /// the view in the mapped-but-unallocated state and run it there directly — which
    /// ordinary main-loop pumping cannot reliably arrange, because whether the idle or
    /// the first layout pass dispatches first is the race the defect lives in.
    pub(crate) fn run_scroll_work(&self, work: super::imp::ScrollWork) {
        use gtk::subclass::prelude::*;
        if !self.is_realized() {
            return;
        }
        if self.visible_rect().height() <= 0 {
            self.imp().scroll_await_alloc.replace(Some(work));
            return;
        }
        crate::farscroll::stop_kinetic_glide(self);
        work(self);
    }

    /// Scroll so the buffer position `offset` is at the top of the viewport,
    /// coalescing rapid re-targeting (e.g. fast outline clicks) into a single
    /// scroll of the latest target.
    ///
    /// Uses one persistent left-gravity mark + `scroll_to_mark` (deferred until
    /// line validation) on an idle, NOT `scroll_to_iter` (immediate, pre-validation
    /// — blanks the view). Coalescing avoids stacking N in-flight scrolls, each of
    /// which would re-trigger validation churn (GTK4Rs/AP-22).
    ///
    /// Banned outside this module in `clippy.toml`: a navigation scrolls the preview
    /// through `window::panescroll::preview_to_offset`, which first makes the preview
    /// lead the split sync (ScrAP-361). The view's own scrolls call
    /// [`Self::coalesced_scroll_to_offset`], which this forwards to.
    ///
    /// On a pane still laying out a refill, the scroll goes through
    /// `preview::refillnav`, because GTK would cancel this one part-way.
    pub(crate) fn scroll_to_buffer_offset(&self, offset: i32) {
        if crate::preview::land_while_refill_settles(self, offset, None) {
            return;
        }
        self.coalesced_scroll_to_offset(offset);
    }

    /// The body of [`Self::scroll_to_buffer_offset`], for the view's own scrolls (the
    /// reading-line re-anchor, the cell scroll's fallback) and its tests, which move
    /// the view rather than navigate it.
    pub(super) fn coalesced_scroll_to_offset(&self, offset: i32) {
        let buffer = self.buffer();
        let it = buffer.iter_at_offset(offset);
        // A programmatic scroll takes over from any hand-scrolling: record the
        // target as the cached anchor and stop tracking value-changed, so this
        // scroll's own animation cannot overwrite the anchor mid-burst (GTK4Rs/AP-14).
        self.adopt_programmatic_target(crate::preview::lineanchor::LineAnchor::at(&it));
        let mark = move_or_create_mark(&buffer, OUTLINE_TARGET_MARK, &it);
        // Pair the persisted mark with its owning buffer so the deferred idle can
        // gate resolution on membership (GTK4Rs/AP-89) via the one safe path.
        let bmark = crate::saferizer::buffer_mark::BufferMark::new(mark, &buffer);
        // The deferred-idle discipline (coalesce + weak capture + slot-clear-first +
        // is_realized gate — GTK4Rs/AP-128) lives in `schedule_scroll_idle`.
        self.schedule_scroll_idle(move |view| {
            // Cross-buffer guard (GTK4Rs/AP-89): if a `set_buffer` (zoom / live-edit
            // re_render) swapped this view's buffer between scheduling and now, the old
            // buffer may have finalized and orphaned the mark. `scroll_to_mark` resolves
            // the mark against the view's CURRENT buffer via the same unchecked
            // `get_iter_at_mark` path — a foreign/orphaned mark drives it into a garbage
            // iter → fatal "gtk_text_btree_line_number couldn't find line". The seam withholds
            // the mark (None) unless it still belongs to the live buffer, so we bail then.
            let Some(mark) = bmark.scroll_mark(&view.buffer()) else {
                return;
            };
            // A FAR scroll_to_mark in a long buffer must not race GtkTextView's
            // lazy line-height validator — the total height keeps changing across
            // idle passes, re-queuing a resize each frame, so paint bails
            // ("snapshot without a current allocation" → blank view + unpainted
            // scrollbar) until it converges (GTK4Rs/AP-22). The single force that makes
            // the far scroll land on a stable allocation is `scroll_to_mark`'s own
            // internal `flush_scroll` → `validate_yrange`. A prior `line_yrange(end)`
            // pre-read used to sit here as a supposed validation-primer; the researcher
            // confirmed against GTK 4.6.9 that `gtk_text_view_get_line_yrange` runs NO
            // validation on ANY path (pure cached-height btree read), so that call was
            // vestigial and has been removed (ANTI-PATTERNS deferred-work meta-pattern,
            // myth-bust #1). yalign 0.0 puts the heading at the top of the viewport.
            //
            // The empty space above the page's first row goes with that row: it is part of
            // the band of a heading there. GTK moves the target up by `within_margin`, and
            // still glides, which a write of the position does not (GTK4Rs/AP-430).
            let above = view.space_above_page(&view.buffer().iter_at_mark(mark));
            let height = f64::from(view.visible_rect().height()).max(1.0);
            // GTK rounds the share of the height down to a pixel, and takes less than half.
            let share = above.map_or(0.0, |above| (f64::from(above) + 0.5) / height);
            #[expect(clippy::disallowed_methods)] // deliberate raw call — see clippy.toml
            view.scroll_to_mark(mark, share.min(MAX_WITHIN_MARGIN), true, 0.0, 0.0);
        });
    }

    /// The empty space above `at`'s row, if that is the page's first row. Builds the line's
    /// display, so never for a `size_allocate` or a snapshot (GTK4Rs/AP-22).
    pub(crate) fn space_above_page(&self, at: &gtk::TextIter) -> Option<i32> {
        if at.line() != 0 {
            return None;
        }
        let row = self.iter_location(at).y();
        (row == self.iter_location(&self.buffer().start_iter()).y())
            .then(|| self.top_margin() + row)
    }

    /// Re-anchor the viewport to the user's tracked reading line after a GEOMETRY
    /// change (a width change re-wraps the text) — the restore half of the
    /// Reading-Position Preservation CAM's geometry path (row 7). The buffer is
    /// unchanged across a resize, so the reading line ([`reading_line`](Self::reading_line),
    /// maintained continuously by `wire_scroll_position_tracking`) is still valid and
    /// already captured; this only restores it, top-aligned.
    ///
    /// Routes through the same coalesced, deferred, weak-captured, `is_realized`-gated
    /// [`scroll_to_buffer_offset`](Self::scroll_to_buffer_offset) — NEVER a one-shot
    /// adjustment `set_value`, which the lazy-validation `upper` clamp resets straight
    /// back toward the top (GTK4Rs/AP-13/65). A no-op at/above the top (the clamp already
    /// lands there) and if the line cannot be resolved.
    pub(crate) fn reanchor_to_reading_line(&self) {
        // A progressive restore still travelling to its line (a toggle's refill, a
        // reload's rebuilt view) is the one writer of the adjustment: this resize JOINS
        // it, re-issuing it so it re-reads the re-wrapped heights, instead of starting
        // a second one-shot that lands wherever the transiently clamped viewport reads
        // (TDD 7.15; GTK4Rs/AP-172).
        if let Some(target) = crate::preview::far_restore_in_flight(self) {
            if let Some(sw) = self.parent().and_downcast::<gtk::ScrolledWindow>() {
                crate::preview::rejoin_far_restore(&sw, target);
                return;
            }
        }
        // The character, not only the line: the re-wrap moves a long paragraph's rows,
        // so the line's start is somewhere else entirely for a reader inside it.
        let at = self.recorded_reading_anchor();
        if at.line() <= 0 && at.is_line_start() {
            return;
        }
        self.scroll_to_reading_anchor(at);
    }

    /// Put the character `at` names at the top of the viewport, through the coalesced,
    /// deferred `scroll_to_mark` every restore of this view uses. A reading position, not
    /// a navigation: it leads nothing (Reading-Position Preservation CAM).
    pub(crate) fn scroll_to_reading_anchor(&self, at: crate::preview::lineanchor::LineAnchor) {
        self.coalesced_scroll_to_offset(at.offset_in(&self.buffer()));
    }

    /// Record `line` as where the reader is programmatically going, exactly as
    /// [`scroll_to_buffer_offset`](Self::scroll_to_buffer_offset) does synchronously
    /// before its deferred scroll: the cached reading line becomes the target and the
    /// view's own value-changed bookkeeping stops overwriting it mid-travel.
    pub(crate) fn adopt_programmatic_target(&self, at: crate::preview::lineanchor::LineAnchor) {
        use gtk::subclass::prelude::*;
        self.imp().user_scrolling.set(false);
        self.set_reading_target(at);
        let imp = self.imp();
        let watched = imp.travelling.get();
        imp.travelling.set(Some(watched.unwrap_or(0) + 1));
        if watched.is_none() {
            self.watch_arrival();
        }
    }

    /// Clear `travelling` once the page has come to rest. One watch at a time, begun again
    /// while newer targets came in: a drag of the window's edge sets one on every frame.
    fn watch_arrival(&self) {
        use gtk::subclass::prelude::*;
        let watched = self.imp().travelling.get();
        let view = self.downgrade();
        // Run as well when the view leaves the window before it has settled.
        let settled = crate::preview::OnSettled::new(move || {
            let Some(view) = view.upgrade() else {
                return;
            };
            if view.imp().travelling.get() == watched {
                view.imp().travelling.set(None);
            } else {
                view.watch_arrival();
            }
        });
        crate::farscroll::after_scroll_settles(self.upcast_ref(), move |_| drop(settled));
    }

    /// Whether a jump or a restore has yet to come to rest, or to begin.
    pub(super) fn is_travelling(&self) -> bool {
        use gtk::subclass::prelude::*;
        let imp = self.imp();
        imp.travelling.get().is_some()
            || imp.scroll_idle.borrow().is_some()
            || imp.scroll_await_alloc.borrow().is_some()
    }

    /// Where a reload puts the page back: the target of a jump or a restore still on its
    /// way there, and otherwise what the page shows. A target near the document's end can
    /// stay out of reach, and text appended there makes room to go on to it, which nobody
    /// asked for (TDD 3.2h). Builds a line's display, as [`Self::reading_anchor`] does.
    pub(crate) fn resting_anchor(&self) -> crate::preview::lineanchor::LineAnchor {
        use crate::preview::lineanchor::{is_on_top_row, viewport_anchor};
        let at = self.reading_anchor();
        let laid_out = crate::saferizer::viewport::has_viewport(self.upcast_ref());
        // A character on the top row stays the one it was: see `lineanchor::is_on_top_row`.
        if self.is_travelling() || !laid_out || is_on_top_row(self.upcast_ref(), at) {
            return at;
        }
        viewport_anchor(self)
    }

    /// The place the app last sent this view to, unless a hand scroll came after it.
    pub(crate) fn programmatic_target(&self) -> Option<crate::preview::lineanchor::LineAnchor> {
        use gtk::subclass::prelude::*;
        let imp = self.imp();
        (!imp.user_scrolling.get())
            .then(|| imp.restore_target.get())
            .flatten()
    }

    /// Record `at` as where the reader is, character included.
    pub(crate) fn set_reading_target(&self, at: crate::preview::lineanchor::LineAnchor) {
        use gtk::subclass::prelude::*;
        self.imp().restore_target.set(Some(at));
        self.imp().restore_target_char_unread.set(false);
    }

    /// The cells of the table on buffer `line` whose row holds the scroll position, in
    /// the order the table lays them out; empty when `line` is not a table, or the
    /// position is still on the table's first row. The inverse of
    /// [`scroll_to_cell_offset`](Self::scroll_to_cell_offset), which puts a cell's row at
    /// exactly that value, so a position read here and scrolled back to lands on the
    /// same row rather than one above it.
    ///
    /// A table is ONE buffer line, so the line at the top says only "this table"; the
    /// reader who scrolled down into a long table is somewhere inside it, and only the
    /// row says where (TDD 23.16).
    ///
    /// The row is the one whose whole band ([`cell_row_band`]) holds the value, not the
    /// one whose text does: the wheel, and above all a touchpad's pixel-by-pixel scroll,
    /// leaves the value anywhere, and a third of a themed table's height is padding and
    /// border between rows' text. MEASURED (GTK 4.6.9, the system theme, an 80-row
    /// table): through the text boxes 819 of 2349 positions named the wrong row — no
    /// row at all between two rows' text, which sent Back to the table's header.
    pub(crate) fn cells_on_top_row(&self, line: i32) -> Vec<gtk::Label> {
        let buffer = self.buffer();
        let Some(tanchor) = buffer.iter_at_line(line).and_then(|it| it.child_anchor()) else {
            return Vec::new();
        };
        let Some(value) = self.vadjustment().map(|a| a.value() as f32) else {
            return Vec::new();
        };
        let anchor_off = buffer.iter_at_child_anchor(&tanchor).offset();
        let (table_top, _) = self.line_yrange(&buffer.iter_at_child_anchor(&tanchor));
        let rows: Vec<((f32, f32), gtk::Label)> = crate::preview::cell_search_targets(self)
            .into_iter()
            .filter(|(off, _)| *off == anchor_off)
            .map(|(_, label)| {
                let band = cell_row_band(self, &buffer, &tanchor, &label).unwrap_or_else(|| {
                    let (y, h) = cell_row_y_h(self, &buffer, &tanchor, &label);
                    (y, y + h)
                });
                (band, label)
            })
            .collect();
        // Half a pixel of slack: a row put there is put at a whole-pixel value.
        let probe = value + 0.5;
        let top_row = rows
            .iter()
            .map(|((top, bottom), _)| (*top, *bottom))
            .find(|(top, bottom)| *top <= probe && probe < *bottom)
            .map(|(top, _)| top);
        match top_row {
            // The header row's band starts at the table's own top.
            Some(row_top) if row_top > table_top as f32 => rows
                .into_iter()
                .filter(|((top, _), _)| *top == row_top)
                .map(|(_, label)| label)
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Scroll a table-**cell** match to its own row, not merely the table's top.
    /// A whole table is a single `GtkTextChildAnchor` (one
    /// buffer line); its cell text lives in anchored `GtkLabel`s OUTSIDE the buffer,
    /// so a plain [`scroll_to_buffer_offset`](Self::scroll_to_buffer_offset) on the
    /// anchor only ever reaches the table top — every cell match in one table maps to
    /// the SAME offset, so the coalesced scroll is a no-op and the viewport looks
    /// "stuck" (the DDD symptom) across in-cell matches.
    ///
    /// Two-step, reusing the marker cell→table geometry (bug C / GTK4Rs/AP-91):
    /// 1. `scroll_to_mark` the table's own child anchor — brings the table into view
    ///    AND forces GtkTextView to validate + allocate the table and its cell labels
    ///    (an anchored child is parked off-screen with the WRONG position until its
    ///    line validates, gtktextview.c:4442), so the step-2 geometry is available.
    /// 2. On the NEXT idle (allocation settled), [`refine_scroll_to_cell`] nudges the
    ///    vadjustment to the cell's own buffer-Y (table-top + cell-within-table),
    ///    landing that row at the viewport top — the same top-align a body hit gets
    ///    from `yalign 0.0`.
    ///
    /// Shares the `scrib-outline-target` mark and `scroll_idle` slot with
    /// `scroll_to_buffer_offset`, so a later navigation step cancels this one's
    /// pending idle (only the last Next/Prev survives — no stacked nudges).
    pub(crate) fn scroll_to_cell_offset(&self, anchor_off: i32, label: &gtk::Label) {
        let buffer = self.buffer();
        let it = buffer.iter_at_offset(anchor_off);
        let Some(tanchor) = it.child_anchor() else {
            // The offset is not actually a child anchor — fall back to a plain scroll.
            self.coalesced_scroll_to_offset(anchor_off);
            return;
        };
        if crate::preview::land_while_refill_settles(self, anchor_off, Some((&tanchor, label))) {
            return;
        }
        // Step 1: mirror scroll_to_buffer_offset's coalesced, validation-safe
        // scroll_to_mark (GTK4Rs/AP-22/GTK4Rs/AP-14/GTK4Rs/AP-89), then refine to the exact cell row.
        self.adopt_programmatic_target(crate::preview::lineanchor::LineAnchor::at(&it));
        let mark = move_or_create_mark(&buffer, OUTLINE_TARGET_MARK, &it);
        // Pair with the owning buffer for the membership-gated resolve (GTK4Rs/AP-89).
        let bmark = crate::saferizer::buffer_mark::BufferMark::new(mark, &buffer);
        // Both the outer idle and the nested inner one below carry the ANTI-PATTERNS
        // GTK4Rs/AP-128 discipline (coalesce + weak + slot-clear-first + is_realized) via
        // `schedule_scroll_idle` — the inner re-uses the same slot, and the outer's
        // step-3 slot-clear makes that chained re-schedule safe.
        let label = label.clone();
        self.schedule_scroll_idle(move |view| {
            // Cross-buffer guard (GTK4Rs/AP-89): a set_buffer between scheduling and now
            // orphans the mark; scroll_to_mark on a foreign mark aborts fatally. The
            // seam withholds the mark unless it still belongs to the live buffer.
            let Some(mark) = bmark.scroll_mark(&view.buffer()) else {
                return;
            };
            #[expect(clippy::disallowed_methods)] // deliberate raw call — see clippy.toml
            view.scroll_to_mark(mark, 0.0, true, 0.0, 0.0);
            // Step 2: refine to the cell's own row once the table (forced to validate
            // by scroll_to_mark) has allocated its cells on the next idle pass — chained
            // through the same guarded sink so `unrealize`/coalescing cancel it too
            // (cancelling the OUTER on unrealize does not cover an inner already
            // scheduled when unrealize hits).
            let label = label.clone();
            view.schedule_scroll_idle(move |view| {
                refine_scroll_to_cell(view, &tanchor, &label);
            });
        });
    }
}

/// Regression coverage for GTK4Rs/AP-128 — a deferred scroll idle outliving the view it
/// scrolls (a measured, deterministic SIGSEGV). Both tests need a real `#[gtktest::test]`
/// main loop (GTK4Rs/AP-71), so they live behind `gtk-integration-tests`.
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use gtk::ScrolledWindow;

    // The pump-until-or-panic helper that used to live here now lives at
    // `crate::testpump::until` under `Clock::Idle` (M31) — this file's copy and the
    // byte-identical one in `preview/scroll.rs` are the two it replaces.

    /// A realized+mapped `CodePreviewView` over an `n`-line buffer, with its scroller,
    /// window, and the shared main context. Pumps until the view is mapped and the
    /// vadjustment has a real upper (a display that never maps fails loudly on the
    /// watchdog rather than spinning).
    fn mapped_view(
        n: usize,
    ) -> (
        CodePreviewView,
        ScrolledWindow,
        gtk::Window,
        gtk::glib::MainContext,
    ) {
        let view = CodePreviewView::new();
        let body: String = (0..n).map(|i| format!("line {i}\n")).collect();
        view.buffer().set_text(&body);
        let sw = ScrolledWindow::new();
        sw.set_child(Some(&view));
        let window = gtk::Window::new();
        window.set_default_size(400, 300);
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
        (view, sw, window, ctx)
    }

    /// The crash guard (GTK4Rs/AP-128). A scroll is requested, then the view is DESTROYED
    /// before the idle fires — the exact rapid schedule-then-close shape. Pre-fix, the
    /// strong-capturing idle pins the view alive as an unrooted zombie and fires
    /// `scroll_to_mark` against it → the popover-realize SIGSEGV. Post-fix, `unrealize`
    /// cancels the pending source synchronously at `destroy()` AND the closure
    /// weak-captures + `is_realized()`-gates — so the pump completes cleanly. Reaching
    /// the end without aborting IS the pass. Mutation note: this aborts only when the
    /// whole GTK4Rs/AP-128 fix is reverted (either facet alone still prevents the crash —
    /// that is the intended defense-in-depth, per the sourced verdict).
    #[gtktest::test]
    fn a_pending_scroll_idle_does_not_crash_after_the_view_is_destroyed() {
        let (view, sw, window, ctx) = mapped_view(600);
        let far = view
            .buffer()
            .iter_at_line(500)
            .map(|it| it.offset())
            .expect("line 500 exists in a 600-line buffer");
        assert_ne!(far, 0, "sanity: line 500 is not offset 0");

        // Schedule the deferred scroll, then tear the view down in the SAME turn with no
        // pump — leaving the idle pending against a now-unrealized view.
        view.coalesced_scroll_to_offset(far);
        window.destroy();

        // Drop every strong ref this test holds. Pre-fix the idle's strong clone would
        // still pin the view alive; post-fix nothing does, so the view finalizes here.
        drop(view);
        drop(sw);
        drop(window);

        // Fire whatever is still pending. Must not abort.
        while ctx.pending() {
            ctx.iteration(false);
        }
    }

    /// GTK4Rs/AP-22 / no-regression: the `is_realized()` crash guard must NOT block a scroll on
    /// a live, realized, mapped view — the normal outline/find/fragment path. The
    /// viewport must actually move off the top toward the far target. (This is also why
    /// the gate is `is_realized()`, not the stricter `is_mapped()`: skipping a realized
    /// view's scroll would break the fresh-tab fragment scroll of `scroll_preview_to_fragment`.)
    #[gtktest::test]
    fn a_scroll_on_a_mapped_view_still_reaches_the_far_target() {
        let (view, sw, window, _ctx) = mapped_view(2_000);
        let target_line = 1_500;
        let far = view
            .buffer()
            .iter_at_line(target_line)
            .map(|it| it.offset())
            .expect("line 1500 exists in a 2000-line buffer");

        view.coalesced_scroll_to_offset(far);

        let vadj = sw.vadjustment();
        {
            let view = view.clone();
            let vadj = vadj.clone();
            crate::testpump::until(
                crate::testpump::Clock::Idle,
                "viewport never reached the far target",
                move || {
                    let (top, _) = view.line_at_y(vadj.value() as i32);
                    top.line() >= target_line - 50
                },
            );
        }
        let (top, _) = view.line_at_y(vadj.value() as i32);
        let top_line = top.line();
        let value = vadj.value();
        // Destroy BEFORE asserting so a failing run never leaks a mapped window.
        window.destroy();
        assert!(
            top_line >= target_line - 50,
            "the mapped-view scroll should reach ~line {target_line}, got {top_line}"
        );
        assert!(value > 0.0, "the viewport moved off the top");
    }

    /// The `schedule_scroll_idle` sink COALESCES: two rapid schedules leave only the
    /// latest pending (the earlier source is cancelled), so exactly one — the last —
    /// runs. This is the GTK4Rs/AP-22 "no stacked scrolls" guarantee, isolated from the
    /// scroll work. Mutation-guards the cancel-pending facet: drop the sink's
    /// `take().remove()` and BOTH closures run (`[1, 2]`), failing this. (The
    /// runs-when-realized and crash-after-destroy facets are covered by the two
    /// tests above.)
    #[gtktest::test]
    fn schedule_scroll_idle_coalesces_to_the_latest() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let (view, _sw, window, ctx) = mapped_view(50);
        let ran: Rc<RefCell<Vec<u32>>> = Rc::new(RefCell::new(Vec::new()));

        view.schedule_scroll_idle({
            let r = ran.clone();
            move |_| r.borrow_mut().push(1)
        });
        view.schedule_scroll_idle({
            let r = ran.clone();
            move |_| r.borrow_mut().push(2)
        });

        {
            let ran = ran.clone();
            crate::testpump::until(
                crate::testpump::Clock::Idle,
                "the coalesced idle never ran",
                move || !ran.borrow().is_empty(),
            );
        }
        // Give any (wrongly) surviving earlier source a chance to also fire.
        while ctx.pending() {
            ctx.iteration(false);
        }

        window.destroy();
        assert_eq!(
            &*ran.borrow(),
            &[2],
            "only the latest-scheduled work runs — the earlier idle was coalesced away"
        );
    }

    /// A deferred scroll must never run against a view that has no allocation yet.
    /// The view-mode rebuild mounts a FRESH preview into a window already on screen,
    /// so the view is mapped at once and allocated only by a later layout pass; the
    /// scroll idle can fire in between. Its `scroll_to_mark(…, use_align, xalign 0,
    /// yalign 0)` then aligns against a zero-sized viewport and animates both
    /// adjustments to the margins, and nothing clamps them back — the preview is drawn
    /// shifted by its left padding under a horizontal scrollbar. MEASURED in the real
    /// app on Linux, 43 of 69 rebuilds before the gate and 0 of 69 after.
    ///
    /// This asserts the contract on STATE rather than on the pixel outcome: the work
    /// records the allocation it ran under. A headless run cannot reliably reproduce
    /// the shifted outcome itself — the real mount's first allocation is a transient
    /// 0x0 that a test can neither pump into nor fake with a manual `size_allocate`
    /// (both tried) — so a "hadjustment stays 0" assertion passes with the gate
    /// deleted. This one fails then: the work runs at once, at height 0. The pixel
    /// check is `tests/MANUAL-TEST.md` §7.5a.
    #[gtktest::test]
    fn a_deferred_scroll_waits_for_the_first_allocation() {
        use crate::testpump::{until, Clock};
        use gtk::subclass::prelude::*;
        let window = gtk::Window::new();
        window.set_default_size(600, 400);
        window.set_child(Some(&gtk::Label::new(Some("placeholder"))));
        window.present();
        {
            let window = window.clone();
            until(Clock::Idle, "placeholder window never mapped", move || {
                window.is_mapped()
            });
        }

        let view = CodePreviewView::new();
        view.buffer()
            .set_text("# Swap check\n\nOne sentence of body text.\n");
        let sw = ScrolledWindow::new();
        sw.set_child(Some(&view));
        window.set_child(Some(&sw));
        let mapped_unallocated = view.is_mapped() && view.visible_rect().height() <= 0;

        // What a fired scroll idle does when it wins the race against the first layout.
        let ran_at: std::rc::Rc<std::cell::Cell<Option<i32>>> = std::rc::Rc::default();
        {
            let ran_at = ran_at.clone();
            view.run_scroll_work(Box::new(move |view| {
                ran_at.set(Some(view.visible_rect().height()));
            }));
        }
        let ran_immediately = ran_at.get();
        let parked = view.imp().scroll_await_alloc.borrow().is_some();
        {
            let ran_at = ran_at.clone();
            until(Clock::Frame, "the parked scroll never ran", move || {
                ran_at.get().is_some()
            });
        }
        let ran_height = ran_at.get();
        window.destroy();
        assert!(
            mapped_unallocated,
            "precondition: the fresh view must be mapped before its first allocation"
        );
        assert_eq!(
            ran_immediately, None,
            "the scroll ran before the view had an allocation"
        );
        assert!(
            parked,
            "an unallocated fire must park the scroll until size_allocate"
        );
        assert!(
            ran_height.is_some_and(|h| h > 0),
            "the released scroll must run against a real allocation, ran at {ran_height:?}"
        );
    }

    /// **A programmatic scroll issued while the scroller is still gliding lands.** After a
    /// wheel burst `GtkScrolledWindow` runs its own kinetic deceleration, a frame-clock
    /// tick that `set_value`s the adjustment for most of a second. A plain `set_value`
    /// ends a running `animate_to_value` (GTK4Rs/AP-260, GTK4Rs/AP-361), so the glide killed the
    /// `scroll_to_mark` animation of a link or outline jump in its first frame: the
    /// first link click after a wheel scroll did nothing, and a second one, after the
    /// glide ended, worked.
    ///
    /// The glide is started the way the scroller's own capture-phase scroll controller
    /// starts it, by emitting its `decelerate` signal (`#[gtktest::test]` cannot
    /// synthesise a wheel event). The in-body control asserts the glide really moved the
    /// adjustment before the jump, so the test cannot pass on a run that never glided.
    /// TDD 2.17.
    #[gtktest::test]
    fn a_scroll_issued_during_a_kinetic_glide_still_lands() {
        use crate::testpump::{drain_for, Clock};
        use std::time::Duration;
        // The subject is an animated glide: opt back in to the motion the suite turns off.
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let (view, sw, window, _ctx) = mapped_view(2_000);
        assert!(
            gtk::Settings::default().is_some_and(|s| s.is_gtk_enable_animations()),
            "precondition: the jump must animate, or no glide can interrupt it"
        );
        let vadj = sw.vadjustment();
        {
            // `mapped_view` returns once `upper` is non-zero, which is a few lines' worth;
            // the jump below would clamp to that.
            let vadj = vadj.clone();
            crate::testpump::until(Clock::Frame, "the document's height to settle", move || {
                vadj.upper() > vadj.page_size() * 20.0
            });
        }
        crate::saferizer::scrollpos::jump(&vadj, vadj.upper() / 2.0);
        drain_for(Clock::Frame, Duration::from_millis(300));

        let before_glide = vadj.value();
        crate::farscroll::start_kinetic_glide_for_test(&sw);
        drain_for(Clock::Frame, Duration::from_millis(60));
        let glided = vadj.value() - before_glide;

        let target_line = 200;
        let target = view
            .buffer()
            .iter_at_line(target_line)
            .map(|it| it.offset())
            .expect("line 200 exists");
        view.coalesced_scroll_to_offset(target);
        drain_for(Clock::Frame, Duration::from_millis(2_000));
        let (top, _) = view.line_at_y(view.visible_rect().y());
        let top_line = top.line();
        window.destroy();
        assert!(
            glided > 0.0,
            "precondition: the emitted deceleration must move the adjustment (moved {glided})"
        );
        assert!(
            (top_line - target_line).abs() <= 1,
            "a jump issued mid-glide must land on line {target_line}, the view shows line {top_line}"
        );
    }

    /// **Registering a render's bounded children asks for a resize, not just an
    /// allocation (TDD 7.28).** Every preview render calls all three setters, and in
    /// split mode that is every debounced keystroke. On GTK 4.6 a bare `queue_allocate`
    /// can be swallowed by an ancestor already marked as having a child to allocate, and
    /// that ancestor is then skipped at paint: the whole tab area blanked for up to a
    /// second while typing (MEASURED under Xvfb: blank frames in 3 of 3 typing runs
    /// before, 0 of 3 after). The stranded ancestor could not be planted in a bare test
    /// window (GTK4Rs/AP-104), so this asserts the request: GTK re-measures a widget only
    /// after `queue_resize`. The in-body control pins that premise, so the test cannot
    /// pass merely because something else re-measured the view.
    #[gtktest::test]
    fn registering_bounded_children_asks_for_a_resize_not_just_an_allocation() {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        let (view, _sw, window, _ctx) = mapped_view(20);
        let settle = std::time::Duration::from_millis(300);
        let measures = |v: &CodePreviewView| v.imp().measures.get();

        crate::testpump::drain_for(crate::testpump::Clock::Frame, settle);
        let before = measures(&view);
        #[expect(clippy::disallowed_methods)] // the control needs the banned request itself
        view.queue_allocate();
        crate::testpump::drain_for(crate::testpump::Clock::Frame, settle);
        assert_eq!(
            measures(&view),
            before,
            "control: a bare queue_allocate must not re-measure, or this test proves nothing"
        );

        type Setter = fn(&CodePreviewView);
        let setters: [(&str, Setter); 3] = [
            ("set_width_bounded", |v| v.set_width_bounded(Vec::new())),
            ("set_image_bounded", |v| {
                v.set_image_bounded(Vec::new(), 1.0)
            }),
            ("set_tables", |v| v.set_tables(Vec::new())),
        ];
        for (name, set) in setters {
            let before = measures(&view);
            set(&view);
            let remeasured = crate::testpump::until_or_for(
                crate::testpump::Clock::Frame,
                std::time::Duration::from_secs(2),
                || measures(&view) > before,
            );
            assert!(
                remeasured,
                "{name} must ask for a resize: a bare allocation request can be swallowed \
                 by an ancestor on GTK 4.6 and leave the split view undrawn"
            );
        }
        window.destroy();
    }
}

#[cfg(test)]
mod chip_geometry_tests {
    use super::chip_rect;

    /// A chip is CENTRED on its row, never stretched down it.
    ///
    /// This is the half of the marker geometry that can be tested without a display, and
    /// it is worth pinning precisely because the other half (`marker_row_y_h`) cannot be:
    /// the painter and the annotation card now share both, so an arithmetic change here
    /// moves the drawn chip and the card that points at it together. A test that only
    /// exercised the painter would let the two drift apart again.
    #[test]
    fn a_chip_is_centred_on_a_tall_row() {
        // A 60px-tall row (a table cell) gets an 18px chip centred in it, not a 60px bar.
        let (_x, y, _w, h) = chip_rect(800.0, 24.0, 100.0, 60.0);
        assert_eq!(h, 18.0, "chip height is clamped, not the row's");
        assert_eq!(y, 100.0 + (60.0 - 18.0) / 2.0, "centred within the row");
    }

    /// A short row keeps the chip inside it rather than overflowing above and below.
    #[test]
    fn a_short_row_gets_a_chip_no_taller_than_the_floor() {
        let (_x, y, _w, h) = chip_rect(800.0, 24.0, 100.0, 4.0);
        assert_eq!(h, 8.0, "chip height floors at 8");
        // Floored height exceeds the row, so the centring offset is negative — the chip
        // straddles the row's midline, which is what "centred" must keep meaning.
        assert_eq!(y, 100.0 + (4.0 - 8.0) / 2.0);
    }

    /// An ordinary text line takes the row height verbatim (inside the clamp band), so the
    /// chip lines up with the line it annotates.
    #[test]
    fn an_ordinary_line_uses_its_own_height() {
        let (_x, y, _w, h) = chip_rect(800.0, 24.0, 240.0, 17.0);
        assert_eq!(h, 17.0);
        assert_eq!(y, 240.0, "no vertical offset when the chip fills the row");
    }

    /// The chip sits in the RESERVED right-margin column — the whole reason the preview
    /// turns overlay scrolling off and reserves that column (a floating scrollbar over it
    /// would eat the chip's clicks).
    #[test]
    fn the_chip_sits_in_the_right_margin_column() {
        let (x, _y, w, _h) = chip_rect(800.0, 24.0, 0.0, 17.0);
        assert_eq!(
            x,
            800.0 - 24.0 + 2.0,
            "inset into the margin, not over the text"
        );
        assert!(
            x + w <= 800.0,
            "the chip must not overhang the view's right edge"
        );
    }

    /// A narrow or absurdly wide margin still yields a sane chip: the width is clamped at
    /// both ends, so a theme with a thin margin cannot produce a sub-pixel target and one
    /// with a huge margin cannot produce a slab.
    #[test]
    fn chip_width_is_clamped_at_both_ends() {
        let (_x, _y, narrow, _h) = chip_rect(800.0, 2.0, 0.0, 17.0);
        assert_eq!(narrow, 6.0, "floor");
        let (_x, _y, wide, _h) = chip_rect(800.0, 200.0, 0.0, 17.0);
        assert_eq!(wide, 14.0, "ceiling");
    }
}

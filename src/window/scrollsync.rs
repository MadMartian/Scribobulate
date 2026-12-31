//! Split-pane scroll synchronisation and cross-mode scroll-position preservation.

use super::*;
use crate::preview::scrib_render_data;
use crate::readingpos::{self, DocPosition};
use crate::window::splitplace;
use crate::winstate::EditorTop;
/// The `(editor_sw, preview_sw)` scrollers of the split `SplitView`, when in
/// split mode. Both are distinct persistent widgets on the SplitView (the editor
/// scroller is permanent; the preview scroller is rebuilt per mode switch), so
/// this is inherently swap-agnostic — the `win.split-swap` toggle only changes
/// their allocation order, never which widget is which (unlike the old
/// `GtkPaned` start/end, which the swap flag DID reassign). `None` outside split
/// mode or before a preview exists.
pub(super) fn split_scrollers(
    window: &ApplicationWindow,
) -> Option<(gtk::ScrolledWindow, gtk::ScrolledWindow)> {
    let st = state(window)?;
    if st.view_mode.get() != ViewMode::Split {
        return None;
    }
    let preview = st.split.preview_scroller()?;
    Some((st.split.editor_scroller(), preview))
}
/// Note a scroll-relevant change on one pane's adjustment and schedule a coalesced
/// re-projection. Drops the redundant notifications GtkAdjustment emits during
/// height validation, and ignores the echo from our own `set_value` (the guard).
fn note_adj_change(window: &ApplicationWindow, adj: &gtk::Adjustment, is_editor: bool) {
    let Some(st) = state(window) else { return };
    if st.scroll.guard.get() {
        return; // echo from our own projection's set_value — not a real change
    }
    let leads = is_editor == (st.scroll.driver.get() == ScrollDriver::Editor);
    if leads {
        super::reloadplace::yield_to_reader(&st);
    }
    if st.scroll.held.get().is_some() {
        return; // a toggle, a reload or a new layout is holding the reader's place
    }
    let cur = (adj.value(), adj.upper());
    let last = if is_editor {
        st.scroll.ed_last.get()
    } else {
        st.scroll.pv_last.get()
    };
    // Epsilon de-dup absorbs GtkScrolledWindow's deferred pixel-snap value-changed.
    if (cur.0 - last.0).abs() < 0.5 && (cur.1 - last.1).abs() < 0.5 {
        return;
    }
    if is_editor {
        if (cur.0 - last.0).abs() >= 0.5 {
            super::glide::note_editor_moved(&st);
        }
        st.scroll.ed_last.set(cur);
    } else {
        st.scroll.pv_last.set(cur);
    }
    queue_scroll_sync(window);
}
/// Connect a pane's vadjustment `value-changed` AND `notify::upper` to the coalesced
/// sync. The host window is resolved from the pane widget AT EMISSION TIME
/// (`host_window`), NOT captured — this is what makes the split sync survive a
/// cross-window tab move: the tab's split subtree (Paned + both `GtkScrolledWindow`s)
/// is REUSED, not rebuilt, so these handlers stay connected but must now drive the
/// window they've been re-homed under, not the one they were wired in. Because the
/// handlers live and die with the split scrollers (which ARE rebuilt on every
/// mode change), this dynamic resolution is sufficient on its own — the split sync
/// needs no `scroll_spy_conn`-style re-wire-on-switch tracking. Listening to `upper`
/// (not just `value`) is what lets the projection re-converge as a re-rendered
/// preview's content height settles — without it the two panes' differing `upper`s
/// make the mirrored fractions never cancel (GTK4Rs/AP-16).
fn wire_adj_sync(sw: &gtk::ScrolledWindow, is_editor: bool) {
    let adj = sw.vadjustment();
    adj.connect_value_changed(glib::clone!(
        #[weak]
        sw,
        move |adj| {
            let Some(w) = host_window(&sw) else { return };
            note_adj_change(&w, adj, is_editor);
            if let Some(st) = state(&w) {
                super::panestay::note_scrolled(&st);
            }
        }
    ));
    adj.connect_notify_local(
        Some("upper"),
        glib::clone!(
            #[weak]
            sw,
            move |adj, _| {
                let Some(w) = host_window(&sw) else { return };
                note_adj_change(&w, adj, is_editor);
            }
        ),
    );
}
/// Schedule one coalesced scroll re-projection on the next frame-clock tick. At
/// most one tick is outstanding, so the multi-pass validation storm after a
/// `set_buffer` collapses into one projection per frame (GtkSourceMap's
/// `queue_update` pattern). The tick fires in the frame-clock UPDATE phase
/// (BEFORE this frame's layout/allocate — ANTI-PATTERNS deferred-work meta-pattern
/// correction), so it does NOT read post-layout-settled values; instead the
/// projection is idempotent and re-convergent, re-running each frame until the
/// validation thrash settles.
pub(super) fn queue_scroll_sync(window: &ApplicationWindow) {
    let Some(st) = state(window) else { return };
    if st.scroll.tick.borrow().is_some() {
        return; // already scheduled for the next frame
    }
    let queued_for = st.id;
    let id = window.add_tick_callback(glib::clone!(
        #[weak(rename_to = window)]
        window,
        #[upgrade_or]
        glib::ControlFlow::Break,
        move |_w, _clock| {
            // The tab it was queued for: another can be in front by now, and the mark left
            // on the first would refuse every later sync there.
            if let Some(st) = winstate::tab_by_id(queued_for) {
                st.scroll.tick.replace(None);
            }
            project_scroll(&window);
            glib::ControlFlow::Break
        }
    ));
    st.scroll.tick.replace(Some(id));
}
/// Run a sync still waiting for its frame now. For the tab about to be left: by that frame
/// another is in front, and the next view of this one leads from the editor, which would
/// take a scroll of the preview back (TDD 7.5g).
pub(super) fn flush_scroll_sync(window: &ApplicationWindow) {
    let pending = state(window).and_then(|st| st.scroll.tick.take());
    if let Some(tick) = pending {
        tick.remove();
        project_scroll(window);
    }
}

/// Whether a follower's scroll range is real enough to write a position into.
///
/// Two things must hold: a scrollable span (`upper > page_size`), and an allocated
/// viewport (`page_size > 0`). The second is the one that was missing. A follower
/// that was just mounted and has not been allocated reports a stale low `upper`
/// (MEASURED, macOS: 32) and a `page_size` of 0, so `upper - page_size` is positive
/// and the span test alone passes. A write then lands on lines whose heights GTK has
/// not validated, and `gtk_text_view_value_changed` pins whichever paragraph
/// `line_at_y` resolves there — the LAST one — as the view's first paragraph. The
/// restore that follows is a one-shot `scroll_to_mark` that the pin defends against,
/// so the view stays on the last block until something re-renders it (View ▸ Side by
/// Side from the menu bar on a short document, which is the one route that projects
/// before the first allocation).
fn follower_range_established(upper: f64, page_size: f64) -> bool {
    page_size > 0.0 && upper - page_size > 0.0
}

/// Where the driver pane says the follower belongs: the follower's scroller and view, and
/// the place in it that goes at the top edge. `None` outside split mode or before the
/// preview has rendered. `leader_top` asks about a buffer y at the driver's top edge
/// other than the one it is at.
fn follower_target(
    window: &ApplicationWindow,
    st: &TabState,
    leader_top: Option<i32>,
) -> Option<(gtk::ScrolledWindow, gtk::TextView, splitplace::Place)> {
    let (editor_sw, preview_sw) = split_scrollers(window)?;
    let preview_view = preview_sw
        .child()
        .and_downcast::<crate::codeview::CodePreviewView>()?;
    let rd = scrib_render_data(&preview_view)?;
    let editor: gtk::TextView = st.editor.clone().upcast();
    let preview: gtk::TextView = preview_view.upcast();
    // The conversions read the render's OWN source snapshot (`rd.original_owned`) rather
    // than cloning the live editor text every frame, and it is the snapshot the map was
    // built from, so the two stay mutually consistent even while a debounced re-render
    // lags the editor by a keystroke or two.
    let rd = rd.borrow();
    let top = |view: &gtk::TextView| match leader_top {
        Some(y) => (crate::preview::lineanchor::anchor_at_y(view, y), y),
        None => (
            crate::preview::lineanchor::viewport_anchor(view),
            view.visible_rect().y(),
        ),
    };
    Some(match st.scroll.driver.get() {
        ScrollDriver::Editor => {
            let (at, y) = top(&editor);
            let place = splitplace::in_preview(&rd, &editor, &preview, at, y);
            (preview_sw.clone(), preview, place)
        }
        ScrollDriver::Preview => {
            let (at, y) = top(&preview);
            let place = splitplace::in_editor(&rd, &editor, &preview, at, y);
            (editor_sw.clone(), editor, place)
        }
    })
}

/// The adjustment value that puts `place` at the top edge of the follower `view`, whose
/// adjustment reads `current` and goes up to `max`.
fn follower_value(view: &gtk::TextView, place: splitplace::Place, current: f64, max: f64) -> f64 {
    let iter = view.buffer().iter_at_offset(place.offset);
    let (y, _) = view.line_yrange(&iter);
    let row_y = splitplace::row_y(view, &iter, y) + place.below;
    let line_flush =
        crate::saferizer::viewport::ViewportTopIter::value_for_top_y(view, row_y).clamp(0.0, max);
    if let Some((from, to)) = place.keep {
        let top = crate::saferizer::viewport::ViewportTopIter::value_for_top_y(view, y);
        if current >= top + f64::from(from) && current < top + f64::from(to) && current <= max {
            return current;
        }
    }
    // The page's top margin goes with its first line, which put flush would hide it: a page
    // showing some of that margin stays, and any other goes to the very top (TDD 7.15d).
    match (iter.line(), row_y == y) {
        (0, true) if current <= line_flush => current,
        (0, true) => 0.0,
        _ => line_flush,
    }
}

/// Where the follower would be with buffer y `leader_top` at the driver's top edge,
/// moving nothing: where it is, when it has nothing to scroll. `None` before it has a
/// viewport. Never call it from a snapshot or a `size_allocate` (`splitplace::row_y`).
pub(super) fn follower_value_at(
    window: &ApplicationWindow,
    st: &TabState,
    leader_top: i32,
) -> Option<f64> {
    let (sw, view, place) = follower_target(window, st, Some(leader_top))?;
    let adj = sw.vadjustment();
    if follower_range_established(adj.upper(), adj.page_size()) {
        let max = adj.upper() - adj.page_size();
        Some(follower_value(&view, place, adj.value(), max))
    } else {
        (adj.page_size() > 0.0).then(|| adj.value())
    }
}

/// Project the driver onto the follower at once, not on the next frame.
pub(super) fn sync_now(window: &ApplicationWindow) {
    if let Some(st) = state(window) {
        let _ = super::glide::stop(&st);
    }
    project_scroll(window);
}

/// Re-project the driver pane onto the follower, LINE-ACCURATELY via the render's
/// `waypoint_map` waypoints (Model A spike): map the driver pane's
/// top-of-viewport document position to the follower's corresponding document
/// position, then set the follower's adjustment to the value that puts that
/// position's line at the top edge (non-animated). Replaces the old scale-invariant
/// fraction projection, which drifted when one source line rendered at a different
/// height than the next.
/// Keeps all of the fraction path's anti-oscillation machinery unchanged (the
/// `guard`, the input-chosen `driver`, the coalesced tick, `upper` listening).
/// Idempotent — re-runs harmlessly as the follower's layout settles.
fn project_scroll(window: &ApplicationWindow) {
    let Some(st) = state(window) else { return };
    if st.scroll.held.get().is_some() {
        return;
    }
    let driver = st.scroll.driver.get();
    let Some((dst_sw, dst_view, place)) = follower_target(window, &st, None) else {
        return;
    };

    let dst_adj = dst_sw.vadjustment();
    let max = dst_adj.upper() - dst_adj.page_size();
    // Range not established yet (a freshly re-rendered follower's `upper` is a
    // stale low estimate) — skip rather than snap it to the top; the coalesced
    // tick retries on the next `notify::upper` (the edit->split top-snap trap).
    if !follower_range_established(dst_adj.upper(), dst_adj.page_size()) {
        return;
    }
    let dst_offset = place.offset;
    let iter = dst_view.buffer().iter_at_offset(dst_offset);
    // Y of the target line via `line_yrange`, NOT `iter_location` (GTK4Rs/AP-89); only a
    // place further into a wrapped line than its first row needs the latter, below, and
    // `splitplace::row_y` says why that is safe.
    // This tick fires in the frame-clock UPDATE phase, BEFORE this frame's
    // layout/allocate, and often right after a `re_render` rebuilt the follower's
    // content. `iter_location` builds+caches a line DISPLAY, inserting it into the
    // view's line-display GSequence which is kept sorted by line number — an insertion
    // that runs its comparator over every neighbouring cached entry. `line_yrange` is a
    // pure cached btree-height READ (validates nothing, touches no display cache — GTK
    // 4.6.9), so it neither caches nor compares, and returning the target line's top-y
    // is exactly what this projection needs; the coalesced tick re-runs and re-converges
    // as heights validate.
    //
    // Note what the `set_value` below is, on a GtkTextView's own vadjustment: NOT a
    // scalar store. It emits `value-changed` synchronously inside this call, and
    // `gtk_text_view_value_changed` updates the IM spot via
    // `gtk_text_view_get_cursor_locations`, which inserts into that same display cache.
    // So this function both avoids caching a display itself AND drives one from GTK,
    // one line apart — worth knowing before treating any adjustment write as cheap or
    // side-effect-free (researcher-verified, 4.6.9).
    //
    // The adjustment value is NOT that y: its range includes the follower's
    // `top_margin`, so the value that puts buffer `y` at the top edge is
    // `y + top_margin` (`value_for_top_y`, GTK4Rs/AP-321's application rider). Writing
    // the bare y parked the target line one margin below the edge, with the line
    // before it on top. MEASURED on the preview (16 px margin): 16 of the 88 px a
    // heading-parked reader was left short by. Both directions take the seam; the
    // editor's margin is 0 today, so the preview->editor half is correct either way.
    let (y, height) = dst_view.line_yrange(&iter);
    // Not measured yet, and the coming layout pass will: see
    // `rerender_split_preview_after_edit`.
    if height == 0 && st.scroll.awaits_measuring.get() {
        return;
    }
    let target = follower_value(&dst_view, place, dst_adj.value(), max);

    // A picture the reader scrolls past in the editor is crossed where they can see it.
    if driver == ScrollDriver::Editor && super::glide::carry(&st, &dst_sw, &dst_view, target) {
        return;
    }

    // One-stack-frame guard: set_value emits the follower's value-changed
    // synchronously; the guard makes note_adj_change ignore exactly that echo.
    st.scroll.guard.set(true);
    crate::saferizer::scrollpos::jump(&dst_adj, target);
    st.scroll.guard.set(false);
    log::trace!(
        target: "scribobulate::scroll",
        "project_scroll(map): driver={:?} dst_offset={} y={} target={:.1} max={:.1}",
        driver, dst_offset, y, target, max
    );

    // Record the follower's resulting position so its deferred pixel-snap
    // value-changed de-dups out instead of scheduling a redundant tick.
    let snap = (dst_adj.value(), dst_adj.upper());
    match driver {
        ScrollDriver::Editor => st.scroll.pv_last.set(snap),
        ScrollDriver::Preview => st.scroll.ed_last.set(snap),
    }
}

/// Suspend the split sync until the returned hold is released (`release_split_sync`).
///
/// See `ScrollSync::held` for why a disclosure toggle needs this.
pub(super) fn hold_split_sync(st: &TabState) -> u64 {
    let _ = super::glide::stop(st);
    let generation = next_generation(st);
    st.scroll.held.set(Some(generation));
    generation
}

/// A number no earlier hold, or render the preview had to catch up after, was given.
pub(super) fn next_generation(st: &TabState) -> u64 {
    let generation = st.scroll.hold_gen.get().wrapping_add(1);
    st.scroll.hold_gen.set(generation);
    generation
}

/// End `tab`'s hold `generation`, if it is still the current one, and re-project once
/// from whichever pane now drives — the preview the reader toggled in, unless they have
/// since touched the editor (`mark_driver_on_input` still runs during a hold).
///
/// The hold belongs to the TAB, not to a window: the restore that ends it settles on a
/// wall clock, by which time the reader may have switched tabs or moved this one to
/// another window. Resolving "the window's active tab" then released the wrong tab's
/// hold, or none, and a hold nobody releases stops this tab's sync for good. So the
/// hold is always released here; only the re-projection waits for the tab to be in
/// front of the window that now hosts it (`project_scroll` reads the active tab), and
/// otherwise the activation's own sync places it.
pub(super) fn release_split_sync(tab: crate::winstate::TabId, generation: u64) {
    let Some(st) = crate::winstate::tab_by_id(tab) else {
        return;
    };
    if st.scroll.held.get() != Some(generation) {
        return;
    }
    st.scroll.held.set(None);
    st.scroll.ed_last.set((-1.0, -1.0));
    st.scroll.pv_last.set((-1.0, -1.0));
    queue_sync_of(&st);
}

/// [`queue_scroll_sync`] for `st`, if it is the tab in front.
pub(super) fn queue_sync_of(st: &TabState) {
    let Some(window) = super::tabs::window_of_content_box(&st.content_box) else {
        return;
    };
    if state(&window).is_some_and(|front| front.id == st.id) {
        queue_scroll_sync(&window);
    }
}

/// Char offset of the iter at the top of `view`'s viewport (GTK4Rs/AP-15: `visible_rect`
/// + `line_at_y`, not `iter_at_location`).
fn view_top_offset(view: &impl IsA<gtk::TextView>) -> i32 {
    crate::saferizer::viewport::ViewportTopIter::top_offset(view)
}

/// The tab `pane` is in. Not the window's active tab: a tab being shown takes the keyboard
/// before it is the active one, and the focus arriving would mark the tab being left.
fn tab_of_pane(pane: &gtk::ScrolledWindow) -> Option<Rc<TabState>> {
    crate::winstate::tabs_for_window(&host_window(pane)?)
        .into_iter()
        .find(|tab| pane.is_ancestor(&tab.split))
}

/// The tab whose panes `split` holds, in the window that hosts it now.
pub(super) fn tab_of_split(split: &crate::window::SplitView) -> Option<Rc<TabState>> {
    crate::winstate::tabs_for_window(&host_window(split)?)
        .into_iter()
        .find(|tab| tab.split == *split)
}

/// Mark in `flag` a move `view` is about to make, and clear the mark once the view has come
/// to rest, unless a later move has been marked there meanwhile. `at_rest` is told whether
/// this move is still the marked one.
pub(super) fn mark_until_settled(
    st: &TabState,
    view: &gtk::TextView,
    flag: fn(&TabState) -> &std::cell::Cell<Option<u64>>,
    at_rest: impl FnOnce(&gtk::TextView, bool) + 'static,
) {
    let mark = next_generation(st);
    flag(st).set(Some(mark));
    let tab = st.id;
    // Cleared as well when the view goes away before it has settled.
    let cleared = crate::preview::OnSettled::new(move || {
        if let Some(st) = crate::winstate::tab_by_id(tab) {
            if flag(&st).get() == Some(mark) {
                flag(&st).set(None);
            }
        }
    });
    crate::farscroll::after_scroll_settles(view, move |view| {
        let current =
            crate::winstate::tab_by_id(tab).is_some_and(|st| flag(&st).get() == Some(mark));
        drop(cleared);
        at_rest(view, current);
    });
}

/// Make the tab `pane` is in follow `driver`. Resolved from the pane at input time, not
/// captured, so that it is found in the window it has since been moved to, as
/// `wire_adj_sync` does.
fn set_driver(pane: &gtk::ScrolledWindow, driver: ScrollDriver) {
    if let Some(st) = tab_of_pane(pane) {
        st.scroll.driver.set(driver);
    }
}

/// [`set_driver`] for input in the pane, which focus arriving alone is not. `scrolls` says
/// whether it moves the pane, and only that ends a hold on the reader's place
/// (`reloadplace::yield_to_reader`): GTK moves the pane too, for as long as it measures a
/// new layout, and after a click or a letter its moves were taken for the reader's (TDD
/// 7.15a).
///
/// Input on a pane that a reload or a new layout has not brought back to the reader's
/// place yet moves it from nowhere they know: that must not end the hold which brings it
/// back. A scroll then is made up for when the hold ends; other input is owed nothing. A
/// movement key held back until the place is on screen (`preview::wire_keys_during_restore`)
/// is heard as a scroll when it is pressed again.
fn note_input(pane: &gtk::ScrolledWindow, driver: ScrollDriver, scrolls: bool) {
    set_driver(pane, driver);
    if let Some(st) = tab_of_pane(pane) {
        st.scroll.focusing.set(None);
    }
    let view = pane.child().and_downcast::<gtk::TextView>();
    let early = view.is_some_and(|v| crate::preview::place_still_to_come(&v).is_some());
    let Some(st) = tab_of_pane(pane) else {
        return;
    };
    // In Preview the outline follows the page, so scrolling it is the reader moving. In
    // Split it follows the caret, and a scroll moves no caret (TDD 12.12).
    if scrolls && st.view_mode.get() == ViewMode::Preview {
        st.release_outline_hold();
    }
    if early {
        if scrolls {
            st.scroll.scrolled_early.set(true);
        }
    } else {
        if scrolls {
            st.scroll.input_since_hold.set(true);
        }
        super::glide::note_input(&st, driver, scrolls);
        // Wherever a command was taking a pane, the reader is going elsewhere.
        st.scroll.navigating.set(None);
    }
}

/// Mark `pane` as the active sync driver whenever the user genuinely interacts with
/// it — wheel/touchpad (`EventControllerScroll`), a press anywhere in the pane incl.
/// the scrollbar (`GestureClick`, capture phase), a key (`EventControllerKey`), or keyboard
/// focus (`EventControllerFocus`). This is how the bidirectional loop is broken by input
/// source rather than by guessing which `value-changed` was user-driven (GTK4Rs/AP-16).
fn mark_driver_on_input(pane: &gtk::ScrolledWindow, driver: ScrollDriver) {
    let on_input = glib::clone!(
        #[weak(rename_to = sw)]
        pane,
        move |scrolls: bool| note_input(&sw, driver, scrolls)
    );
    let on_focus = glib::clone!(
        #[weak(rename_to = sw)]
        pane,
        move || set_driver(&sw, driver)
    );

    let scroll_ctrl = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    if driver == ScrollDriver::Editor {
        // Before the scroller, which on macOS lets only the first step of a trackpad's scroll
        // through. Not on the preview: a block in it that takes a scroll has not moved it.
        scroll_ctrl.set_propagation_phase(gtk::PropagationPhase::Capture);
    }
    let f = on_input.clone();
    scroll_ctrl.connect_scroll(move |_, _, _| {
        f(true);
        glib::Propagation::Proceed
    });
    pane.add_controller(scroll_ctrl);

    // Capture-phase click sees the press before children consume it; it never claims the
    // event, so normal handling proceeds. A finger drags the page itself.
    let click = gtk::GestureClick::new();
    click.set_button(0); // any button
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let f = on_input.clone();
    click.connect_pressed(move |click, _, _, _| {
        let device = click.current_event_device();
        f(device.is_some_and(|d| d.source() == gdk::InputSource::Touchscreen));
    });
    pane.add_controller(click);

    // A selection dragged past the edge scrolls the pane.
    let drag = gtk::EventControllerMotion::new();
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    let f = on_input.clone();
    drag.connect_motion(glib::clone!(
        #[weak(rename_to = sw)]
        pane,
        move |motion, _, y| {
            let pressed = motion
                .current_event_state()
                .contains(gdk::ModifierType::BUTTON1_MASK);
            if pressed && !(0.0..f64::from(sw.height())).contains(&y) {
                f(true);
            }
        }
    ));
    pane.add_controller(drag);

    // The scrollbar's `GtkRange` says so for a drag, a click in the trough and the wheel over
    // it, and never for a write by the app (GTK4Rs/AP-424).
    match pane.vscrollbar().first_child().and_downcast::<gtk::Range>() {
        Some(range) => {
            let f = on_input.clone();
            range.connect_change_value(move |_, _, _| {
                f(true);
                glib::Propagation::Proceed
            });
        }
        None => log::warn!(
            "split sync: the scrollbar holds no GtkRange; a drag will not end a hold on the \
             reader's place"
        ),
    }

    // Every key that scrolls a text pane does it through this signal (GTK4Rs/AP-411).
    if let Some(view) = pane.child().and_downcast::<gtk::TextView>() {
        let f = on_input.clone();
        view.connect_move_cursor(move |_, _, _, _| f(true));
    }

    // A key pressed in the pane, as well as the focus arriving: a re-render hands the
    // lead to the editor while the focus stays in the preview, and Page Down there was
    // then pulled straight back (TDD 3.2b).
    let key = gtk::EventControllerKey::new();
    key.set_propagation_phase(gtk::PropagationPhase::Capture);
    let f = on_input;
    let modifier = on_focus.clone();
    key.connect_key_pressed(move |key, _, _, _| {
        // Ctrl alone is held down through a burst of zooms, each of which the panes' own
        // movement is still settling from.
        let alone = key
            .current_event()
            .and_then(|event| event.downcast::<gdk::KeyEvent>().ok())
            .is_some_and(|event| event.is_modifier());
        if alone {
            modifier();
        } else {
            f(false);
        }
        glib::Propagation::Proceed
    });
    pane.add_controller(key);

    let focus = gtk::EventControllerFocus::new();
    focus.connect_enter(move |_| on_focus());
    pane.add_controller(focus);
}
/// Wire the coalesced editor↔preview scroll sync for a freshly entered split, and
/// align the preview to the editor's current position. Replaces the old
/// synchronous, `value-changed`-only mirroring (GTK4Rs/AP-16).
pub(super) fn setup_split_scroll_sync(window: &ApplicationWindow) {
    if split_scrollers(window).is_none() {
        return;
    }
    if let Some(st) = state(window) {
        st.scroll.driver.set(ScrollDriver::Editor);
        st.scroll.guard.set(false);
        st.scroll.ed_last.set((-1.0, -1.0));
        st.scroll.pv_last.set((-1.0, -1.0));
        st.scroll.tick.replace(None);
        // A fresh preview: any toggle hold belonged to the pane it replaced.
        st.scroll.held.set(None);
    }
    // Neither scroller is wired here: the editor's lives as long as the tab and is wired
    // once (`wire_persistent_editor_scroll_sync`), the preview's when it is mounted
    // (`wire_mounted_preview_scroll`). Again here would double every handler.
    // Align the preview to the editor's current position now.
    queue_scroll_sync(window);
}

/// Wire the scroll-sync handlers and input-driver controllers on a preview just mounted in
/// `split`. Every mount is a fresh widget, so they die with it and never accumulate. In
/// Preview mode too, where there is nothing to sync: a new layout keeps that pane's place
/// as well (`window::panestay`), and has to know where it was scrolled to, and by whom.
pub(super) fn wire_mounted_preview_scroll(split: &crate::window::SplitView) {
    if let Some(preview_sw) = split.preview_scroller() {
        wire_adj_sync(&preview_sw, false);
        mark_driver_on_input(&preview_sw, ScrollDriver::Preview);
    }
}

/// Wire the split scroll-sync handlers and input-driver controllers on the tab's
/// PERSISTENT editor scroller — called exactly once, at tab construction
/// (`build_window` / `create_tab_in_window`). The editor scroller is mounted for
/// the tab's whole life and never rebuilt, so unlike the preview
/// side (rewired per split entry in `setup_split_scroll_sync`) it must be wired a
/// single time or handlers would accumulate. All handlers resolve the host window
/// dynamically (`host_window`), so they keep driving the correct window across a
/// cross-window tab move (GTK4Rs/AP-52) — and they simply no-op while not in split mode
/// (`project_scroll`/`split_scrollers` return early), so wiring them up-front is
/// harmless in preview/edit.
pub(super) fn wire_persistent_editor_scroll_sync(split: &crate::window::SplitView) {
    let editor_sw = split.editor_scroller();
    wire_adj_sync(&editor_sw, true);
    mark_driver_on_input(&editor_sw, ScrollDriver::Editor);
    stand_restore_down_on_scroll(&editor_sw);
    super::typingview::wire(split);
}

/// A scroll of the editor by the reader's hand ends a restore still pending there: the
/// wheel or a touchpad, and the scrollbar, whose `GtkRange` emits `change-value` for a drag,
/// a click in the trough and the wheel over it, and never for a write by the app. The keys
/// that scroll the editor move its caret, which the restore watches for itself.
fn stand_restore_down_on_scroll(editor_sw: &gtk::ScrolledWindow) {
    use crate::preview::HandScroll;
    let stand_down = glib::clone!(
        #[weak]
        editor_sw,
        move |wheel: Option<(&gtk::EventControllerScroll, f64)>| {
            if let Some(view) = editor_sw.child().and_downcast::<gtk::TextView>() {
                let by = match wheel {
                    Some((wheel, dy)) => HandScroll::Wheel(super::wheelcoalesce::distance_asked(
                        editor_sw.vadjustment().page_size(),
                        wheel,
                        dy,
                    )),
                    None => HandScroll::Scrollbar,
                };
                crate::preview::reader_scrolled_editor(&view, by);
            }
        }
    );
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    // Before the scroller's own handling: the scroll it makes is what this is about.
    wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
    let f = stand_down.clone();
    wheel.connect_scroll(move |wheel, _, dy| {
        f(Some((wheel, dy)));
        glib::Propagation::Proceed
    });
    editor_sw.add_controller(wheel);
    let bar = editor_sw.vscrollbar().first_child();
    match bar.and_downcast::<gtk::Range>() {
        Some(range) => {
            range.connect_change_value(move |_, _, _| {
                stand_down(None);
                glib::Propagation::Proceed
            });
        }
        None => log::warn!(
            "editor: the scrollbar holds no GtkRange; a drag will not end a pending scroll restore"
        ),
    }
}
/// Re-render the split-mode preview from `md`, forcing the editor as the
/// scroll-sync driver so the preview's post-render validation noise can never
/// drag the editor (GTK4Rs/AP-16), then queue one coalesced re-projection so the
/// preview lands at the editor's current position. Unlike
/// `rerender_preview_in_place` (zoom.rs), this does NOT capture/restore a
/// preview scroll fraction: these split-only callers rely on the coalesced
/// sync — not a captured fraction — to reposition the preview, because the
/// editor (not the preview) is always the driver here. Shared by the
/// live-preview debounce and an external-reload's split-mode re-render
/// (DRY consolidation).
pub(super) fn rerender_split_preview_driven_by_editor(window: &ApplicationWindow, md: &str) {
    let Some(st) = state(window) else { return };
    let Some((_, preview_sw)) = split_scrollers(window) else {
        return;
    };
    st.split_rendered_generation
        .set(Some(st.text_generation.get()));
    let zoom = st.chrome().zoom_level.get();
    let allow_unsafe = st.allow_unsafe_images.get();
    st.scroll.driver.set(ScrollDriver::Editor);
    st.scroll.pv_last.set((-1.0, -1.0));
    // A full re-render supersedes any toggle still settling, and it needs the sync it
    // relies on to re-converge; the toggle's late release then finds no hold to end.
    st.scroll.held.set(None);
    re_render(
        Some(st.id),
        &preview_sw,
        md,
        st.doc_dir().as_deref(),
        zoom,
        allow_unsafe,
        &st.folds.borrow(),
    );
    // The FIRST live re-render after a fresh preview mount is the one whose
    // `set_buffer`-into-an-already-visible-empty-pane can leave the overlay terminally
    // blank. Force one healing follow-up frame for exactly that render.
    if st.split.take_preview_first_render() {
        if let Some(overlay) = preview_sw
            .parent()
            .and_then(|p| p.downcast::<gtk::Overlay>().ok())
        {
            arm_first_content_repaint(&overlay);
        }
    }
    super::reloadplace::note_following(&st);
    queue_scroll_sync(window);
    sync_once_measured(st.id, &preview_sw);
}

/// The live preview's re-render after an edit: [`rerender_split_preview_driven_by_editor`],
/// with the preview painted at the edited place from its first frame.
///
/// A refill leaves every line unmeasured, and GTK measures them from the top, some 2000 px
/// a pass. Projecting onto a line not measured yet writes the end of what has been, so each
/// frame until the measuring reached the edited place painted some other part of the
/// document (MEASURED on GTK 4.6.9 and 4.22.5: 1 to 9 frames after every edit). So GTK
/// measures the edited place first ([`crate::farscroll::place_before_paint`]), and until it
/// has, [`project_scroll`] leaves an unmeasured line alone.
pub(super) fn rerender_split_preview_after_edit(window: &ApplicationWindow, md: &str) {
    rerender_split_preview_driven_by_editor(window, md);
    let Some(st) = state(window) else { return };
    let Some((_, view, splitplace::Place { offset, below, .. })) =
        follower_target(window, &st, None)
    else {
        return;
    };
    if let Some(preview) = view.downcast_ref::<crate::codeview::CodePreviewView>() {
        let at = view.buffer().iter_at_offset(offset);
        let at = crate::preview::lineanchor::LineAnchor::at(&at);
        crate::preview::note_followed_place(preview, at, below);
    }
    let tab = st.id;
    // A reader who has taken the preview since leads the sync.
    let target = {
        let window = window.downgrade();
        move || {
            let window = window.upgrade()?;
            let st = state(&window)?;
            (st.id == tab && st.scroll.driver.get() == ScrollDriver::Editor)
                .then(|| follower_target(&window, &st, None))?
                .map(|(_, _, place)| (window, place.offset))
        }
    };
    let offset = target.clone();
    let shown = view.downgrade();
    let placed = crate::farscroll::place_before_paint(
        &view,
        move |_| offset().map(|(_, offset)| offset),
        move || {
            if let Some(st) = crate::winstate::tab_by_id(tab) {
                st.scroll.awaits_measuring.set(false);
            }
            if let Some((window, _)) = target() {
                project_scroll(&window);
                if let Some(view) = shown.upgrade() {
                    crate::preview::note_followed_place_shown(&view);
                }
            }
        },
    );
    st.scroll.awaits_measuring.set(placed);
}

/// Project the editor onto a just refilled preview once more, when GTK has measured all of
/// its lines.
///
/// The first projection after a refill can run before GTK has measured one new line: the
/// tick is a frame-clock callback, and a frame already due (the editor is still animating
/// to its caret) runs before GTK's validation idle. The range is then still the old page's,
/// every new line reads as lying below all of it, and the write is clamped to the END.
/// `pv_last` records that place. When the edit left the page as tall as it was (one
/// letter), GTK reports exactly the same value and range after measuring, so
/// [`note_adj_change`] drops the report as an echo and the preview stays at the end.
/// MEASURED (GTK 4.6.9 and 4.22.5): a target line at y 16304 clamped to 15724, then a report
/// of `(15724, 16336)` against a `pv_last` of `(15724, 16336)`.
///
/// So the last projection does not depend on a report. It stands down if the reader has
/// since taken the preview: that would move the editor.
fn sync_once_measured(tab: crate::winstate::TabId, preview_sw: &gtk::ScrolledWindow) {
    let Some(view) = preview_sw.child().and_downcast::<gtk::TextView>() else {
        return;
    };
    crate::farscroll::after_line_heights_validated(&view, move |view| {
        let Some(window) = host_window(view) else {
            return;
        };
        let leads = |st: &TabState| st.id == tab && st.scroll.driver.get() == ScrollDriver::Editor;
        if state(&window).is_some_and(|st| leads(&st)) {
            queue_scroll_sync(&window);
        }
    });
}

/// Blank-overlay heal: after the first content-bearing re-render since a fresh preview mount,
/// force ONE follow-up frame so the preview overlay can never stay terminally blank.
///
/// A brand-new (empty) doc mounts the preview empty and SHOWS it, then fills it via
/// `set_buffer` while already visible — so its first REAL content-validation is a
/// decoupled `first_validate_idle` pass on an on-screen pane that can carry
/// `alloc_needed` into a terminal paint (a `GtkOverlay` snapshotted without an
/// allocation → whole-pane blank; the GTK4Rs/AP-22/GTK4Rs/AP-23/GTK4Rs/AP-29 family).
/// Researcher-verified (GTK 4.6.9): deferring the render to idle and pre-warming while
/// hidden are both no-ops (the decoupling is intrinsic to `set_buffer`'s own
/// re-invalidation); the working shape is to GUARANTEE a follow-up frame. By the time
/// this `after-paint` fires, the view's first-content validation has settled and the
/// overlay's `alloc_needed` is cleared, so one `queue_draw` repaints it with a real
/// render node — converting a stuck blank into a self-healed one.
///
/// Frame-clock-anchored (not wall-clock — GTK4Rs/AP-122), one-shot (disconnects itself on the
/// first fire), weak overlay (never keeps it alive — GTK4Rs/AP-128/GTK4Rs/AP-128). Gated to the first
/// render since mount, so steady-state edits pay nothing.
fn arm_first_content_repaint(overlay: &gtk::Overlay) {
    let Some(clock) = overlay.frame_clock() else {
        return; // unmapped: no on-screen pane that could blank
    };
    overlay.queue_draw(); // guarantee a paint so `after-paint` fires
    let overlay_weak = overlay.downgrade();
    let slot: std::rc::Rc<std::cell::RefCell<Option<glib::SignalHandlerId>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_c = slot.clone();
    let id = clock.connect_after_paint(move |clock| {
        // One-shot: unhook self on the first fire — the paint that just ran settled the
        // first-content validation, so a single follow-up frame is enough.
        if let Some(id) = slot_c.borrow_mut().take() {
            clock.disconnect(id);
        }
        if let Some(overlay) = overlay_weak.upgrade() {
            overlay.queue_draw();
        }
    });
    *slot.borrow_mut() = Some(id);
}

/// Where the reader is, as a [`DocPosition`] — captured BEFORE a view-mode swap,
/// from whichever pane the OLD mode was showing.
///
/// The editor is preferred whenever it is visible: in split it is the scroll-sync
/// driver, and in edit it is the only pane there is. Pure preview reads the
/// preview.
///
/// **This deliberately does not return a scroll fraction, which is what it used
/// to.** A fraction is a ratio of view-specific content heights, and the two panes
/// never share one, so every switch re-derived the position from geometry and lost
/// precision doing it. Repeated round trips then accumulated the loss in one
/// direction — measured at four preview↔split trips walking a 40-section fixture's
/// top line 79 → 110 → 152 → 158, terminating clamped at the document's end rather
/// than settling. A document position has no such error to accumulate: it is the
/// same byte offset however many times it is handed across.
pub(crate) fn content_reading_position(window: &ApplicationWindow) -> DocPosition {
    let Some(st) = state(window) else {
        return DocPosition::start();
    };
    // If the pane still sits on the line a previous hand-off wrote, nothing has
    // happened that the stored position does not already describe — hand it back
    // unchanged. Re-deriving it here instead is what made the round trip lossy:
    // a restore does not land its line at exactly the top pixel, so the re-read
    // maps to the preceding waypoint and the pair ratchets one block per trip.
    let stored = st.scroll.applied_reading.get();
    if st.view_mode.get().is_editor_visible() {
        let top = st
            .editor_buf
            .iter_at_offset(view_top_offset(&st.editor))
            .line();
        if let Some((pos, line)) = stored {
            // Still travelling there counts as there: a restore's scroll animates, and
            // the live top reads the line it is leaving until it has played out.
            let in_flight = crate::preview::editor_restore_in_flight(st.editor.upcast_ref());
            if line == top || in_flight == Some(line) {
                st.scroll.editor_shows.set(Some(pos));
                return pos;
            }
        }
        // The editor buffer IS the original source, so no map is involved.
        let pos = readingpos::from_editor_char(&st.editor_text(), view_top_offset(&st.editor));
        st.scroll.editor_shows.set(Some(pos));
        return pos;
    }
    if let Some((pos, line)) = stored {
        if st
            .split
            .preview_scroller()
            .and_then(|sw| crate::preview::preview_top_line(&sw))
            == Some(line)
        {
            return pos;
        }
    }
    let Some(preview_view) = st
        .split
        .preview_scroller()
        .and_then(|sw| sw.child())
        .and_then(|c| c.downcast::<crate::codeview::CodePreviewView>().ok())
    else {
        return DocPosition::start();
    };
    let Some(rd) = scrib_render_data(&preview_view) else {
        return DocPosition::start();
    };
    let rd = rd.borrow();
    readingpos::from_preview_char(&rd.waypoint_map, &rd.shifts, view_top_offset(&preview_view))
}

/// What shape the preview is in when [`apply_content_reading_position`] runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreviewState {
    /// The preview's line heights are as GTK last validated them (a mode switch onto a
    /// preview that was already laid out): the warm one-shot line restore lands. With where
    /// a page at its top stood before the switch: its line alone hides the page's margin.
    Warm(crate::preview::FirstLine),
    /// The preview's buffer was just emptied and refilled in place (a disclosure
    /// toggle's full re-render): heights are unvalidated and a scroll parked inside GTK
    /// before the rebuild is still pending, so only the evicting progressive restore
    /// lands (TDD 2.26h).
    Refilled,
}

/// Put the reader back at `pos` in whichever panes `mode` shows, AFTER the swap has
/// built them. The counterpart of [`content_reading_position`].
///
/// Each pane resolves the same document position into its own coordinates — the
/// editor directly (its buffer is the original source), the preview through the
/// fresh render's waypoint map. Both then restore by buffer LINE through
/// `restore_preview_scroll_to_line`, which is the validation-safe path
/// (GTK4Rs/AP-14/GTK4Rs/AP-13): a freshly built preview has unvalidated line heights, so a
/// raw adjustment write here would land near the top.
///
/// `preview` says what shape the preview is in, because the restore that is right for one
/// is wrong for the other (see [`PreviewState`]).
pub(super) fn apply_content_reading_position(
    window: &ApplicationWindow,
    mode: ViewMode,
    pos: DocPosition,
    preview: PreviewState,
) {
    let Some(st) = state(window) else { return };
    // Remember what is being written and where, so the next capture can tell "the
    // reader has not moved" from "the reader is here now" (see `applied_reading`).
    // Recorded against the pane the NEXT capture will read: the editor whenever it
    // is visible, since that is the pane `content_reading_position` prefers.
    let mut written_line = None;
    if mode.is_editor_visible() {
        let char_off = readingpos::to_editor_char(&st.editor_text(), pos);
        let line = st.editor_buf.iter_at_offset(char_off).line();
        written_line = Some(line);
        if !super::editorstay::already_shows(&st, pos, line) {
            #[expect(
                clippy::disallowed_methods,
                reason = "a reading-position restore: a mode switch re-applies the reader's place and must not lead (Reading-Position Preservation CAM); the navigating route is panescroll::preview_to_line"
            )]
            restore_preview_scroll_to_line(&st.split.editor_scroller(), line);
        }
    }
    if mode.is_preview_visible() {
        if let Some(preview_sw) = st.split.preview_scroller() {
            let line = preview_sw
                .child()
                .and_then(|c| c.downcast::<crate::codeview::CodePreviewView>().ok())
                .and_then(|view| {
                    let rd = scrib_render_data(&view)?;
                    let rd = rd.borrow();
                    // An editor-captured position is a line start; a heading's own
                    // waypoint is past its `#`s (`reading_to_preview_char`).
                    let buf_char = readingpos::reading_to_preview_char(
                        &rd.waypoint_map_inv,
                        &rd.shifts,
                        &rd.original_owned,
                        pos,
                    );
                    Some(view.buffer().iter_at_offset(buf_char).line())
                })
                .unwrap_or(0);
            if written_line.is_none() {
                written_line = Some(line);
            }
            match preview {
                PreviewState::Warm(first_line) if line == 0 => {
                    first_line.restore_new_page(&preview_sw);
                }
                PreviewState::Warm(_) => {
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "a reading-position restore: a mode switch re-applies the reader's place and must not lead (Reading-Position Preservation CAM); the navigating route is panescroll::preview_to_line"
                    )]
                    restore_preview_scroll_to_line(&preview_sw, line);
                }
                PreviewState::Refilled => {
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "a reading-position restore: a full re-render re-applies the reader's place and must not lead (Reading-Position Preservation CAM); the navigating route is panescroll::preview_to_line"
                    )]
                    crate::preview::restore_refilled_preview_to_line(&preview_sw, line, 0);
                }
            }
        }
    }
    st.scroll
        .applied_reading
        .set(written_line.map(|line| (pos, line)));
}

/// Where the reader is in the editor pane: the line at the top of its viewport, and the
/// caret's line and column. Captured before a live reload replaces the editor's text
/// and put back after it ([`restore_editor_place`]).
///
/// Lines rather than offsets for the reason the preview's reload restore gives: a
/// same-document reload keeps line numbers stable (an append below is exact), and a
/// line clamps harmlessly when the text got shorter (Document-Reference CAM row 5's
/// bargain — a drifted line mis-positions, it never acts on the wrong text).
#[derive(Clone, Copy, Debug)]
pub(super) struct EditorPlace {
    top: EditorTop,
    caret_line: i32,
    caret_col: i32,
}

pub(super) fn capture_editor_place(st: &TabState) -> EditorPlace {
    let caret = st.editor_buf.iter_at_mark(&st.editor_buf.get_insert());
    // A reload before the last one has put the editor back: the place is still that one.
    let top = match crate::preview::place_still_to_come(&st.editor) {
        Some((at, into)) => EditorTop {
            line: at.line(),
            into,
        },
        None => editor_top(st),
    };
    EditorPlace {
        top,
        caret_line: caret.line(),
        caret_col: caret.line_offset(),
    }
}

/// Put the editor back where [`capture_editor_place`] found it, after its text was
/// replaced.
///
/// The caret matters as much as the viewport: in Edit and Split the outline's
/// highlight follows the caret (TDD 12.14), so a reload that left the caret where
/// `load_into_editor` puts it — the document's first line — moved the outline to its
/// top entry and kept it there (MEASURED, both modes, filtered or not). The viewport
/// goes through the progressive restore because the replaced text's line heights are
/// unvalidated, exactly as a freshly rendered preview's are.
pub(super) fn restore_editor_place(st: &TabState, place: EditorPlace) {
    let buf = &st.editor_buf;
    let line = place.caret_line.clamp(0, (buf.line_count() - 1).max(0));
    let caret = buf
        .iter_at_line_offset(line, place.caret_col)
        .or_else(|| {
            buf.iter_at_line(line).map(|mut it| {
                if !it.ends_line() {
                    it.forward_to_line_end();
                }
                it
            })
        })
        .unwrap_or_else(|| buf.end_iter());
    buf.place_cursor(&caret);
    restore_editor_top(st, place.top);
}

/// What the top of the editor's viewport shows now.
pub(super) fn editor_top(st: &TabState) -> EditorTop {
    let top = crate::saferizer::viewport::ViewportTopIter::of(&st.editor);
    EditorTop {
        line: top.line(),
        into: (st.editor.visible_rect().y() - st.editor.line_yrange(&top).0).max(0),
    }
}

/// Put the editor's viewport back at `top`, over text whose line heights are not known
/// yet.
pub(super) fn restore_editor_top(st: &TabState, top: EditorTop) {
    #[expect(
        clippy::disallowed_methods,
        reason = "a reading-position restore: the editor's own place re-applied over its rebuilt buffer preserves where the reader was and must not lead (Reading-Position Preservation CAM)"
    )]
    crate::preview::restore_reloaded_editor_to_line(
        &st.split.editor_scroller(),
        top.line,
        top.into,
    );
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    /// Sections in the fixture below, and the lines each one costs in the buffer —
    /// `## Section n`, a blank, one line of prose, a blank.
    ///
    /// **A BLOCK IS `FIXTURE_LINES_PER_SECTION` LINES, and the settle bound is derived
    /// from it** rather than written as a literal. The crossing between two panes
    /// resolves a position to the waypoint at or before it, so "the block containing the
    /// reader" is a fixture property; a bound spelled as a bare number silently widens
    /// the moment someone edits the fixture, which is how a guard stops guarding without
    /// anyone touching it.
    const FIXTURE_SECTIONS: i32 = 40;
    const FIXTURE_LINES_PER_SECTION: i32 = 4;

    /// Build a window on a fixture tall enough that a drift is visible, mapped and
    /// pumped to a real scroll range.
    fn windowed(app_id: &str) -> (ApplicationWindow, std::rc::Rc<crate::winstate::TabState>) {
        let app = gtk::Application::new(Some(app_id), gtk::gio::ApplicationFlags::NON_UNIQUE);
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let mut md = String::new();
        for n in 1..=FIXTURE_SECTIONS {
            md.push_str(&format!(
                "## Section {n}\n\nSome prose for section {n}.\n\n"
            ));
        }
        let window = crate::window::new_window(&app, "IT", &md, None);
        window.set_default_size(800, 600);
        window.present();
        let st = state(&window).expect("tab state");

        // ASSERTED, not slept for. "A real scroll range" is the precondition the whole
        // fixture rests on — the tests park the reader at `upper * 0.5`, which on a view
        // whose content height has not been established yet is a jump to nowhere and
        // silently makes every later reading a measurement of the wrong document. A
        // fixed drain claimed this and checked nothing.
        crate::testpump::until_for(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_millis(8000),
            "the preview to mount and report a scrollable range",
            || {
                st.split
                    .preview_scroller()
                    .map(|sw| sw.vadjustment())
                    .is_some_and(|adj| adj.upper() > adj.page_size() && adj.page_size() > 0.0)
            },
        );
        settle(&st, "the freshly built preview");
        // The top offset holds still at 0 while the preview is still validating, and its
        // scrollable height keeps growing; a park issued then is clamped near the top
        // (MEASURED in the full `window::` suite: a half-way jump landed at 42 px and the
        // round trips measured nothing). Wait for the height itself to stop changing.
        let height = crate::testpump::until_stable(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_millis(8000),
            std::time::Duration::from_millis(300),
            || {
                st.split
                    .preview_scroller()
                    .map(|sw| sw.vadjustment().upper() as i64)
            },
        );
        assert!(height.converged, "the preview's height never settled");
        (window, st)
    }

    fn round_trip(window: &ApplicationWindow, via: &str) {
        for mode in [via, "preview"] {
            crate::window::change_action_state(window, "view-mode", &mode.to_variant());
            // The switch AWAY is where a hand-off reads the pane it is leaving, so the
            // settle belongs after every mode change, not only after the return trip.
            settle(&st_of(window), &format!("the {mode} pane after the switch"));
        }
    }

    fn st_of(window: &ApplicationWindow) -> std::rc::Rc<crate::winstate::TabState> {
        state(window).expect("tab state")
    }

    /// The live viewport top offset of the pane the app would READ right now —
    /// deliberately mirroring [`content_reading_position`]'s own choice of pane, since
    /// that is the read whose timing decides whether a hand-off is honest.
    ///
    /// **This is raw geometry on purpose.** `preview_top_line` prefers
    /// `restore_target`, a `Cell` the restore path writes synchronously, so it
    /// answers the same number from the moment a restore is *scheduled* — before any of
    /// the validation this wait exists to outlast. Polling it observes a constant.
    fn live_top_offset(st: &std::rc::Rc<crate::winstate::TabState>) -> i32 {
        if st.view_mode.get().is_editor_visible() {
            return view_top_offset(&st.editor);
        }
        st.split
            .preview_scroller()
            .and_then(|sw| sw.child())
            .and_then(|c| c.downcast::<crate::codeview::CodePreviewView>().ok())
            .map_or(-1, |v| view_top_offset(&v))
    }

    /// Hold the precondition every reading in this module depends on: the pane the app
    /// reads has stopped moving.
    ///
    /// **A failure here is NOT a drift failure, and says so.** Folding the two together
    /// is what made these guards flaky across harness, platform and run: an
    /// under-settled pane hands back the top of an unvalidated view (line 0), the
    /// accumulation assertion sees 0 against 78 and reports "that is a ratchet, not
    /// jitter" — a confident claim about the application, produced by a starved test.
    /// MEASURED: shortening the pre-switch wait on an otherwise green Linux run
    /// reproduces exactly the sequence `[0, 78, 0, 78]` and exactly that message.
    fn settle(st: &std::rc::Rc<crate::winstate::TabState>, what: &str) {
        let settled = crate::testpump::until_stable(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_millis(8000),
            std::time::Duration::from_millis(150),
            || live_top_offset(st),
        );
        assert!(
            settled.converged,
            "{what}: the viewport was still moving after 8s (last offset \
             {:?}) — the precondition for reading a position was never established, \
             so this run can say nothing about drift either way",
            settled.value
        );
    }

    /// The preview's top line, read once the pane has stopped moving.
    ///
    /// **Not a fixed sleep** — a restore lands through `scroll_to_mark`, which GTK
    /// re-applies across successive line-height validation passes, so the position
    /// keeps changing for an unbounded number of frames after the switch returns; on an
    /// idle machine it settles in well under 250 ms, and under the load of a full suite
    /// run it does not (GTK4Rs/AP-13/65, and the same wall-clock-on-a-shared-runner trap the
    /// register's flaky growth-ratio guards fell into).
    ///
    /// **And not a poll of this value either, which is the correction.** The version
    /// that replaced the fixed sleep polled `preview_top_line` for four equal readings —
    /// but that call prefers `restore_target`, which the restore path writes
    /// SYNCHRONOUSLY, so what it polled was a constant and it reached its bar on the
    /// minimum five turns every time. MEASURED on this fixture: `polls=5 stable=4
    /// converged=true` on every call, on a healthy run AND on a deliberately starved one
    /// that was reading line 0 off an unvalidated view. A wait that reports success
    /// without ever having observed the thing it waits for is not a wait, and the
    /// convergence flag it did compute was discarded on top. The settling now happens in
    /// [`settle`], against live geometry, and its failure is asserted; this function is
    /// left with the single deterministic read it always wanted.
    fn settled_top_line(st: &std::rc::Rc<crate::winstate::TabState>) -> i32 {
        settle(st, "the preview before reading its top line");
        st.split
            .preview_scroller()
            .and_then(|sw| crate::preview::preview_top_line(&sw))
            .expect("the preview never reported a top line at all")
    }

    /// **TDD 7.5: repeated view-mode round trips do not accumulate a drift.**
    ///
    /// The position used to cross the switch as a scroll fraction — a ratio of two
    /// view-specific content heights — so every crossing re-derived it from
    /// geometry and lost precision at both ends. MEASURED on the pre-fix binary
    /// with this exact fixture: the top line went 79 → 110 → 152 → 158 over four
    /// preview↔split trips and terminated CLAMPED at the end of the document.
    ///
    /// **Why this asserts over four trips and not one.** One round trip is passed
    /// by any conversion accurate to its own rounding, which the fraction was — the
    /// defect is only visible in the REPEAT. A single-trip assertion would have
    /// been green against the code this test exists to prevent coming back.
    ///
    /// **Why the reader is parked mid-document.** The pre-fix drift terminates by
    /// clamping at `upper`. A fixture parked near the bottom clamps on trip one and
    /// then reads as perfectly stable — a stationary measurement taken exactly
    /// where the defect is worst.
    #[gtktest::test]
    fn repeated_view_mode_round_trips_do_not_walk_the_reading_position() {
        let _teardown = crate::window::testkit::Teardown::new();
        let (window, st) = windowed("com.extollit.scribobulate.integrationtest.driftsplit");
        let sw = st.split.preview_scroller().expect("preview mounted");
        let adj = sw.vadjustment();
        crate::saferizer::scrollpos::jump(&adj, adj.upper() * 0.5);
        crate::testpump::drain_for(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_millis(300),
        );
        let start = settled_top_line(&st);
        // Captured WITH `start`, not after the trips: read later it reports whichever
        // mode the loop happened to end in, and a `page_size` of 0 from an unmounted
        // pane reads as a broken fixture rather than as a timing artefact of the probe.
        let geometry = fixture_geometry(&st);
        // A park that never took leaves the reader at line 0, where every later read is 0
        // too and the drift checks pass without measuring anything (seen on a starved
        // Windows runner).
        assert!(
            start > FIXTURE_LINES_PER_SECTION,
            "precondition: the reader is parked mid-document before the round trips (top \
             line {start}; {geometry})"
        );

        let mut seen = Vec::new();
        for _ in 0..4 {
            round_trip(&window, "split");
            seen.push(settled_top_line(&st));
        }

        assert_no_accumulation(&geometry, start, &seen, "preview↔split");
    }

    /// The contract TDD 7.5 actually states, asserted as two separate things.
    ///
    /// **Stability is the load-bearing half.** Crossing between the two panes costs
    /// a bounded, ONE-TIME settle: the panes hold different text and the render map
    /// resolves a position to the waypoint at or before it, so the first crossing
    /// lands on the block containing the reader rather than the exact pixel. That is
    /// "approximately the same relative position" and is fine. What is not fine is
    /// the same cost being paid AGAIN on every subsequent trip, because that is
    /// unbounded — the pre-fix hand-off walked a 40-section fixture to the end of the
    /// document and clamped there.
    ///
    /// So: every trip after the first must land in exactly the same place, and the
    /// one-time settle must be bounded. Asserting only a tolerance against `start`
    /// would pass a slow ratchet for as long as it stayed inside the tolerance,
    /// which is the defect wearing a smaller step.
    /// The fixture geometry both assertions below are read against, carried into their
    /// failure messages.
    ///
    /// **Because a failure of these guards is usually read from a CI log by someone who
    /// cannot rerun it.** The macOS red that put these guards on the register reported
    /// `start` and the sequence and nothing else, and deciding whether that was a timing
    /// artefact or a genuinely different document meant getting a second machine to
    /// print the content height by hand. Three numbers in the message would have settled
    /// it from the log: they turned out to be IDENTICAL on the runner, on the macOS box
    /// and here (`total=159 upper=2858 page=507 start=79`), which is what ruled out
    /// font metrics and left timing as the only variable.
    fn fixture_geometry(st: &std::rc::Rc<crate::winstate::TabState>) -> String {
        let Some(sw) = st.split.preview_scroller() else {
            return "no preview scroller".to_string();
        };
        let adj = sw.vadjustment();
        let total = sw
            .child()
            .and_then(|c| c.downcast::<crate::codeview::CodePreviewView>().ok())
            .map_or(-1, |v| v.buffer().line_count());
        format!(
            "total_lines={total} upper={} page_size={}",
            adj.upper(),
            adj.page_size()
        )
    }

    fn assert_no_accumulation(geometry: &str, start: i32, seen: &[i32], what: &str) {
        let lo = *seen.iter().min().expect("at least one round trip");
        let hi = *seen.iter().max().expect("at least one round trip");

        // PUBLISHED ON A GREEN RUN, deliberately — an assertion message only reaches the
        // reader when the guard fails, and the number needed to tighten the bound below
        // is the one from a run that PASSED on the environment that used to fail. This
        // costs two lines per suite run in the `gtk_suite` target (whose `main` does not
        // capture) and it is the only way a hosted runner's cost is ever readable.
        eprintln!(
            "scrollsync {what}: start={start} seen={seen:?} \
             one_time_cost={} band={} {geometry}",
            (seen[0] - start).abs(),
            hi - lo
        );

        // THE load-bearing assertion: the readings stay inside a narrow band, so
        // repeating the trip does not walk the reader anywhere. A ratchet of even one
        // block per trip opens the band by roughly a block per trip and fails here;
        // the pre-fix hand-off spread these readings over 50 lines on its way to
        // clamping at the end of the document.
        //
        // A band rather than equality, because the crossing is not bit-exact and was
        // never going to be: `scroll_to_mark` re-applies across validation passes and
        // the render map resolves to block waypoints, so consecutive trips can settle
        // a line or two apart. Demanding equality made this guard fail about one run
        // in three on jitter of ±2 — a flaky gate, which is worse than none.
        const JITTER: i32 = 6;
        assert!(
            hi - lo <= JITTER,
            "{what}: the reading position moved across {} lines over the round trips \
             (sequence {seen:?}, started at {start}; {geometry}) — that is a ratchet, \
             not jitter",
            hi - lo
        );

        // And the one-time cost of crossing between two panes that hold different
        // text is bounded: it may settle onto the block containing the reader, not
        // several blocks away.
        //
        // **FIVE blocks, and the five is headroom that is on its way out.** MEASURED
        // once the pane is genuinely settled, this cost is 1 on ALL THREE platforms with
        // zero variance — Linux 3/3, macOS 10/10 per guard, Windows 10/10 per guard.
        // Before the settle fix it WANDERED with host speed: 11 on Linux; 9/11/13/17/19
        // across ten macOS runs; 11-or-17 across twenty Windows runs, moving back and
        // forth rather than stepping once. All against a bound of 20 — which is how the
        // hosted runner reached 25 and failed this line. The bound was never
        // miscalibrated — it was absorbing an unsettled read, on one line of margin, on
        // boxes that had passed fifteen and twenty times in a row.
        //
        // **Why the multiplier is still 5 when three platforms measure 1.** One
        // environment has not been measured post-fix and it is the one that actually
        // went red: the HOSTED macOS runner, which is slower than any desk here and is
        // where 25 came from. Tightening to one block on three desktops that all read 1
        // would calibrate the bound everywhere except where the defect appeared — the
        // original mistake at a smaller radius. The line published above prints the cost
        // on a PASSING run, so the next CI run supplies that number; tighten the
        // multiplier to 1 then, and argue it from the runner's own figure.
        const SETTLE_LIMIT: i32 = FIXTURE_LINES_PER_SECTION * 5;
        let first = seen[0];
        assert!(
            (first - start).abs() <= SETTLE_LIMIT,
            "{what}: the one-time settle moved the reader from line {start} to \
             {first}, further than the block-granularity crossing should cost \
             (sequence {seen:?}; {geometry}). MEASURED cost with a settled pane is 1 on \
             every platform — a number well above that is an unsettled read, not a \
             wider block"
        );
    }

    /// **TDD 7.5, a switch back before the editor's restore has played out.** Entering Side
    /// by Side restores the editor with an ANIMATED scroll, so for a while its live top is
    /// still the line it is leaving. A switch back in that window must hand on the
    /// position the editor was given, not the stale live top.
    ///
    /// Switching back in the same main-loop turn is the deterministic form of what a
    /// starved Windows runner did (MEASURED there: the restore to line 79 had not moved
    /// when the next switch read the editor, and the reader went to line 0 for good).
    /// Mutation-checked: without the in-flight check in `content_reading_position` the
    /// reader lands far from where it started.
    #[gtktest::test]
    fn switching_back_before_the_editor_restore_lands_keeps_the_reading_position() {
        let _teardown = crate::window::testkit::Teardown::new();
        // The subject is an ANIMATED restore still in flight: opt back in to the motion
        // the suite turns off, or the restore lands synchronously and nothing is in flight.
        let _motion = crate::testmotion::AnimatedScrolls::pin();
        let (window, st) = windowed("com.extollit.scribobulate.integrationtest.inflight");
        let sw = st.split.preview_scroller().expect("preview mounted");
        let adj = sw.vadjustment();
        crate::saferizer::scrollpos::jump(&adj, adj.upper() * 0.5);
        let start = settled_top_line(&st);
        assert!(
            start > FIXTURE_LINES_PER_SECTION,
            "precondition: the reader is parked mid-document (top line {start})"
        );
        crate::window::change_action_state(&window, "view-mode", &"split".to_variant());
        assert!(
            crate::preview::editor_restore_in_flight(st.editor.upcast_ref()).is_some(),
            "precondition: the editor restore is still in flight when the switch back comes"
        );
        crate::window::change_action_state(&window, "view-mode", &"preview".to_variant());
        let back = settled_top_line(&st);
        assert!(
            (back - start).abs() <= FIXTURE_LINES_PER_SECTION,
            "the reader started on line {start} and came back on line {back}"
        );
    }

    /// The same guarantee for the edit round trip, which drifted the OPPOSITE way
    /// before the fix — so a repair that assumed one direction would have moved
    /// this one further rather than fixing it.
    #[gtktest::test]
    fn repeated_edit_round_trips_do_not_walk_the_reading_position_either() {
        let _teardown = crate::window::testkit::Teardown::new();
        let (window, st) = windowed("com.extollit.scribobulate.integrationtest.driftedit");
        let sw = st.split.preview_scroller().expect("preview mounted");
        let adj = sw.vadjustment();
        crate::saferizer::scrollpos::jump(&adj, adj.upper() * 0.5);
        crate::testpump::drain_for(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_millis(300),
        );
        let start = settled_top_line(&st);
        // Captured WITH `start`, not after the trips: read later it reports whichever
        // mode the loop happened to end in, and a `page_size` of 0 from an unmounted
        // pane reads as a broken fixture rather than as a timing artefact of the probe.
        let geometry = fixture_geometry(&st);
        // A park that never took leaves the reader at line 0, where every later read is 0
        // too and the drift checks pass without measuring anything (seen on a starved
        // Windows runner).
        assert!(
            start > FIXTURE_LINES_PER_SECTION,
            "precondition: the reader is parked mid-document before the round trips (top \
             line {start}; {geometry})"
        );

        let mut seen = Vec::new();
        for _ in 0..4 {
            round_trip(&window, "edit");
            seen.push(settled_top_line(&st));
        }

        assert_no_accumulation(&geometry, start, &seen, "preview↔edit");
    }

    /// TDD 7.5 — an edit in Side by Side leaves the preview at the place being edited, even
    /// when the first projection after the re-render beats GTK's measuring of the new page.
    ///
    /// Two things the app does by timing are done here by hand. The projection runs in the
    /// same turn as the re-render, in place of its tick: in the app that is a frame already
    /// due while the editor animates to its caret. And the preview's own reports are ignored
    /// (the `guard`) until the next projection: in the app GTK reports exactly the value and
    /// range the bad projection recorded, and the de-dup drops it. On this short fixture it
    /// reports others on the way, so without that half the test could not fail.
    #[gtktest::test]
    fn an_edit_whose_first_projection_beats_the_measuring_still_shows_the_edited_place() {
        const LIMIT: std::time::Duration = std::time::Duration::from_millis(8000);
        const QUIET: std::time::Duration = std::time::Duration::from_millis(300);
        let _teardown = crate::window::testkit::Teardown::new();
        let (window, st) = windowed("com.extollit.scribobulate.integrationtest.editjump");
        crate::window::change_action_state(&window, "view-mode", &"split".to_variant());
        settle(&st, "the split's editor");
        let editor = st.split.editor_scroller().vadjustment();
        crate::saferizer::scrollpos::jump(&editor, editor.upper() * 0.3);
        let preview = st
            .split
            .preview_scroller()
            .expect("the preview")
            .vadjustment();
        let page = preview.page_size();
        let end = preview.upper() - page;
        crate::testpump::until_for(
            crate::testpump::Clock::Frame,
            LIMIT,
            "the preview to follow the editor to mid-document",
            || preview.value() > page && preview.value() < end - page,
        );
        let settled = |what: &str| {
            let seen =
                crate::testpump::until_stable(crate::testpump::Clock::Frame, LIMIT, QUIET, || {
                    Some(preview.value() as i64)
                });
            assert!(seen.converged, "{what}: the preview never settled");
            preview.value()
        };
        let before = settled("before the edit");

        // As long as the text it replaces, so the editor's top stays the same position.
        let text = st.editor_text().replacen("Some prose", "Some prosy", 1);
        rerender_split_preview_driven_by_editor(&window, &text);
        if let Some(tick) = st.scroll.tick.take() {
            tick.remove();
        }
        project_scroll(&window);
        assert_eq!(
            preview.value(),
            end,
            "precondition: the projection ran on the old page's range and was clamped to its end"
        );
        st.scroll.guard.set(true);

        let after = settled("after the edit");
        assert_eq!(
            after, before,
            "the preview left the place being edited (its end is {end})"
        );
    }

    /// TDD 7.5 — after an edit in Side by Side the preview is never painted anywhere but at
    /// the edited place, not even for a frame while GTK measures the new page.
    ///
    /// The edit goes through the editor and the debounce, and every frame painted from its
    /// render on is read. The tables matter: GTK measures the line of each one in the frame's
    /// own layout, after the frame's projection.
    #[gtktest::test]
    fn no_frame_after_an_edit_is_painted_away_from_the_edited_place() {
        const LIMIT: std::time::Duration = std::time::Duration::from_millis(8000);
        const QUIET: std::time::Duration = std::time::Duration::from_millis(300);
        let _teardown = crate::window::testkit::Teardown::new();
        let (window, st) = windowed("com.extollit.scribobulate.integrationtest.editflicker");
        crate::window::change_action_state(&window, "view-mode", &"split".to_variant());
        settle(&st, "the split's editor");
        let md: String = (1..=80)
            .map(|n| {
                format!("## Section {n}\n\nSome prose.\n\n| a | b |\n|---|---|\n| {n} | x |\n\n")
            })
            .collect();
        st.editor_buf.set_text(&md);
        let rendered = || st.split_rendered_generation.get() == Some(st.text_generation.get());
        crate::testpump::until_for(
            crate::testpump::Clock::Frame,
            LIMIT,
            "the preview to render the fixture",
            rendered,
        );
        let sw = st.split.preview_scroller().expect("the preview");
        let preview = sw.vadjustment();
        let settled = |what: &str| {
            let seen =
                crate::testpump::until_stable(crate::testpump::Clock::Frame, LIMIT, QUIET, || {
                    Some((preview.value() as i64, preview.upper() as i64))
                });
            assert!(seen.converged, "{what}: the preview never settled");
        };
        settled("the fixture");
        let editor = st.split.editor_scroller().vadjustment();
        crate::saferizer::scrollpos::jump(&editor, editor.upper() * 0.5);
        crate::testpump::until_for(
            crate::testpump::Clock::Frame,
            LIMIT,
            "the preview to follow the editor to mid-document",
            || preview.value() > preview.upper() * 0.25,
        );
        settled("before the edit");

        // The line at the top edge, and how far into it the view begins.
        let view: gtk::TextView = sw.child().and_downcast().expect("the preview's view");
        let place = |view: &gtk::TextView| {
            let iter = view.buffer().iter_at_offset(view_top_offset(view));
            (
                iter.line(),
                view.visible_rect().y() - view.line_yrange(&iter).0,
            )
        };
        let before = place(&view);
        let painted = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let clock = view.frame_clock().expect("a realized view has a clock");
        // Connected after GTK's own handler, so it reads what that has just painted.
        let watch = clock.connect_paint(glib::clone!(
            #[strong]
            painted,
            #[strong]
            st,
            #[weak]
            view,
            move |_| {
                if st.split_rendered_generation.get() == Some(st.text_generation.get()) {
                    painted.borrow_mut().push(place(&view));
                }
            }
        ));

        // One letter, some lines below the editor's top line.
        let mut at = st.editor_buf.iter_at_offset(view_top_offset(&st.editor));
        at.forward_search("Some", gtk::TextSearchFlags::empty(), None)
            .map(|(_, end)| at = end)
            .expect("prose below the top line");
        st.editor_buf.insert(&mut at, "x");
        assert!(!rendered(), "precondition: the render waits for a pause");
        crate::testpump::until_for(
            crate::testpump::Clock::Frame,
            LIMIT,
            "the edit to be rendered and painted",
            || rendered() && !painted.borrow().is_empty(),
        );
        settled("after the edit");
        clock.disconnect(watch);

        let painted = painted.borrow();
        let away = painted.iter().filter(|&&seen| seen != before).count();
        assert_eq!(
            away,
            0,
            "{away} of {} frames were painted away from {before:?}: {painted:?}",
            painted.len()
        );
    }

    /// TDD 7.5g — a scroll of one pane whose frame only comes after the reader has gone to
    /// another tab still reaches the other pane of the tab it was made in.
    #[gtktest::test]
    fn a_scroll_made_just_before_a_tab_switch_reaches_the_other_pane() {
        let _teardown = crate::window::testkit::Teardown::new();
        let (window, st) = windowed("com.extollit.scribobulate.integrationtest.splitleft");
        crate::window::change_action_state(&window, "view-mode", &"split".to_variant());
        crate::window::testkit::settle_panes(&st);
        let other = crate::window::create_tab_in_window(&window, "# Other\n", None, false, true)
            .expect("a second tab");
        let chrome = crate::winstate::chrome(&window).expect("chrome");
        let preview = st
            .split
            .preview_scroller()
            .expect("a preview")
            .vadjustment();
        let editor = st.split.editor_scroller().vadjustment();
        let scroll = |to: f64| {
            st.scroll.driver.set(ScrollDriver::Preview);
            crate::saferizer::scrollpos::jump(&preview, to);
        };
        let target = (preview.upper() - preview.page_size()) / 2.0;
        scroll(target);
        crate::window::testkit::settle_panes(&st);
        let followed = editor.value();
        scroll(0.0);
        crate::window::testkit::settle_panes(&st);
        assert!(
            (editor.value() - followed).abs() > 100.0,
            "precondition: the preview follows the editor, {followed} and {}",
            preview.value()
        );

        scroll(target);
        assert!(
            st.scroll.tick.borrow().is_some(),
            "precondition: the sync has yet to run"
        );
        let other_page = crate::winstate::tab_by_id(other).expect("the second tab");
        chrome.tabs.focus_page(&other_page.content_box);
        crate::testpump::until(
            crate::testpump::Clock::Frame,
            "the queued sync to have had its frame",
            || st.scroll.tick.borrow().is_none(),
        );
        chrome.tabs.focus_page(&st.content_box);
        crate::window::testkit::settle_panes(&st);
        assert!(
            (editor.value() - followed).abs() < 2.0,
            "the editor is at {}, the preview's place is at {followed}",
            editor.value()
        );
    }

    /// TDD 2.26h — a disclosure toggle's sync hold belongs to the TAB it was taken on.
    /// The restore that ends it settles on a wall clock, so a tab switch can land first;
    /// the release must still end the toggled tab's hold, and must not end the hold of
    /// the tab now in front, whose own generation counter can carry the same number.
    #[gtktest::test]
    fn a_toggle_hold_is_released_on_its_own_tab_after_a_tab_switch() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.splitholdtab"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE).expect("register");
        let window = crate::window::new_window(&app, "IT", "# Toggled\n", None);
        let toggled = state(&window).expect("a front tab");
        let other_id =
            crate::window::create_tab_in_window(&window, "# Other\n", None, false, false)
                .expect("a second tab");
        let other = crate::winstate::tab_by_id(other_id).expect("the second tab");

        let toggled_hold = hold_split_sync(&toggled);
        let other_hold = hold_split_sync(&other);
        assert_eq!(
            toggled_hold, other_hold,
            "precondition: per-tab counters collide, the case a window-resolved release \
             mistakes for its own"
        );
        // The reader switches tabs before the toggled tab's restore settles.
        crate::winstate::set_active_tab(&window, other_id);
        assert_eq!(
            state(&window).map(|st| st.id),
            Some(other_id),
            "precondition"
        );

        release_split_sync(toggled.id, toggled_hold);
        assert_eq!(
            toggled.scroll.held.get(),
            None,
            "the toggled tab's hold outlived its release: its split sync stays off"
        );
        assert_eq!(
            other.scroll.held.get(),
            Some(other_hold),
            "the tab in front lost a hold that was not the one released"
        );
    }

    /// A projection onto a follower that has no allocation yet writes nothing.
    ///
    /// The shape of the macOS defect (Side by Side from the menu bar on a short
    /// document showed only the preview's last block): the follower is mounted but never
    /// allocated, so its `upper` is a stale low estimate and its `page_size` is 0, and
    /// `upper - page_size` is positive. A window that has never been presented is that
    /// state, which is why the test needs no menu bar and no display of a particular size.
    #[gtktest::test]
    fn a_projection_onto_an_unallocated_follower_writes_nothing() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.projectunallocated"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE).expect("register");
        let mut md = String::new();
        for n in 1..=10 {
            md.push_str(&format!("Paragraph {n}\n\n"));
        }
        let window = crate::window::new_window(&app, "IT", &md, None);
        crate::window::change_action_state(&window, "view-mode", &"split".to_variant());
        let st = state(&window).expect("tab state");
        let adj = st
            .split
            .preview_scroller()
            .expect("the split's preview")
            .vadjustment();
        assert!(
            adj.page_size() <= 0.0,
            "precondition: the follower is unallocated (page_size {}), or this test \
             measures a different state",
            adj.page_size()
        );
        // Put the follower in the state MEASURED in the app at the moment of the defect —
        // a stale low `upper` over a zero page — rather than waiting for a layout pass
        // that would end it (an unpresented window reports upper 0 and passes either way).
        crate::saferizer::scrollpos::reconfigure(&adj, 0.0, 0.0, 32.0, 1.0, 10.0, 0.0);
        let before = adj.value();
        st.scroll.driver.set(ScrollDriver::Editor);
        project_scroll(&window);
        assert_eq!(
            adj.value(),
            before,
            "a projection wrote {} into a follower with upper {} and no allocated page: \
             GTK pins the last paragraph as the view's first and the restore cannot undo it",
            adj.value(),
            adj.upper()
        );
    }
}

#[cfg(test)]
mod range_tests {
    use super::follower_range_established;

    #[test]
    fn an_unallocated_follower_has_no_established_range() {
        // MEASURED on macOS at the moment of the defect: upper 32, page_size 0.
        assert!(!follower_range_established(32.0, 0.0));
    }

    #[test]
    fn a_follower_that_fits_its_viewport_has_no_range_to_write() {
        assert!(!follower_range_established(577.0, 577.0));
        assert!(!follower_range_established(300.0, 577.0));
    }

    #[test]
    fn an_allocated_scrollable_follower_has_one() {
        assert!(follower_range_established(1200.0, 577.0));
    }
}

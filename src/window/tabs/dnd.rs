//! Cross-window tab relocation (Phase 0 spike): the bare-window spawner both
//! the explicit "Move Tab to New Window" action and the drag-to-desktop case
//! share, the single arrival callback that rehomes any tab entering a window's
//! strip from another window, and the one `GtkDragSource`/`GtkDropTarget` pair
//! that drives in-strip reorder AND cross-window move AND drag-to-desktop.
//! Split out of the former monolithic `window/tabs.rs`.

use super::super::*;
use super::*;
use crate::widgets::tab::TabView;

/// Build a brand-new window meant to host exactly one already-existing tab —
/// Move Tab to New Window's destination, and the desktop-drop
/// enhancement below — then immediately drop its throwaway blank starter tab
/// so the caller's own tab becomes the window's only content. Reuses
/// `new_window`'s full chrome/action/signal construction rather than
/// duplicating that ~200-line setup for these two call sites.
///
/// Transiently returns a window with zero tabs registered — normally an
/// invalid state (a window with zero tabs) — but safe here because both callers
/// install the caller's real tab into this window's tab strip immediately
/// afterward, within the same synchronous call, before anything reaches the
/// main loop; nothing is ever painted or observed in between.
///
/// `source` is the window the tab is popping OUT of (the `winstate`
/// state-scope rule): a pop-out has nothing else to constrain its
/// window-scoped state, so it inherits the source's zoom and chrome rather than
/// resetting to the 100%/all-shown defaults — see `new_window_from_source`'s
/// doc comment for the full rationale.
fn spawn_bare_window_for_tab(
    app: &Application,
    source: &ApplicationWindow,
) -> Option<(ApplicationWindow, Rc<winstate::WindowChrome>)> {
    let win = new_window_from_source(app, "Scribobulate", crate::app::WELCOME, None, Some(source));
    // QA round-1 L6: `new_window` always registers its chrome before
    // returning, so this should never be `None` — but this function is
    // reachable from the `drag-cancel` dispatch frame (via
    // `spawn_window_hosting_tab`), a non-unwindable GTK/GDK callback where a
    // panic (an `.expect()` here used to be one) becomes a hard process
    // abort, not a catchable Rust panic. An early return degrades to "the
    // drag silently does nothing" instead — safe, if this invariant is ever
    // violated by a future change elsewhere.
    let Some(chrome) = winstate::chrome(&win) else {
        log::error!("spawn_bare_window_for_tab: new_window returned an unregistered window");
        return None;
    };
    if let Some(starter) = state(&win) {
        let starter_id = starter.id;
        // QA round-1 H1 (GTK4Rs/AP-106): the window's single caret card was attached
        // to this throwaway starter tab's editor pane at window creation. Detach it
        // before the tab's pane is dropped, or the card goes with it. The card lives on
        // in WindowChrome; the caller installs its real tab immediately after, whose
        // first activation re-attaches it (`retarget_format_overlay`).
        detach_overlay_from(&chrome, &starter.editor);
        if let Some(idx) = chrome.tabs.page_num(&starter.content_box) {
            chrome.tabs.remove_page(Some(idx));
        }
        winstate::remove_tab(&win, starter_id);
    }
    Some((win, chrome))
}

/// Spawn a new window and immediately install `content_box` as its one tab
/// (QA round-1 M3): folds the append into the spawn so the zero-tab
/// intermediate state `spawn_bare_window_for_tab` returns is never observable
/// outside this function, and both call sites collapse from the previously
/// duplicated detach→spawn→append sequence to detach→spawn-and-install. The
/// module comment's claim that the explicit action and the drag-detach
/// "share one tail" now actually holds for this half of the sequence too,
/// not just `wire_tab_arrival`.
///
/// QA round-2 R2-1: spawns the destination window BEFORE detaching
/// `content_box` from `source_tabs` — not after. `spawn_bare_window_for_tab`
/// is fallible (QA round-1 L6's `Option` return, for the non-unwindable
/// `drag-cancel` dispatch path), and detaching first would leave
/// `content_box` orphaned (removed from the source strip, appended
/// nowhere) on that near-impossible failure path — trading L6's process
/// abort for a silent, harder-to-notice data-loss bug. Spawning first means
/// a `None` here leaves `content_box` exactly where it started: still
/// attached to `source_tabs`, nothing detached, nothing lost.
fn spawn_window_hosting_tab(
    app: &Application,
    source: &ApplicationWindow,
    source_tabs: &TabView,
    content_box: &gtk::Box,
) -> Option<ApplicationWindow> {
    let (win, chrome) = spawn_bare_window_for_tab(app, source)?;

    // This lives HERE, in the shared tail, not in `move_tab_to_new_window` above,
    // because BOTH pop-out paths funnel through this function and only one of them is
    // the menu action. The source window's single format card floats over its active
    // tab's editor pane (one per window — GTK4Rs/AP-106), and that pane is being handed
    // away whole; left attached, the source window's card would ride along into the
    // destination window, which attaches its OWN card to the same pane via
    // `retarget_format_overlay`.
    //
    // Which path reaches the damage matters, and is not the obvious one. The MENU
    // action is disabled for a window's only tab (TDD 15.4), so it always leaves a
    // surviving tab behind; that tab becomes active, `retarget_format_overlay` fires,
    // and re-attaching pulls the card off the moved pane as a SIDE EFFECT. The DRAG-to-desktop path has no such
    // restriction (TDD 7.7 keeps it reachable for a single-tab window), so it can strip
    // a window of its last tab with nothing left to trigger that incidental rescue.
    // Putting the call in the action would therefore have guarded the path that already
    // self-heals and missed the one that does not.
    //
    // Deliberately resolved from `content_box` rather than taken as a parameter: a
    // future third caller cannot forget to pass it. Internally guarded, so it is a
    // no-op unless THIS editor hosts the overlay.
    if let Some(tab) = winstate::tab_by_content_box(content_box.upcast_ref::<gtk::Widget>()) {
        detach_overlay_from(&tab.chrome(), &tab.editor);
    }

    // Landing on the neighbour because a tab was handed away is not a navigation
    // (TDD 23.8/23.9) — the same rule as closing one; `detach_tab` makes the
    // source strip switch synchronously. The moved tab's own entries are dropped
    // by `winstate::rehome_tab`, which `wire_tab_arrival` runs on the append below.
    {
        let _no_history = winstate::nav_suppress(source);
        source_tabs.detach_tab(content_box);
    }
    chrome.tabs.append_page(content_box);
    Some(win)
}

/// View ▸ Move Tab to New Window: detach the active tab (preserving its
/// editor/buffer/undo stack intact — `detach_tab`, never `remove_page`, per
/// the Phase 0 spike's GTK4Rs/AP-49 findings) and hand it to a brand-new window's
/// tab strip. Does not itself repoint the `winstate` registry, the tab's
/// chrome back-reference, or either window's title/tab strip:
/// `wire_tab_arrival` below — wired on every window's tab strip, this new
/// one included — does that entire rehome the moment `append_page` fires its
/// tab-arrived callback, exactly as it would for a native cross-window drag.
/// This is the Phase 0 spike's design intent: the explicit action and a
/// drag-detach share one tail, not two parallel implementations.
///
/// Also the target of the per-tab context menu's "Move to New Window" entry
/// (N2) for a SPECIFIC, possibly-inactive tab: the menu handler switches to
/// that tab first (a cheap, harmless `set_current_page`), then calls this —
/// reusing the active-tab path rather than a parallel specific-tab one.
pub(super) fn move_tab_to_new_window(window: &ApplicationWindow) {
    let Some(app) = window.application() else {
        return;
    };
    let Some(source_chrome) = winstate::chrome(window) else {
        return;
    };
    let Some(tab) = state(window) else { return };
    let content_box = tab.content_box.clone();

    // `spawn_window_hosting_tab` already logs on the near-impossible `None`
    // path (QA round-1 L6) and leaves `content_box` untouched on it (QA
    // round-2 R2-1); nothing further to do here on that outcome.
    let _ = spawn_window_hosting_tab(&app, window, &source_chrome.tabs, &content_box);
}

/// Reacts whenever a tab that belongs to a DIFFERENT window's `winstate`
/// registry arrives in `window`'s tab strip. Every arrival funneling through
/// this one callback is one of exactly three explicit, app-controlled
/// `detach_tab`→`append_page` pairs: `move_tab_to_new_window`, the
/// cross-window drag drop (`wire_tab_bar_dnd`'s `connect_drop`), and the
/// drag-to-desktop new-window case (`wire_tab_bar_dnd`'s `connect_drag_cancel`)
/// — rather than three separate rehome implementations. A tab already
/// correctly registered to `window` (an ordinary `create_tab_in_window` tab,
/// or the very first page built before any tab is even registered) is a
/// no-op: its `chrome_cell` already points at `window`'s own chrome, so the
/// identity check below returns immediately.
pub(crate) fn wire_tab_arrival(window: &ApplicationWindow, tab_view: &TabView) {
    tab_view.connect_page_added(glib::clone!(
        #[weak(rename_to = dest)]
        window,
        move |_tv, child, _page_num| {
            let Some(dest_chrome) = winstate::chrome(&dest) else {
                return;
            };
            // A tab reaching a window that was waiting out its own drag with no tabs
            // (`retire_or_close`) — a new document, an opened file, a drop — gives the
            // window back rather than letting the drag's release close it over the tab.
            if dest_chrome.retiring.replace(false) {
                dest.set_sensitive(true);
            }
            let Some(tab) = winstate::tab_by_content_box(child) else {
                return;
            };
            let old_chrome = tab.chrome();
            if Rc::ptr_eq(&old_chrome, &dest_chrome) {
                return;
            }
            // Identify the source window by matching chrome identity, not a
            // stored back-reference — TabState/WindowChrome deliberately hold no
            // ApplicationWindow handle (winstate.rs module doc: avoids a
            // reference cycle that would keep a closed window's chrome alive).
            let source_window = dest.application().and_then(|app| {
                app.windows().into_iter().find_map(|w| {
                    let w = w.downcast::<ApplicationWindow>().ok()?;
                    let c = winstate::chrome(&w)?;
                    Rc::ptr_eq(&c, &old_chrome).then_some(w)
                })
            });

            // The winstate registry rehome is pure-Rust (thread_local maps) and
            // safe to do NOW — keeping it consistent this instant means no handler
            // that fires during the drop can observe the tab registered to neither
            // window. Everything BELOW that touches the tab strip's page list or
            // the strip widget itself is deferred (see the big comment on the idle).
            tab.set_chrome(dest_chrome.clone());
            winstate::rehome_tab(&dest, tab.id);
            // Out of a window whose close had Discard for an answer: it is open and
            // unsaved where it lands, so it is saved and backed up as any other.
            if tab.revoke_discard() {
                crate::window::sync_tab_swap(&tab);
            }

            // Defer every tab-strip mutation out of THIS dispatch anyway: the
            // arrival callback still fires synchronously inside `append_page`/
            // `detach_tab`'s own call chain, and mutating either strip's state
            // immediately risks reading it mid-update. By the next main-loop turn
            // both strips have settled and the triggering call has returned.
            // Capture only a strong ref to the child WIDGET, and re-derive
            // page_num inside the idle.
            // Zoom is window-scoped (WindowChrome.zoom_level): a tab moved between
            // windows at DIFFERENT zoom levels adopts the destination's font for free
            // (the shared per-window `.scrib-win-<id>` CSS class, GTK4Rs/AP-77) but its
            // per-render PIXEL geometry — heading scale, code-block padding, list
            // indents, and above all the anchored table-cell layout — was baked at the
            // SOURCE zoom and does NOT move on its own. Left unsynced, the two halves
            // desync into a garbled preview (destination-sized text over source-sized
            // geometry — the cross-window face of GTK4Rs/AP-77's symptom 2, table cells
            // overlapping). So re-render the arriving tab's preview at the destination
            // zoom. Captured before the idle; the comparison skips the (common)
            // same-zoom move, and `rerender_tab_preview_in_place` no-ops in edit mode.
            let source_zoom = old_chrome.zoom_level.get();
            let child = child.clone();
            let dest_weak = dest.downgrade();
            let src_weak = source_window.map(|s| s.downgrade());
            glib::idle_add_local_once(move || {
                if let Some(dest) = dest_weak.upgrade() {
                    if let Some(dc) = winstate::chrome(&dest) {
                        dc.tabs.focus_page(&child);
                        update_window_title(&dest);
                        // Explicit belt-and-suspenders resync: a
                        // per-tab toggle's `win.*` GAction is seeded `false` at
                        // every new window's construction, independent of
                        // whichever tab lands there — `focus_page` above SHOULD
                        // already catch this up via `switch-page` →
                        // `on_active_tab_changed` → `resync_tab_action_state`
                        // (verified: `TabView::switch_to_index`'s no-op guard
                        // compares against the PRIOR `active_idx`, which
                        // `spawn_bare_window_for_tab` leaves `None` after removing
                        // the throwaway starter tab, so the arriving tab's index
                        // is never a same-index no-op here — confirmed by a
                        // mutation test: removing this explicit call does not
                        // currently fail `move_tab_to_new_window_mirrors_the_tabs_
                        // own_toggle_state` below). Kept anyway as an explicit,
                        // enforced choke point (gtk4-rs skill's "make the pitfall
                        // surface at write-time" principle) rather than relying on
                        // an implicit index-bookkeeping invariant elsewhere in
                        // `widgets/tab` that a future refactor could silently
                        // break without anything here noticing — the cost of
                        // calling it is one cheap `set_state` per arrival.
                        if let Some(tab) = winstate::tab_by_content_box(&child) {
                            resync_tab_action_state(&dest, &tab);
                        }
                        let dest_zoom = dc.zoom_level.get();
                        if (dest_zoom - source_zoom).abs() > f64::EPSILON {
                            if let Some(tab) = winstate::tab_by_content_box(&child) {
                                rerender_tab_preview_in_place(
                                    &tab,
                                    tab.view_mode.get(),
                                    dest_zoom,
                                    tab.allow_unsafe_images.get(),
                                );
                            }
                        }
                    }
                }
                if let Some(src) = src_weak.and_then(|w| w.upgrade()) {
                    // A window with zero tabs is never a valid state — close it, or,
                    // while its own drag is still in flight, as soon as that drag lets go.
                    if winstate::tab_count(&src) == 0 {
                        retire_or_close(&src);
                    } else {
                        update_window_title(&src);
                    }
                }
            });
        }
    ));
}

/// widgets/tab: the ONE `GtkDragSource`/`GtkDropTarget` pair, attached
/// directly to `tab_view.bar_widget()` (the strip, not any individual tab),
/// that drives in-strip reorder AND cross-window move AND drag-to-desktop.
/// Reuses the exact u64-tab-id-payload mechanism the shipped `GtkNotebook`
/// hybrid already proved correct (formerly `wire_tab_drag_source`/
/// `wire_notebook_drop_target`, one per tab label) — see `widgets/tab`'s
/// module doc for why this design needs no Shift-gate and no raw
/// `gdk_drag_begin`: there is exactly one drag mechanism, so there is nothing
/// for it to race.
///
/// In-strip reorder is driven by `connect_motion` firing on THIS SAME bar's
/// own `GtkDropTarget` while its own drag hovers over itself (a normal,
/// supported self-target case) — [`TabView::preview_reorder`] no-ops unless
/// the hovered content genuinely belongs to `tab_view`, so hovering another
/// window's bar during the same drag does nothing here.
pub(crate) fn wire_tab_bar_dnd(window: &ApplicationWindow, tab_view: &TabView) {
    let bar = tab_view.bar_widget();
    let dragging: Rc<RefCell<Option<gtk::Widget>>> = Rc::new(RefCell::new(None));

    // ── SOURCE half ──────────────────────────────────────────────────────────
    let source = gtk::DragSource::new();
    source.set_actions(gdk::DragAction::MOVE);
    // NB: every closure below captures a WEAK TabView (`tab_view.downgrade()`) and
    // upgrades at fire time. A strong `tab_view.clone()` stored in a DragSource/
    // DropTarget that is itself `add_controller`ed onto the bar forms the cycle
    // `bar → controller → closure → tv → tv.bar (== bar)`, which retained the whole
    // per-window tab UI (TabBar + its `tabs` Vec of SplitViews/editors) on every
    // window close (H2 — the dominant leak; a second instance of the same pattern
    // QA flagged in the `TabView::connect_*` cells).
    // NB: `tab_view` is a plain wrapper struct (custom `downgrade()` →
    // `WeakTabView`), not a glib GObject, so `glib::clone!`'s `#[weak]` (which
    // needs the glib `Downgrade` trait) does not apply here — this and the other
    // `tab_view`-capturing DnD closures keep the hand-rolled weak-capture idiom.
    {
        let wtv = tab_view.downgrade();
        let dragging = dragging.clone();
        source.connect_prepare(move |_src, x, y| {
            let tv = wtv.upgrade()?;
            let content = tv.content_at(x, y)?;
            let tab = winstate::tab_by_content_box(&content)?;
            *dragging.borrow_mut() = Some(content);
            // The GLib drag payload carries the raw u64 (TabId isn't a GType);
            // the drop side re-wraps it via `TabId::from_raw`.
            Some(gdk::ContentProvider::for_value(&tab.id.raw().to_value()))
        });
    }
    {
        let wtv = tab_view.downgrade();
        let win = window.downgrade();
        let dragging = dragging.clone();
        source.connect_drag_begin(move |_src, drag| {
            if let Some(w) = win.upgrade() {
                track_tab_drag(&w, drag);
            }
            let Some(tv) = wtv.upgrade() else { return };
            let Some(content) = dragging.borrow().clone() else {
                return;
            };
            // Drag icon = the tab itself, frozen (widgets/tab §B). Capture and dim
            // are fused in `begin_drag_visuals` so the snapshot cannot be taken
            // after the dim — doing so clears the cached render node and yields an
            // empty paintable, i.e. no drag icon at all (GTK4Rs/AP-156).
            if let Some(frozen) = tv.begin_drag_visuals(&content) {
                gtk::DragIcon::set_from_paintable(drag, &frozen, 0, 0);
            }
        });
    }
    {
        let wtv = tab_view.downgrade();
        let dragging = dragging.clone();
        source.connect_drag_end(move |_src, _drag, _delete| {
            let Some(tv) = wtv.upgrade() else { return };
            if let Some(content) = dragging.borrow_mut().take() {
                tv.set_dragging(&content, false);
                tv.settle_reorder();
                // A same-window reorder changes visual tab ORDER without any
                // open/close/move, so `update_window_title` never fires for it —
                // refresh this window's Documents list so its entries track the
                // strip. (A cross-window move / drag-to-desktop is additionally
                // covered by `update_window_title` on both windows via
                // `wire_tab_arrival`; the extra coalesced refresh here is a no-op.)
                if let Some(win) = tv
                    .widget()
                    .root()
                    .and_then(|r| r.downcast::<ApplicationWindow>().ok())
                {
                    refresh_documents_menu(&win);
                }
            }
        });
    }
    source.connect_drag_cancel(glib::clone!(
        #[weak(rename_to = w)]
        window,
        #[strong]
        dragging,
        #[upgrade_or]
        false,
        move |_src, _drag, reason| {
            let tab = dragging
                .borrow()
                .as_ref()
                .and_then(winstate::tab_by_content_box);
            // Whether a drop already took the tab. On Win32 a cancel can follow a drop
            // that landed: `selected_action` is only set by an idle the drag thread
            // queues, so a release that beats that idle cancels with NoTarget whatever
            // the pointer is over (gdkdrag-win32.c `gdk_dnd_handle_button_event`).
            let taken = tab
                .as_ref()
                .is_some_and(|t| winstate::chrome(&w).is_none_or(|c| !Rc::ptr_eq(&t.chrome(), &c)));
            log::info!(
                "tab drag cancelled: reason {reason:?}, source window has {} tab(s), \
                 tab already taken by a drop: {taken}",
                winstate::tab_count(&w)
            );
            if reason != gdk::DragCancelReason::NoTarget || taken {
                return false;
            }
            let Some(tab) = tab else {
                return false;
            };
            let Some(app) = w.application() else {
                return false;
            };
            let source_chrome = tab.chrome();
            // `spawn_window_hosting_tab` already logs on the near-impossible
            // `None` path (QA round-1 L6) and leaves `tab.content_box`
            // untouched on it (QA round-2 R2-1) — report the cancel as
            // unhandled so GTK plays its normal snap-back animation instead
            // of claiming a detach that didn't happen. `w` is the window whose
            // tab bar started this drag, i.e. the source the pop-out inherits.
            let popped =
                spawn_window_hosting_tab(&app, &w, &source_chrome.tabs, &tab.content_box).is_some();
            // Never claimed handled on Win32: this return is `drag_end`'s success flag,
            // and `gdk_win32_drag_drop_done(TRUE)` marks the drag DROPPED, so OLE's
            // `QueryContinueDrag` answers DRAGDROP_S_DROP: OLE would finish as a drop a
            // drag that found no target.
            popped && !cfg!(windows)
        }
    ));
    bar.add_controller(source);

    // ── DESTINATION half ─────────────────────────────────────────────────────
    let target = gtk::DropTarget::new(u64::static_type(), gdk::DragAction::MOVE);
    target.set_preload(true);
    {
        let wtv = tab_view.downgrade();
        target.connect_motion(move |t, x, _y| {
            let Some(tv) = wtv.upgrade() else {
                return gdk::DragAction::empty();
            };
            if let Some(id) = t
                .value()
                .and_then(|v| v.get::<u64>().ok())
                .map(winstate::TabId::from_raw)
            {
                if let Some(tab) = winstate::tab_by_id(id) {
                    tv.preview_reorder(tab.content_box.upcast_ref::<gtk::Widget>(), x);
                }
            }
            gdk::DragAction::MOVE
        });
    }
    // Captures a weak `tab_view` (non-GObject wrapper), so it stays hand-rolled
    // rather than `glib::clone!` — see the `connect_prepare` note above.
    {
        let win = window.downgrade();
        let wtv = tab_view.downgrade();
        target.connect_drop(move |_t, value, _x, _y| {
            let (Some(tv), Some(dest)) = (wtv.upgrade(), win.upgrade()) else {
                return false;
            };
            value
                .get::<u64>()
                .is_ok_and(|raw| take_dropped_tab(&dest, &tv, winstate::TabId::from_raw(raw)))
        });
    }
    bar.add_controller(target);
    wire_window_tab_drop(window, tab_view);
}

/// A tab dropped anywhere on a window, not only on its tab strip, joins that window
/// (TDD 7.6). The strip's own target (above) is deeper in the widget tree, so a drop on
/// the strip is the strip's and this one sees every other drop on the window: the
/// editor, the preview, the sidebar, the toolbar. The document views' own drop targets
/// take text, never this `u64` tab payload, so they decline it and leave it to this one
/// (GTK4Rs/AP-283: a target that declines is transparent).
///
/// Without it a tab released over another window's document pane ended the drag with no
/// target, and `connect_drag_cancel` popped it out into a NEW window, which on Windows
/// opens at the cascade position, over the window the user aimed at.
fn wire_window_tab_drop(window: &ApplicationWindow, tab_view: &TabView) {
    let target = gtk::DropTarget::new(u64::static_type(), gdk::DragAction::MOVE);
    target.set_preload(true);
    let win = window.downgrade();
    let wtv = tab_view.downgrade();
    target.connect_drop(move |_t, value, _x, _y| {
        let (Some(tv), Some(dest)) = (wtv.upgrade(), win.upgrade()) else {
            return false;
        };
        value
            .get::<u64>()
            .is_ok_and(|raw| take_dropped_tab(&dest, &tv, winstate::TabId::from_raw(raw)))
    });
    window.add_controller(target);
}

/// Record `drag` as `window`'s tab drag in flight, and arrange for
/// [`tab_drag_over`] to run once the drag is over everywhere, which is a different
/// event on each path (GTK 4.6.9 x11, 4.24.1 win32 source):
///
/// - **A drop that landed: `dnd-finished`.** Safe on every backend: on Win32 it runs
///   after `DoDragDrop` has returned. Waiting for the `GdkDrag` to finalize instead
///   never ends on X11: the destination display's `current_drop` keeps the drop, and
///   through it the drag, until the next drag enters a window (GTK4Rs/AP-376).
/// - **A cancel, X11 and macOS: `cancel`.** The pointer grab there is not on the
///   source window, so closing it is safe.
/// - **A cancel, Win32: the `GdkDrag`'s last unref.** `cancel` (and so `drag-end`)
///   runs from the button-release handler while `DoDragDrop` is still running, with
///   the source window as OLE's capture window and a registered drop target;
///   destroying it then is a use-after-free risk inside GTK. The last ref goes in an
///   idle queued once `DoDragDrop` has returned (gdkdrag-win32.c
///   `idropsource_release`).
///
/// `drag-end` is not the hook: it is `dnd-finished` and `cancel` glued together, Win32's
/// early cancel included (GTK4Rs/AP-375). Each handler only queues work; the notify runs
/// mid-finalize.
fn track_tab_drag(window: &ApplicationWindow, drag: &gdk::Drag) {
    let Some(chrome) = winstate::chrome(window) else {
        return;
    };
    *chrome.tab_drag.borrow_mut() = Some(drag.downgrade());
    let over = {
        let win = window.downgrade();
        let this = drag.downgrade();
        move || {
            let (win, this) = (win.clone(), this.clone());
            glib::idle_add_local_once(move || {
                if let Some(w) = win.upgrade() {
                    tab_drag_over(&w, &this);
                }
            });
        }
    };
    {
        let over = over.clone();
        drag.connect_dnd_finished(move |_| over());
    }
    #[cfg(not(windows))]
    {
        let over = over.clone();
        drag.connect_cancel(move |_, _| over());
    }
    // Every platform, as the backstop for a drag that ends with neither signal. The
    // handle is not kept: dropping a `WeakRefNotify` leaves the notify armed, and
    // nothing needs to disarm it — what it acts on is held weakly.
    let _armed = drag.add_weak_ref_notify_local(over);
}

/// Whether `chrome`'s window still has a tab drag the platform has not let go of.
fn tab_drag_in_flight(chrome: &winstate::WindowChrome) -> bool {
    chrome
        .tab_drag
        .borrow()
        .as_ref()
        .is_some_and(|d| d.upgrade().is_some())
}

/// `window` has just lost its last tab. Close it — unless its own tab drag is still
/// in flight, in which case it stays open but insensitive (inert to the user, while
/// its surface, capture and drop registration stay intact) until
/// [`tab_drag_over`]. Not hidden or minimized: on Win32 both take the drag's
/// capture window away mid-`DoDragDrop`, the same hazard as destroying it (GTK4Rs/AP-375).
fn retire_or_close(window: &ApplicationWindow) {
    match winstate::chrome(window) {
        Some(chrome) if tab_drag_in_flight(&chrome) => {
            chrome.retiring.set(true);
            window.set_sensitive(false);
        }
        _ => window.close(),
    }
}

/// A tab drag of `window`'s, `this`, is over. A window that retired while waiting for
/// it closes now if it is still empty; one that a tab reached in the meantime was
/// already given back by `wire_tab_arrival`. Runs once per path that reports the end,
/// so it is idempotent; a later drag's record is left alone.
fn tab_drag_over(window: &ApplicationWindow, this: &glib::WeakRef<gdk::Drag>) {
    let Some(chrome) = winstate::chrome(window) else {
        return;
    };
    let recorded = chrome.tab_drag.borrow().as_ref().and_then(|d| d.upgrade());
    if recorded.is_none() || recorded == this.upgrade() {
        chrome.tab_drag.replace(None);
    }
    if chrome.retiring.get() && !tab_drag_in_flight(&chrome) {
        chrome.retiring.set(false);
        if winstate::tab_count(window) == 0 {
            window.close();
        } else {
            window.set_sensitive(true);
        }
    }
}

/// Take the dragged tab `id` into `dest`, whose strip is `tv`: the one drop decision the
/// strip and the rest of the window share. A tab of `dest` itself stays where it is (the
/// strip's live reorder has already placed it); a tab of another window moves here.
/// `false` for a payload that names no open tab, and for another window's tab dropped on a
/// window that is being closed, which would take the tab with it (TDD 8.20b).
fn take_dropped_tab(dest: &ApplicationWindow, tv: &TabView, id: winstate::TabId) -> bool {
    let (Some(dest_chrome), Some(tab)) = (winstate::chrome(dest), winstate::tab_by_id(id)) else {
        return false;
    };
    if Rc::ptr_eq(&tab.chrome(), &dest_chrome) {
        tv.settle_reorder();
        return true;
    }
    if crate::window::is_on_its_way_out(dest) {
        return false;
    }
    // `wire_tab_arrival` owns every later step: registry rehome, titles, and closing
    // an emptied source window.
    move_tab_into_window(&tab, &dest_chrome);
    true
}

/// Hand `tab` from its current window's strip to `dest_chrome`'s — the drop half of
/// a tab dragged onto ANOTHER existing window's tab bar. Its own function so the drop
/// closure and its test run the same steps.
///
/// **The format overlay is detached from the moved editor first**, for the reason the
/// pop-out path (`spawn_window_hosting_tab`) gives: the source window's single caret
/// overlay is `set_parent`-attached to its active tab's editor, GTK does not
/// auto-unparent it, and when the moved tab was the source's ONLY tab no surviving
/// tab's activation pulls it off as a side effect. Without this, the stale child
/// outlives the move, and disposing that editor later floods
/// `GtkPopover is not a child of GtkSourceView` without end on GTK 4.22 (GTK4Rs/AP-80's
/// shape; measured on macOS). GTK 4.6 tolerates it silently, which is why no Linux
/// run caught it. `detach_overlay_from` is a no-op unless this editor hosts it.
///
/// The source window's switch to whatever the departing tab exposes is not a
/// navigation (TDD 23.9). The source window is resolved from the tab's own live
/// root — a `TabState` deliberately holds no window reference (`winstate`'s module
/// doc). `wire_tab_arrival` on the destination owns every later step.
pub(super) fn move_tab_into_window(tab: &winstate::TabState, dest_chrome: &winstate::WindowChrome) {
    let source_chrome = tab.chrome();
    detach_overlay_from(&source_chrome, &tab.editor);
    match window_of_content_box(&tab.content_box) {
        Some(source) => {
            let _no_history = winstate::nav_suppress(&source);
            source_chrome.tabs.detach_tab(&tab.content_box);
        }
        None => source_chrome.tabs.detach_tab(&tab.content_box),
    }
    dest_chrome.tabs.append_page(&tab.content_box);
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    /// Mirror-correctness property, for BOTH per-tab toggles that
    /// seed their `win.*` GAction to a hardcoded default at window
    /// construction (`show-unsafe-images` pre-existing, `allow-outside-links`
    /// new): Move Tab to New Window must not leave the destination window's
    /// checkbox/button reporting that construction-time default when the
    /// MOVED tab's own value disagrees with it.
    ///
    /// NOTE on this test's actual sensitivity, established by mutation-testing
    /// (temporarily removing `wire_tab_arrival`'s explicit
    /// `resync_tab_action_state` call and re-running this test): for BOTH
    /// toggles, this specific path — Move Tab to New Window — already
    /// self-heals via the natural `switch-page` signal. `spawn_bare_window_
    /// for_tab` leaves `active_idx` at `None` after removing the throwaway
    /// starter tab, so `focus_page`'s `switch_to_index` (`widgets/tab/ops.rs`)
    /// never hits its same-index no-op guard for the arriving tab — meaning
    /// neither toggle's action was ever actually observed to "lie" via THIS
    /// path in the current codebase (the plausible-from-reading-`WindowInit`
    /// diagnosis did not hold up under execution — verify a source-based
    /// theory by running it). The explicit
    /// resync call is kept anyway as defensive, enforced insurance (see its
    /// call site's comment) against a future change to `widgets/tab`'s
    /// index-bookkeeping silently reintroducing the no-op case. This test
    /// therefore currently asserts the END STATE (the property that must
    /// always hold, defended in depth), not that one specific line is what
    /// produces it.
    #[gtktest::test]
    fn move_tab_to_new_window_mirrors_the_tabs_own_toggle_state() {
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.dnd"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let source = crate::window::new_window(&app, "IT", "# One\n\nbody", None);

        // Flip BOTH of the SOURCE tab's toggles ON — disagrees with any fresh
        // window's hardcoded-`false` construction-time default for either.
        let st = state(&source).expect("state registered after new_window");
        st.allow_outside_links.set(true);
        change_action_state(&source, "allow-outside-links", &true.to_variant());
        st.allow_unsafe_images.set(true);
        change_action_state(&source, "show-unsafe-images", &true.to_variant());

        move_tab_to_new_window(&source);

        // The arrival handler's resync runs inside an idle callback (deferred
        // deliberately — see `wire_tab_arrival`'s own comment); pump the
        // default main context until nothing more is immediately pending.
        let ctx = glib::MainContext::default();
        for _ in 0..200 {
            if !ctx.iteration(false) {
                break;
            }
        }

        // The moved tab landed in a brand-new SECOND window.
        let dest = app
            .windows()
            .into_iter()
            .filter_map(|w| w.downcast::<ApplicationWindow>().ok())
            .find(|w| w.as_ptr() != source.as_ptr())
            .expect("move_tab_to_new_window spawned a destination window");

        assert!(
            bool_action_state(&dest, "allow-outside-links", false),
            "the destination window's action must mirror the MOVED TAB's own \
             true value, not the new window's construction-time default"
        );
        assert!(
            bool_action_state(&dest, "show-unsafe-images", false),
            "same mirror requirement for the pre-existing show-unsafe-images \
             toggle"
        );

        dest.destroy();
        source.destroy();
    }

    /// Move Tab to New Window must detach the SOURCE window's format card from the
    /// editor pane it is handing away.
    ///
    /// The card floats over the active tab's editor pane, a child of that pane's
    /// overlay. A tab's pane moves to the destination window whole, so a card left
    /// attached would ride along: the source window's card, wired to the source
    /// window's actions, floating inside another window — while the destination
    /// attaches its OWN card to the same pane. Asserted on the STATE (where the card is
    /// attached), not on any symptom of it.
    ///
    /// **Why this drives `move_tab_to_new_window` DIRECTLY rather than the
    /// `win.move-tab-new-window` action, and why that is not laziness.** The action is
    /// disabled for a window's only tab (TDD 15.4), so driving it can never produce the
    /// state under test: a surviving tab becomes active, `retarget_format_overlay`
    /// fires, and re-attaching pulls the card off the moved pane as a SIDE EFFECT — the
    /// stale attachment never forms, and the check reports "ok" with the fix removed. That was measured on the macOS port, where a check built on the
    /// action passed with `detach_overlay_from` commented out.
    ///
    /// The path that genuinely reaches this state is the **drag-to-desktop pop-out**
    /// (TDD 7.7), which has no single-tab restriction and so can strip a window of its
    /// last tab with nothing left to trigger that incidental rescue. That path does not
    /// call `move_tab_to_new_window` at all — both funnel through
    /// `spawn_window_hosting_tab`, which is where the fix lives and what this test
    /// reaches by the shortest headlessly-drivable route.
    ///
    /// **So do not "modernise" this to drive the action.** It would still pass, and it
    /// would prove nothing.
    ///
    /// Mutation: remove the `detach_overlay_from` call from `spawn_window_hosting_tab`
    /// and this fails on the final assertion.
    #[gtktest::test]
    fn move_tab_to_new_window_detaches_the_source_windows_format_overlay() {
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.dndoverlay"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let source = crate::window::new_window(&app, "IT", "# One\n\nbody", None);

        let st = state(&source).expect("state registered after new_window");
        let moved_editor: gtk::Widget = st.editor.clone().upcast();
        let source_chrome = winstate::chrome(&source).expect("source window chrome");

        // Precondition: the source window's card really is on this editor's pane, so
        // a pass below means "detached", not "was never attached".
        use crate::widgets::floating_card::FloatingCardExt;
        retarget_format_overlay(&st);
        let moved_pane = st.split.editor_overlay();
        assert_eq!(
            source_chrome.format_overlay.anchor().as_ref(),
            Some(&moved_editor),
            "precondition: the source card must start out anchored on the editor that \
             is about to be moved"
        );
        assert_eq!(
            source_chrome.format_overlay.host().as_ref(),
            Some(&moved_pane),
            "precondition: the source card must start out on that editor's pane"
        );

        move_tab_to_new_window(&source);

        let ctx = glib::MainContext::default();
        for _ in 0..200 {
            if !ctx.iteration(false) {
                break;
            }
        }

        assert_ne!(
            source_chrome.format_overlay.host().as_ref(),
            Some(&moved_pane),
            "the SOURCE window's format card is still floating over the pane handed to \
             another window"
        );

        for w in app.windows() {
            w.destroy();
        }
    }

    /// TDD 7.9: the strip glows while a tab hovers anywhere over its window. GTK sets
    /// `:drop(active)` only on the widget owning the target in charge, which is the window
    /// over its body and, measured on GTK 4.22 with real drags, the strip itself over the
    /// strip. The rule has to answer both, and each half of it is asserted. The flags are
    /// set directly here because XTEST cannot drive a real drag (the check that ran one
    /// is tests/MANUAL-TEST.md 7.9).
    ///
    /// Mutation: remove either selector of the rule and its assertion below fails.
    #[gtktest::test]
    fn the_strip_glows_while_a_drop_is_active_on_its_window() {
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.dndglow"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let win = crate::window::new_window(&app, "IT", "# One\n\nbody", None);
        let bar = winstate::chrome(&win)
            .expect("chrome registered after new_window")
            .tabs
            .bar_widget();
        // The app installs this sheet at startup, which a bare window does not run.
        let display = gtk::prelude::WidgetExt::display(&win);
        let provider = gtk::CssProvider::new();
        provider.load_from_data(crate::preview::css());
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        win.present();
        let settle = std::time::Duration::from_millis(300);
        assert!(
            crate::testpump::until_or_for(
                crate::testpump::Clock::Frame,
                std::time::Duration::from_secs(5),
                || bar.is_mapped() && bar.width() > 0,
            ),
            "the strip never mapped"
        );

        // How far the strip's frame leans from blue to yellow, averaged over its pixels.
        let yellowness = |bar: &gtk::Widget| -> f64 {
            let (w, h) = (f64::from(bar.width()), f64::from(bar.height()));
            let snapshot = gtk::Snapshot::new();
            gtk::WidgetPaintable::new(Some(bar)).snapshot(
                snapshot.upcast_ref::<gdk::Snapshot>(),
                w,
                h,
            );
            let node = snapshot
                .to_node()
                .expect("the strip snapshots to something");
            let renderer = gtk::gsk::CairoRenderer::new();
            renderer
                .realize(None::<&gdk::Surface>)
                .expect("the Cairo renderer realizes without a surface");
            let texture = renderer.render_texture(&node, None);
            renderer.unrealize();
            let (tw, th) = (texture.width() as usize, texture.height() as usize);
            let mut data = vec![0u8; tw * th * 4];
            texture.download(&mut data, tw * 4);
            // Cairo ARGB32 on a little-endian host is B, G, R, A.
            let lean: f64 = data
                .chunks_exact(4)
                .map(|px| f64::from(px[2]) - f64::from(px[0]))
                .sum();
            lean / (tw * th) as f64
        };

        crate::testpump::drain_for(crate::testpump::Clock::Frame, settle);
        let idle = yellowness(&bar);

        win.set_state_flags(gtk::StateFlags::DROP_ACTIVE, false);
        crate::testpump::drain_for(crate::testpump::Clock::Frame, settle);
        let hovering = yellowness(&bar);

        win.unset_state_flags(gtk::StateFlags::DROP_ACTIVE);
        crate::testpump::drain_for(crate::testpump::Clock::Frame, settle);
        let left = yellowness(&bar);

        bar.set_state_flags(gtk::StateFlags::DROP_ACTIVE, false);
        crate::testpump::drain_for(crate::testpump::Clock::Frame, settle);
        let on_strip = yellowness(&bar);
        bar.unset_state_flags(gtk::StateFlags::DROP_ACTIVE);
        gtk::style_context_remove_provider_for_display(&display, &provider);

        assert!(
            hovering > idle + 10.0,
            "no glow on the strip with a drop active on the window: {idle} then {hovering}"
        );
        assert!(
            (left - idle).abs() < 1.0,
            "the glow outlived the drag: {idle} then {left}"
        );
        assert!(
            on_strip > idle + 10.0,
            "no glow with a drop active on the strip itself: {idle} then {on_strip}"
        );
    }

    /// TDD 7.6: a tab dropped on another window anywhere off its strip joins that
    /// window, a tab dropped on its own window stays, and a payload naming no tab is
    /// refused. Drives the one drop decision both targets share (`take_dropped_tab`);
    /// that the window-wide target exists is `wire_window_tab_drop`'s, checked by the
    /// count of drop targets on the window.
    ///
    /// Mutation: make `take_dropped_tab` return `false` for a foreign tab and this
    /// fails on the destination count.
    #[gtktest::test]
    fn a_tab_dropped_anywhere_on_another_window_joins_it() {
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.dndwindowdrop"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let source = crate::window::new_window(&app, "IT", "# One\n\nbody", None);
        let dest = crate::window::new_window(&app, "IT", "# Two\n\nbody", None);
        let moving = state(&source).expect("source tab").id;
        let staying = state(&dest).expect("dest tab").id;
        let dest_tabs = winstate::chrome(&dest).expect("dest chrome").tabs.clone();

        let window_targets = gtk::prelude::WidgetExt::observe_controllers(&dest)
            .iter::<glib::Object>()
            .filter_map(Result::ok)
            .filter(|c| c.is::<gtk::DropTarget>())
            .count();
        assert_eq!(window_targets, 1, "the window itself takes a dropped tab");

        assert!(take_dropped_tab(&dest, &dest_tabs, staying));
        assert_eq!(
            winstate::tab_count(&dest),
            1,
            "its own tab stays, nothing added"
        );

        assert!(take_dropped_tab(&dest, &dest_tabs, moving));
        let ctx = glib::MainContext::default();
        for _ in 0..200 {
            if !ctx.iteration(false) {
                break;
            }
        }
        assert_eq!(
            winstate::tab_count(&dest),
            2,
            "the other window's tab joined"
        );
        assert_eq!(dest_tabs.n_pages(), 2, "and is on its strip");
        assert_eq!(winstate::tab_count(&source), 0, "and left its source");

        assert!(!take_dropped_tab(
            &dest,
            &dest_tabs,
            winstate::TabId::from_raw(u64::MAX)
        ));

        for w in app.windows() {
            w.destroy();
        }
    }

    /// **A window being closed takes no dropped tab (TDD 8.20b)**, and takes one again
    /// once the close is called off. Mutation: without `is_on_its_way_out` in
    /// `take_dropped_tab` the first drop is taken.
    #[gtktest::test]
    fn a_closing_window_takes_no_dropped_tab() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = crate::window::testkit::test_app_suffixed("dndclosing");
        let source = crate::window::new_window(&app, "IT", "# One\n", None);
        let dest = crate::window::new_window(&app, "IT", "", None);
        state(&dest)
            .expect("dest tab")
            .editor_buf
            .set_text("typed\n");
        let moving = state(&source).expect("source tab").id;
        let dest_tabs = winstate::chrome(&dest).expect("chrome").tabs.clone();

        dest.close();
        assert!(!take_dropped_tab(&dest, &dest_tabs, moving));
        assert_eq!(winstate::tab_count(&source), 1, "it stays where it was");

        gtk::Window::toplevels()
            .iter::<glib::Object>()
            .filter_map(Result::ok)
            .filter_map(|o| o.downcast::<gtk::MessageDialog>().ok())
            .collect::<Vec<_>>()
            .into_iter()
            .for_each(|d| d.response(gtk::ResponseType::Cancel));
        assert!(take_dropped_tab(&dest, &dest_tabs, moving));
    }

    /// Drain the default main context until it reports nothing pending.
    fn pump() {
        let ctx = glib::MainContext::default();
        for _ in 0..200 {
            if !ctx.iteration(false) {
                break;
            }
        }
    }

    /// Whether this platform can host a drag a test begins itself — only X11 can
    /// (GTK4Rs/AP-377). Win32's `gdk_drag_begin` hands the drag to `DoDragDrop` on the
    /// drag thread, which only a real button release ends, and a drag left there is
    /// still in GDK's DnD queue when later tests destroy their windows: that crashed the
    /// test binary in gdkdrag-win32.c `process_dnd_queue` (measured: 2 of 13 runs, GTK
    /// 4.24.1). On macOS 4.24 all three aborted the pipeline runner's test binary with
    /// "Rust cannot catch foreign exceptions" — an Objective-C exception, inferred to
    /// come from the `NSDraggingSession` that call starts with no mouse event behind it,
    /// since the drag tests that begin no drag pass. The
    /// real drags of tests/MANUAL-TEST.md 7.7w cover Win32.
    fn synthetic_drags_unsupported() -> bool {
        let unsupported = cfg!(any(windows, target_os = "macos"));
        if unsupported {
            println!("SKIPPED [TDD 7.7]: only X11 lets a test begin a drag of its own");
        }
        unsupported
    }

    /// Begin a real platform drag from `window`'s surface and record it as that
    /// window's tab drag, as `connect_drag_begin` does.
    fn begin_tab_drag(window: &ApplicationWindow) -> gdk::Drag {
        let surface = window.surface().expect("a presented window has a surface");
        let pointer = surface
            .display()
            .default_seat()
            .and_then(|s| s.pointer())
            .expect("the test display has a pointer");
        let content = gdk::ContentProvider::for_value(&0u64.to_value());
        let drag = gdk::Drag::begin(
            &surface,
            &pointer,
            &content,
            gdk::DragAction::MOVE,
            0.0,
            0.0,
        )
        .expect("the backend begins a drag");
        track_tab_drag(window, &drag);
        drag
    }

    /// **TDD 7.7, a window whose only tab leaves while its own drag is in flight.** It
    /// stays open, insensitive, until the platform lets go of the drag, and only then
    /// closes. On Win32 a cancelled drag's `drag-end` runs while `DoDragDrop` is still
    /// running, with this window as OLE's capture and drop window, so closing it at the
    /// tab's departure (as the arrival idle used to) destroyed it mid-drag.
    /// Mutation-checked: closing in `retire_or_close` regardless of the drag fails the
    /// "still open" assertion.
    #[gtktest::test]
    fn a_window_emptied_mid_drag_closes_only_once_the_drag_lets_go() {
        if synthetic_drags_unsupported() {
            return;
        }
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.dndretire"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let source = crate::window::new_window(&app, "IT", "# One\n\nbody", None);
        let dest = crate::window::new_window(&app, "IT", "# Two\n\nbody", None);
        source.present();
        pump();
        let moving = state(&source).expect("source tab").id;
        let dest_tabs = winstate::chrome(&dest).expect("dest chrome").tabs.clone();

        let drag = begin_tab_drag(&source);
        assert!(take_dropped_tab(&dest, &dest_tabs, moving));
        pump();
        let open = |w: &ApplicationWindow| app.windows().iter().any(|x| x == w);
        assert_eq!(winstate::tab_count(&source), 0, "the tab left its source");
        assert!(
            open(&source),
            "the emptied source stays open while its drag is live"
        );
        assert!(!source.is_sensitive(), "and is inert meanwhile");

        // A cancelled drag's snap-back animation holds the backend's ref for a few
        // frames, so the release is a wall-clock wait, not one drain.
        drag.drop_done(false);
        drop(drag);
        crate::testpump::until(
            crate::testpump::Clock::Frame,
            "the emptied source to close once its drag lets go",
            || !open(&source),
        );
        assert!(open(&dest), "the destination is untouched");

        for w in app.windows() {
            w.destroy();
        }
    }

    /// TDD 7.7, the drop that LANDED: the window closes on `dnd-finished` even though the
    /// drag object lives on. On X11 the destination display's `current_drop` keeps the
    /// drag alive until the next drag enters a window, so waiting for its finalize left
    /// the emptied source open and tabless for good (seen on the live desktop).
    /// Mutation-checked: without the `dnd-finished` connection the window stays open.
    #[gtktest::test]
    fn a_window_emptied_by_a_landed_drop_closes_while_the_drag_lives_on() {
        if synthetic_drags_unsupported() {
            return;
        }
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.dndfinished"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let source = crate::window::new_window(&app, "IT", "# One\n\nbody", None);
        let dest = crate::window::new_window(&app, "IT", "# Two\n\nbody", None);
        source.present();
        pump();
        let moving = state(&source).expect("source tab").id;
        let dest_tabs = winstate::chrome(&dest).expect("dest chrome").tabs.clone();

        // Held for the whole test, as `current_drop` holds it.
        let drag = begin_tab_drag(&source);
        assert!(take_dropped_tab(&dest, &dest_tabs, moving));
        pump();
        let open = |w: &ApplicationWindow| app.windows().iter().any(|x| x == w);
        assert!(open(&source), "precondition: the source waits out its drag");

        drag.emit_by_name::<()>("dnd-finished", &[]);
        pump();
        assert!(!open(&source), "the landed drop closes the emptied source");

        drag.drop_done(true);
        drop(drag);
        for w in app.windows() {
            w.destroy();
        }
    }

    /// TDD 7.7's other half: a tab that reaches a retiring window before its drag lets
    /// go — a new document opened into it, say — gives the window back, and the drag's
    /// release does not close it over that tab.
    #[gtktest::test]
    fn a_tab_reaching_a_retiring_window_keeps_it() {
        if synthetic_drags_unsupported() {
            return;
        }
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.dndunretire"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        let source = crate::window::new_window(&app, "IT", "# One\n\nbody", None);
        let dest = crate::window::new_window(&app, "IT", "# Two\n\nbody", None);
        source.present();
        pump();
        let moving = state(&source).expect("source tab").id;
        let dest_tabs = winstate::chrome(&dest).expect("dest chrome").tabs.clone();

        let drag = begin_tab_drag(&source);
        assert!(take_dropped_tab(&dest, &dest_tabs, moving));
        pump();
        assert!(
            !source.is_sensitive(),
            "precondition: the source is retiring"
        );

        crate::window::create_tab_in_window(&source, "# New\n", None, false, false)
            .expect("a tab opens into the retiring window");
        pump();
        assert!(
            source.is_sensitive(),
            "the arriving tab gives the window back"
        );

        // Ended by `dnd-finished`: the end a landed drop reports.
        drag.emit_by_name::<()>("dnd-finished", &[]);
        pump();
        let open = app.windows().iter().any(|x| x == &source);
        assert!(open, "the drag's release leaves a window that has a tab");
        assert!(source.is_sensitive());

        for w in app.windows() {
            w.destroy();
        }
    }
}

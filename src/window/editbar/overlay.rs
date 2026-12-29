//! The single per-window caret/selection formatting overlay (GTK4Rs/AP-106): built once per
//! window ([`build_format_overlay`]), pointed at the selection and coalesced/hidden by
//! the active tab's editor signals ([`wire_editor_format_overlay`]).

use super::super::*;
use crate::saferizer::{pin_above, Viewport, ViewportRect};
use crate::widgets::floating_card::{FloatingCard, FloatingCardExt};

/// Point the caret overlay at the horizontal *midpoint* of the current selection
/// so the popover (and its down arrow, which centers on the pointing-to rect)
/// sits centered above the selection.  Goes iter → rect (`iter_location`, buffer
/// coords) → `buffer_to_window_coords(Widget, …)` → `set_pointing_to`; never a
/// position→iter hit-test, so it sidesteps GTK4Rs/AP-15.  `Widget` (not `Text`) coords
/// because `set_pointing_to` is parent-relative and the popover is parented to the
/// whole textview.
/// Returns whether a valid on-screen anchor was set (so the caller can decide to
/// `popup` vs `popdown`).
fn point_format_overlay(editor: &sourceview::View, pop: &FloatingCard) -> bool {
    let Some((start, end)) = editor.buffer().selection_bounds() else {
        return false;
    };
    let r0 = editor.iter_location(&start);
    let r1 = editor.iter_location(&end);
    let (x0, y0) = editor.buffer_to_window_coords(gtk::TextWindowType::Widget, r0.x(), r0.y());
    let (x1, _y1) = editor.buffer_to_window_coords(gtk::TextWindowType::Widget, r1.x(), r1.y());
    // GUARD (GTK4Rs/AP-26): a selection scrolled OUTSIDE the visible viewport — a find match
    // selected before its scroll-into-view lands — has an off-widget Widget-coord y,
    // negative above the top or past the height below the bottom. Pointing a GtkPopover
    // at an off-widget rect makes GTK allocate the popover content a NEGATIVE height and
    // trips `gdk_monitor_get_geometry` (no valid on-screen placement → null monitor).
    //
    // The x is gated too, and this editor is why (QA round 5, H-1): it is `WrapMode::Word`,
    // so a long unbroken token overflows horizontally and this very midpoint measured
    // 18002 in a 600 px view — off-viewport on x while perfectly on-viewport on y, which
    // the y-only guard waved through into the same GDK assertion.
    //
    // Guard, clamp and caret-sliver rect all come from `saferizer::ViewportRect` +
    // `pin_above` rather than being re-derived here. They were re-derived here, correctly,
    // and that is the problem a seam solves: the same eight lines existed in three places,
    // and only one of the three was the copy anyone maintained.
    let line_h = r0.height().max(1);
    let Some(vr) = ViewportRect::at(Viewport::of(editor), (x0 + x1) / 2, y0, line_h) else {
        return false;
    };
    pin_above(pop, &vr);
    true
}

/// Coalesced show / reposition / hide of the caret overlay.  `mark-set` fires on
/// every step of a drag-select, so updates are debounced through one replaceable
/// ~40 ms timer rather than popping up synchronously per event.
fn schedule_format_overlay(window: &ApplicationWindow) {
    let Some(st) = state(window) else { return };
    let chrome = st.chrome();
    if let Some(id) = chrome.format_overlay_timer.borrow_mut().take() {
        id.remove();
    }
    let id = gtk::glib::timeout_add_local_once(
        std::time::Duration::from_millis(40),
        gtk::glib::clone!(
            #[weak(rename_to = w)]
            window,
            move || {
                let Some(st) = state(&w) else { return };
                let chrome = st.chrome();
                chrome.format_overlay_timer.replace(None);
                // Only over a live selection in an editable mode; never in read-only
                // preview; and only when the selection is actually on-screen (an off-screen
                // anchor breaks GtkPopover sizing — see point_format_overlay).
                //
                // CRASH GATE (GTK4Rs/AP-128/GTK4Rs/AP-128, kin to the preview RISK-1 fix): the overlay is
                // `set_parent`'d to `st.editor`, so `popup()` realizes its surface against
                // the editor's. If the editor is unrealized (mid mode-/tab-switch reparent,
                // or a torn-down zombie held alive by a co-pending ref) that parent surface
                // is NULL → GDK_IS_SURFACE assert → SIGSEGV. The `point_format_overlay`
                // zero-height guard is NOT enough on its own: an unrealized-but-not-finalized
                // editor RETAINS its last allocation, so `editor.height()` can be nonzero and
                // the on-viewport check passes — a geometry gate is not a realize gate. Gate
                // on realize explicitly; an unrealized editor takes the safe popdown branch.
                if st.editor.is_realized()
                    && st.editor_buf.has_selection()
                    && current_mode(&w) != ViewMode::Preview
                    && point_format_overlay(&st.editor, &chrome.format_overlay)
                {
                    chrome.format_overlay.popup();
                } else {
                    chrome.format_overlay.popdown();
                }
            }
        ),
    );
    chrome.format_overlay_timer.replace(Some(id));
}

/// Build the ONE caret formatting overlay for a window (GTK4Rs/AP-106).  A non-autohide
/// popover (so the editor keeps focus and the selection highlight stays vivid),
/// holding the shared format bar (Bold … HR, Link/Image/Table + the H1–H6 heading
/// `GtkMenuButton`).  Returns the popover and its Insert Link/Image buttons for
/// storage in `WindowChrome`.
///
/// Created UNPARENTED; `window/tabs/retarget_format_overlay` parents it to the
/// active tab's editor and re-parents it on every tab switch (the coordinate math
/// in `point_format_overlay` is parent-relative, so it must be parented to the
/// editor it points at; the focus gate already treats "focus inside the editor
/// subtree" as still-editing, and the overlay buttons never grab focus).
///
/// WHY one per window (GTK4Rs/AP-106, researcher-confirmed vs GTK 4.6.9): the
/// bar holds a `GtkMenuButton` (the H1–H6 heading menu). `set_menu_model` builds
/// the whole `GtkPopoverMenu` eagerly — a `GtkModelButton` per item, each with an
/// accelerator label + a managed `GtkShortcutController`. When the overlay is
/// parented into the (mapped) window tree those accel/menu labels lay out and each
/// resolves a font (pango → fontconfig `FcFontSetSort`, costly on a cold cache).
/// A per-tab overlay did ~N×6 such resolutions across N tabs (a multi-second freeze,
/// only *amortised* by lazy parenting); one overlay per window does 6, once, ever —
/// O(1). Re-parenting the already-built popover on a later tab switch does not
/// rebuild its menu, so it stays cheap.
pub(crate) fn build_format_overlay() -> (FloatingCard, Vec<(FmtInsertKind, gtk::Button)>) {
    let (bar, _heading, edit_btns) = build_format_bar();
    let pop = FloatingCard::new();
    pop.set_child(Some(&bar));
    pop.add_css_class("format-overlay");
    (pop, edit_btns)
}

/// The `ApplicationWindow` currently hosting `editor`, resolved from its live
/// widget-tree root at call time — NOT a captured weak ref. A tab moved to a new
/// window (Move Tab to New Window / cross-window drag) reuses its editor but
/// re-parents it under the destination window; the editor's overlay-driving
/// handlers must then drive THAT window's shared overlay, not the one they were
/// wired in. Same self-healing tactic the split scroll-sync (`scrollsync.rs`) and
/// outline-nav spy (`outline_nav.rs`) use: resolve the host window at emission time
/// via the shared `host_window` helper (`window::host_window`, defined in
/// `tabs/lifecycle.rs`), never a captured weak ref (GTK4Rs/AP-52).
fn editor_host_window(editor: &sourceview::View) -> Option<ApplicationWindow> {
    // Typed adapter over the shared root-walk (QA L-3) — kept for the
    // `.and_then(editor_host_window)` fn-reference sites below.
    crate::window::host_window(editor)
}

/// Wire ONE tab's editor to drive its window's shared caret overlay (GTK4Rs/AP-106):
/// show/reposition/hide on its buffer's cursor & selection changes, hide on its own
/// scroll, dismiss on Escape.  Cheap per-tab signal connections only — the expensive
/// popover + heading-menu build lives in [`build_format_overlay`], done once per
/// window.
///
/// Each handler resolves the host window from the EDITOR's live tree root at emission
/// time (`editor_host_window`), never a captured window ref: a tab moved to another
/// window reuses this editor but re-parents it under the destination window, and a
/// captured ref would keep driving the SOURCE window's overlay — so the moved tab's
/// editor pane would show no overlay in its new window (GTK4Rs/AP-52).
pub(crate) fn wire_editor_format_overlay(editor: &sourceview::View) {
    // Show / reposition / hide on cursor or selection changes (insert &
    // selection_bound marks), coalesced by schedule_format_overlay.
    editor.buffer().connect_mark_set(gtk::glib::clone!(
        #[weak(rename_to = ed)]
        editor,
        move |_buf, _iter, mark| {
            let name = mark.name();
            if name.as_deref() == Some("insert") || name.as_deref() == Some("selection_bound") {
                if let Some(w) = editor_host_window(&ed) {
                    schedule_format_overlay(&w);
                }
            }
        }
    ));

    // Resuming typing REPLACES the selection, but a text edit moves the insert/
    // selection_bound marks by gravity — it does NOT emit `mark-set` (that fires only on
    // an *explicit* cursor move), so the mark-set scheduler never runs and the overlay
    // lingers over collapsed text. The `has-selection` property flips reliably
    // on any selection change; re-run the (coalesced) scheduler, which pops the overlay
    // DOWN once the selection is gone — yet keeps it UP across a format-apply (which
    // momentarily clears then re-selects) because the scheduler re-evaluates the final
    // state rather than dismissing eagerly.
    editor.buffer().connect_notify_local(
        Some("has-selection"),
        gtk::glib::clone!(
            #[weak(rename_to = ed)]
            editor,
            move |_buf, _| {
                if let Some(w) = editor_host_window(&ed) {
                    schedule_format_overlay(&w);
                }
            }
        ),
    );

    // Hide on scroll — the pointing-to rect is in widget coords and goes stale.
    //
    // But only on a scroll that MOVES the text. A wheel step is fractional (GTK's
    // `pow(page_size, 2/3)`, e.g. 83.28 px), and the text view paints at the truncated
    // value. The next time the view is allocated, `gtk_text_view_set_vadjustment_values`
    // writes that truncated value back (416.40 → 416): a `value-changed` that moves
    // nothing. When this overlay was a popover parented to the editor, showing it was
    // that allocation, so hiding on every `value-changed` closed it in the frame it
    // opened: the first selection after a wheel scroll showed no overlay. The floating
    // card no longer re-allocates the editor, but anything that does while the card is
    // up writes the same value back to this handler.
    //
    // Nor does a reflow: a window resize that re-wraps the lines above the viewport moves
    // the value to keep the top line where it was, and hiding on that closed the bar on
    // every resize. So the test is the text at the top, `PaintedTop`, as the
    // preview's Annotate pop-up does.
    if let Some(vadj) = editor.vadjustment() {
        use crate::saferizer::viewport::PaintedTop;
        let painted = std::cell::Cell::new(PaintedTop::at(editor, vadj.value()));
        vadj.connect_value_changed(gtk::glib::clone!(
            #[weak(rename_to = ed)]
            editor,
            move |adj| {
                let top = PaintedTop::at(&ed, adj.value());
                if painted.replace(top) == top {
                    return;
                }
                if let Some(st) = editor_host_window(&ed).and_then(|w| state(&w)) {
                    st.chrome().format_overlay.popdown();
                }
            }
        ));
    }

    // A reflow still moves the selection, so a width change re-places a bar that is up
    // over where the selection now is, flipping it below when there is no room above
    // (TDD 17.64). Only one that is up: a bar the reader dismissed stays down.
    if let Some(hadj) = editor.hadjustment() {
        hadj.connect_notify_local(
            Some("page-size"),
            gtk::glib::clone!(
                #[weak(rename_to = ed)]
                editor,
                move |_, _| {
                    let Some(w) = editor_host_window(&ed) else {
                        return;
                    };
                    if state(&w).is_some_and(|st| st.chrome().format_overlay.is_visible()) {
                        schedule_format_overlay(&w);
                    }
                }
            ),
        );
    }

    // Escape dismisses it (a non-autohide popover has no automatic Escape).
    let key = gtk::EventControllerKey::new();
    key.connect_key_pressed(gtk::glib::clone!(
        #[weak(rename_to = ed)]
        editor,
        #[upgrade_or]
        gtk::glib::Propagation::Proceed,
        move |_, keyval, _code, _mods| {
            if keyval == gtk::gdk::Key::Escape {
                if let Some(st) = editor_host_window(&ed).and_then(|w| state(&w)) {
                    if st.chrome().format_overlay.is_visible() {
                        st.chrome().format_overlay.popdown();
                        st.editor.grab_focus();
                        return gtk::glib::Propagation::Stop;
                    }
                }
            }
            gtk::glib::Propagation::Proceed
        }
    ));
    editor.add_controller(key);
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::testpump::{drain_for, until, until_or_for, Clock};
    use crate::window::testkit::test_app_suffixed;
    use std::time::Duration;

    /// A wheel scroll leaves the editor's vadjustment at a fraction, and the editor's next
    /// allocation writes the truncated value back: a `value-changed` that moves no text. The scroll-hide must not take it for a scroll,
    /// or the first selection after a wheel scroll shows no overlay (the operator's
    /// report: split view, wheel, double-click a word, no overlay; a second try works).
    ///
    /// The fraction is planted with a plain adjustment write rather than a wheel event
    /// (`#[gtktest::test]` cannot synthesise one), and asserted still present just before
    /// the selection, so the test cannot pass on a value an earlier frame already snapped.
    /// The allocation is planted as well, once the overlay is open, and on GTK 4.6 the
    /// test asserts the write-back happened. Mutation check: hiding on every
    /// `value-changed` (dropping the `PaintedTop` early return) fails here.
    #[gtktest::test]
    fn the_first_selection_after_a_fractional_scroll_keeps_its_overlay() {
        for mode in ["split", "edit"] {
            let app = test_app_suffixed(&format!("fmtoverlay-fracscroll-{mode}"));
            let mut md = String::new();
            for n in 1..=300 {
                md.push_str(&format!("Line {n} has alpha beta gamma words.\n\n"));
            }
            let win = new_window(&app, "IT-fmtoverlay-scroll", &md, None);
            win.set_default_size(900, 600);
            change_action_state(&win, "view-mode", &mode.to_variant());
            win.present();
            let st = state(&win).expect("tab state");
            let vadj = st.editor.vadjustment().expect("editor vadjustment");
            until(
                Clock::Frame,
                "the editor to map with a scroll range",
                || {
                    st.editor.is_mapped()
                        && vadj.page_size() > 0.0
                        && vadj.upper() > vadj.page_size() + 400.0
                },
            );
            GtkWindowExt::set_focus(&win, None::<&gtk::Widget>);
            st.editor.grab_focus();
            drain_for(Clock::Frame, Duration::from_millis(300));

            // Where five wheel steps left it in the live reproduction.
            crate::saferizer::scrollpos::jump(&vadj, 416.401_609_200_426_4);
            drain_for(Clock::Frame, Duration::from_millis(300));
            // The precondition: the editor must still hold the fractional value when the
            // word is selected, or nothing below is tested. GTK 4.24 (macOS Homebrew)
            // snaps the planted value to a whole pixel before the selection, so the case
            // this guards cannot be set up there; say so rather than pass vacuously.
            if vadj.value().fract() == 0.0 {
                support::testsymlink::skipped(
                    "TDD 10.8 fractional scroll",
                    &format!(
                        "[{mode}] this GTK snapped the planted fractional scroll value to {} \
                         before the selection, so the case cannot be set up",
                        vadj.value()
                    ),
                );
                // The same settle the passing path ends with: an immediate destroy left
                // this window's pending timers to fire into whichever test ran next.
                drain_for(Clock::Frame, Duration::from_millis(600));
                win.destroy();
                continue;
            }

            // A word a few lines below the viewport's top: on screen, clear of the edges.
            let mut a = crate::saferizer::viewport::ViewportTopIter::of(&st.editor);
            a.forward_lines(4);
            let mut b = a;
            b.forward_word_end();
            st.editor_buf.select_range(&a, &b);

            let chrome = crate::winstate::chrome(&win).expect("chrome");
            until(Clock::Frame, "the format overlay to open", || {
                chrome.format_overlay.is_visible()
            });
            // Plant the write-back: a fresh allocation of the editor, which is what writes
            // the truncated value back. Opening the overlay used to be that allocation,
            // when it was a popover parented to the editor; the floating card sits beside
            // the editor's scroller in the pane's overlay and does not re-allocate the
            // editor, so the test asks for the allocation itself. Anything else that
            // re-allocates the editor while the card is up delivers the same write-back to
            // the same handler.
            st.editor.queue_resize();
            drain_for(Clock::Frame, Duration::from_millis(400));
            assert!(
                chrome.format_overlay.is_visible(),
                "[{mode}] the overlay closed on the first selection after a fractional scroll"
            );
            if vadj.value().fract() != 0.0 {
                assert!(
                    !crate::saferizer::viewport::truncated_writeback_measured(),
                    "[{mode}] precondition: GTK 4.6 writes the truncated scroll value back on \
                     the editor's allocation, and it still reads {}, so the guard was not \
                     exercised",
                    vadj.value()
                );
                support::testsymlink::skipped(
                    "TDD 10.8 truncated write-back",
                    "this GTK left the fractional scroll value in place when the editor was \
                     re-allocated, so the write-back the fix guards against did not happen",
                );
            }

            chrome.format_overlay.popdown();
            drain_for(Clock::Frame, Duration::from_millis(600));
            win.destroy();
        }
    }

    /// **A resize that re-wraps the editor keeps the formatting bar up, pointing at where
    /// the selection now is (TDD 17.64).** Widening the window shortens the wrapped lines
    /// above the viewport, so the editor moves its scroll value to keep the target
    /// paragraph at the top, and the selected word moves up from its third line. The
    /// scroll-hide took that value change for a scroll and closed the bar, and
    /// nothing re-pinned it, so a bar left up pointed where the word was.
    ///
    /// Mutation: comparing the scroll value rather than `PaintedTop` in the scroll-hide
    /// closes the bar here; dropping the `page-size` hook leaves it pointing at the old
    /// line.
    #[gtktest::test]
    fn a_resize_that_moves_the_word_up_re_pins_the_formatting_bar() {
        let app = test_app_suffixed("fmtoverlay-resize-reflow");
        let mut md = String::new();
        for i in 0..40 {
            md.push_str(&format!(
                "Lead paragraph {i} with enough words in it to wrap onto a second line when \
                 narrow.\n\n"
            ));
        }
        md.push_str(
            "Target alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi \
             omicron pi rho sigma tau upsilon phi chi psi omega.\n\n",
        );
        for i in 0..40 {
            md.push_str(&format!("Trail paragraph {i}.\n\n"));
        }
        // At the test's own size, not the default: one as wide as the screen opens
        // maximized on macOS and never narrows (see the helper).
        let win =
            crate::window::testkit::new_window_sized(&app, "IT-fmtoverlay-resize", &md, 1000, 400);
        change_action_state(&win, "view-mode", &"edit".to_variant());
        win.present();
        let st = state(&win).expect("tab state");
        let vadj = st.editor.vadjustment().expect("editor vadjustment");
        until(
            Clock::Frame,
            "the editor to map with a scroll range",
            || st.editor.is_mapped() && vadj.upper() > vadj.page_size() + 400.0,
        );
        // Narrowed once mapped: a new window opens at its remembered size, whatever
        // default is asked for before it is shown.
        // Asked again until it lands: GDK-Win32 holds a resize to the minimum the
        // window had BEFORE its toolbar re-wrapped, and that floor only falls once
        // the narrower layout is measured, so one ask from far wider stops short.
        until(Clock::Frame, "the window to narrow", || {
            if win.width() > 420 {
                crate::window::testkit::resize_mapped_window(&win, 420, 400);
            }
            win.width() <= 420
        });
        drain_for(Clock::Frame, Duration::from_millis(300));
        st.editor.grab_focus();

        // The target paragraph at the top, and a word on its third line selected.
        let buf = &st.editor_buf;
        let (target, _) = buf
            .start_iter()
            .forward_search("Target alpha", gtk::TextSearchFlags::empty(), None)
            .expect("the target paragraph");
        let target = target.offset();
        let top = st.editor.iter_location(&buf.iter_at_offset(target)).y();
        crate::saferizer::scrollpos::jump(&vadj, f64::from(top));
        drain_for(Clock::Frame, Duration::from_millis(300));
        let mut word = buf.iter_at_offset(target);
        st.editor.forward_display_line(&mut word);
        st.editor.forward_display_line(&mut word);
        let mut word_end = word;
        word_end.forward_word_end();
        buf.select_range(&word, &word_end);
        let chrome = crate::winstate::chrome(&win).expect("chrome");
        until(Clock::Frame, "the formatting bar to open", || {
            chrome.format_overlay.is_visible()
        });
        drain_for(Clock::Frame, Duration::from_millis(300));
        let word_y = || {
            let loc = st.editor.iter_location(&word);
            st.editor
                .buffer_to_window_coords(gtk::TextWindowType::Widget, loc.x(), loc.y())
                .1
        };
        let (y_before, value_before) = (word_y(), vadj.value());
        // Counted, not sampled: the re-pin re-opens a bar the scroll-hide closed, so a
        // look at the end would miss the close the reader saw.
        let closes = std::rc::Rc::new(std::cell::Cell::new(0));
        let counting = chrome.format_overlay.connect_closed({
            let closes = closes.clone();
            move |_| closes.set(closes.get() + 1)
        });

        crate::window::testkit::resize_mapped_window(&win, 1000, 400);
        until(Clock::Frame, "the window to widen", || win.width() >= 1000);
        // The editor re-measures the lines above the viewport in idle passes, moving the
        // scroll value after the word has already moved, so wait for both to settle.
        let settled = crate::testpump::until_stable(
            Clock::Frame,
            Duration::from_secs(5),
            Duration::from_millis(300),
            || (vadj.value(), word_y()),
        );
        assert!(
            settled.converged,
            "the editor never settled after the resize"
        );
        let re_pinned = until_or_for(Clock::Frame, Duration::from_secs(2), || {
            chrome.format_overlay.is_visible()
                && chrome
                    .format_overlay
                    .pointing_to()
                    .is_some_and(|r| r.y() == word_y())
        });
        assert!(
            word_y() < y_before && vadj.value() != value_before,
            "precondition: the resize must move the word up and the scroll value with it, or \
             nothing is tested: word y {y_before} -> {}, value {value_before} -> {}",
            word_y(),
            vadj.value()
        );
        chrome.format_overlay.disconnect(counting);
        assert_eq!(
            closes.get(),
            0,
            "the resize closed the formatting bar: the scroll-hide took the reflow's \
             scroll-value change for a scroll"
        );
        assert!(
            re_pinned,
            "the formatting bar still points where the word was: {:?}, word now at y {}",
            chrome.format_overlay.pointing_to(),
            word_y()
        );
        chrome.format_overlay.popdown();
        drain_for(Clock::Frame, Duration::from_millis(600));
        win.destroy();
    }
}

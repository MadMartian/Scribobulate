//! Two reading-position failures that share one mechanism: the preview is rebuilt (its
//! buffer emptied and refilled in place, or its whole widget replaced) while a scroll is
//! still travelling toward the reader's place, and a second writer then lands over it.
//!
//! * **TDD 2.26h, a toggle at the document's end.** The full re-render a refused
//!   disclosure splice falls back to deletes the whole buffer, which drags every mark —
//!   including the `scrib-outline-target` mark an outline jump parked its scroll on — to
//!   offset 0. The restore after the refill must own that parked scroll, and carry the
//!   view the whole way despite unvalidated heights.
//! * **TDD 7.15, a reload during a narrowing drag.** The reload's progressive restore is
//!   still travelling when a narrowing allocation's re-anchor starts a second writer,
//!   aimed at whatever line the transiently clamped viewport happens to read.
//!
//! What is asserted is what the reader sees, except where a case says it asserts a state.
//! The 7.15 case reproduces and is mutation-checked. **The 2.26h cases do not reproduce a
//! failure on the headless stack** (GTK 4.6.9, Xvfb: the warm line restore this replaced
//! also landed, at every jump timing and document size tried), so the end-to-end case is a
//! guard on the property, not a discriminator, and says so; the eviction itself is pinned
//! as a state.

use super::*;
use crate::testpump::{drain_for, until, until_stable, Clock};
use std::time::Duration;

/// Sections in the fixture: enough that the layout is still validating when the event
/// under test lands.
const SECTIONS: usize = 1500;

/// A document of [`SECTIONS`] headed sections ending in a one-line disclosure whose body
/// is literal text inside its opening raw-HTML block, which the fold splice refuses — so
/// toggling it takes the full re-render.
fn document() -> String {
    let mut s = String::from("# Long doc\n\n");
    for n in 1..=SECTIONS {
        s.push_str(&format!(
            "## Section {n:04}\n\nParagraph for section {n}, long enough to wrap onto a second \
             display row in a pane of ordinary width, so that line heights differ from a bare \
             line count. Paragraph for section {n}, long enough to wrap onto a second display \
             row.\n\n"
        ));
    }
    s.push_str(
        "## The end\n\n<details><summary>Compact tail</summary>Compact tail body.</details>\n",
    );
    s
}

fn open(suffix: &str, doc: &str) -> ApplicationWindow {
    let app = crate::window::testkit::test_app_suffixed(suffix);
    // At the test's own size, not the default: one as wide as the screen opens maximized
    // on macOS and the narrowing drag never takes (see the helper).
    let window = crate::window::testkit::new_window_sized(&app, "IT", doc, 1000, 700);
    window.present();
    until(Clock::Idle, "the window to map", || window.is_mapped());
    window.change_action_state("view-mode", &"preview".to_variant());
    drain_for(Clock::Frame, Duration::from_millis(300));
    window
}

fn preview_view(window: &ApplicationWindow) -> crate::codeview::CodePreviewView {
    state(window)
        .expect("tab")
        .split
        .preview_scroller()
        .and_then(|sw| sw.child())
        .and_then(|c| c.downcast::<crate::codeview::CodePreviewView>().ok())
        .expect("a preview view")
}

fn top_line(window: &ApplicationWindow) -> i32 {
    crate::saferizer::viewport::ViewportTopIter::of(&preview_view(window)).line()
}

/// The preview's adjustment value and its maximum, once both have stopped moving.
fn settled_value(window: &ApplicationWindow) -> (f64, f64) {
    let s = until_stable(
        Clock::Frame,
        Duration::from_secs(20),
        Duration::from_millis(1000),
        || {
            let vadj = preview_view(window)
                .vadjustment()
                .expect("the view is in a scroller");
            (
                vadj.value().round() as i64,
                (vadj.upper() - vadj.page_size()).round() as i64,
            )
        },
    );
    assert!(s.converged, "the preview never settled");
    let (value, max) = s.value.expect("sampled at least once");
    (value as f64, max as f64)
}

/// **TDD 2.26h, as the reader sees it.** A reader who jumped to the end through the
/// outline and then toggles the disclosure there is still at the end afterwards.
///
/// A guard on the property, not a discriminator: it also holds with the warm line restore
/// (`PreviewState::Warm`), which is what 2.26h's re-render used before — see the module
/// doc. The eviction that the refilled restore adds is pinned by
/// [`a_refilled_restore_takes_over_the_outline_jumps_parked_scroll`].
#[gtktest::test]
fn a_toggle_after_an_outline_jump_to_the_end_keeps_the_reader_at_the_end() {
    let _teardown = crate::window::testkit::Teardown::new();
    let doc = document();
    let window = open("refill_scroll.toggle_at_end", &doc);
    let st = state(&window).expect("tab");

    // The outline's own route to the last heading.
    crate::window::panescroll::preview_to_heading(&st, SECTIONS + 1);
    let (before, max) = settled_value(&window);
    assert!(
        max > 10_000.0 && before >= max - 2.0,
        "precondition: the jump reached the end (value {before} of {max})"
    );
    let line_before = top_line(&window);
    let generation_before = crate::farscroll::render_generation(&preview_view(&window).buffer());

    // What a refused splice falls back to.
    rerender_preview_in_place(&window, ViewMode::Preview, RenderShape::ChangedContent);
    // The rebuild retires every navigation still aimed at the discarded render
    // (`farscroll::scroll_to_mark_when_ready`'s re-issue reads this).
    // Mutation-checked: dropping `note_buffer_rebuilt` from `reset_buffer_for_render`.
    assert!(
        crate::farscroll::render_generation(&preview_view(&window).buffer()) > generation_before,
        "the in-place re-render did not advance the buffer's render generation"
    );
    let (after, max_after) = settled_value(&window);
    let line_after = top_line(&window);
    // A line-anchored restore lands the reader's top line at the top edge, which can be
    // a partial line short of the very end.
    assert!(
        after >= max_after - 400.0 && (line_after - line_before).abs() <= 1,
        "the toggle's re-render moved the reader from line {line_before} to {line_after} \
         (value {after} of {max_after})"
    );
}

/// **TDD 2.26i.** A toggle the splice refuses rebuilds the pane, and the summary line the
/// reader clicked is where it was on the screen afterwards, opening and closing, with the
/// viewport's top edge part-way down a line.
///
/// Mutation-checked: `rerender_preview_in_place` in place of `rerender_after_toggle` moves
/// the line by the depth the top edge was into its paragraph.
#[gtktest::test]
fn a_refused_toggle_leaves_the_clicked_line_where_it_was() {
    let _teardown = crate::window::testkit::Teardown::new();
    let paragraph = "Words enough to wrap onto a second and a third display row in a pane of \
                     ordinary width, so that the top edge can sit inside the paragraph. "
        .repeat(3);
    let mut doc = String::from("# Refused\n\n");
    for n in 0..40 {
        doc.push_str(&format!("{n}. {paragraph}\n\n"));
    }
    doc.push_str("<details><summary>Compact</summary>Compact body.</details>\n\n");
    for _ in 0..40 {
        doc.push_str(&format!("{paragraph}\n\n"));
    }
    let window = open("refill_scroll.refused", &doc);
    let view = preview_view(&window);
    let summary_y = || {
        let found = view
            .buffer()
            .start_iter()
            .forward_search("Compact", gtk::TextSearchFlags::empty(), None)
            .expect("the summary");
        view.line_yrange(&found.0).0 - view.visible_rect().y()
    };
    settled_value(&window);
    let vadj = view.vadjustment().expect("a scroller");
    let y = summary_y() + view.visible_rect().y();
    for above in [300, 317, 333, 351] {
        crate::saferizer::scrollpos::jump(&vadj, f64::from(y - above));
        settled_value(&window);
        for toggled in ["one way", "and back"] {
            let before = summary_y();
            let generation = view.render_generation();
            let toggle = crate::preview::scrib_render_data(&view)
                .expect("render data")
                .borrow()
                .disclosure_lines[0]
                .1
                .clone();
            toggle.set_active(!toggle.is_active());
            until(Clock::Idle, "the toggle to land", || {
                view.render_generation() != generation
            });
            settled_value(&window);
            assert!(
                (summary_y() - before).abs() <= 1,
                "{above} px down, {toggled}: the line moved from {before} to {}",
                summary_y()
            );
        }
    }
}

/// **TDD 2.26i.** GTK moves the page itself while it measures a refilled document, and a
/// scroll it parked earlier can move it later still (up to 61 px on macOS). A toggle's
/// restore undoes such a move at once, so it is never painted, and gives the page up to a
/// reader who scrolls or a navigation.
///
/// The move is made here by hand: this GTK does not make it. Mutation: `Until::Placed` in
/// `restore_refilled_preview_to_line` fails the first case; dropping either check from
/// `viewport_was_taken` fails the second or the third.
#[gtktest::test]
fn a_page_moved_after_a_refused_toggle_is_put_back_unless_the_reader_moved_it() {
    use gtk::subclass::prelude::*;
    let _teardown = crate::window::testkit::Teardown::new();
    let mut doc = String::from("# Refused\n\n");
    for n in 0..60 {
        doc.push_str(&format!("Paragraph {n}.\n\n"));
    }
    doc.push_str("<details><summary>Compact</summary>Compact body.</details>\n\n");
    for n in 60..120 {
        doc.push_str(&format!("Paragraph {n}.\n\n"));
    }
    let window = open("refill_scroll.nudged", &doc);
    let view = preview_view(&window);
    settled_value(&window);
    let vadj = view.vadjustment().expect("a scroller");
    let start = 700.0;
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum By {
        Gtk,
        Reader,
        Navigation,
    }
    for by in [By::Gtk, By::Reader, By::Navigation] {
        crate::saferizer::scrollpos::jump(&vadj, start);
        settled_value(&window);
        let generation = view.render_generation();
        let toggle = crate::preview::scrib_render_data(&view)
            .expect("render data")
            .borrow()
            .disclosure_lines[0]
            .1
            .clone();
        toggle.set_active(!toggle.is_active());
        until(Clock::Idle, "the toggle to land", || {
            view.render_generation() != generation
        });
        until(Clock::Frame, "the restore to place the line", || {
            vadj.value() == start
        });
        // Past the restore's own scroll to the line's start, which waits for the layout.
        drain_for(Clock::Frame, Duration::from_millis(60));
        assert!(
            crate::preview::far_restore_in_flight(&view).is_some(),
            "the restore still holds the page (precondition)"
        );
        match by {
            By::Gtk => {}
            By::Reader => view.imp().user_scrolling.set(true),
            By::Navigation => {
                view.set_reading_target(crate::preview::lineanchor::LineAnchor::line_start(5))
            }
        }
        // The reader's stays inside the top line: further, the line they reached says it.
        let moved = start - if by == By::Reader { 5.0 } else { 47.0 };
        crate::saferizer::scrollpos::jump(&vadj, moved);
        let expected = if by == By::Gtk { start } else { moved };
        assert_eq!(vadj.value(), expected, "at once, moved by {by:?}");
        let (after, _) = settled_value(&window);
        assert_eq!(after, expected, "in the end, moved by {by:?}");
        assert!(
            crate::preview::far_restore_in_flight(&view).is_none(),
            "the restore let go"
        );
    }
}

/// **TDD 2.26h, the eviction, as a state.** GTK parks a scroll it cannot honour yet on the
/// mark it was aimed at, and the whole-buffer delete of an in-place re-render moves that
/// mark to offset 0. The restore that follows the refill must move the mark to the
/// reader's line and scroll to it once, so that no request still pending in GTK aims at
/// the top of the document.
///
/// Mutation-checked: removing the move-and-scroll of `scrib-outline-target` from
/// `restore_refilled_preview_to_line` leaves the mark at offset 0.
#[gtktest::test]
fn a_refilled_restore_takes_over_the_outline_jumps_parked_scroll() {
    let _teardown = crate::window::testkit::Teardown::new();
    let doc = document();
    let window = open("refill_scroll.evict", &doc);
    let st = state(&window).expect("tab");

    // An outline jump that has not landed yet: its scroll is parked on the mark.
    crate::window::panescroll::preview_to_heading(&st, SECTIONS + 1);
    let view = preview_view(&window);
    let buffer = view.buffer();
    let mark = buffer
        .mark(crate::codeview::OUTLINE_TARGET_MARK)
        .expect("the jump left its target mark");

    // The rebuild empties the buffer, which is what drags the mark to the start.
    crate::farscroll::note_buffer_rebuilt(&buffer);
    buffer.delete(&mut buffer.start_iter(), &mut buffer.end_iter());
    buffer.insert(&mut buffer.start_iter(), &doc);
    assert_eq!(
        buffer.iter_at_mark(&mark).offset(),
        0,
        "precondition: the delete dragged the mark to the top"
    );

    let sw = st.split.preview_scroller().expect("a preview scroller");
    let reader_line = 900;
    #[expect(
        clippy::disallowed_methods,
        reason = "a test fixture driving the restore seam itself, not a navigation"
    )]
    crate::preview::restore_refilled_preview_to_line(&sw, reader_line, 0);
    assert_eq!(
        buffer.iter_at_mark(&mark).line(),
        reader_line,
        "the restore left the parked jump's mark where the delete dragged it"
    );
    assert_eq!(
        crate::preview::far_restore_in_flight(&view).map(|a| a.line()),
        Some(reader_line),
        "the restore did not start its progressive driver"
    );
}

/// **TDD 7.15, last bullet.** An external reload that lands in the middle of a narrowing
/// drag re-anchors to the reader's line, not to a near-top position.
///
/// Mutation-checked: dropping `adopt_programmatic_target` from the progressive restore
/// leaves the reader near the top (the resize's re-anchor then reads the transiently
/// clamped viewport). Dropping the join in `reanchor_to_reading_line` alone does not fail
/// this case: the adopted target already makes the resize's own re-anchor aim correctly
/// here, so the two are redundant in it, and the join is the one that survives a
/// re-anchor landing while the restore is still travelling.
#[gtktest::test]
fn a_reload_landing_in_a_narrowing_drag_holds_the_reading_line() {
    let _teardown = crate::window::testkit::Teardown::new();
    let doc = document();
    let window = open("refill_scroll.reload_in_drag", &doc);
    let st = state(&window).expect("tab");

    // Park the reader deep in the document.
    crate::window::panescroll::preview_to_heading(&st, SECTIONS / 2);
    let (before, _) = settled_value(&window);
    let line_before = top_line(&window);
    assert!(
        line_before > 1_000,
        "precondition: the reader is far down (line {line_before}, value {before})"
    );

    // A narrowing drag, one frame-edge step at a time, with the file changing under the
    // reader half way through it. `resize_mapped_window`, not `set_default_size`, which
    // leaves a mapped window its width on Windows (see the helper).
    let widths = [940, 880, 820, 760, 700, 640, 580, 520, 460, 400];
    for (step, width) in widths.into_iter().enumerate() {
        crate::window::testkit::resize_mapped_window(&window, width, 700);
        drain_for(Clock::Frame, Duration::from_millis(60));
        if step == 5 {
            crate::window::reload::apply_external_reload(&window, &format!("{doc}\nappended\n"));
        }
    }
    drain_for(Clock::Frame, Duration::from_millis(300));
    settled_value(&window);
    let narrowed = preview_view(&window).width();
    assert!(
        narrowed < 500,
        "precondition: the drag narrowed the preview (width {narrowed}; window {} px, \
         maximized {})",
        window.width(),
        window.is_maximized()
    );

    // A buffer line is a logical line, so the wrap does not move it; what the defect does
    // is land a thousand lines away.
    let after = top_line(&window);
    assert!(
        (after - line_before).abs() < 30,
        "the reader was at line {line_before} and the reload in the drag left them at {after}"
    );
}

/// **TDD 7.5, the editor half of a switch into Split.** The restore's scroll can be lost
/// when it is issued on the frame the editor first appears: both panes stayed at the top of the document in 3 of
/// 8 launches of a release build. The loss is made here by hand, by ending
/// the scroll before its first step, since the real one is a race. Mutation: `MAX_RESTORE_REISSUES` at 0
/// fails this.
#[gtktest::test]
fn an_editor_restore_cancelled_before_it_starts_is_issued_again() {
    let _teardown = crate::window::testkit::Teardown::new();
    // Without an animation there is nothing to cancel.
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let window = open("refill_scroll.cancelled", &document());
    crate::window::change_action_state(&window, "view-mode", &"edit".to_variant());
    let st = state(&window).expect("tab");
    until(Clock::Frame, "the editor to be laid out", || {
        st.editor.visible_rect().height() > 0
    });
    drain_for(Clock::Frame, Duration::from_millis(500));
    let sw = st.split.editor_scroller();
    let vadj = sw.vadjustment();
    assert_eq!(
        vadj.value(),
        0.0,
        "the editor starts at the top (precondition)"
    );
    #[expect(
        clippy::disallowed_methods,
        reason = "the restore under test, called as a mode switch calls it"
    )]
    crate::preview::restore_preview_scroll_to_line(&sw, 400);
    // Queued after the restore's own idle, so it runs once the scroll has been issued and
    // before a frame steps it. Writing the present value ends the animation.
    let cancelled = Rc::new(Cell::new(false));
    glib::idle_add_local_once(glib::clone!(
        #[strong]
        cancelled,
        #[strong]
        vadj,
        move || {
            crate::saferizer::scrollpos::jump(&vadj, vadj.value());
            cancelled.set(vadj.value() == 0.0);
        }
    ));
    drain_for(Clock::Frame, Duration::from_millis(1500));
    assert!(
        cancelled.get(),
        "the scroll was cancelled at the top (precondition)"
    );
    let top = crate::saferizer::viewport::ViewportTopIter::of(&st.editor).line();
    assert_eq!(top, 400, "the cancelled restore was never issued again");
}

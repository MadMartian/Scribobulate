//! TDD 7.15f: a key that moves the preview while GTK is still measuring its page ends where
//! it ends on a measured one.

use super::testkit::settle_panes;
use super::*;
use crate::testpump::{drain_for, until, Clock};
use gtk::MovementStep;
use std::time::Duration;

const WIDE: i32 = 1000;
const NARROW: i32 = 760;
const HEIGHT: i32 = 640;

/// Long enough that GTK is still measuring it some way into the next turns of the loop.
fn document(sections: usize) -> String {
    let sentence = "Some words that wrap at another place in a pane of another width. ";
    (1..=sections).fold("# Guide\n\n".to_string(), |doc, n| {
        doc + &format!(
            "## Section {n}\n\nParagraph {n}. {}\n\n- one of {n}\n- two of {n}\n\n",
            sentence.repeat(3 + (n * 7) % 11)
        )
    })
}

fn open(id: &str, mode: &str) -> (ApplicationWindow, Rc<TabState>) {
    open_long(id, mode, 700)
}

fn open_long(id: &str, mode: &str, sections: usize) -> (ApplicationWindow, Rc<TabState>) {
    let app = crate::window::testkit::test_app_suffixed(&format!("movekey{id}"));
    let window = crate::window::testkit::new_window_sized(
        &app,
        "IT-movekey",
        &document(sections),
        WIDE,
        HEIGHT,
    );
    window.present();
    until(Clock::Frame, "the window to map", || window.is_mapped());
    window.change_action_state("view-mode", &mode.to_variant());
    let st = state(&window).expect("a tab");
    settle_panes(&st);
    (window, st)
}

fn preview(st: &TabState) -> gtk::TextView {
    st.split
        .preview_scroller()
        .and_then(|sw| sw.child())
        .and_downcast()
        .expect("a preview")
}

/// The reader part-way down the page, at rest.
fn go_to_the_middle(st: &TabState) {
    let view = preview(st);
    let adj = view.vadjustment().expect("a scroller");
    // The key says that the preview leads and that the jump is the reader's.
    view.emit_move_cursor(MovementStep::DisplayLines, 0, false);
    crate::saferizer::scrollpos::jump(&adj, (adj.upper() - adj.page_size()) / 2.0);
    settle_panes(st);
}

fn resize(window: &ApplicationWindow, st: &TabState, width: i32) {
    if window.width() == width {
        return;
    }
    let before = st.split.width();
    crate::window::testkit::resize_mapped_window(window, width, HEIGHT);
    until(Clock::Frame, "the panes to take the new width", || {
        st.split.width() != before
    });
}

/// How far apart two landings may be, in pixels: about two rows of text. The place read at
/// the key, before GTK has measured the new width, is that much off the one read after.
const TWO_ROWS: f64 = 50.0;

/// Each pane in a test of its own: every round measures a long page several times over, and
/// all three in one came near a test's time limit on a busy machine.
fn check_a_key_straight_after_a_resize(mode: &str, narrow: i32) {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open(&format!("{mode}{narrow}"), mode);
    for (step, count) in [
        (MovementStep::Pages, 1),
        (MovementStep::Pages, -1),
        (MovementStep::DisplayLines, 1),
        (MovementStep::DisplayLines, -1),
    ] {
        let [measured, early] = [false, true].map(|early| {
            resize(&window, &st, WIDE);
            settle_panes(&st);
            go_to_the_middle(&st);
            resize(&window, &st, narrow);
            if !early {
                settle_panes(&st);
            }
            preview(&st).emit_move_cursor(step, count, false);
            settle_panes(&st);
            let view = preview(&st);
            view.vadjustment().expect("a scroller").value()
        });
        assert!(
            (measured - early).abs() < TWO_ROWS,
            "{mode} to {narrow}, {step:?} {count}: {measured} once measured, {early} before"
        );
    }
    window.close();
}

#[gtktest::test]
fn a_key_straight_after_a_resize_moves_from_the_readers_place() {
    check_a_key_straight_after_a_resize("preview", NARROW);
}

#[gtktest::test]
fn a_key_straight_after_a_resize_in_split_moves_from_the_readers_place() {
    check_a_key_straight_after_a_resize("split", NARROW);
}

/// The narrower the pane ends up, the further out the old heights are.
#[gtktest::test]
fn a_key_straight_after_a_resize_to_a_narrow_split_moves_from_the_readers_place() {
    check_a_key_straight_after_a_resize("split", 640);
}

#[gtktest::test]
fn a_page_down_just_after_ctrl_home_in_a_rezoomed_page_moves_a_whole_page() {
    let _teardown = crate::window::testkit::Teardown::new();
    // A scroll that takes its time, on a page long enough to be measured meanwhile.
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let (window, st) = open_long("home", "preview", 2500);
    for (zoom, gap) in [1.25, 1.0, 1.25, 1.0, 1.25, 1.0]
        .into_iter()
        .zip([0, 5, 20, 60, 100, 200])
    {
        go_to_the_middle(&st);
        super::zoom::apply_zoom(&window, zoom);
        preview(&st).emit_move_cursor(MovementStep::BufferEnds, -1, false);
        drain_for(Clock::Frame, Duration::from_millis(gap));
        preview(&st).emit_move_cursor(MovementStep::Pages, 1, false);
        settle_panes(&st);
        let view = preview(&st);
        let adj = view.vadjustment().expect("a scroller");
        let (now, due) = (adj.value(), adj.page_increment());
        assert!(
            (now - due).abs() < 2.0,
            "zoom {zoom}, {gap} ms: at {now}, a page from the top is {due}"
        );
    }
}

/// A wait for a scroll to be over does not end between that scroll being asked for and its
/// first frame. A key held for the measuring is pressed as the measuring ends, and the loop
/// is then held up here past the wait's next tick, which is due before that frame.
#[gtktest::test]
fn a_page_key_held_for_the_measuring_has_arrived_once_the_scroll_is_over() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    // Long enough that a zoom is measured over many ticks of the wait.
    let (window, st) = open_long("held", "preview", 2500);
    // Zoomed or not, from either end.
    for (zoom, end, page) in [
        (Some(1.25), -1, 1),
        (Some(1.0), 1, -1),
        (None, -1, 1),
        (None, 1, -1),
    ] {
        go_to_the_middle(&st);
        if let Some(zoom) = zoom {
            super::zoom::apply_zoom(&window, zoom);
        }
        let view = preview(&st);
        view.emit_move_cursor(MovementStep::BufferEnds, end, false);
        view.emit_move_cursor(MovementStep::Pages, page, false);
        let over = Rc::new(std::cell::Cell::new(false));
        let done = Rc::clone(&over);
        crate::farscroll::after_scroll_settles(&view, move |_| done.set(true));
        crate::farscroll::after_line_heights_validated(&view, |_| {
            std::thread::sleep(Duration::from_millis(80));
        });
        until(Clock::Frame, "the scroll to be over", || over.get());
        let adj = view.vadjustment().expect("a scroller");
        let from = if end < 0 {
            0.0
        } else {
            adj.upper() - adj.page_size()
        };
        let due = from + f64::from(page) * adj.page_increment();
        let now = adj.value();
        assert!(
            (now - due).abs() < 2.0,
            "zoom {zoom:?}, end {end}: at {now}, due {due}"
        );
        settle_panes(&st);
    }
}

/// Before the scroll of the key before it has arrived: the page key counts from where that
/// one leads, at once or part of the way there.
#[gtktest::test]
fn a_page_key_on_the_heels_of_another_key_counts_from_where_it_leads() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let (_window, st) = open("heels", "preview");
    let view = preview(&st);
    let adj = view.vadjustment().expect("a scroller");
    settle_panes(&st);
    let end = adj.upper() - adj.page_size();
    let page = adj.page_increment();
    for (first, count, then, due) in [
        (MovementStep::BufferEnds, -1, 1, page),
        (MovementStep::BufferEnds, 1, -1, end - page),
        (MovementStep::Pages, 1, 1, end / 2.0 + 2.0 * page),
    ] {
        for part_way in [false, true] {
            go_to_the_middle(&st);
            let from = adj.value();
            view.emit_move_cursor(first, count, false);
            if part_way {
                until(Clock::Frame, "the scroll to start", || adj.value() != from);
            }
            view.emit_move_cursor(MovementStep::Pages, then, false);
            settle_panes(&st);
            let now = adj.value();
            assert!(
                (now - due).abs() < 2.0,
                "{first:?} {count} then a page {then}, part way {part_way}: at {now}, due {due}"
            );
        }
    }
}

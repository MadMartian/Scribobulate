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
fn document() -> String {
    let sentence = "Some words that wrap at another place in a pane of another width. ";
    (1..=700).fold("# Guide\n\n".to_string(), |doc, n| {
        doc + &format!(
            "## Section {n}\n\nParagraph {n}. {}\n\n- one of {n}\n- two of {n}\n\n",
            sentence.repeat(3 + (n * 7) % 11)
        )
    })
}

fn open(id: &str, mode: &str) -> (ApplicationWindow, Rc<TabState>) {
    let app = crate::window::testkit::test_app_suffixed(&format!("movekey{id}"));
    let window =
        crate::window::testkit::new_window_sized(&app, "IT-movekey", &document(), WIDE, HEIGHT);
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

fn top_line(view: &gtk::TextView) -> i32 {
    view.line_at_y(view.visible_rect().y()).0.line()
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

#[gtktest::test]
fn a_key_straight_after_a_resize_moves_from_the_readers_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["preview", "split"] {
        let (window, st) = open(mode, mode);
        for (step, count) in [
            (MovementStep::Pages, 1),
            (MovementStep::DisplayLines, 1),
            (MovementStep::DisplayLines, -1),
        ] {
            let [measured, early] = [false, true].map(|early| {
                resize(&window, &st, WIDE);
                settle_panes(&st);
                go_to_the_middle(&st);
                resize(&window, &st, NARROW);
                if !early {
                    settle_panes(&st);
                }
                preview(&st).emit_move_cursor(step, count, false);
                settle_panes(&st);
                top_line(&preview(&st))
            });
            assert!(
                (measured - early).abs() <= 1,
                "{mode}, {step:?} {count}: line {measured} once measured, {early} before"
            );
        }
        window.close();
    }
}

#[gtktest::test]
fn a_page_down_just_after_ctrl_home_in_a_rezoomed_page_moves_a_whole_page() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("home", "preview");
    for zoom in [1.25, 1.0] {
        go_to_the_middle(&st);
        super::zoom::apply_zoom(&window, zoom);
        preview(&st).emit_move_cursor(MovementStep::BufferEnds, -1, false);
        drain_for(Clock::Frame, Duration::from_millis(5));
        preview(&st).emit_move_cursor(MovementStep::Pages, 1, false);
        settle_panes(&st);
        let view = preview(&st);
        let adj = view.vadjustment().expect("a scroller");
        let (now, due) = (adj.value(), adj.page_increment());
        assert!(
            (now - due).abs() < 2.0,
            "zoom {zoom}: at {now}, a page from the top is {due}"
        );
    }
}

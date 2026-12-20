//! The preview's Annotate pop-up and the find bar: a match is not a selection, so a step
//! neither opens the pop-up nor takes down the one over the reader's (TDD 17.81).
//!
//! Its own module because `bartests` is past the file-size limit.

use super::testkit::search;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

const MD: &str = "First note here.\n\nSecond paragraph, another note.\n\nThird: note.\n";

/// Long enough to outlast the overlay's ~40 ms debounce and the after-paint decision
/// that follows it, several frames over.
const PAST_THE_DECISION: std::time::Duration = std::time::Duration::from_millis(600);

/// A Find step in the preview must not open the Annotate pop-up over the match. The second
/// half is the positive control — a selection the reader makes in the same window still
/// raises it, so a pop-up that is simply not wired cannot pass the first half — and a step
/// after that leaves it up, because the selection it belongs to is still there.
#[gtktest::test]
fn a_find_step_neither_raises_nor_closes_the_annotate_pop_up() {
    let _teardown = crate::window::testkit::Teardown::new();
    let app =
        crate::window::testkit::test_app("com.extollit.scribobulate.integrationtest.findannot");
    let win = crate::window::new_window(&app, "IT-findannot", MD, None);
    win.change_action_state("view-mode", &"preview".to_variant());
    crate::testpump::drain_for(
        crate::testpump::Clock::Frame,
        std::time::Duration::from_millis(200),
    );
    let super::FindTarget::Preview(view) = super::find_target(&win) else {
        panic!("preview mode searches the preview (precondition)");
    };
    let pop = view
        .imp()
        .overlay_popover
        .borrow()
        .clone()
        .expect("the Annotate pop-up is wired onto the preview");

    search(&win, "note");
    crate::window::actions::simple_action(&win, "find-next")
        .expect("win.find-next is registered")
        .activate(None);
    crate::testpump::until(
        crate::testpump::Clock::Idle,
        "find to mark a match in the preview (precondition)",
        || super::testkit::current_match(&view.buffer()).is_some(),
    );
    let raised =
        crate::testpump::until_or_for(crate::testpump::Clock::Frame, PAST_THE_DECISION, || {
            pop.is_mapped()
        });
    assert!(
        !raised,
        "the Annotate pop-up opened over a match find marked"
    );

    // Positive control: the reader's own selection raises it.
    let buf = view.buffer();
    buf.select_range(&buf.iter_at_offset(0), &buf.iter_at_offset(5));
    crate::testpump::until(
        crate::testpump::Clock::Frame,
        "the Annotate pop-up to open over the reader's selection (positive control)",
        || pop.is_mapped(),
    );

    // And a find step after it leaves the selection, and so the pop-up.
    crate::window::actions::simple_action(&win, "find-next")
        .expect("win.find-next is registered")
        .activate(None);
    let closed =
        crate::testpump::until_or_for(crate::testpump::Clock::Frame, PAST_THE_DECISION, || {
            !pop.is_mapped()
        });
    assert!(!closed, "a find step closed the reader's pop-up");
}

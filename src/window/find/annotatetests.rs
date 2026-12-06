//! The preview's Annotate pop-up and the find bar: a match find selects is not a
//! selection the reader made (TDD 17.79, 11.x).
//!
//! Its own module because `bartests` is past the file-size limit.

use super::testkit::search;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

const MD: &str = "First note here.\n\nSecond paragraph, another note.\n\nThird: note.\n";

/// Long enough to outlast the overlay's ~40 ms debounce and the after-paint decision
/// that follows it, several frames over.
const PAST_THE_DECISION: std::time::Duration = std::time::Duration::from_millis(600);

/// Find and Find Next select the match in the preview; the Annotate pop-up must not
/// open over it. It used to: the overlay owed a raise to every selection change, and a
/// find step is one. The second half is the positive control — a selection the reader
/// makes in the same window still raises the pop-up, so a pop-up that is simply not
/// wired cannot pass the first half.
#[gtktest::test]
fn a_match_find_selects_raises_no_annotate_pop_up() {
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
        "find to select a match in the preview (precondition)",
        || view.buffer().has_selection(),
    );
    let raised =
        crate::testpump::until_or_for(crate::testpump::Clock::Frame, PAST_THE_DECISION, || {
            pop.is_mapped()
        });
    assert!(
        !raised,
        "the Annotate pop-up opened over a match find selected"
    );

    // Positive control: the reader's own selection raises it.
    let buf = view.buffer();
    buf.select_range(&buf.iter_at_offset(0), &buf.iter_at_offset(5));
    crate::testpump::until(
        crate::testpump::Clock::Frame,
        "the Annotate pop-up to open over the reader's selection (positive control)",
        || pop.is_mapped(),
    );

    // And a find step after it takes it down: its selection is gone.
    crate::window::actions::simple_action(&win, "find-next")
        .expect("win.find-next is registered")
        .activate(None);
    crate::testpump::until(
        crate::testpump::Clock::Frame,
        "a find step to close the pop-up the reader's selection raised",
        || !pop.is_mapped(),
    );
}

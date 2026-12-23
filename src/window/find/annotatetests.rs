//! The preview's Annotate pop-up and the find bar: a match is not a selection, so a step
//! neither opens the pop-up nor takes down the one over the reader's (TDD 17.81).
//!
//! Its own module because `bartests` is past the file-size limit.

use super::testkit::search;
use crate::widgets::floating_card::FloatingCardExt;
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

/// A pop-up the reader closed stays closed when the app puts their selection back: once
/// when the find field takes PRIMARY as the bar opens, and once when a step re-renders the
/// preview to open a closed section. The last part is the positive control: a selection
/// the reader makes afterwards still raises it. Mutation: dropping `note_put_back` fails
/// this at the bar, and at the step.
#[gtktest::test]
fn a_selection_find_puts_back_leaves_a_closed_pop_up_closed() {
    let _teardown = crate::window::testkit::Teardown::new();
    let app =
        crate::window::testkit::test_app("com.extollit.scribobulate.integrationtest.findputback");
    let md = "Opening.\n\n<details><summary>Closed</summary>A hidden \
              walrus, in a body long enough that the closed summary shows only the first part \
              of it and opening the section has more to draw.</details>\n\nPassage to keep.\n";
    let win = crate::window::new_window(&app, "IT-findputback", md, None);
    win.present();
    win.change_action_state("view-mode", &"preview".to_variant());
    crate::testpump::drain_for(
        crate::testpump::Clock::Frame,
        std::time::Duration::from_millis(300),
    );
    let super::FindTarget::Preview(view) = super::find_target(&win) else {
        panic!("preview mode searches the preview (precondition)");
    };
    let pop = view.imp().overlay_popover.borrow().clone().expect("wired");
    let buf = view.buffer();
    let selected = || {
        view.buffer()
            .selection_bounds()
            .map(|(a, b)| view.buffer().slice(&a, &b, true).to_string())
    };
    let raised = || {
        crate::testpump::until_or_for(crate::testpump::Clock::Frame, PAST_THE_DECISION, || {
            pop.is_mapped()
        })
    };
    // Below a section the fold splice refuses, so opening it empties the buffer and moves the selection's offsets.
    let (from, to) = buf
        .start_iter()
        .forward_search("Passage", gtk::TextSearchFlags::empty(), None)
        .expect("in the document");
    let before = from.offset();
    buf.select_range(&from, &to);
    assert!(
        raised(),
        "the reader's own selection raises it (precondition)"
    );
    pop.popdown();

    search(&win, "walrus");
    assert!(!raised(), "opening the find bar brought the pop-up back");
    assert_eq!(selected().as_deref(), Some("Passage"), "precondition");

    crate::window::actions::simple_action(&win, "find-next")
        .expect("win.find-next is registered")
        .activate(None);
    crate::testpump::until(
        crate::testpump::Clock::Frame,
        "the step to open the section and mark the match (precondition)",
        || super::testkit::current_match(&view.buffer()).is_some(),
    );
    let offsets = |b: &gtk::TextBuffer| b.selection_bounds().map(|(a, _)| a.offset());
    assert_ne!(
        offsets(&view.buffer()),
        Some(before),
        "the passage moved (precondition)"
    );
    assert!(!raised(), "opening the section brought the pop-up back");
    assert_eq!(selected().as_deref(), Some("Passage"), "precondition");

    let buf = view.buffer();
    buf.select_range(&buf.iter_at_offset(0), &buf.iter_at_offset(10));
    assert!(
        raised(),
        "a new selection still raises it (positive control)"
    );
}

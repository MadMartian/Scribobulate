//! Find lands on a match inside a closed section while GTK is still measuring the page the
//! step has just rebuilt (TDD 11.10).
//!
//! In the app the landing was lost when a step of the measuring wrote the scroll position
//! after the scroll had started, which ended it (GTK4Rs/AP-260). That is a race, so these
//! make the write by hand, at the same moment: once the scroll has been issued.

use super::super::testkit::{new_window_sized, test_app_suffixed};
use super::testkit::{search, until_readout};
use super::SearchDir;
use crate::codeview::CodePreviewView;
use crate::saferizer::viewport::ViewportTopIter;
use crate::testpump::{drain_for, until, until_stable, Clock};
use crate::winstate::state;
use gtk::prelude::*;
use gtk::{glib, ApplicationWindow};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// A closed section with `body` in it, a screen and more of text above and below.
fn document(body: &str) -> String {
    let prose = |from: i32| -> String {
        (from..from + 60)
            .map(|n| format!("Paragraph {n}.\n\n"))
            .collect()
    };
    format!(
        "# Landing\n\n{}<details>\n<summary>Closed</summary>\n\n{body}\n\n</details>\n\n{}",
        prose(0),
        prose(60)
    )
}

fn open(suffix: &str, doc: &str) -> ApplicationWindow {
    let window = new_window_sized(&test_app_suffixed(suffix), "IT", doc, 1000, 700);
    window.present();
    crate::window::change_action_state(&window, "view-mode", &"preview".to_variant());
    until(Clock::Frame, "the preview to be laid out", || {
        crate::window::zoom::get_preview_view(&window)
            .is_some_and(|view| view.visible_rect().height() > 0)
    });
    drain_for(Clock::Frame, Duration::from_millis(300));
    window
}

fn view_of(window: &ApplicationWindow) -> CodePreviewView {
    crate::window::zoom::get_preview_view(window).expect("a preview")
}

fn settled_value(view: &CodePreviewView) -> f64 {
    let vadj = view.vadjustment().expect("a scroller");
    let settled = until_stable(
        Clock::Frame,
        Duration::from_secs(20),
        Duration::from_millis(1000),
        || vadj.value().round() as i64,
    );
    assert!(settled.converged, "the preview never settled");
    vadj.value()
}

/// Step Find to the one match for `query`, in the closed section, and once the step has
/// issued its scroll write the page back to where it was, as GTK's measuring does.
fn step_with_the_scroll_cut_short(window: &ApplicationWindow, query: &str) {
    search(window, query);
    let view = view_of(window);
    let vadj = view.vadjustment().expect("a scroller");
    let start = settled_value(&view);
    let generation = view.render_generation();
    let st = state(window).expect("tab");
    super::find_step(window, &st.search_context, SearchDir::Forward);
    until(Clock::Idle, "the step to open the section", || {
        view.render_generation() != generation
    });
    // Queued behind the landing's own idle, so it runs once the scroll has been issued.
    let cut = Rc::new(Cell::new(false));
    glib::idle_add_local_once(glib::clone!(
        #[strong]
        cut,
        move || {
            crate::saferizer::scrollpos::jump(&vadj, start);
            cut.set(true);
        }
    ));
    until(Clock::Idle, "the scroll to be cut short", || cut.get());
    until_readout(window, "1 of 1", "the step");
}

/// A match in the section's text ends at the top edge.
///
/// Mutation: `land_while_refill_settles` answering `false` leaves the page where it was.
#[gtktest::test]
fn a_step_into_a_closed_section_lands_though_its_scroll_is_cut_short() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let window = open(
        "find.foldland.body",
        &document("First line.\n\nThe needle line."),
    );
    step_with_the_scroll_cut_short(&window, "needle");
    let view = view_of(&window);
    settled_value(&view);
    let (start, _) = super::testkit::current_match(&view.buffer()).expect("a current match");
    assert_eq!(
        ViewportTopIter::of(&view).line(),
        view.buffer().iter_at_offset(start).line(),
        "the match is not at the top edge"
    );
}

/// A match in a table cell ends with the cell's own row at the top edge, also when the
/// pane is made narrower meanwhile, which issues the landing again.
///
/// Mutations: `refillnav::within` answering `Within::Pixels(0)` leaves the page at the
/// table's top; `land_while_refill_settles` answering `false` does so in the narrowed case
/// only, because the ordinary route writes the row in a second step that the cut precedes.
#[gtktest::test]
fn a_step_into_a_table_in_a_closed_section_lands_on_the_row() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let rows: String = (0..40)
        .map(|n| match n {
            25 => "| needle | here |\n".to_owned(),
            _ => format!("| row {n} | cell |\n"),
        })
        .collect();
    let doc = document(&format!("| a | b |\n|---|---|\n{rows}"));
    for narrow in [false, true] {
        let window = open(&format!("find.foldland.cell{narrow}"), &doc);
        step_with_the_scroll_cut_short(&window, "needle");
        let view = view_of(&window);
        if narrow {
            let before = view.width();
            crate::window::testkit::resize_mapped_window(&window, 800, 700);
            until(Clock::Frame, "the pane to narrow", || view.width() < before);
        }
        let value = settled_value(&view);
        let (offset, cell) = crate::preview::cell_search_targets(&view)
            .into_iter()
            .find(|(_, cell)| cell.text() == "needle")
            .expect("the cell");
        let table = view
            .buffer()
            .iter_at_offset(offset)
            .child_anchor()
            .expect("the table");
        let row = crate::codeview::cell_scroll_value(&view, &table, &cell).expect("a place");
        let (table_top, _) = view.line_yrange(&view.buffer().iter_at_offset(offset));
        assert!(
            row > f64::from(table_top) + 100.0,
            "precondition: the row is well down the table"
        );
        assert!(
            (value - row).abs() <= 1.0,
            "narrowed {narrow}: the page is at {value}, the row at {row}"
        );
    }
}

/// A reader who scrolls while the page is still settling keeps the place they scrolled to.
///
/// Mutation: dropping the `user_scrolling` check from `viewport_was_taken` fails this.
#[gtktest::test]
fn a_reader_who_scrolls_after_the_step_is_not_pulled_back() {
    use gtk::subclass::prelude::ObjectSubclassIsExt;
    let _teardown = crate::window::testkit::Teardown::new();
    let window = open(
        "find.foldland.reader",
        &document("needle, at the start of its line."),
    );
    step_with_the_scroll_cut_short(&window, "needle");
    let view = view_of(&window);
    assert!(
        crate::preview::far_restore_in_flight(&view).is_some(),
        "precondition: the page is still held on the match"
    );
    let vadj = view.vadjustment().expect("a scroller");
    // Inside the line: further, the line they reached says it.
    let to = vadj.value() + 5.0;
    view.imp().user_scrolling.set(true);
    crate::saferizer::scrollpos::jump(&vadj, to);
    assert_eq!(settled_value(&view), to);
}

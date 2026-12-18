//! **TDD 3.2 inside one very long paragraph.** A live reload brings the reader back to
//! where they were reading in a paragraph that fills many screens, not to its first row.
//!
//! The reload restores the reader's buffer LINE, and a paragraph, however long, is one
//! buffer line: a reader anywhere inside it was restored to its start. For a document
//! that is one paragraph that start is the top of the document, and the restore for
//! line 0 did nothing at all, because a brand-new view already sits there.
//!
//! What is asserted is what the reader sees: the adjustment value once the rebuilt view
//! has settled, against the value they left. The appended text joins the paragraph (no
//! blank line before it), the way a log written by another process grows.

use super::*;
use crate::testpump::{drain_for, until, until_stable, Clock};
use std::time::Duration;

/// Source lines in the long paragraph: thousands of display rows at the test's width.
const LINES: usize = 5000;

/// The long paragraph, soft-broken into [`LINES`] source lines. No real-world text.
fn paragraph() -> String {
    (0..LINES)
        .map(|i| format!("{i:05} alpha bravo charlie delta echo foxtrot golf hotel india\n"))
        .collect()
}

fn open(suffix: &str, doc: &str) -> ApplicationWindow {
    let app = crate::window::testkit::test_app_suffixed(suffix);
    let window = crate::window::testkit::new_window_sized(&app, "IT", doc, 1000, 700);
    window.present();
    until(Clock::Idle, "the window to map", || window.is_mapped());
    window.change_action_state("view-mode", &"preview".to_variant());
    drain_for(Clock::Frame, Duration::from_millis(300));
    assert_eq!(
        current_mode(&window).as_str(),
        "preview",
        "precondition: the view mode took"
    );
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

/// Wait until `view`'s line heights are all validated.
fn layout_valid(view: &crate::codeview::CodePreviewView, what: &str) {
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let flag = done.clone();
    crate::farscroll::after_line_heights_validated(view.upcast_ref(), move |_| flag.set(true));
    until(Clock::Idle, what, || done.get());
}

/// The preview's adjustment value once it has stopped moving.
fn settled_value(window: &ApplicationWindow) -> f64 {
    let s = until_stable(
        Clock::Frame,
        Duration::from_secs(20),
        Duration::from_millis(500),
        || {
            preview_view(window)
                .vadjustment()
                .map(|a| a.value().round() as i64)
        },
    );
    assert!(s.converged, "the preview never settled");
    s.value.flatten().expect("the view is in a scroller") as f64
}

/// Scroll the way a reader does (`user_scrolling` is what every hand-scroll input sets)
/// to `fraction` of the way down, once the layout is valid, and report the value.
fn read_down_to(window: &ApplicationWindow, fraction: f64) -> f64 {
    use gtk::subclass::prelude::*;
    let view = preview_view(window);
    layout_valid(&view, "the opened preview's layout to be valid");
    let vadj = view.vadjustment().expect("the view is in a scroller");
    let max = vadj.upper() - vadj.page_size();
    assert!(
        max > 20_000.0,
        "precondition: the paragraph fills many screens (range {max})"
    );
    view.imp().user_scrolling.set(true);
    crate::saferizer::scrollpos::jump(&vadj, (max * fraction).round());
    settled_value(window)
}

/// Another process appends a line to the file, joining the paragraph.
fn reload_appended(window: &ApplicationWindow, doc: &str) {
    let before = preview_view(window);
    super::reload::apply_external_reload(window, &format!("{doc}appended by another process\n"));
    let after = preview_view(window);
    assert_ne!(
        before, after,
        "precondition: the reload rebuilt the preview"
    );
    layout_valid(&after, "the rebuilt preview's layout to be valid");
    until(Clock::Frame, "the reload's restore to settle", || {
        crate::preview::far_restore_in_flight(&after).is_none()
    });
}

/// One row of prose at the preview's default size, with room to spare: what
/// "approximately where it was" (TDD 3.2) allows.
const ROW_SLACK: f64 = 40.0;

/// **A document that is one paragraph.** Mutation-checked: capturing the line alone
/// (dropping the depth into it) leaves the reader at value 0.
#[gtktest::test]
fn a_reload_keeps_the_reader_inside_a_one_paragraph_document() {
    let _teardown = crate::window::testkit::Teardown::new();
    let doc = paragraph();
    let window = open("longpara_reload.whole", &doc);
    let before = read_down_to(&window, 0.6);

    reload_appended(&window, &doc);
    let after = settled_value(&window);
    assert!(
        (after - before).abs() <= ROW_SLACK,
        "the reader was at {before} in the paragraph and the reload left them at {after}"
    );
}

/// **The paragraph below other blocks**, so the restore is a far one onto a line whose
/// height GTK validates late, and its start is not the top. Mutation-checked as above:
/// the reader lands on the paragraph's first row.
#[gtktest::test]
fn a_reload_keeps_the_reader_inside_a_long_paragraph_further_down() {
    let _teardown = crate::window::testkit::Teardown::new();
    let mut doc = String::from("# Notes\n\n");
    for n in 0..200 {
        doc.push_str(&format!("Short paragraph {n} above the long one.\n\n"));
    }
    doc.push_str(&paragraph());
    let window = open("longpara_reload.below", &doc);
    let before = read_down_to(&window, 0.7);

    reload_appended(&window, &doc);
    let after = settled_value(&window);
    assert!(
        (after - before).abs() <= ROW_SLACK,
        "the reader was at {before} in the paragraph and the reload left them at {after}"
    );
}

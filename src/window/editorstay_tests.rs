//! An editor that already shows the reader's place is not moved by a rebuild around it
//! (TDD 7.5): to the pixel, because a scroll to the line it is on loses the part of that
//! line above the edge.

use super::*;
use crate::testpump::{until, until_stable, Clock};
use std::time::Duration;

/// How far into its top line the editor is parked. Less than a row, so no line wraps there.
const INTO: i32 = 7;

/// `para` words a paragraph: enough of them wrap, and wrap differently at another width.
fn doc(para: usize) -> String {
    (1..=80).fold(String::new(), |doc, n| {
        doc + &format!("## Part {n}\n\n{}\n\n", "Some words. ".repeat(para))
    })
}

fn open(id: &str, md: &str) -> (ApplicationWindow, Rc<TabState>) {
    let app = crate::window::testkit::test_app_suffixed(&format!("editorstay{id}"));
    let window = crate::window::new_window(&app, "IT-editorstay", md, None);
    window.set_default_size(1000, 700);
    window.present();
    let st = state(&window).expect("a tab");
    set_mode(&window, "split");
    settle(&st);
    (window, st)
}

fn set_mode(window: &ApplicationWindow, mode: &str) {
    window.change_action_state("view-mode", &mode.to_variant());
}

/// The line at the editor's top edge, and how many pixels of it are above the edge.
fn top(st: &TabState) -> (i32, i32) {
    let y = st.editor.visible_rect().y();
    let (line, line_y) = st.editor.line_at_y(y);
    (line.line(), y - line_y)
}

fn show(st: &TabState) {
    st.chrome().tabs.focus_page(&st.content_box);
}

fn settle(st: &TabState) {
    until(Clock::Frame, "the editor to be laid out", || {
        crate::saferizer::viewport::has_viewport(st.editor.upcast_ref())
    });
    let still = until_stable(
        Clock::Frame,
        Duration::from_secs(8),
        Duration::from_millis(400),
        || {
            (
                st.editor.visible_rect(),
                st.split.editor_scroller().vadjustment().upper() as i64,
                st.scroll.stay_check.borrow().is_some(),
            )
        },
    );
    assert!(still.converged, "the editor never came to rest");
}

/// Park the editor, as the wheel leaves it, [`INTO`] pixels into `line`.
fn park(st: &TabState, line: i32, into: i32) {
    let at = st.editor_buf.iter_at_line(line).expect("a line");
    let (y, _) = st.editor.line_yrange(&at);
    let adj = st.split.editor_scroller().vadjustment();
    crate::saferizer::scrollpos::jump(&adj, f64::from(y + into));
    settle(st);
    assert_eq!(
        top(st),
        (line, into),
        "precondition: parked part-way into a line"
    );
}

/// Every switch that ends in a mode showing the editor, with the place carried through
/// Preview included.
#[gtktest::test]
fn a_mode_switch_leaves_the_editor_on_the_same_pixel() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("modes", &doc(1));
    for route in [
        &["edit"][..],
        &["split"],
        &["preview", "split"],
        &["edit", "split"],
        &["preview", "edit"],
        &["split"],
    ] {
        park(&st, 150, INTO);
        for mode in route {
            set_mode(&window, mode);
            settle(&st);
        }
        assert_eq!(top(&st), (150, INTO), "after {route:?}");
    }
}

/// The reported route: a theme change drops the preview of a tab in the background, and
/// showing the tab again rebuilds it by putting its mode on again.
#[gtktest::test]
fn a_theme_change_behind_another_tab_leaves_the_editor_on_the_same_pixel() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("theme", &doc(1));
    park(&st, 150, INTO);
    let other = crate::window::create_tab_in_window(&window, "# Other\n", None, true, false)
        .expect("a second tab");
    show(&crate::winstate::tab_by_id(other).expect("the second tab"));
    crate::window::tabs::drop_background_preview(&st);
    assert!(
        st.needs_render.get(),
        "precondition: the preview was dropped"
    );
    show(&st);
    until(Clock::Frame, "the preview to be rebuilt", || {
        !st.needs_render.get() && st.split.preview_scroller().is_some()
    });
    settle(&st);
    assert_eq!(top(&st), (150, INTO));
}

/// Another width wraps the paragraph at the top differently, so a pixel in it is no longer
/// the same text. The character at the edge stays on the top row, however often.
#[gtktest::test]
fn a_paragraph_that_wraps_anew_keeps_its_text_at_the_top() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("rewrap", &doc(400));
    let line = 122;
    let rows = st
        .editor
        .iter_location(&st.editor_buf.start_iter())
        .height();
    park(&st, line, rows * 20);
    let at = crate::preview::lineanchor::viewport_anchor(&st.editor)
        .offset_in(st.editor_buf.upcast_ref());
    for mode in ["edit", "split", "edit", "split", "edit", "split"] {
        set_mode(&window, mode);
        settle(&st);
        let shown = st.editor.visible_rect().y();
        let row = st.editor.iter_location(&st.editor_buf.iter_at_offset(at));
        assert!(
            row.y() - shown <= 0 && shown - row.y() < rows,
            "{mode}: the text at the top is {} px away",
            row.y() - shown
        );
    }
}

/// A place read in Preview that names the line the editor was left on is the line's start.
#[gtktest::test]
fn a_place_from_preview_still_starts_at_its_line() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("fresh", &doc(1));
    park(&st, 148, INTO);
    set_mode(&window, "preview");
    settle_preview(&st);
    st.scroll.applied_reading.set(None);
    st.scroll.editor_shows.set(None);
    set_mode(&window, "split");
    settle(&st);
    assert_eq!(top(&st).1, 0);
}

fn settle_preview(st: &TabState) {
    until(Clock::Frame, "the preview to be laid out", || {
        st.split
            .preview_scroller()
            .is_some_and(|sw| sw.vadjustment().page_size() > 0.0 && sw.vadjustment().value() > 0.0)
    });
}

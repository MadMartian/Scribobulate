//! TDD 23.16 — the two Back/Forward faults release testing found: matches in one table
//! were one history entry, and a reading position reached with the page keys was never
//! the one Back returned to.
//!
//! Its own module because `navtests` is near the file-size limit; same harness shape.

use super::super::testkit::test_app;
use super::testkit::{readout_now, search, until_readout};
use crate::testpump::Clock;
use crate::winstate::{state, TabState};
use gtk::prelude::*;
use gtk::ApplicationWindow;
use std::rc::Rc;

const QUERY: &str = "alpha";

/// A presented, laid-out preview window over `md`.
fn preview_window(suffix: &str, md: &str) -> ApplicationWindow {
    let app = test_app(&format!(
        "com.extollit.scribobulate.integrationtest.findnavcell{suffix}"
    ));
    let win = crate::window::new_window(&app, "IT-findnavcell", md, None);
    crate::window::change_action_state(&win, "view-mode", &"preview".to_variant());
    win.set_default_size(1000, 600);
    win.present();
    let st = active(&win);
    crate::testpump::until(
        Clock::Frame,
        "the preview to report a scrollable range",
        || {
            st.split.preview_scroller().is_some_and(|sw| {
                let adj = sw.vadjustment();
                adj.page_size() > 0.0 && adj.upper() > 2.0 * adj.page_size()
            })
        },
    );
    // The view-mode switch queued a restore of the reading position, a default-idle
    // scroll that waits behind the preview's own line validation. A reader who has
    // started reading is past it; a test that scrolls before it runs is scrolled back.
    let view = view_of(&win);
    crate::testpump::until(Clock::Frame, "the open-time restore to run", || {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        view.imp().scroll_idle.borrow().is_none()
    });
    win
}

fn active(win: &ApplicationWindow) -> Rc<TabState> {
    state(win).expect("the window has an active tab")
}

fn view_of(win: &ApplicationWindow) -> crate::codeview::CodePreviewView {
    crate::window::zoom::get_preview_view(win).expect("the view mode shows a preview")
}

fn enabled(win: &ApplicationWindow, name: &str) -> bool {
    win.lookup_action(name)
        .expect("the action is registered")
        .is_enabled()
}

fn act(win: &ApplicationWindow, name: &str) {
    WidgetExt::activate_action(win, &format!("win.{name}"), None)
        .unwrap_or_else(|e| panic!("win.{name} activates: {e}"));
}

/// The line at the top of the preview's real viewport, not its tracked reading line.
fn live_top(view: &crate::codeview::CodePreviewView) -> i32 {
    crate::saferizer::viewport::ViewportTopIter::of(view).line()
}

/// Pump frames until the live top line has reached the preview's tracked reading line
/// (a programmatic scroll records its target at once and lands over later frames) and
/// the adjustment has held still there with no scroll still queued (a cell scroll is two
/// steps, the table then the cell); return the line and the adjustment's value. A
/// tall table is ONE buffer line, so only the value tells two places in it apart.
fn settled(view: &crate::codeview::CodePreviewView) -> (i32, f64) {
    let value = || view.vadjustment().map_or(0.0, |a| a.value());
    let mut last = (value(), 0);
    crate::testpump::until(
        Clock::Frame,
        "the preview to land and stop scrolling",
        || {
            let now = value();
            last = if now == last.0 {
                (now, last.1 + 1)
            } else {
                (now, 0)
            };
            last.1 >= 5 && live_top(view) == view.reading_line() && {
                use gtk::subclass::prelude::ObjectSubclassIsExt;
                view.imp().scroll_idle.borrow().is_none()
            }
        },
    );
    (live_top(view), last.0)
}

fn settled_top(view: &crate::codeview::CodePreviewView) -> i32 {
    settled(view).0
}

/// Filler paragraphs, a tall table whose rows 10 and 60 hold the query, more filler.
fn table_fixture() -> String {
    let mut md = String::from("# Table history\n\n");
    for i in 0..40 {
        md.push_str(&format!("Paragraph {i} is filler.\n\n"));
    }
    md.push_str("| Row | Note |\n| --- | --- |\n");
    for r in 0..80 {
        let note = if r == 10 || r == 60 { QUERY } else { "plain" };
        md.push_str(&format!("| {r} | {note} |\n"));
    }
    md.push('\n');
    for i in 40..80 {
        md.push_str(&format!("Paragraph {i} is filler.\n\n"));
    }
    md
}

/// TDD 23.16 for two matches in ONE table: each step is its own entry. Before the fix
/// every cell hit was named by the table's anchor, so the second step "landed on the
/// match already current" and recorded nothing: Back went straight to where the reader
/// started, skipping the first match, and was then greyed (release testing, sdd/TDD.md's
/// contents table on Linux and its area table on Windows).
#[gtktest::test]
fn two_matches_in_one_table_are_two_history_entries() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = preview_window("table", &table_fixture());
    let view = view_of(&win);
    let start = settled(&view);

    search(&win, QUERY);
    act(&win, "find-next");
    until_readout(
        &win,
        "1 of 2",
        "the first step to reach the first cell match",
    );
    let first = settled(&view);
    act(&win, "find-next");
    until_readout(
        &win,
        "2 of 2",
        "the second step to reach the second cell match",
    );
    let second = settled(&view);
    assert!(
        (first.1 - second.1).abs() > 200.0,
        "precondition: the two cell matches sit a screen apart in the table \
         ({first:?}, {second:?})"
    );

    act(&win, "nav-back");
    assert!(
        enabled(&win, "nav-back"),
        "Back from the second cell match lands on the first, with the start still \
         behind it; the readout is {:?}",
        readout_now(&win)
    );
    until_readout(
        &win,
        "1 of 2",
        "Back to make the first cell match current again",
    );
    assert_eq!(
        settled(&view),
        first,
        "Back scrolls to the first cell match, not to the table's top"
    );

    act(&win, "nav-back");
    assert_eq!(settled(&view).0, start.0, "then to where the reader was");
    assert!(!enabled(&win, "nav-back"));

    act(&win, "nav-forward");
    until_readout(&win, "1 of 2", "Forward to the first cell match");
    assert_eq!(settled(&view), first);
    act(&win, "nav-forward");
    until_readout(&win, "2 of 2", "Forward again to the second cell match");
    assert_eq!(settled(&view), second);
    assert!(!enabled(&win, "nav-forward"));
}

/// TDD 23.16's "to where they were reading before the search", for a reader who got
/// there with Page Down. The page keys are `GtkTextView` key bindings, which act by
/// emitting `move-cursor` — emitted here exactly as the binding does. Before the fix
/// the preview's reading line tracked only input its key controller saw, and the
/// binding claims the page keys first, so the departure stamped was a stale line
/// and Back returned near the top.
#[gtktest::test]
fn back_returns_to_a_position_reached_with_page_down() {
    let _teardown = crate::window::testkit::Teardown::new();
    let mut md = String::from("# Paged\n\n");
    for i in 0..400 {
        let word = if i == 300 { QUERY } else { "filler" };
        md.push_str(&format!("Paragraph {i} holds {word}.\n\n"));
    }
    let win = preview_window("pagedown", &md);
    let view = view_of(&win);
    view.grab_focus();
    for _ in 0..3 {
        view.emit_move_cursor(gtk::MovementStep::Pages, 1, false);
    }
    let paged = settled_top(&view);
    assert!(
        paged > 20,
        "precondition: Page Down moved the preview (top {paged})"
    );
    assert_eq!(
        view.reading_line(),
        paged,
        "the preview's reading line follows a Page Down"
    );

    search(&win, QUERY);
    act(&win, "find-next");
    until_readout(&win, "1 of 1", "the step to reach the match");
    act(&win, "nav-back");
    assert_eq!(
        settled_top(&view),
        paged,
        "Back returns to where Page Down left the reader"
    );
}

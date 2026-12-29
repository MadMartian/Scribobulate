//! TDD 12.30 (and 12.5): every arrow press in the outline moves the highlight by one visible row, where
//! it stays, in every view mode; and the highlight still follows the reader afterwards.
//!
//! The key is pressed through the list's own class binding, which is what a real key
//! reaches, so nothing here moves the selection by hand.

use super::outline_nav::outline_tree_model;
use super::outline_reload_tests::{open, selected_title};
use super::testkit::settle_panes;
use super::*;
use crate::outline_view::HeadingObject;
use crate::testpump::{drain_for, until, Clock};
use std::time::Duration;

/// Long sections first, so each press scrolls a long way; short ones last, which cannot
/// be scrolled to the top of the pane. `Folded` is collapsed by the test.
fn document() -> String {
    let body = |n: usize| {
        "A paragraph long enough to wrap onto a second row in a pane of ordinary width, \
         and there are several of them.\n\n"
            .repeat(n)
    };
    let mut s = format!("# Top\n\n{}", body(2));
    for (heading, paragraphs) in [
        ("## One", 14),
        ("### One a", 14),
        ("### One b", 14),
        ("## Folded", 14),
        ("### Hidden a", 14),
        ("### Hidden b", 14),
        ("## Two", 30),
        ("## Three", 30),
        ("## Tail a", 1),
        ("## Tail b", 1),
        ("## Tail c", 1),
    ] {
        s.push_str(&format!("{heading}\n\n{}", body(paragraphs)));
    }
    s
}

const ROWS: [&str; 10] = [
    "Top", "One", "One a", "One b", "Folded", "Two", "Three", "Tail a", "Tail b", "Tail c",
];

fn selection(window: &ApplicationWindow) -> gtk::SingleSelection {
    let st = state(window).expect("a tab");
    super::sidebar::list_view_of(&st.chrome().outline_scroller)
        .and_then(|lv| lv.model())
        .and_downcast()
        .expect("an outline")
}

fn press(window: &ApplicationWindow, key: &str) {
    let st = state(window).expect("a tab");
    let list = super::sidebar::list_view_of(&st.chrome().outline_scroller).expect("a list");
    let controllers = list.observe_controllers();
    let shortcut = (0..controllers.n_items())
        .filter_map(|i| {
            controllers
                .item(i)
                .and_downcast::<gtk::ShortcutController>()
        })
        .flat_map(|c| (0..c.n_items()).filter_map(move |i| c.item(i)))
        .filter_map(|s| s.downcast::<gtk::Shortcut>().ok())
        .find(|s| s.trigger().is_some_and(|t| t.to_str() == key))
        .expect("the list binds the key");
    let ran = shortcut.action().expect("an action").activate(
        gtk::ShortcutActionFlags::empty(),
        &list,
        shortcut.arguments().as_ref(),
    );
    assert!(ran, "{key} was taken");
}

/// The outline on its first row, with the keyboard, and the folded section closed.
fn start(id: &str, mode: &str) -> ApplicationWindow {
    let window = open(&format!("outlinekeys.{id}.{mode}"), mode, &document());
    let st = state(&window).expect("a tab");
    settle_panes(&st);
    let model = outline_tree_model(&window).expect("an outline");
    let folded = (0..model.n_items())
        .filter_map(|i| model.item(i).and_downcast::<gtk::TreeListRow>())
        .find(|r| {
            r.item()
                .and_downcast::<HeadingObject>()
                .is_some_and(|h| h.path().last().is_some_and(|s| s.title == "Folded"))
        })
        .expect("the folded section");
    folded.set_expanded(false);
    drain_for(Clock::Frame, Duration::from_millis(100));
    assert_eq!(
        model.n_items() as usize,
        ROWS.len(),
        "the section is folded"
    );
    assert!(super::sidebar::select_and_focus_row(
        &st.chrome().outline_scroller,
        0
    ));
    until(Clock::Frame, "the first row to take the keyboard", || {
        gtk::prelude::RootExt::focus(&window)
            .is_some_and(|f| f.is_ancestor(&st.chrome().outline_scroller))
    });
    settle_panes(&st);
    window
}

fn assert_on(window: &ApplicationWindow, row: usize, when: &str) {
    assert_eq!(selected_title(window).as_deref(), Some(ROWS[row]), "{when}");
    assert_eq!(selection(window).selected() as usize, row, "{when}");
}

/// One press at a time, each left to finish: down to the last row and back up.
fn walk(mode: &str) {
    let window = start("walk", mode);
    let st = state(&window).expect("a tab");
    let down = (1..ROWS.len()).map(|row| ("Down", row));
    let up = (0..ROWS.len() - 1).rev().map(|row| ("Up", row));
    for (key, row) in down.chain(up) {
        press(&window, key);
        assert_on(
            &window,
            row,
            &format!("{mode}: at the {key} to {}", ROWS[row]),
        );
        settle_panes(&st);
        assert_on(
            &window,
            row,
            &format!("{mode}: after the {key} to {}", ROWS[row]),
        );
    }
}

/// Presses that do not wait for the scroll the one before started.
fn hurry(mode: &str) {
    let window = start("hurry", mode);
    let st = state(&window).expect("a tab");
    let down = (1..ROWS.len()).map(|row| ("Down", row));
    let up = (0..ROWS.len() - 1).rev().map(|row| ("Up", row));
    for (key, row) in down.chain(up) {
        press(&window, key);
        drain_for(Clock::Frame, Duration::from_millis(30));
        assert_on(
            &window,
            row,
            &format!("{mode}: hurried {key} to {}", ROWS[row]),
        );
    }
    settle_panes(&st);
    assert_on(&window, 0, &format!("{mode}: and at rest"));
}

fn at_row(mode: &str, id: &str, row: usize) -> (ApplicationWindow, Rc<TabState>) {
    let window = start(id, mode);
    let st = state(&window).expect("a tab");
    for _ in 0..row {
        press(&window, "Down");
    }
    settle_panes(&st);
    assert_on(&window, row, "precondition: arrowed there");
    (window, st)
}

/// The reader's own drag, trough click or wheel on a pane's scrollbar.
fn scroll_by_hand(st: &TabState, scroller: &gtk::ScrolledWindow, value: f64) {
    let range = scroller
        .vscrollbar()
        .first_child()
        .and_downcast::<gtk::Range>()
        .expect("the scrollbar's range");
    range.emit_by_name::<bool>("change-value", &[&gtk::ScrollType::Jump, &value]);
    settle_panes(st);
}

fn follows(window: &ApplicationWindow, title: &str, after: &str) {
    assert_eq!(selected_title(window).as_deref(), Some(title), "{after}");
}

#[gtktest::test]
fn the_highlight_follows_the_readers_own_scroll_in_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    // The last row: the page cannot bring it to the top, so the highlight is held there.
    let (window, st) = at_row("preview", "scrolled", ROWS.len() - 1);
    let page = st.split.preview_scroller().expect("a preview");
    scroll_by_hand(&st, &page, 0.0);
    follows(&window, "Top", "after scrolling to the top");

    let (window, st) = at_row("preview", "keyed", ROWS.len() - 1);
    let view = st
        .split
        .preview_scroller()
        .and_then(|sw| sw.child())
        .and_downcast::<gtk::TextView>()
        .expect("a preview");
    view.emit_move_cursor(gtk::MovementStep::BufferEnds, -1, false);
    settle_panes(&st);
    follows(&window, "Top", "after Ctrl+Home in the page");
}

#[gtktest::test]
fn the_highlight_follows_a_command_that_moves_the_page() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = at_row("preview", "command", ROWS.len() - 1);
    assert!(super::panescroll::preview_to_line(&st, 0));
    settle_panes(&st);
    follows(&window, "Top", "after a jump to the first line");
}

#[gtktest::test]
fn side_by_side_the_highlight_follows_the_caret_and_not_a_scroll() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = at_row("split", "caret", 3);
    for scroller in [
        st.split.editor_scroller(),
        st.split.preview_scroller().expect("a preview"),
    ] {
        scroll_by_hand(&st, &scroller, 0.0);
        follows(&window, ROWS[3], "after a scroll that moved no caret");
    }
    let end = st.editor_buf.end_iter();
    st.editor_buf.place_cursor(&end);
    follows(&window, "Tail c", "after the caret went to the end");

    // And the next view of the page follows the page again.
    let (window, st) = at_row("split", "switched", 3);
    scroll_by_hand(&st, &st.split.editor_scroller(), 0.0);
    window.change_action_state("view-mode", &"preview".to_variant());
    settle_panes(&st);
    follows(&window, "Top", "after switching to Preview");
}

/// A fold turned in the outline rebuilds nothing the reader moved by, so the held row
/// stays.
#[gtktest::test]
fn folding_a_section_keeps_the_highlight_on_the_row_arrowed_to() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["preview", "split"] {
        let (window, st) = at_row(mode, "fold", ROWS.len() - 1);
        super::outline_nav::outline_expand_all(&window);
        settle_panes(&st);
        follows(&window, "Tail c", &format!("{mode}: after Expand all"));
    }
}

/// A heading inside a closed disclosure is gone to in two scrolls, the second after it
/// is opened. Near the end of the document it cannot reach the top of the page, so only
/// the hold keeps the highlight on it.
#[gtktest::test]
fn a_heading_revealed_from_a_closed_disclosure_stays_highlighted() {
    let _teardown = crate::window::testkit::Teardown::new();
    let doc = format!(
        "# Top\n\n{}## Above\n\ntext\n\n<details>\n<summary>More</summary>\n\n\
         ## Hidden\n\ntext\n\n</details>\n",
        "A paragraph of the introduction.\n\n".repeat(40)
    );
    let window = open("outlinekeys.disclosure", "preview", &doc);
    let st = state(&window).expect("a tab");
    settle_panes(&st);
    assert!(super::sidebar::select_and_focus_row(
        &st.chrome().outline_scroller,
        1
    ));
    until(Clock::Frame, "the row to take the keyboard", || {
        gtk::prelude::RootExt::focus(&window)
            .is_some_and(|f| f.is_ancestor(&st.chrome().outline_scroller))
    });
    settle_panes(&st);
    press(&window, "Down");
    drain_for(Clock::Frame, Duration::from_millis(500));
    settle_panes(&st);
    follows(&window, "Hidden", "after arrowing into the disclosure");
    let view = st
        .split
        .preview_scroller()
        .and_then(|sw| sw.child())
        .and_downcast::<gtk::TextView>()
        .expect("a preview");
    let (start, end) = view.buffer().bounds();
    assert!(
        crate::saferizer::BufferText::of_range(&view.buffer(), &start, &end)
            .as_str()
            .contains("Hidden"),
        "precondition: the disclosure was opened"
    );
    // Whatever asks next, a later scroll or a rebuild of the list, gets the same answer.
    super::apply_scroll_spy(&window);
    follows(
        &window,
        "Hidden",
        "and when the highlight is worked out again",
    );
}

#[gtktest::test]
fn each_arrow_press_moves_one_row_in_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    walk("preview");
}

#[gtktest::test]
fn each_arrow_press_moves_one_row_in_edit() {
    let _teardown = crate::window::testkit::Teardown::new();
    walk("edit");
}

#[gtktest::test]
fn each_arrow_press_moves_one_row_side_by_side() {
    let _teardown = crate::window::testkit::Teardown::new();
    walk("split");
}

#[gtktest::test]
fn hurried_arrow_presses_move_one_row_each_in_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    hurry("preview");
}

#[gtktest::test]
fn hurried_arrow_presses_move_one_row_each_in_edit() {
    let _teardown = crate::window::testkit::Teardown::new();
    hurry("edit");
}

#[gtktest::test]
fn hurried_arrow_presses_move_one_row_each_side_by_side() {
    let _teardown = crate::window::testkit::Teardown::new();
    hurry("split");
}

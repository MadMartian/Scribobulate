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

/// An 80-row table under a heading, then 120 filler paragraphs; `query_at` names the
/// paragraphs that hold the query.
fn long_table_fixture(query_at: &[usize]) -> String {
    let mut md = String::from("# Long table\n\n| Row | Note |\n| --- | --- |\n");
    for r in 0..80 {
        md.push_str(&format!("| {r} | plain |\n"));
    }
    md.push('\n');
    for i in 0..120 {
        let word = if query_at.contains(&i) {
            QUERY
        } else {
            "filler"
        };
        md.push_str(&format!("Paragraph {i} holds {word}.\n\n"));
    }
    md
}

/// The view's anchored table: its buffer line, and every cell with the buffer-space
/// band `[top, bottom)` of its row and the y of its text, read from the cells' own
/// allocations — the slots the table hands its cells, not the geometry
/// `cells_on_top_row` reads — so the band is an independent oracle.
struct TableRows {
    line: i32,
    cells: Vec<(String, (f64, f64), f64)>,
}

fn table_rows(view: &crate::codeview::CodePreviewView) -> TableRows {
    let targets = crate::preview::cell_search_targets(view);
    let (anchor_off, _) = targets.first().expect("the fixture has a table");
    let it = view.buffer().iter_at_offset(*anchor_off);
    let (table_top, _) = view.line_yrange(&it);
    let cells = targets
        .iter()
        .map(|(_, label)| {
            let slot = label.allocation();
            let table = label
                .ancestor(crate::widgets::table::ScribTableWidget::static_type())
                .expect("a cell lives in its table");
            let (_, text_y) = label
                .translate_coordinates(&table, 0.0, 0.0)
                .expect("the cell is placed in its table");
            let top = f64::from(table_top + slot.y());
            (
                label.text().to_string(),
                (top, top + f64::from(slot.height())),
                f64::from(table_top) + text_y,
            )
        })
        .collect();
    TableRows {
        line: it.line(),
        cells,
    }
}

/// Hand the view its reader the way the wheel does: the view's own scroll controller
/// sees the event (and so marks the scroll as the reader's), then the adjustment moves.
fn scroll_like_a_reader(view: &crate::codeview::CodePreviewView, to: f64) {
    let wheel = view
        .observe_controllers()
        .iter::<gtk::glib::Object>()
        .find_map(|c| c.ok().and_downcast::<gtk::EventControllerScroll>())
        .expect("the preview has its own scroll controller");
    let _: bool = wheel.emit_by_name("scroll", &[&0.0f64, &1.0f64]);
    crate::saferizer::scrollpos::jump(&view.vadjustment().expect("a scroller"), to);
}

/// TDD 23.16's "to the row they were reading", at EVERY position in a themed table, not
/// only at one a Find step puts there. A touchpad scrolls by the pixel and the wheel by
/// a page-derived step, so the reader stops anywhere, and a third of each row of a
/// themed table is padding and border around its text. The row was read from the text
/// boxes, so a position in that band named no row and Back went to the table's header
/// (release testing on macOS, row 17 of sdd/TDD.md's contents table). MEASURED before
/// the fix: 819 of this table's 2349 positions named the wrong row.
#[gtktest::test]
fn every_position_in_a_themed_table_names_the_row_it_is_on() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _sheet = crate::window::testkit::ThemeSheet::install(&crate::theme::active());
    let win = preview_window("tableband", &long_table_fixture(&[]));
    let view = view_of(&win);
    let (anchor_off, row) = crate::preview::cell_search_targets(&view)
        .into_iter()
        .find(|(_, label)| label.text() == "30")
        .expect("the table's row 30");
    #[expect(
        clippy::disallowed_methods,
        reason = "a test fixture laying the table out under the viewport"
    )]
    view.scroll_to_cell_offset(anchor_off, &row);
    settled(&view);
    let rows = table_rows(&view);
    assert!(
        rows.cells
            .iter()
            .any(|(_, (top, _), text_y)| text_y - top >= 2.0),
        "precondition: the theme pads the cells, so a row's text does not fill its band \
         ({:?})",
        rows.cells.first()
    );
    let (table_top, table_bottom) = rows
        .cells
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), (_, (top, bottom), _)| {
            (lo.min(*top), hi.max(*bottom))
        });
    let adj = view.vadjustment().expect("a scroller");
    let last = table_bottom.min(adj.upper() - adj.page_size());
    let mut wrong = Vec::new();
    let mut px = table_top;
    while px < last {
        // A touchpad leaves a fraction in the value.
        let value = px + 0.37;
        crate::saferizer::scrollpos::jump(&adj, value);
        let mut expected: Vec<&str> = rows
            .cells
            .iter()
            .filter(|(_, (top, bottom), _)| *top <= value && value < *bottom && *top > table_top)
            .map(|(text, _, _)| text.as_str())
            .collect();
        let mut named: Vec<String> = view
            .cells_on_top_row(rows.line)
            .iter()
            .map(|l| l.text().to_string())
            .collect();
        expected.sort_unstable();
        named.sort_unstable();
        if named != expected {
            wrong.push((value, expected.join("|"), named.join("|")));
        }
        px += 1.0;
    }
    assert!(
        wrong.is_empty(),
        "{} of {} positions in the table name the wrong row (value, row, named): {:?}",
        wrong.len(),
        (last - table_top).ceil(),
        &wrong[..wrong.len().min(8)]
    );
}

/// TDD 23.16's "to where they were reading before the search", for a reader who was
/// reading down a long table. The table is one buffer line, so the departure recorded
/// only that line and Back put the table's header row at the top (release testing,
/// row 17 of sdd/TDD.md's contents table). Back now returns to the row — including
/// from a position between two rows' text, where a touchpad stops as readily as
/// anywhere, under the theme that puts padding and a border there.
#[gtktest::test]
fn back_returns_to_the_row_of_a_table_the_reader_was_reading() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _sheet = crate::window::testkit::ThemeSheet::install(&crate::theme::active());
    let win = preview_window("tablerow", &long_table_fixture(&[60, 100]));
    let view = view_of(&win);
    let (anchor_off, row) = crate::preview::cell_search_targets(&view)
        .into_iter()
        .find(|(_, label)| label.text() == "30")
        .expect("the table's row 30");
    #[expect(
        clippy::disallowed_methods,
        reason = "a test fixture putting row 30 where a Find step would"
    )]
    view.scroll_to_cell_offset(anchor_off, &row);
    // Where Back must land: row 30 put at the top as a Find step puts a cell there.
    let start = settled(&view);
    let table_line = view.buffer().iter_at_offset(anchor_off).line();
    assert_eq!(
        start.0, table_line,
        "precondition: the table is the top line"
    );
    let (table_top, _) = view.line_yrange(&view.buffer().iter_at_offset(anchor_off));
    assert!(
        start.1 > f64::from(table_top) + 200.0,
        "precondition: the reader is well down the table ({start:?}, table top {table_top})"
    );
    // The reader scrolls on into row 30's lower padding and border: still row 30, but
    // below its text.
    let (_, (_, band_bottom), text_y) = table_rows(&view)
        .cells
        .into_iter()
        .find(|(text, _, _)| text == "30")
        .expect("row 30's cell");
    let text_bottom = text_y + f64::from(row.height());
    assert!(
        band_bottom - text_bottom >= 2.0,
        "precondition: row 30 has padding below its text ({text_bottom} .. {band_bottom})"
    );
    scroll_like_a_reader(&view, band_bottom - 1.63);
    let reading = settled(&view);
    assert!(
        reading.1 > text_bottom && reading.1 < band_bottom,
        "precondition: the reader is between row 30's text and row 31 ({reading:?})"
    );

    search(&win, QUERY);
    act(&win, "find-next");
    until_readout(&win, "1 of 2", "the first step");
    act(&win, "find-next");
    until_readout(&win, "2 of 2", "the second step");
    act(&win, "nav-back");
    until_readout(&win, "1 of 2", "Back to the first match");
    act(&win, "nav-back");
    assert_eq!(
        settled(&view),
        start,
        "Back returns to the row the reader was reading, not the table's header"
    );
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

/// Move `view`'s scrollbar to `to` the way a thumb drag does: the bar's `GtkRange`
/// emits `change-value` for each motion and its class handler writes the adjustment. A
/// trough click and the wheel over the bar go through the same signal.
fn drag_the_scrollbar(win: &ApplicationWindow, to: f64) {
    let range = active(win)
        .split
        .preview_scroller()
        .expect("a preview pane")
        .vscrollbar()
        .first_child()
        .and_downcast::<gtk::Range>()
        .expect("a scrollbar draws itself with a range");
    let _: bool = range.emit_by_name("change-value", &[&gtk::ScrollType::Jump, &to]);
}

/// TDD 23.16's "however they got there — … the scrollbar", for a reader who already has
/// a search behind them. The preview's reading line is then a recorded target (the
/// place Back last landed), and the drag has to replace it: before the fix it did not,
/// because the click gesture meant to tell the view a hand was on the scrollbar never
/// fired (the range claims the press), so the second search stamped the target as where the reader stood and Back
/// returned there.
#[gtktest::test]
fn back_returns_to_a_position_reached_with_the_scrollbar() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = preview_window("scrollbar", &long_table_fixture(&[90, 100]));
    let view = view_of(&win);

    search(&win, QUERY);
    act(&win, "find-next");
    until_readout(&win, "1 of 2", "the first search to reach its match");
    act(&win, "nav-back");
    let before = settled(&view);

    let target = view
        .buffer()
        .iter_at_line(before.0 + 60)
        .expect("a line well below");
    let (y, _) = view.line_yrange(&target);
    drag_the_scrollbar(&win, f64::from(y));
    let dragged = live_top(&view);
    assert!(
        dragged > before.0 + 40,
        "precondition: the drag moved the preview ({before:?} to line {dragged})"
    );
    assert_eq!(
        view.reading_line(),
        dragged,
        "the preview's reading line follows a scrollbar drag"
    );

    act(&win, "find-next");
    act(&win, "nav-back");
    assert_eq!(
        settled_top(&view),
        dragged,
        "Back returns to where the drag left the reader"
    );
}

/// A split window over `md` with both panes laid out to a real scroll range and the
/// open-time restores run.
fn split_window(suffix: &str, md: &str) -> ApplicationWindow {
    let app = test_app(&format!(
        "com.extollit.scribobulate.integrationtest.findnavsplit{suffix}"
    ));
    let win = crate::window::new_window(&app, "IT-findnavsplit", md, None);
    crate::window::change_action_state(&win, "view-mode", &"split".to_variant());
    win.set_default_size(1000, 600);
    win.present();
    let st = active(&win);
    crate::testpump::until(
        Clock::Frame,
        "both panes to report a scrollable range",
        || {
            let ed = st.split.editor_scroller().vadjustment();
            let pv = st.split.preview_scroller().map(|sw| sw.vadjustment());
            ed.page_size() > 0.0
                && ed.upper() > 2.0 * ed.page_size()
                && pv.is_some_and(|a| a.page_size() > 0.0 && a.upper() > 2.0 * a.page_size())
        },
    );
    let view = view_of(&win);
    crate::testpump::until(Clock::Frame, "the open-time restore to run", || {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        view.imp().scroll_idle.borrow().is_none()
    });
    win
}

/// The line at the top of the editor's real viewport.
fn editor_top(st: &TabState) -> i32 {
    let off = crate::saferizer::viewport::ViewportTopIter::top_offset(&st.editor);
    st.editor_buf.iter_at_offset(off).line()
}

/// Wait until the editor's top line is `line`. The wait is the assertion: a
/// programmatic scroll lands over later frames, so a read taken at a guessed moment
/// measures the moment.
fn until_editor_top(st: &TabState, line: i32, what: &str) {
    crate::testpump::until(
        Clock::Frame,
        &format!("{what} (the editor's top line at {line})"),
        || editor_top(st) == line,
    );
}

fn caret(st: &TabState) -> (i32, i32) {
    let it = st.editor_buf.iter_at_mark(&st.editor_buf.get_insert());
    (it.line(), it.line_offset())
}

/// TDD 23.16 in the side-by-side view, reading the editor: release testing scrolled
/// the editor with the wheel, clicked in it, searched, stepped twice and pressed Back
/// twice — and the editor went to the top of the document with the caret left on the
/// first match, where the editor-only view returned to the line and the caret.
#[gtktest::test]
fn back_in_the_split_view_returns_the_editor_to_where_the_reader_was() {
    let _teardown = crate::window::testkit::Teardown::new();
    let mut md = String::from("# Split\n\n");
    for i in 0..400 {
        let word = if i == 250 || i == 330 {
            QUERY
        } else {
            "filler"
        };
        md.push_str(&format!("Paragraph {i} holds {word}.\n\n"));
    }
    let win = split_window("editor", &md);
    let st = active(&win);

    // The wheel over the editor: the editor becomes the driver and its adjustment moves.
    let top = 120;
    st.scroll.driver.set(crate::winstate::ScrollDriver::Editor);
    let target = st.editor_buf.iter_at_line(top).expect("the line exists");
    let (y, _) = st.editor.line_yrange(&target);
    crate::saferizer::scrollpos::jump(&st.split.editor_scroller().vadjustment(), f64::from(y));
    until_editor_top(&st, top, "precondition: the wheel scrolled the editor");
    // The click: the caret on a line below the top.
    let click = st
        .editor_buf
        .iter_at_line_offset(top + 6, 4)
        .expect("a line on screen");
    st.editor_buf.place_cursor(&click);

    search(&win, QUERY);
    let first_line = 2 + 2 * 250;
    let second_line = 2 + 2 * 330;
    let current_line = || {
        super::testkit::current_match(&st.editor_buf)
            .map(|(start, _)| st.editor_buf.iter_at_offset(start).line())
    };
    act(&win, "find-next");
    assert_eq!(current_line(), Some(first_line), "the first step");
    act(&win, "find-next");
    assert_eq!(current_line(), Some(second_line), "the second step");
    act(&win, "nav-back");
    assert_eq!(current_line(), Some(first_line), "Back to the first match");
    act(&win, "nav-back");
    until_editor_top(
        &st,
        top,
        "Back returns the editor to the line the reader was reading, not the document's top",
    );
    assert_eq!(
        caret(&st),
        (top + 6, 4),
        "and the caret to where the reader clicked"
    );
    assert!(!enabled(&win, "nav-back"), "with nothing before it");
}

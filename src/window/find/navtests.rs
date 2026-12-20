//! TDD 23.16 — each Find step to a match is a Back/Forward navigation, in every view.
//!
//! Its own module, like `bartests`, because `window/find.rs` is already the largest
//! file in the tree and these drive the bar and the history, not the search.
//!
//! The preview bodies read the preview's tracked reading line, which a programmatic
//! scroll records synchronously, so they need no presented window. The editor's top
//! line comes from its real viewport, so the editor bodies present a sized window and
//! pump frames until each scroll has landed (the shape of `navhistory::editview_tests`).

use super::super::testkit::test_app;
use super::testkit::{readout_now, search, type_query, until_readout};
use crate::testpump::Clock;
use crate::winstate::{chrome, state, FocusedPane, TabState};
use gtk::prelude::*;
use gtk::ApplicationWindow;
use std::rc::Rc;

/// Paragraphs in [`fixture`], and the ones that hold the query — far enough apart that
/// each match is off screen while the one before it is in view, and none near enough
/// to the end that a line could not be scrolled to the top.
const PARAGRAPHS: i32 = 600;
const MATCHED: [i32; 3] = [100, 300, 500];
const QUERY: &str = "alpha";

/// Source line of paragraph `i`: a heading and a blank line, then one paragraph and
/// one blank line each.
fn source_line(i: i32) -> i32 {
    2 + 2 * i
}

/// The column the query starts at in a matched paragraph's line.
const MATCH_COL: i32 = "Paragraph 100 holds ".len() as i32;

fn fixture() -> String {
    let mut md = String::from("# Find history\n\n");
    for i in 0..PARAGRAPHS {
        if MATCHED.contains(&i) {
            md.push_str(&format!("Paragraph {i} holds {QUERY} here.\n\n"));
        } else {
            md.push_str(&format!("Paragraph {i} is filler.\n\n"));
        }
    }
    md
}

/// A window over `md` in `mode`; presented and laid out when `present` is set.
fn window_over(suffix: &str, md: &str, mode: &str, present: bool) -> ApplicationWindow {
    let app = test_app(&format!(
        "com.extollit.scribobulate.integrationtest.findnav{suffix}"
    ));
    let win = crate::window::new_window(&app, "IT-findnav", md, None);
    crate::window::change_action_state(&win, "view-mode", &mode.to_variant());
    if present {
        win.set_default_size(1000, 600);
        win.present();
        let st = active(&win);
        crate::testpump::until(
            Clock::Frame,
            "the panes to report a scrollable range",
            || {
                let editor = st.split.editor_scroller().vadjustment();
                let editor_ready = editor.page_size() > 0.0 && editor.upper() > editor.page_size();
                let preview_ready = st.split.preview_scroller().is_none_or(|sw| {
                    let adj = sw.vadjustment();
                    adj.page_size() > 0.0 && adj.upper() > adj.page_size()
                });
                editor_ready && preview_ready
            },
        );
    }
    win
}

fn active(win: &ApplicationWindow) -> Rc<TabState> {
    state(win).expect("the window has an active tab")
}

/// Whether `win.<name>` is enabled, read through the action map the menu reads.
fn enabled(win: &ApplicationWindow, name: &str) -> bool {
    win.lookup_action(name)
        .expect("the action is registered")
        .is_enabled()
}

fn act(win: &ApplicationWindow, name: &str) {
    WidgetExt::activate_action(win, &format!("win.{name}"), None)
        .unwrap_or_else(|e| panic!("win.{name} activates: {e}"));
}

fn preview_view(win: &ApplicationWindow) -> crate::codeview::CodePreviewView {
    crate::window::zoom::get_preview_view(win).expect("the view mode shows a preview")
}

/// The preview buffer line rendering matched paragraph `i`.
fn preview_line_of(view: &crate::codeview::CodePreviewView, i: i32) -> i32 {
    let needle = format!("Paragraph {i} holds");
    view.buffer()
        .start_iter()
        .forward_search(&needle, gtk::TextSearchFlags::empty(), None)
        .map(|(start, _)| start.line())
        .expect("the paragraph is rendered")
}

/// Put the preview reader at `line` the way a scroll does, as the preview's own lead.
fn park_preview(st: &TabState, line: i32) {
    crate::window::panescroll::preview_to_line(st, line);
    let sw = st.split.preview_scroller().expect("a preview");
    crate::testpump::until(
        Clock::Frame,
        "the preview to settle where it was parked",
        || crate::preview::preview_top_line(&sw) == Some(line),
    );
}

fn editor_top(st: &TabState) -> i32 {
    let top = crate::saferizer::viewport::ViewportTopIter::top_offset(&st.editor);
    st.editor_buf.iter_at_offset(top).line()
}

fn caret(st: &TabState) -> (i32, i32) {
    let it = st.editor_buf.iter_at_mark(&st.editor_buf.get_insert());
    (it.line(), it.line_offset())
}

/// Wait for the editor to show `line` at the top with the caret at `at`.
fn until_editor_at(st: &TabState, line: i32, at: (i32, i32), what: &str) {
    crate::testpump::until(Clock::Frame, what, || {
        editor_top(st) == line && caret(st) == at
    });
}

/// TDD 23.16 in the preview: two steps, then Back to the first match, Back to where the
/// reader was before the search, and Forward over both again. The second step is Enter
/// in the find field, the bar's own spelling of Find Next.
///
/// MUTATION-CHECKED: dropping the recording from `find::follow_landing`'s arrival arm
/// fails it (Back is never enabled), and so does dropping `NavSpot::Match`'s arm from
/// `traverse::restore_place`'s preview branch (Back leaves the preview on the second
/// match).
#[gtktest::test]
fn find_steps_in_the_preview_walk_back_and_forward() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_over("preview", &fixture(), "preview", false);
    let st = active(&win);
    let view = preview_view(&win);
    let start = 40;
    park_preview(&st, start);
    let [m1, m2] = [
        preview_line_of(&view, MATCHED[0]),
        preview_line_of(&view, MATCHED[1]),
    ];

    search(&win, QUERY);
    assert!(
        !enabled(&win, "nav-back"),
        "typing the query records nothing"
    );
    act(&win, "find-next");
    st.chrome().find_entry.emit_by_name::<()>("activate", &[]);
    assert_eq!(
        view.reading_line(),
        m2,
        "precondition: two steps reached the second match"
    );
    assert!(
        enabled(&win, "nav-back"),
        "each step to a match is a navigation"
    );

    act(&win, "nav-back");
    assert_eq!(
        view.reading_line(),
        m1,
        "Back returns to the previous match"
    );
    act(&win, "nav-back");
    assert_eq!(
        view.reading_line(),
        start,
        "and from the first, to where the reader was"
    );
    assert!(
        !enabled(&win, "nav-back"),
        "nothing lies behind the search's start"
    );

    act(&win, "nav-forward");
    assert_eq!(
        view.reading_line(),
        m1,
        "Forward returns to the match Back left"
    );
    act(&win, "nav-forward");
    assert_eq!(view.reading_line(), m2);
    assert!(!enabled(&win, "nav-forward"));
}

/// TDD 23.16 in the editor-only view: Find Next twice, pressed back to back, then Back
/// lands the caret on the first match with its line at the top, and again on the
/// reader's own place; Forward returns. Find Previous, Shift+Enter's action, steps
/// back and records too.
///
/// The two steps are deliberately pressed without waiting for the first one's scroll:
/// a reader who does that leaves the editor still on its way to the first match, and
/// an entry stamped from the viewport there would send Back to the search's start.
///
/// MUTATION-CHECKED: each of these fails it — dropping the recording from
/// `find::do_find_next` (Back is never enabled); making
/// `winstate::find_departure_stamp` always take the live reading (the first match's
/// entry is stamped with the editor's pre-scroll top, and Back never lands on the
/// match); and dropping `NavSpot::Match`'s arm from `traverse::restore_in_editor`.
#[gtktest::test]
fn find_steps_in_the_editor_only_view_walk_back_and_forward() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_over("edit", &fixture(), "edit", true);
    let st = active(&win);
    let (start, held) = (30, (34, 4));
    let it = st
        .editor_buf
        .iter_at_line_offset(held.0, held.1)
        .expect("the caret position exists");
    st.editor_buf.place_cursor(&it);
    crate::window::panescroll::editor_to_line(&st, start);
    until_editor_at(
        &st,
        start,
        held,
        "the editor to settle where the reader parked it",
    );
    let m1 = source_line(MATCHED[0]);

    search(&win, QUERY);
    act(&win, "find-next");
    act(&win, "find-next");
    assert_eq!(
        editor_current(&st),
        Some(editor_match(&st, MATCHED[1])),
        "precondition: two steps reached the second match"
    );
    assert!(
        enabled(&win, "nav-back"),
        "each step to a match is a navigation"
    );

    act(&win, "nav-back");
    until_editor_at(&st, m1, (m1, MATCH_COL), "Back to land on the first match");
    act(&win, "nav-back");
    until_editor_at(&st, start, held, "Back to return to where the reader was");
    assert!(!enabled(&win, "nav-back"));

    act(&win, "nav-forward");
    until_editor_at(
        &st,
        m1,
        (m1, MATCH_COL),
        "Forward to return to the first match",
    );

    // From the first match, Find Previous wraps to the last: a step, so it records
    // and discards the forward trail as any new navigation does (TDD 23.4).
    act(&win, "find-previous");
    assert_eq!(
        editor_current(&st),
        Some(editor_match(&st, MATCHED[2])),
        "precondition: Find Previous wrapped"
    );
    assert!(
        !enabled(&win, "nav-forward"),
        "a new step discards the forward trail"
    );
    act(&win, "nav-back");
    until_editor_at(&st, m1, (m1, MATCH_COL), "Back from Find Previous's match");
}

/// TDD 23.16 side by side, searching the editor: a match recorded in the editor is
/// honoured by the preview, which leads the traversal, so Back and Forward land the
/// preview on the line that renders the match.
///
/// MUTATION-CHECKED: dropping `NavSpot::Match`'s arm from `traverse::restore_place`'s
/// preview branch fails it on the first Back; so do dropping the recording from
/// `find::do_find_next` and making `winstate::find_departure_stamp` always take the
/// live reading.
#[gtktest::test]
fn find_steps_side_by_side_walk_back_and_forward_in_the_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_over("split", &fixture(), "split", true);
    let st = active(&win);
    let view = preview_view(&win);
    let ch = chrome(&win).expect("window chrome");
    let start = 40;
    park_preview(&st, start);
    let [m1, m2] = [
        preview_line_of(&view, MATCHED[0]),
        preview_line_of(&view, MATCHED[1]),
    ];

    search(&win, QUERY);
    assert_eq!(
        ch.focused_pane.get(),
        FocusedPane::Editor,
        "precondition: the editor is the pane searched"
    );
    act(&win, "find-next");
    act(&win, "find-next");
    assert_eq!(
        editor_current(&st),
        Some(editor_match(&st, MATCHED[1])),
        "precondition: two steps"
    );

    act(&win, "nav-back");
    assert_eq!(
        view.reading_line(),
        m1,
        "Back lands the preview on the first match"
    );
    act(&win, "nav-back");
    assert_eq!(
        view.reading_line(),
        start,
        "and then on where the reader was"
    );
    act(&win, "nav-forward");
    act(&win, "nav-forward");
    assert_eq!(
        view.reading_line(),
        m2,
        "Forward walks back out to the second match"
    );
}

/// TDD 23.16 — a step that lands on the match the reader is already on adds no entry:
/// with one match in the document, Find Next wraps onto it again and again, and one
/// Back still reaches the search's start.
///
/// MUTATION-CHECKED: making `NavHistory::record_jump` skip its already-current test
/// fails it (the repeat landings become stops between the reader and the start).
#[gtktest::test]
fn landing_on_the_current_match_again_adds_no_entry() {
    let _teardown = crate::window::testkit::Teardown::new();
    let md = fixture().replace(" holds alpha ", " holds beta ").replacen(
        "Paragraph 300 holds beta ",
        "Paragraph 300 holds alpha ",
        1,
    );
    let win = window_over("same", &md, "preview", false);
    let st = active(&win);
    let view = preview_view(&win);
    park_preview(&st, 40);

    search(&win, QUERY);
    for _ in 0..3 {
        act(&win, "find-next");
    }
    act(&win, "find-previous");
    act(&win, "nav-back");
    assert_eq!(
        view.reading_line(),
        40,
        "one Back reaches the search's start"
    );
    assert!(
        !enabled(&win, "nav-back"),
        "the repeat landings on the one match added nothing to walk back through"
    );
}

/// TDD 23.16 — typing in the find field and Replace All record nothing.
///
/// The replacement still contains the query, so matches remain after Replace All and a
/// step taken at its end would land on one: replacing with text that no longer matches
/// leaves such a step nowhere to go, and this body then passed with it in place
/// (measured).
///
/// MUTATION-CHECKED: making `replace_all_matches` end with a step (`do_find_next`)
/// fails it.
#[gtktest::test]
fn typing_and_replace_all_record_nothing() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_over("replaceall", &fixture(), "edit", false);
    let st = active(&win);
    crate::window::actions::simple_action(&win, "find-replace")
        .expect("win.find-replace is registered")
        .activate(None);
    for query in ["al", "alp", QUERY] {
        type_query(&win, query);
    }
    assert!(!enabled(&win, "nav-back"), "typing records nothing");

    super::replace_all_matches(&win, &st, "alphas");
    assert!(
        st.editor_text().matches("holds alphas here").count() == MATCHED.len(),
        "precondition: Replace All replaced every match"
    );
    assert!(!enabled(&win, "nav-back"), "Replace All records nothing");
}

/// TDD 23.16 — Replace moves on to the next match, and that move is a step: Back
/// returns to the match just replaced, then to where the reader was.
///
/// The text Back lands on is no longer a match, so it is not made Find's current match:
/// the caret goes to it and Find carries on from where it was. Mutation check: making
/// `adopt_editor_match_at` take the engine's next match without checking it starts there
/// fails the last assertion.
#[gtktest::test]
fn a_replace_that_moves_on_records_the_next_match() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_over("replace", &fixture(), "edit", true);
    let st = active(&win);
    crate::window::actions::simple_action(&win, "find-replace")
        .expect("win.find-replace is registered")
        .activate(None);
    type_query(&win, QUERY);
    let [m1, m2, _] = MATCHED.map(source_line);

    act(&win, "find-next");
    super::replace_current_match(&win, &st, "omega");
    assert_eq!(
        editor_current(&st).map(|(start, _)| st.editor_buf.iter_at_offset(start).line()),
        Some(m2),
        "precondition: Replace moved on"
    );

    act(&win, "nav-back");
    until_editor_at(&st, m1, (m1, MATCH_COL), "Back to the match just replaced");
    assert_eq!(
        editor_current(&st).map(|(start, _)| st.editor_buf.iter_at_offset(start).line()),
        Some(m2),
        "replaced text is not a match, so Find carries on from where it was"
    );
    assert!(
        enabled(&win, "nav-back"),
        "and the search's start is behind it"
    );

    act(&win, "find-next");
    let last = Some(editor_match(&st, MATCHED[2]));
    assert_eq!(editor_current(&st), last, "precondition: on the last match");
    super::adopt_editor_match_at(&st, editor_match(&st, MATCHED[0]).0);
    assert_eq!(editor_current(&st), last, "no match starts there");
}

/// Give the preview the keyboard focus as a click would, and return once the window
/// records it as the pane Find searches.
fn focus_preview(win: &ApplicationWindow, view: &crate::codeview::CodePreviewView) {
    GtkWindowExt::set_focus(win, None::<&gtk::Widget>);
    view.grab_focus();
    let ch = chrome(win).expect("window chrome");
    crate::testpump::until(
        Clock::Idle,
        "the window to record the preview as the focused pane",
        || ch.focused_pane.get() == FocusedPane::Preview,
    );
}

/// The editor's current match as Find marks it, as buffer char offsets.
fn editor_current(st: &TabState) -> Option<(i32, i32)> {
    super::testkit::current_match(&st.editor_buf)
}

/// The editor buffer range of the query in matched paragraph `i`.
fn editor_match(st: &TabState, i: i32) -> (i32, i32) {
    let start = st
        .editor_buf
        .iter_at_line_offset(source_line(i), MATCH_COL)
        .expect("the match's line exists")
        .offset();
    (start, start + QUERY.chars().count() as i32)
}

/// TDD 23.16 in the preview: after Back lands on a match, Find steps on from THAT match
/// — Next to the one after it, Previous to the one before (wrapping from the first) —
/// and the readout names it as current from the moment Back lands.
///
/// Before, Find's cursor stayed on the match Back left, so Next from the first match
/// went to the third and skipped the second.
///
/// MUTATION-CHECKED: dropping the `adopt_traversed_match` call from
/// `navhistory::traverse` fails it on the readout after Back ("2 of 3"), and making
/// `adopt_preview_match` mark the hit without storing the cursor fails it on Find Next
/// (the third match).
#[gtktest::test]
fn after_back_find_steps_on_from_the_match_landed_on_in_the_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_over("adoptpreview", &fixture(), "preview", false);
    let st = active(&win);
    let view = preview_view(&win);
    park_preview(&st, 40);
    let [m1, m2, m3] = MATCHED.map(|i| preview_line_of(&view, i));

    search(&win, QUERY);
    act(&win, "find-next");
    act(&win, "find-next");
    act(&win, "nav-back");
    assert_eq!(
        view.reading_line(),
        m1,
        "precondition: Back reached the first match"
    );
    assert_eq!(
        readout_now(&win),
        "1 of 3",
        "the match Back landed on is Find's current match"
    );

    act(&win, "find-next");
    assert_eq!(
        view.reading_line(),
        m2,
        "Find Next goes to the match after the one Back landed on"
    );
    assert_eq!(readout_now(&win), "2 of 3");

    act(&win, "nav-back");
    act(&win, "find-previous");
    assert_eq!(
        view.reading_line(),
        m3,
        "Find Previous from the first match wraps to the last"
    );
    assert_eq!(readout_now(&win), "3 of 3");
}

/// TDD 23.16 in the editor-only view: Back lands the caret on a match, and that match is
/// marked as a step would mark it, so Find Next goes to the match after it rather
/// than re-finding the one under the caret and only selecting it.
///
/// MUTATION-CHECKED: dropping the `adopt_traversed_match` call from
/// `navhistory::traverse` fails it on the current match after Back, and so does dropping the
/// `editorhit::set` from `adopt_editor_match_at`.
#[gtktest::test]
fn after_back_find_steps_on_from_the_match_landed_on_in_the_editor_only_view() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_over("adoptedit", &fixture(), "edit", true);
    let st = active(&win);
    let m1 = source_line(MATCHED[0]);

    search(&win, QUERY);
    act(&win, "find-next");
    act(&win, "find-next");
    act(&win, "nav-back");
    until_editor_at(&st, m1, (m1, MATCH_COL), "Back to land on the first match");
    assert_eq!(
        editor_current(&st),
        Some(editor_match(&st, MATCHED[0])),
        "the match Back landed on is marked as Find's current match"
    );
    until_readout(
        &win,
        "1 of 3",
        "the readout to name the match Back landed on",
    );

    act(&win, "find-next");
    assert_eq!(
        editor_current(&st),
        Some(editor_match(&st, MATCHED[1])),
        "Find Next goes to the match after the one Back landed on"
    );
}

/// TDD 23.16 side by side with the editor searched: Back lands the preview on the match
/// (it leads the traversal), and the editor, the pane Find searches, takes the match as
/// its current one, so Find Next goes to the match after it.
///
/// MUTATION-CHECKED: dropping the `adopt_traversed_match` call from
/// `navhistory::traverse` fails it on the current match after Back, and so does dropping the
/// `editorhit::set` from `adopt_editor_match_at`.
#[gtktest::test]
fn after_back_find_steps_on_from_the_match_side_by_side_in_the_editor() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_over("adoptspliteditor", &fixture(), "split", true);
    let st = active(&win);
    let view = preview_view(&win);
    park_preview(&st, 40);
    let m1 = preview_line_of(&view, MATCHED[0]);

    search(&win, QUERY);
    act(&win, "find-next");
    act(&win, "find-next");
    act(&win, "nav-back");
    assert_eq!(
        view.reading_line(),
        m1,
        "precondition: Back reached the first match"
    );
    assert_eq!(
        editor_current(&st),
        Some(editor_match(&st, MATCHED[0])),
        "the editor's current match is the one Back landed on"
    );

    act(&win, "find-next");
    assert_eq!(
        editor_current(&st),
        Some(editor_match(&st, MATCHED[1])),
        "Find Next goes to the match after the one Back landed on"
    );
}

/// TDD 23.16 side by side with the preview searched: the preview takes the match Back
/// landed on as its current one.
///
/// MUTATION-CHECKED: dropping the `adopt_traversed_match` call from
/// `navhistory::traverse` fails it on the readout after Back ("2 of 3"), and making
/// `adopt_preview_match` mark the hit without storing the cursor fails it on Find Next
/// (the third match).
#[gtktest::test]
fn after_back_find_steps_on_from_the_match_side_by_side_in_the_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_over("adoptsplitpreview", &fixture(), "split", true);
    let st = active(&win);
    let view = preview_view(&win);
    focus_preview(&win, &view);
    park_preview(&st, 40);
    let [m1, m2] = [
        preview_line_of(&view, MATCHED[0]),
        preview_line_of(&view, MATCHED[1]),
    ];

    search(&win, QUERY);
    assert_eq!(
        chrome(&win).expect("window chrome").focused_pane.get(),
        FocusedPane::Preview,
        "precondition: the preview is the pane searched"
    );
    act(&win, "find-next");
    act(&win, "find-next");
    act(&win, "nav-back");
    assert_eq!(
        view.reading_line(),
        m1,
        "precondition: Back reached the first match"
    );
    assert_eq!(readout_now(&win), "1 of 3");

    act(&win, "find-next");
    assert_eq!(
        view.reading_line(),
        m2,
        "Find Next goes to the match after the one Back landed on"
    );
}

/// TDD 23.16 — when the find field's search no longer finds a match where Back lands,
/// Find is left exactly as it was: no match is made current and the readout is
/// untouched, so Find Next carries on as it did before the press.
///
/// MUTATION-CHECKED: making `adopt_preview_match` take the first hit whatever its
/// position fails it (the cursor moves onto a match Back did not land on).
#[gtktest::test]
fn after_back_a_changed_query_leaves_find_where_it_was() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_over("adoptchanged", &fixture(), "preview", false);
    let st = active(&win);
    let view = preview_view(&win);
    park_preview(&st, 40);
    let m1 = preview_line_of(&view, MATCHED[0]);

    search(&win, QUERY);
    act(&win, "find-next");
    act(&win, "find-next");
    type_query(&win, "filler");
    let (cursor, shown) = (st.find_cursor.get(), readout_now(&win));

    act(&win, "nav-back");
    assert_eq!(
        view.reading_line(),
        m1,
        "Back still lands on the match's place"
    );
    assert_eq!(
        st.find_cursor.get(),
        cursor,
        "a match the search no longer finds is not made current"
    );
    assert_eq!(readout_now(&win), shown, "and the readout is untouched");
}

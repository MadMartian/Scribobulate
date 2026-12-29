//! The selection is the reader's (TDD 11.24): no find control moves it, so *Search in
//! selection* stays available while there is a selection and unavailable while there is
//! none, whatever is searched, stepped to or replaced.

use super::super::testkit::test_app;
use super::testkit::{current_match, search, type_query, until_readout};
use crate::testpump::{until, Clock};
use crate::winstate::state;
use gtk::prelude::*;
use gtk::ApplicationWindow;

/// `alpha` on lines 1, 2 and 4 of the source, and in a table cell.
const DOC: &str = "one alpha here\n\ntwo alpha here\n\nthree plain\n\nfour alpha here\n\n\
                   | Row | Note |\n| --- | --- |\n| 1 | alpha |\n";

fn window_in(suffix: &str, mode: &str) -> (ApplicationWindow, gtk::TextBuffer) {
    let app = test_app(&format!(
        "com.extollit.scribobulate.integrationtest.findsel{suffix}"
    ));
    let win = crate::window::new_window(&app, "IT-findsel", DOC, None);
    crate::window::change_action_state(&win, "view-mode", &mode.to_variant());
    win.set_default_size(900, 600);
    win.present();
    let buf: gtk::TextBuffer = match super::find_target(&win) {
        super::FindTarget::Preview(view) => view.buffer(),
        _ => state(&win).expect("a tab").editor_buf.clone().upcast(),
    };
    (win, buf)
}

fn act(win: &ApplicationWindow, name: &str) {
    crate::window::actions::simple_action(win, name)
        .expect("the action is registered")
        .activate(None);
}

fn toggle(win: &ApplicationWindow, name: &str, on: bool) {
    crate::window::actions::simple_action(win, name)
        .expect("the action is registered")
        .change_state(&on.to_variant());
}

fn in_selection_available(win: &ApplicationWindow) -> bool {
    crate::window::actions::simple_action(win, super::super::findbar::FIND_IN_SELECTION)
        .expect("registered")
        .is_enabled()
}

fn selection(buf: &gtk::TextBuffer) -> Option<(i32, i32)> {
    buf.selection_bounds()
        .map(|(start, end)| (start.offset(), end.offset()))
}

/// Every find control in turn, asserting after each that the selection is `want`, the caret
/// has not moved, and the in-selection control says whether there is one.
fn every_control_leaves_the_selection(
    win: &ApplicationWindow,
    buf: &gtk::TextBuffer,
    want: Option<(i32, i32)>,
) {
    let caret = buf.cursor_position();
    let check = |what: &str| {
        // A span for the two that must not move; nothing announces that nothing happened.
        crate::testpump::drain_for(Clock::Frame, std::time::Duration::from_millis(60));
        assert_eq!(selection(buf), want, "{what}");
        assert_eq!(buf.cursor_position(), caret, "{what}: the caret");
        // Waited for: beside the editor, the preview's selection reaches the control
        // only in the active window, and activation arrives when the display says so.
        until(
            Clock::Frame,
            &format!("{what}: the in-selection control to follow the selection"),
            || in_selection_available(win) == want.is_some(),
        );
    };
    check("to begin with");
    act(win, "find");
    check("opening Find");
    type_query(win, "alpha");
    until_readout(win, "4 matches", "the count");
    check("typing a term");
    for step in ["find-next"; 4].into_iter().chain(["find-previous"]) {
        act(win, step);
        check(step);
    }
    act(win, super::show::DETAILED.trim_start_matches("win."));
    check("Show me");
    for option in ["find-match-case", "find-whole-word", "find-regex"] {
        toggle(win, option, true);
        check(option);
        toggle(win, option, false);
        check(option);
    }
    type_query(win, "zzqqxx");
    until_readout(win, "No matches", "the empty search");
    check("a term with no matches");
    state(win)
        .expect("a tab")
        .chrome()
        .find_entry
        .emit_by_name::<()>("stop-search", &[]);
    check("closing the bar");
}

/// Mutation check: selecting the match in `do_find_next`, or placing the caret in
/// `apply_preview_highlights`, fails here at the first step and at typing respectively.
#[gtktest::test]
fn no_find_control_touches_the_selection() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "preview"] {
        let (win, buf) = window_in(mode, mode);
        every_control_leaves_the_selection(&win, &buf, None);
        // Two paragraphs, so Find does not take it for the term (TDD 11.20).
        let (a, b) = (buf.iter_at_offset(4), buf.iter_at_offset(24));
        buf.select_range(&a, &b);
        every_control_leaves_the_selection(&win, &buf, Some((4, 24)));
    }
}

/// The first Find in a window, opened on a selection that becomes the term (TDD 11.20),
/// keeps it. Mutation: drop `keepselection::prepare` and the selection goes.
#[gtktest::test]
fn the_first_find_on_a_one_line_selection_keeps_it() {
    // The bar slides open, so its field is first realized a frame after it was filled.
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["preview", "edit"] {
        let (win, buf) = window_in(&format!("first{mode}"), mode);
        until(Clock::Frame, "the window to be on screen", || {
            win.is_mapped()
        });
        buf.select_range(&buf.iter_at_offset(4), &buf.iter_at_offset(9));
        act(&win, "find");
        // The span below starts once the field is there to claim the selection.
        until(Clock::Frame, "the find field to be on screen", || {
            state(&win).is_some_and(|st| st.chrome().find_entry.is_mapped())
        });
        crate::testpump::drain_for(Clock::Frame, std::time::Duration::from_millis(300));
        let st = state(&win).expect("a tab");
        assert_eq!(st.chrome().find_entry.text(), "alpha", "{mode}: the term");
        assert_eq!(selection(&buf), Some((4, 9)), "{mode}");
    }
}

/// Confined to the selection, the steps stay in it, show each match, and leave it selected.
#[gtktest::test]
fn stepping_inside_the_selection_keeps_it() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "preview"] {
        let (win, buf) = window_in(&format!("scope{mode}"), mode);
        // The first two paragraphs and their matches.
        let end = buf
            .start_iter()
            .forward_search("plain", gtk::TextSearchFlags::empty(), None)
            .expect("the third paragraph")
            .0
            .offset();
        buf.select_range(&buf.iter_at_offset(0), &buf.iter_at_offset(end));
        search(&win, "alpha");
        until_readout(&win, "4 matches", "the count");
        toggle(&win, super::super::findbar::FIND_IN_SELECTION, true);
        until_readout(&win, "2 matches", "the confined count");
        let mut seen = Vec::new();
        for n in [1, 2, 1] {
            act(&win, "find-next");
            until_readout(&win, &format!("{n} of 2"), "a step inside the selection");
            seen.push(current_match(&buf).expect("the match is shown"));
            assert_eq!(selection(&buf), Some((0, end)), "{mode}: step {n}");
        }
        assert_eq!(seen[0], seen[2], "{mode}: it wraps inside the selection");
        assert!(
            seen[0].0 < seen[1].0 && seen[1].1 <= end,
            "{mode}: {seen:?}"
        );
        assert!(win.has_css_class(super::super::findbar::FINDING_CLASS));
    }
}

/// Replace edits the current match and leaves the reader's selection, and the number
/// follows the match when an edit above it changes how many come before.
#[gtktest::test]
fn replace_and_editing_follow_the_match_not_the_selection() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (win, buf) = window_in("replace", "edit");
    let st = state(&win).expect("a tab");
    let plain = DOC.find("three").expect("in the fixture") as i32;
    buf.select_range(&buf.iter_at_offset(plain), &buf.iter_at_offset(plain + 12));
    search(&win, "alpha");
    until_readout(&win, "4 matches", "the count");
    act(&win, "find-next");
    until_readout(&win, "3 of 4", "the first match past the selection");
    super::replace_current_match(&win, &st, "xalpha");
    until_readout(
        &win,
        "4 of 4",
        "the one after, not the term in the replacement",
    );
    assert_eq!(selection(&buf), Some((plain, plain + 12)), "still selected");
    assert!(crate::saferizer::BufferText::of(&st.editor_buf)
        .into_string()
        .contains("four xalpha here"));

    // Two more matches typed above it: the number is the same match's new one.
    buf.insert(&mut buf.start_iter(), "alpha alpha ");
    until(Clock::Idle, "the readout to follow the match", || {
        super::testkit::readout_now(&win) == "6 of 6"
    });
}

/// Side by Side, searching either pane: the selection there survives every control.
///
/// Mutation check: selecting the match in `do_find_next` fails the editor half, and in
/// `apply_preview_highlights` the preview's.
#[gtktest::test]
fn stepping_side_by_side_keeps_the_selection() {
    let _teardown = crate::window::testkit::Teardown::new();
    for preview in [false, true] {
        let (win, _) = window_in(if preview { "splitpv" } else { "splited" }, "split");
        let st = state(&win).expect("a tab");
        let view = crate::window::zoom::get_preview_view(&win).expect("a preview");
        let pane: gtk::TextView = if preview {
            view.upcast()
        } else {
            st.editor.clone().upcast()
        };
        let want = if preview {
            crate::winstate::FocusedPane::Preview
        } else {
            crate::winstate::FocusedPane::Editor
        };
        pane.grab_focus();
        until(Clock::Frame, "the pane to hold the keyboard", || {
            st.chrome().focused_pane.get() == want
        });
        let buf = pane.buffer();
        buf.select_range(&buf.iter_at_offset(4), &buf.iter_at_offset(24));
        every_control_leaves_the_selection(&win, &buf, Some((4, 24)));
    }
}

/// An edit that stops the current match from matching takes its highlight away.
///
/// Mutation check: painting `range` rather than `matching` in `editorhit::paint` leaves
/// the highlight on the edited word.
#[gtktest::test]
fn the_highlight_goes_when_the_text_no_longer_matches() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (win, buf) = window_in("gone", "edit");
    search(&win, "alpha");
    until_readout(&win, "4 matches", "the count");
    act(&win, "find-next");
    until_readout(&win, "1 of 4", "the first match");
    let (start, _) = current_match(&buf).expect("precondition: it is shown");
    buf.insert(&mut buf.iter_at_offset(start + 2), "zz");
    until_readout(&win, "3 matches", "the count without it");
    assert_eq!(current_match(&buf), None);
}

/// The current match is in the reading theme's colour, in both panes.
///
/// Mutation check: a literal colour in either pane's tag fails for that pane.
#[gtktest::test]
fn the_current_match_takes_the_themes_colour() {
    struct Restore(String);
    impl Drop for Restore {
        fn drop(&mut self) {
            crate::theme::set_active(&self.0);
        }
    }
    let _restore = Restore(crate::theme::active().id.to_string());
    let plain = crate::theme::active().find_hl_current_color.rgba();
    let want = crate::theme::set_active("bedtime")
        .find_hl_current_color
        .rgba();
    assert_ne!(want, plain, "precondition: the theme states its own");
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "preview"] {
        let (win, buf) = window_in(&format!("colour{mode}"), mode);
        search(&win, "alpha");
        until_readout(&win, "4 matches", "the count");
        act(&win, "find-next");
        until_readout(&win, "1 of 4", "the first match");
        assert!(current_match(&buf).is_some(), "{mode}: shown");
        let tag = buf
            .tag_table()
            .lookup(super::PREVIEW_CURRENT_TAG)
            .expect("the tag");
        assert_eq!(tag.background_rgba(), Some(want), "{mode}");
    }
}

/// TDD 11.5: closing the bar in the preview puts the keyboard back on the page, with the
/// selection and the reading position as they were.
///
/// Mutation check: leaving the preview out of `close_find_bar`'s focus return fails the
/// wait; GTK puts the focus on the first toolbar button.
#[gtktest::test]
fn closing_the_bar_returns_the_keyboard_to_the_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let app = test_app("com.extollit.scribobulate.integrationtest.findselfocus");
    // Text below the last match too: at the document's end a taller page must scroll back.
    let filler = "filler text\n\n".repeat(200);
    let long = format!("{DOC}\n{filler}last alpha\n\n{filler}");
    let win = crate::window::new_window(&app, "IT-findselfocus", &long, None);
    crate::window::change_action_state(&win, "view-mode", &"preview".to_variant());
    win.set_default_size(900, 600);
    win.present();
    let view = crate::window::zoom::get_preview_view(&win).expect("a preview");
    let buf = view.buffer();
    buf.select_range(&buf.iter_at_offset(4), &buf.iter_at_offset(24));
    search(&win, "alpha");
    until_readout(&win, "5 matches", "the count");
    act(&win, "find-previous");
    until_readout(&win, "5 of 5", "the last match");
    let adj = view.vadjustment().expect("a scrolled preview");
    until(Clock::Frame, "the step to scroll the page", || {
        adj.value() > 100.0
    });
    crate::testpump::drain_for(Clock::Frame, std::time::Duration::from_millis(400));
    let at = adj.value();
    state(&win)
        .expect("a tab")
        .chrome()
        .find_entry
        .emit_by_name::<()>("stop-search", &[]);
    until(Clock::Frame, "the keyboard to return to the page", || {
        gtk::prelude::GtkWindowExt::focus(&win).as_ref() == Some(view.upcast_ref())
    });
    crate::testpump::drain_for(Clock::Frame, std::time::Duration::from_millis(400));
    assert_eq!(adj.value(), at, "the page did not move");
    assert_eq!(selection(&buf), Some((4, 24)));
}

/// Letting a captured passage go once its selection is gone leaves nothing to confine to,
/// so the control goes unavailable with it; ticked again it would say "in selection" of a
/// search of the whole document (TDD 11.16).
///
/// Mutation check: dropping the sensitivity update from the toggle's handler fails here.
#[gtktest::test]
fn letting_the_passage_go_with_nothing_selected_makes_the_control_unavailable() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "preview"] {
        let (win, buf) = window_in(&format!("letgo{mode}"), mode);
        buf.select_range(&buf.iter_at_offset(4), &buf.iter_at_offset(24));
        search(&win, "alpha");
        until_readout(&win, "4 matches", "the count");
        let name = super::super::findbar::FIND_IN_SELECTION;
        toggle(&win, name, true);
        buf.place_cursor(&buf.start_iter());
        assert!(in_selection_available(&win), "{mode}: a passage is held");
        toggle(&win, name, false);
        assert!(!in_selection_available(&win), "{mode}");
        // Still selected when it is let go: it can be taken again.
        buf.select_range(&buf.iter_at_offset(4), &buf.iter_at_offset(24));
        toggle(&win, name, true);
        toggle(&win, name, false);
        assert!(in_selection_available(&win), "{mode}: selected");
    }
}

/// `flat` above a closed block, twice in its summary's reach (the label, then three times in
/// the body), and below it.
const FOLDED: &str = "Alpha flat one.\n\nBeta flat two.\n\n<details>\n\
    <summary>A flat summary</summary>\n\nFirst flat, second flat, third flat here.\n\n\
    </details>\n\nGamma flat after.\n";

fn folded_window(suffix: &str) -> (ApplicationWindow, gtk::TextBuffer) {
    let app = test_app(&format!(
        "com.extollit.scribobulate.integrationtest.findfold{suffix}"
    ));
    let win = crate::window::new_window(&app, "IT-findfold", FOLDED, None);
    crate::window::change_action_state(&win, "view-mode", &"preview".to_variant());
    win.set_default_size(900, 600);
    win.present();
    let buf = crate::window::zoom::get_preview_view(&win)
        .expect("a preview")
        .buffer();
    (win, buf)
}

/// What precedes the current match on its line, which names the match in the fixture.
fn before_current(buf: &gtk::TextBuffer) -> String {
    let (start, _) = current_match(buf).expect("a match is shown");
    let end = buf.iter_at_offset(start);
    let mut from = end;
    from.set_line_offset(0);
    buf.slice(&from, &end, true).into()
}

/// Every match is stepped to once a round, in the order it is read, in both directions,
/// with the block closed when the round begins (TDD 11.10).
///
/// Mutation check: placing hidden matches at the summary line's start passes the label's
/// match over going forward; resuming at the block's first match going back passes over
/// "second" and "third".
#[gtktest::test]
fn stepping_through_a_closed_block_visits_every_match_in_order() {
    let _teardown = crate::window::testkit::Teardown::new();
    let order = [
        "Alpha ",
        "Beta ",
        "A ",
        "First ",
        "First flat, second ",
        "First flat, second flat, third ",
        "Gamma ",
    ];
    for back in [false, true] {
        let (win, buf) = folded_window(if back { "back" } else { "on" });
        search(&win, "flat");
        until_readout(&win, "7 matches", "the count");
        let mut want: Vec<(usize, &str)> = order.iter().copied().enumerate().collect();
        if back {
            want.reverse();
        }
        for (place, words) in want {
            act(&win, if back { "find-previous" } else { "find-next" });
            until_readout(&win, &format!("{} of 7", place + 1), words);
            let seen = before_current(&buf);
            // The disclosure's own control is a character at the head of the summary line.
            assert!(
                seen.trim_start_matches('\u{FFFC}').trim_start() == words,
                "match {}: {seen:?} against {words:?}",
                place + 1
            );
        }
    }
}

/// Stepping to a match inside a closed block opens it and leaves the reader's selection
/// on the words they chose, above the block, below it and across it (TDD 11.24).
///
/// Mutation check: dropping `AcrossFolds` from the re-render fails every case.
#[gtktest::test]
fn opening_a_block_to_reach_a_match_keeps_the_selection() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (case, from, to) in [
        ("above", "Alpha", "Beta"),
        ("below", "Gamma", "after"),
        ("across", "Beta", "after"),
    ] {
        let (win, buf) = folded_window(case);
        let at = |buf: &gtk::TextBuffer, words: &str| {
            let found = buf
                .start_iter()
                .forward_search(words, gtk::TextSearchFlags::empty(), None)
                .expect("in the fixture");
            found.0
        };
        buf.select_range(&at(&buf, from), &at(&buf, to));
        search(&win, "third");
        until_readout(&win, "1 match", "the count");
        // Lines, not words: a closed block shows the opening of its body as a preview.
        let closed = buf.line_count();
        act(&win, "find-next");
        until_readout(&win, "1 of 1", "the match inside");
        assert!(buf.line_count() > closed, "{case}: the block opened");
        assert_eq!(
            selection(&buf),
            Some((at(&buf, from).offset(), at(&buf, to).offset())),
            "{case}"
        );
        assert!(in_selection_available(&win), "{case}");
    }
}

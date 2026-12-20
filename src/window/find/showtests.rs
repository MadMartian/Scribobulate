//! *Show me* (TDD 11.23): the current match is brought back on screen and flashed, in
//! whichever pane Find is searching.

use super::super::testkit::test_app;
use super::testkit::{current_match, search, type_query, until_readout};
use crate::testpump::{until, Clock};
use crate::widgets::spotlight::{MotionOverride, Spotlight};
use crate::winstate::state;
use gtk::prelude::*;
use gtk::ApplicationWindow;

const QUERY: &str = "alpha";

/// Two body matches and one table-cell match, each far off screen from the others.
fn fixture() -> String {
    let mut md = String::from("# Show me\n\n");
    for i in 0..400 {
        match i {
            100 | 200 => md.push_str(&format!("Paragraph {i} holds {QUERY} here.\n\n")),
            300 => md.push_str(&format!(
                "| Row | Note |\n| --- | --- |\n| 1 | {QUERY} |\n\n"
            )),
            _ => md.push_str(&format!("Paragraph {i} is filler.\n\n")),
        }
    }
    md
}

fn window_in(suffix: &str, mode: &str) -> ApplicationWindow {
    let app = test_app(&format!(
        "com.extollit.scribobulate.integrationtest.findshow{suffix}"
    ));
    let win = crate::window::new_window(&app, "IT-findshow", &fixture(), None);
    crate::window::change_action_state(&win, "view-mode", &mode.to_variant());
    win.set_default_size(1000, 600);
    win.present();
    let pane = pane(&win);
    until(Clock::Frame, "the searched pane to be laid out", || {
        pane.visible_rect().height() > 0
    });
    win
}

/// The view Find searches: the preview in preview mode, else the editor.
fn pane(win: &ApplicationWindow) -> gtk::TextView {
    match super::find_target(win) {
        super::FindTarget::Preview(view) => view.upcast(),
        _ => state(win).expect("active tab").editor.clone().upcast(),
    }
}

fn action(win: &ApplicationWindow, name: &str) -> gtk::gio::SimpleAction {
    crate::window::actions::simple_action(win, name).expect("the action is registered")
}

fn available(win: &ApplicationWindow) -> bool {
    action(win, "find-show-match").is_enabled()
}

fn glowing(overlay: &gtk::Overlay) -> bool {
    let mut child = overlay.first_child();
    while let Some(w) = child {
        if w.is::<Spotlight>() {
            return true;
        }
        child = w.next_sibling();
    }
    false
}

fn on_screen(view: &gtk::TextView, at: i32) -> bool {
    let (y, h) = view.line_yrange(&view.buffer().iter_at_offset(at));
    let rect = view.visible_rect();
    rect.height() > 0 && y >= rect.y() && y + h <= rect.y() + rect.height()
}

/// Click away from the match, as a reader does: the caret to the top, and the pane with it.
fn leave_for_the_top(win: &ApplicationWindow) {
    let view = pane(win);
    let buf = view.buffer();
    buf.place_cursor(&buf.start_iter());
    let st = state(win).expect("active tab");
    match super::find_target(win) {
        super::FindTarget::Preview(p) => {
            crate::window::panescroll::preview_to_offset(&st, &p, 0);
        }
        _ => crate::window::panescroll::editor_to_line(&st, 0),
    }
    until(Clock::Frame, "the pane to reach the top", || {
        on_screen(&view, 0)
    });
}

/// Step to match 2, leave it, press Show me: the same match is on
/// screen again, with the glow over `overlay`'s pane.
fn shows_the_second_match_again(win: &ApplicationWindow, overlay: &gtk::Overlay, total: i32) {
    let _motion = MotionOverride::set(true);
    let view = pane(win);
    search(win, QUERY);
    for n in 1..=2 {
        action(win, "find-next").activate(None);
        until_readout(win, &format!("{n} of {total}"), "the step to land");
    }
    let span = current_match(&view.buffer()).expect("a current match");
    until(Clock::Frame, "the match to be scrolled to", || {
        on_screen(&view, span.0)
    });
    leave_for_the_top(win);
    assert!(!on_screen(&view, span.0), "precondition: scrolled away");
    let focus = GtkWindowExt::focus(win);

    action(win, "find-show-match").activate(None);
    until(Clock::Frame, "the match to come back on screen", || {
        on_screen(&view, span.0)
    });
    until(Clock::Frame, "the glow to play", || glowing(overlay));
    assert_eq!(current_match(&view.buffer()), Some(span), "the same match");
    assert!(!view.buffer().has_selection(), "nothing is selected");
    until_readout(win, &format!("2 of {total}"), "the search to stay put");
    assert_eq!(GtkWindowExt::focus(win), focus, "the keyboard stays put");
}

#[gtktest::test]
fn show_me_returns_to_the_current_match_in_the_editor() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_in("editor", "edit");
    let overlay = state(&win).expect("active tab").split.editor_overlay();
    shows_the_second_match_again(&win, &overlay, 3);
}

#[gtktest::test]
fn show_me_returns_to_the_current_match_in_the_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = window_in("preview", "preview");
    let overlay = state(&win)
        .expect("active tab")
        .split
        .preview_overlay()
        .expect("a preview pane");
    shows_the_second_match_again(&win, &overlay, 3);

    // The third match is in a table cell, which no buffer tag can mark.
    action(&win, "find-next").activate(None);
    until_readout(&win, "3 of 3", "the step to reach the cell");
    until(Clock::Frame, "the last glow to end", || !glowing(&overlay));
    leave_for_the_top(&win);
    let _motion = MotionOverride::set(true);
    action(&win, "find-show-match").activate(None);
    let view = pane(&win).downcast().expect("the preview's view");
    let (anchor, _) = crate::preview::cell_search_targets(&view)
        .into_iter()
        .find(|(_, label)| label.text() == QUERY)
        .expect("the matching cell");
    until(Clock::Frame, "the cell to come back on screen", || {
        on_screen(view.upcast_ref(), anchor)
    });
    until(Clock::Frame, "the cell to glow", || glowing(&overlay));
}

/// Available exactly while the readout names a match. Mutation check: passing `true` at
/// any of the readout writers' `set_available` calls fails the matching line.
#[gtktest::test]
fn show_me_is_available_only_while_there_is_a_current_match() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "preview"] {
        let win = window_in(&format!("available{mode}"), mode);
        assert!(!available(&win), "{mode}: no search yet");
        search(&win, QUERY);
        until_readout(&win, "3 matches", "the count");
        assert!(!available(&win), "{mode}: counted, none stepped to");
        action(&win, "find-next").activate(None);
        until_readout(&win, "1 of 3", "the step");
        assert!(available(&win), "{mode}: on a match");
        type_query(&win, "zzqqxx");
        until_readout(&win, "No matches", "the empty search");
        assert!(!available(&win), "{mode}: nothing found");
        let onto_a_match = || {
            type_query(&win, QUERY);
            until_readout(&win, "3 matches", "the count again");
            action(&win, "find-next").activate(None);
            until(Clock::Idle, "a match to be current again", || {
                available(&win)
            });
        };
        onto_a_match();
        type_query(&win, "");
        until(Clock::Idle, "an emptied query to have no match", || {
            !available(&win)
        });
        onto_a_match();
        action(&win, "find-regex").change_state(&true.to_variant());
        type_query(&win, "(alpha");
        until_readout(&win, "Invalid pattern", "the bad pattern");
        assert!(!available(&win), "{mode}: a pattern that does not compile");
    }
}

/// The button sits under the Previous/Next buttons, level with their left edge, with and
/// without the replace row.
#[gtktest::test]
fn show_me_sits_beneath_the_step_buttons() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _sheet = crate::window::testkit::ThemeSheet::install(&crate::theme::active());
    let win = window_in("layout", "edit");
    let bar = crate::winstate::chrome(&win)
        .expect("chrome")
        .find_bar_revealer
        .clone();
    let button = |name: &str| {
        let mut walk = vec![bar.clone().upcast::<gtk::Widget>()];
        while let Some(w) = walk.pop() {
            if let Some(b) = w.downcast_ref::<gtk::Button>() {
                if b.action_name().as_deref() == Some(name) {
                    return b.clone();
                }
            }
            let mut c = w.first_child();
            while let Some(ch) = c {
                c = ch.next_sibling();
                walk.push(ch);
            }
        }
        panic!("no find-bar button runs {name}");
    };
    let (show, prev) = (button(super::show::DETAILED), button("win.find-previous"));
    for open in ["find", "find-replace"] {
        action(&win, open).activate(None);
        until(Clock::Frame, "the find bar to slide in", || {
            bar.is_child_revealed() && show.height() > 0
        });
        let at = |b: &gtk::Button| b.compute_bounds(&bar).expect("in the bar");
        let (show, prev) = (at(&show), at(&prev));
        assert!((show.x() - prev.x()).abs() < 1.0, "{open}: left edges");
        assert!(show.y() >= prev.y() + prev.height(), "{open}: beneath");
    }
}

/// Side by side, a click in the pane being searched keeps its current match (moving to
/// the OTHER pane starts the search again there, TDD 11.19).
#[gtktest::test]
fn show_me_survives_a_click_in_the_searched_split_pane() {
    let _teardown = crate::window::testkit::Teardown::new();
    for preview in [false, true] {
        let win = window_in(&format!("split{preview}"), "split");
        let st = state(&win).expect("active tab");
        let view: gtk::TextView = if preview {
            crate::window::zoom::get_preview_view(&win)
                .expect("a preview")
                .upcast()
        } else {
            st.editor.clone().upcast()
        };
        view.grab_focus();
        until(Clock::Idle, "the pane to be the one searched", || {
            matches!(super::find_target(&win), super::FindTarget::Preview(_)) == preview
        });
        search(&win, QUERY);
        until_readout(&win, "3 matches", "the count");
        action(&win, "find-next").activate(None);
        until_readout(&win, "1 of 3", "the step");
        view.grab_focus();
        crate::testpump::drain_for(Clock::Frame, std::time::Duration::from_millis(300));
        assert!(available(&win), "preview {preview}: still on the match");
    }
}

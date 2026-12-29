//! Which widget holds the keyboard after a change of view mode (TDD 7.31) and after a
//! sidebar section is hidden (TDD 7.32), and in a new window and after a reload (TDD 7.33).
//! The tab switch's own cases are in
//! `tabs/switch_focus_tests.rs`.

use super::*;
use crate::testpump::{drain_for, until, until_or_for, Clock};
use std::time::Duration;

const MODES: [&str; 3] = ["preview", "edit", "split"];

fn long_doc() -> String {
    (1..=60).fold("# Guide\n\n".to_string(), |doc, n| {
        doc + &format!("## Section {n}\n\nOne paragraph.\n\nAnother paragraph.\n\n")
    })
}

/// A mapped window on a long document, in `mode`, with the outline shown.
fn open(id: &str, mode: &str) -> (ApplicationWindow, Rc<TabState>) {
    let app = crate::window::testkit::test_app_suffixed(&format!("panefocus{id}"));
    let window = crate::window::new_window(&app, "IT-panefocus", &long_doc(), None);
    window.set_default_size(1000, 700);
    window.present();
    window.change_action_state("outline", &true.to_variant());
    until(
        Clock::Idle,
        "the window to map with its outline built",
        || window.is_mapped() && super::outline_nav::outline_tree_model(&window).is_some(),
    );
    set_mode(&window, mode);
    settle();
    let st = state(&window).expect("a tab");
    (window, st)
}

fn set_mode(window: &ApplicationWindow, mode: &str) {
    window.change_action_state("view-mode", &mode.to_variant());
}

/// Past a scroll or a restore that a step may have started.
fn settle() {
    drain_for(Clock::Frame, Duration::from_millis(300));
}

/// Past the frame after which GTK moves the focus off a hidden widget by itself: three
/// painted ones, or 300 ms where the window is covered and paints none.
fn past_gtks_choice(window: &ApplicationWindow) {
    let clock = window.frame_clock().expect("a window on screen");
    let painted = Rc::new(Cell::new(0));
    let seen = painted.clone();
    let hook = clock.connect_after_paint(move |_| seen.set(seen.get() + 1));
    until_or_for(Clock::Frame, Duration::from_millis(300), || {
        window.queue_draw();
        painted.get() >= 3
    });
    clock.disconnect(hook);
}

fn preview_of(st: &Rc<TabState>) -> gtk::Widget {
    st.split
        .preview_scroller()
        .and_then(|s| s.child())
        .expect("a built preview")
}

/// The pane that `mode` must leave the keyboard in, entered from another mode.
fn pane_for(st: &Rc<TabState>, mode: &str) -> gtk::Widget {
    if mode == "preview" {
        preview_of(st)
    } else {
        st.editor.clone().upcast()
    }
}

fn assert_focus(window: &ApplicationWindow, want: &gtk::Widget, when: &str) {
    past_gtks_choice(window);
    let got = GtkWindowExt::focus(window);
    assert!(
        got.as_ref() == Some(want),
        "{when}: the keyboard belongs to the {}, got {:?}",
        want.type_().name(),
        got.map(|w| w.type_().name())
    );
}

fn pairs() -> impl Iterator<Item = (&'static str, &'static str)> {
    MODES
        .into_iter()
        .flat_map(|from| MODES.into_iter().map(move |to| (from, to)))
        .filter(|(from, to)| from != to)
}

/// Every ordered pair of modes, with the keyboard in the document. Leaving the editor for
/// Preview is the reported case: GTK gave the focus to the sidebar's divider.
#[gtktest::test]
fn every_mode_change_from_the_document_focuses_the_shown_pane() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("doc", "preview");
    for (from, to) in pairs() {
        set_mode(&window, from);
        past_gtks_choice(&window);
        pane_for(&st, from).grab_focus();
        set_mode(&window, to);
        assert_focus(&window, &pane_for(&st, to), &format!("{from} -> {to}"));
    }
}

/// The same from a toolbar button, which takes the focus when it is clicked, from the
/// find or replace field, from the outline's filter box, and with nothing focused.
#[gtktest::test]
fn every_mode_change_from_outside_the_document_focuses_the_shown_pane() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("chrome", "preview");
    for (from, to) in pairs() {
        let ch = st.chrome();
        for place in ["toolbar", "find", "replace", "filter", "nowhere"] {
            set_mode(&window, from);
            past_gtks_choice(&window);
            let holder = match place {
                "toolbar" => Some(toggle_button(&window, "win.view-mode", Some(to))),
                "find" => {
                    ch.find_bar_revealer.set_reveal_child(true);
                    Some(ch.find_entry.clone().upcast())
                }
                "replace" => {
                    ch.find_bar_revealer.set_reveal_child(true);
                    ch.replace_row.set_visible(true);
                    Some(ch.replace_entry.clone().upcast())
                }
                "filter" => {
                    window
                        .lookup_action("filter-outline")
                        .expect("win.filter-outline")
                        .activate(None);
                    Some(ch.outline_filter.entry.clone().upcast())
                }
                _ => None,
            };
            match &holder {
                Some(w) => {
                    until(Clock::Frame, "the control to map", || w.is_mapped());
                    past_gtks_choice(&window);
                    w.grab_focus();
                    assert!(
                        super::panefocus::focus_is_within(&window, w),
                        "precondition: the {place} has the focus"
                    );
                }
                None => GtkWindowExt::set_focus(&window, gtk::Widget::NONE),
            }
            set_mode(&window, to);
            assert_focus(
                &window,
                &pane_for(&st, to),
                &format!("{from} -> {to}, focus in the {place}"),
            );
        }
    }
}

/// The toolbar's toggle for `action`, and `target` if it is a radio one.
fn toggle_button(window: &ApplicationWindow, action: &str, target: Option<&str>) -> gtk::Widget {
    fn walk(w: &gtk::Widget, action: &str, target: Option<&str>) -> Option<gtk::Widget> {
        if let Some(b) = w.downcast_ref::<gtk::ToggleButton>() {
            let to = b.action_target_value();
            if b.action_name().as_deref() == Some(action)
                && to.as_ref().and_then(|v| v.str()) == target
            {
                return Some(w.clone());
            }
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            if let Some(found) = walk(&c, action, target) {
                return Some(found);
            }
            child = c.next_sibling();
        }
        None
    }
    walk(window.upcast_ref(), action, target).expect("the toolbar's toggle")
}

/// A deep reading place and the caret come through the round trip, and the focus given at
/// the end moves neither: the caret is at the top of the document, far off screen, which
/// is where a grab that scrolled to it would go. Leaving Preview is what brings the caret
/// to the reader's place (TDD 7.34), and there it is that section it must be in.
#[gtktest::test]
fn giving_the_keyboard_to_a_pane_scrolls_nothing() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("scroll", "preview");
    for (from, to) in pairs() {
        set_mode(&window, from);
        settle();
        let buffer = st.editor.buffer();
        buffer.place_cursor(&buffer.start_iter());
        pane_for(&st, from).grab_focus();
        // Section 30, by the routes a navigation takes: its heading is the 31st, and each
        // section is six source lines after the first two.
        if from == "preview" {
            super::panescroll::preview_to_heading(&st, 30);
        } else {
            super::panescroll::editor_to_line(&st, 2 + 29 * 6);
        }
        let line = |mode: &str| {
            let v = pane_for(&st, mode)
                .downcast::<gtk::TextView>()
                .expect("a text view");
            let top = crate::saferizer::viewport::ViewportTopIter::top_offset(&v);
            let mut it = v.buffer().iter_at_offset(top);
            // The heading at or above the top edge: comparable between the two panes.
            loop {
                let mut end = it;
                end.forward_to_line_end();
                let text = v.buffer().slice(&it, &end, false);
                if let Some(at) = text.find("Section ") {
                    return text[at + 8..].trim().parse::<i32>().expect("a number");
                }
                if !it.backward_line() {
                    return 0;
                }
                it.set_line_offset(0);
            }
        };
        until(
            Clock::Frame,
            &format!("precondition: section 30 at the top of {from}"),
            || (line(from) - 30).abs() <= 1,
        );
        settle();
        set_mode(&window, to);
        // The mode change restores the place over several frames, on its own clock.
        until(
            Clock::Frame,
            &format!("{from} -> {to}: section 30 to come back to the top"),
            || (line(to) - 30).abs() <= 1,
        );
        assert_focus(&window, &pane_for(&st, to), &format!("{from} -> {to}"));
        assert!(
            (line(to) - 30).abs() <= 1,
            "{from} -> {to}: section 30 did not stay at the top"
        );
        let caret = buffer.iter_at_offset(buffer.cursor_position()).line();
        if from == "preview" {
            // Each section is six source lines after the first two.
            let section = (caret - 2) / 6 + 1;
            assert!(
                (section - 30).abs() <= 1,
                "{from} -> {to}: the caret is on line {caret}, away from the reader"
            );
        } else {
            assert_eq!(caret, 0, "{from} -> {to}: the caret");
        }
    }
}

/// Hiding a sidebar section that holds the keyboard gives it to the document, from the
/// list, from the filter box, and from the toolbar button that hides it.
#[gtktest::test]
fn hiding_the_sidebar_section_in_use_focuses_the_document() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("hide", "preview");
    let ch = st.chrome();
    let preview = preview_of(&st);
    for (action, scroller) in [
        ("outline", &ch.outline_scroller),
        ("annotations", &ch.annotations_scroller),
    ] {
        let section = scroller.parent().expect("the scroller's section");
        let button = toggle_button(&window, &format!("win.{action}"), None);
        for place in ["section", "toolbar"] {
            window.change_action_state(action, &true.to_variant());
            settle();
            let taken = match place {
                // Whatever in the section takes the focus first: its × or a list.
                "section" => section.child_focus(gtk::DirectionType::TabForward),
                _ => button.grab_focus(),
            };
            assert!(taken, "precondition: the {action} {place} takes the focus");
            window.change_action_state(action, &false.to_variant());
            assert_focus(
                &window,
                &preview,
                &format!("{action} hidden with the focus in the {place}"),
            );
        }
    }
}

/// Hiding a section the keyboard is not in moves nothing.
#[gtktest::test]
fn hiding_a_sidebar_section_leaves_focus_elsewhere_alone() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("hideelsewhere", "preview");
    let ch = st.chrome();
    ch.find_bar_revealer.set_reveal_child(true);
    until(Clock::Frame, "the find field to map", || {
        ch.find_entry.is_mapped()
    });
    settle();
    ch.find_entry.grab_focus();
    window.change_action_state("outline", &false.to_variant());
    settle();
    assert!(
        super::panefocus::focus_is_within(&window, ch.find_entry.upcast_ref()),
        "the find field keeps the keyboard, got {:?}",
        GtkWindowExt::focus(&window).map(|w| w.type_().name())
    );
}

/// The preview of a tab that has never been shown in Preview is built by the mode change
/// itself, and still ends up with the keyboard.
#[gtktest::test]
fn a_preview_built_by_the_mode_change_gets_the_keyboard() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("firstbuild", "edit");
    assert!(
        st.split.preview_scroller().is_none(),
        "precondition: Edit holds no preview"
    );
    st.editor.grab_focus();
    set_mode(&window, "preview");
    assert_focus(&window, &preview_of(&st), "first preview");
}

fn windows(app: &Application) -> Vec<ApplicationWindow> {
    app.windows()
        .into_iter()
        .filter_map(|w| w.downcast::<ApplicationWindow>().ok())
        .collect()
}

/// A window has the keyboard in its document from the moment it is presented, not from
/// some later turn: a later one could take it from a control the reader had clicked.
/// GTK otherwise focuses the first control in the window, the toolbar's New button.
#[gtktest::test]
fn a_new_window_opens_with_the_keyboard_in_its_document() {
    let _teardown = crate::window::testkit::Teardown::new();
    let app = crate::window::testkit::test_app_suffixed("panefocusnew");
    let first = crate::window::new_window(&app, "IT-panefocus", &long_doc(), None);
    let second = crate::window::new_window_from_source(&app, "IT-2", "", None, Some(&first));
    for (window, what) in [(&first, "a document"), (&second, "an empty document")] {
        let st = state(window).expect("a tab");
        assert!(
            GtkWindowExt::focus(window).as_ref() == Some(&preview_of(&st)),
            "{what}: focused before the main loop turns"
        );
        assert_focus(window, &preview_of(&st), what);
    }
}

/// A control the reader takes after the window appears keeps the keyboard.
#[gtktest::test]
fn a_new_window_does_not_take_the_keyboard_back() {
    let _teardown = crate::window::testkit::Teardown::new();
    let app = crate::window::testkit::test_app_suffixed("panefocusclick");
    let window = crate::window::new_window(&app, "IT-panefocus", &long_doc(), None);
    let button = toggle_button(&window, "win.outline", None);
    assert!(button.grab_focus(), "precondition: the button takes it");
    assert_focus(&window, &button, "after the window has settled");
}

/// Every window of a restored session, whichever tab and view mode it comes back on.
#[gtktest::test]
fn every_restored_window_has_the_keyboard_in_its_document() {
    let dir = tempfile::tempdir().expect("a state home");
    let file = dir.path().join("long.md");
    std::fs::write(&file, long_doc()).expect("a document");
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let tab = |mode: &str| crate::session::TabSession {
            path: Some(file.clone()),
            view_mode: mode.parse().expect("a mode"),
            ..Default::default()
        };
        // Each mode as a window's only tab, and as the active background tab of another.
        let sessions = MODES.into_iter().flat_map(|mode| {
            [
                crate::session::WindowSession {
                    tabs: vec![tab(mode)],
                    ..Default::default()
                },
                crate::session::WindowSession {
                    tabs: vec![tab("preview"), tab(mode)],
                    active_tab: 1,
                    ..Default::default()
                },
            ]
        });
        crate::session::save(&crate::session::Session {
            windows: sessions.collect(),
            ..Default::default()
        });
        let app = crate::window::testkit::test_app_suffixed("panefocusrestore");
        assert!(
            glib::MainContext::default().block_on(restore_session(&app)),
            "the saved session restores"
        );
        let windows = windows(&app);
        assert_eq!(windows.len(), 6);
        for window in &windows {
            let st = state(window).expect("a tab");
            let mode = st.view_mode.get().as_str();
            assert_focus(window, &pane_for(&st, mode), &format!("restored in {mode}"));
        }
    });
}

/// TDD 7.2. Saved from real windows, so it holds whichever way round they are saved.
/// Mutation: build the windows in the order they were saved; drop the `Restoring` guard where
/// it is made.
#[gtktest::test]
fn the_window_that_was_in_front_comes_back_in_front() {
    let dir = tempfile::tempdir().expect("a state home");
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let names = |app: &gtk::Application| -> Vec<Option<std::path::PathBuf>> {
            let front_first = windows(app);
            let path = |w| state(w).expect("a tab").path.borrow().clone();
            front_first.iter().map(path).collect()
        };
        let app = crate::window::testkit::test_app_suffixed("frontsaved");
        for name in ["a.md", "b.md", "c.md"] {
            let file = dir.path().join(name);
            std::fs::write(&file, name).expect("a document");
            crate::window::new_window(&app, name, name, Some(&file));
            settle();
        }
        let saved = names(&app);
        assert_eq!(saved.len(), 3, "precondition: three windows");
        super::lifecycle::persist_all_windows_session(&windows(&app)[0]);

        let again = crate::window::testkit::test_app_suffixed("frontrestored");
        // Asked as each window arrives, when a launch that joins would ask it.
        let under_way = Rc::new(std::cell::RefCell::new(Vec::new()));
        again.connect_window_added({
            let under_way = Rc::clone(&under_way);
            move |_, _| {
                under_way
                    .borrow_mut()
                    .push(super::restore::is_restoring_session())
            }
        });
        assert!(glib::MainContext::default().block_on(restore_session(&again)));
        assert_eq!(*under_way.borrow(), [true; 3], "while windows are missing");
        assert!(!super::restore::is_restoring_session(), "over, and said so");
        settle();
        assert_eq!(names(&again), saved);
    });
}

/// Putting the current mode on again, which is what an explicit reload does, rebuilds the
/// preview; the keyboard stays with the pane that had it, and the place with it.
#[gtktest::test]
fn rebuilding_a_split_keeps_the_keyboard_in_its_pane() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("rebuild", "split");
    super::panescroll::editor_to_line(&st, 2 + 29 * 6);
    settle();
    let top = |view: &gtk::TextView| crate::saferizer::viewport::ViewportTopIter::of(view).line();
    for from_button in [false, true] {
        preview_of(&st).grab_focus();
        settle();
        if from_button {
            toggle_button(&window, "win.view-mode", Some("split")).grab_focus();
        }
        let before = top(st.editor.upcast_ref());
        assert!(before > 100, "precondition: deep in the document");
        set_mode(&window, "split");
        assert_focus(&window, &preview_of(&st), "the preview had it");
        settle();
        let after = top(st.editor.upcast_ref());
        assert!(
            (after - before).abs() <= 2,
            "the editor's place: line {before}, now {after}"
        );
        assert_eq!(
            st.chrome().focused_pane.get(),
            winstate::FocusedPane::Preview,
            "Find and Copy follow the keyboard"
        );
    }
    st.editor.grab_focus();
    settle();
    set_mode(&window, "split");
    assert_focus(&window, st.editor.upcast_ref(), "the editor had it");
}

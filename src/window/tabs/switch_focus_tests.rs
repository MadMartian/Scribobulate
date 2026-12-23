//! Which widget holds the keyboard after a tab switch (TDD 15.24).

use super::super::*;
use crate::testpump::{drain_for, until, Clock};
use gtk::prelude::GtkWindowExt;
use std::time::Duration;

struct TwoTabs {
    window: ApplicationWindow,
    a: Rc<TabState>,
    b: Rc<TabState>,
}

/// A mapped window on tab A, with tab B in the background; `deferred` leaves B's preview
/// unbuilt, as a restored or batch-opened tab's is until its first activation.
fn two_tabs(suffix: &str, deferred: bool) -> TwoTabs {
    let app = crate::window::testkit::test_app(&format!(
        "com.extollit.scribobulate.integrationtest.switchfocus{suffix}"
    ));
    let window = crate::window::new_window(&app, "IT-switchfocus", "# A\n\nbody", None);
    window.set_default_size(900, 600);
    window.present();
    until(Clock::Frame, "the window to map", || window.is_mapped());
    let a = state(&window).expect("tab A");
    let b_id = crate::window::create_tab_in_window(&window, "# B\n\nbody", None, false, deferred)
        .expect("tab B");
    let b = winstate::tab_by_id(b_id).expect("tab B registered");
    go_to(&a);
    settle();
    assert_eq!(b.needs_render.get(), deferred, "precondition: B's preview");
    TwoTabs { window, a, b }
}

fn go_to(tab: &Rc<TabState>) {
    tab.chrome().tabs.focus_page(&tab.content_box);
}

fn settle() {
    drain_for(Clock::Frame, Duration::from_millis(300));
}

fn focus(window: &ApplicationWindow) -> Option<gtk::Widget> {
    GtkWindowExt::focus(window)
}

fn preview_of(tab: &Rc<TabState>) -> gtk::Widget {
    tab.split
        .preview_scroller()
        .and_then(|s| s.child())
        .expect("a built preview")
}

fn assert_focus(t: &TwoTabs, want: &gtk::Widget, when: &str) {
    settle();
    let got = focus(&t.window);
    assert!(
        got.as_ref() == Some(want),
        "{when}: the keyboard belongs to the shown tab's pane, got {:?}",
        got.map(|w| w.type_().name())
    );
}

/// The focus was in the window's chrome, which a stack switch leaves alone.
#[gtktest::test]
fn a_switch_from_the_chrome_focuses_the_shown_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = two_tabs("chrome", false);
    let chrome = t.a.chrome();
    chrome.find_bar_revealer.set_reveal_child(true);
    until(Clock::Frame, "the find field to map", || {
        chrome.find_entry.is_mapped()
    });
    chrome.find_entry.grab_focus();
    assert!(
        focus(&t.window).is_some_and(|f| f.is_ancestor(&chrome.find_entry)),
        "precondition: the find field holds the focus"
    );
    go_to(&t.b);
    assert_focus(&t, &preview_of(&t.b), "from the find field");
}

/// A deferred tab has no preview yet when the stack shows it.
#[gtktest::test]
fn a_first_visit_to_a_deferred_tab_focuses_its_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = two_tabs("deferred", true);
    preview_of(&t.a).grab_focus();
    go_to(&t.b);
    assert_focus(&t, &preview_of(&t.b), "first visit");
}

#[gtktest::test]
fn a_switch_with_nothing_focused_focuses_the_shown_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = two_tabs("none", false);
    GtkWindowExt::set_focus(&t.window, None::<&gtk::Widget>);
    go_to(&t.b);
    assert_focus(&t, &preview_of(&t.b), "from no focus");
}

/// The control: focus already in the old tab's page is GTK's own hand-over.
#[gtktest::test]
fn a_switch_from_the_old_preview_focuses_the_shown_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = two_tabs("pane", false);
    preview_of(&t.a).grab_focus();
    go_to(&t.b);
    assert_focus(&t, &preview_of(&t.b), "from the old preview");
}

/// In a split the reader comes back to the pane they were working in, not to whichever
/// pane is first.
#[gtktest::test]
fn returning_to_a_split_tab_keeps_the_pane_last_worked_in() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = two_tabs("split", false);
    crate::window::change_action_state(&t.window, "view-mode", &"split".to_variant());
    settle();
    for pane in [t.a.editor.clone().upcast::<gtk::Widget>(), preview_of(&t.a)] {
        pane.grab_focus();
        settle();
        go_to(&t.b);
        settle();
        go_to(&t.a);
        assert_focus(&t, &pane, "back on the split tab");
    }
}

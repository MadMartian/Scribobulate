//! TDD 20.25: closing a sidebar filter from its box hands the keyboard back to where the
//! filter took it from. Opened with the filter shortcut from a document pane, Escape on
//! the empty box returns to that pane — the reader's next keystrokes go to the document,
//! not into the list's type-to-filter, which reopened the filter.
//!
//! Its own module because `sidebarfilter.rs` is past the file-size limit.

use super::*;
use crate::testpump::{until, Clock};

const DOC: &str = "# Guide\n\n## Install\n\nbody\n\n## Usage\n\nbody\n";

fn open(id: &str, mode: &str) -> ApplicationWindow {
    let app = crate::window::testkit::test_app_suffixed(id);
    let window = crate::window::new_window(&app, "IT-filterescape", DOC, None);
    window.set_default_size(1000, 700);
    window.present();
    window.change_action_state("view-mode", &mode.to_variant());
    until(
        Clock::Idle,
        "the window to map with its outline built",
        || window.is_mapped() && super::outline_nav::outline_tree_model(&window).is_some(),
    );
    window
}

fn focus_is_in(window: &ApplicationWindow, pane: &impl IsA<gtk::Widget>) -> bool {
    GtkWindowExt::focus(window).is_some_and(|f| &f == pane.as_ref() || f.is_ancestor(pane))
}

fn focus_name(window: &ApplicationWindow) -> String {
    GtkWindowExt::focus(window)
        .map(|w| w.type_().name().to_string())
        .unwrap_or_else(|| "nothing".into())
}

/// Shift+F9 from `pane`, then Escape on the still-empty box: the focus must be back in
/// `pane`. Before the fix it went to the outline list.
fn escape_returns_to(window: &ApplicationWindow, pane: &gtk::Widget) {
    pane.grab_focus();
    until(
        Clock::Idle,
        "the document pane to hold the focus (precondition)",
        || focus_is_in(window, pane),
    );
    window
        .lookup_action("filter-outline")
        .expect("win.filter-outline is registered")
        .activate(None);
    let ch = winstate::chrome(window).expect("chrome");
    let entry = ch.outline_filter.entry.clone();
    until(Clock::Idle, "the filter box to take the focus", || {
        focus_is_in(window, &entry)
    });

    entry.emit_by_name::<()>("stop-search", &[]);
    assert!(
        !ch.outline_filter.bar.is_search_mode(),
        "Escape on an empty box closes the filter"
    );
    let landed =
        crate::testpump::until_or_for(Clock::Frame, std::time::Duration::from_millis(600), || {
            focus_is_in(window, pane)
        });
    assert!(
        landed,
        "Escape must hand the keyboard back to the document pane the filter was opened \
         from; it is on {}",
        focus_name(window)
    );
}

#[gtktest::test]
fn escape_from_the_outline_filter_returns_to_the_editor() {
    let _teardown = crate::window::testkit::Teardown::new();
    let window = open("filterescape.editor", "edit");
    let st = state(&window).expect("a tab");
    escape_returns_to(&window, st.editor.upcast_ref());
}

#[gtktest::test]
fn escape_from_the_outline_filter_returns_to_the_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let window = open("filterescape.preview", "preview");
    let view = super::actions::preview_text_view(&window).expect("a preview");
    escape_returns_to(&window, view.upcast_ref());
}

/// Split, nothing navigated: the editor the filter was opened from is still the scroll
/// driver, so it gets the keyboard back. (When the filter's Enter has moved the preview,
/// the preview drives and gets it instead — `outline_reload_tests` covers that: handing
/// it to the editor made the editor the driver and the preview snapped back.)
#[gtktest::test]
fn escape_from_the_outline_filter_in_split_returns_to_the_editor() {
    let _teardown = crate::window::testkit::Teardown::new();
    let window = open("filterescape.split", "split");
    let st = state(&window).expect("a tab");
    escape_returns_to(&window, st.editor.upcast_ref());
}

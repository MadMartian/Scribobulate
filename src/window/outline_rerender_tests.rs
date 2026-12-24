//! TDD 12.16 across a theme change and every other rebuild of the outline: the highlight
//! names the reader's section at once, in every view mode and every open window, with no
//! scroll and no caret move to correct it.
//!
//! The rebuilt list carries no highlight of its own. A scroll or a caret move puts it
//! back, so a case is only worth anything where neither follows the rebuild: Edit
//! anywhere, and Split and Preview with the page at the top. The case further down is
//! here for the opposite fault, a highlight read off a page not laid out yet.

use super::outline_reload_tests::{
    document, layout_valid, open, park_in_editor, park_in_preview, parked, selected_title,
    split_preview_and_heading_line, target_line, TARGET,
};
use super::*;
use crate::testpump::{until, Clock};

/// Where the reader is when the outline is rebuilt.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    /// Caret and page where the document opens: on its first heading, `Book`.
    Top,
    /// Parked on [`TARGET`], far down.
    Target,
}

impl Place {
    fn section(self) -> &'static str {
        match self {
            Self::Top => "Book",
            Self::Target => TARGET,
        }
    }

    fn go(self, window: &ApplicationWindow, mode: &str, doc: &str) {
        match (self, mode) {
            (Self::Top, _) => until(
                Clock::Frame,
                "the outline to be on the first heading",
                || selected_title(window).as_deref() == Some("Book"),
            ),
            (Self::Target, "preview") => {
                park_in_preview(window, false);
                parked(window, split_preview_and_heading_line(window).1);
            }
            (Self::Target, _) => {
                park_in_editor(window, doc, false);
                parked(window, target_line(doc) + 2);
            }
        }
    }
}

/// The highlight is `place`'s section now, and still is once the page has its heights.
fn assert_highlight(window: &ApplicationWindow, mode: &str, place: Place, after: &str) {
    assert_eq!(
        selected_title(window).as_deref(),
        Some(place.section()),
        "{mode}, {place:?}: highlighted at once after {after}"
    );
    if mode != "edit" {
        let view = split_preview_and_heading_line(window).0;
        layout_valid(view.upcast_ref(), "the page's layout to be valid");
    }
    assert_eq!(
        selected_title(window).as_deref(),
        Some(place.section()),
        "{mode}, {place:?}: and still once laid out after {after}"
    );
}

fn run(mode: &str) {
    let doc = document();
    for place in [Place::Top, Place::Target] {
        let front = open(&format!("outline_rerender.{mode}.{place:?}"), mode, &doc);
        let app = front.application().expect("the window's application");
        // The sweep covers every window, so the one behind must come through it too.
        let behind = crate::window::new_window(&app, "IT", &doc, None);
        until(Clock::Idle, "the second window to map", || {
            behind.is_mapped()
        });
        behind.change_action_state("view-mode", &mode.to_variant());
        place.go(&front, mode, &doc);
        Place::Top.go(&behind, mode, &doc);

        crate::app::re_render_all_windows(&app);
        assert_highlight(&front, mode, place, "a theme change");
        assert_highlight(&behind, mode, Place::Top, "a theme change, window behind");

        // The choke point itself, which is what every other rebuild goes through.
        refresh_outline(&front);
        assert_highlight(&front, mode, place, "a rebuild of the outline alone");
        crate::window::testkit::teardown([front, behind], ());
    }
}

#[gtktest::test]
fn a_theme_change_keeps_the_outline_highlight_in_edit() {
    let _teardown = crate::window::testkit::Teardown::new();
    run("edit");
}

#[gtktest::test]
fn a_theme_change_keeps_the_outline_highlight_in_split() {
    let _teardown = crate::window::testkit::Teardown::new();
    run("split");
}

#[gtktest::test]
fn a_theme_change_keeps_the_outline_highlight_in_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    run("preview");
}

/// In Preview the section shown before the rebuild stands only until the page is laid
/// out: where it is not the page's own, the page wins with no scroll to prompt it.
/// Mutation-checked: without the read after layout, the highlight stays on `Book`.
#[gtktest::test]
fn the_page_overrules_the_held_section_once_it_is_laid_out() {
    let _teardown = crate::window::testkit::Teardown::new();
    let doc = document();
    let window = open("outline_rerender.held", "preview", &doc);
    Place::Target.go(&window, "preview", &doc);
    let st = state(&window).expect("tab");
    let first = st.outline_paths.borrow().first().cloned();
    *st.outline_spy_doc.borrow_mut() = first;

    refresh_outline(&window);
    assert_eq!(
        selected_title(&window).as_deref(),
        Some("Book"),
        "precondition: the held section is what shows first"
    );
    let view = split_preview_and_heading_line(&window).0;
    layout_valid(view.upcast_ref(), "the page's layout to be valid");
    assert_eq!(selected_title(&window).as_deref(), Some(TARGET));
}

//! Replace All when there is nothing to replace (TDD 11.22).
//!
//! Its own module because `bartests` is already over the file-size limit.

use super::super::testkit::test_app;
use super::testkit::search;
use crate::winstate::state;
use gtk::prelude::*;

/// The footer line Replace All left, as the status stack composes it.
fn footer(st: &crate::winstate::TabState) -> String {
    st.chrome().status.borrow().label_text()
}

/// Replace All with no match changes nothing and says "0 replacements made"; so does a
/// second Replace All straight after one that replaced everything.
///
/// Both used to end the process: the `sourceview5` binding asserted that a count of 0
/// comes with an error, and GtkSourceView returns 0 with no error when nothing matched.
/// MUTATION-CHECKED: calling `SearchContext::replace_all` from `replace_all_matches`
/// again fails this test with that assertion.
#[gtktest::test]
fn replace_all_with_nothing_to_replace_changes_nothing_and_says_so() {
    let _teardown = crate::window::testkit::Teardown::new();
    const DOC: &str = "one target\ntwo target\n";
    let app = test_app("com.extollit.scribobulate.integrationtest.replacenone");
    let win = crate::window::new_window(&app, "IT-replacenone", DOC, None);
    win.change_action_state("view-mode", &"edit".to_variant());
    let st = state(&win).expect("a tab");

    search(&win, "zzqqxx");
    super::replace_all_matches(&win, &st, "anything");
    assert_eq!(
        crate::saferizer::BufferText::of(&st.editor_buf).into_string(),
        DOC,
        "nothing matched, so nothing changes"
    );
    let shown = footer(&st);
    assert!(
        shown.contains("0 replacements made"),
        "the reader pressed a button; the footer says it found nothing to do — got {shown:?}"
    );

    search(&win, "target");
    super::replace_all_matches(&win, &st, "TOKEN");
    assert_eq!(
        crate::saferizer::BufferText::of(&st.editor_buf).into_string(),
        "one TOKEN\ntwo TOKEN\n",
        "precondition: the first Replace All replaces both"
    );
    assert!(footer(&st).contains("2 replacements made"));
    super::replace_all_matches(&win, &st, "TOKEN");
    let shown = footer(&st);
    assert!(
        shown.contains("0 replacements made"),
        "a second Replace All finds nothing left — got {shown:?}"
    );
}

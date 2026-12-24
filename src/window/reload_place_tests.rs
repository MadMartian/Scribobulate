//! TDD 3.2b: an explicit reload (File ▸ Reload, the toolbar button, the conflict prompt's
//! button) keeps the reader's place and caret in Edit and Side by Side, and a live reload
//! in Preview keeps the keyboard in the page it replaces.
//!
//! The reload used to write the file's text into the editor, which puts the viewport and
//! the caret on the first line, and only then re-issue the view mode, which read the place
//! from the editor and put both panes at the top.

use super::*;
use crate::testpump::{drain_for, until, Clock};
use glib::translate::IntoGlib;
use std::time::Duration;

const SECTIONS: usize = 60;
/// The heading the reader has at the top, and its line: each section is six lines, after
/// the first two.
const PLACE: i32 = 2 + 29 * 6;
const ABOVE: &str = "# Added above\n\nBy another program.\n\n";

fn document() -> String {
    (1..=SECTIONS).fold("# Guide\n\n".to_string(), |doc, n| {
        doc + &format!("## Section {n}\n\nOne paragraph of {n}.\n\nAnother paragraph.\n\n")
    })
}

struct Opened {
    window: ApplicationWindow,
    st: Rc<TabState>,
    path: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

/// A file open in `mode` with its caret on `caret_line`, showing [`PLACE`] at the top.
fn open(id: &str, mode: &str, caret_line: i32) -> Opened {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("long.md");
    std::fs::write(&path, document()).expect("a document");
    let app = crate::window::testkit::test_app_suffixed(&format!("reloadplace{id}"));
    let window = crate::window::new_window(&app, "IT-reloadplace", &document(), Some(&path));
    window.set_default_size(1000, 700);
    window.present();
    until(Clock::Frame, "the window to map", || window.is_mapped());
    window.change_action_state("view-mode", &mode.to_variant());
    settle();
    let st = state(&window).expect("a tab");
    let caret = st.editor_buf.iter_at_line(caret_line).expect("a line");
    st.editor_buf.place_cursor(&caret);
    if mode == "preview" {
        super::panescroll::preview_to_heading(&st, 30);
    } else {
        super::panescroll::editor_to_line(&st, PLACE);
        until(Clock::Frame, "the editor to reach the place", || {
            editor_top(&st) == PLACE
        });
    }
    settle();
    Opened {
        window,
        st,
        path,
        _dir: dir,
    }
}

fn settle() {
    drain_for(Clock::Frame, Duration::from_millis(400));
}

fn editor_top(st: &Rc<TabState>) -> i32 {
    crate::saferizer::viewport::ViewportTopIter::of(&st.editor).line()
}

fn preview(st: &Rc<TabState>) -> crate::codeview::CodePreviewView {
    st.split
        .preview_scroller()
        .and_then(|s| s.child())
        .and_downcast()
        .expect("a preview")
}

fn preview_top(st: &Rc<TabState>) -> i32 {
    crate::saferizer::viewport::ViewportTopIter::of(&preview(st)).line()
}

/// File ▸ Reload past its prompt, waited on to its end.
fn reload(o: &Opened) {
    super::reload::reload_from_disk(&o.window);
    until(Clock::Worker, "the reload to land", || {
        !o.st.doc_epoch.explicit_outstanding()
    });
    settle();
    settle();
}

fn caret_line(st: &Rc<TabState>) -> i32 {
    st.editor_buf
        .iter_at_mark(&st.editor_buf.get_insert())
        .line()
}

/// Unchanged, changed above the place, and over unsaved edits, with the caret away from
/// the view. As after a live reload the place and the caret are lines (TDD 3.2), so text
/// added above shows that much earlier in the document.
#[gtktest::test]
fn an_explicit_reload_keeps_the_place_and_the_caret_in_the_editor_modes() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "split"] {
        for case in ["unchanged", "changed above", "unsaved edits"] {
            let o = open(&format!("{mode}{}", case.replace(' ', "")), mode, 8);
            let shown = (mode == "split").then(|| preview_top(&o.st));
            let on_disk = match case {
                "changed above" => format!("{ABOVE}{}", document()),
                _ => document(),
            };
            std::fs::write(&o.path, &on_disk).expect("rewrite");
            if case == "unsaved edits" {
                let mut end = o.st.editor_buf.end_iter();
                o.st.editor_buf.insert(&mut end, "typed, never saved\n");
                settle();
            }
            reload(&o);
            assert_eq!(o.st.editor_text(), on_disk, "{mode}, {case}: it reloaded");
            assert!(!o.st.is_dirty(), "{mode}, {case}: nothing is unsaved");
            assert_eq!(editor_top(&o.st), PLACE, "{mode}, {case}: the editor");
            assert_eq!(caret_line(&o.st), 8, "{mode}, {case}: the caret");
            if let Some(shown) = shown {
                let now = preview_top(&o.st);
                assert!(
                    (now - shown).abs() <= 2,
                    "{mode}, {case}: the preview was at {shown}, now {now}"
                );
            }
            o.window.close();
        }
    }
}

/// A place reached by scrolling the preview, with the keyboard in it, or on the toolbar
/// button just clicked. Handing the keyboard back after the reload made the preview, whose
/// text was not placed yet, lead the split's scroll sync and pull both panes to the top.
#[gtktest::test]
fn an_explicit_reload_keeps_a_split_reader_in_the_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("inpreview", "split", 0);
    for from_toolbar in [false, true] {
        preview(&o.st).grab_focus();
        super::panescroll::preview_to_heading(&o.st, 40);
        settle();
        let (ed, pv) = (editor_top(&o.st), preview_top(&o.st));
        assert!(ed > PLACE, "precondition: the editor followed, at {ed}");
        if from_toolbar {
            o.st.chrome().documents_btn.grab_focus();
            assert!(
                !super::panefocus::focus_is_within(&o.window, preview(&o.st).upcast_ref()),
                "precondition: the toolbar has the keyboard"
            );
        }
        reload(&o);
        let now = (editor_top(&o.st), preview_top(&o.st));
        assert!(
            (now.0 - ed).abs() <= 2 && (now.1 - pv).abs() <= 2,
            "from the toolbar {from_toolbar}: editor and preview were at {:?}, now {now:?}",
            (ed, pv)
        );
        assert!(
            super::panefocus::focus_is_within(&o.window, preview(&o.st).upcast_ref()),
            "from the toolbar {from_toolbar}: the preview has the keyboard"
        );
    }
}

/// A reload hands the split's lead to the editor while the keyboard stays in the preview,
/// so a key there has to take the lead back; otherwise Page Down scrolls the preview and
/// the sync returns it at once.
#[gtktest::test]
fn a_key_in_the_split_preview_scrolls_it_after_a_reload() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("key", "split", 0);
    preview(&o.st).grab_focus();
    super::panescroll::preview_to_heading(&o.st, 20);
    settle();
    reload(&o);
    let before = preview_top(&o.st);
    let pane = o.st.split.preview_scroller().expect("a preview");
    let keys: Vec<gtk::EventControllerKey> = pane
        .observe_controllers()
        .into_iter()
        .filter_map(|c| c.ok().and_downcast())
        .collect();
    for k in keys {
        k.emit_by_name::<bool>(
            "key-pressed",
            &[
                &gdk::Key::Page_Down.into_glib(),
                &0u32,
                &gdk::ModifierType::empty(),
            ],
        );
    }
    // What the key's binding does on the view (`GtkTextView::move-cursor`).
    preview(&o.st).emit_by_name::<()>("move-cursor", &[&gtk::MovementStep::Pages, &1i32, &false]);
    settle();
    let after = preview_top(&o.st);
    assert!(after > before + 5, "paged from line {before} to {after}");
}

/// A live reload in Preview replaces the page's widget; the keyboard goes to the new one
/// when the old one had it, and stays put otherwise.
#[gtktest::test]
fn a_live_reload_in_preview_keeps_the_keyboard_where_it_was() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("livefocus", "preview", 0);
    let old = preview(&o.st);
    old.grab_focus();
    super::reload::apply_external_reload(&o.window, &format!("{}more\n", document()));
    settle();
    assert!(old != preview(&o.st), "precondition: the page was replaced");
    drop(old);
    assert!(
        super::panefocus::focus_is_within(&o.window, preview(&o.st).upcast_ref()),
        "the new page has the keyboard, got {:?}",
        GtkWindowExt::focus(&o.window).map(|w| w.type_().name())
    );

    let ch = o.st.chrome();
    ch.find_bar_revealer.set_reveal_child(true);
    until(Clock::Frame, "the find field to map", || {
        ch.find_entry.is_mapped()
    });
    ch.find_entry.grab_focus();
    super::reload::apply_external_reload(&o.window, &document());
    settle();
    assert!(
        super::panefocus::focus_is_within(&o.window, ch.find_entry.upcast_ref()),
        "a reload the reader did not ask for leaves the find field alone"
    );
}

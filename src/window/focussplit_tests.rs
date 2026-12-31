//! TDD 9.41 — Focus Here in Side by Side leaves the place in view in BOTH panes.

use super::*;
use crate::preview::lineanchor::{put_on_top_row, LineAnchor};
use crate::testpump::{drain_for, Clock};
use std::rc::Rc;

const NEEDLE: &str = "needle";

/// Text above and below, a tall picture, `between` short paragraphs, then the place.
fn document(between: usize) -> String {
    let filler = |tag: &str, n: usize| -> String {
        (0..n)
            .map(|i| format!("Filler {tag} paragraph {i}.\n\n"))
            .collect()
    };
    format!(
        "{}![tall](tall.png)\n\n{}The {NEEDLE} sits here.\n\n{}",
        filler("before", 30),
        filler("between", between),
        filler("after", 40),
    )
}

struct Rig {
    window: ApplicationWindow,
    st: Rc<crate::winstate::TabState>,
    _teardown: crate::window::testkit::Teardown,
    _theme: crate::window::testkit::ThemeSheet,
    _dir: tempfile::TempDir,
}

fn open(app_id: &str, md: &str, picture_height: i32, mode: &str) -> Rig {
    let teardown = crate::window::testkit::Teardown::new();
    let theme = crate::window::testkit::ThemeSheet::of_the_app();
    let dir = tempfile::tempdir().expect("a directory");
    let picture = gtk::gdk_pixbuf::Pixbuf::new(
        gtk::gdk_pixbuf::Colorspace::Rgb,
        false,
        8,
        200,
        picture_height,
    )
    .expect("allocate pixbuf");
    picture.fill(0x80_80_80_ff);
    picture
        .savev(dir.path().join("tall.png"), "png", &[])
        .expect("save png");
    let doc = dir.path().join("doc.md");
    std::fs::write(&doc, md).expect("write the document");
    let app = crate::window::testkit::test_app_suffixed(app_id);
    let window = crate::window::new_window(&app, "IT", md, Some(&doc));
    window.set_default_size(900, 600);
    window.present();
    crate::window::change_action_state(&window, "view-mode", &mode.to_variant());
    let st = state(&window).expect("tab state");
    crate::window::testkit::settle_panes(&st);
    Rig {
        window,
        st,
        _teardown: teardown,
        _theme: theme,
        _dir: dir,
    }
}

fn preview_view(st: &crate::winstate::TabState) -> gtk::TextView {
    st.split
        .preview_scroller()
        .and_then(|sw| sw.child())
        .and_downcast()
        .expect("the preview's view")
}

fn needle_in(view: &gtk::TextView) -> (gtk::TextIter, gtk::TextIter) {
    view.buffer()
        .start_iter()
        .forward_search(NEEDLE, gtk::TextSearchFlags::empty(), None)
        .expect("the needle")
}

/// How far down `view`'s viewport the needle's row starts, in viewport heights.
fn height_in(view: &gtk::TextView) -> f64 {
    let row = view.iter_location(&needle_in(view).0);
    let page = view.visible_rect();
    f64::from(row.y() - page.y()) / f64::from(page.height())
}

/// Select the needle in `source` and run `action`, then let everything come to rest.
fn focus(rig: &Rig, source: &gtk::TextView, action: &str) {
    let (start, end) = needle_in(source);
    source.buffer().select_range(&start, &end);
    gtk::prelude::WidgetExt::activate_action(&rig.window, action, None).expect(action);
    drain_for(Clock::Frame, std::time::Duration::from_millis(300));
    crate::window::testkit::settle_panes(&rig.st);
}

fn assert_both_show(rig: &Rig, least: f64, most: f64) {
    let editor: gtk::TextView = rig.st.editor.clone().upcast();
    let preview = preview_view(&rig.st);
    let places = || (height_in(&editor), height_in(&preview));
    let first = places();
    for (name, at) in [("editor", first.0), ("preview", first.1)] {
        assert!(
            (least..=most).contains(&at),
            "{name}: the place is {at:.2} viewport heights down (both {first:?})"
        );
    }
    scrollsync::queue_scroll_sync(&rig.window);
    drain_for(Clock::Frame, std::time::Duration::from_millis(300));
    crate::window::testkit::settle_panes(&rig.st);
    let again = places();
    assert!(
        (first.0 - again.0).abs() < 0.02 && (first.1 - again.1).abs() < 0.02,
        "another sync pass moved the panes: {first:?} then {again:?}"
    );
}

#[gtktest::test]
fn focus_in_editor_keeps_the_place_in_view_under_a_tall_picture() {
    let rig = open("focussplit.editor", &document(4), 1400, "split");
    focus(&rig, &preview_view(&rig.st), "win.focus-in-editor");
    assert_both_show(&rig, 0.1, 0.9);
}

#[gtktest::test]
fn focus_in_preview_centres_the_place_under_a_tall_picture() {
    let rig = open("focussplit.preview", &document(4), 1400, "split");
    focus(
        &rig,
        &rig.st.editor.clone().upcast(),
        "win.focus-in-preview",
    );
    assert_both_show(&rig, 0.1, 0.9);
}

#[gtktest::test]
fn focus_here_centres_the_place_in_both_panes_where_nothing_is_tall() {
    let rig = open("focussplit.plain", &document(30), 2, "split");
    for (source, action) in [
        (preview_view(&rig.st), "win.focus-in-editor"),
        (rig.st.editor.clone().upcast(), "win.focus-in-preview"),
    ] {
        focus(&rig, &source, action);
        assert_both_show(&rig, 0.35, 0.65);
    }
}

#[gtktest::test]
fn focus_here_keeps_a_table_cell_in_view_in_both_panes() {
    let md = document(4).replace(
        &format!("The {NEEDLE} sits here."),
        &format!("| a | b |\n|---|---|\n| one | two |\n| three | {NEEDLE} |"),
    );
    let rig = open("focussplit.cell", &md, 1400, "split");
    let editor: gtk::TextView = rig.st.editor.clone().upcast();
    let preview = preview_view(&rig.st);
    let code: crate::codeview::CodePreviewView = preview.clone().downcast().expect("preview");
    // The cell, and how far down the preview's viewport its row starts.
    let cell_height = || {
        let (anchor, label) = crate::preview::cell_search_targets(&code)
            .into_iter()
            .find(|(_, label)| label.text() == NEEDLE)
            .expect("the cell");
        let buffer = preview.buffer();
        let table = buffer
            .iter_at_offset(anchor)
            .child_anchor()
            .expect("the table");
        let (y, _) = crate::codeview::cell_row_y_h(&preview, &buffer, &table, &label);
        let page = preview.visible_rect();
        (f64::from(y) - f64::from(page.y())) / f64::from(page.height())
    };
    let shown = |at: f64| (0.0..0.95).contains(&at);

    focus(&rig, &editor, "win.focus-in-preview");
    let (in_editor, in_preview) = (height_in(&editor), cell_height());
    assert!(
        shown(in_editor) && shown(in_preview),
        "to the preview: editor {in_editor:.2}, preview {in_preview:.2}"
    );

    // Back again, from the cell the command selected, with both panes moved away.
    put_on_top_row(&editor, LineAnchor::line_start(0));
    rig.st.scroll.driver.set(ScrollDriver::Editor);
    crate::window::testkit::settle_panes(&rig.st);
    gtk::prelude::WidgetExt::activate_action(&rig.window, "win.focus-in-editor", None)
        .expect("to the editor");
    drain_for(Clock::Frame, std::time::Duration::from_millis(300));
    crate::window::testkit::settle_panes(&rig.st);
    let (in_editor, in_preview) = (height_in(&editor), cell_height());
    assert!(
        shown(in_editor) && shown(in_preview),
        "to the editor: editor {in_editor:.2}, preview {in_preview:.2}"
    );
}

#[gtktest::test]
fn a_place_both_panes_cannot_show_is_centred_in_the_target_alone() {
    // One row of the preview, sixty lines of the editor: whatever the preview has at its
    // top, the editor's top is above the comment or the preview is past the words.
    let md = document(30).replace(
        "The needle",
        &format!("Start <!--\n{}--> the needle", "hidden\n".repeat(60)),
    );
    let rig = open("focussplit.neither", &md, 2, "split");
    focus(
        &rig,
        &rig.st.editor.clone().upcast(),
        "win.focus-in-preview",
    );
    let preview = height_in(&preview_view(&rig.st));
    let editor = height_in(rig.st.editor.upcast_ref());
    assert!(
        (0.4..0.6).contains(&preview) && !(0.0..1.0).contains(&editor),
        "preview {preview:.2} editor {editor:.2}"
    );
}

#[gtktest::test]
fn focus_here_centres_the_place_in_a_single_pane() {
    for (app_id, mode, action) in [
        ("focussplit.toedit", "preview", "win.focus-in-editor"),
        ("focussplit.topreview", "edit", "win.focus-in-preview"),
    ] {
        let rig = open(app_id, &document(30), 2, mode);
        let editor: gtk::TextView = rig.st.editor.clone().upcast();
        let source = if mode == "edit" {
            editor.clone()
        } else {
            preview_view(&rig.st)
        };
        focus(&rig, &source, action);
        let at = if mode == "edit" {
            height_in(&preview_view(&rig.st))
        } else {
            height_in(&editor)
        };
        assert!((0.4..0.6).contains(&at), "{action}: {at:.2}");
    }
}

/// Focus Here to the editor, leaving the solve still to run again.
fn focus_and_leave_pending(rig: &Rig) {
    let preview = preview_view(&rig.st);
    let (start, end) = needle_in(&preview);
    preview.buffer().select_range(&start, &end);
    gtk::prelude::WidgetExt::activate_action(&rig.window, "win.focus-in-editor", None)
        .expect("to the editor");
    assert!(
        rig.st.scroll.focusing.get().is_some(),
        "a solve should be waiting"
    );
}

/// Where the editor comes to rest once any waiting solve has had its turn.
fn editor_rest(rig: &Rig) -> f64 {
    drain_for(Clock::Frame, std::time::Duration::from_millis(800));
    crate::window::testkit::settle_panes(&rig.st);
    rig.st
        .editor
        .vadjustment()
        .expect("the editor scrolls")
        .value()
}

#[gtktest::test]
fn a_solve_still_waiting_gives_way_to_the_readers_scroll() {
    let rig = open("focussplit.wheel", &document(30), 2, "split");
    focus_and_leave_pending(&rig);
    let pane = rig
        .st
        .editor
        .parent()
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("the editor's scroller");
    // The view and its scroller both have a say in a wheel event.
    for widget in [rig.st.editor.upcast_ref::<gtk::Widget>(), pane.upcast_ref()] {
        for controller in widget.observe_controllers().into_iter().flatten() {
            if let Ok(wheel) = controller.downcast::<gtk::EventControllerScroll>() {
                wheel.emit_by_name::<bool>("scroll", &[&0.0f64, &1.0f64]);
            }
        }
    }
    let adj = pane.vadjustment();
    let asked = adj.value() + 60.0;
    crate::saferizer::scrollpos::jump(&adj, asked);
    let rested = editor_rest(&rig);
    assert!(
        (rested - asked).abs() < 1.0,
        "the reader scrolled to {asked}, the editor went to {rested}"
    );
}

#[gtktest::test]
fn a_solve_still_waiting_gives_way_to_another_navigation() {
    let rig = open("focussplit.navigation", &document(30), 2, "split");
    focus_and_leave_pending(&rig);
    let buffer = rig.st.editor.buffer();
    let top = buffer.create_mark(None, &buffer.start_iter(), true);
    panescroll::editor_to_mark(&rig.st, &top, panescroll::Placement::TOP);
    let rested = editor_rest(&rig);
    assert!(
        rested < 40.0,
        "the navigation to the top was undone: the editor is at {rested}"
    );
}

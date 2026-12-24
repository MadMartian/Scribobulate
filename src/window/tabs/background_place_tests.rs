//! The reader's place in a tab whose preview is dropped while another tab is shown
//! (Reading-Position Preservation CAM row 4): a theme change drops every background
//! preview, and the one built in its place opens where the reader was.

use super::super::*;
use crate::saferizer::viewport::ViewportTopIter;
use crate::testpump::{drain_for, until, until_started_then_stable, Clock};
use std::time::Duration;

fn document() -> String {
    (0..80)
        .map(|n| {
            format!(
                "## Section {n}\n\nA paragraph long enough to wrap onto a second display row \
                 in a pane of this width, so that line heights differ from a bare count.\n\n\
                 Another one.\n\n"
            )
        })
        .collect()
}

struct Tabs {
    window: ApplicationWindow,
    app: gtk::Application,
    /// The tab the reader left.
    left: Rc<TabState>,
    /// The one they are on now.
    other: Rc<TabState>,
}

fn show(tab: &Rc<TabState>) {
    tab.chrome().tabs.focus_page(&tab.content_box);
    until(Clock::Frame, "the tab to show", || {
        tab.content_box.is_mapped()
    });
    // The place is put back in steps while the page is measured, so both must hold still.
    until_started_then_stable(
        Clock::Frame,
        "the shown page to be laid out",
        Duration::from_secs(30),
        || {
            panes(tab)
                .iter()
                .all(|sw| sw.vadjustment().page_size() > 1.0)
        },
        Duration::from_millis(400),
        || {
            panes(tab)
                .iter()
                .map(|sw| (sw.vadjustment().upper(), sw.vadjustment().value()))
                .collect::<Vec<_>>()
        },
    );
}

/// The panes of `tab` on screen.
fn panes(tab: &TabState) -> Vec<gtk::ScrolledWindow> {
    [
        Some(tab.split.editor_scroller()),
        tab.split.preview_scroller(),
    ]
    .into_iter()
    .flatten()
    .filter(|sw| sw.is_mapped())
    .collect()
}

fn preview(tab: &TabState) -> crate::codeview::CodePreviewView {
    tab.split
        .preview_scroller()
        .and_then(|sw| sw.child())
        .and_downcast()
        .expect("a preview")
}

fn preview_top(tab: &TabState) -> i32 {
    ViewportTopIter::of(&preview(tab)).line()
}

fn editor_top(tab: &TabState) -> i32 {
    ViewportTopIter::of(&tab.editor).line()
}

/// Drag `sw`'s scrollbar to `share` of the way down: the signal a drag emits, which is
/// what tells the preview that the reader, and not the app, moved it.
///
/// Waits for the whole page to be measured first: a share of a page still growing is a
/// place further up than the test asked for.
fn drag_to(sw: &gtk::ScrolledWindow, share: f64) {
    let adj = sw.vadjustment();
    until_started_then_stable(
        Clock::Frame,
        "the page to be measured",
        Duration::from_secs(30),
        || adj.page_size() > 1.0 && adj.upper() > 4.0 * adj.page_size(),
        Duration::from_millis(400),
        || adj.upper(),
    );
    let bar: gtk::Range = sw
        .vscrollbar()
        .first_child()
        .and_downcast()
        .expect("the scrollbar's range");
    let to = (sw.vadjustment().upper() * share).floor();
    bar.emit_by_name::<bool>("change-value", &[&gtk::ScrollType::Jump, &to]);
    drain_for(Clock::Frame, Duration::from_millis(300));
}

fn tabs(suffix: &str, mode: &str, path: Option<&std::path::Path>) -> Tabs {
    let app = crate::window::testkit::test_app(&format!(
        "com.extollit.scribobulate.integrationtest.bgplace{suffix}"
    ));
    let window = crate::window::new_window(&app, "IT", &document(), path);
    window.set_default_size(900, 600);
    window.present();
    until(Clock::Frame, "the window to map", || window.is_mapped());
    let left = state(&window).expect("the first tab");
    window.change_action_state("view-mode", &mode.to_variant());
    drain_for(Clock::Frame, Duration::from_millis(400));
    if mode == "preview" {
        drag_to(&left.split.preview_scroller().expect("a preview"), 0.6);
        assert!(preview_top(&left) > 100, "precondition: far down the page");
    } else {
        drag_to(&left.split.editor_scroller(), 0.6);
        assert!(editor_top(&left) > 100, "precondition: far down the text");
    }
    let id = create_tab_in_window(&window, "# Other\n\nbody", None, false, false).expect("a tab");
    let other = winstate::tab_by_id(id).expect("the second tab");
    drain_for(Clock::Frame, Duration::from_millis(200));
    assert_eq!(state(&window).map(|s| s.id), Some(other.id));
    Tabs {
        window,
        app,
        left,
        other,
    }
}

fn change_theme(app: &gtk::Application) {
    crate::app::re_render_all_windows(app);
}

/// Long enough for the pre-render pump to have built the preview again.
fn let_the_pump_run(tab: &TabState) {
    until(Clock::Idle, "the pump to build the preview again", || {
        !tab.needs_render.get()
    });
}

#[gtktest::test]
fn a_theme_change_keeps_the_place_of_a_background_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = tabs("once", "preview", None);
    let before = preview_top(&t.left);

    change_theme(&t.app);
    show(&t.left);
    assert_eq!(preview_top(&t.left), before, "shown before the pump ran");

    show(&t.other);
    change_theme(&t.app);
    let_the_pump_run(&t.left);
    show(&t.left);
    assert_eq!(preview_top(&t.left), before, "shown after the pump ran");
}

#[gtktest::test]
fn two_theme_changes_keep_the_place_of_a_background_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = tabs("twice", "preview", None);
    let before = preview_top(&t.left);

    change_theme(&t.app);
    change_theme(&t.app);
    show(&t.left);
    assert_eq!(preview_top(&t.left), before, "with nothing between them");

    show(&t.other);
    change_theme(&t.app);
    let_the_pump_run(&t.left);
    change_theme(&t.app);
    let_the_pump_run(&t.left);
    show(&t.left);
    assert_eq!(
        preview_top(&t.left),
        before,
        "with the preview rebuilt between"
    );
}

/// A zoom re-renders a background preview in place, here one rebuilt and not yet shown.
#[gtktest::test]
fn a_zoom_keeps_the_place_of_a_background_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = tabs("zoom", "preview", None);
    let before = preview_top(&t.left);

    zoom::apply_zoom(&t.window, 1.2);
    show(&t.left);
    assert_eq!(
        preview_top(&t.left),
        before,
        "a preview the reader had seen"
    );

    show(&t.other);
    change_theme(&t.app);
    let_the_pump_run(&t.left);
    zoom::apply_zoom(&t.window, 1.0);
    show(&t.left);
    assert_eq!(preview_top(&t.left), before, "a rebuilt one not yet shown");
}

#[gtktest::test]
fn a_theme_change_keeps_both_panes_of_a_background_split() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = tabs("split", "split", None);
    let before = (editor_top(&t.left), preview_top(&t.left));
    for _ in 0..2 {
        change_theme(&t.app);
        change_theme(&t.app);
        show(&t.left);
        assert_eq!((editor_top(&t.left), preview_top(&t.left)), before);
        show(&t.other);
    }
}

/// The same with the PREVIEW the pane the reader scrolled, which the editor followed.
#[gtktest::test]
fn a_theme_change_keeps_a_background_split_read_in_its_preview() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = tabs("splitpreview", "split", None);
    show(&t.left);
    // A drag on this pane is what makes it lead; the press that does it has no signal.
    t.left.scroll.driver.set(winstate::ScrollDriver::Preview);
    drag_to(&t.left.split.preview_scroller().expect("a preview"), 0.4);
    let before = preview_top(&t.left);
    for round in 1..=3 {
        show(&t.other);
        change_theme(&t.app);
        change_theme(&t.app);
        show(&t.left);
        assert_eq!(preview_top(&t.left), before, "round {round}");
    }
}

#[gtktest::test]
fn a_tab_never_shown_opens_at_its_top_after_a_theme_change() {
    let _teardown = crate::window::testkit::Teardown::new();
    let t = tabs("nevershown", "preview", None);
    let id = create_tab_in_window(&t.window, &document(), None, false, true).expect("a tab");
    let never = winstate::tab_by_id(id).expect("the deferred tab");
    change_theme(&t.app);
    let_the_pump_run(&never);
    change_theme(&t.app);
    let_the_pump_run(&never);
    show(&never);
    assert_eq!(preview_top(&never), 0);
}

/// The file changed too while the tab was away: the reload that waits for the tab to be
/// shown takes the place on, as it does for the tab in front.
#[gtktest::test]
fn a_background_preview_keeps_its_place_through_a_theme_change_and_a_reload() {
    let _teardown = crate::window::testkit::Teardown::new();
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("doc.md");
    std::fs::write(&path, document()).expect("write");
    let t = tabs("reload", "preview", Some(&path));
    let before = preview_top(&t.left);

    change_theme(&t.app);
    std::fs::write(&path, document() + "\nappended\n").expect("rewrite");
    t.left.pending_external.set(true);
    show(&t.left);
    until(Clock::Worker, "the reload to reach the document", || {
        t.left.source().contains("appended")
    });
    drain_for(Clock::Frame, Duration::from_millis(400));
    assert_eq!(preview_top(&t.left), before);
}

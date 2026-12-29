//! TDD 3.2b: an explicit reload (File ▸ Reload, the toolbar button, the conflict prompt's
//! button) keeps the reader's place and caret in Edit and Side by Side, and a live reload
//! in Preview keeps the keyboard in the page it replaces.
//!
//! The reload used to write the file's text into the editor, which puts the viewport and
//! the caret on the first line, and only then re-issue the view mode, which read the place
//! from the editor and put both panes at the top.

use super::testkit::settle_panes;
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
    let st = state(&window).expect("a tab");
    settle_panes(&st);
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
    settle_panes(&st);
    Opened {
        window,
        st,
        path,
        _dir: dir,
    }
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
    settle_panes(&o.st);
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
                settle_panes(&o.st);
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
        settle_panes(&o.st);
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
    settle_panes(&o.st);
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
    settle_panes(&o.st);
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
    settle_panes(&o.st);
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
    settle_panes(&o.st);
    assert!(
        super::panefocus::focus_is_within(&o.window, ch.find_entry.upcast_ref()),
        "a reload the reader did not ask for leaves the find field alone"
    );
}

/// Scroll one pane of the split as the wheel does: the input marks it as the one that
/// leads, then its position changes.
fn wheel_to(st: &Rc<TabState>, leads: ScrollDriver, value: f64) {
    let pane = turn_wheel(st, leads, 1.0);
    crate::saferizer::scrollpos::jump(&pane.vadjustment(), value);
    settle_panes(st);
}

/// Turn the wheel over the text of a pane, which scrolls it as GTK does.
fn turn_wheel(st: &Rc<TabState>, leads: ScrollDriver, notches: f64) -> gtk::ScrolledWindow {
    let pane = match leads {
        ScrollDriver::Editor => st.split.editor_scroller(),
        ScrollDriver::Preview => st.split.preview_scroller().expect("a preview"),
    };
    for widget in pane.child().into_iter().chain([pane.clone().upcast()]) {
        for controller in widget.observe_controllers().into_iter().flatten() {
            if let Ok(scroll) = controller.downcast::<gtk::EventControllerScroll>() {
                scroll.emit_by_name::<bool>("scroll", &[&0.0f64, &notches]);
            }
        }
    }
    assert_eq!(st.scroll.driver.get(), leads, "the input was taken");
    pane
}

fn furthest(pane: &gtk::ScrolledWindow) -> f64 {
    pane.vadjustment().upper() - pane.vadjustment().page_size()
}

/// Both panes' positions, in pixels.
fn stand(st: &Rc<TabState>) -> (f64, f64) {
    let preview = st.split.preview_scroller().expect("a preview");
    (
        st.split.editor_scroller().vadjustment().value(),
        preview.vadjustment().value(),
    )
}

/// The hold and each restore wait apart, so the hold's wait can end while a restore still
/// puts back every other write to its pane. A sync let loose then would be undone, and the
/// reader's scroll would move one pane only.
#[gtktest::test]
fn a_scroll_still_takes_both_panes_when_the_hold_ends_before_a_restore() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("early", "split", 0);
    let preview_pane = o.st.split.preview_scroller().expect("a preview");
    wheel_to(&o.st, ScrollDriver::Preview, furthest(&preview_pane));
    let before = stand(&o.st);
    super::reload::apply_external_reload(&o.window, &document());
    until(
        Clock::Frame,
        "both panes back, the editor's restore on",
        || {
            same_place(stand(&o.st), before)
                && crate::preview::is_place_being_measured(&o.st.editor)
        },
    );

    super::reloadplace::end_hold_wait(&o.st);
    turn_wheel(&o.st, ScrollDriver::Preview, -40.0);
    settle_panes(&o.st);
    let now = stand(&o.st);
    assert!(
        now.0 < before.0 - 600.0 && now.1 < before.1 - 600.0,
        "from {before:?} to {now:?}"
    );
}

/// Less than one line of either pane.
fn same_place(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 16.0 && (a.1 - b.1).abs() < 16.0
}

/// Near the end the editor is at its furthest scroll while the preview still has some way
/// to go, so the panes are not at the same place. A reload placed the preview from the
/// editor's top line and moved it back by as much.
#[gtktest::test]
fn a_reload_keeps_each_split_pane_where_it_was_near_the_end() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("end", "split", 0);
    let preview_pane = o.st.split.preview_scroller().expect("a preview");
    for back_from_the_end in [0.0, 10.0] {
        wheel_to(&o.st, ScrollDriver::Preview, 0.0);
        wheel_to(
            &o.st,
            ScrollDriver::Preview,
            furthest(&preview_pane) - back_from_the_end,
        );
        let before = stand(&o.st);
        // Precondition: the editor's top line is not the preview's.
        let from_editor = {
            wheel_to(&o.st, ScrollDriver::Editor, before.0 - 1.0);
            stand(&o.st).1
        };
        assert!(
            before.1 - from_editor > 20.0,
            "precondition: the preview is ahead, at {} against {from_editor}",
            before.1
        );
        wheel_to(&o.st, ScrollDriver::Preview, before.1 - 1.0);
        wheel_to(&o.st, ScrollDriver::Preview, before.1);
        let before = stand(&o.st);

        reload(&o);
        assert!(
            same_place(before, stand(&o.st)),
            "{back_from_the_end} from the end, Reload: {before:?}, now {:?}",
            stand(&o.st)
        );
        super::reload::apply_external_reload(&o.window, &format!("{}A last line.\n", document()));
        settle_panes(&o.st);
        assert!(
            same_place(before, stand(&o.st)),
            "{back_from_the_end} from the end, a live reload: {before:?}, now {:?}",
            stand(&o.st)
        );
        super::reload::apply_external_reload(&o.window, &document());
        settle_panes(&o.st);
    }
}

/// The top line is rarely flush with the edge. A reload put it flush, so the text moved by
/// the part that had been hidden.
#[gtktest::test]
fn a_reload_keeps_the_part_of_the_editors_top_line_above_the_edge() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "split"] {
        let o = open(&format!("partway{mode}"), mode, 0);
        let pane = o.st.split.editor_scroller().vadjustment();
        wheel_to(&o.st, ScrollDriver::Editor, pane.value() + 9.0);
        let before = pane.value();
        assert!(
            super::scrollsync::editor_top(&o.st).into >= 5,
            "{mode}, precondition: parked part-way into a line, at {:?}",
            super::scrollsync::editor_top(&o.st)
        );
        reload(&o);
        assert!(
            (pane.value() - before).abs() < 2.0,
            "{mode}, Reload: from {before} to {}",
            pane.value()
        );
        let text = format!("{}A last line.\n", document());
        super::reload::apply_external_reload(&o.window, &text);
        settle_panes(&o.st);
        assert!(
            (pane.value() - before).abs() < 2.0,
            "{mode}, a live reload: from {before} to {}",
            pane.value()
        );
        o.window.close();
    }
}

/// A page not scrolled at all shows its top margin, which a refill leaves above the edge.
#[gtktest::test]
fn a_reload_at_the_top_of_a_split_keeps_the_pages_margin() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("top", "split", 0);
    wheel_to(&o.st, ScrollDriver::Preview, 200.0);
    wheel_to(&o.st, ScrollDriver::Preview, 0.0);
    assert_eq!(stand(&o.st), (0.0, 0.0), "precondition");
    reload(&o);
    assert_eq!(stand(&o.st), (0.0, 0.0), "after Reload");
}

/// Typing renders the preview again, and until that settles the preview is on its way back
/// to the editor's place. A reload arriving meanwhile must not take where it is for where
/// the reader had it.
#[gtktest::test]
fn a_reload_while_the_split_preview_follows_an_edit_keeps_the_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("typed", "split", 0);
    let before = stand(&o.st);
    let mut end = o.st.editor_buf.end_iter();
    o.st.editor_buf.insert(&mut end, "typed, never saved\n");
    super::scrollsync::rerender_split_preview_driven_by_editor(&o.window, &o.st.editor_text());
    super::reload::apply_external_reload(&o.window, &document());
    settle_panes(&o.st);
    assert!(
        same_place(before, stand(&o.st)),
        "{before:?}, now {:?}",
        stand(&o.st)
    );
}

/// A program that writes twice in a row: the second reload finds the panes still on their
/// way back, and must not take that for the reader's place.
#[gtktest::test]
fn a_second_reload_before_the_first_has_landed_keeps_the_split_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("twice", "split", 0);
    let preview_pane = o.st.split.preview_scroller().expect("a preview");
    wheel_to(&o.st, ScrollDriver::Preview, furthest(&preview_pane) - 40.0);
    let before = stand(&o.st);
    for n in 0..3 {
        let text = format!("{}Line {n}.\n", document());
        super::reload::apply_external_reload(&o.window, &text);
        assert!(o.st.scroll.held.get().is_some(), "{n}: still on its way");
    }
    settle_panes(&o.st);
    assert!(
        same_place(before, stand(&o.st)),
        "{before:?}, now {:?}",
        stand(&o.st)
    );
}

/// The hold the reload puts on the split's sync ends, by itself or at the reader's first
/// scroll, and then each pane brings the other along again.
#[gtktest::test]
fn the_split_follows_the_reader_again_after_a_reload() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("follow", "split", 0);
    let preview_pane = o.st.split.preview_scroller().expect("a preview");
    for at_once in [false, true] {
        for leads in [ScrollDriver::Preview, ScrollDriver::Editor] {
            wheel_to(&o.st, ScrollDriver::Preview, furthest(&preview_pane));
            let before = stand(&o.st);
            super::reload::apply_external_reload(&o.window, &document());
            if at_once {
                assert!(o.st.scroll.held.get().is_some(), "precondition: held");
            } else {
                until(Clock::Frame, "the panes to land", || {
                    o.st.scroll.held.get().is_none()
                });
            }
            // By notches: where the page stands during a reload is no place to jump from.
            turn_wheel(&o.st, leads, -40.0);
            settle_panes(&o.st);
            let now = stand(&o.st);
            assert!(o.st.scroll.held.get().is_none(), "the hold is over");
            assert!(
                now.0 < before.0 - 600.0 && now.1 < before.1 - 600.0,
                "at once {at_once}, {leads:?} led: from {before:?} to {now:?}"
            );
        }
    }
}

/// The line GTK draws at `view`'s top edge, and how far into it the view begins. Read from
/// the view, not the scroll position: the two differ while GTK is still measuring, and the
/// view is what the reader sees.
fn drawn_at_top(view: &gtk::TextView) -> (i32, i32) {
    let y = view.visible_rect().y();
    let (iter, line_y) = view.line_at_y(y);
    (iter.line(), y - line_y)
}

/// Every place the shown panes are drawn at while `act` runs and settles, other than the
/// one they were at before it.
fn drawn_astray(o: &Opened, mode: &'static str, act: impl FnOnce()) -> Vec<String> {
    let shown = move |st: &Rc<TabState>| {
        let editor = (mode == "split").then(|| drawn_at_top(st.editor.upcast_ref()));
        (drawn_at_top(preview(st).upcast_ref()), editor)
    };
    let before = shown(&o.st);
    assert!(before.0 .0 > 50, "precondition: well down the page");
    let painted = Rc::new(std::cell::RefCell::new(Vec::new()));
    let clock = o.window.frame_clock().expect("a realized window");
    // Connected after GTK's own handler, so it reads what that has just painted.
    let watch = clock.connect_paint(glib::clone!(
        #[strong]
        painted,
        #[strong(rename_to = st)]
        o.st,
        move |_| painted.borrow_mut().push(shown(&st))
    ));
    act();
    settle_panes(&o.st);
    clock.disconnect(watch);
    let painted = painted.borrow();
    assert!(!painted.is_empty(), "precondition: frames were painted");
    let astray = painted.iter().filter(|at| **at != before);
    astray.map(|at| format!("{before:?} -> {at:?}")).collect()
}

/// TDD 3.2f: a reload paints no frame anywhere but at the reader's place, in either pane.
#[gtktest::test]
fn no_frame_after_a_reload_is_painted_away_from_the_readers_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["preview", "split"] {
        let o = open(&format!("frames{mode}"), mode, 8);
        let old = preview(&o.st);
        let astray = drawn_astray(&o, mode, || {
            super::reload::apply_external_reload(&o.window, &format!("{}more\n", document()));
        });
        assert_eq!(
            old != preview(&o.st),
            mode == "preview",
            "precondition: only Preview replaces the page's widget"
        );
        assert!(astray.is_empty(), "{mode}: {astray:?}");
        o.window.close();
    }
}

/// TDD 13.7a: nor does a zoom or a theme change.
#[gtktest::test]
fn no_frame_after_a_zoom_or_a_theme_change_is_painted_away_from_the_readers_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["preview", "split"] {
        let o = open(&format!("zoomframes{mode}"), mode, 8);
        let astray = drawn_astray(&o, mode, || super::zoom::apply_zoom(&o.window, 1.5));
        assert!(astray.is_empty(), "{mode}, zoom: {astray:?}");
        let app = o.window.application().expect("an application");
        let astray = drawn_astray(&o, mode, || crate::app::re_render_all_windows(&app));
        assert!(astray.is_empty(), "{mode}, theme: {astray:?}");
        o.window.close();
    }
}

/// TDD 3.2f: a page that fits its pane is still shown whole after a live reload, whatever
/// heading the reader last went to in the outline. The place was written to the new page
/// before it had a height, which left it drawn from that heading, or its last line, down.
#[gtktest::test]
fn a_reload_shows_the_whole_of_a_page_that_fits() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("fits", "preview", 0);
    let short = "# Guide\n\nOne.\n\n## Middle\n\nTwo.\n\n## Last\n\nThree.\n";
    super::reload::apply_external_reload(&o.window, short);
    settle_panes(&o.st);
    super::panescroll::preview_to_heading(&o.st, 2);
    settle_panes(&o.st);
    let whole = drawn_at_top(preview(&o.st).upcast_ref());
    assert_eq!(whole.0, 0, "the page fits, so its first line shows");
    for n in 1..=3 {
        super::reload::apply_external_reload(&o.window, &format!("{short}\nMore {n}.\n"));
        settle_panes(&o.st);
        let now = drawn_at_top(preview(&o.st).upcast_ref());
        assert_eq!(now, whole, "reload {n}");
    }
}

/// A reader who scrolls before the first frame of a restore keeps their place: making GTK
/// measure the lines around the restored one scrolls to it as well.
#[gtktest::test]
fn a_scroll_before_a_restores_first_frame_is_not_undone() {
    use gtk::subclass::prelude::ObjectSubclassIsExt;
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("beforeframe", "preview", 0);
    let sw = o.st.split.preview_scroller().expect("a preview");
    let to = sw.vadjustment().value() + 5.0;
    let line = preview_top(&o.st);
    #[expect(
        clippy::disallowed_methods,
        reason = "drives the reading-position restore itself, which must not lead"
    )]
    crate::preview::restore_preview_scroll_to_line_fresh(
        &sw,
        crate::preview::lineanchor::LineAnchor::line_start(line),
    );
    preview(&o.st).imp().user_scrolling.set(true);
    crate::saferizer::scrollpos::jump(&sw.vadjustment(), to);
    settle_panes(&o.st);
    assert_eq!(sw.vadjustment().value(), to);
}

/// TDD 3.2d: in Preview a reload moves nothing on the page, live or asked for, however many
/// there are: with the top row partly out of view, inside a paragraph of many rows, at the
/// very top and at the end.
#[gtktest::test]
fn reloads_in_preview_leave_the_page_on_the_same_pixel() {
    let _teardown = crate::window::testkit::Teardown::new();
    let words = "Some words that wrap. ".repeat(30);
    let text = (1..=60).fold("# Guide\n\n".to_string(), |doc, n| {
        doc + &format!("## Section {n}\n\nNumber {n}. {words}\n\nShort.\n\n")
    });
    let o = open("pixel", "preview", 0);
    std::fs::write(&o.path, &text).expect("rewrite");
    reload(&o);
    let pane = || o.st.split.preview_scroller().expect("a preview");
    // The first wrapped paragraph after line 40, once GTK has measured it.
    let paragraph = || {
        let view = preview(&o.st);
        let buffer = view.buffer();
        (40..buffer.line_count())
            .filter_map(|n| buffer.iter_at_line(n))
            .map(|at| view.line_yrange(&at))
            .find(|(_, height)| *height > 50)
            .map(|(y, _)| f64::from(y))
    };
    until(Clock::Frame, "a wrapped paragraph", || {
        paragraph().is_some()
    });
    let paragraph = paragraph().expect("a wrapped paragraph");
    for (what, to) in [
        ("part-way into a row", paragraph + 7.0),
        ("deep in a paragraph", paragraph + 47.0),
        ("the end", f64::MAX),
        ("the top", 0.0),
    ] {
        {
            use gtk::subclass::prelude::*;
            preview(&o.st).imp().user_scrolling.set(true); // a scroll by the reader
        }
        wheel_to(&o.st, ScrollDriver::Preview, to.min(furthest(&pane())));
        settle_panes(&o.st);
        let before = pane().vadjustment().value();
        for n in 0..3 {
            let last = if n % 2 == 0 { "Changed.\n" } else { "" };
            super::reload::apply_external_reload(&o.window, &format!("{text}{last}"));
            settle_panes(&o.st);
            let now = pane().vadjustment().value();
            assert!(
                (now - before).abs() < 2.0,
                "{what}, live reload {n}: from {before} to {now}"
            );
            reload(&o);
            let now = pane().vadjustment().value();
            assert!(
                (now - before).abs() < 2.0,
                "{what}, Reload {n}: from {before} to {now}"
            );
        }
    }
}

/// TDD 3.2f on a document GTK takes many turns to measure: what is painted is the place all
/// the while, not another part of the page until the measuring ends. Read as each frame is
/// about to be painted.
#[gtktest::test]
fn a_live_reload_in_preview_paints_no_other_place_while_the_page_is_measured() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("painted", "preview", 0);
    let words = "Some words that wrap. ".repeat(100);
    let text = (1..=400).fold("# Guide\n\n".to_string(), |doc, n| {
        doc + &format!("## Section {n}\n\n{words}\n\n")
    });
    super::reload::apply_external_reload(&o.window, &text);
    settle_panes(&o.st);
    let measured = |st: &Rc<TabState>| {
        let done = Rc::new(std::cell::Cell::new(false));
        let when = done.clone();
        crate::farscroll::after_line_heights_validated(preview(st).upcast_ref(), move |_| {
            when.set(true);
        });
        done
    };
    let done = measured(&o.st);
    until(Clock::Frame, "the page to be measured", || done.get());
    {
        use gtk::subclass::prelude::*;
        preview(&o.st).imp().user_scrolling.set(true); // a scroll by the reader
    }
    let pane = o.st.split.preview_scroller().expect("a preview");
    wheel_to(&o.st, ScrollDriver::Preview, furthest(&pane) / 2.0);
    settle_panes(&o.st);
    let before = drawn_at_top(preview(&o.st).upcast_ref());
    assert!(before.0 > 400, "precondition: well down the page");

    // Each frame's place, and whether GTK was still measuring the page.
    let painted = Rc::new(std::cell::RefCell::new(Vec::new()));
    let clock = o.window.frame_clock().expect("a frame clock");
    // After GTK's own handler, so it reads what that has just painted.
    let watch = clock.connect_paint(glib::clone!(
        #[strong(rename_to = st)]
        o.st,
        #[strong]
        painted,
        move |_| {
            let page = preview(&st);
            let measuring = crate::preview::is_place_being_measured(&page);
            let at = drawn_at_top(page.upcast_ref());
            painted.borrow_mut().push((at, measuring));
        }
    ));
    super::reload::apply_external_reload(&o.window, &format!("{text}Changed.\n"));
    settle_panes(&o.st);
    clock.disconnect(watch);
    let painted = painted.borrow();
    assert!(
        painted.iter().any(|(_, measuring)| *measuring),
        "precondition: a frame was painted while the page was measured, of {painted:?}"
    );
    let astray: Vec<_> = painted.iter().filter(|(at, _)| *at != before).collect();
    assert!(
        astray.is_empty(),
        "the place is {before:?}, {} of {} frames elsewhere: {astray:?}",
        astray.len(),
        painted.len()
    );
}

/// Headings and short paragraphs that fill part of a pane, or many of them.
fn sections(count: usize) -> String {
    (1..=count).fold("# Guide\n\n".to_string(), |doc, n| {
        doc + &format!("## Section {n}\n\nOne paragraph of {n}.\n\n")
    })
}

/// The ways to jump near the end of the document, none of which can put its target at the
/// top of the page.
const JUMPS: [&str; 5] = [
    "outline",
    "link",
    "match",
    "Ctrl+End",
    "outline, then wheel",
];

fn jump_to_the_end(o: &Opened, how: &str, last: usize) {
    let view = preview(&o.st);
    match how {
        "link" => assert!(super::panescroll::preview_to_fragment(
            &o.st,
            &format!("section-{last}")
        )),
        "match" => super::panescroll::preview_to_offset(
            &o.st,
            &view,
            view.buffer().char_count() - 3, // in the last paragraph
        ),
        "Ctrl+End" => view.emit_move_cursor(gtk::MovementStep::BufferEnds, 1, false),
        _ => {
            super::panescroll::preview_to_heading(&o.st, last);
        }
    }
    settle_panes(&o.st);
    if how == "outline, then wheel" {
        view.note_hand_scroll(crate::preview::HandScroll::Wheel(None));
    }
    settle_panes(&o.st);
}

/// TDD 3.2h: a jump whose target could not reach the top of the page, because the page
/// fits its pane or ends below it: text appended by another program gives it room, and no
/// reload may take the page there.
#[gtktest::test]
fn reloads_after_a_jump_that_fell_short_leave_the_page_where_it_came_to_rest() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("jumped", "preview", 0);
    let value = || {
        let pane = o.st.split.preview_scroller().expect("a preview");
        pane.vadjustment().value()
    };
    let mut astray = Vec::new();
    for (page, count) in [("fits", 4), ("long", 40)] {
        for how in JUMPS {
            // A page of its own, not one still on an earlier jump's place.
            super::reload::apply_external_reload(&o.window, "# Guide\n");
            settle_panes(&o.st);
            let mut text = sections(count);
            super::reload::apply_external_reload(&o.window, &text);
            settle_panes(&o.st);
            jump_to_the_end(&o, how, count);
            let rest = value();
            assert_eq!(rest > 0.0, page == "long", "precondition: {page}, {how}");
            let mut moved = Vec::new();
            // Each gives the page some more of the room it lacked.
            for n in 1..=4 {
                text += &format!("Appended {n}.\n\n").repeat(4);
                super::reload::apply_external_reload(&o.window, &text);
                settle_panes(&o.st);
                moved.push((value() - rest) as i64);
            }
            let pane = o.st.split.preview_scroller().expect("a preview");
            assert!(furthest(&pane) > rest + 50.0, "precondition: room to move");
            if moved.iter().any(|by| by.abs() > 1) {
                astray.push(format!("{page}, {how}: {moved:?}"));
            }
        }
    }
    assert!(astray.is_empty(), "moved by\n{}", astray.join("\n"));
}

/// The other side of it: a reload while the jump is still on its way does not end it, on a
/// page GTK has measured or one it has only begun to.
#[gtktest::test]
fn a_reload_while_a_jump_is_on_its_way_still_reaches_its_target() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("jumping", "preview", 0);
    for (what, count, wait) in [
        ("at once", 60, 0),
        ("under way", 60, 60),
        ("on a page being measured", 4000, 0),
    ] {
        let text = sections(count);
        super::reload::apply_external_reload(&o.window, "# Guide\n");
        settle_panes(&o.st);
        super::reload::apply_external_reload(&o.window, &text);
        if count == 60 {
            settle_panes(&o.st);
        }
        let to = count / 2;
        super::panescroll::preview_to_heading(&o.st, to);
        if wait > 0 {
            drain_for(Clock::Frame, Duration::from_millis(wait));
        }
        super::reload::apply_external_reload(&o.window, &format!("{text}More.\n"));
        let line = preview(&o.st);
        let line = move || {
            let y = line.visible_rect().y();
            line.line_at_y(y).0
        };
        let title = || {
            let mut end = line();
            let start = end;
            if !end.ends_line() {
                end.forward_to_line_end();
            }
            preview(&o.st)
                .buffer()
                .slice(&start, &end, false)
                .to_string()
        };
        let want = format!("Section {to}");
        until(Clock::Frame, &format!("{what}: the jump to land"), || {
            title() == want
        });
        settle_panes(&o.st);
        assert_eq!(title(), want, "{what}: it stays there");
    }
}

/// Above the first line is the page's top margin, which that line put back by itself hides.
#[gtktest::test]
fn a_page_at_its_top_keeps_its_margin_through_every_new_layout() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (mode, other) in [("preview", "split"), ("split", "preview")] {
        for start in [0.0, 7.0] {
            let o = open(&format!("margin{mode}{start}"), mode, 0);
            wheel_to(&o.st, ScrollDriver::Preview, 200.0);
            wheel_to(&o.st, ScrollDriver::Preview, start);
            let app = o.window.application().expect("an application");
            let still_there = |after: &str| {
                settle_panes(&o.st);
                let now = stand(&o.st).1;
                assert!(
                    (now - start).abs() <= 1.0,
                    "{mode}, {start} px down: {now} px after {after}"
                );
            };
            still_there("the scroll");
            crate::app::re_render_all_windows(&app);
            still_there("a theme change");
            for _ in 0..3 {
                crate::app::re_render_all_windows(&app);
            }
            still_there("three theme changes in a row");
            super::zoom::apply_zoom(&o.window, 1.5);
            settle_panes(&o.st);
            super::zoom::apply_zoom(&o.window, 1.0);
            still_there("a zoom and back");
            let longer = format!("{}more\n", document());
            super::reload::apply_external_reload(&o.window, &longer);
            still_there("a reload");
            for to in [other, mode] {
                o.window.change_action_state("view-mode", &to.to_variant());
                still_there(to);
            }
            o.window.close();
        }
    }
}

#[gtktest::test]
fn the_preview_follows_the_editor_back_to_the_very_top() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("followtop", "split", 0);
    wheel_to(&o.st, ScrollDriver::Editor, 400.0);
    settle_panes(&o.st);
    assert!(stand(&o.st).1 > 100.0, "precondition: it follows");
    wheel_to(&o.st, ScrollDriver::Editor, 0.0);
    settle_panes(&o.st);
    assert_eq!(stand(&o.st), (0.0, 0.0));
}

/// Edit has no such margin to go by, and a zoom reaches a tab that is not on screen.
#[gtktest::test]
fn a_page_left_at_its_top_comes_back_at_its_top() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["preview", "split"] {
        let o = open(&format!("left{mode}"), mode, 0);
        wheel_to(&o.st, ScrollDriver::Preview, 200.0);
        wheel_to(&o.st, ScrollDriver::Preview, 0.0);
        for to in ["edit", mode] {
            o.window.change_action_state("view-mode", &to.to_variant());
            settle_panes(&o.st);
        }
        assert_eq!(stand(&o.st).1, 0.0, "{mode}: back from Edit");

        super::tabs::add_new_document_tab(&o.window);
        drain_for(Clock::Frame, Duration::from_millis(300));
        for zoom in [1.25, 1.5] {
            super::zoom::apply_zoom(&o.window, zoom);
        }
        drain_for(Clock::Frame, Duration::from_millis(300));
        o.st.chrome().tabs.focus_page(&o.st.content_box);
        until(Clock::Frame, "the tab to show", || {
            o.st.content_box.is_mapped()
        });
        settle_panes(&o.st);
        assert_eq!(stand(&o.st).1, 0.0, "{mode}: zoomed in the background");
        o.window.close();
    }
}

/// **File ▸ Reload of a file that has been deleted says so and keeps the tab (TDD 5.3)**,
/// with its text: only "Discard recovery" closes a tab whose file is gone (TDD 22.9).
///
/// Mutation: without the `IfGone::CloseTab` condition in `land_reload`, the tab closes and
/// the text goes with it.
#[gtktest::test]
fn reloading_a_deleted_file_keeps_the_tab_and_its_text() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (case, typed) in [("edited", Some("typed, not saved\n")), ("clean", None)] {
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("gone.md");
        std::fs::write(&path, "on disk\n").expect("a document");
        let app = crate::window::testkit::test_app_suffixed(&format!("reloadgone{case}"));
        let window = crate::window::new_window(&app, "IT", "on disk\n", Some(&path));
        let st = state(&window).expect("the window has a tab");
        if let Some(text) = typed {
            st.editor_buf.set_text(text);
        }
        let text = typed.unwrap_or("on disk\n");
        std::fs::remove_file(&path).expect("removed");
        let prompt = || {
            gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::MessageDialog>().ok())
                .find(|d| d.is_visible() && d.transient_for().as_ref() == Some(window.upcast_ref()))
        };

        // The File ▸ Reload command's own handler.
        super::reload::reload_command(&window);
        if typed.is_some() {
            prompt()
                .expect("Reload asks over unsaved changes")
                .response(gtk::ResponseType::Accept);
        }
        assert!(
            crate::docio::settle(|| { winstate::tab_by_id(st.id).is_none() || prompt().is_some() }),
            "{case}: the reload lands"
        );

        assert!(
            winstate::tab_by_id(st.id).is_some(),
            "{case}: the tab stays"
        );
        assert_eq!(st.editor_text(), text, "{case}: with its text");
        let error = prompt().expect("an error is shown");
        assert_eq!(
            error.text().as_deref(),
            Some("Could not reload the file"),
            "{case}"
        );
        error.response(gtk::ResponseType::Close);
    }
}

/// The change a tab is badged for is answered by the reload the reader asks for.
#[gtktest::test]
fn an_explicit_reload_clears_the_waiting_change_and_its_badge() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("badge", "edit", 8);
    let label = || {
        let tabs = o.st.chrome().tabs.clone();
        tabs.tab_label_text(&o.st.content_box).expect("a label")
    };
    o.st.pending_external.set(true);
    crate::window::tabs::badge_tab_label(&o.st);
    assert!(label().starts_with('⟳'), "precondition: {}", label());
    reload(&o);
    assert!(!o.st.pending_external.get(), "a change is still waiting");
    assert!(!label().contains('⟳'), "the tab still says {}", label());
    o.window.close();
}

/// On a screen of scale 2 a page can stand on a half point, and a reload puts it back
/// there. Test screens paint whole pixels, so the scale is stood in for.
#[gtktest::test]
fn a_reload_puts_a_page_back_on_its_half_point() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _scale = crate::saferizer::viewport::ScaleForTest::set(2.0);
    let o = open("halfpoint", "preview", 8);
    let value = || {
        let sw = o.st.split.preview_scroller().expect("a preview");
        sw.vadjustment().value()
    };
    let half = value().trunc() + 0.5;
    let sw = o.st.split.preview_scroller().expect("a preview");
    crate::saferizer::scrollpos::jump(&sw.vadjustment(), half);
    settle_panes(&o.st);
    assert_eq!(value(), half, "precondition: the page is on a half point");
    reload(&o);
    assert_eq!(value(), half);
    o.window.close();
}

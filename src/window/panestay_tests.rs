//! TDD 7.15 and 13.7: a new layout of the same text (a zoom, a theme change, another width)
//! leaves each pane of a split, and the editor alone, on the text it was showing.

use super::panestay::shown_places;
use super::testkit::settle_panes;
use super::*;
use crate::preview::lineanchor::LineAnchor;
use crate::testpump::{drain_for, until, until_for, Clock};
use std::time::Duration;

const WIDE: i32 = 1000;
const NARROW: i32 = 760;
const HEIGHT: i32 = 640;

/// Paragraphs of many rows, so that a width or a zoom gives every row other text, and short
/// ones between, so that the two panes are rarely the same height.
fn document(sections: usize) -> String {
    let sentence = "Some words that wrap at another place in a pane of another width. ";
    (1..=sections).fold("# Guide\n\n".to_string(), |doc, n| {
        doc + &format!(
            "## Section {n}\n\nParagraph {n}. {}\n\n- one of {n}\n- two of {n}\n\n",
            sentence.repeat(3 + (n * 7) % 11)
        )
    })
}

fn open(id: &str, mode: &str) -> (ApplicationWindow, Rc<TabState>) {
    open_with(id, mode, 30)
}

fn open_with(id: &str, mode: &str, sections: usize) -> (ApplicationWindow, Rc<TabState>) {
    let app = crate::window::testkit::test_app_suffixed(&format!("panestay{id}"));
    let window = crate::window::testkit::new_window_sized(
        &app,
        "IT-panestay",
        &document(sections),
        WIDE,
        HEIGHT,
    );
    window.present();
    until(Clock::Frame, "the window to map", || window.is_mapped());
    window.change_action_state("view-mode", &mode.to_variant());
    let st = state(&window).expect("a tab");
    // A place read, or scrolled to, before all the text has its height is another one after.
    settle_panes(&st);
    (window, st)
}

fn view(st: &TabState, pane: ScrollDriver) -> gtk::TextView {
    match pane {
        ScrollDriver::Editor => st.editor.clone().upcast(),
        ScrollDriver::Preview => st
            .split
            .preview_scroller()
            .and_then(|sw| sw.child())
            .and_downcast()
            .expect("a preview"),
    }
}

/// How far a pane can scroll.
fn furthest(st: &TabState, pane: ScrollDriver) -> f64 {
    let adj = view(st, pane).vadjustment().expect("a scroller");
    adj.upper() - adj.page_size()
}

/// Scroll one pane as the wheel does: the input marks it as the one that leads, then its
/// position changes.
fn wheel_to(st: &TabState, pane: ScrollDriver, value: f64) {
    let view = view(st, pane);
    let scroller = view.parent().expect("a scroller");
    // Both have a say in it, as the event passes through both.
    for widget in [view.upcast_ref::<gtk::Widget>(), &scroller] {
        for controller in widget.observe_controllers().into_iter().flatten() {
            if let Ok(scroll) = controller.downcast::<gtk::EventControllerScroll>() {
                scroll.emit_by_name::<bool>("scroll", &[&0.0f64, &1.0f64]);
            }
        }
    }
    crate::saferizer::scrollpos::jump(&view.vadjustment().expect("a scroller"), value);
    settle_panes(st);
}

/// The places a split can be in: with the preview at its end, which the editor cannot reach
/// the same text at; a little above it; and part-way down a paragraph under either lead.
fn split_places(st: &TabState) -> Vec<(&'static str, ScrollDriver, f64)> {
    let end = furthest(st, ScrollDriver::Preview);
    vec![
        ("the end", ScrollDriver::Preview, end),
        ("near the end", ScrollDriver::Preview, end - 60.0),
        ("the middle, preview", ScrollDriver::Preview, end * 0.45),
        (
            "the middle, editor",
            ScrollDriver::Editor,
            furthest(st, ScrollDriver::Editor) * 0.55,
        ),
    ]
}

/// What each shown pane has at its top.
fn tops(st: &TabState) -> Vec<(ScrollDriver, LineAnchor)> {
    let shown = shown_places(st);
    let editor = shown.editor.map(|at| (ScrollDriver::Editor, at));
    let preview = shown.preview.map(|at| (ScrollDriver::Preview, at));
    editor.into_iter().chain(preview).collect()
}

/// Each pane has the text of `before` in its top row; `or_end` also accepts a pane that
/// is scrolled as far as it goes and shows that text lower down.
///
/// Measured here, not asked of `is_on_top_row`: the app uses that to decide whether a pane
/// has to be moved, so one that said yes too easily would hide what it let through.
fn assert_shown(st: &TabState, before: &[(ScrollDriver, LineAnchor)], or_end: bool, what: &str) {
    for (pane, at) in before {
        let view = view(st, *pane);
        let value = view.vadjustment().expect("a scroller").value();
        let iter = at.iter_in(&view.buffer());
        let (row, edge) = (view.iter_location(&iter), view.visible_rect().y());
        // A row put flush with the edge stands up to a pixel off it, for a position is whole
        // pixels and a row need not be. A line put back by its start goes there with the
        // space above its first row, which is then what is at the edge.
        let top = if at.is_line_start() {
            view.line_yrange(&iter).0
        } else {
            row.y()
        };
        let on_top = top <= edge + 1 && row.y() + row.height() > edge;
        let at_end = furthest(st, *pane) - value < 1.0 && row.y() >= edge;
        assert!(
            on_top || (or_end && at_end),
            "{what}: the {pane:?} had {at:?} at the top, whose row is now from {} to {} px \
             below it",
            row.y() - edge,
            row.y() + row.height() - edge
        );
    }
}

fn resize(window: &ApplicationWindow, st: &TabState, width: i32) {
    let before = st.split.width();
    crate::window::testkit::resize_mapped_window(window, width, HEIGHT);
    until(Clock::Frame, "the panes to take the new width", || {
        st.split.width() != before
    });
    settle_panes(st);
}

/// Every place, `there` and `back` twice over: the text stays, and does not creep.
fn there_and_back(
    st: &TabState,
    places: Vec<(&'static str, ScrollDriver, f64)>,
    there: &dyn Fn(),
    back: &dyn Fn(),
) {
    for (name, pane, value) in places {
        wheel_to(st, pane, 0.0);
        wheel_to(st, pane, value);
        let before = tops(st);
        assert!(!before.is_empty(), "precondition: a pane is shown");
        for round in 1..=2 {
            there();
            assert_shown(st, &before, true, &format!("{name}, round {round}, there"));
            back();
            assert_shown(st, &before, false, &format!("{name}, round {round}, back"));
        }
    }
}

/// Placing the preview from the editor's top line after a zoom moved it back wherever the
/// editor was at another place.
#[gtktest::test]
fn a_zoom_keeps_each_split_pane_on_its_text() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("zoom", "split");
    let to = |zoom: f64| {
        super::zoom::apply_zoom(&window, zoom);
        settle_panes(&st);
    };
    there_and_back(&st, split_places(&st), &|| to(1.25), &|| to(1.0));
    // Smaller text makes the page shorter, so near the end the pane cannot show the place
    // at its top until the text is large again.
    there_and_back(&st, split_places(&st), &|| to(0.75), &|| to(1.0));
}

/// A burst: each step finds the panes still on their way back from the one before.
#[gtktest::test]
fn rapid_zooms_keep_each_split_pane_on_its_text() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("burst", "split");
    let through = |zooms: [f64; 3]| {
        for zoom in zooms {
            super::zoom::apply_zoom(&window, zoom);
            drain_for(Clock::Frame, Duration::from_millis(30));
        }
        settle_panes(&st);
    };
    there_and_back(
        &st,
        split_places(&st),
        &|| through([1.25, 1.5, 1.75]),
        &|| through([1.5, 1.25, 1.0]),
    );
}

/// The theme sweep renders the tab in front again in place, by another route than a zoom.
#[gtktest::test]
fn a_theme_change_keeps_each_split_pane_on_its_text() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("theme", "split");
    let app = window.application().expect("the window's application");
    let sweep = || {
        crate::app::re_render_all_windows(&app);
        settle_panes(&st);
    };
    there_and_back(&st, split_places(&st), &sweep, &sweep);
}

#[gtktest::test]
fn a_resize_keeps_each_split_pane_on_its_text() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("resize", "split");
    there_and_back(
        &st,
        split_places(&st),
        &|| resize(&window, &st, NARROW),
        &|| resize(&window, &st, WIDE),
    );
}

/// The editor on its own had nothing to put it back when its width changed.
#[gtktest::test]
fn a_resize_keeps_the_editor_on_its_text_in_edit() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("edit", "edit");
    let end = furthest(&st, ScrollDriver::Editor);
    there_and_back(
        &st,
        vec![
            ("the end", ScrollDriver::Editor, end),
            ("the middle", ScrollDriver::Editor, end * 0.45),
        ],
        &|| resize(&window, &st, NARROW),
        &|| resize(&window, &st, WIDE),
    );
}

/// A drag of the window's edge or of the divider: every step comes before the last has
/// settled.
#[gtktest::test]
fn a_divider_drag_keeps_each_split_pane_on_its_text() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (_window, st) = open("divider", "split");
    let drag = st
        .split
        .observe_controllers()
        .into_iter()
        .flatten()
        .find_map(|c| c.downcast::<gtk::GestureDrag>().ok())
        .expect("the divider's gesture");
    let drag_by = |by: f64| {
        let start = f64::from(st.split.editor_overlay().width()) + 2.0;
        drag.emit_by_name::<()>("drag-begin", &[&start, &200.0f64]);
        for step in 1..=8 {
            drag.emit_by_name::<()>("drag-update", &[&(by * f64::from(step) / 8.0), &0.0f64]);
            drain_for(Clock::Frame, Duration::from_millis(20));
        }
        drag.emit_by_name::<()>("drag-end", &[&by, &0.0f64]);
        settle_panes(&st);
    };
    there_and_back(&st, split_places(&st), &|| drag_by(-90.0), &|| {
        drag_by(90.0)
    });
}

#[gtktest::test]
fn the_sidebar_coming_and_going_keeps_each_split_pane_on_its_text() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("sidebar", "split");
    let toggle = || {
        let before = st.split.width();
        WidgetExt::activate_action(&window, "win.outline", None).expect("the action");
        until(Clock::Frame, "the panes to take the new width", || {
            st.split.width() != before
        });
        settle_panes(&st);
    };
    there_and_back(&st, split_places(&st), &toggle, &toggle);
}

/// The hold on the sync ends at the reader's own scroll or at a command that goes
/// somewhere, and the other pane follows as ever.
#[gtktest::test]
fn a_scroll_or_a_jump_straight_after_a_zoom_or_a_resize_is_not_undone() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("yield", "split");
    let mut width = WIDE;
    for by_jump in [false, true] {
        for by_zoom in [false, true] {
            super::zoom::apply_zoom(&window, 1.0);
            settle_panes(&st);
            wheel_to(&st, ScrollDriver::Preview, 0.0);
            let end = furthest(&st, ScrollDriver::Preview);
            wheel_to(&st, ScrollDriver::Preview, end);
            if by_zoom {
                super::zoom::apply_zoom(&window, 1.25);
            } else {
                width = if width == WIDE { NARROW } else { WIDE };
                crate::window::testkit::resize_mapped_window(&window, width, HEIGHT);
            }
            until(Clock::Frame, "the hold to begin", || {
                st.scroll.held.get().is_some()
            });
            if by_jump {
                super::panescroll::editor_to_line(&st, 0);
            } else {
                wheel_to(&st, ScrollDriver::Editor, 0.0);
            }
            settle_panes(&st);
            for shown in [ScrollDriver::Editor, ScrollDriver::Preview] {
                let value = view(&st, shown).vadjustment().expect("a scroller").value();
                assert!(
                    value < 40.0,
                    "jump {by_jump}, zoom {by_zoom}: the {shown:?} is at {value}, not the top"
                );
            }
        }
    }
}

/// While the edge is still being dragged, too: GTK is measuring a long document all through
/// it, and a pane put back only once that is done drifts until the drag ends.
#[gtktest::test]
fn the_panes_do_not_drift_while_the_window_is_dragged_narrower() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open_with("drift", "split", 300);
    let clock = window.frame_clock().expect("a mapped window's clock");
    wheel_to(
        &st,
        ScrollDriver::Preview,
        furthest(&st, ScrollDriver::Preview) * 0.6,
    );
    let before = tops(&st);
    for step in 1..=8 {
        let was = st.split.width();
        crate::window::testkit::resize_mapped_window(&window, WIDE - step * 30, HEIGHT);
        until(Clock::Frame, "the panes to take the new width", || {
            st.split.width() != was
        });
        let taken = clock.frame_counter();
        until(Clock::Frame, "the frame after it", || {
            window.queue_draw();
            clock.frame_counter() > taken
        });
        for (pane, at) in &before {
            let view = view(&st, *pane);
            let row = view.iter_location(&at.iter_in(&view.buffer()));
            let off = row.y() - view.visible_rect().y();
            // Two rows, for heights GTK corrects within the frame; without the put-back on
            // every frame the preview is off by more with each step, 900 px at the last.
            assert!(
                off.abs() <= 2 * row.height(),
                "step {step}: the {pane:?} is {off} px off its text"
            );
        }
    }
    settle_panes(&st);
}

/// A command that goes somewhere, and a new layout before it is there: the target counts,
/// not what the panes showed on the way.
#[gtktest::test]
fn a_new_layout_straight_after_a_jump_does_not_undo_it() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("jump", "split");
    let mut width = WIDE;
    for by_zoom in [false, true] {
        wheel_to(&st, ScrollDriver::Preview, 0.0);
        super::panescroll::preview_to_heading(&st, 15);
        if by_zoom {
            super::zoom::apply_zoom(&window, 1.25);
        } else {
            width = NARROW;
            crate::window::testkit::resize_mapped_window(&window, width, HEIGHT);
        }
        until(Clock::Frame, "the panes to take the new width", || {
            st.split.width() <= width
        });
        settle_panes(&st);
        for shown in [ScrollDriver::Editor, ScrollDriver::Preview] {
            let view = view(&st, shown);
            let mut at = crate::saferizer::viewport::ViewportTopIter::of(&view);
            let start = at;
            at.forward_to_line_end();
            let line = view.buffer().slice(&start, &at, false);
            assert!(
                line.contains("Section 15"),
                "zoom {by_zoom}: the {shown:?} has {line:?} at the top"
            );
        }
    }
}

/// Changing the window's height without its width wraps nothing, but it moves the pane at
/// its end, and the sync used to take the other one along.
#[gtktest::test]
fn a_taller_window_keeps_each_split_pane_on_its_text() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("taller", "split");
    let to = |height: i32| {
        let before = st.split.height();
        crate::window::testkit::resize_mapped_window(&window, WIDE, height);
        until(Clock::Frame, "the panes to take the new height", || {
            st.split.height() != before
        });
        settle_panes(&st);
    };
    there_and_back(&st, split_places(&st), &|| to(HEIGHT + 60), &|| to(HEIGHT));
}

/// The preview on its own: it wrote down where the reader was from scrolls GTK makes while
/// it lays the text out anew, so near the end it came back at the start of a paragraph, and
/// a taller window that ran out of document left it higher up when it was made shorter.
#[gtktest::test]
fn a_new_size_keeps_the_preview_on_its_own_on_its_text() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("alone", "preview");
    let end = furthest(&st, ScrollDriver::Preview);
    let places = || {
        vec![
            ("the end", ScrollDriver::Preview, end),
            ("near the end", ScrollDriver::Preview, end - 60.0),
            ("the middle", ScrollDriver::Preview, end * 0.45),
        ]
    };
    let to = |width: i32, height: i32| {
        let before = (st.split.width(), st.split.height());
        crate::window::testkit::resize_mapped_window(&window, width, height);
        until(Clock::Frame, "the pane to take the new size", || {
            (st.split.width(), st.split.height()) != before
        });
        // Waiting for the hidden editor to settle as well took ten seconds.
        until_for(
            Clock::Frame,
            Duration::from_secs(4),
            "the hold to end",
            || st.scroll.held.get().is_none(),
        );
        settle_panes(&st);
    };
    there_and_back(&st, places(), &|| to(NARROW, HEIGHT), &|| to(WIDE, HEIGHT));
    there_and_back(&st, places(), &|| to(WIDE, HEIGHT + 60), &|| {
        to(WIDE, HEIGHT)
    });
}

/// The same hold gives way to the reader when there is no other pane to follow them.
#[gtktest::test]
fn a_scroll_straight_after_a_resize_of_the_preview_on_its_own_is_not_undone() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open("aloneyield", "preview");
    let end = furthest(&st, ScrollDriver::Preview);
    wheel_to(&st, ScrollDriver::Preview, end);
    crate::window::testkit::resize_mapped_window(&window, NARROW, HEIGHT);
    until(Clock::Frame, "the hold to begin", || {
        st.scroll.held.get().is_some()
    });
    wheel_to(&st, ScrollDriver::Preview, 0.0);
    settle_panes(&st);
    let value = view(&st, ScrollDriver::Preview)
        .vadjustment()
        .expect("a scroller")
        .value();
    assert!(value < 40.0, "the preview is at {value}, not the top");
}

/// Whether the editor's caret is in view.
fn caret_in_view(st: &TabState) -> bool {
    let caret = st
        .editor
        .iter_location(&st.editor_buf.iter_at_mark(&st.editor_buf.get_insert()));
    let shown = st.editor.visible_rect();
    caret.y() >= shown.y() && caret.y() + caret.height() <= shown.y() + shown.height()
}

/// GTK's scroll to the caret ended where the measuring of the new layout cut it short, and
/// the typed text stayed out of view until the next key (TDD 7.15c).
#[gtktest::test]
fn typing_straight_after_a_new_layout_brings_the_caret_into_view() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open_with("typing", "split", 150);
    let line = st.editor_buf.line_count() / 2;
    let resized = |width: i32| {
        let before = st.split.width();
        crate::window::testkit::resize_mapped_window(&window, width, HEIGHT);
        until(Clock::Frame, "the panes to take the new width", || {
            st.split.width() != before
        });
    };
    let mode = |mode: &str| window.change_action_state("view-mode", &mode.to_variant());
    let changes: [(&str, &dyn Fn()); 4] = [
        ("narrower", &|| resized(NARROW)),
        ("wider", &|| resized(WIDE)),
        ("to Edit", &|| mode("edit")),
        ("to Side by Side", &|| mode("split")),
    ];
    for (what, change) in changes {
        let at = st.editor_buf.iter_at_line(line).expect("a line");
        st.editor_buf.place_cursor(&at);
        wheel_to(
            &st,
            ScrollDriver::Editor,
            furthest(&st, ScrollDriver::Editor),
        );
        assert!(
            !caret_in_view(&st),
            "precondition: the caret is out of view"
        );
        change();
        super::typingview::type_for_test(&st.editor);
        until(Clock::Frame, "the way to the caret to begin", || {
            st.scroll.navigating.get().is_some()
        });
        until(Clock::Frame, &format!("{what}: the caret to show"), || {
            st.scroll.navigating.get().is_none() && caret_in_view(&st)
        });
    }
}

/// A page key takes the page a page on, not only as far as shows the caret (TDD 7.15c).
#[gtktest::test]
fn a_page_key_in_a_layout_at_rest_goes_the_whole_page() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let _teardown = crate::window::testkit::Teardown::new();
    let (_window, st) = open_with("wholepage", "edit", 150);
    let adj = st.split.editor_scroller().vadjustment();
    let (middle, _) = st.editor.line_at_y(adj.page_size() as i32 / 2);
    st.editor_buf.place_cursor(&middle);
    settle_panes(&st);
    super::typingview::press_for_test(&st.editor, gdk::ffi::GDK_KEY_Page_Down);
    let (step, count) = (gtk::MovementStep::Pages, 1i32);
    st.editor
        .emit_by_name::<()>("move-cursor", &[&step, &count, &false]);
    until(Clock::Frame, "the way to the caret to begin", || {
        st.scroll.navigating.get().is_some()
    });
    until(Clock::Frame, "the way to the caret to end", || {
        st.scroll.navigating.get().is_none()
    });
    settle_panes(&st);
    let (now, due) = (adj.value(), adj.page_increment());
    assert!((now - due).abs() < 4.0, "due at {due}, now {now}");
}

/// The same with the key just ahead of the resize: the scroll it starts is under way when
/// the measuring begins.
#[gtktest::test]
fn typing_just_before_a_new_layout_brings_the_caret_into_view() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open_with("typingbefore", "split", 150);
    let line = st.editor_buf.line_count() / 2;
    st.editor_buf
        .place_cursor(&st.editor_buf.iter_at_line(line).expect("a line"));
    wheel_to(
        &st,
        ScrollDriver::Editor,
        furthest(&st, ScrollDriver::Editor),
    );
    let start = st.split.editor_scroller().vadjustment().value();
    super::typingview::type_for_test(&st.editor);
    until(Clock::Frame, "the scroll to the caret to begin", || {
        st.split.editor_scroller().vadjustment().value() != start
    });
    assert!(!caret_in_view(&st), "precondition: it is still on its way");
    resize(&window, &st, NARROW);
    until(Clock::Frame, "the caret to show", || {
        st.scroll.navigating.get().is_none() && caret_in_view(&st)
    });
}

/// The scroll to the caret waits for the measuring, and the reader may scroll meanwhile.
#[gtktest::test]
fn a_scroll_after_typing_into_a_new_layout_is_not_undone() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open_with("typingscroll", "edit", 150);
    let line = st.editor_buf.line_count() / 2;
    st.editor_buf
        .place_cursor(&st.editor_buf.iter_at_line(line).expect("a line"));
    wheel_to(
        &st,
        ScrollDriver::Editor,
        furthest(&st, ScrollDriver::Editor),
    );
    let before = st.split.width();
    crate::window::testkit::resize_mapped_window(&window, NARROW, HEIGHT);
    until(Clock::Frame, "the pane to take the new width", || {
        st.split.width() != before
    });
    super::typingview::type_for_test(&st.editor);
    until(Clock::Frame, "the way to the caret to begin", || {
        st.scroll.navigating.get().is_some()
    });
    wheel_to(&st, ScrollDriver::Editor, 0.0);
    settle_panes(&st);
    let value = st.split.editor_scroller().vadjustment().value();
    assert!(value < 1.0, "the editor went from the top to {value}");
}

/// A click in a pane, or a letter typed into it, where the app listens for them.
fn click_or_letter(st: &TabState, pane: ScrollDriver, click: bool) {
    use glib::translate::IntoGlib;
    let scroller = view(st, pane).parent().expect("a scroller");
    let mut taken = false;
    for controller in scroller.observe_controllers().into_iter().flatten() {
        if let (true, Some(press)) = (click, controller.downcast_ref::<gtk::GestureClick>()) {
            press.emit_by_name::<()>("pressed", &[&1i32, &50.0f64, &50.0f64]);
            taken = true;
        } else if let (false, Some(keys)) =
            (click, controller.downcast_ref::<gtk::EventControllerKey>())
        {
            let (key, none) = (gdk::Key::a.into_glib(), gdk::ModifierType::empty());
            keys.emit_by_name::<bool>("key-pressed", &[&key, &0u32, &none]);
            taken = true;
        }
    }
    assert!(
        taken && st.scroll.driver.get() == pane,
        "the input is heard"
    );
}

/// GTK goes on moving the panes for as long as it measures a new layout, and after a click or
/// a letter those moves were taken for the reader's: the page went up to 68 lines away, and
/// took the other pane along.
#[gtktest::test]
fn a_click_or_a_letter_while_a_new_layout_is_measured_moves_neither_pane() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open_with("click", "split", 400);
    let mut width = WIDE;
    for by_zoom in [true, false] {
        for pane in [ScrollDriver::Preview, ScrollDriver::Editor] {
            for click in [true, false] {
                super::zoom::apply_zoom(&window, 1.0);
                settle_panes(&st);
                wheel_to(&st, pane, 0.0);
                wheel_to(&st, pane, furthest(&st, pane) * 0.5);
                let before = tops(&st);
                if by_zoom {
                    super::zoom::apply_zoom(&window, 1.25);
                } else {
                    let was = st.split.width();
                    width = if width == WIDE { NARROW } else { WIDE };
                    crate::window::testkit::resize_mapped_window(&window, width, HEIGHT);
                    until(Clock::Frame, "the panes to take the new width", || {
                        st.split.width() != was
                    });
                }
                let preview = view(&st, ScrollDriver::Preview);
                until(Clock::Frame, "the place to be on screen", || {
                    crate::preview::place_still_to_come(&preview).is_none()
                });
                let what = format!("zoom {by_zoom}, {pane:?}, click {click}");
                assert!(
                    st.scroll.held.get().is_some(),
                    "precondition, {what}: still being measured"
                );
                click_or_letter(&st, pane, click);
                settle_panes(&st);
                assert_shown(&st, &before, false, &what);
            }
        }
    }
}

/// A click or a letter can also come before the new page has been laid out with the place on
/// it, and the end of the hold then lined the other pane up with that one.
#[gtktest::test]
fn a_click_or_a_letter_before_the_new_layout_is_on_screen_scrolls_nothing() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open_with("early", "split", 400);
    let pane = ScrollDriver::Preview;
    for click in [true, false] {
        super::zoom::apply_zoom(&window, 1.0);
        settle_panes(&st);
        wheel_to(&st, pane, 0.0);
        wheel_to(&st, pane, furthest(&st, pane) * 0.5);
        // The panes at different places, so that lining one up with the other would show.
        let other = furthest(&st, ScrollDriver::Editor) * 0.2;
        st.scroll.guard.set(true);
        crate::saferizer::scrollpos::jump(&st.split.editor_scroller().vadjustment(), other);
        st.scroll.guard.set(false);
        settle_panes(&st);
        let before = tops(&st);
        super::zoom::apply_zoom(&window, 1.25);
        assert!(
            crate::preview::place_still_to_come(&view(&st, pane)).is_some(),
            "precondition, click {click}: the place is not on screen yet"
        );
        click_or_letter(&st, pane, click);
        assert!(
            !st.scroll.scrolled_early.get(),
            "click {click}: taken for a scroll"
        );
        settle_panes(&st);
        assert_shown(&st, &before, false, &format!("early, click {click}"));
    }
}

/// A page key pressed that early is held back until the place is on screen, and still
/// brings the other pane along.
#[gtktest::test]
fn a_page_key_before_the_new_layout_is_on_screen_brings_the_other_pane_along() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open_with("earlykey", "split", 400);
    let pane = ScrollDriver::Preview;
    wheel_to(&st, pane, furthest(&st, pane) * 0.5);
    super::zoom::apply_zoom(&window, 1.25);
    let preview = view(&st, pane);
    assert!(
        crate::preview::place_still_to_come(&preview).is_some(),
        "precondition: the place is not on screen yet"
    );
    let place = |pane| {
        let shown = tops(&st).into_iter().find(|(of, _)| *of == pane);
        shown.expect("a pane").1.line()
    };
    let (step, count) = (gtk::MovementStep::Pages, 1i32);
    preview.emit_by_name::<()>("move-cursor", &[&step, &count, &false]);
    // A hold that only the reader can end, so that the key has to be heard when it is
    // pressed again.
    let held = super::panestay::capture(&st).expect("two panes");
    super::reloadplace::hold(&st, held);
    until(Clock::Frame, "the held key to take the pane", || {
        st.scroll.held.get().is_none()
    });
    settle_panes(&st);
    let (led, followed) = (place(pane), place(ScrollDriver::Editor));
    // Where the editor goes when the wheel is turned to the same place.
    wheel_to(
        &st,
        pane,
        preview.vadjustment().expect("a scroller").value(),
    );
    let lined_up = place(ScrollDriver::Editor);
    assert!(
        (followed - lined_up).abs() <= 1,
        "the preview went to line {led}, the editor to {followed} and not {lined_up}"
    );
}

/// The other side of it: the scrollbar and the page keys scroll a pane as the wheel does.
///
/// The hold under test is one that does not end with the measuring, so that only the reader
/// can end it, however fast or slow the machine is.
#[gtktest::test]
fn the_scrollbar_or_a_page_key_ends_the_hold_on_a_new_layout() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st) = open_with("bar", "split", 400);
    for pane in [ScrollDriver::Preview, ScrollDriver::Editor] {
        for by_bar in [true, false] {
            super::zoom::apply_zoom(&window, 1.0);
            settle_panes(&st);
            wheel_to(&st, pane, 0.0);
            wheel_to(&st, pane, furthest(&st, pane) * 0.5);
            let view = view(&st, pane);
            super::zoom::apply_zoom(&window, 1.25);
            until(Clock::Frame, "the place to be on screen", || {
                crate::preview::place_still_to_come(&view).is_none()
            });
            // On screen, for a page key counts from the caret: one above the page, as the
            // start of its paragraph can be, leaves the key only the way to the caret.
            let shown = view.visible_rect();
            let third = shown.y() + shown.height() / 3;
            let (mut row, _) = view.line_at_y(third);
            while view.iter_location(&row).y() < third && view.forward_display_line(&mut row) {}
            view.buffer().place_cursor(&row);
            let place = super::panestay::capture(&st).expect("two panes");
            super::reloadplace::hold(&st, place);
            // The text at the top, for the position in pixels also moves as the lines above
            // are measured.
            let top = crate::saferizer::viewport::ViewportTopIter::of(&view).offset();
            let what = format!("{pane:?}, by the bar {by_bar}");
            if by_bar {
                let scroller: gtk::ScrolledWindow =
                    view.parent().and_downcast().expect("a scroller");
                let range = scroller.vscrollbar().first_child();
                let range: gtk::Range = range.and_downcast().expect("a range");
                range.emit_by_name::<bool>("change-value", &[&gtk::ScrollType::Jump, &0.0f64]);
            } else {
                let (step, count) = (gtk::MovementStep::Pages, 1i32);
                view.emit_by_name::<()>("move-cursor", &[&step, &count, &false]);
            }
            // Not always at once: a page key waits for the lines around it to be measured
            // (`readerinput`).
            until(
                Clock::Frame,
                &format!("{what}: the reader to have the pane"),
                || st.scroll.held.get().is_none(),
            );
            settle_panes(&st);
            let now = view.vadjustment().expect("a scroller").value();
            if by_bar {
                assert!(
                    now < 1.0,
                    "{what}: the pane was taken from the top to {now}"
                );
            } else {
                // A page less what GTK keeps of the last one in view, and no more.
                let top = view.buffer().iter_at_offset(top);
                let gone = f64::from(view.visible_rect().y() - view.iter_location(&top).y());
                let page = view.vadjustment().expect("a scroller").page_size();
                assert!(
                    gone > page / 2.0 && gone < page * 1.5,
                    "{what}: the text that was at the top is {gone} px above it, a page being \
                     {page}"
                );
            }
        }
    }
}

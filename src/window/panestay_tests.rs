//! TDD 7.15 and 13.7: a new layout of the same text (a zoom, a theme change, another width)
//! leaves each pane of a split, and the editor alone, on the text it was showing.

use super::panestay::shown_places;
use super::*;
use crate::preview::lineanchor::{is_on_top_row, LineAnchor};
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
    settle();
    let st = state(&window).expect("a tab");
    // A place read, or scrolled to, before all the text has its height is another one after.
    let shown = shown_places(&st);
    let panes = [
        shown.editor.map(|_| ScrollDriver::Editor),
        shown.preview.map(|_| ScrollDriver::Preview),
    ];
    for pane in panes.into_iter().flatten() {
        let measured = Rc::new(Cell::new(false));
        let done = Rc::clone(&measured);
        crate::farscroll::after_scroll_settles(&view(&st, pane), move |_| done.set(true));
        until(Clock::Frame, "the pane to be measured", || measured.get());
    }
    (window, st)
}

fn settle() {
    drain_for(Clock::Frame, Duration::from_millis(400));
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
    settle();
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
fn assert_shown(st: &TabState, before: &[(ScrollDriver, LineAnchor)], or_end: bool, what: &str) {
    for (pane, at) in before {
        let view = view(st, *pane);
        let value = view.vadjustment().expect("a scroller").value();
        let row = view.iter_location(&at.iter_in(&view.buffer()));
        let at_end = furthest(st, *pane) - value < 1.0 && row.y() >= view.visible_rect().y();
        assert!(
            is_on_top_row(&view, *at) || (or_end && at_end),
            "{what}: the {pane:?} had {at:?} at the top, which is now {} px below it",
            row.y() - view.visible_rect().y()
        );
    }
}

/// Wait until a change that lays the panes out anew has put them back. The hold on the
/// sync, which is over then, began with the change; the pause is for a build without one,
/// whose panes move on the next frames. A command on its way goes on once the hold is over.
fn landed(st: &TabState) {
    drain_for(Clock::Frame, Duration::from_millis(150));
    until(Clock::Frame, "the panes to land", || {
        st.scroll.held.get().is_none() && st.scroll.navigating.get().is_none()
    });
}

fn resize(window: &ApplicationWindow, st: &TabState, width: i32) {
    let before = st.split.width();
    crate::window::testkit::resize_mapped_window(window, width, HEIGHT);
    until(Clock::Frame, "the panes to take the new width", || {
        st.split.width() != before
    });
    landed(st);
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
        landed(&st);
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
        landed(&st);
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
        landed(&st);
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
        landed(&st);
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
        landed(&st);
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
            landed(&st);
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
            settle();
            landed(&st);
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
    landed(&st);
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
        settle();
        landed(&st);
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
        landed(&st);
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
        landed(&st);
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
    landed(&st);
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
    settle();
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
    settle();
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
    landed(&st);
    settle();
    let value = st.split.editor_scroller().vadjustment().value();
    assert!(value < 1.0, "the editor went from the top to {value}");
}

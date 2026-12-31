//! TDD 7.5i — Side by Side goes THROUGH a picture: one short line of the editor stands for
//! its whole height, and the preview is seen to pass it.

use super::*;
use crate::preview::lineanchor::{put_on_top_row, LineAnchor};
use crate::testpump::{drain_for, until_for, Clock};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

const PICTURE: i32 = 1400;

/// A step no one frame of a glide takes, far under the picture's height.
const GLIDE_STEP: f64 = PICTURE as f64 / 5.0;

const SETTLE: Duration = Duration::from_millis(600);

struct Rig {
    window: ApplicationWindow,
    st: Rc<crate::winstate::TabState>,
    _teardown: crate::window::testkit::Teardown,
    _theme: crate::window::testkit::ThemeSheet,
    _dir: tempfile::TempDir,
}

fn open(app_id: &str) -> Rig {
    let teardown = crate::window::testkit::Teardown::new();
    let theme = crate::window::testkit::ThemeSheet::of_the_app();
    let dir = tempfile::tempdir().expect("a directory");
    let picture =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 200, PICTURE)
            .expect("allocate pixbuf");
    picture.fill(0x80_80_80_ff);
    picture
        .savev(dir.path().join("tall.png"), "png", &[])
        .expect("save png");
    let filler = |tag: &str| -> String {
        (0..40)
            .map(|i| format!("Filler {tag} paragraph {i}.\n\n"))
            .collect()
    };
    let md = format!(
        "{}![tall](tall.png)\n\n{}",
        filler("before"),
        filler("after")
    );
    let doc = dir.path().join("doc.md");
    std::fs::write(&doc, &md).expect("write the document");
    let app = crate::window::testkit::test_app_suffixed(app_id);
    let window = crate::window::new_window(&app, "IT", &md, Some(&doc));
    window.set_default_size(900, 600);
    window.present();
    crate::window::change_action_state(&window, "view-mode", &"split".to_variant());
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

fn editor(rig: &Rig) -> gtk::TextView {
    rig.st.editor.clone().upcast()
}

fn preview(rig: &Rig) -> gtk::TextView {
    rig.st
        .split
        .preview_scroller()
        .and_then(|sw| sw.child())
        .and_downcast()
        .expect("the preview's view")
}

/// The editor line the picture is written on.
const PICTURE_LINE: i32 = 80;

/// One wheel notch down (or up) over `view`, as GTK delivers it.
fn notch(view: &gtk::TextView, by: f64) {
    let scroller = view.parent().expect("a scroller");
    for widget in [view.upcast_ref::<gtk::Widget>(), &scroller] {
        for controller in widget.observe_controllers().into_iter().flatten() {
            if let Ok(wheel) = controller.downcast::<gtk::EventControllerScroll>() {
                wheel.emit_by_name::<bool>("scroll", &[&0.0f64, &by]);
            }
        }
    }
}

/// The preview's position at each frame of the next `span`, after `act`.
fn frames_of(rig: &Rig, span: Duration, act: impl FnOnce()) -> Vec<f64> {
    let adj = preview(rig).vadjustment().expect("the preview scrolls");
    let seen = Rc::new(RefCell::new(vec![adj.value()]));
    let into = Rc::clone(&seen);
    let id = rig.window.add_tick_callback(move |_, _| {
        into.borrow_mut().push(adj.value());
        gtk::glib::ControlFlow::Continue
    });
    act();
    drain_for(Clock::Frame, span);
    id.remove();
    let out = seen.borrow().clone();
    out
}

fn largest_step(frames: &[f64]) -> f64 {
    frames
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f64::max)
}

/// The editor leads from two lines above the picture.
fn park_above_the_picture(rig: &Rig) {
    rig.st.scroll.driver.set(ScrollDriver::Editor);
    put_on_top_row(&editor(rig), LineAnchor::line_start(PICTURE_LINE - 2));
    crate::window::testkit::settle_panes(&rig.st);
}

fn adj(view: &gtk::TextView) -> gtk::Adjustment {
    view.vadjustment().expect("a text view scrolls")
}

/// The adjustment value that puts the picture's top edge at the preview's, and its height.
fn picture(rig: &Rig) -> (f64, f64) {
    let preview = preview(rig);
    let rd = crate::preview::scrib_render_data(
        preview
            .downcast_ref::<crate::codeview::CodePreviewView>()
            .expect("the preview"),
    )
    .expect("render data");
    let anchor = rd.borrow().image_tints[0].0.clone();
    let iter = preview.buffer().iter_at_child_anchor(&anchor);
    let (y, height) = preview.line_yrange(&iter);
    let top = crate::saferizer::viewport::ViewportTopIter::value_for_top_y(&preview, y);
    (top, f64::from(height))
}

/// The adjustment value that puts the picture's source line at the editor's top edge, and
/// that line's height.
fn source_line(rig: &Rig) -> (f64, i32) {
    let editor = editor(rig);
    let iter = editor
        .buffer()
        .iter_at_line(PICTURE_LINE)
        .expect("the picture's line");
    let (y, height) = editor.line_yrange(&iter);
    let top = crate::saferizer::viewport::ViewportTopIter::value_for_top_y(&editor, y);
    (top, height)
}

/// Scroll `pane`, which leads, to `value` as a program does, and let the other follow.
fn lead_to(rig: &Rig, pane: ScrollDriver, value: f64) {
    let view = match pane {
        ScrollDriver::Editor => editor(rig),
        ScrollDriver::Preview => preview(rig),
    };
    rig.st.scroll.driver.set(pane);
    super::glide::stop(&rig.st);
    crate::saferizer::scrollpos::jump(&adj(&view), value);
    drain_for(Clock::Frame, Duration::from_millis(100));
}

/// The reader takes `pane` without scrolling it, and the sync runs from there.
fn take_the_lead(rig: &Rig, pane: ScrollDriver) {
    rig.st.scroll.driver.set(pane);
    rig.st.scroll.ed_last.set((-1.0, -1.0));
    rig.st.scroll.pv_last.set((-1.0, -1.0));
    scrollsync::queue_scroll_sync(&rig.window);
    drain_for(Clock::Frame, Duration::from_millis(100));
}

/// Scroll the editor by hand until `value`: the wheel's signal, then the movement it makes.
fn hand_scroll_editor(rig: &Rig, value: f64) {
    let editor = editor(rig);
    let by = value - adj(&editor).value();
    notch(&editor, by.signum());
    crate::saferizer::scrollpos::jump(&adj(&editor), value);
}

fn mid_glide(rig: &Rig) {
    let from = adj(&preview(rig)).value();
    until_for(
        Clock::Frame,
        Duration::from_secs(5),
        "the preview to be part way",
        || adj(&preview(rig)).value() > from + 100.0,
    );
    assert!(
        rig.st.scroll.glide.get().is_some(),
        "precondition: the glide is under way"
    );
}

#[gtktest::test]
fn the_preview_goes_as_far_through_the_picture_as_the_editor_through_its_line() {
    let rig = open("tallsync.editorleads");
    park_above_the_picture(&rig);
    let (line, height) = source_line(&rig);
    let (top, tall) = picture(&rig);
    let mut last = 0.0;
    for k in 0..height {
        lead_to(&rig, ScrollDriver::Editor, line + f64::from(k));
        let at = adj(&preview(&rig)).value();
        let expected = top + tall * f64::from(k) / f64::from(height);
        assert!(
            (at - expected).abs() <= 1.0,
            "pixel {k}: {at}, not {expected}"
        );
        assert!(at >= last, "pixel {k} went back from {last} to {at}");
        assert_eq!(
            adj(&editor(&rig)).value(),
            line + f64::from(k),
            "the leader moved"
        );
        last = at;
    }
    // On past the line the preview does not go back.
    lead_to(&rig, ScrollDriver::Editor, line + f64::from(height));
    let past = adj(&preview(&rig)).value();
    assert!(past >= last, "{past} after {last}");
}

#[gtktest::test]
fn a_change_of_leader_inside_the_picture_moves_neither_pane() {
    let rig = open("tallsync.previewleads");
    park_above_the_picture(&rig);
    let (line, height) = source_line(&rig);
    let (top, tall) = picture(&rig);
    for into in [0.0, 17.0, 333.0, 700.0, 1111.0, tall - 30.0, tall - 1.0] {
        lead_to(&rig, ScrollDriver::Preview, top + into);
        let editor_at = adj(&editor(&rig)).value();
        let expected = line + (f64::from(height) * into / tall).min(f64::from(height - 1));
        assert!(
            (editor_at - expected).abs() <= 1.0,
            "{into} into the picture: the editor is at {editor_at}, not {expected}"
        );
        assert_eq!(adj(&preview(&rig)).value(), top + into, "the leader moved");
        for pane in [ScrollDriver::Editor, ScrollDriver::Preview] {
            take_the_lead(&rig, pane);
            assert_eq!(
                (adj(&editor(&rig)).value(), adj(&preview(&rig)).value()),
                (editor_at, top + into),
                "{into} into the picture, {pane:?} took the lead"
            );
        }
    }
}

#[gtktest::test]
fn a_wheel_notch_across_the_picture_is_seen_to_pass_it() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let rig = open("tallsync.glides");
    park_above_the_picture(&rig);
    let (line, _) = source_line(&rig);
    let from = adj(&preview(&rig)).value();
    let frames = frames_of(&rig, SETTLE, || hand_scroll_editor(&rig, line + 24.0));
    let at = adj(&preview(&rig)).value();
    assert!(
        at - from > f64::from(PICTURE),
        "precondition: {from} -> {at}"
    );
    assert!(
        largest_step(&frames) < GLIDE_STEP,
        "a step of {} in {frames:?}",
        largest_step(&frames)
    );
    assert!(frames.windows(2).all(|w| w[1] >= w[0]), "{frames:?}");
    assert_eq!(adj(&editor(&rig)).value(), line + 24.0, "the leader moved");
    // It ends where the sync alone would have put it.
    lead_to(&rig, ScrollDriver::Editor, line - 40.0);
    lead_to(&rig, ScrollDriver::Editor, line + 24.0);
    assert_eq!(adj(&preview(&rig)).value(), at);
    // And back up the same way.
    let frames = frames_of(&rig, SETTLE, || hand_scroll_editor(&rig, line - 40.0));
    assert!(largest_step(&frames) < GLIDE_STEP, "{frames:?}");
    assert!(frames.windows(2).all(|w| w[1] <= w[0]), "{frames:?}");
}

/// A flick coasts on with no more input, and a slow scroll of a trackpad takes seconds.
/// Mutation: only the time since the last input counted.
#[gtktest::test]
fn a_picture_met_late_in_a_scroll_is_seen_to_pass() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let rig = open("tallsync.coasts");
    park_above_the_picture(&rig);
    let (line, _) = source_line(&rig);
    let pane = adj(&editor(&rig));
    let started = std::time::Instant::now();
    hand_scroll_editor(&rig, pane.value() + 1.0);
    while started.elapsed() < Duration::from_millis(600) {
        drain_for(Clock::Frame, Duration::from_millis(30));
        crate::saferizer::scrollpos::jump(&pane, pane.value() + 1.0);
    }
    assert!(pane.value() < line, "precondition: still above the picture");
    let frames = frames_of(&rig, SETTLE, || {
        crate::saferizer::scrollpos::jump(&pane, line + 24.0)
    });
    assert!(largest_step(&frames) < GLIDE_STEP, "{frames:?}");
    // Once it has come to rest, a move is not that scroll any more.
    lead_to(&rig, ScrollDriver::Editor, line - 40.0);
    hand_scroll_editor(&rig, line - 39.0);
    drain_for(Clock::Frame, SETTLE);
    let frames = frames_of(&rig, SETTLE, || {
        crate::saferizer::scrollpos::jump(&pane, line + 24.0)
    });
    assert!(largest_step(&frames) > f64::from(PICTURE), "{frames:?}");
}

/// The scroller keeps most of a trackpad's scroll to itself on macOS. Mutation: the
/// editor's controller left in the phase after it.
#[gtktest::test]
fn a_scroll_the_editors_scroller_keeps_to_itself_is_heard() {
    let rig = open("tallsync.capture");
    park_above_the_picture(&rig);
    rig.st.scroll.hand_scrolled.set(None);
    let scroller = editor(&rig).parent().expect("a scroller");
    for controller in scroller.observe_controllers().into_iter().flatten() {
        if let Ok(wheel) = controller.downcast::<gtk::EventControllerScroll>() {
            if wheel.propagation_phase() == gtk::PropagationPhase::Capture {
                wheel.emit_by_name::<bool>("scroll", &[&0.0f64, &1.0f64]);
            }
        }
    }
    assert!(rig.st.scroll.hand_scrolled.get().is_some());
}

#[gtktest::test]
fn with_animations_off_the_preview_is_there_at_once() {
    let rig = open("tallsync.still");
    park_above_the_picture(&rig);
    let (line, _) = source_line(&rig);
    let frames = frames_of(&rig, SETTLE, || hand_scroll_editor(&rig, line + 24.0));
    let steps = frames.windows(2).filter(|w| w[0] != w[1]).count();
    assert_eq!(steps, 1, "{frames:?}");
    assert!(largest_step(&frames) > f64::from(PICTURE), "{frames:?}");
}

#[gtktest::test]
fn a_move_the_reader_did_not_scroll_is_made_at_once() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let rig = open("tallsync.command");
    park_above_the_picture(&rig);
    let (line, _) = source_line(&rig);
    let frames = frames_of(&rig, SETTLE, || {
        crate::saferizer::scrollpos::jump(&adj(&editor(&rig)), line + 24.0)
    });
    assert!(largest_step(&frames) > f64::from(PICTURE), "{frames:?}");
}

#[gtktest::test]
fn scrolling_on_retargets_the_glide() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let rig = open("tallsync.retarget");
    park_above_the_picture(&rig);
    let (line, _) = source_line(&rig);
    let frames = frames_of(&rig, SETTLE, || {
        hand_scroll_editor(&rig, line + 24.0);
        mid_glide(&rig);
        hand_scroll_editor(&rig, line + 80.0);
    });
    assert!(largest_step(&frames) < GLIDE_STEP * 1.5, "{frames:?}");
    assert!(rig.st.scroll.glide.get().is_none(), "it has arrived");
    let at = adj(&preview(&rig)).value();
    lead_to(&rig, ScrollDriver::Editor, line - 40.0);
    lead_to(&rig, ScrollDriver::Editor, line + 80.0);
    assert_eq!(adj(&preview(&rig)).value(), at);
}

#[gtktest::test]
fn the_preview_taking_the_lead_ends_the_glide_where_it_is() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let rig = open("tallsync.takeover");
    park_above_the_picture(&rig);
    let (line, _) = source_line(&rig);
    hand_scroll_editor(&rig, line + 24.0);
    mid_glide(&rig);
    let stopped = adj(&preview(&rig)).value();
    notch(&preview(&rig), 0.0);
    drain_for(Clock::Frame, SETTLE);
    assert!(rig.st.scroll.glide.get().is_none());
    assert_eq!(adj(&preview(&rig)).value(), stopped);
}

#[gtktest::test]
fn a_command_and_a_hold_each_end_the_glide() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let rig = open("tallsync.interrupted");
    let (line, _) = source_line(&rig);
    for what in ["a command", "a hold"] {
        park_above_the_picture(&rig);
        hand_scroll_editor(&rig, line + 24.0);
        mid_glide(&rig);
        // Its place while on the way is where it is going.
        let glide = rig.st.scroll.glide.get().expect("gliding");
        let held = super::panestay::capture(&rig.st);
        assert_eq!(
            held,
            Some(crate::winstate::HeldPlace::SameText(
                crate::winstate::PaneTops {
                    editor: Some(crate::preview::lineanchor::viewport_anchor(&editor(&rig))),
                    preview: Some(glide.bound_for),
                }
            )),
            "{what}"
        );
        if what == "a command" {
            // GTK 4.6 has a sync waiting of its own by now, and GTK 4.24 has none.
            if let Some(tick) = rig.st.scroll.tick.take() {
                tick.remove();
            }
            super::panescroll::lead(&rig.st, ScrollDriver::Editor);
            assert!(rig.st.scroll.glide.get().is_none(), "{what}");
            assert!(
                rig.st.scroll.tick.borrow().is_some(),
                "{what}: a sync is due"
            );
        } else {
            let generation = scrollsync::hold_split_sync(&rig.st);
            assert!(rig.st.scroll.glide.get().is_none(), "{what}");
            let stopped = adj(&preview(&rig)).value();
            drain_for(Clock::Frame, Duration::from_millis(200));
            assert_eq!(adj(&preview(&rig)).value(), stopped, "{what}");
            scrollsync::release_split_sync(rig.st.id, generation);
        }
        drain_for(Clock::Frame, SETTLE);
        let (top, tall) = picture(&rig);
        assert!(
            adj(&preview(&rig)).value() >= top + tall,
            "{what}: the sync goes on without it"
        );
    }
}

/// Something that moves the preview during a glide, as GTK does when its page gets
/// shorter, does not leave it part of the way over the picture. Mutation: `glide::frame`
/// ending the glide without a sync.
#[gtktest::test]
fn a_glide_something_else_moved_still_arrives() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let rig = open("tallsync.moved");
    park_above_the_picture(&rig);
    let (line, _) = source_line(&rig);
    hand_scroll_editor(&rig, line + 24.0);
    mid_glide(&rig);
    let glide = rig.st.scroll.glide.get().expect("gliding");
    let pane = preview(&rig);
    // Written as a sync is, so that the move itself asks for none, and the frame run here:
    // GTK 4.6 soon asks for one of its own, and GTK 4.24 does not.
    rig.st.scroll.guard.set(true);
    crate::saferizer::scrollpos::jump(&adj(&pane), adj(&pane).value() - 60.0);
    rig.st.scroll.guard.set(false);
    if let Some(tick) = rig.st.scroll.tick.take() {
        tick.remove();
    }
    let scroller = rig.st.split.preview_scroller().expect("a preview");
    let _ = super::glide::frame(&rig.st, &scroller, glide.frame, glide.generation);
    assert!(rig.st.scroll.glide.get().is_none());
    assert!(rig.st.scroll.tick.borrow().is_some(), "a sync is due");
    drain_for(Clock::Frame, SETTLE);
    let (top, tall) = picture(&rig);
    assert!(adj(&pane).value() >= top + tall);
}

#[gtktest::test]
fn focus_here_beside_a_picture_does_not_glide() {
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let rig = open("tallsync.focus");
    park_above_the_picture(&rig);
    let (line, _) = source_line(&rig);
    notch(&editor(&rig), 1.0);
    let frames = frames_of(&rig, SETTLE, || {
        crate::saferizer::scrollpos::jump(&adj(&editor(&rig)), line + 24.0);
        scrollsync::sync_now(&rig.window);
    });
    assert!(largest_step(&frames) > f64::from(PICTURE), "{frames:?}");
}

//! The glow Go To Line plays over the line it went to (TDD 9.20).

use super::frontmost_tests::{confirm_form, dialog};
use super::*;
use crate::testpump::{drain_for, until, Clock};
use crate::widgets::spotlight::{MotionOverride, Spotlight};

/// A short line, an empty one, one that wraps, and enough below to have to scroll.
fn source() -> String {
    let mut s = format!("ab\n\n{}\n", "long words that wrap ".repeat(40));
    for n in 4..=400 {
        s.push_str(&format!("line {n}\n"));
    }
    s
}

fn glow(st: &TabState) -> Option<Spotlight> {
    let mut child = st.split.editor_overlay().first_child();
    while let Some(c) = child {
        child = c.next_sibling();
        if let Ok(spot) = c.downcast::<Spotlight>() {
            return Some(spot);
        }
    }
    None
}

fn go_to(window: &ApplicationWindow, line: i32) {
    go_to_line(window);
    let form = dialog::<gtk::Window>(window, "Go To Line").expect("the form");
    confirm_form(&form, &[&line.to_string()]);
}

/// The glow spans the text column and every row of the line, whatever the line holds, and
/// ends. Mutation: `play` in place of `play_line` fails it on the short and the empty line.
#[gtktest::test]
fn go_to_line_glows_around_the_whole_line() {
    let _teardown = testkit::Teardown::new();
    let _motion = MotionOverride::set(true);
    let app = testkit::test_app_suffixed("gotoline.glow");
    let window = new_window(&app, "IT", &source(), None);
    let st = state(&window).expect("state");
    change_action_state(&window, "view-mode", &ViewMode::Edit.as_str().to_variant());
    window.present();
    until(Clock::Frame, "the editor to be laid out", || {
        st.editor.visible_rect().height() > 0
    });
    let row = {
        let (_, h) = st.editor.line_yrange(&st.editor_buf.start_iter());
        f64::from(h)
    };
    for (line, rows) in [(1, 1..2), (2, 1..2), (3, 2..60), (300, 1..2)] {
        go_to(&window, line);
        assert_eq!(
            st.editor_buf
                .iter_at_mark(&st.editor_buf.get_insert())
                .line(),
            line - 1
        );
        // Once the scroll has brought the line to rest, the box is the whole of it.
        until(Clock::Frame, "the glow to surround the line", || {
            glow(&st).and_then(|g| g.boxed()).is_some()
        });
        drain_for(Clock::Frame, std::time::Duration::from_millis(200));
        let rect = glow(&st).and_then(|g| g.boxed()).expect("still glowing");
        let column =
            st.editor.visible_rect().width() - st.editor.left_margin() - st.editor.right_margin();
        assert!(
            f64::from(rect.width()) >= f64::from(column),
            "line {line}: {} wide in a column of {column}",
            rect.width()
        );
        let shown = (f64::from(rect.height()) / row).round() as i32;
        assert!(rows.contains(&shown), "line {line}: {shown} rows tall");
        // And it is that line the box is around: each edge is the line's own, and the box's
        // padding. GTK rounds where a wrapped line's last row ends, so that edge can be a
        // pixel off (MEASURED on Windows, GTK 4.24.1: 1 to 3 px past the line, by the font).
        let spot = glow(&st).expect("still glowing");
        let edge = |y: f32| {
            let at = spot.translate_coordinates(&st.editor, f64::from(rect.x()), f64::from(y));
            let (x, y) = at.expect("the glow is over the editor");
            st.editor
                .window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32)
                .1
        };
        let (top, bottom) = (edge(rect.y()), edge(rect.y() + rect.height()));
        let start = st.editor_buf.iter_at_line(line - 1).expect("the line");
        let (line_top, height) = st.editor.line_yrange(&start);
        let line_bottom = line_top + height;
        assert!(
            (0..=3).contains(&(line_top - top)) && (0..=3).contains(&(bottom - line_bottom)),
            "line {line}, at {line_top} to {line_bottom}: the box is at {top} to {bottom}"
        );
    }
    until(Clock::Frame, "the glow to end", || glow(&st).is_none());
}

/// TDD 9.41's rule for a desktop that asks for no motion.
#[gtktest::test]
fn go_to_line_does_not_glow_when_motion_is_off() {
    let _teardown = testkit::Teardown::new();
    let _still = MotionOverride::set(false);
    let app = testkit::test_app_suffixed("gotoline.still");
    let window = new_window(&app, "IT", &source(), None);
    let st = state(&window).expect("state");
    change_action_state(&window, "view-mode", &ViewMode::Edit.as_str().to_variant());
    window.present();
    go_to(&window, 300);
    assert_eq!(
        st.editor_buf
            .iter_at_mark(&st.editor_buf.get_insert())
            .line(),
        299
    );
    assert!(glow(&st).is_none());
}

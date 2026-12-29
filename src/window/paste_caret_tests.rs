//! A long paste, and the cut of one, leave the caret in view (TDD 7.15g).
//!
//! GTK's own paste scrolls to the caret by animating, so animations are on.

use super::testkit::{new_window_sized, test_app_suffixed, Teardown};
use super::*;
use crate::testmotion::AnimatedScrolls;
use crate::testpump::{drain_for, until, Clock};
use std::time::Duration;

/// Long enough for GTK's scroll, and the measuring that can cut it short, to be over.
const SETTLE: Duration = Duration::from_millis(600);

fn caret_is_shown(view: &gtk::TextView) -> bool {
    let buffer = view.buffer();
    let caret = view.iter_location(&buffer.iter_at_mark(&buffer.get_insert()));
    let shown = view.visible_rect();
    caret.y() >= shown.y() && caret.y() + caret.height() <= shown.y() + shown.height()
}

#[cfg(target_os = "linux")]
fn offered_as_html(view: &gtk::TextView, html: &str) -> gtk::gdk::Display {
    let other = gtk::gdk::Display::open(None).expect("a second connection");
    let content = gtk::gdk::ContentProvider::for_bytes(
        crate::platform::HTML_CLIPBOARD_MIME,
        &glib::Bytes::from_owned(crate::platform::html_for_clipboard(html).into_bytes()),
    );
    other
        .clipboard()
        .set_content(Some(&content))
        .expect("the content is accepted");
    let clipboard = view.clipboard();
    until(Clock::Idle, "the other application's offer", || {
        !clipboard.is_local()
            && clipboard
                .formats()
                .contain_mime_type(crate::platform::HTML_CLIPBOARD_MIME)
    });
    other
}

#[cfg(not(target_os = "linux"))]
fn offered_as_html(_: &gtk::TextView, _: &str) -> gtk::gdk::Display {
    unreachable!("the HTML route is asked for on Linux only")
}

#[gtktest::test]
fn a_long_paste_and_its_cut_leave_the_caret_in_view() {
    let _motion = AnimatedScrolls::pin();
    let _teardown = Teardown::new();
    let app = test_app_suffixed("pastecaret");
    let doc: String = (0..150).map(|i| format!("line {i}\n\n")).collect();
    let pasted: String = (0..900).map(|i| format!("pasted {i}\n")).collect();
    // What another application offers as HTML is pasted by the app, not by GTK. Offering
    // it takes a second connection to the display, which only Linux's clipboard sees as
    // someone else's.
    let html: String = (0..900).map(|i| format!("<p>pasted {i}</p>")).collect();
    let routes: &[bool] = if cfg!(target_os = "linux") {
        &[false, true]
    } else {
        &[false]
    };
    let mut faults = Vec::new();
    for (mode, &as_html) in ["edit", "split"]
        .into_iter()
        .flat_map(|mode| routes.iter().map(move |route| (mode, route)))
    {
        for (place, line) in [("at the end", None), ("in the middle", Some(10))] {
            let window = new_window_sized(&app, "IT", &doc, 900, 600);
            window.present();
            change_action_state(&window, "view-mode", &mode.to_variant());
            drain_for(Clock::Frame, SETTLE);
            let view: gtk::TextView = state(&window).expect("a tab").editor.clone().upcast();
            view.grab_focus();
            let buffer = view.buffer();
            let at = line.map_or_else(
                || buffer.end_iter(),
                |line| buffer.iter_at_line(line).expect("the line is there"),
            );
            buffer.place_cursor(&at);
            let at_offset = at.offset();
            #[expect(
                clippy::disallowed_methods,
                reason = "parking the page, not a navigation"
            )]
            crate::farscroll::scroll_to_mark_when_ready(
                &view,
                &buffer.get_insert(),
                0.0,
                true,
                0.0,
                0.5,
            );
            drain_for(Clock::Frame, SETTLE);
            let _other = as_html.then(|| offered_as_html(&view, &html));
            if !as_html {
                #[expect(clippy::disallowed_methods, reason = "another program's text")]
                view.clipboard().set_text(&pasted);
            }
            let before = buffer.line_count();
            view.emit_paste_clipboard();
            until(Clock::Idle, "the paste to land", || {
                buffer.line_count() > before
            });
            let mut check = |after: &str| {
                drain_for(Clock::Frame, SETTLE * 3);
                if !caret_is_shown(&view) {
                    let caret = view.iter_location(&buffer.iter_at_mark(&buffer.get_insert()));
                    let shown = view.visible_rect();
                    faults.push(format!(
                        "{mode}, {place}, HTML {as_html}, {after}: the caret is at {}, the view shows {}..{}",
                        caret.y(),
                        shown.y(),
                        shown.y() + shown.height()
                    ));
                }
            };
            check("paste");
            let pasted_from = buffer.iter_at_offset(at_offset);
            let caret = buffer.iter_at_mark(&buffer.get_insert());
            buffer.select_range(&caret, &pasted_from);
            view.emit_cut_clipboard();
            check("cut");
            window.set_visible(false);
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// A paste beside a numbered list is the app's own, since the list is renumbered with it.
#[gtktest::test]
fn a_long_paste_into_a_numbered_list_leaves_the_caret_in_view() {
    let _motion = AnimatedScrolls::pin();
    let _teardown = Teardown::new();
    let app = test_app_suffixed("pastecaretlist");
    let doc: String = (1..=150).map(|i| format!("{i}. item\n")).collect();
    let pasted: String = (1..=900).map(|i| format!("{i}. pasted\n")).collect();
    let window = new_window_sized(&app, "IT", &doc, 900, 600);
    window.present();
    change_action_state(&window, "view-mode", &"edit".to_variant());
    drain_for(Clock::Frame, SETTLE);
    let view: gtk::TextView = state(&window).expect("a tab").editor.clone().upcast();
    view.grab_focus();
    let buffer = view.buffer();
    buffer.place_cursor(&buffer.iter_at_line(10).expect("the line is there"));
    #[expect(clippy::disallowed_methods, reason = "another program's text")]
    view.clipboard().set_text(&pasted);
    let before = buffer.line_count();
    view.emit_paste_clipboard();
    until(Clock::Idle, "the paste to land", || {
        buffer.line_count() > before
    });
    let after = buffer.iter_at_line(911).expect("an item after the paste");
    let mut end = after;
    end.forward_to_line_end();
    assert!(
        after.slice(&end).starts_with("912."),
        "precondition: the app made this paste, and renumbered"
    );
    drain_for(Clock::Frame, SETTLE * 3);
    assert!(caret_is_shown(&view), "the caret is out of view");
}

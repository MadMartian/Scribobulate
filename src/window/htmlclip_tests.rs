//! Formatted copy and paste through a real window (TDD §29): that each surface is wired to
//! `crate::clipboard`'s routes. What those routes do is tested beside them.

use super::*;
use crate::codeview::CodePreviewView;
#[cfg(target_os = "linux")]
use crate::testpump::{until, Clock};

const DOCUMENT: &str = "A **bold** word\n\n```\n# not a heading\n```\n";

fn document_window(suffix: &str, mode: &str) -> ApplicationWindow {
    let app = testkit::test_app_suffixed(suffix);
    let window = new_window(&app, "IT", DOCUMENT, None);
    change_action_state(&window, "view-mode", &mode.to_variant());
    window.present();
    window
}

fn offers_html(widget: &impl IsA<gtk::Widget>) -> bool {
    widget.clipboard().content().is_some_and(|content| {
        content
            .formats()
            .contain_mime_type(crate::platform::HTML_CLIPBOARD_MIME)
    })
}

fn select(view: &CodePreviewView, text: &str) {
    let buffer = view.buffer();
    let (start, end) = buffer
        .start_iter()
        .forward_search(text, gtk::TextSearchFlags::TEXT_ONLY, None)
        .expect("the text is shown");
    buffer.select_range(&start, &end);
}

#[gtktest::test]
fn a_preview_copy_offers_html_unless_it_is_code() {
    let _teardown = testkit::Teardown::new();
    let window = document_window("htmlpreview", "preview");
    let view = zoom::get_preview_view(&window).expect("a preview");
    for (text, expected) in [("A bold word", true), ("# not a heading", false)] {
        select(&view, text);
        view.emit_copy_clipboard();
        assert_eq!(offers_html(&view), expected, "{text}");
    }
}

#[gtktest::test]
fn copy_document_offers_html() {
    let _teardown = testkit::Teardown::new();
    let window = document_window("htmldocument", "edit");
    crate::clipboard::set_text(&window.clipboard(), "before");
    simple_action(&window, "copy-document")
        .expect("registered")
        .activate(None);
    assert!(offers_html(&window));
}

/// The Paste command, the editor a tab is really built with, and the notice.
#[cfg(target_os = "linux")]
#[gtktest::test]
fn paste_converts_html_and_says_when_it_was_too_much() {
    let _teardown = testkit::Teardown::new();
    let window = document_window("htmlpaste", "edit");
    let tab = crate::winstate::state(&window).expect("a tab");
    let other = gtk::gdk::Display::open(None).expect("a second connection");
    let deep = "<div>".repeat(crate::limits::MAX_CLIPBOARD_HTML_DEPTH + 1) + "x";
    for (html, landed, notice, mark) in [
        ("<i>one</i>", "*one*", false, "application/x-first"),
        (deep.as_str(), "the text", true, "application/x-second"),
    ] {
        let content = gtk::gdk::ContentProvider::new_union(&[
            gtk::gdk::ContentProvider::for_value(&"the text".to_value()),
            gtk::gdk::ContentProvider::for_bytes("text/html", &glib::Bytes::from(html.as_bytes())),
            // Tells this offer's arrival from the last one's, whose formats are the same.
            gtk::gdk::ContentProvider::for_bytes(mark, &glib::Bytes::from_static(b"x")),
        ]);
        other.clipboard().set_content(Some(&content)).expect("set");
        let clipboard = tab.editor.clipboard();
        until(Clock::Idle, "the offer to arrive", || {
            !clipboard.is_local() && clipboard.formats().contain_mime_type(mark)
        });
        tab.editor
            .buffer()
            .place_cursor(&tab.editor.buffer().start_iter());
        simple_action(&window, "paste")
            .expect("registered")
            .activate(None);
        until(Clock::Idle, "the paste to land", || {
            tab.editor_text().starts_with(landed)
        });
        let shown = tab.chrome().status.borrow().label_text();
        assert_eq!(
            shown == crate::winstate::statusbar::PASTED_AS_TEXT,
            notice,
            "{shown}"
        );
    }
}

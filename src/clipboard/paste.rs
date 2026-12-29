//! The pastes into the document that GTK does not make itself: another application's HTML,
//! which goes in as Markdown, and any text pasted beside a numbered list, whose items may
//! have to be renumbered with it.

use crate::htmlclip::{self, Markdown, Pasted};
use crate::limits::MAX_CLIPBOARD_HTML_BYTES;
use crate::saferizer::owned_mark::keep_in_place;
use crate::window::Shows;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;
use std::rc::Rc;

/// How much of the clipboard is asked for at a time.
const READ_CHUNK: usize = 64 * 1024;

/// What a `paste-clipboard` emission has been found not to be for, when it is emitted again
/// from here.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// Nothing yet: someone is pasting.
    Anything,
    /// Not HTML.
    Text,
    /// Not text either, or none that could be read.
    Gtk,
}

/// Take a paste over where the clipboard offers HTML, or where the paste is made beside a
/// numbered list, on this view only.
///
/// Connected to `paste-clipboard`, which the keyboard, the menus and the toolbar all go
/// through. Everything else is left to GTK's own handler, so a plain-text paste is
/// untouched rather than imitated; and a paste that turns out, once read, not to be what it
/// was taken for is handed on by emitting the signal again.
///
/// A paste beside a list is made here because GTK gives no moment to renumber in: its
/// `paste-done` comes after the undo step has closed.
pub(super) fn wire_document_paste(view: &sourceview::View) {
    let ask = Rc::new(Cell::new(Ask::Anything));
    view.connect_paste_clipboard(move |view| {
        if ask.get() != Ask::Anything || !offers_foreign_html(view) {
            if ask.get() != Ask::Gtk && is_text_by_a_list(view) {
                view.stop_signal_emission_by_name("paste-clipboard");
                paste_text(view, &ask);
            }
            return;
        }
        view.stop_signal_emission_by_name("paste-clipboard");
        let target = Target::of(&view.buffer());
        let ask = Rc::clone(&ask);
        let view = view.downgrade();
        glib::MainContext::default().spawn_local(async move {
            let Some(clipboard) = view.upgrade().map(|view| view.clipboard()) else {
                return;
            };
            let outcome = outcome_of(read(&clipboard).await);
            if let Some(view) = view.upgrade() {
                finish(&view, &target, &ask, &outcome);
            }
        });
    });
}

/// Whether this paste is of text, and beside a numbered list that it could add items to.
fn is_text_by_a_list(view: &sourceview::View) -> bool {
    let formats = view.clipboard().formats();
    let buffer = view.buffer();
    let (start, end) = buffer.selection_bounds().unwrap_or_else(|| {
        let caret = buffer.iter_at_mark(&buffer.get_insert());
        (caret, caret)
    });
    view.is_editable()
        && (formats.contains_type(glib::Type::STRING)
            || formats.contain_mime_type("text/plain;charset=utf-8")
            || formats.contain_mime_type("text/plain"))
        && crate::window::is_by_a_numbered_list(&buffer, &(start.offset()..end.offset()))
}

/// Paste the clipboard's text where the paste was asked for.
fn paste_text(view: &sourceview::View, ask: &Rc<Cell<Ask>>) {
    let target = Target::of(&view.buffer());
    let ask = Rc::clone(ask);
    view.clipboard().read_text_async(
        gio::Cancellable::NONE,
        glib::clone!(
            #[weak]
            view,
            move |read| {
                if !target.is_still_in(&view) {
                    return;
                }
                if let Ok(Some(text)) = read {
                    target.insert(&view, &text);
                    inserted(&view, &target);
                } else {
                    target.select();
                    again(&view, &ask, Ask::Gtk);
                }
            }
        ),
    );
}

/// Once a paste made here is in: what GTK does after one of its own, the signal included, for
/// what watches for a paste (`window::typingview`).
fn inserted(view: &sourceview::View, target: &Target) {
    view.scroll_mark_onscreen(&target.buffer.get_insert());
    target
        .buffer
        .emit_by_name::<()>("paste-done", &[&view.clipboard()]);
}

/// Emit the paste again, for what is left of `ask`.
fn again(view: &sourceview::View, ask: &Cell<Ask>, left: Ask) {
    ask.set(left);
    view.emit_paste_clipboard();
    ask.set(Ask::Anything);
}

/// What the read of the HTML flavour says to paste.
fn outcome_of(read: Result<Read, glib::Error>) -> Pasted {
    match read {
        Ok(Read::Whole(bytes)) => {
            crate::platform::html_from_clipboard(&bytes).map_or(Pasted::AsText, htmlclip::pasted)
        }
        Ok(Read::PastLimit(start)) => htmlclip::too_much(&start),
        Err(e) => {
            log::warn!("paste: the HTML flavour could not be read: {e}");
            Pasted::AsText
        }
    }
}

/// Paste what was decided on, where the paste was asked for.
fn finish(view: &sourceview::View, target: &Target, ask: &Cell<Ask>, outcome: &Pasted) {
    if !target.is_still_in(view) {
        return;
    }
    if let Pasted::Insert(markdown) = outcome {
        target.insert(view, &target.placed(markdown));
        inserted(view, target);
        return;
    }
    target.select();
    again(view, ask, Ask::Text);
    if *outcome == Pasted::TooMuch {
        let has_text = view.clipboard().formats().contains_type(glib::Type::STRING);
        say(
            view,
            if has_text {
                crate::winstate::statusbar::PASTED_AS_TEXT
            } else {
                crate::winstate::statusbar::NOT_PASTED
            },
        );
    }
}

/// Whether this paste is one to convert, from what can be known without reading it: the
/// view takes text, the caret is not in code, and HTML is offered by someone else.
///
/// `is_local` is only the cheap first answer to "someone else". It goes false for this
/// application's own copy on macOS, so the copy also says whose it is
/// (`htmlclip::pasted`).
fn offers_foreign_html(view: &sourceview::View) -> bool {
    let clipboard = view.clipboard();
    if !view.is_editable()
        || clipboard.is_local()
        || !clipboard
            .formats()
            .contain_mime_type(crate::platform::HTML_CLIPBOARD_MIME)
    {
        return false;
    }
    let buffer = view.buffer();
    let caret = match buffer.selection_bounds() {
        Some((start, _)) => start,
        None => buffer.iter_at_mark(&buffer.get_insert()),
    };
    !is_in_code(&buffer, &caret) && !is_in_inline_code(&buffer, &caret)
}

/// Whether text put at `at` would be inside inline code.
fn is_in_inline_code(buffer: &gtk::TextBuffer, at: &gtk::TextIter) -> bool {
    let (first, last) = buffer.bounds();
    let before = crate::saferizer::BufferText::of_range(buffer, &first, at);
    let paragraph = before.as_str().rsplit("\n\n").next().unwrap_or_default();
    if !paragraph.contains('`') {
        return false;
    }
    let after = crate::saferizer::BufferText::of_range(buffer, at, &last);
    let probe = format!("{}x{}", before.as_str(), after.as_str());
    crate::annotate::standing_at(&probe, before.as_str().len()) == crate::annotate::Standing::Code
}

/// Whether `at` is inside a code block, whose text is nobody's markup.
pub(super) fn is_in_code(buffer: &gtk::TextBuffer, at: &gtk::TextIter) -> bool {
    let (first, last) = buffer.bounds();
    let before = crate::saferizer::BufferText::of_range(buffer, &first, at);
    // Most carets have no fence above them and no indent before, and need no parsing to
    // say so.
    let line = before.as_str().rsplit('\n').next().unwrap_or_default();
    let may_be = ["```", "~~~"].iter().any(|f| before.as_str().contains(f))
        || ["    ", "\t"].iter().any(|indent| line.contains(indent));
    if !may_be {
        return false;
    }
    let whole = crate::saferizer::BufferText::of_range(buffer, &first, &last);
    crate::format::is_in_code_block(whole.as_str(), before.as_str().len())
}

#[cfg_attr(test, derive(Debug, PartialEq))]
enum Read {
    Whole(Vec<u8>),
    /// What was read before giving up.
    PastLimit(Vec<u8>),
}

/// Read the HTML flavour, giving up once it is past what would be converted: whoever is
/// sending it need never stop.
async fn read(clipboard: &gtk::gdk::Clipboard) -> Result<Read, glib::Error> {
    let (stream, _) = clipboard
        .read_future(
            &[crate::platform::HTML_CLIPBOARD_MIME],
            glib::Priority::DEFAULT,
        )
        .await?;
    read_capped(&stream, MAX_CLIPBOARD_HTML_BYTES).await
}

/// Read `stream` to its end, or until it has given more than `limit` bytes.
async fn read_capped(stream: &gio::InputStream, limit: usize) -> Result<Read, glib::Error> {
    let mut bytes = Vec::new();
    loop {
        let chunk = stream
            .read_bytes_future(READ_CHUNK, glib::Priority::DEFAULT)
            .await?;
        if chunk.is_empty() {
            return Ok(Read::Whole(bytes));
        }
        bytes.extend_from_slice(&chunk);
        if bytes.len() > limit {
            return Ok(Read::PastLimit(bytes));
        }
    }
}

/// What a paste replaces, held as marks while the clipboard is read: the document may
/// change under it.
struct Target {
    buffer: gtk::TextBuffer,
    start: gtk::TextMark,
    end: gtk::TextMark,
}

impl Target {
    /// The selection, or the caret where there is none.
    ///
    /// The marks lean inwards: text that arrives at either edge of a selection stays
    /// outside it, and at a bare caret both move past what is typed there. So a paste
    /// replaces only what was selected when it was asked for.
    fn of(buffer: &gtk::TextBuffer) -> Self {
        let caret = || buffer.iter_at_mark(&buffer.get_insert());
        let selection = buffer.selection_bounds();
        let end_stays = selection.is_some();
        let (start, end) = selection.unwrap_or_else(|| (caret(), caret()));
        let [start, end] = [(start, false), (end, end_stays)].map(|(at, stays)| {
            let mark = buffer.create_mark(None, &at, stays);
            keep_in_place(&mark);
            mark
        });
        Self {
            start,
            end,
            buffer: buffer.clone(),
        }
    }

    /// What is replaced, as the document stands now. Marks that lean inwards cross when the
    /// text between them is deleted and other text typed there; nothing is left to replace.
    fn bounds(&self) -> (gtk::TextIter, gtk::TextIter) {
        let start = self.buffer.iter_at_mark(&self.start);
        let end = self.buffer.iter_at_mark(&self.end);
        (start, end.max(start))
    }

    fn select(&self) {
        let (start, end) = self.bounds();
        self.buffer.select_range(&start, &end);
    }

    /// Whether the target is still there to paste over: `view` may have been given another
    /// document, or made read-only, since.
    fn is_still_in(&self, view: &sourceview::View) -> bool {
        view.buffer() == self.buffer && view.is_editable()
    }

    /// `markdown` as it is written at the target.
    fn placed(&self, markdown: &Markdown) -> String {
        let buffer = &self.buffer;
        let text = |from: &gtk::TextIter, to: &gtk::TextIter| {
            crate::saferizer::BufferText::of_range(buffer, from, to)
        };
        let (start, end) = self.bounds();
        let (first, last) = (buffer.start_iter(), buffer.end_iter());
        let endings =
            crate::winstate::statusbar::LineEndings::classify(text(&first, &last).as_str());
        markdown.placed(
            text(&first, &start).as_str(),
            text(&end, &last).as_str(),
            endings,
        )
    }

    /// Replace the target with `text`, as one undo step, and leave the caret after it.
    fn insert(&self, view: &sourceview::View, text: &str) {
        let (start, end) = self.bounds();
        let range = start.offset()..end.offset();
        let after = crate::window::paste_counted(view.upcast_ref(), range, text, Shows::Caret);
        self.buffer.place_cursor(&self.buffer.iter_at_offset(after));
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        self.buffer.delete_mark(&self.start);
        self.buffer.delete_mark(&self.end);
    }
}

fn say(view: &sourceview::View, notice: &'static str) {
    let chrome = view
        .root()
        .and_downcast::<gtk::ApplicationWindow>()
        .and_then(|window| crate::winstate::chrome(&window));
    if let Some(chrome) = chrome {
        chrome.push_timed_notice(notice, crate::window::toast::INFO_STATUS_TIME);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What was read decides what is pasted: its Markdown, or its text where it could not
    /// be read or is too much.
    #[test]
    fn a_read_decides_what_is_pasted() {
        let html = crate::platform::html_for_clipboard("<b>a</b>").into_bytes();
        assert!(matches!(
            outcome_of(Ok(Read::Whole(html.clone()))),
            Pasted::Insert(_)
        ));
        assert_eq!(outcome_of(Ok(Read::PastLimit(html))), Pasted::TooMuch);
        let ours = crate::htmlclip::copied("**a**").expect("has HTML");
        let ours = crate::platform::html_for_clipboard(&ours).into_bytes();
        assert_eq!(outcome_of(Ok(Read::PastLimit(ours))), Pasted::AsText);
        let failed = glib::Error::new(gio::IOErrorEnum::TimedOut, "no answer");
        assert_eq!(outcome_of(Err(failed)), Pasted::AsText);
    }

    /// A sender need never stop, so the read does.
    #[test]
    fn a_read_stops_past_its_limit() {
        let read = |len: usize, limit: usize| {
            let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(vec![7; len]));
            let context = glib::MainContext::new();
            let outcome = context
                .with_thread_default(|| context.block_on(read_capped(stream.upcast_ref(), limit)))
                .expect("a context of its own")
                .expect("memory can be read");
            (outcome, stream.tell() as usize)
        };
        let long = READ_CHUNK * 2 + 1;
        assert_eq!(read(long, long), (Read::Whole(vec![7; long]), long));
        assert_eq!(read(0, 0), (Read::Whole(Vec::new()), 0));
        let (outcome, consumed) = read(READ_CHUNK * 9, READ_CHUNK);
        assert!(matches!(outcome, Read::PastLimit(_)));
        assert!(consumed <= READ_CHUNK * 2, "read {consumed}");
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::super::{set_markdown, wire_editor_clipboards, Holds};
    use super::*;
    use crate::testpump::{drain_for, until, Clock};
    use std::time::Duration;

    /// Long enough for a paste that should have changed nothing more to have done so.
    const SETTLE: Duration = Duration::from_millis(300);

    fn editor(md: &str, holds: Holds) -> (sourceview::Buffer, sourceview::View, gtk::Window) {
        let buffer = crate::lineendings::new_editor_buffer();
        buffer.set_enable_undo(true);
        buffer.set_text(md);
        buffer.place_cursor(&buffer.end_iter());
        let view = sourceview::View::with_buffer(&buffer);
        wire_editor_clipboards(&view, holds);
        let window = gtk::Window::new();
        window.set_default_size(400, 300);
        window.set_child(Some(&view));
        window.present();
        until(Clock::Idle, "the window to map", || window.is_mapped());
        (buffer, view, window)
    }

    fn text_of(buffer: &sourceview::Buffer) -> String {
        crate::saferizer::BufferText::of(buffer).into_string()
    }

    #[cfg(target_os = "linux")]
    fn provider(text: &str, html: &str) -> gtk::gdk::ContentProvider {
        gtk::gdk::ContentProvider::new_union(&[
            gtk::gdk::ContentProvider::for_value(&text.to_value()),
            gtk::gdk::ContentProvider::for_bytes(
                crate::platform::HTML_CLIPBOARD_MIME,
                &glib::Bytes::from_owned(crate::platform::html_for_clipboard(html).into_bytes()),
            ),
        ])
    }

    /// Put `content` on the clipboard as another application would: over a second
    /// connection to the display, which this one's clipboard sees as someone else's.
    /// The connection is returned because the content goes with it.
    #[cfg(target_os = "linux")]
    fn offered_by_another(
        view: &sourceview::View,
        content: &gtk::gdk::ContentProvider,
    ) -> gtk::gdk::Display {
        let other = gtk::gdk::Display::open(None).expect("a second connection");
        other
            .clipboard()
            .set_content(Some(content))
            .expect("the content is accepted");
        let clipboard = view.clipboard();
        until(
            Clock::Idle,
            "the other application's offer to arrive",
            || {
                !clipboard.is_local()
                    && clipboard
                        .formats()
                        .contain_mime_type(crate::platform::HTML_CLIPBOARD_MIME)
            },
        );
        other
    }

    #[cfg(target_os = "linux")]
    #[gtktest::test]
    fn another_applications_html_is_pasted_as_markdown_in_one_undo_step() {
        let (buffer, view, window) = editor("before\n", Holds::Document);
        let _other = offered_by_another(
            &view,
            &provider("a\tb", "<table><tr><td>a<td>b<tr><td>1<td><b>2</b></table>"),
        );
        view.emit_paste_clipboard();
        let expected = "before\n\n| a | b |\n| --- | --- |\n| 1 | **2** |";
        until(Clock::Idle, "the table to land", || {
            text_of(&buffer) == expected
        });
        assert_eq!(buffer.cursor_position(), buffer.char_count());
        buffer.undo();
        assert_eq!(text_of(&buffer), "before\n", "one undo takes it all back");
        window.destroy();
    }

    #[cfg(target_os = "linux")]
    #[gtktest::test]
    fn a_paste_replaces_the_selection_even_if_the_document_changes_meanwhile() {
        let (buffer, view, window) = editor("one two three", Holds::Document);
        let _other = offered_by_another(&view, &provider("X", "<i>X</i>"));
        buffer.select_range(&buffer.iter_at_offset(4), &buffer.iter_at_offset(7));
        view.emit_paste_clipboard();
        // Before the clipboard has answered.
        buffer.insert(&mut buffer.start_iter(), ">> ");
        until(Clock::Idle, "the paste to land", || {
            text_of(&buffer) == ">> one *X* three"
        });
        buffer.undo();
        assert_eq!(text_of(&buffer), ">> one two three", "one undo, not two");
        window.destroy();
    }

    /// A paste answered late does nothing to a view that has moved on.
    #[gtktest::test]
    fn a_late_paste_leaves_another_document_and_a_read_only_one_alone() {
        let html = crate::platform::html_for_clipboard("<b>a</b>").into_bytes();
        let outcome = outcome_of(Ok(Read::Whole(html)));
        let ask = Cell::new(Ask::Anything);

        let (buffer, view, window) = editor("one ", Holds::Document);
        let target = Target::of(buffer.upcast_ref());
        view.set_editable(false);
        finish(&view, &target, &ask, &outcome);
        assert_eq!(text_of(&buffer), "one ", "read-only");

        view.set_editable(true);
        let other = crate::lineendings::new_editor_buffer();
        other.set_text("two ");
        view.set_buffer(Some(&other));
        finish(&view, &target, &ask, &outcome);
        assert_eq!(
            (text_of(&buffer), text_of(&other)),
            ("one ".into(), "two ".into())
        );

        // The same paste lands where nothing has changed.
        view.set_buffer(Some(&buffer));
        finish(&view, &target, &ask, &outcome);
        assert_eq!(text_of(&buffer), "one **a**");
        window.destroy();
    }

    /// Between two backticks the reader is writing code, and what arrives is its text.
    #[cfg(target_os = "linux")]
    #[gtktest::test]
    fn a_paste_into_inline_code_is_text() {
        let (buffer, view, window) = editor("a `` b", Holds::Document);
        let _other = offered_by_another(&view, &provider("c {--d--}", "<b>c {--d--}</b>"));
        buffer.place_cursor(&buffer.iter_at_offset(3));
        view.emit_paste_clipboard();
        until(Clock::Idle, "the text to land", || {
            text_of(&buffer) == "a `c {--d--}` b"
        });
        window.destroy();
    }

    /// Keystrokes land while the clipboard is being read, in the very place pasted to.
    #[cfg(target_os = "linux")]
    #[gtktest::test]
    fn what_is_typed_while_the_clipboard_answers_is_kept() {
        let (buffer, view, window) = editor("a ", Holds::Document);
        let _other = offered_by_another(&view, &provider("X", "<i>X</i>"));
        view.emit_paste_clipboard();
        buffer.insert_at_cursor("typed ");
        until(Clock::Idle, "the paste to land", || {
            text_of(&buffer) == "a typed *X*"
        });
        // Over a selection that is deleted and typed over meanwhile.
        buffer.select_range(&buffer.start_iter(), &buffer.iter_at_offset(2));
        view.emit_paste_clipboard();
        buffer.delete_selection(true, true);
        buffer.insert_at_cursor("b ");
        until(Clock::Idle, "the second paste to land", || {
            text_of(&buffer) == "b *X*typed *X*"
        });
        window.destroy();
    }

    /// A paste that falls back to text still replaces what was selected when it was asked
    /// for, wherever the caret has gone since.
    #[cfg(target_os = "linux")]
    #[gtktest::test]
    fn the_text_fallback_replaces_the_original_selection() {
        let (buffer, view, window) = editor("one two three", Holds::Document);
        let _other = offered_by_another(&view, &provider("T", "<p></p>"));
        buffer.select_range(&buffer.iter_at_offset(4), &buffer.iter_at_offset(7));
        view.emit_paste_clipboard();
        buffer.place_cursor(&buffer.start_iter());
        until(Clock::Idle, "the text to land", || {
            text_of(&buffer) == "one T three"
        });
        window.destroy();
    }

    /// Where the text flavour is right, GTK's own paste puts it in, once.
    #[cfg(target_os = "linux")]
    #[gtktest::test]
    fn html_is_passed_over_for_code_for_our_own_copy_and_past_a_limit() {
        let ours = crate::htmlclip::copied("**T**").expect("has HTML");
        let deep = "<div>".repeat(crate::limits::MAX_CLIPBOARD_HTML_DEPTH + 1) + "<b>T</b>";
        for (document, html) in [
            ("```\ncode ", "<b>T</b>"),
            ("ours ", ours.as_str()),
            ("deep ", deep.as_str()),
            ("empty ", "<p></p>"),
        ] {
            let (buffer, view, window) = editor(document, Holds::Document);
            let _other = offered_by_another(&view, &provider("T", html));
            view.emit_paste_clipboard();
            let expected = format!("{document}T");
            until(Clock::Idle, "the text to land", || {
                text_of(&buffer).len() >= expected.len()
            });
            drain_for(Clock::Idle, SETTLE);
            assert_eq!(text_of(&buffer), expected);
            window.destroy();
        }
    }

    /// A comment's field holds words, so it takes the text flavour.
    #[cfg(target_os = "linux")]
    #[gtktest::test]
    fn a_field_takes_the_text() {
        let (buffer, view, window) = editor("", Holds::Words);
        let _other = offered_by_another(&view, &provider("T", "<b>T</b>"));
        view.emit_paste_clipboard();
        until(Clock::Idle, "the text to land", || {
            !text_of(&buffer).is_empty()
        });
        assert_eq!(text_of(&buffer), "T");
        window.destroy();
    }

    /// The HTML flavour a clipboard of this process offers, if it offers one.
    fn offered_html(view: &sourceview::View) -> Option<String> {
        let content = view.clipboard().content()?;
        let mime = crate::platform::HTML_CLIPBOARD_MIME;
        if !content.formats().contain_mime_type(mime) {
            return None;
        }
        let stream = gtk::gio::MemoryOutputStream::new_resizable();
        glib::MainContext::default()
            .block_on(content.write_mime_type_future(mime, &stream, glib::Priority::DEFAULT))
            .expect("the flavour is written");
        stream.close(gtk::gio::Cancellable::NONE).expect("closed");
        Some(String::from_utf8(stream.steal_as_bytes().to_vec()).expect("UTF-8"))
    }

    #[gtktest::test]
    fn copy_and_cut_offer_html_for_markdown_and_not_for_code_or_a_field() {
        for (document, from, holds, expected) in [
            ("a **b**", 0, Holds::Document, Some("<strong>b</strong>")),
            ("```\n# b\n```", 4, Holds::Document, None),
            ("a **b**", 0, Holds::Words, None),
        ] {
            let (buffer, view, window) = editor(document, holds);
            let select = || {
                buffer.select_range(&buffer.iter_at_offset(from), &buffer.iter_at_offset(7));
            };
            for cut in [false, true] {
                select();
                // So that a cut which offered nothing does not pass on the copy's HTML.
                super::super::set_text(&view.clipboard(), "before");
                if cut {
                    view.emit_cut_clipboard();
                } else {
                    view.emit_copy_clipboard();
                }
                let html = offered_html(&view);
                assert_eq!(html.is_some(), expected.is_some(), "{document:?} {html:?}");
                if let (Some(html), Some(expected)) = (html, expected) {
                    assert!(html.contains(expected), "{html}");
                }
            }
            window.destroy();
        }
    }

    #[gtktest::test]
    fn a_copy_within_the_application_is_pasted_byte_for_byte() {
        let source = "* a\n* b\n\n| x |\n|---|\n| {==y==}{>>z<<} |\n";
        let (buffer, view, window) = editor("", Holds::Document);
        set_markdown(&view.clipboard(), source);
        view.emit_paste_clipboard();
        until(Clock::Idle, "the paste to land", || {
            text_of(&buffer).len() >= source.len()
        });
        drain_for(Clock::Idle, SETTLE);
        assert_eq!(text_of(&buffer), source);
        window.destroy();
    }
}

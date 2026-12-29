//! The buffer-edit primitives shared by the format commands and the Tier-2 dialog
//! insertions: splice a computed [`format::Edit`] as one undo step, read the
//! selection, and the `win.format` entry point `apply_format`.

use super::super::*;
use crate::docref::{Ambiguity, AnchoredSpan};

/// Splice a computed [`format::Edit`] into the editor buffer as ONE undo step, then
/// select its post-edit range. Shared by the inline format commands and the Tier-2
/// dialog insertions (Insert Link / Image / Table). GtkTextBuffer offsets are char
/// offsets, matching the pure core.
pub(super) fn apply_edit(buf: &sourceview::Buffer, edit: &format::Edit) {
    {
        // One discrete undo step with the redo-merge barrier flushed first
        // (`window::undo::UndoGroup`) — scoped so it closes before the
        // `select_range` below, which is not part of the edit.
        let _grp = crate::window::undo::UndoGroup::new(buf);
        let mut s = buf.iter_at_offset(edit.start as i32);
        let mut e = buf.iter_at_offset(edit.end as i32);
        buf.delete(&mut s, &mut e);
        let mut ins = buf.iter_at_offset(edit.start as i32);
        buf.insert(&mut ins, &edit.replacement);
    }

    let a = buf.iter_at_offset(edit.sel_start as i32);
    let b = buf.iter_at_offset(edit.sel_end as i32);
    buf.select_range(&a, &b);
}

/// [`apply_edit`] for an edit that moved list items: the lists they left and joined are
/// renumbered in the same undo step (TDD 10.29).
pub(super) fn apply_indent(view: &sourceview::View, edit: &format::Edit) {
    let buf = view.buffer();
    let range = edit.start as i32..edit.end as i32;
    let done = super::renumber::replace_counted(view.upcast_ref(), range, &edit.replacement, false);
    let [a, b] = [edit.sel_start, edit.sel_end]
        .map(|at| buf.iter_at_offset(format::moved(&done.splices, at) as i32));
    buf.select_range(&a, &b);
}

/// The editor's selection as `(start, end, text)` char offsets + the selected text,
/// or the caret offset (empty text) when nothing is selected.
pub(super) fn selection_range_and_text(buf: &sourceview::Buffer) -> (usize, usize, String) {
    match buf.selection_bounds() {
        Some((s, e)) => (
            s.offset() as usize,
            e.offset() as usize,
            crate::saferizer::BufferText::of_range(buf, &s, &e).into_string(),
        ),
        None => {
            let off = buf.property::<i32>("cursor-position") as usize;
            (off, off, String::new())
        }
    }
}

pub(crate) fn apply_format(st: &crate::winstate::TabState, cmd: FormatCmd) {
    let buf = &st.editor_buf;
    let (sel_start, sel_end, _) = selection_range_and_text(buf);
    let text = st.editor_text();
    let edit = format::apply(cmd, &text, sel_start, sel_end);
    // Indent/Dedent off a list item changes nothing; an empty user action would
    // still cut an undo step and mark the tab modified.
    match cmd {
        _ if edit.is_noop() => {}
        FormatCmd::Indent | FormatCmd::Dedent => apply_indent(&st.editor, &edit),
        _ => apply_edit(buf, &edit),
    }
}

/// Show `st` again if another tab came to the front of `window` while a form about it was
/// up. Not a navigation (TDD 23.9): the reader never left.
pub(super) fn bring_forward(window: &ApplicationWindow, st: &Rc<TabState>) {
    if let Some(chrome) = winstate::chrome(window) {
        let _no_history = winstate::nav_suppress(window);
        chrome.tabs.focus_page(&st.content_box);
    }
}

/// How much text either side of the selection a [`HeldPlace`] is recognised by.
const PLACE_CONTEXT_CHARS: usize = 24;

/// The editor's selection, or its caret, held while a form about it is up. A live reload can
/// replace an unedited document meanwhile, and the bare offsets then name other text, which
/// the form's answer would overwrite (TDD 9.48).
pub(super) struct HeldPlace {
    /// The selection with the text around it, so that a bare caret has something to be
    /// recognised by too, and where the selection sits in that. `None` for an empty document.
    held: Option<(AnchoredSpan, std::ops::Range<usize>)>,
}

impl HeldPlace {
    /// Hold `[start, end)`, in characters.
    pub(super) fn new(buf: &sourceview::Buffer, start: usize, end: usize) -> Self {
        let text = crate::saferizer::BufferText::of(buf).into_string();
        let byte = |at: usize| crate::readingpos::char_to_byte(&text, at);
        let around =
            byte(start.saturating_sub(PLACE_CONTEXT_CHARS))..byte(end + PLACE_CONTEXT_CHARS);
        let held = AnchoredSpan::capture_with(&text, around, Ambiguity::Nearest)
            .and_then(|span| Some((span.clone(), span.relative(byte(start)..byte(end))?)));
        Self { held }
    }

    /// Where that text is now, in characters. When it is gone, the caret, which a reload
    /// keeps on its line: nothing is then replaced, since what was selected is not there.
    pub(super) fn now(&self, buf: &sourceview::Buffer) -> (usize, usize) {
        let text = crate::saferizer::BufferText::of(buf).into_string();
        let found = self.held.as_ref().and_then(|(span, selection)| {
            Some(AnchoredSpan::absolute(&span.resolve(&text)?, selection))
        });
        match found {
            Some(at) => {
                let char = |byte| crate::readingpos::byte_to_char(&text, byte).max(0) as usize;
                (char(at.start), char(at.end))
            }
            None => {
                let caret = buf.property::<i32>("cursor-position").max(0) as usize;
                (caret, caret)
            }
        }
    }
}

/// Replace what `place` holds in `st`'s editor with `markup` as one undo step (caret at the
/// end of the inserted text), then defer focus back to the editor. Shared splice for
/// the Tier-2 dialog insertions.
pub(super) fn splice_markup(
    window: &ApplicationWindow,
    st: &Rc<TabState>,
    place: &HeldPlace,
    markup: &str,
) {
    bring_forward(window, st);
    let (start, end) = place.now(&st.editor_buf);
    let caret = start + markup.chars().count();
    let edit = format::Edit {
        start,
        end,
        replacement: markup.to_string(),
        sel_start: caret,
        sel_end: caret,
    };
    apply_edit(&st.editor_buf, &edit);
    // Weak-capture the editor across the idle hop (GTK4Rs/AP-63 convention parity; `grab_focus`
    // is surface-independent so this is not a crash class, but a deferred idle should not
    // strong-hold a widget).
    let editor = &st.editor;
    gtk::glib::idle_add_local_once(gtk::glib::clone!(
        #[weak]
        editor,
        move || {
            editor.grab_focus();
        }
    ));
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    fn undo_enabled_source_buf(text: &str) -> sourceview::Buffer {
        let b = sourceview::Buffer::new(None);
        b.set_enable_undo(true);
        // Load the baseline as an irreversible action, exactly as the real editor
        // does at tab build — so only the format edits below sit on the undo stack.
        b.begin_irreversible_action();
        b.set_text(text);
        b.end_irreversible_action();
        b
    }

    fn text_of(b: &sourceview::Buffer) -> String {
        crate::saferizer::BufferText::of(b).into_string()
    }

    /// The undo-double-revert bug (GTK4Rs/AP-110) on the surface where it was actually
    /// live: a FORMAT command, not an annotation. Bold a word, undo, redo,
    /// italicise a different word, then a single Undo must revert ONLY the italic
    /// — the redone bold must survive.
    ///
    /// Before `UndoGroup`, `apply_edit` opened a user action but did not flush the
    /// redo-merge barrier first, so the italic merged into the redone bold's undo
    /// group and one Undo reverted both. The annotation path was guarded; this one
    /// was not, and the existing regression test pinned only the annotation path —
    /// which is exactly why this survived.
    #[gtktest::test]
    fn redo_then_format_edit_are_two_independent_undo_steps() {
        let _teardown = crate::window::testkit::Teardown::new();
        let b = undo_enabled_source_buf("alpha beta");
        let base = text_of(&b);

        // 1. Bold "alpha" (chars 0..5).
        apply_edit(&b, &format::apply(FormatCmd::Bold, &base, 0, 5));
        let after_bold = text_of(&b);
        assert_ne!(after_bold, base, "precondition: bold changed the text");

        // 2. undo, 3. redo.
        b.undo();
        assert_eq!(text_of(&b), base, "precondition: undo reverted the bold");
        b.redo();
        assert_eq!(
            text_of(&b),
            after_bold,
            "precondition: redo restored the bold"
        );

        // 4. Italicise "beta" — its offset shifted by the bold markup around alpha.
        let beta_start = after_bold
            .find("beta")
            .expect("beta survives bolding alpha");
        let beta_end = beta_start + "beta".chars().count();
        apply_edit(
            &b,
            &format::apply(FormatCmd::Italic, &after_bold, beta_start, beta_end),
        );
        let after_italic = text_of(&b);
        assert_ne!(
            after_italic, after_bold,
            "precondition: italic changed the text"
        );

        // 5. One Undo must land back at `after_bold` — the italic reverted, the
        //    redone bold intact. Landing at `base` is the OOO bug: both reverted.
        b.undo();
        assert_eq!(
            text_of(&b),
            after_bold,
            "one Undo after redo+format reverted the redone bold too (GTK4Rs/AP-110): \
             the redo-merge barrier was not flushed before the format edit"
        );
    }
}

/// TDD 10.5: a block command on a CRLF document gives exactly the result it gives on
/// the LF twin, with every line ending CRLF — through the REAL editor buffer
/// (`lineendings::new_editor_buffer`, whose lone-CR repair hook sees every spliced
/// replacement), because the pure core alone cannot see what that hook does.
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod line_ending_tests {
    use super::*;

    /// Every block command — the in-place rewrites, the line-adding ones and the two
    /// list-structure edits.
    const BLOCK_CMDS: [FormatCmd; 10] = [
        FormatCmd::Heading(1),
        FormatCmd::Heading(3),
        FormatCmd::Quote,
        FormatCmd::BulletedList,
        FormatCmd::NumberedList,
        FormatCmd::TaskList,
        FormatCmd::CodeBlock,
        FormatCmd::HorizontalRule,
        FormatCmd::Indent,
        FormatCmd::Dedent,
    ];

    /// LF documents, each probed with the caret on line 2 and with a selection over
    /// lines 2–3. Includes a nested list (so Indent / Dedent and a list conversion
    /// carry a subtree) and a document already formatted (so each command also
    /// toggles off).
    const LF_DOCS: [&str; 4] = [
        "first line\nsecond line here\nthird\nfourth\n",
        "- a\n- b\n  - c\n- d\n",
        "# a\n# b\n> c\nd",
        "```\ncode\n```\n",
    ];

    /// An armed editor buffer holding `text` as a non-undoable baseline.
    fn armed_buf(text: &str) -> sourceview::Buffer {
        let b = crate::lineendings::new_editor_buffer();
        b.set_enable_undo(true);
        b.begin_irreversible_action();
        b.set_text(text);
        b.end_irreversible_action();
        b
    }

    fn text_of(b: &sourceview::Buffer) -> String {
        crate::saferizer::BufferText::of(b).into_string()
    }

    /// Apply `cmd` over the selection of `line` (0-based), `extend` lines further: the
    /// text, and where the caret and the selection's other end are left.
    fn run(doc: &str, cmd: FormatCmd, line: usize, extend: usize) -> (String, [usize; 2]) {
        // One character into line `l`, or its start when it is empty — never between
        // a CRLF's two halves, where no caret can sit.
        let offset = |l: usize| -> usize {
            let mut rows = doc.split_inclusive('\n');
            let before: usize = rows.by_ref().take(l).map(|r| r.chars().count()).sum();
            let row = rows.next().unwrap_or("");
            before + usize::from(!row.trim_end_matches(['\r', '\n']).is_empty())
        };
        let buf = armed_buf(doc);
        let edit = format::apply(cmd, doc, offset(line), offset(line + extend));
        apply_edit(&buf, &edit);
        let ends = [buf.get_insert(), buf.selection_bound()]
            .map(|mark| buf.iter_at_mark(&mark).offset() as usize);
        (text_of(&buf), ends)
    }

    /// `offset` of the LF text `lf`, in that text with every line ending CRLF.
    fn in_crlf(lf: &str, offset: usize) -> usize {
        offset + lf.chars().take(offset).filter(|&c| c == '\n').count()
    }

    #[gtktest::test]
    fn every_block_command_on_a_crlf_document_matches_its_lf_twin() {
        let _teardown = crate::window::testkit::Teardown::new();
        for lf in LF_DOCS {
            let crlf = lf.replace('\n', "\r\n");
            for cmd in BLOCK_CMDS {
                for extend in [0, 1] {
                    let (text, ends) = run(lf, cmd, 1, extend);
                    let want = (
                        text.replace('\n', "\r\n"),
                        ends.map(|at| in_crlf(&text, at)),
                    );
                    let got = run(&crlf, cmd, 1, extend);
                    assert_eq!(got, want, "{cmd:?} (+{extend} lines) on {crlf:?}");
                }
            }
        }
    }

    /// The repro from manual test 10.4, byte for byte — and Undo / Redo, which replay
    /// through the same insert hook, restore each side exactly.
    #[gtktest::test]
    fn heading_on_a_crlf_line_keeps_its_crlf_and_adds_no_blank_line() {
        let _teardown = crate::window::testkit::Teardown::new();
        let doc = "first line\r\nsecond line here\r\nthird\r\nfourth\r\n";
        let want = "first line\r\n# second line here\r\nthird\r\nfourth\r\n";
        assert_eq!(run(doc, FormatCmd::Heading(1), 1, 0).0, want);

        let buf = armed_buf(doc);
        apply_edit(&buf, &format::apply(FormatCmd::Heading(1), doc, 12, 12));
        buf.undo();
        assert_eq!(text_of(&buf), doc, "undo");
        buf.redo();
        assert_eq!(text_of(&buf), want, "redo");
    }

    /// What is typed after a block command's selection is collapsed to its end goes on the
    /// line the command changed, not between its CR and LF.
    #[gtktest::test]
    fn typing_after_a_heading_on_a_crlf_line_stays_on_that_line() {
        let _teardown = crate::window::testkit::Teardown::new();
        let doc = "line\r\nnext\r\n";
        let buf = armed_buf(doc);
        apply_edit(&buf, &format::apply(FormatCmd::Heading(1), doc, 2, 2));
        let (_, end) = buf.selection_bounds().expect("the heading is selected");
        buf.place_cursor(&end);
        buf.insert_interactive_at_cursor("y", true);
        assert_eq!(text_of(&buf), "# liney\r\nnext\r\n");
    }

    /// Every way the editor changes its text, over every selection of a CRLF document, then
    /// undone and redone, leaves the caret and the selection where a caret can sit and no
    /// CRLF split. An edit carries the marks along and tells nobody, which is the case that
    /// what keeps them out of a CRLF (`lineendings`) is likeliest to miss.
    #[gtktest::test]
    fn no_edit_of_a_crlf_document_leaves_an_end_inside_a_crlf() {
        let _teardown = crate::window::testkit::Teardown::new();
        const DOC: &str = "1. a\r\n2. b\r\n\r\n";
        const INLINE: [FormatCmd; 3] = [FormatCmd::Bold, FormatCmd::CodeSpan, FormatCmd::Highlight];
        type Way = Box<dyn Fn(&sourceview::View, &sourceview::Buffer)>;
        let format = |cmd: FormatCmd| -> Way {
            Box::new(move |view, buf| {
                let (start, end, _) = selection_range_and_text(buf);
                let edit = format::apply(cmd, &text_of(buf), start, end);
                match cmd {
                    FormatCmd::Indent | FormatCmd::Dedent => apply_indent(view, &edit),
                    _ => apply_edit(buf, &edit),
                }
            })
        };
        let mut ways: Vec<(String, Way)> = (BLOCK_CMDS.into_iter().chain(INLINE))
            .map(|cmd| (format!("{cmd:?}"), format(cmd)))
            .collect();
        // Insert Link, Image and Table.
        for markup in ["[a](b)", "\r\n| a |\r\n| - |\r\n", "| a |\r"] {
            let way: Way = Box::new(move |_, buf| {
                let (start, end, _) = selection_range_and_text(buf);
                let caret = start + markup.chars().count();
                let edit = format::Edit {
                    start,
                    end,
                    replacement: markup.to_string(),
                    sel_start: caret,
                    sel_end: caret,
                };
                apply_edit(buf, &edit);
            });
            ways.push((format!("insert {markup:?}"), way));
        }
        for down in [true, false] {
            let way: Way = Box::new(move |view, _| view.emit_by_name("move-lines", &[&down]));
            ways.push((format!("move lines, down: {down}"), way));
        }
        ways.push((
            "backspace".into(),
            Box::new(|view, _| view.emit_by_name("backspace", &[])),
        ));
        for kind in [gtk::DeleteType::Chars, gtk::DeleteType::ParagraphEnds] {
            let way: Way =
                Box::new(move |view, _| view.emit_by_name("delete-from-cursor", &[&kind, &1i32]));
            ways.push((format!("delete {kind:?}"), way));
        }
        ways.push((
            "type".into(),
            Box::new(|view, _| view.emit_by_name("insert-at-cursor", &[&"y"])),
        ));

        let sound = |buf: &sourceview::Buffer, what: &str| {
            for mark in [buf.get_insert(), buf.selection_bound()] {
                let at = buf.iter_at_mark(&mark);
                let mut before = at;
                assert!(
                    !(at.char() == '\n' && before.backward_char() && before.char() == '\r'),
                    "{what}: an end at {} in {:?}",
                    at.offset(),
                    text_of(buf)
                );
            }
            assert!(
                !crate::lineendings::has_lone_cr(&text_of(buf)),
                "{what}: a split CRLF in {:?}",
                text_of(buf)
            );
            assert_lines_agree(buf, what);
        };
        let len = DOC.chars().count() as i32;
        for (name, way) in &ways {
            for caret in 0..=len {
                for bound in caret..=len {
                    let (buf, view) = crate::window::build_tab_editor(DOC);
                    buf.select_range(&buf.iter_at_offset(caret), &buf.iter_at_offset(bound));
                    let what = format!("{name} over [{caret}, {bound}]");
                    way(&view, &buf);
                    sound(&buf, &what);
                    buf.undo();
                    assert_eq!(text_of(&buf), DOC, "{what}, undone");
                    sound(&buf, &format!("{what}, undone"));
                    buf.redo();
                    sound(&buf, &format!("{what}, redone"));
                }
            }
        }
    }

    /// A mixed document keeps every line's own ending under each in-place command: the
    /// CRLF line stays CRLF and the LF lines stay LF.
    #[gtktest::test]
    fn a_block_command_on_a_mixed_document_keeps_each_lines_ending() {
        let _teardown = crate::window::testkit::Teardown::new();
        let doc = "one\ntwo\r\nthree\n";
        for cmd in &BLOCK_CMDS[..6] {
            let (out, _) = run(doc, *cmd, 1, 0);
            assert_eq!(
                out.matches("\r\n").count(),
                1,
                "{cmd:?} on {doc:?} must keep line 2's CRLF and add no other: {out:?}"
            );
        }
    }

    /// The buffer's own line count — what Ctrl+End, Down and Go To Line walk — agrees
    /// with the line count of its text read back and re-parsed whole. GtkTextBuffer
    /// splits lines as each insertion arrives, so a `\r` inserted in front of an
    /// existing `\n` ends a line of its own while the bytes still read `\r\n`: the
    /// text is right and the editor has a line the file does not.
    fn assert_lines_agree(b: &sourceview::Buffer, what: &str) {
        let text = text_of(b);
        let reparsed = gtk::TextBuffer::new(None);
        reparsed.set_text(&text);
        assert_eq!(
            b.line_count(),
            reparsed.line_count(),
            "{what}: buffer has a line its text does not: {text:?}"
        );
    }

    /// Manual 10.4, caret only: Heading on line 1 of a fresh CRLF document leaves the
    /// editor at the same number of lines, and two lines down from line 1 is still
    /// `quote line` — not a phantom empty line the next line-targeted command hits.
    #[gtktest::test]
    fn heading_with_the_caret_on_a_crlf_line_adds_no_phantom_buffer_line() {
        let _teardown = crate::window::testkit::Teardown::new();
        let doc = "head line\r\n\r\nquote line\r\n\r\nbullet a\r\nbullet b\r\n";
        let buf = armed_buf(doc);
        let lines = buf.line_count();
        apply_edit(&buf, &format::apply(FormatCmd::Heading(1), doc, 0, 0));
        assert_eq!(
            text_of(&buf),
            "# head line\r\n\r\nquote line\r\n\r\nbullet a\r\nbullet b\r\n"
        );
        assert_eq!(buf.line_count(), lines, "Ctrl+End line");
        let third = buf.iter_at_line(2).expect("line 3 exists");
        let mut end = third;
        end.forward_to_line_end();
        let ln3 = crate::saferizer::BufferText::of_range(&buf, &third, &end).into_string();
        assert_eq!(ln3, "quote line", "Ln 3");
        assert_lines_agree(&buf, "Heading, caret on line 1");
    }

    /// Every block command, caret-only and over a selection, on every CRLF fixture:
    /// the buffer's lines agree with its text's — and so do Undo and Redo, which
    /// replay through the same insertion path.
    #[gtktest::test]
    fn no_block_command_on_a_crlf_document_leaves_a_phantom_buffer_line() {
        let _teardown = crate::window::testkit::Teardown::new();
        for lf in LF_DOCS {
            let crlf = lf.replace('\n', "\r\n");
            for cmd in BLOCK_CMDS {
                for (start, end) in [(0, 0), (1, 1), (0, crlf.chars().count())] {
                    let buf = armed_buf(&crlf);
                    apply_edit(&buf, &format::apply(cmd, &crlf, start, end));
                    let what = format!("{cmd:?} [{start},{end}) on {crlf:?}");
                    assert_lines_agree(&buf, &what);
                    buf.undo();
                    assert_lines_agree(&buf, &format!("{what}, undone"));
                    buf.redo();
                    assert_lines_agree(&buf, &format!("{what}, redone"));
                }
            }
        }
    }

    /// The same split reached without a format command: text ending in `\r` pasted at
    /// the end of an LF line forms a CRLF with that line's `\n`, and the editor counts
    /// it as one line ending, as the file will.
    #[gtktest::test]
    fn a_paste_ending_in_cr_before_a_lf_adds_no_phantom_buffer_line() {
        let _teardown = crate::window::testkit::Teardown::new();
        let buf = armed_buf("one\ntwo\n");
        buf.place_cursor(&buf.iter_at_offset(3));
        buf.insert_at_cursor("x\r");
        assert_eq!(text_of(&buf), "onex\r\ntwo\n");
        assert_lines_agree(&buf, "paste of \"x\\r\" before a LF");
        // Past the line ending the paste completed: between its two halves is no
        // caret position once the buffer sees them as one.
        assert_eq!(buf.cursor_position(), 6, "caret at the start of `two`");
        // The `\n` taken out and put back is part of the one step, so a single Undo
        // restores the line, not half of it.
        buf.undo();
        assert_eq!(text_of(&buf), "one\ntwo\n", "one undo");
        assert_lines_agree(&buf, "paste undone");
    }
}

//! The clipboard's HTML policy: what a copy offers beside its Markdown, and what a paste
//! makes of the HTML another application offers. Display-free; `crate::clipboard` does the
//! reading and writing.
//!
//! **The declared flavour is honoured and the content is never examined to guess another.**
//! A clipboard that offers HTML is read as HTML; one that offers only text is pasted as
//! that text, whatever it looks like.

pub(crate) mod cfhtml;

use crate::annotate::{self, Standing};
use crate::export::{Block, Inline};
use crate::limits::{
    MAX_CLIPBOARD_HTML_BYTES, MAX_CLIPBOARD_HTML_DEPTH, MAX_CLIPBOARD_HTML_NODES,
    MAX_CLIPBOARD_LINK_BYTES, MAX_CLIPBOARD_MARKDOWN_BYTES, MAX_COPIED_MARKDOWN_BYTES,
};
use crate::winstate::statusbar::LineEndings;
use htmlmark::read::{self, Limits, Options, Stopped};
use htmlmark::write::{self, Code, Place};

/// Who wrote the HTML, as it declares it.
const GENERATOR: &str = "Scribobulate";

/// How far into the HTML [`generator_tag`] is looked for, where the HTML is too much to
/// read: past what a platform or a clipboard tool puts in front of a fragment.
const OWN_TAG_WITHIN: usize = 1024;

/// What stands in front of every fragment this application publishes.
///
/// The character set, because a receiver that is handed bytes and no declaration may
/// assume a legacy one. The generator, because it is how a paste here recognises its own
/// copy ([`pasted`]): a declared fact that travels with the HTML, through a tool that
/// carries a clipboard between machines as well, where "this process owns the clipboard"
/// does not.
fn preamble() -> String {
    "<meta http-equiv=\"content-type\" content=\"text/html; charset=utf-8\">".to_owned()
        + &generator_tag()
}

fn generator_tag() -> String {
    format!("<meta name=\"generator\" content=\"{GENERATOR}\">")
}

/// `markdown` as the HTML to offer beside it, or `None` where it has none worth offering
/// or would cost too much to make: a copy must not be felt, and the Markdown is offered
/// either way.
pub(crate) fn copied(markdown: &str) -> Option<String> {
    html_of(markdown, |_| true)
}

/// The same for part of a line, such as a table cell's: `None` where what it says alone is
/// not what it says in its place, as `# 5` in a cell is no heading.
///
/// A cell's pipes are escaped for the row's sake, in code too, where only a row takes the
/// backslash off again.
pub(crate) fn copied_phrase(markdown: &str) -> Option<String> {
    html_of(&markdown.replace("\\|", "|"), |blocks| {
        matches!(blocks, [Block::Paragraph(_)])
    })
}

fn html_of(markdown: &str, is_usable: fn(&[Block]) -> bool) -> Option<String> {
    if markdown.trim().is_empty() || markdown.len() > MAX_COPIED_MARKDOWN_BYTES {
        return None;
    }
    let model = crate::export::doc::build_for_clipboard(markdown)?;
    if !is_usable(&model.blocks) {
        return None;
    }
    let html = crate::export::html::fragment(&model);
    (!html.trim().is_empty()).then(|| preamble() + &html)
}

/// What to do with a clipboard's HTML.
#[derive(Debug, PartialEq)]
pub(crate) enum Pasted {
    Insert(Markdown),
    /// Paste the text flavour, as if no HTML had been offered: it is this application's
    /// own copy, or it says nothing Markdown can.
    AsText,
    /// Paste the text flavour, and say why the formatting is missing.
    TooMuch,
}

/// Converted Markdown, ready to be placed in a document.
#[derive(Debug, PartialEq)]
pub(crate) struct Markdown {
    text: String,
    /// What it is made of where it is one paragraph, which belongs in the middle of a
    /// sentence as well as anywhere else, and is written to suit.
    phrase: Option<Vec<Inline>>,
}

/// Decide what the HTML flavour `bytes` becomes.
pub(crate) fn pasted(bytes: &[u8]) -> Pasted {
    if bytes.len() > MAX_CLIPBOARD_HTML_BYTES {
        return too_much(bytes);
    }
    let Some(html) = decode(bytes) else {
        log::debug!(
            "paste: {} bytes of HTML in no readable encoding",
            bytes.len()
        );
        return Pasted::AsText;
    };
    let options = Options {
        limits: Limits {
            bytes: MAX_CLIPBOARD_HTML_BYTES,
            nodes: MAX_CLIPBOARD_HTML_NODES,
            link_bytes: MAX_CLIPBOARD_LINK_BYTES,
            depth: MAX_CLIPBOARD_HTML_DEPTH,
        },
        address: None,
        keep_ids: false,
    };
    let page = match read::read(&html, &options) {
        Ok(page) => page,
        Err(stopped) => {
            log::info!(
                "paste: {} bytes of HTML not converted: {stopped:?}",
                html.len()
            );
            return match stopped {
                Stopped::CutShort => Pasted::AsText,
                Stopped::TooLarge | Stopped::TooManyNodes | Stopped::TooDeep => too_much(bytes),
            };
        }
    };
    if page.generator.as_deref() == Some(GENERATOR) {
        return Pasted::AsText;
    }
    log::debug!(
        "paste: {} bytes of HTML became {} blocks, leaving out {:?}",
        html.len(),
        page.blocks.len(),
        page.dropped
    );
    let Ok(text) = write::write(&page.blocks, MAX_CLIPBOARD_MARKDOWN_BYTES) else {
        log::info!("paste: {} bytes of HTML is too much Markdown", html.len());
        return Pasted::TooMuch;
    };
    if text.is_empty() {
        return Pasted::AsText;
    }
    let mut blocks = page.blocks;
    let phrase = match blocks.pop() {
        Some(Block::Paragraph(inlines)) if blocks.is_empty() => Some(inlines),
        _ => None,
    };
    Pasted::Insert(Markdown { text, phrase })
}

/// What becomes of HTML that is too much to read, of which `start` is at least the
/// beginning. This application's own copy is pasted as text whatever its size, so there
/// is nothing to explain.
pub(crate) fn too_much(start: &[u8]) -> Pasted {
    let tag = generator_tag();
    let start = &start[..start.len().min(OWN_TAG_WITHIN)];
    if start.windows(tag.len()).any(|at| at == tag.as_bytes()) {
        Pasted::AsText
    } else {
        Pasted::TooMuch
    }
}

/// The flavour's bytes as text. A byte-order mark decides; without one it is UTF-8, which
/// is what every platform's HTML flavour declares. Some applications on X11 offer UTF-16.
fn decode(bytes: &[u8]) -> Option<String> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| unit([c[0], c[1]])).collect();
        String::from_utf16(&units).ok()
    };
    let text = match bytes {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes)?,
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes)?,
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok()?.to_owned(),
        _ => std::str::from_utf8(bytes).ok()?.to_owned(),
    };
    Some(text.trim_end_matches('\0').to_owned())
}

impl Markdown {
    /// The text to insert between `before` and `after`, which are the document either side
    /// of the caret. Anything but a phrase is set apart by blank lines, so that it is read
    /// as the block it is; line endings are `endings`.
    pub(crate) fn placed(&self, before: &str, after: &str, endings: LineEndings) -> String {
        let mut out = String::new();
        if let Some(phrase) = &self.phrase {
            let mut written = phrase_between(before, phrase, after, Code::AsCode);
            // Outside code there is nothing for what stands around it to undo.
            if self.text.contains(['`', '$']) && !holds(before, &written, after, phrase) {
                written = phrase_between(before, phrase, after, Code::AsText);
            }
            out = written;
        } else {
            out.push_str(&"\n".repeat(blank_line_before(before)));
            out.push_str(&self.text);
            out.push_str(&"\n".repeat(blank_line_after(after)));
        }
        match endings {
            LineEndings::Crlf => out.replace('\n', "\r\n"),
            LineEndings::Lf | LineEndings::Mixed => out,
        }
    }
}

/// `phrase` written to stand between `before` and `after`: a pipe would end a cell, and a
/// line break a heading or a row.
fn phrase_between(before: &str, phrase: &[Inline], after: &str, code: Code) -> String {
    // Asked of a character there: a caret at the end of a line is past everything on it.
    let standing = annotate::standing_at(&format!("{before}x{after}"), before.len());
    let place = match standing {
        Standing::TableRow => Place::Cell,
        Standing::Heading => Place::Heading,
        Standing::Paragraph | Standing::Code => Place::Paragraph,
    };
    let beside = |c: Option<char>| c.filter(|c| !c.is_whitespace());
    let text = write::phrase(
        beside(before.chars().next_back()),
        phrase,
        beside(after.chars().next()),
        place,
        code,
    );
    let space = |joins| if joins { " " } else { "" };
    let (lead, tail) = (space(joins(before, &text)), space(joins(&text, after)));
    format!("{lead}{text}{tail}")
}

/// Whether `written`, put between `before` and `after`, is read as `phrase` and changes
/// nothing around it. A backtick or a `$` that already stands there may pair with one of
/// its own, and leave what either holds as live text.
fn holds(before: &str, written: &str, after: &str, phrase: &[Inline]) -> bool {
    let whole = format!("{before}{written}{after}");
    let range = before.len()..before.len() + written.len();
    let count = |source: &str| annotate::extract(source).annotations.len();
    let same = |a: &str, b: &str| a.split_whitespace().eq(b.split_whitespace());
    same(&annotate::code_within(&whole, &range), &code_of(phrase))
        && same(
            &annotate::code_within(&whole, &(range.end..whole.len())),
            &annotate::code_within(
                &format!("{before}{after}"),
                &(before.len()..before.len() + after.len()),
            ),
        )
        && count(&whole) == count(&format!("{before}{after}"))
}

/// What the inline code of `inlines` holds, one piece after another.
fn code_of(inlines: &[Inline]) -> String {
    let code = inlines.iter().map(|inline| match inline {
        Inline::Code { text, .. } => text.clone(),
        other => other
            .nested()
            .map(|inner| code_of(inner))
            .unwrap_or_default(),
    });
    code.collect()
}

/// Whether `text` straight after `before` would be read as something neither is: a link
/// after `!` is an image, some marks after a brace are a review annotation, two code spans
/// are one, and a backslash takes the meaning of the mark after it.
fn joins(before: &str, text: &str) -> bool {
    let backslashes = before.len() - before.trim_end_matches('\\').len();
    !backslashes.is_multiple_of(2) && text.starts_with(|c: char| c.is_ascii_punctuation())
        || before.ends_with('!') && text.starts_with('[')
        || before.ends_with('`') && text.starts_with('`')
        || before.ends_with('{') && text.starts_with(['=', '~', '+', '-', '>'])
}

/// How many line breaks make the caret stand at the start of a line with a blank one
/// above it, or at the top of the document.
fn blank_line_before(before: &str) -> usize {
    let mut lines = before.rsplit('\n').map(|line| line.trim_end_matches('\r'));
    let current = lines.next().unwrap_or_default();
    let above = lines.next();
    match (current, above) {
        ("", None) => 0,
        ("", Some(above)) => usize::from(!above.trim().is_empty()),
        // Only spaces: that line is the blank one.
        (current, _) if current.trim().is_empty() => 1,
        _ => 2,
    }
}

/// The same below the inserted text. At the end of the document nothing is owed.
fn blank_line_after(after: &str) -> usize {
    if after.trim().is_empty() {
        return 0;
    }
    let mut lines = after.split('\n');
    let current_is_blank = lines.next().is_some_and(|line| line.trim().is_empty());
    let below_is_blank = lines.next().is_some_and(|line| line.trim().is_empty());
    match (current_is_blank, below_is_blank) {
        (true, true) => 0,
        (true, false) => 1,
        (false, _) => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod roundtrip;

    use crate::limits::MAX_NEST_DEPTH;

    fn inserted(html: &str) -> Markdown {
        match pasted(html.as_bytes()) {
            Pasted::Insert(markdown) => markdown,
            other => panic!("{other:?}"),
        }
    }

    /// Spelled out, because other applications read it: without the character set, one that
    /// assumes a legacy encoding garbles every accented letter.
    #[test]
    fn a_copy_declares_its_character_set_and_its_author() {
        let html = copied("\u{e9}").expect("has HTML");
        assert_eq!(
            html,
            "<meta http-equiv=\"content-type\" content=\"text/html; charset=utf-8\">\
             <meta name=\"generator\" content=\"Scribobulate\"><p>\u{e9}</p>\n"
        );
    }

    #[test]
    fn a_copy_carries_structure_and_nothing_of_the_exports_look() {
        let html = copied("# A\n\n| b |\n| --: |\n| *c* |\n\n- [x] d").expect("has HTML");
        assert_eq!(
            html.strip_prefix(&preamble()),
            Some(
                "<h1>A</h1>\n<table>\n<thead>\n<tr><th align=\"right\">b</th></tr>\n</thead>\n\
                 <tbody>\n<tr><td align=\"right\"><em>c</em></td></tr>\n</tbody>\n</table>\n\
                 <ul>\n<li>\u{2611} d</li>\n</ul>\n"
            )
        );
    }

    #[test]
    fn a_line_break_in_a_cell_stays_in_the_cell() {
        let html = copied("| a |\n| - |\n| b<br>c |\n\nd<br>e").expect("has HTML");
        assert!(
            html.contains("<td>b<br style=\"mso-data-placement:same-cell\">c</td>"),
            "{html}"
        );
        assert!(html.contains("<p>d<br>\ne</p>"), "{html}");
    }

    #[test]
    fn a_copy_shows_the_claim_alone_and_keeps_destinations_as_written() {
        let html = copied(
            "{==a==}{>>note<<} {~~old~>new~~}{>>n<<} b{>>point<<}\n\n\
             ![c](img/d.png) ![no](file:///x.png) [e](f.md) [g](javascript:x)",
        )
        .expect("has HTML");
        assert_eq!(
            html.strip_prefix(&preamble()),
            Some(
                "<p>a <del>old</del>new b</p>\n\
                 <p><img alt=\"c\" src=\"img/d.png\"> no <a href=\"f.md\">e</a> g</p>\n"
            )
        );
    }

    #[test]
    fn a_copy_too_large_or_too_deep_offers_text_alone() {
        assert_eq!(copied(" \n"), None);
        assert!(copied(&"a ".repeat(MAX_COPIED_MARKDOWN_BYTES / 2 + 1)).is_none());
        assert!(copied(&("> ".repeat(MAX_NEST_DEPTH + 1) + "a")).is_none());
        // The parser reports a disclosure as a tag, not as a container. One left unclosed
        // is an ordinary line and nests nothing.
        let disclosures =
            |n: usize| "<details>\n\n".repeat(n) + "a\n\n" + &"</details>\n\n".repeat(n);
        assert!(copied(&disclosures(5_000)).is_none());
        assert!(copied(&disclosures(10)).is_some());
        assert!(copied(&("> ".repeat(MAX_NEST_DEPTH - 2) + "a")).is_some());
    }

    #[test]
    fn our_own_copy_is_pasted_as_its_text() {
        let html = copied("**a**").expect("has HTML");
        assert_eq!(pasted(html.as_bytes()), Pasted::AsText);
        // As a tool that wraps what it forwards would deliver it.
        let wrapped = format!("<html><head></head><body>{html}</body></html>");
        assert_eq!(pasted(wrapped.as_bytes()), Pasted::AsText);
    }

    /// Its text is pasted either way, so saying it was too much would be false.
    #[test]
    fn our_own_large_copy_is_not_reported_as_too_much() {
        let html = copied(&"a\n\n".repeat(MAX_CLIPBOARD_HTML_NODES / 2)).expect("has HTML");
        assert_eq!(pasted(html.as_bytes()), Pasted::AsText);
        let larger = html.clone() + &"a".repeat(MAX_CLIPBOARD_HTML_BYTES);
        assert_eq!(pasted(larger.as_bytes()), Pasted::AsText);
        let other = html.replace(GENERATOR, "Another");
        assert_eq!(pasted(other.as_bytes()), Pasted::TooMuch);
    }

    #[test]
    fn nesting_that_multiplies_is_too_much() {
        let html = "<blockquote>".repeat(100) + &"<p>a".repeat(60_000);
        assert_eq!(pasted(html.as_bytes()), Pasted::TooMuch);
    }

    #[test]
    fn a_cell_is_offered_as_a_phrase_or_as_its_text() {
        let html = copied_phrase("**a**").expect("has HTML");
        assert!(html.ends_with("<p><strong>a</strong></p>\n"), "{html}");
        let code = copied_phrase("`a\\|b`").expect("has HTML");
        assert!(code.ends_with("<p><code>a|b</code></p>\n"), "{code}");
        for block in ["# 5", "- a", "1. a", "> a"] {
            assert_eq!(copied_phrase(block), None, "{block}");
        }
    }

    /// Text that is to go must not be copied as text that stays.
    #[test]
    fn every_part_of_a_deletion_is_struck_and_nothing_else() {
        for (md, expected) in [
            (
                "{--a **b** c--} d",
                "<p><del>a </del><strong><del>b</del></strong><del> c</del> d</p>\n",
            ),
            (
                "{--a ^b^ c--} d",
                "<p><del>a </del><sup><del>b</del></sup><del> c</del> d</p>\n",
            ),
            ("{--z--}{--w--}", "<p><del>z</del><del>w</del></p>\n"),
            ("{~~old~>new~~} t", "<p><del>old</del>new t</p>\n"),
            (
                "**a {--b--} c**",
                "<p><strong>a <del>b</del> c</strong></p>\n",
            ),
            (
                "[l {--k--}](u) `m`",
                "<p><a href=\"u\">l <del>k</del></a> <code>m</code></p>\n",
            ),
            (
                "| {--h--} | i |\n| - | - |\n| j | é{--k--} |",
                "<table>\n<thead>\n<tr><th><del>h</del></th><th>i</th></tr>\n</thead>\n\
                 <tbody>\n<tr><td>j</td><td>é<del>k</del></td></tr>\n</tbody>\n</table>\n",
            ),
        ] {
            let html = copied(md).expect("has HTML");
            assert_eq!(html.strip_prefix(&preamble()), Some(expected), "{md}");
        }
    }

    /// Each deletion reads its run of text again, on a keystroke.
    #[test]
    fn a_copy_whose_deletions_cost_too_much_offers_text_alone() {
        use crate::limits::MAX_COPIED_DELETION_READS;
        // As text, each is its letter and a space.
        let too_many = MAX_COPIED_DELETION_READS.isqrt();
        assert!(copied(&"{--a--} ".repeat(too_many)).is_none());
        assert!(copied(&"{--a--} ".repeat(too_many / 2)).is_some());
        // In paragraphs of their own there is little to read.
        assert!(copied(&"{--a--}\n\n".repeat(too_many)).is_some());
        // One may cover any number of formatted runs, which are marked in one walk.
        // Counted, not timed: a walk per run would look at the runs times themselves.
        const PER_BYTE: usize = 4;
        let md = format!("{{--{}--}} z", "*a* ".repeat(20_000));
        let (html, _) = htmlmark::work::within(PER_BYTE * md.len(), || copied(&md));
        assert!(html.is_some());
        // What is not shown costs nothing, so it is not counted.
        assert!(copied(&"{==a==}{>>b<<} ".repeat(too_many)).is_some());
    }

    #[test]
    fn a_phrase_does_not_become_part_of_what_stands_before_it() {
        let link = inserted("<a href='b.md'>a</a>");
        assert_eq!(link.placed("x!", "", LineEndings::Lf), " [a](b.md)");
        assert_eq!(link.placed("x", "", LineEndings::Lf), "[a](b.md)");
        let marked = inserted("<mark>a</mark>");
        assert_eq!(marked.placed("{", "}", LineEndings::Lf), " ==a==");
        let exclaimed = inserted("a!");
        assert_eq!(exclaimed.placed("", "[b](c)", LineEndings::Lf), "a! ");
    }

    #[test]
    fn html_that_says_nothing_is_pasted_as_text() {
        assert_eq!(pasted(b"<div><br></div>"), Pasted::AsText);
        assert_eq!(pasted(b"\xff\xff\xff"), Pasted::AsText);
        assert_eq!(pasted(b"<p>a</p><b"), Pasted::AsText);
    }

    #[test]
    fn html_past_a_limit_says_so() {
        let large = vec![b'a'; MAX_CLIPBOARD_HTML_BYTES + 1];
        assert_eq!(pasted(&large), Pasted::TooMuch);
        let deep = "<div>".repeat(MAX_CLIPBOARD_HTML_DEPTH + 1) + "a";
        assert_eq!(pasted(deep.as_bytes()), Pasted::TooMuch);
    }

    /// The depth limit exists for the stack, so it is proved against the smallest the
    /// application runs on (Windows gives a main thread 1 MiB). Mutation: multiply the
    /// limit by 16 and this aborts.
    #[test]
    fn html_at_the_depth_limit_fits_a_small_stack() {
        const STACK: usize = 1024 * 1024;
        let shapes = [
            "<blockquote>",
            "<ul><li>",
            "<details>",
            "<table><tr><td>",
            "<b><div>",
            "<table><tr><td><pre><b><b><b>",
        ];
        for shape in shapes {
            let per_repeat = shape.matches('<').count();
            let html = shape.repeat(MAX_CLIPBOARD_HTML_DEPTH / per_repeat) + "a";
            let read = std::thread::Builder::new()
                .stack_size(STACK)
                .spawn(move || matches!(pasted(html.as_bytes()), Pasted::Insert(_)))
                .expect("a thread")
                .join();
            assert!(matches!(read, Ok(true)), "{shape}");
        }
    }

    #[test]
    fn an_encoding_is_read_by_its_mark() {
        let html = "<b>é</b>";
        let wide = |mark: [u8; 2], unit: fn(u16) -> [u8; 2]| {
            let mut bytes = mark.to_vec();
            bytes.extend(html.encode_utf16().flat_map(unit));
            bytes
        };
        for bytes in [
            wide([0xFF, 0xFE], u16::to_le_bytes),
            wide([0xFE, 0xFF], u16::to_be_bytes),
            [&[0xEF, 0xBB, 0xBF], html.as_bytes()].concat(),
        ] {
            assert!(matches!(pasted(&bytes), Pasted::Insert(m) if m.text == "**é**"));
        }
    }

    #[test]
    fn a_phrase_is_written_for_the_line_it_lands_on() {
        let table = "| h |\n| - |\n| x";
        for (html, before, after, expected) in [
            ("a | b", table, " |\n| z |", "a \\| b"),
            ("a<br>b", table, " |\n| z |", "a <br>b"),
            // No table, whatever the line looks like.
            ("a | b", "x | y", "", "a | b"),
            ("a<br>b", "# T", "\ny", "a b"),
            ("a<br>b", "x", "", "a\\\nb"),
            // Marks are read as marks only beside the right characters.
            ("<b>Note:</b>", "", "foo", "Note:"),
            ("<b>Note:</b>", "", " foo", "**Note:**"),
            ("<b>\"x\"</b>", "foo", "", "\"x\""),
            ("<i>x</i>", "*", "", "x"),
        ] {
            let placed = inserted(html).placed(before, after, LineEndings::Lf);
            assert_eq!(placed, expected, "{before:?} | {after:?}");
        }
    }

    /// What already stands around the caret can pair with a mark of pasted code, and what
    /// the page showed as code would then be live.
    #[test]
    fn pasted_code_stays_inert_whatever_stands_around_it() {
        let table = "| h |\n| - |\n";
        let quoted = "> | h |\n> | - |\n> | ";
        let hostile = "<code>a$ | {&gt;&gt;c&lt;&lt;} {--d--} [e](https://x.example)</code>";
        let under = format!("{table}| ");
        for (before, after) in [
            ("costs $5 and ", ""),
            ("costs $", " more $"),
            (under.as_str(), ""),
            (table, ""),
            (quoted, " |"),
            ("C:\\", ""),
            ("it`s ", ""),
            ("a ", " it`s"),
            ("`a`", "`b`"),
            ("> # ", ""),
        ] {
            let written = inserted(hostile).placed(before, after, LineEndings::Lf);
            let whole = format!("{before}{written}{after}");
            assert!(annotate::extract(&whole).annotations.is_empty(), "{whole}");
            let read = crate::export::doc::build_for_clipboard(&whole).expect("shallow");
            assert!(!format!("{:?}", read.blocks).contains("href"), "{whole}");
        }
        // A `$` that arrives does it to code that is there.
        let written = inserted("US$").placed("", "`a$ {>>b<<}`", LineEndings::Lf);
        assert_eq!(written, "US\\$");
        // Where nothing threatens it, it is code.
        let code = inserted("<code>cat x | wc</code>");
        assert_eq!(code.placed("run ", " now", LineEndings::Lf), "`cat x | wc`");
        assert_eq!(code.placed(&under, "", LineEndings::Lf), "`cat x \\| wc`");
        assert_eq!(
            code.placed("costs $5: ", "", LineEndings::Lf),
            "`cat x | wc`"
        );
        // Nor does a line break leave a quoted heading.
        let broken = inserted("a<br>b").placed("> # ", "", LineEndings::Lf);
        assert_eq!(broken, "a b");
    }

    /// What other applications put on a clipboard, and pages written to be awkward. Each is
    /// beside the Markdown it becomes, and, where the source offered text as well, that text.
    #[test]
    fn every_fixture_becomes_its_markdown_and_loses_no_word() {
        let words = |text: &str| -> Vec<String> {
            let is_mark = |c: char| matches!(c, '*' | '~' | '^' | '=' | '`' | '\\');
            text.replace(is_mark, "")
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| word.chars().any(char::is_alphabetic))
                .map(str::to_owned)
                .collect()
        };
        let folder =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/htmlclip");
        let mut read = 0;
        for entry in std::fs::read_dir(&folder).expect("checked in") {
            let path = entry.expect("readable").path();
            let Some(kind) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !matches!(kind, "html" | "cfhtml") {
                continue;
            }
            let bytes = std::fs::read(&path).expect("readable");
            let html = match kind {
                "cfhtml" => cfhtml::decode(&bytes).expect("a whole header"),
                _ => &bytes,
            };
            let Pasted::Insert(markdown) = pasted(html) else {
                panic!("{path:?} was not converted");
            };
            let expected = std::fs::read_to_string(path.with_extension("md")).expect("its result");
            assert_eq!(markdown.text + "\n", expected, "{path:?}");
            // The source's own text is a witness that owes nothing to this reader.
            if let Ok(text) = std::fs::read_to_string(path.with_extension("txt")) {
                let written = words(&expected);
                let mut rest = written.iter();
                for word in words(&text) {
                    assert!(rest.any(|w| *w == word), "{path:?} lost {word:?}");
                }
            }
            read += 1;
        }
        assert!(read >= 15, "only {read} fixtures were found");
    }

    #[test]
    fn a_phrase_joins_the_sentence_and_a_block_stands_apart() {
        let phrase = inserted("<b>a</b>");
        assert_eq!(phrase.placed("x ", " y", LineEndings::Lf), "**a**");
        let block = inserted("<ul><li>a</li></ul>");
        for (before, after, expected) in [
            ("", "", "- a"),
            ("x", "y", "\n\n- a\n\n"),
            ("x\n", "\ny", "\n- a\n"),
            ("x\n\n", "\n\ny", "- a"),
            ("x\n\n  ", "", "\n- a"),
            ("x", "\n", "\n\n- a"),
            ("x\r\n\r\n", "\r\n\r\ny", "- a"),
        ] {
            let placed = block.placed(before, after, LineEndings::Lf);
            assert_eq!(placed, expected, "{before:?} | {after:?}");
        }
        assert_eq!(
            block.placed("x\r\n", "", LineEndings::Crlf),
            "\r\n- a",
            "line endings are the document's"
        );
    }
}

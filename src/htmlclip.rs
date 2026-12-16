//! The clipboard's HTML policy: what a copy offers beside its Markdown, and what a paste
//! makes of the HTML another application offers. Display-free; `crate::clipboard` does the
//! reading and writing.
//!
//! **The declared flavour is honoured and the content is never examined to guess another.**
//! A clipboard that offers HTML is read as HTML; one that offers only text is pasted as
//! that text, whatever it looks like.

pub(crate) mod cfhtml;

use crate::export::Block;
use crate::htmlread::{self, Limits, Options, Stopped};
use crate::limits::{
    MAX_CLIPBOARD_HTML_BYTES, MAX_CLIPBOARD_HTML_DEPTH, MAX_CLIPBOARD_HTML_NODES,
    MAX_COPIED_MARKDOWN_BYTES,
};
use crate::winstate::statusbar::LineEndings;

/// Who wrote the HTML, as it declares it.
const GENERATOR: &str = "Scribobulate";

/// What stands in front of every fragment this application publishes.
///
/// The character set, because a receiver that is handed bytes and no declaration may
/// assume a legacy one. The generator, because it is how a paste here recognises its own
/// copy ([`pasted`]): a declared fact that travels with the HTML, through a tool that
/// carries a clipboard between machines as well, where "this process owns the clipboard"
/// does not.
fn preamble() -> String {
    format!(
        "<meta http-equiv=\"content-type\" content=\"text/html; charset=utf-8\">\
         <meta name=\"generator\" content=\"{GENERATOR}\">"
    )
}

/// `markdown` as the HTML to offer beside it, or `None` where it has none worth offering
/// or would cost too much to make: a copy must not be felt, and the Markdown is offered
/// either way.
pub(crate) fn copied(markdown: &str) -> Option<String> {
    if markdown.trim().is_empty() || markdown.len() > MAX_COPIED_MARKDOWN_BYTES {
        return None;
    }
    let model = crate::export::doc::build_for_clipboard(markdown)?;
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
    /// One paragraph, so it belongs in the middle of a sentence as well as anywhere else.
    is_phrase: bool,
}

/// Decide what the HTML flavour `bytes` becomes.
pub(crate) fn pasted(bytes: &[u8]) -> Pasted {
    if bytes.len() > MAX_CLIPBOARD_HTML_BYTES {
        return Pasted::TooMuch;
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
            depth: MAX_CLIPBOARD_HTML_DEPTH,
        },
        keep_ids: false,
    };
    let page = match htmlread::read(&html, &options) {
        Ok(page) => page,
        Err(stopped) => {
            log::info!(
                "paste: {} bytes of HTML not converted: {stopped:?}",
                html.len()
            );
            return match stopped {
                Stopped::CutShort => Pasted::AsText,
                Stopped::TooLarge | Stopped::TooManyNodes | Stopped::TooDeep => Pasted::TooMuch,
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
    let text = crate::mdwrite::write(&page.blocks);
    if text.is_empty() {
        return Pasted::AsText;
    }
    Pasted::Insert(Markdown {
        text,
        is_phrase: matches!(page.blocks.as_slice(), [Block::Paragraph(_)]),
    })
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
        if !self.is_phrase {
            out.push_str(&"\n".repeat(blank_line_before(before)));
        }
        out.push_str(&self.text);
        if !self.is_phrase {
            out.push_str(&"\n".repeat(blank_line_after(after)));
        }
        match endings {
            LineEndings::Crlf => out.replace('\n', "\r\n"),
            LineEndings::Lf | LineEndings::Mixed => out,
        }
    }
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
    use crate::limits::MAX_NEST_DEPTH;

    fn inserted(html: &str) -> Markdown {
        match pasted(html.as_bytes()) {
            Pasted::Insert(markdown) => markdown,
            other => panic!("{other:?}"),
        }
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

    /// The depth limit exists for the stack, so it is proved against one smaller than any
    /// the application runs on (Windows gives a main thread 1 MiB). Mutation: multiply the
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
    fn utf_16_is_read_by_its_mark() {
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend("<b>é</b>".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(
            pasted(&bytes),
            Pasted::Insert(Markdown {
                text: "**é**".to_owned(),
                is_phrase: true
            })
        );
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

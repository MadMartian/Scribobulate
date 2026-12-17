//! File ▸ Import ▸ HTML, as far as it can be decided without a display: an HTML file's
//! bytes in, Markdown out. `window::import` does the choosing and shows the result, and
//! [`crate::docio`] the reading; the conversion itself is `htmlmark`'s.
//!
//! **The file is untrusted.** Nothing it names is fetched and none of it is logged.

use crate::limits::{
    IMPORT_STACK_BYTES, MAX_CLIPBOARD_LINK_BYTES, MAX_DOCUMENT_BYTES, MAX_IMPORT_HTML_DEPTH,
    MAX_IMPORT_HTML_NODES,
};
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1252};
use htmlmark::read::{self, Limits, Options, Stopped};
use htmlmark::write;
use std::path::Path;

/// How far into the file its `<meta>` encoding declaration is looked for, which is how far
/// the HTML standard asks an author to put it and a browser to look.
const DECLARED_WITHIN: usize = 1024;

/// Why a file that could be read was not imported. Worded for the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    NotText,
    TooMuch,
    CutShort,
    Empty,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refusal::NotText => "it is not an HTML file.",
            Refusal::TooMuch => "it is too large or too complex to convert.",
            Refusal::CutShort => "it ends in the middle of a tag, so part of it is missing.",
            Refusal::Empty => "it holds nothing that Markdown can show.",
        })
    }
}

/// An HTML file's `bytes` as Markdown.
///
/// Runs on a thread of its own, because the reader and the writer recurse once per nested
/// element and the caller's pool gives its threads a stack this application does not
/// choose (512 KiB on macOS).
pub(crate) fn convert(bytes: Vec<u8>) -> std::io::Result<Result<String, Refusal>> {
    let worker = std::thread::Builder::new()
        .name("html-import".into())
        .stack_size(IMPORT_STACK_BYTES)
        .spawn(move || markdown_of(&bytes))?;
    match worker.join() {
        Ok(markdown) => Ok(markdown),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

fn markdown_of(bytes: &[u8]) -> Result<String, Refusal> {
    // `decode` drops a byte-order mark, and lets one overrule what the page declares.
    let (html, encoding, _) = encoding_of(bytes).decode(bytes);
    if html.contains('\0') {
        return Err(Refusal::NotText);
    }
    let options = Options {
        limits: Limits {
            // Already capped on the way in, and decoding may lengthen it.
            bytes: usize::MAX,
            nodes: MAX_IMPORT_HTML_NODES,
            link_bytes: MAX_CLIPBOARD_LINK_BYTES,
            depth: MAX_IMPORT_HTML_DEPTH,
        },
        keep_ids: true,
    };
    let page = read::read(&html, &options).map_err(|stopped| {
        log::info!("import: {} bytes not converted: {stopped:?}", bytes.len());
        match stopped {
            Stopped::CutShort => Refusal::CutShort,
            Stopped::TooLarge | Stopped::TooManyNodes | Stopped::TooDeep => Refusal::TooMuch,
        }
    })?;
    let limit = usize::try_from(MAX_DOCUMENT_BYTES).unwrap_or(usize::MAX);
    let mut markdown = write::write(&page.blocks, limit).map_err(|_| Refusal::TooMuch)?;
    log::debug!(
        "import: {} bytes of {} became {} bytes of Markdown, leaving out {:?}",
        bytes.len(),
        encoding.name(),
        markdown.len(),
        page.dropped
    );
    if markdown.trim().is_empty() {
        return Err(Refusal::Empty);
    }
    // It is to be a file, not a piece of one.
    if !markdown.ends_with('\n') {
        markdown.push('\n');
    }
    Ok(markdown)
}

/// The encoding to read `bytes` in where no byte-order mark settles it: the one the page
/// declares, else UTF-8 if it is that, else what a browser assumes of a Western page.
fn encoding_of(bytes: &[u8]) -> &'static Encoding {
    declared_encoding(bytes).unwrap_or_else(|| {
        if std::str::from_utf8(bytes).is_ok() {
            UTF_8
        } else {
            WINDOWS_1252
        }
    })
}

/// What a `<meta charset="…">` or `<meta … content="text/html; charset=…">` names.
fn declared_encoding(bytes: &[u8]) -> Option<&'static Encoding> {
    let head = bytes[..bytes.len().min(DECLARED_WITHIN)].to_ascii_lowercase();
    // One `char` per byte: the declaration is ASCII whatever surrounds it.
    let mut rest: &str = &head.iter().map(|&b| char::from(b)).collect::<String>();
    while let Some(at) = rest
        .find("<!--")
        .into_iter()
        .chain(rest.find("<meta"))
        .min()
    {
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = &comment[comment.find("-->")?..];
            continue;
        }
        let end = rest.find('>')?;
        let named = rest[..end]
            .split_once("charset")
            .and_then(|(_, after)| after.trim_start().strip_prefix('='))
            .map(|value| value.trim_start().trim_start_matches(['"', '\'']))
            .and_then(|value| {
                value
                    .split(|c: char| c.is_whitespace() || "\"';/".contains(c))
                    .next()
            })
            .and_then(|label| Encoding::for_label(label.as_bytes()));
        match named {
            // The declaration was read as single bytes, so it cannot be true.
            Some(wide) if wide == UTF_16LE || wide == UTF_16BE => return Some(UTF_8),
            Some(encoding) => return Some(encoding),
            None => rest = &rest[end..],
        }
    }
    None
}

/// The name to propose when the document imported from `html` is first saved.
pub(crate) fn suggested_name(html: &Path) -> Option<String> {
    let stem = html.file_stem()?.to_string_lossy();
    let name = if Path::new(stem.as_ref())
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
    {
        stem.into_owned()
    } else {
        format!("{stem}.md")
    };
    crate::docio::rename::is_valid_filename(&name).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn imported(html: impl AsRef<[u8]>) -> Result<String, Refusal> {
        convert(html.as_ref().to_vec()).expect("a thread")
    }

    #[test]
    fn a_whole_page_becomes_its_content() {
        let page = "<!DOCTYPE html>\n<html><head><title>T</title><style>p{}</style>\
                    <script>x()</script></head><body><h1>A &amp; B</h1>\
                    <p>One <b>two</b> <a href=\"c.html\">c</a> \
                    <a href=\"javascript:x\">d</a></p><img src=\"img/e.png\" alt=\"e\">\
                    <table><tr><th>f</th></tr><tr><td>g</td></tr></table></body></html>\n";
        assert_eq!(
            imported(page).as_deref(),
            Ok(
                "# A & B\n\nOne **two** [c](c.html) d\n\n![e](img/e.png)\n\n\
                | f |\n| --- |\n| g |\n"
            )
        );
    }

    #[test]
    fn the_encoding_is_the_mark_then_the_declaration_then_a_guess() {
        let wide: Vec<u8> = "\u{feff}<p>\u{e9}</p>"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let cases: [(&[u8], &str); 9] = [
            (&wide, "\u{e9}"),
            (b"\xEF\xBB\xBF<meta charset=windows-1252>\xC3\xA9", "\u{e9}"),
            ("<p>\u{e9}</p>".as_bytes(), "\u{e9}"),
            (b"<p>\xE9</p>", "\u{e9}"),
            (b"<META CHARSET='Shift_JIS'><p>\x82\xA0</p>", "\u{3042}"),
            (
                b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=ISO-8859-2\"><p>\xB1</p>",
                "\u{105}",
            ),
            (b"<!-- <meta charset=shift_jis> --><p>\xE9</p>", "\u{e9}"),
            (b"<meta name=a><meta charset=\"koi8-r\"><p>\xC1</p>", "\u{430}"),
            ("<meta charset=utf-16><p>\u{e9}</p>".as_bytes(), "\u{e9}"),
        ];
        for (bytes, text) in cases {
            assert_eq!(
                imported(bytes).as_deref().map(str::trim),
                Ok(text),
                "{:?}",
                String::from_utf8_lossy(bytes)
            );
        }
    }

    #[test]
    fn what_cannot_be_imported_says_why() {
        assert_eq!(imported(b"\x7FELF\0\0\x01"), Err(Refusal::NotText));
        assert_eq!(imported(""), Err(Refusal::Empty));
        assert_eq!(
            imported("<html><script>x()</script></html>"),
            Err(Refusal::Empty)
        );
        assert_eq!(imported("<p>a</p><a href=\"b"), Err(Refusal::CutShort));
        let deep = "<div>".repeat(MAX_IMPORT_HTML_DEPTH + 1) + "a";
        assert_eq!(imported(deep), Err(Refusal::TooMuch));
    }

    /// The stack [`convert`] asks for holds the deepest page it admits, unoptimised.
    #[test]
    fn the_deepest_page_fits_the_stack() {
        for shape in [
            "<blockquote>",
            "<ul><li>",
            "<details>",
            "<table><tr><td>",
            "<b><div>",
            "<table><tr><td><pre><b><b><b>",
        ] {
            let html = shape.repeat(MAX_IMPORT_HTML_DEPTH / shape.matches('<').count()) + "a";
            assert!(imported(html).is_ok(), "{shape}");
        }
    }

    #[test]
    fn the_first_save_proposes_the_pages_own_name() {
        let name = |path: &str| suggested_name(Path::new(path));
        assert_eq!(name("/a/page.html").as_deref(), Some("page.md"));
        assert_eq!(name("/a/v1.2.htm").as_deref(), Some("v1.2.md"));
        assert_eq!(name("/a/page.md.html").as_deref(), Some("page.md"));
        assert_eq!(name("/"), None);
    }
}

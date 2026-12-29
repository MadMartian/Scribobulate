//! File ▸ Import, as far as it can be decided without a display: the bytes of an HTML
//! file, or of whatever a web address answered with, in; Markdown out. `window::import`
//! does the asking and shows the result, [`crate::docio`] the reading, and
//! [`crate::fetch`] the downloading; the conversion itself is `htmlmark`'s.
//!
//! **What is imported is untrusted.** Nothing it names is fetched and none of it is
//! logged, nor the address it came from, which may hold a secret: its host is.

mod whole;

use crate::fetch::{FetchError, FetchedDocument};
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
    /// What an address answered with is something else.
    WrongKind,
    NotText,
    TooMuch,
    CutShort,
    Empty,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refusal::WrongKind => "that address holds neither Markdown nor a web page.",
            Refusal::NotText => "it is not text.",
            Refusal::TooMuch => "it is too large or too complex to import.",
            Refusal::CutShort => "it ends in the middle of a tag, so part of it is missing.",
            Refusal::Empty => "it holds nothing that Markdown can show.",
        })
    }
}

/// An HTML file's `bytes` as Markdown.
pub(crate) fn convert(bytes: Vec<u8>) -> std::io::Result<Result<String, Refusal>> {
    on_a_deep_stack(move || markdown_of(&bytes, None, None))
}

/// What an address answered with, as Markdown: converted if it is HTML, and otherwise as it
/// is but for its links, which [`whole`] completes.
pub(crate) fn fetched(document: FetchedDocument) -> std::io::Result<Result<String, Refusal>> {
    let Some(kind) = kind_of(&document) else {
        return Ok(Err(Refusal::WrongKind));
    };
    let charset = document.content_type.as_deref().and_then(charset_of);
    match kind {
        Kind::Markdown => Ok(as_it_is(&document.bytes, charset).and_then(|text| {
            let limit = usize::try_from(MAX_DOCUMENT_BYTES).unwrap_or(usize::MAX);
            whole::whole_links(&text, &document.address, limit).ok_or(Refusal::TooMuch)
        })),
        Kind::Html => {
            on_a_deep_stack(move || markdown_of(&document.bytes, charset, Some(&document.address)))
        }
    }
}

/// Run `f` on a thread of its own and wait for it.
///
/// The reader and the writer recurse once per nested element, and the pool this is called
/// on gives its threads a stack this application does not choose (512 KiB on macOS).
fn on_a_deep_stack<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<T> {
    let worker = std::thread::Builder::new()
        .name("import".into())
        .stack_size(IMPORT_STACK_BYTES)
        .spawn(f)?;
    match worker.join() {
        Ok(result) => Ok(result),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Markdown,
    Html,
}

const HTML_EXTENSIONS: [&str; 3] = [".html", ".htm", ".xhtml"];
const MARKDOWN_EXTENSIONS: [&str; 2] = [".md", ".markdown"];

/// What the server says it sent. Where it says only "text", or nothing, the name decides,
/// as raw Markdown is mostly served as plain text.
fn kind_of(document: &FetchedDocument) -> Option<Kind> {
    let declared = document.content_type.as_deref().unwrap_or_default();
    let declared = declared.split(';').next().unwrap_or_default().trim();
    let is_text = match declared.to_ascii_lowercase().as_str() {
        "text/html" | "application/xhtml+xml" => return Some(Kind::Html),
        "text/markdown" | "text/x-markdown" => return Some(Kind::Markdown),
        "text/plain" => true,
        "" | "application/octet-stream" => false,
        _ => return None,
    };
    let path = path_of(&document.address).to_ascii_lowercase();
    let is_named = |extensions: &[&str]| extensions.iter().any(|ext| path.ends_with(ext));
    let start = &document.bytes[..document.bytes.len().min(DECLARED_WITHIN)];
    let start = start.trim_ascii_start().to_ascii_lowercase();
    if is_named(&HTML_EXTENSIONS) {
        Some(Kind::Html)
    } else if is_named(&MARKDOWN_EXTENSIONS) || is_text {
        Some(Kind::Markdown)
    } else if start.starts_with(b"<!doctype html") || start.starts_with(b"<html") {
        Some(Kind::Html)
    } else {
        None
    }
}

/// The encoding a `Content-Type` header names.
fn charset_of(content_type: &str) -> Option<&'static Encoding> {
    content_type.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        let is_charset = name.trim().eq_ignore_ascii_case("charset");
        let label = value.trim().trim_matches('"');
        Encoding::for_label(label.as_bytes()).filter(|_| is_charset)
    })
}

/// Markdown, which needs only to be text.
fn as_it_is(bytes: &[u8], charset: Option<&'static Encoding>) -> Result<String, Refusal> {
    let (text, ..) = charset.unwrap_or_else(|| guessed(bytes)).decode(bytes);
    if text.contains('\0') {
        return Err(Refusal::NotText);
    }
    if text.trim().is_empty() {
        return Err(Refusal::Empty);
    }
    Ok(crate::lineendings::normalize_lone_cr(&text).into_owned())
}

/// HTML, in the encoding `charset` if its server named one, from the web `address` if it
/// has one.
fn markdown_of(
    bytes: &[u8],
    charset: Option<&'static Encoding>,
    address: Option<&str>,
) -> Result<String, Refusal> {
    // `decode` drops a byte-order mark, and lets one overrule what anything declares.
    let encoding = charset
        .or_else(|| declared_encoding(bytes))
        .unwrap_or_else(|| guessed(bytes));
    let (html, encoding, _) = encoding.decode(bytes);
    if html.contains('\0') {
        return Err(Refusal::NotText);
    }
    let limit = usize::try_from(MAX_DOCUMENT_BYTES).unwrap_or(usize::MAX);
    let options = Options {
        limits: Limits {
            bytes: limit,
            nodes: MAX_IMPORT_HTML_NODES,
            link_bytes: MAX_CLIPBOARD_LINK_BYTES,
            depth: MAX_IMPORT_HTML_DEPTH,
        },
        address,
        keep_ids: true,
    };
    let page = read::read(&html, &options).map_err(|stopped| {
        log::info!("import: {} bytes not converted: {stopped:?}", bytes.len());
        match stopped {
            Stopped::CutShort => Refusal::CutShort,
            Stopped::TooLarge | Stopped::TooManyNodes | Stopped::TooDeep => Refusal::TooMuch,
        }
    })?;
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

/// The encoding of `bytes` that say nothing of it: UTF-8 if they are that, else what a
/// browser assumes of a Western page.
fn guessed(bytes: &[u8]) -> &'static Encoding {
    if std::str::from_utf8(bytes).is_ok() {
        UTF_8
    } else {
        WINDOWS_1252
    }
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

/// What the reader `typed` as a whole web address, or why it is not one. The scheme may be
/// left off, as in a browser.
pub(crate) fn address_of(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("Enter the address of a web page or a Markdown file.".into());
    }
    let (scheme, rest) = match typed.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => ("https".to_owned(), typed),
    };
    if !matches!(scheme.as_str(), "http" | "https") {
        return Err("Only http and https addresses can be imported.".into());
    }
    let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let name = host.split(':').next().unwrap_or_default();
    let is_host = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c));
    // Without a scheme, only what could not be a word or another kind of address.
    let is_likely = typed.contains("://") || name.contains('.') || name == "localhost";
    if !is_host || !is_likely {
        return Err("That is not a web address.".into());
    }
    let mut address = format!("{scheme}://{host}");
    if !path.starts_with('/') {
        address.push('/');
    }
    for c in path.chars() {
        if c.is_ascii_graphic() {
            address.push(c);
        } else {
            for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                address.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    Ok(address)
}

/// `address` from its path on, with no query or fragment.
fn path_of(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    rest.find('/').map_or("", |at| &rest[at..])
}

/// The host of `address`, which is as much of it as may be logged.
pub(crate) fn host_of(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())]
}

/// The name to propose when the document imported from `address` is first saved: its last
/// part's, or the site's.
pub(crate) fn suggested_name_at(address: &str) -> Option<String> {
    let last = path_of(address).rsplit('/').find(|part| !part.is_empty());
    let last = last.unwrap_or_else(|| host_of(address));
    let decoded = percent_decoded(last)?;
    let lower = decoded.to_ascii_lowercase();
    let extension = HTML_EXTENSIONS
        .iter()
        .chain(&MARKDOWN_EXTENSIONS)
        .find(|ext| lower.ends_with(*ext));
    let stem = &decoded[..decoded.len() - extension.map_or(0, |ext| ext.len())];
    let name = format!("{stem}.md");
    let is_usable = !stem.is_empty() && crate::docio::rename::is_valid_filename(&name);
    is_usable.then_some(name)
}

/// `None` where it does not decode to text.
fn percent_decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let hex = |b: &u8| char::from(*b).to_digit(16);
        let pair = after.first().and_then(hex).zip(after.get(1).and_then(hex));
        match pair.filter(|_| first == b'%') {
            Some((high, low)) => {
                bytes.push(u8::try_from(high * 16 + low).ok()?);
                rest = &after[2..];
            }
            None => {
                bytes.push(first);
                rest = after;
            }
        }
    }
    String::from_utf8(bytes).ok()
}

/// Why nothing was downloaded, for the reader.
pub(crate) fn describe_fetch_error(error: &FetchError) -> String {
    match error {
        FetchError::UnsupportedScheme => "only http and https addresses can be imported.".into(),
        FetchError::Certificate(_) => "the site's security certificate was not accepted.".into(),
        FetchError::Status(404 | 410) => "there is no page at that address.".into(),
        FetchError::Status(401 | 403) => "that page is not public.".into(),
        FetchError::Status(code) => format!("the site answered with error {code}."),
        FetchError::TooLarge => Refusal::TooMuch.to_string(),
        FetchError::Transport(_) => {
            "the site could not be reached, or took too long to answer.".into()
        }
    }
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

    fn document(content_type: &str, address: &str, body: &[u8]) -> FetchedDocument {
        FetchedDocument {
            bytes: body.to_vec(),
            content_type: (!content_type.is_empty()).then(|| content_type.to_owned()),
            address: address.to_owned(),
        }
    }

    #[test]
    fn what_an_address_answers_with_is_told_by_its_type_then_its_name() {
        use Kind::{Html, Markdown};
        for (content_type, path, body, kind) in [
            ("text/html; charset=utf-8", "/a", "", Some(Html)),
            ("TEXT/HTML", "/a.md", "", Some(Html)),
            ("application/xhtml+xml", "/a", "", Some(Html)),
            ("text/markdown", "/a.html", "", Some(Markdown)),
            ("text/plain", "/README.md", "", Some(Markdown)),
            ("text/plain", "/README", "", Some(Markdown)),
            ("text/plain", "/a.html?b=c.md", "", Some(Html)),
            ("", "/a.MD?b", "", Some(Markdown)),
            ("", "/a", " <!DOCTYPE HTML><p>", Some(Html)),
            ("application/octet-stream", "/a", "MZ", None),
            ("application/pdf", "/a.md", "", None),
            ("image/png", "/a", "", None),
        ] {
            let address = format!("https://a.example{path}");
            let told = kind_of(&document(content_type, &address, body.as_bytes()));
            assert_eq!(told, kind, "{content_type} {path}");
        }
    }

    #[test]
    fn a_fetched_document_becomes_markdown() {
        let address = "https://a.example/docs/b";
        let import = |kind, body: &[u8]| fetched(document(kind, address, body)).expect("a thread");
        let html = b"<p><a href=c>\xB1</a></p>";
        assert_eq!(
            import("text/html; charset=\"iso-8859-2\"", html).as_deref(),
            Ok("[\u{105}](https://a.example/docs/c)\n")
        );
        let markdown = "\u{feff}# A\r\n\r\n[b](c.md) <b>\u{e9}</b>";
        assert_eq!(
            import("text/markdown", markdown.as_bytes()).as_deref(),
            Ok("# A\r\n\r\n[b](https://a.example/docs/c.md) <b>\u{e9}</b>")
        );
        assert_eq!(import("text/plain", b" \n"), Err(Refusal::Empty));
        assert_eq!(import("text/plain", b"a\0"), Err(Refusal::NotText));
        assert_eq!(import("image/png", b"\x89PNG"), Err(Refusal::WrongKind));
    }

    #[test]
    fn a_typed_address_is_completed_or_refused() {
        for (typed, address) in [
            (" https://a.example/b?c#d ", "https://a.example/b?c#d"),
            ("HTTP://a.example", "http://a.example/"),
            ("a.example/b", "https://a.example/b"),
            ("a.example?b", "https://a.example/?b"),
            ("localhost:8000/b.md", "https://localhost:8000/b.md"),
            ("http://intranet/b", "http://intranet/b"),
            ("a.example/\u{e9} b", "https://a.example/%C3%A9%20b"),
        ] {
            assert_eq!(address_of(typed).as_deref(), Ok(address), "{typed}");
        }
        for typed in [
            "",
            " ",
            "word",
            "https://",
            "file:///etc/passwd",
            "file:/etc/passwd",
            "javascript:alert(1)",
            "https://user:secret@a.example/",
            "a b.example",
            "/etc/passwd",
        ] {
            assert!(address_of(typed).is_err(), "{typed}");
        }
    }

    #[test]
    fn the_first_save_proposes_the_addresss_own_name() {
        for (address, name) in [
            ("https://a.example/docs/Guide.html?x=1.md", Some("Guide.md")),
            ("https://a.example/README.md", Some("README.md")),
            ("https://a.example/docs/v1.2/", Some("v1.2.md")),
            ("https://a.example/a%20b", Some("a b.md")),
            ("https://a.example/", Some("a.example.md")),
            ("https://a.example/..%2F..%2Fetc", None),
            ("https://a.example/%FF", None),
            ("https://a.example/100%", Some("100%.md")),
        ] {
            assert_eq!(suggested_name_at(address).as_deref(), name, "{address}");
        }
    }

    #[test]
    fn a_failed_download_is_told_in_words() {
        for (error, words) in [
            (FetchError::Status(404), "no page at that address"),
            (FetchError::Status(403), "not public"),
            (FetchError::Status(500), "error 500"),
            (FetchError::TooLarge, "too large"),
            (FetchError::Transport("x".into()), "could not be reached"),
            (
                FetchError::Certificate("x".into()),
                "certificate was not accepted",
            ),
            (FetchError::UnsupportedScheme, "only http and https"),
        ] {
            assert!(describe_fetch_error(&error).contains(words), "{error}");
        }
    }
}

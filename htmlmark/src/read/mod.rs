//! HTML → the document model ([`Block`] and its inline runs): a general reader, for any caller that
//! holds HTML text and wants the part of it Markdown can express.
//!
//! It is the inverse of the application's HTML exporter, which writes the same model,
//! and reads a wider vocabulary, because other applications write the HTML it meets.
//!
//! # What it is not
//!
//! It knows nothing of where the HTML came from. Whether to read at all, how the bytes
//! became text, and how much is too much are the caller's, handed in as [`Options`]; what
//! was left out is handed back as [`Dropped`]. The clipboard is one caller
//! (the application's `htmlclip`); importing a file would be another.
//!
//! # What untrusted HTML can do here
//!
//! * **Sanitised by omission.** [`convert`]'s table says what each element becomes. One
//!   the table does not know gives its text and nothing else; a script, a style sheet and
//!   their kind never reach the reader, because the lexer consumes them.
//! * **Only attributes read by name have any effect**, and every link or image
//!   destination passes [`crate::destination::clipboard_destination`]. Nothing is fetched.
//! * **Every cost is capped** by the caller ([`Limits`]). Past a cap the read stops and
//!   says which, rather than returning part of the content as if it were the whole.
//!
//! This table is *not* [`crate::rawhtml::RENDERED_HTML_ELEMENTS`]. That one decides which raw HTML
//! inside a document is displayed; this one decides which HTML has a Markdown equivalent.
//! They share a posture, not a list.

mod convert;
mod entities;
mod runs;
mod style;
mod table;
mod tree;

#[cfg(test)]
mod tests;

use crate::model::Block;

/// The most a read may cost. The values are the caller's; the application's `limits` owns them.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Bytes of HTML.
    pub bytes: usize,
    /// Elements and text runs; and as many again of what those make, which are table cells
    /// and lines of code in them.
    pub nodes: usize,
    /// Bytes of one link or image destination, or title; a longer one is left out.
    pub link_bytes: usize,
    /// How deeply elements may nest. The reader recurses once per level.
    pub depth: usize,
}

/// What differs between one caller and another.
#[derive(Debug, Clone, Copy)]
pub struct Options<'a> {
    pub limits: Limits,
    /// Where the page came from, for a caller whose result will not stay beside it: links
    /// and images are then written as whole addresses. `None` keeps them as written.
    pub address: Option<&'a str>,
    /// Keep `id`s as heading ids and named positions, for a caller that wants links
    /// within the document to keep working. Those of list items and table parts are not
    /// kept.
    pub keep_ids: bool,
}

/// Why a read stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// More than [`Limits::bytes`].
    TooLarge,
    /// More than [`Limits::nodes`].
    TooManyNodes,
    /// Deeper than [`Limits::depth`].
    TooDeep,
    /// The HTML ended inside a tag, so an unknown part of it is missing.
    CutShort,
}

/// Counts of what a completed read left out. Never the content itself, so a caller may
/// log it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dropped {
    /// Scripts, style sheets and other elements whose content is never text.
    pub opaque: usize,
    /// Elements with no Markdown equivalent, whose text was kept.
    pub unsupported: usize,
    /// Links and images whose destination was refused; a link keeps its text and an image
    /// its alternative text.
    pub destinations: usize,
}

/// A completed read.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub blocks: Vec<Block>,
    /// The `<title>`, for a caller whose input is a whole document.
    pub title: Option<String>,
    /// The application that says it wrote the HTML, from `<meta name="generator">`.
    pub generator: Option<String>,
    pub dropped: Dropped,
}

/// `text`, which is HTML that holds no tags worth reading, as the one line it shows.
pub fn one_line(text: &str) -> String {
    convert::one_line(&entities::References::default().decode(text))
}

/// Read `html` into the model.
pub fn read(html: &str, options: &Options) -> Result<Page, Stopped> {
    if html.len() > options.limits.bytes {
        return Err(Stopped::TooLarge);
    }
    let tree = tree::parse(html, &options.limits)?;
    convert::page(&tree, options)
}

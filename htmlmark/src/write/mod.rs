//! The document model ([`Block`]/[`Inline`]) → Markdown source: the inverse of the
//! application's `export::doc::build`, and free of any idea of where the model came from.
//!
//! # The text it is given is not Markdown
//!
//! A model read from a web page holds words that happen to contain `*`, `|` or `{++`.
//! Written as they are, they would become emphasis, a table column or a review
//! annotation. So every character that could be read as syntax is escaped ([`escape`]),
//! in this application's dialect as well as CommonMark's, and the test that matters is
//! the round trip: what is written here is read back by the parser the preview uses.
//!
//! # What has no spelling
//!
//! Some models cannot be written: emphasis that begins with punctuation in the middle of
//! a word, a superscript containing a space. There the words are written and the
//! formatting is left out, because a stray `**` on the page is worse than a plain word.
//!
//! Heading ids are not written either: Markdown derives them from the text.

mod escape;
mod inline;

use crate::model::{Block, Inline, ListItem};
use crate::table::Align;
use crate::work::charge;
pub use escape::parens_balanced;
pub use inline::{Code, Place};

/// The Markdown would be longer than the caller allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLong;

/// Write `blocks`, separated by blank lines, with `\n` line endings and none at the end.
///
/// At most `limit` bytes. A model is not bounded by the size of what it was read from:
/// every line inside a quotation or a list item repeats that container's prefix, so
/// nesting multiplies. Each level is checked as it is written, which bounds the time too.
pub fn write(blocks: &[Block], limit: usize) -> Result<String, TooLong> {
    let mut out = String::new();
    let mut previous: Option<Marker> = None;
    for block in blocks {
        let marker = Marker::of(block, previous);
        let written = write_block(block, marker, limit)?;
        if written.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&written);
        within(limit, &out)?;
        previous = marker;
    }
    Ok(out)
}

/// Write `inlines` to stand in `place` between `before` and `after`, which are already on
/// the line.
pub fn phrase(
    before: Option<char>,
    inlines: &[Inline],
    after: Option<char>,
    place: Place,
    code: Code,
) -> String {
    inline::line_between(before, inlines, after, place, code)
}

fn within(limit: usize, written: &str) -> Result<(), TooLong> {
    if written.len() > limit {
        return Err(TooLong);
    }
    Ok(())
}

/// Which of the two spellings of a list marker a list uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Marker {
    ordered: bool,
    alternate: bool,
}

impl Marker {
    /// The marker for `block`, if it is a list, where `previous` is that of the block
    /// before it. Two lists of one kind in a row would be read as one, so the second is
    /// marked differently.
    fn of(block: &Block, previous: Option<Self>) -> Option<Self> {
        let Block::List { start, .. } = block else {
            return None;
        };
        let ordered = start.is_some();
        let alternate = previous.is_some_and(|p| p.ordered == ordered && !p.alternate);
        Some(Self { ordered, alternate })
    }

    fn text(self, number: u64) -> String {
        match (self.ordered, self.alternate) {
            (true, false) => format!("{number}. "),
            (true, true) => format!("{number}) "),
            (false, false) => "- ".to_owned(),
            (false, true) => "* ".to_owned(),
        }
    }
}

fn write_block(block: &Block, marker: Option<Marker>, limit: usize) -> Result<String, TooLong> {
    Ok(match block {
        Block::Heading { level, inlines, .. } => {
            let text = inline::line(inlines, Place::Heading);
            format!("{} {text}", "#".repeat(usize::from(*level)))
                .trim_end()
                .to_owned()
        }
        Block::Paragraph(inlines) => inline::line(inlines, Place::Paragraph),
        Block::CodeBlock { lang, text } => code_block(lang.as_deref(), text),
        Block::BlockQuote(inner) => prefixed(&write(inner, limit)?, "> ", "> "),
        Block::List { start, items } => {
            let marker = marker.unwrap_or(Marker {
                ordered: start.is_some(),
                alternate: false,
            });
            list(*start, items, marker, limit)?
        }
        Block::Table { aligns, head, rows } => table(aligns, head, rows, limit)?,
        Block::Disclosure {
            summary,
            open,
            body,
        } => disclosure(summary, *open, body, limit)?,
        // Not `---`: at the top of a file that opens front matter, and under a line of
        // text it makes a heading. Nor `***`, which a list marker before it lengthens into a
        // rule of its own.
        Block::Rule => "___".to_owned(),
        // Copied text carries no review, so there is none to write.
        Block::Comment { .. } => String::new(),
    })
}

/// `text` with `first` before its first line and `rest` before each other one. A blank
/// line takes the prefix without its trailing space.
fn prefixed(text: &str, first: &str, rest: &str) -> String {
    charge(text.len());
    let mut out = String::with_capacity(text.len() + first.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let prefix = if index == 0 { first } else { rest };
        if line.is_empty() {
            out.push_str(prefix.trim_end());
        } else {
            out.push_str(prefix);
            out.push_str(line);
        }
    }
    out
}

/// The shortest fence CommonMark reads.
const MIN_FENCE: usize = 3;

fn code_block(lang: Option<&str>, text: &str) -> String {
    let fence = "`".repeat(
        escape::longest_run(text, '`')
            .saturating_add(1)
            .max(MIN_FENCE),
    );
    // The language is one word on the fence's own line; anything else would end it.
    let is_word = |l: &&str| !l.contains(|c: char| c.is_whitespace() || c.is_control() || c == '`');
    let lang = lang.filter(is_word).unwrap_or_default();
    let text = text.strip_suffix('\n').unwrap_or(text);
    format!("{fence}{lang}\n{text}\n{fence}")
}

/// The highest number an item may have: CommonMark reads nine digits.
const MAX_LIST_NUMBER: u64 = 999_999_999;

fn list(
    start: Option<u64>,
    items: &[ListItem],
    marker: Marker,
    limit: usize,
) -> Result<String, TooLong> {
    // One blank line anywhere between items makes every item a paragraph, so it is used
    // only when some item needs one.
    let is_tight = |item: &ListItem| {
        let mut blocks = item.blocks.iter();
        if item.task.is_some() && !item.blocks.first().is_some_and(is_text) {
            return item.blocks.iter().all(may_follow_text);
        }
        matches!(
            blocks.next(),
            None | Some(Block::Paragraph(_) | Block::List { .. })
        ) && blocks.all(may_follow_text)
    };
    let tight = items.iter().all(is_tight);
    let mut out = String::new();
    let last = items.len().saturating_sub(1) as u64;
    let first = start
        .unwrap_or_default()
        .min(MAX_LIST_NUMBER.saturating_sub(last));
    for (number, (index, item)) in (first..).zip(items.iter().enumerate()) {
        if index > 0 {
            out.push_str(if tight { "\n" } else { "\n\n" });
        }
        let mark = marker.text(number);
        let mut body = String::new();
        if let Some(checked) = item.task {
            body.push_str(if checked { "[x] " } else { "[ ] " });
            // The box is read only before text, so before anything else it is given some.
            if !item.blocks.first().is_some_and(is_text) {
                body.push_str(if tight { "&nbsp;\n" } else { "&nbsp;\n\n" });
            }
        }
        if tight {
            let mut previous = None;
            for (index, block) in item.blocks.iter().enumerate() {
                if index > 0 {
                    body.push('\n');
                }
                let marker = Marker::of(block, previous);
                body.push_str(&write_block(block, marker, limit)?);
                within(limit, &body)?;
                previous = marker;
            }
        } else {
            body.push_str(&write(&item.blocks, limit)?);
        }
        let indent = " ".repeat(mark.len());
        out.push_str(prefixed(&body, &mark, &indent).trim_end());
        within(limit, &out)?;
    }
    Ok(out)
}

fn is_text(block: &Block) -> bool {
    matches!(block, Block::Paragraph(_))
}

/// Whether `block` is read as itself directly under a line of text: a list that starts at
/// one, with something on its first line.
fn may_follow_text(block: &Block) -> bool {
    matches!(block, Block::List { start, items }
        if start.is_none_or(|number| number == 1) && items.first().is_some_and(has_first_line))
}

/// Whether `item` has something after its marker.
fn has_first_line(item: &ListItem) -> bool {
    item.task.is_some()
        || match item.blocks.first() {
            None => false,
            Some(Block::Paragraph(inlines)) => inline::shows_something(inlines),
            Some(Block::List { items, .. }) => items.first().is_some_and(has_first_line),
            Some(_) => true,
        }
}

fn table(
    aligns: &[Align],
    head: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    limit: usize,
) -> Result<String, TooLong> {
    if head.is_empty() {
        return Ok(String::new());
    }
    let row = |cells: &[Vec<Inline>]| {
        let mut out = String::from("|");
        for cell in cells {
            let text = inline::line(cell, Place::Cell);
            out.push_str(&format!(
                " {text}{}|",
                if text.is_empty() { "" } else { " " }
            ));
        }
        out
    };
    let mut out = row(head);
    out.push_str("\n|");
    for column in 0..head.len() {
        out.push_str(match crate::table::column_align(aligns, column) {
            Align::Left => " :--- |",
            Align::Center => " :---: |",
            Align::Right => " ---: |",
            Align::None => " --- |",
        });
    }
    for cells in rows {
        out.push('\n');
        out.push_str(&row(cells));
        within(limit, &out)?;
    }
    Ok(out)
}

/// A disclosure is raw HTML in Markdown. The blank lines are what make its body Markdown
/// again.
fn disclosure(
    summary: &[Inline],
    open: bool,
    body: &[Block],
    limit: usize,
) -> Result<String, TooLong> {
    let open = if open { " open" } else { "" };
    let label = escape::html(&crate::model::plain_text(summary));
    let body = write(body, limit)?;
    Ok(format!(
        "<details{open}>\n<summary>{label}</summary>\n\n{body}\n\n</details>"
    ))
}

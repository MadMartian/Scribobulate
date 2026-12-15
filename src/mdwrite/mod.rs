//! The export model ([`Block`]/[`Inline`]) → Markdown source: the inverse of
//! `export::doc::build`, and free of any idea of where the model came from.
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
#[cfg(test)]
mod tests;

use crate::export::{Align, Block, Inline, ListItem};
use inline::{Line, Place};

/// Write `blocks`, separated by blank lines, with `\n` line endings and none at the end.
pub(crate) fn write(blocks: &[Block]) -> String {
    let mut out = String::new();
    // Two lists of one kind in a row would be read as one, so the second is marked
    // differently.
    let mut previous: Option<Marker> = None;
    for block in blocks {
        let marker = match block {
            Block::List { start, .. } => Some(Marker::after(previous, start.is_some())),
            _ => None,
        };
        let written = write_block(block, marker);
        if written.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&written);
        previous = marker;
    }
    out
}

/// Which of the two spellings of a list marker a list uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Marker {
    ordered: bool,
    alternate: bool,
}

impl Marker {
    fn after(previous: Option<Self>, ordered: bool) -> Self {
        let alternate = previous.is_some_and(|p| p.ordered == ordered && !p.alternate);
        Self { ordered, alternate }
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

fn write_block(block: &Block, marker: Option<Marker>) -> String {
    match block {
        Block::Heading { level, inlines, .. } => {
            let text = inline::line(inlines, Place::Heading);
            format!("{} {text}", "#".repeat(usize::from(*level)))
                .trim_end()
                .to_owned()
        }
        Block::Paragraph(inlines) => inline::line(inlines, Place::Paragraph),
        Block::CodeBlock { lang, text } => code_block(lang.as_deref(), text),
        Block::BlockQuote(inner) => prefixed(&write(inner), "> ", "> "),
        Block::List { start, items } => {
            let marker = marker.unwrap_or(Marker {
                ordered: start.is_some(),
                alternate: false,
            });
            list(*start, items, marker)
        }
        Block::Table { aligns, head, rows } => table(aligns, head, rows),
        Block::Disclosure {
            summary,
            open,
            body,
        } => disclosure(summary, *open, body),
        // Not `---`: at the top of a file that opens front matter, and under a line of
        // text it makes a heading.
        Block::Rule => "***".to_owned(),
    }
}

/// `text` with `first` before its first line and `rest` before each other one. A blank
/// line takes the prefix without its trailing space.
fn prefixed(text: &str, first: &str, rest: &str) -> String {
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
    let is_word = |l: &&str| !l.contains(|c: char| c.is_whitespace() || c == '`');
    let lang = lang.filter(is_word).unwrap_or_default();
    let text = text.strip_suffix('\n').unwrap_or(text);
    format!("{fence}{lang}\n{text}\n{fence}")
}

fn list(start: Option<u64>, items: &[ListItem], marker: Marker) -> String {
    // One blank line anywhere between items makes every item a paragraph, so it is used
    // only when some item needs one.
    let is_tight = |item: &ListItem| {
        let mut blocks = item.blocks.iter();
        matches!(
            blocks.next(),
            None | Some(Block::Paragraph(_) | Block::List { .. })
        ) && blocks.all(|b| matches!(b, Block::List { .. }))
    };
    let tight = items.iter().all(is_tight);
    let mut out = String::new();
    for (number, (index, item)) in (start.unwrap_or_default()..).zip(items.iter().enumerate()) {
        if index > 0 {
            out.push_str(if tight { "\n" } else { "\n\n" });
        }
        let mark = marker.text(number);
        let mut body = String::new();
        if let Some(checked) = item.task {
            body.push_str(if checked { "[x] " } else { "[ ] " });
        }
        if tight {
            for (index, block) in item.blocks.iter().enumerate() {
                if index > 0 {
                    body.push('\n');
                }
                body.push_str(&write_block(block, None));
            }
        } else {
            body.push_str(&write(&item.blocks));
        }
        let indent = " ".repeat(mark.len());
        out.push_str(prefixed(&body, &mark, &indent).trim_end());
    }
    out
}

fn table(aligns: &[Align], head: &[Vec<Inline>], rows: &[Vec<Vec<Inline>>]) -> String {
    if head.is_empty() {
        return String::new();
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
        out.push_str(match aligns.get(column) {
            Some(Align::Left) => " :--- |",
            Some(Align::Center) => " :---: |",
            Some(Align::Right) => " ---: |",
            Some(Align::None) | None => " --- |",
        });
    }
    for cells in rows {
        out.push('\n');
        out.push_str(&row(cells));
    }
    out
}

/// A disclosure is raw HTML in Markdown. The blank lines are what make its body Markdown
/// again.
fn disclosure(summary: &[Inline], open: bool, body: &[Block]) -> String {
    let open = if open { " open" } else { "" };
    let label = escape::html(&Line::plain(summary));
    let body = write(body);
    format!("<details{open}>\n<summary>{label}</summary>\n\n{body}\n\n</details>")
}

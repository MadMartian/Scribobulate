//! Display-free: the one walk that turns the export model into HTML elements.
//!
//! Elements, text escaping and nesting are decided here and nowhere else. What a *look*
//! adds — classes, ids, sprites, comment asides — is asked of a [`Presentation`] at
//! fixed points, so the exported file and the clipboard fragment run the same walk and
//! can differ only in what those points answer.

use crate::annotate::ClaimStyle;
use crate::export::{Align, Block, ImageRef, ImageSource, Inline, ListItem, TASK_DONE, TASK_OPEN};
use std::fmt::Write as _;

/// What a task's box stands ahead of in its item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AheadOf {
    /// The item's own text, on the same line.
    Text,
    /// A block, which begins a line of its own.
    Block,
}

/// A line break in running text.
pub(super) const BREAK: &str = "<br>\n";

/// What a look adds to the structure. **The defaults are the clipboard's plain form**, which
/// adds nothing but what a receiving application needs to show what the reader saw; the
/// exported file states its own answers in `themed`.
pub(super) trait Presentation {
    /// Attributes for a heading's opening tag, with their leading space.
    fn heading_attrs(&self, _id: &str, _out: &mut String) {}

    /// Content between a heading's opening tag and its text.
    fn heading_lead(&self, _alias: Option<&str>, _out: &mut String) {}

    /// Content between a heading's text and its closing tag.
    fn heading_tail(&self, _level: u8, _out: &mut String) {}

    /// A named position. It draws nothing, so plain output has nothing to carry.
    fn anchor(&self, _name: &str, _out: &mut String) {}

    /// Attributes for a list's opening tag.
    fn list_attrs(&self, _has_tasks: bool) -> &'static str {
        ""
    }

    /// Attributes giving a numbered list room for `widest`, its last number. Plain output
    /// states none: a receiving application places its own numbers.
    fn number_room(&self, _widest: u64) -> String {
        String::new()
    }

    /// Attributes for a list item's opening tag.
    fn item_attrs(&self, _is_task: bool) -> &'static str {
        ""
    }

    /// What stands in for a task item's checkbox; `None` for the native control. Plain
    /// output states a character: Word and TextEdit ignore the control, which leaves done
    /// and not done looking the same, and every application shows a character.
    fn task_marker(&self, checked: bool) -> Option<String> {
        Some(if checked { TASK_DONE } else { TASK_OPEN }.to_string())
    }

    /// The element a task's box stands in, as its opening and closing tags. Plain output has
    /// no sheet to place one by, so its box is part of the text.
    fn task_gutter(&self, _ahead_of: AheadOf) -> (&'static str, &'static str) {
        ("", "")
    }

    /// A line break inside a table cell. Excel takes a bare `<br>` there as the start of
    /// another row, which would put every later row one out; this property is its own way
    /// of saying the text stays in the cell, and everything else ignores it.
    fn cell_break(&self) -> &'static str {
        "<br style=\"mso-data-placement:same-cell\">"
    }

    /// Attributes for a table cell. An unaligned column says nothing here: a receiving
    /// application has its own idea of a column, and Markdown stated none.
    fn cell_attrs(&self, align: Option<&Align>) -> &'static str {
        match align {
            Some(Align::Left) => " align=\"left\"",
            Some(Align::Center) => " align=\"center\"",
            Some(Align::Right) => " align=\"right\"",
            Some(Align::None) | None => "",
        }
    }

    /// Opens a run of annotated text. Plain output carries the words alone, except that
    /// text a suggestion would delete is marked deleted: a replacement is two adjacent
    /// runs, and unmarked the old and new words would read as one.
    fn claim_open(&self, _idx: usize, style: ClaimStyle, _tail: bool, out: &mut String) {
        if style == ClaimStyle::Deletion {
            out.push_str("<del>");
        }
    }

    /// Closes what [`Self::claim_open`] opened.
    fn claim_close(&self, style: ClaimStyle, out: &mut String) {
        if style == ClaimStyle::Deletion {
            out.push_str("</del>");
        }
    }

    /// What the look shows of a comment, within a line and after the last run of its claim.
    /// Plain output carries no review.
    fn comment_in_line(&self, _idx: usize, _out: &mut String) {}

    /// What the look shows of a comment that is a block of its own.
    fn comment_block(&self, _idx: usize, _out: &mut String) {}

    /// An image. Plain output refers to it and never carries its bytes; one with no
    /// destination it may name leaves its alternative text.
    fn image(&self, img: &ImageRef, out: &mut String) {
        match &img.source {
            ImageSource::Remote(destination) => img_element(img, &escape_attr(destination), out),
            ImageSource::Embedded { .. } | ImageSource::Missing(_) => {
                out.push_str(&escape(&img.alt));
            }
        }
    }
}

/// The look that adds nothing: every point keeps its default.
pub(super) struct Plain;

impl Presentation for Plain {}

/// Write `blocks` in order.
pub(super) fn blocks(blocks: &[Block], look: &dyn Presentation, out: &mut String) {
    for block in blocks {
        block_html(block, look, out);
    }
}

fn block_html(block: &Block, look: &dyn Presentation, out: &mut String) {
    match block {
        Block::Heading {
            level,
            id,
            alias,
            inlines,
        } => {
            let _ = write!(out, "<h{level}");
            look.heading_attrs(id, out);
            out.push('>');
            look.heading_lead(alias.as_deref(), out);
            inlines_html(inlines, look, out);
            look.heading_tail(*level, out);
            let _ = writeln!(out, "</h{level}>");
        }
        // Nothing but named positions: the artefact gets the targets without an empty
        // paragraph's margin above the heading they name.
        Block::Paragraph(inlines)
            if !inlines.is_empty() && inlines.iter().all(|i| matches!(i, Inline::Anchor(_))) =>
        {
            inlines_html(inlines, look, out);
            out.push('\n');
        }
        Block::Paragraph(inlines) => {
            out.push_str("<p>");
            inlines_html(inlines, look, out);
            out.push_str("</p>\n");
        }
        Block::CodeBlock { lang, text } => {
            match lang {
                Some(l) => {
                    let _ = write!(out, "<pre><code class=\"language-{}\">", escape_attr(l));
                }
                None => out.push_str("<pre><code>"),
            }
            out.push_str(&escape(text));
            out.push_str("</code></pre>\n");
        }
        Block::BlockQuote(inner) => {
            out.push_str("<blockquote>\n");
            blocks(inner, look, out);
            out.push_str("</blockquote>\n");
        }
        Block::List { start, items } => list_html(*start, items, look, out),
        Block::Table { aligns, head, rows } => table_html(aligns, head, rows, look, out),
        // A real `<details>`, so the artefact carries the construct the document
        // wrote rather than a flattened impression of it — and the reader of the
        // export gets the same affordance the reader of the app has. The `open`
        // attribute follows the SOURCE, not the preview's fold state: an export is
        // the document, not the viewport (TDD 2.26g), so whether the reader had this
        // block open when they exported changes nothing about the file.
        Block::Disclosure {
            summary,
            open,
            body,
        } => {
            out.push_str(if *open {
                "<details open>\n"
            } else {
                "<details>\n"
            });
            out.push_str("<summary>");
            inlines_html(summary, look, out);
            out.push_str("</summary>\n");
            blocks(body, look, out);
            out.push_str("</details>\n");
        }
        Block::Rule => out.push_str("<hr>\n"),
        Block::Comment { idx } => look.comment_block(*idx, out),
    }
}

/// What stands for a task item's state, ahead of its text; nothing for any other item.
fn task_box(task: Option<bool>, ahead_of: AheadOf, look: &dyn Presentation, out: &mut String) {
    let Some(checked) = task else {
        return;
    };
    let (open, close) = look.task_gutter(ahead_of);
    out.push_str(open);
    match look.task_marker(checked) {
        Some(marker) => out.push_str(&marker),
        // Disabled: the artefact is a record, and a checkbox a reader could
        // toggle would imply an edit that goes nowhere.
        None => out.push_str(if checked {
            "<input type=\"checkbox\" checked disabled>"
        } else {
            "<input type=\"checkbox\" disabled>"
        }),
    }
    out.push(' ');
    out.push_str(close);
}

fn list_html(start: Option<u64>, items: &[ListItem], look: &dyn Presentation, out: &mut String) {
    let mut attrs = look
        .list_attrs(items.iter().any(|i| i.task.is_some()))
        .to_string();
    let number = |first: u64| (first..).zip(items).filter(|(_, i)| i.task.is_none());
    if let Some((widest, _)) = start.and_then(|first| number(first).last()) {
        attrs.push_str(&look.number_room(widest));
    }
    match start {
        Some(n) if n != 1 => {
            let _ = writeln!(out, "<ol start=\"{n}\"{attrs}>");
        }
        Some(_) => {
            let _ = writeln!(out, "<ol{attrs}>");
        }
        None => {
            let _ = writeln!(out, "<ul{attrs}>");
        }
    }
    for item in items {
        let _ = write!(out, "<li{}>", look.item_attrs(item.task.is_some()));
        // A single-paragraph item is emitted tight, as a Markdown "tight list" is
        // shown on screen — a `<p>` per item would space every list out.
        //
        // In an item holding more, a task's box goes INTO the paragraph it begins with: a
        // paragraph starts a line of its own, so a box before it would stand alone.
        match item.blocks.as_slice() {
            [Block::Paragraph(inlines)] => {
                task_box(item.task, AheadOf::Text, look, out);
                inlines_html(inlines, look, out);
            }
            [Block::Paragraph(inlines), rest @ ..] => {
                out.push_str("\n<p>");
                task_box(item.task, AheadOf::Text, look, out);
                inlines_html(inlines, look, out);
                out.push_str("</p>\n");
                blocks(rest, look, out);
            }
            [] => task_box(item.task, AheadOf::Text, look, out),
            several => {
                task_box(item.task, AheadOf::Block, look, out);
                out.push('\n');
                blocks(several, look, out);
            }
        }
        out.push_str("</li>\n");
    }
    out.push_str(if start.is_some() {
        "</ol>\n"
    } else {
        "</ul>\n"
    });
}

fn table_html(
    aligns: &[Align],
    head: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    look: &dyn Presentation,
    out: &mut String,
) {
    out.push_str("<table>\n");
    if !head.is_empty() {
        out.push_str("<thead>\n<tr>");
        for (i, cell) in head.iter().enumerate() {
            let _ = write!(out, "<th{}>", look.cell_attrs(aligns.get(i)));
            cell_html(cell, look, out);
            out.push_str("</th>");
        }
        out.push_str("</tr>\n</thead>\n");
    }
    if !rows.is_empty() {
        out.push_str("<tbody>\n");
        for row in rows {
            out.push_str("<tr>");
            for (i, cell) in row.iter().enumerate() {
                let _ = write!(out, "<td{}>", look.cell_attrs(aligns.get(i)));
                cell_html(cell, look, out);
                out.push_str("</td>");
            }
            out.push_str("</tr>\n");
        }
        out.push_str("</tbody>\n");
    }
    out.push_str("</table>\n");
}

/// A cell's content. Every text in it is escaped, so [`BREAK`] there is only ever one this
/// module wrote.
fn cell_html(cell: &[Inline], look: &dyn Presentation, out: &mut String) {
    let mut html = String::new();
    inlines_html(cell, look, &mut html);
    out.push_str(&html.replace(BREAK, look.cell_break()));
}

fn inlines_html(inlines: &[Inline], look: &dyn Presentation, out: &mut String) {
    write_inlines(inlines, look, &mut Around::default(), out);
}

/// What the point being written is inside, of what a comment stands outside of.
#[derive(Default)]
struct Around {
    /// The elements that set text in a look of their own, outermost first.
    styles: Vec<&'static str>,
    /// Inside a link, the comments due after it: a comment links back to its claim, and HTML
    /// ends a link where another begins.
    after_link: Option<Vec<usize>>,
}

impl Around {
    /// The comment `idx` is due here. Written as `look` shows it, with the elements around it
    /// ended for it and begun again after: it is not about their text, and is set as every
    /// other comment is (TDD 25.36).
    fn comment(&mut self, idx: usize, look: &dyn Presentation, out: &mut String) {
        if let Some(due) = &mut self.after_link {
            due.push(idx);
            return;
        }
        let mut comment = String::new();
        look.comment_in_line(idx, &mut comment);
        if comment.is_empty() {
            return;
        }
        for tag in self.styles.iter().rev() {
            let _ = write!(out, "</{tag}>");
        }
        out.push_str(&comment);
        for tag in &self.styles {
            let _ = write!(out, "<{tag}>");
        }
    }
}

fn write_inlines(
    inlines: &[Inline],
    look: &dyn Presentation,
    around: &mut Around,
    out: &mut String,
) {
    for inline in inlines {
        match inline {
            Inline::Text { text, .. } => out.push_str(&escape(text)),
            Inline::Code { text: c, .. } => {
                let _ = write!(out, "<code>{}</code>", escape(c));
            }
            Inline::Emphasis(v) => wrap(out, "em", v, look, around),
            Inline::Strong(v) => wrap(out, "strong", v, look, around),
            Inline::Strikethrough(v) => wrap(out, "del", v, look, around),
            Inline::Superscript(v) => wrap(out, "sup", v, look, around),
            Inline::Subscript(v) => wrap(out, "sub", v, look, around),
            Inline::Highlight(v) => wrap(out, "mark", v, look, around),
            Inline::Break => out.push_str(BREAK),
            Inline::Anchor(name) => look.anchor(name, out),
            Inline::Link { href, title, inner } => {
                let t = title
                    .as_deref()
                    .map(|t| format!(" title=\"{}\"", escape_attr(t)))
                    .unwrap_or_default();
                let _ = write!(out, "<a href=\"{}\"{t}>", escape_attr(href));
                let outer = around.after_link.replace(Vec::new());
                write_inlines(inner, look, around, out);
                out.push_str("</a>");
                let due = std::mem::replace(&mut around.after_link, outer);
                for idx in due.unwrap_or_default() {
                    around.comment(idx, look, out);
                }
            }
            Inline::Image(img) => look.image(img, out),
            Inline::Claim {
                idx,
                style,
                tail,
                inner: v,
            } => {
                look.claim_open(*idx, *style, *tail, out);
                write_inlines(v, look, around, out);
                look.claim_close(*style, out);
                if *tail {
                    around.comment(*idx, look, out);
                }
            }
        }
    }
}

fn wrap(
    out: &mut String,
    tag: &'static str,
    v: &[Inline],
    look: &dyn Presentation,
    around: &mut Around,
) {
    let _ = write!(out, "<{tag}>");
    around.styles.push(tag);
    write_inlines(v, look, around, out);
    around.styles.pop();
    let _ = write!(out, "</{tag}>");
}

/// The inline `style` an `<img>`'s declared size becomes (TDD 2.21b), empty when it
/// declared none. Inline so it outranks the sheet's `height: auto`; the sheet's
/// `max-width: 100%` still clamps it, and `height: auto` / `aspect-ratio` keep the aspect
/// through that clamp.
fn declared_style(img: &ImageRef) -> String {
    match img.declared.map(|d| (d.width, d.height)) {
        Some((Some(w), Some(h))) => {
            format!(" style=\"width:{w}px;height:auto;aspect-ratio:{w}/{h}\"")
        }
        Some((Some(w), None)) => format!(" style=\"width:{w}px;height:auto\""),
        Some((None, Some(h))) => format!(" style=\"height:{h}px;width:auto\""),
        _ => String::new(),
    }
}

/// The `<img>` element for `src`, which is already escaped or encoded for an attribute.
pub(super) fn img_element(img: &ImageRef, src: &str, out: &mut String) {
    let style = declared_style(img);
    let alt = escape_attr(&img.alt);
    let title = img
        .title
        .as_deref()
        .map(|t| format!(" title=\"{}\"", escape_attr(t)))
        .unwrap_or_default();
    let _ = write!(out, "<img alt=\"{alt}\"{title}{style} src=\"{src}\">");
}

/// Escape text for an HTML **text node**.
///
/// This is the containment boundary for document content, so it is applied to every
/// string that reaches the output from the document — nothing is written raw. `<`, `&`
/// and `>` cover a text node; the two quotes are escaped as well so one function is
/// safe in both positions and there is no second, weaker one to reach for by mistake.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Escape for an attribute value. Identical rules — kept as its own name so a call
/// site reads as the position it is escaping for.
pub(super) fn escape_attr(s: &str) -> String {
    escape(s)
}

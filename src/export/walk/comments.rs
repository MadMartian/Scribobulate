//! Where a comment with nothing highlighted goes in an exported document (TDD 25.30).
//!
//! The preview hangs such a comment in the margin, beside whatever is near it. An artefact
//! has no margin, so the comment is content, and what is near it must not become what it is
//! part of: placed afterwards, by looking for the nearest text, a comment written below a
//! heading was printed inside the heading and at its size, and one with no text near it was
//! printed nowhere.
//!
//! So a comment is placed **as the walk passes it**. The walk holds every comment in document
//! order ([`Builder::comments`]) and the first one leaves the queue at the first event past
//! where it stood, into whatever is open there. What the walk never passes, it puts down as
//! it finishes. That is why none can be lost: there is no search to fail, and no construct
//! that has to know about comments for one beside it to be kept.
//!
//! A comment on a line of its own is a [`Block::Comment`]; one in a line of text is an empty
//! [`Inline::Claim`] at that point in it.

use super::{is_block_start, Builder, Open};
use crate::export::{Block, Inline};
use crate::renderer::frontmatter::{events, Show};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

/// A comment the walk has not passed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::export) struct Pending {
    /// Its place in the document's list of annotations.
    pub(in crate::export) idx: usize,
    /// The byte it stood at in the cleaned text.
    pub(in crate::export) at: usize,
    pub(in crate::export) site: Site,
}

/// What a comment shares its line with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::export) enum Site {
    /// Other content. `line` is that line of the cleaned text.
    InLine { line: Range<usize> },
    /// Nothing but the indentation or quote marks of what it is in.
    Alone {
        /// Where the innermost quote or list item holding it begins.
        within: Option<usize>,
        /// Where the text directly below begins, if the comment introduces it (TDD 17.68).
        introduces: Option<usize>,
    },
}

/// Where the first pending comment goes, at the event the walk has reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    InLine,
    OwnBlock,
    /// The end of the last table cell written: the rest of its row holds no other.
    LastCell,
}

/// A comment and the byte it stood at, to be sited.
#[derive(Debug, Clone, Copy)]
pub(in crate::export) struct Unsited {
    pub(in crate::export) idx: usize,
    pub(in crate::export) at: usize,
    /// Where the preview puts its marker ([`crate::annotate::chip_anchor`]).
    pub(in crate::export) anchor: usize,
}

/// Site each of `comments`, which are in document order, in the `cleaned` text.
pub(in crate::export) fn site(cleaned: &str, comments: &[Unsited]) -> Vec<Pending> {
    // The line the last comment was on, measured once however many comments it holds.
    let mut line = 0..0;
    let mut is_blank = true;
    let mut measured = false;
    let mut sited: Vec<Pending> = Vec::with_capacity(comments.len());
    for &Unsited { idx, at, anchor } in comments {
        if !measured || at > line.end {
            let start = cleaned
                .get(line.start..at)
                .and_then(|above| above.rfind('\n'))
                .map_or(line.start, |newline| line.start + newline + 1);
            let end = cleaned
                .get(at..)
                .and_then(|below| below.find('\n'))
                .map_or(cleaned.len(), |newline| at + newline);
            is_blank = cleaned
                .get(start..end)
                .is_some_and(|text| text.chars().all(|c| matches!(c, ' ' | '\t' | '\r' | '>')));
            line = start..end;
            measured = true;
        }
        let site = if is_blank {
            Site::Alone {
                within: None,
                introduces: (anchor > at).then_some(anchor),
            }
        } else {
            Site::InLine { line: line.clone() }
        };
        sited.push(Pending { idx, at, site });
    }
    find_containers(cleaned, &mut sited);
    sited
}

/// Fill in the quote or list item that each comment on its own line is in.
///
/// The cleaned text cannot say: a line the comment was all of is blank there, and a blank
/// line after an item's last text belongs to the item or not according to how far what was
/// on it was indented. So the parser is asked, of the text with a word standing where each
/// comment stood.
fn find_containers(cleaned: &str, sited: &mut [Pending]) {
    const STAND_IN: &str = "x";
    let mut probe = String::with_capacity(cleaned.len() + sited.len());
    let mut copied = 0;
    // Where each stand-in is in `probe`.
    let mut stand_ins: Vec<usize> = Vec::new();
    for pending in sited.iter() {
        if let Site::Alone { .. } = pending.site {
            probe.push_str(cleaned.get(copied..pending.at).unwrap_or_default());
            copied = pending.at;
            stand_ins.push(probe.len());
            probe.push_str(STAND_IN);
        }
    }
    if stand_ins.is_empty() {
        return;
    }
    probe.push_str(cleaned.get(copied..).unwrap_or_default());

    let mut containers = events(&probe, Show::Omitted)
        .filter(|(ev, _)| matches!(ev, Event::Start(Tag::Item | Tag::BlockQuote(_))))
        .map(|(_, range)| range)
        .peekable();
    // Those open at the stand-in reached, outermost first: each lies inside the one before.
    let mut open: Vec<Range<usize>> = Vec::new();
    let alone = sited
        .iter_mut()
        .filter_map(|pending| match &mut pending.site {
            Site::Alone { within, .. } => Some(within),
            Site::InLine { .. } => None,
        });
    for (within, &at) in alone.zip(&stand_ins) {
        while let Some(next) = containers.next_if(|range| range.start <= at) {
            open.truncate(open.partition_point(|outer| next.start < outer.end));
            open.push(next);
        }
        open.truncate(open.partition_point(|outer| at < outer.end));
        // In the cleaned text's offsets, which are without the stand-ins before it.
        *within = open.last().map(|innermost| {
            let before = stand_ins.partition_point(|&stand_in| stand_in < innermost.start);
            innermost.start - before * STAND_IN.len()
        });
    }
}

/// The comment itself, at its point in a line: an empty claim, which draws nothing but the
/// comment and the anchor its back-link needs.
fn point_marker(idx: usize) -> Inline {
    Inline::Claim {
        idx,
        // It marks no text, so its style draws nothing.
        style: crate::annotate::ClaimStyle::Highlight,
        tail: true,
        inner: Vec::new(),
    }
}

impl Builder<'_> {
    /// Put down every comment that stood before `ev`, or within a construct that `ev` ends.
    /// Called ahead of the event, so what was open where the comment stood still is.
    pub(super) fn place_comments(&mut self, ev: &Event<'_>, src: &Range<usize>) {
        while let Some(placement) = self.placement_at(ev, src) {
            let Some(comment) = self.comments.pop_front() else {
                return;
            };
            self.place(comment.idx, placement);
        }
    }

    /// Put down whatever the walk never passed: a comment at the end of the document.
    pub(super) fn place_remaining_comments(&mut self) {
        while let Some(comment) = self.comments.pop_front() {
            self.place(comment.idx, Placement::OwnBlock);
        }
    }

    fn place(&mut self, idx: usize, placement: Placement) {
        match placement {
            Placement::InLine => self.push_inline(point_marker(idx)),
            Placement::OwnBlock => self.push_comment(idx),
            Placement::LastCell => match self.table.as_mut().and_then(last_cell) {
                Some(cell) => cell.push(point_marker(idx)),
                None => self.push_comment(idx),
            },
        }
    }

    /// The comment as a block of its own, in whatever is open. Between two items of a list,
    /// the list stops for it ([`Builder::push_block`]).
    fn push_comment(&mut self, idx: usize) {
        self.flush_implicit();
        self.push_block(Block::Comment { idx });
    }

    /// Where the first pending comment goes, if the walk passes it at `ev`.
    fn placement_at(&mut self, ev: &Event<'_>, src: &Range<usize>) -> Option<Placement> {
        // An image's text is no place for one, nor is code or raw HTML still being read.
        let is_closed_to_comments = self.code.is_some()
            || self.in_html_block
            || self.open.iter().any(|o| matches!(o, Open::Image { .. }));
        let first = self.comments.front_mut()?;
        if is_closed_to_comments {
            return None;
        }
        let at = first.at;
        let is_in_text = !self.inline_stack.is_empty();
        if let Site::Alone { introduces, .. } = first.site {
            // It opens the paragraph it introduces (TDD 17.68), unless a quote or a list
            // begins between them, which has put it down already.
            if matches!(ev, Event::Start(Tag::Paragraph)) && introduces == Some(src.start) {
                first.site = Site::InLine { line: src.clone() };
                return None;
            }
        }
        match &first.site {
            Site::Alone { within, .. } => {
                if self.table.is_some() {
                    return None;
                }
                let is_passed = match ev {
                    Event::Start(tag) if is_block_start(tag) => at <= src.start,
                    Event::Rule => at <= src.start,
                    Event::End(TagEnd::Item | TagEnd::BlockQuote(_)) => *within == Some(src.start),
                    Event::End(_) => false,
                    // The text of a tight list item, which no paragraph opens.
                    Event::Start(_)
                    | Event::Text(_)
                    | Event::Code(_)
                    | Event::InlineMath(_)
                    | Event::DisplayMath(_)
                    | Event::Html(_)
                    | Event::InlineHtml(_)
                    | Event::FootnoteReference(_)
                    | Event::SoftBreak
                    | Event::HardBreak
                    | Event::TaskListMarker(_) => !is_in_text && at <= src.start,
                };
                is_passed.then_some(Placement::OwnBlock)
            }
            Site::InLine { line } => {
                let is_on_an_earlier_line = line.end < src.start;
                // Whether what `ev` ends reaches the comment's line.
                let reaches_line = line.start < src.end;
                let beside = if is_in_text {
                    Placement::InLine
                } else {
                    Placement::OwnBlock
                };
                // Beside content: in its line, unless that is a tight item's and a later one.
                let before_content = |is_passed: bool| {
                    if !is_in_text && is_on_an_earlier_line {
                        return Some(Placement::OwnBlock);
                    }
                    is_passed.then_some(Placement::InLine)
                };
                match ev {
                    Event::Start(Tag::TableRow) => {
                        is_on_an_earlier_line.then_some(Placement::LastCell)
                    }
                    Event::Start(Tag::TableHead | Tag::TableCell) => None,
                    Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock) | Event::Rule => {
                        (at <= src.start).then_some(beside)
                    }
                    Event::Start(tag) if is_block_start(tag) => {
                        (is_on_an_earlier_line || is_in_text && at <= src.start).then_some(beside)
                    }
                    Event::End(TagEnd::TableHead | TagEnd::TableRow | TagEnd::Table) => {
                        reaches_line.then_some(Placement::LastCell)
                    }
                    Event::End(TagEnd::TableCell) => (at <= src.end).then_some(Placement::InLine),
                    Event::End(
                        TagEnd::Heading(_)
                        | TagEnd::Paragraph
                        | TagEnd::Item
                        | TagEnd::BlockQuote(_),
                    ) => reaches_line.then_some(beside),
                    Event::End(
                        TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
                    ) => (at < src.end).then_some(Placement::InLine),
                    Event::End(_) | Event::TaskListMarker(_) => None,
                    // Text is cut where a comment falls within it (`Builder::text`).
                    Event::Start(_) | Event::Text(_) => before_content(at <= src.start),
                    // Nothing can stand within a break, a code span or a tag, so a comment in
                    // the spaces that make a hard break is before it.
                    Event::Code(_)
                    | Event::InlineMath(_)
                    | Event::DisplayMath(_)
                    | Event::Html(_)
                    | Event::InlineHtml(_)
                    | Event::FootnoteReference(_)
                    | Event::SoftBreak
                    | Event::HardBreak => before_content(at < src.end),
                }
            }
        }
    }

    /// The first comment within the text event at `src`, as a byte of `text`, at or before
    /// `upto`. `None` where the event is not the source's own characters: its ends are then the
    /// only places known.
    pub(super) fn comment_in_text(
        &self,
        text: &str,
        src: &Range<usize>,
        upto: usize,
    ) -> Option<usize> {
        if text.len() != src.len() || self.open.iter().any(|o| matches!(o, Open::Image { .. })) {
            return None;
        }
        let at = self.comments.front()?.at.checked_sub(src.start)?;
        (at <= upto && at < text.len() && text.is_char_boundary(at)).then_some(at)
    }

    /// Put down the first pending comment at this point of the text being written.
    pub(super) fn place_comment_in_text(&mut self) {
        if let Some(comment) = self.comments.pop_front() {
            self.place(comment.idx, Placement::InLine);
        }
    }

    /// Put down every comment in a raw-HTML block that stood before `upto`: in the label being
    /// read, if one is, else in the run of images it is among, else as a block.
    pub(super) fn place_comments_in_html(&mut self, upto: usize, is_in_label: bool) {
        while self.comments.front().is_some_and(|first| first.at < upto) {
            let Some(comment) = self.comments.pop_front() else {
                return;
            };
            if is_in_label {
                if let Some(Open::Disclosure { summary, .. }) = self.open.last_mut() {
                    summary.push(point_marker(comment.idx));
                    continue;
                }
            }
            let is_in_run = !self.inline_stack.is_empty();
            self.place(
                comment.idx,
                match comment.site {
                    Site::InLine { .. } if is_in_run => Placement::InLine,
                    Site::InLine { .. } | Site::Alone { .. } => Placement::OwnBlock,
                },
            );
        }
    }
}

/// The last cell written of the table so far.
fn last_cell(table: &mut super::TableBuild) -> Option<&mut Vec<Inline>> {
    table
        .row
        .last_mut()
        .or_else(|| table.rows.last_mut().and_then(|row| row.last_mut()))
        .or_else(|| table.head.last_mut())
}

/// The annotation whose comment each place in `blocks` carries, in document order: every
/// [`Block::Comment`], and the last fragment of every claim.
pub(in crate::export) fn carried(blocks: &[Block]) -> Vec<usize> {
    fn in_line(inlines: &[Inline], out: &mut Vec<usize>) {
        for inline in inlines {
            if let Some(nested) = inline.nested() {
                in_line(nested, out);
            }
            if let Inline::Claim {
                idx, tail: true, ..
            } = inline
            {
                out.push(*idx);
            }
        }
    }
    fn in_blocks(blocks: &[Block], out: &mut Vec<usize>) {
        for block in blocks {
            match block {
                Block::Heading { inlines, .. } | Block::Paragraph(inlines) => in_line(inlines, out),
                Block::BlockQuote(inner) => in_blocks(inner, out),
                Block::Disclosure { summary, body, .. } => {
                    in_line(summary, out);
                    in_blocks(body, out);
                }
                Block::List { items, .. } => {
                    for item in items {
                        in_blocks(&item.blocks, out);
                    }
                }
                Block::Table { head, rows, .. } => {
                    for cell in head.iter().chain(rows.iter().flatten()) {
                        in_line(cell, out);
                    }
                }
                Block::Comment { idx } => out.push(*idx),
                Block::CodeBlock { .. } | Block::Rule => {}
            }
        }
    }
    let mut out = Vec::new();
    in_blocks(blocks, &mut out);
    out
}

#[cfg(test)]
pub(in crate::export) mod tests;

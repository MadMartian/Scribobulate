//! Collapsible sections (`<details>`) in the walk, and what becomes of one whose tags do not
//! nest with the document around them (TDD 25.35).
//!
//! A list or a quote always closes in the order it opened: the parser sees to it. A section
//! does not, for its two tags are separate pieces of raw HTML that can stand anywhere, one in
//! a list item and the other below the list. The preview never notices, since hiding a section
//! is hiding whatever lies between two points of its text. The export is a tree, and a tree
//! has to say which contains which.
//!
//! Two rules decide it, and neither can lose anything, because a frame holds its own content
//! ([`Open`]) and closing one always hands that to the frame around it:
//!
//! - **A section left open where its container ends, ends there** ([`Builder::end_sections`]).
//!   What follows the container stands after it, as it would have.
//! - **A container left open where its section ends is split** ([`Builder::close_section`]):
//!   what it held so far stays in the section, and it goes on after it. A list counts on from
//!   where it was, and what is left of the item it was in follows the section without a second
//!   marker, for it is no second item.
//!
//! Which `</details>` belongs to which `<details>` is `disclosure::scan_document`'s answer, the
//! innermost still open. So a section that its container ended is remembered until its own tag
//! comes by, or that tag would close the section around it.

use super::{Builder, Open};
use crate::export::{Block, Inline, ListItem};

/// Whether a section whose `</details>` has not come by yet still has a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Awaited {
    Open,
    /// The container it began in has ended, and it with it.
    Ended,
}

impl Open {
    /// The blocks this frame holds, if it is one that a block can be put in now.
    fn blocks(&mut self) -> Option<&mut Vec<Block>> {
        match self {
            Open::BlockQuote(blocks) | Open::Item { blocks, .. } => Some(blocks),
            // What a summary holds beside its label stands above the section, as in the
            // preview.
            Open::Disclosure {
                body, in_summary, ..
            } => (!*in_summary).then_some(body),
            Open::Heading(_)
            | Open::Paragraph
            | Open::ImplicitParagraph
            | Open::List { .. }
            | Open::Emphasis
            | Open::Strong
            | Open::Strikethrough
            | Open::Link { .. }
            | Open::Image { .. }
            | Open::TableCell
            | Open::Transparent => None,
        }
    }

    /// What is left of this container after the section that ended in it, and what goes in the
    /// section, if anything does. A container with nothing in it yet goes on whole.
    fn split(self) -> (Option<Open>, Open) {
        match self {
            Open::BlockQuote(blocks) if !blocks.is_empty() => {
                (Some(Open::BlockQuote(blocks)), Open::BlockQuote(Vec::new()))
            }
            Open::List { start, items } if !items.is_empty() => {
                let rest = Open::List {
                    start: count_on(start, items.len()),
                    items: Vec::new(),
                };
                (Some(Open::List { start, items }), rest)
            }
            Open::Item {
                task,
                blocks,
                is_rest,
            } if !blocks.is_empty() => {
                let rest = Open::Item {
                    task: None,
                    blocks: Vec::new(),
                    is_rest: true,
                };
                let so_far = Open::Item {
                    task,
                    blocks,
                    is_rest,
                };
                (Some(so_far), rest)
            }
            whole => (None, whole),
        }
    }
}

/// The number a list goes on from after `written` of its items.
fn count_on(start: Option<u64>, written: usize) -> Option<u64> {
    start.map(|first| first.saturating_add(written as u64))
}

impl Builder<'_> {
    /// Put `block` in whatever is open. A list holds items only, so between two of them it is
    /// ended for the block and taken up again after, counting on.
    pub(super) fn push_block(&mut self, block: Block) {
        if let Some(Open::List { start, items }) = self.open.last_mut() {
            if !items.is_empty() {
                let written = Block::List {
                    start: *start,
                    items: std::mem::take(items),
                };
                if let Block::List { items, .. } = &written {
                    *start = count_on(*start, items.len());
                }
                self.holder().push(written);
            }
        }
        self.holder().push(block);
    }

    /// The blocks of the innermost frame that can hold one, or of the document.
    fn holder(&mut self) -> &mut Vec<Block> {
        self.open
            .iter_mut()
            .rev()
            .find_map(Open::blocks)
            .unwrap_or(&mut self.blocks)
    }

    /// A finished item. One that only goes on from before a section is no item of its own.
    pub(super) fn push_item(&mut self, task: Option<bool>, blocks: Vec<Block>, is_rest: bool) {
        match self.open.last_mut() {
            Some(Open::List { items, .. }) if !is_rest => items.push(ListItem { task, blocks }),
            _ => blocks.into_iter().for_each(|block| self.push_block(block)),
        }
    }

    /// Open the section a `<details>` begins.
    pub(super) fn open_section(&mut self, open: bool) {
        self.open.push(Open::Disclosure {
            summary: Vec::new(),
            open,
            body: Vec::new(),
            in_summary: false,
            awaited: self.awaited.len(),
        });
        self.awaited.push(Awaited::Open);
    }

    /// End every section still open in the container that is ending.
    pub(super) fn end_sections(&mut self) {
        while let Some(Open::Disclosure { awaited, .. }) = self.open.last() {
            if let Some(section) = self.awaited.get_mut(*awaited) {
                *section = Awaited::Ended;
            }
            self.close_top();
        }
    }

    /// End the section a `</details>` belongs to, and with it what each container opened in
    /// it holds so far.
    pub(super) fn close_section(&mut self) {
        if self.awaited.pop() != Some(Awaited::Open) {
            return;
        }
        let mut rests = Vec::new();
        while let Some(frame) = self.open.pop() {
            if matches!(frame, Open::Disclosure { .. }) {
                self.close(frame);
                break;
            }
            let (so_far, rest) = frame.split();
            rests.push(rest);
            if let Some(so_far) = so_far {
                self.close(so_far);
            }
        }
        self.open.extend(rests.into_iter().rev());
    }

    /// Begin the `<summary>` of the innermost frame, if that is a section without a label.
    pub(super) fn enter_summary(&mut self) -> bool {
        match self.open.last_mut() {
            Some(Open::Disclosure {
                summary,
                in_summary,
                ..
            }) if !has_label(summary) => {
                *in_summary = true;
                true
            }
            _ => false,
        }
    }

    /// Blocks go in the section again: its `<summary>`, or the raw HTML it is in, has ended.
    pub(super) fn leave_summary(&mut self) {
        if let Some(Open::Disclosure { in_summary, .. }) = self.open.last_mut() {
            *in_summary = false;
        }
    }

    /// Label the innermost frame `text`, if that is a section without a label.
    pub(super) fn label_section(&mut self, text: &str) -> bool {
        match self.open.last_mut() {
            Some(Open::Disclosure { summary, .. }) if !has_label(summary) => {
                // A zero-width span: the label lives inside raw HTML, so no claim is ever
                // mapped onto it, and an extent stated for it would be one the claim mapper
                // might land inside.
                summary.push(Inline::Text {
                    text: text.to_owned(),
                    span: (self.rendered, self.rendered),
                });
                true
            }
            _ => false,
        }
    }

    /// Emit a section, labelled as the preview labels one that names itself nothing.
    pub(super) fn push_section(&mut self, mut summary: Vec<Inline>, open: bool, body: Vec<Block>) {
        if !has_label(&summary) {
            let label = Inline::Text {
                text: crate::renderer::DEFAULT_SUMMARY_LABEL.to_string(),
                span: (self.rendered, self.rendered),
            };
            summary.insert(0, label);
        }
        self.push_block(Block::Disclosure {
            summary,
            open,
            body,
        });
    }
}

/// Whether a `<summary>` has given its words.
fn has_label(summary: &[Inline]) -> bool {
    summary.iter().any(|i| matches!(i, Inline::Text { .. }))
}

#[cfg(test)]
pub(crate) mod tests;

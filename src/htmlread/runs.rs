//! Inline content as a flat list of formatted pieces, folded into nested [`Inline`]s once
//! it is complete.
//!
//! Flat first because that is what makes the result clean: applications split one bold
//! phrase over several elements, and nest the same emphasis two and three deep. Pieces
//! that say the same thing merge, whatever elements said it.

use crate::export::{ImageRef, Inline};
use std::rc::Rc;

/// A link's destination and title.
///
/// `Eq` is what lets two [`Rc`]s of one link compare by address. Every run of text asks
/// whether its link is the last run's, and without it each answer reads the destination
/// through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinkTo {
    pub(super) href: String,
    pub(super) title: Option<String>,
}

/// Every inline property in force at one point.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Format {
    pub(super) link: Option<Rc<LinkTo>>,
    pub(super) struck: bool,
    pub(super) marked: bool,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) raised: bool,
    pub(super) lowered: bool,
    pub(super) code: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Content {
    Text(String),
    Break,
    Image(ImageRef),
    Anchor(String),
}

#[derive(Debug, Clone, PartialEq)]
struct Piece {
    format: Format,
    content: Content,
}

/// The pieces of one paragraph, heading or cell, with whitespace collapsed as they arrive.
#[derive(Debug, Default)]
pub(super) struct Runs {
    pieces: Vec<Piece>,
    /// Nothing has been written since the start, or since the last line break, so a space
    /// here would show nowhere.
    at_line_start: bool,
    /// The last character written was a space.
    after_space: bool,
    /// Something other than a line break has been added.
    has_content: bool,
}

impl Runs {
    pub(super) fn new() -> Self {
        Self {
            at_line_start: true,
            ..Self::default()
        }
    }

    /// Add `text`, whose whitespace runs each become one space. A no-break space counts as
    /// one: these sources use it for padding, and an otherwise empty cell holds one.
    /// Control characters are dropped — none is content, and a text buffer refuses NUL.
    pub(super) fn text(&mut self, format: &Format, text: &str) {
        let mut kept = String::with_capacity(text.len());
        for c in text.chars() {
            if c.is_whitespace() {
                if !self.at_line_start && !self.after_space {
                    kept.push(' ');
                    self.after_space = true;
                }
            } else if !c.is_control() {
                kept.push(c);
                self.at_line_start = false;
                self.after_space = false;
            }
        }
        if kept.is_empty() {
            return;
        }
        match self.pieces.last_mut() {
            Some(Piece {
                format: last,
                content: Content::Text(t),
            }) if last == format => t.push_str(&kept),
            _ => self.push(format, Content::Text(kept)),
        }
    }

    pub(super) fn line_break(&mut self, format: &Format) {
        self.trim_end();
        self.push(format, Content::Break);
        self.at_line_start = true;
        self.after_space = false;
    }

    /// A break that separates two blocks shown on one line, so none at either end.
    pub(super) fn boundary(&mut self) {
        if !self.at_line_start {
            self.line_break(&Format::default());
        }
    }

    pub(super) fn image(&mut self, format: &Format, image: ImageRef) {
        self.push(format, Content::Image(image));
        self.at_line_start = false;
        self.after_space = false;
    }

    pub(super) fn anchor(&mut self, name: String) {
        self.push(&Format::default(), Content::Anchor(name));
    }

    /// Whether nothing but line breaks has been added.
    pub(super) fn is_blank(&self) -> bool {
        !self.has_content
    }

    fn push(&mut self, format: &Format, content: Content) {
        self.has_content |= content != Content::Break;
        self.pieces.push(Piece {
            format: format.clone(),
            content,
        });
    }

    fn trim_end(&mut self) {
        if let Some(Piece {
            content: Content::Text(t),
            ..
        }) = self.pieces.last_mut()
        {
            t.truncate(t.trim_end_matches(' ').len());
            if t.is_empty() {
                self.pieces.pop();
            }
        }
    }

    /// The runs of one line of content, single breaks kept and outer ones dropped.
    pub(super) fn take(&mut self) -> Vec<Inline> {
        self.take_paragraphs()
            .into_iter()
            .reduce(joined)
            .unwrap_or_default()
    }

    /// The same, as separate paragraphs wherever a blank line was made of line breaks.
    pub(super) fn take_paragraphs(&mut self) -> Vec<Vec<Inline>> {
        self.trim_end();
        let pieces = std::mem::take(self).pieces;
        *self = Self::new();
        let is_break = |p: &Piece| p.content == Content::Break;
        let mut paragraphs: Vec<Vec<Piece>> = vec![Vec::new()];
        let mut breaks = 0;
        for piece in pieces {
            if is_break(&piece) {
                breaks += 1;
                continue;
            }
            let current = paragraphs.last_mut().filter(|p| !p.is_empty());
            match (current, breaks) {
                (Some(current), 1) => {
                    current.push(Piece {
                        format: Format::default(),
                        content: Content::Break,
                    });
                    current.push(piece);
                }
                (Some(_), 2..) => paragraphs.push(vec![piece]),
                (Some(current), _) => current.push(piece),
                (None, _) => {
                    if let Some(first) = paragraphs.last_mut() {
                        first.push(piece);
                    }
                }
            }
            breaks = 0;
        }
        paragraphs
            .into_iter()
            .filter(|p| !p.is_empty())
            .map(|p| nest(&p, Level::Link))
            .collect()
    }
}

fn joined(mut first: Vec<Inline>, second: Vec<Inline>) -> Vec<Inline> {
    first.push(Inline::Break);
    first.extend(second);
    first
}

/// The order properties nest in, outermost first. Strikethrough and highlight are outside
/// bold and italic because this application's own spelling of them may enclose other
/// markup, while a superscript's may not.
#[derive(Debug, Clone, Copy)]
enum Level {
    Link,
    Struck,
    Marked,
    Bold,
    Italic,
    Raised,
    Lowered,
    Leaf,
}

impl Level {
    fn inner(self) -> Self {
        match self {
            Self::Link => Self::Struck,
            Self::Struck => Self::Marked,
            Self::Marked => Self::Bold,
            Self::Bold => Self::Italic,
            Self::Italic => Self::Raised,
            Self::Raised => Self::Lowered,
            Self::Lowered | Self::Leaf => Self::Leaf,
        }
    }

    /// Whether two neighbouring pieces agree at this level.
    fn same(self, a: &Format, b: &Format) -> bool {
        match self {
            Self::Link => a.link == b.link,
            Self::Struck => a.struck == b.struck,
            Self::Marked => a.marked == b.marked,
            Self::Bold => a.bold == b.bold,
            Self::Italic => a.italic == b.italic,
            Self::Raised => a.raised == b.raised,
            Self::Lowered => a.lowered == b.lowered,
            Self::Leaf => a.code == b.code,
        }
    }

    /// `inner`, wrapped in what `format` says at this level.
    fn wrap(self, format: &Format, inner: Vec<Inline>) -> Vec<Inline> {
        match self {
            Self::Link => match &format.link {
                Some(to) => vec![Inline::Link {
                    href: to.href.clone(),
                    title: to.title.clone(),
                    inner,
                }],
                None => inner,
            },
            Self::Struck if format.struck => vec![Inline::Strikethrough(inner)],
            Self::Marked if format.marked => vec![Inline::Highlight(inner)],
            Self::Bold if format.bold => vec![Inline::Strong(inner)],
            Self::Italic if format.italic => vec![Inline::Emphasis(inner)],
            Self::Raised if format.raised => vec![Inline::Superscript(inner)],
            Self::Lowered if format.lowered => vec![Inline::Subscript(inner)],
            _ => inner,
        }
    }
}

fn nest(pieces: &[Piece], level: Level) -> Vec<Inline> {
    let mut out = Vec::new();
    for group in pieces.chunk_by(|a, b| level.same(&a.format, &b.format)) {
        let inner = match level {
            Level::Leaf => leaves(group),
            _ => nest(group, level.inner()),
        };
        out.extend(level.wrap(&group[0].format, inner));
    }
    out
}

/// The model's text and code carry their offsets in a source document, for placing
/// annotations. HTML has neither, and nothing else reads them.
const NO_SPAN: (i32, i32) = (0, 0);

fn leaves(group: &[Piece]) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    for piece in group {
        let code = piece.format.code;
        match (&piece.content, out.last_mut()) {
            (Content::Text(t), Some(Inline::Code { text, .. })) if code => text.push_str(t),
            (Content::Text(t), Some(Inline::Text { text, .. })) if !code => text.push_str(t),
            (Content::Text(t), _) if code => out.push(Inline::Code {
                text: t.clone(),
                span: NO_SPAN,
            }),
            (Content::Text(t), _) => out.push(Inline::Text {
                text: t.clone(),
                span: NO_SPAN,
            }),
            (Content::Break, _) => out.push(Inline::Break),
            (Content::Image(image), _) => out.push(Inline::Image(image.clone())),
            (Content::Anchor(name), _) => out.push(Inline::Anchor(name.clone())),
        }
    }
    out
}

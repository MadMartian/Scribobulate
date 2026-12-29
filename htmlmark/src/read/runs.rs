//! Inline content as a flat list of formatted pieces, folded into nested [`Inline`]s once
//! it is complete.
//!
//! Flat first because that is what makes the result clean: applications split one bold
//! phrase over several elements, and nest the same emphasis two and three deep. Pieces
//! that say the same thing merge, whatever elements said it.

use crate::model::{ImageRef, Inline};
use crate::work::charge;
use std::cell::Cell;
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

/// How many more bytes of link destinations and titles a page may write.
///
/// A link in Markdown ends with its paragraph or its cell, and at a line break of a kind
/// the page did not spell as an element, so one link may be written many times over. Each
/// copy is charged as it is made, whatever made it; one that cannot be paid for is its
/// text alone.
#[derive(Debug)]
pub(super) struct LinkBudget {
    left: Cell<usize>,
    refused: Cell<usize>,
}

impl LinkBudget {
    pub(super) fn new(bytes: usize) -> Rc<Self> {
        Rc::new(Self {
            left: Cell::new(bytes),
            refused: Cell::new(0),
        })
    }

    /// How many copies could not be paid for.
    pub(super) fn refused(&self) -> usize {
        self.refused.get()
    }

    fn affords(&self, to: &LinkTo) -> bool {
        let cost = to.href.len() + to.title.as_ref().map_or(0, String::len);
        let left = self.left.get().checked_sub(cost);
        match left {
            Some(left) => self.left.set(left),
            None => self.refused.set(self.refused.get() + 1),
        }
        left.is_some()
    }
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

/// The characters of code: as written, but for the no-break spaces that stand for plain
/// ones and the control characters a text buffer refuses.
pub(super) fn code_chars(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .map(|c| if c == '\u{a0}' { ' ' } else { c })
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control())
}

/// The pieces of one paragraph, heading or cell, with whitespace collapsed as they arrive.
#[derive(Debug)]
pub(super) struct Runs {
    links: Rc<LinkBudget>,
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
    pub(super) fn new(links: &Rc<LinkBudget>) -> Self {
        Self {
            links: Rc::clone(links),
            pieces: Vec::new(),
            at_line_start: true,
            after_space: false,
            has_content: false,
        }
    }

    /// Add `text`, whose whitespace runs each become one space. A no-break space counts as
    /// one: these sources use it for padding, and an otherwise empty cell holds one.
    /// Control characters are dropped — none is content, and a text buffer refuses NUL.
    pub(super) fn text(&mut self, format: &Format, text: &str) {
        charge(text.len());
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
        if !kept.is_empty() {
            self.add_text(format, kept);
        }
    }

    fn add_text(&mut self, format: &Format, kept: String) {
        // Code carries none of these, and is not to be cut where one begins.
        let code = Format {
            struck: false,
            marked: false,
            raised: false,
            lowered: false,
            ..format.clone()
        };
        let format = if format.code { &code } else { format };
        match self.pieces.last_mut() {
            Some(Piece {
                format: last,
                content: Content::Text(t),
            }) if last == format => t.push_str(&kept),
            _ => self.push(format, Content::Text(kept)),
        }
    }

    /// Add `text`, one line of code, with its spaces as written.
    pub(super) fn verbatim(&mut self, format: &Format, text: &str) {
        let kept: String = code_chars(text).collect();
        if !kept.is_empty() {
            self.at_line_start = false;
            self.after_space = false;
            self.add_text(format, kept);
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
        let fresh = Self::new(&self.links);
        let pieces = std::mem::replace(self, fresh).pieces;
        charge(pieces.len());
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
            .map(|p| nest(&p, Level::Link, &self.links))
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
    fn wrap(self, format: &Format, inner: Vec<Inline>, links: &LinkBudget) -> Vec<Inline> {
        match self {
            Self::Link => match &format.link {
                Some(to) if links.affords(to) => vec![Inline::Link {
                    href: to.href.clone(),
                    title: to.title.clone(),
                    inner,
                }],
                _ => inner,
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

fn nest(pieces: &[Piece], level: Level, links: &LinkBudget) -> Vec<Inline> {
    charge(pieces.len());
    let mut out = Vec::new();
    for group in pieces.chunk_by(|a, b| level.same(&a.format, &b.format)) {
        let inner = match level {
            Level::Leaf => leaves(group),
            _ => nest(group, level.inner(), links),
        };
        out.extend(level.wrap(&group[0].format, inner, links));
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

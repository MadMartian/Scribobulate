//! Inline content on one Markdown line, or on several joined by hard breaks.

use super::escape;
use crate::export::{ImageRef, ImageSource, Inline};

/// Where a line stands, which decides what a break becomes and what its ends may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Paragraph,
    Heading,
    Cell,
}

/// Write `inlines` as they read in `place`.
pub(super) fn line(inlines: &[Inline], place: Place) -> String {
    let mut line = Line {
        out: String::new(),
        place,
        tight: false,
        emphasis: Vec::new(),
        run: None,
    };
    line.inlines(inlines, None);
    match place {
        Place::Paragraph => line
            .out
            .trim()
            .split(HARD_BREAK)
            .enumerate()
            .map(|(index, l)| escape::line_start(l.trim_start(), index > 0))
            .collect::<Vec<_>>()
            .join(HARD_BREAK),
        Place::Heading => escape::heading_end(line.out.trim()),
        // A row is cut at its pipes before anything in it is read, code included.
        Place::Cell => line.out.trim().replace('|', "\\|"),
    }
}

const HARD_BREAK: &str = "\\\n";

/// A cell's line break. A table row is one line, so this is the only spelling there is;
/// the space keeps the words apart where the tag is not read, as in this application's
/// own preview.
const CELL_BREAK: &str = " <br>";

pub(super) struct Line {
    out: String,
    place: Place,
    /// Inside one of this application's own constructs, which do not nest.
    tight: bool,
    /// The emphasis marks open here. One inside another of its kind says nothing more, and
    /// two single marks side by side are read as a double one.
    emphasis: Vec<&'static str>,
    /// Where emphasis marks were last written, and the character before them. Marks side
    /// by side are read as one run, so what stands before the second pair is what stands
    /// before the first.
    run: Option<(usize, Option<char>)>,
}

impl Line {
    /// The text of `inlines` alone.
    pub(super) fn plain(inlines: &[Inline]) -> String {
        let mut out = String::new();
        for inline in inlines {
            match inline {
                Inline::Text { text, .. } | Inline::Code { text, .. } => out.push_str(text),
                Inline::Image(image) => out.push_str(&image.alt),
                Inline::Break => out.push(' '),
                Inline::Anchor(_) => {}
                _ => out.push_str(&Self::plain(inline.nested().map_or(&[], Vec::as_slice))),
            }
        }
        out
    }

    /// `next` is the character that follows the last of `inlines`, where it is known.
    fn inlines(&mut self, inlines: &[Inline], next: Option<char>) {
        for (index, inline) in inlines.iter().enumerate() {
            let next = first_char(&inlines[index + 1..]).or(next);
            self.inline(inline, next);
        }
    }

    fn inline(&mut self, inline: &Inline, next: Option<char>) {
        match inline {
            Inline::Text { text, .. } => escape::text(text, &mut self.out),
            Inline::Code { text, .. } => self.code(text),
            Inline::Emphasis(inner) => self.emphasised("*", inner, next),
            Inline::Strong(inner) => self.emphasised("**", inner, next),
            Inline::Strikethrough(inner) => self.fenced("~~", inner, next),
            Inline::Highlight(inner) => self.fenced("==", inner, next),
            Inline::Superscript(inner) => self.raised("^", inner, next),
            Inline::Subscript(inner) => self.raised("~", inner, next),
            // A link nobody could see or click is only its whitespace.
            Inline::Link { inner, .. } if !shows_something(inner) => self.inlines(inner, next),
            Inline::Link { href, title, inner } => {
                self.before_bracket();
                self.out.push('[');
                self.inlines(inner, Some(']'));
                self.target(href, title.as_deref());
            }
            Inline::Image(image) => self.image(image),
            Inline::Break => self.line_break(),
            Inline::Anchor(name) => {
                self.out.push_str(&format!(
                    "<a id=\"{}\"></a>",
                    crate::export::html::escape(name)
                ));
            }
            // What a review marked is content; that it was marked is not written.
            Inline::Claim { inner, .. } => self.inlines(inner, next),
        }
    }

    fn line_break(&mut self) {
        let kept = self.out.trim_end_matches(' ').len();
        self.out.truncate(kept);
        self.out.push_str(match self.place {
            Place::Paragraph => HARD_BREAK,
            Place::Heading => " ",
            Place::Cell => CELL_BREAK,
        });
    }

    /// `!` before a bracket makes an image of a link.
    fn before_bracket(&mut self) {
        if self.out.ends_with('!') {
            self.out.pop();
            self.out.push_str("\\!");
        }
    }

    fn target(&mut self, destination: &str, title: Option<&str>) {
        self.out.push_str("](");
        self.out.push_str(&escape::destination(destination));
        if let Some(title) = title {
            self.out.push(' ');
            self.out.push_str(&escape::title(title));
        }
        self.out.push(')');
    }

    fn image(&mut self, image: &ImageRef) {
        // One that is not referred to by an address has nothing to point at here.
        let ImageSource::Remote(destination) = &image.source else {
            escape::text(&image.alt, &mut self.out);
            return;
        };
        self.out.push_str("![");
        escape::text(&image.alt, &mut self.out);
        self.target(destination, image.title.as_deref());
    }

    fn code(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let fence = "`".repeat(escape::longest_run(text, '`') + 1);
        // One space each side is taken off again, so one is added where the content needs
        // it: against a backtick of its own, or around spaces that would be taken.
        let spaced = text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty();
        let pad = if text.starts_with('`') || text.ends_with('`') || spaced {
            " "
        } else {
            ""
        };
        let text = text.replace(['\n', '\r'], " ");
        self.out
            .push_str(&format!("{fence}{pad}{text}{pad}{fence}"));
    }

    /// Emphasis or strong, which a parser reads only where the marks stand against the
    /// right characters.
    fn emphasised(&mut self, mark: &'static str, inner: &[Inline], next: Option<char>) {
        if self.emphasis.contains(&mark) {
            self.inlines(inner, next);
            return;
        }
        // Inside other emphasis, marks that could as well close as open may be paired with
        // the outer ones.
        let allowed = if self.emphasis.is_empty() {
            allows_marks
        } else {
            allows_only_marks
        };
        self.emphasis.push(mark);
        let fits = |before, content: &str, after| {
            allowed(before, content.chars().next()) && allowed(after, content.chars().next_back())
        };
        self.marked(mark, inner, next, next, fits);
        self.emphasis.pop();
    }

    /// Strikethrough or highlight, which may hold other markup but not begin or end with
    /// something that is not text.
    fn fenced(&mut self, mark: &str, inner: &[Inline], next: Option<char>) {
        let is_usable =
            is_text(inner.first(), <[Inline]>::first) && is_text(inner.last(), <[Inline]>::last);
        self.own(mark, inner, next, is_usable, |_| true);
    }

    /// Superscript or subscript: no space inside, and no other markup either.
    fn raised(&mut self, mark: &str, inner: &[Inline], next: Option<char>) {
        let is_usable = matches!(inner, [Inline::Text { .. }]);
        self.own(mark, inner, next, is_usable, |content| {
            !content.contains(char::is_whitespace)
        });
    }

    fn own(
        &mut self,
        mark: &str,
        inner: &[Inline],
        next: Option<char>,
        is_usable: bool,
        fits: impl Fn(&str) -> bool,
    ) {
        if self.tight || !is_usable {
            self.inlines(inner, next);
            return;
        }
        self.tight = true;
        self.marked(mark, inner, next, mark.chars().next(), |_, content, _| {
            fits(content)
        });
        self.tight = false;
    }

    /// Write `inner` between two `mark`s when `fits` says the marks would be read, given
    /// the characters either side of them, and by itself when they would not. Spaces at
    /// either end of it are written outside the marks, which do not open before one or
    /// close after one.
    ///
    /// `next` follows the closing mark, and `inner_next` the last of `inner`.
    fn marked(
        &mut self,
        mark: &str,
        inner: &[Inline],
        next: Option<char>,
        inner_next: Option<char>,
        fits: impl Fn(Option<char>, &str, Option<char>) -> bool,
    ) {
        if self.joins_closed_marks(mark) {
            self.inlines(inner, next);
            return;
        }
        let start = self.out.len();
        let before = self.before_marks();
        // Written after its mark, so that each part of it sees what will stand before it.
        self.out.push_str(mark);
        let inner_start = self.out.len();
        if mark.starts_with('*') {
            self.run = Some((inner_start, before));
        }
        self.inlines(inner, inner_next);
        let written = self.out.split_off(inner_start);
        self.out.truncate(start);

        let content = written.trim_matches(' ');
        if content.is_empty() {
            self.out.push_str(&written);
            return;
        }
        let (lead, rest) = written.split_at(written.len() - written.trim_start_matches(' ').len());
        let trail = &rest[content.len()..];
        let before = if lead.is_empty() { before } else { Some(' ') };
        let after = if trail.is_empty() { next } else { Some(' ') };
        if fits(before, content, after) {
            let marked = format!("{lead}{mark}{content}{mark}{trail}");
            self.out.push_str(&marked);
        } else {
            self.inlines(inner, next);
        }
    }

    /// The character a parser sees before marks written here.
    fn before_marks(&self) -> Option<char> {
        match self.run {
            Some((at, before)) if at == self.out.len() => before,
            _ => self.out.chars().next_back(),
        }
    }

    /// Whether marks have just closed here that `mark` would be read as more of.
    fn joins_closed_marks(&self, mark: &str) -> bool {
        let is_run_start = self.run.is_some_and(|(at, _)| at == self.out.len());
        let Some(before) = mark.chars().next().and_then(|c| self.out.strip_suffix(c)) else {
            return false;
        };
        let backslashes = before.len() - before.trim_end_matches('\\').len();
        !is_run_start && backslashes % 2 == 0
    }
}

/// Stands for a neighbour that is not worth finding out: emphasis that is read beside a
/// letter is read beside anything.
const WORST_CASE: char = 'a';

/// Whether emphasis marks between `outside` and `inside` are read as marks: beside a
/// letter they need a letter within.
///
/// Stricter than CommonMark, which also counts punctuation beyond ASCII; where parsers
/// disagree about a character, this assumes the worse answer.
fn allows_marks(outside: Option<char>, inside: Option<char>) -> bool {
    outside.is_none_or(|c| c.is_whitespace() || c.is_ascii_punctuation())
        || inside.is_some_and(char::is_alphanumeric)
}

/// Whether marks between `outside` and `inside` can be read in that direction alone.
fn allows_only_marks(outside: Option<char>, inside: Option<char>) -> bool {
    outside.is_none_or(char::is_whitespace)
        || outside.is_some_and(|c| c.is_ascii_punctuation())
            && inside.is_some_and(char::is_alphanumeric)
}

/// The first character `inlines` will write, where that is simply known.
fn first_char(inlines: &[Inline]) -> Option<char> {
    inlines.iter().find_map(|inline| match inline {
        Inline::Text { text, .. } => text.chars().next(),
        Inline::Code { .. } => Some('`'),
        Inline::Link { .. } => Some('['),
        Inline::Image(_) => Some('!'),
        Inline::Break => Some(' '),
        Inline::Anchor(_) => Some('<'),
        Inline::Emphasis(_)
        | Inline::Strong(_)
        | Inline::Strikethrough(_)
        | Inline::Superscript(_)
        | Inline::Subscript(_)
        | Inline::Highlight(_)
        | Inline::Claim { .. } => Some(WORST_CASE),
    })
}

/// Whether `inline` comes down to text at the end `pick` looks from.
fn is_text(inline: Option<&Inline>, pick: fn(&[Inline]) -> Option<&Inline>) -> bool {
    match inline {
        Some(Inline::Text { .. }) => true,
        Some(other) => other
            .nested()
            .is_some_and(|inner| is_text(pick(inner), pick)),
        None => false,
    }
}

fn shows_something(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Text { text, .. } | Inline::Code { text, .. } => !text.trim().is_empty(),
        Inline::Image(_) => true,
        _ => inline.nested().is_some_and(|inner| shows_something(inner)),
    })
}

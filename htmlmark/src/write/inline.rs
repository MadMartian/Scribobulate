//! Inline content on one Markdown line, or on several joined by hard breaks.

use super::escape;
use crate::model::{ImageRef, ImageSource, Inline};
use crate::work::charge;

/// Where a line stands, which decides what a break becomes and what its ends may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Paragraph,
    Heading,
    Cell,
}

/// How inline code is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    AsCode,
    /// As escaped text, `$` as well, so that nothing in it depends on being read as code.
    AsText,
}

/// Write `inlines` as they read in `place`, on lines of their own.
pub(super) fn line(inlines: &[Inline], place: Place) -> String {
    line_between(None, inlines, None, place, Code::AsCode)
}

/// The same, where `before` and `after` already stand on the line either side of them.
pub(super) fn line_between(
    before: Option<char>,
    inlines: &[Inline],
    after: Option<char>,
    place: Place,
    code: Code,
) -> String {
    let mut line = Line {
        before,
        writes_code: code == Code::AsCode,
        escapes_dollars: code == Code::AsText || may_lose_code(inlines),
        out: String::new(),
        place,
        tight: false,
        emphasis: Vec::new(),
        run: None,
        code: None,
        closed: None,
    };
    line.inlines(inlines, after);
    charge(line.out.len());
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
/// the space keeps the words apart in a tool that does not read the tag.
const CELL_BREAK: &str = " <br>";

struct Line {
    /// What stands on the line already.
    before: Option<char>,
    writes_code: bool,
    /// The annotation scan reads mathematics, so a `$` in text would pair with another past
    /// the start of some code, and what that code holds would be live text.
    escapes_dollars: bool,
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
    code: Option<LastCode>,
    /// Emphasis last closed, outside any other: where it ended, and its marks.
    closed: Option<(usize, String)>,
}

/// The last code span written.
#[derive(Clone)]
struct LastCode {
    start: usize,
    end: usize,
    /// What it holds, unless that is past [`MAX_MERGED_CODE`].
    text: Option<String>,
}

/// The longest code span, in bytes, that another is merged into. Each merge writes the span
/// again, so without an end to it many in a row would cost their square.
const MAX_MERGED_CODE: usize = 1024;

impl Line {
    /// `next` is the character that follows the last of `inlines`, where it is known.
    fn inlines(&mut self, inlines: &[Inline], next: Option<char>) {
        for (index, inline) in inlines.iter().enumerate() {
            charge(1);
            let next = first_char(&inlines[index + 1..]).or(next);
            self.inline(inline, next);
        }
    }

    fn inline(&mut self, inline: &Inline, next: Option<char>) {
        match inline {
            Inline::Text { text, .. } => self.text(text),
            Inline::Code { text, .. } if !self.writes_code => self.text(text),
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
                let (start, run, code) = (self.out.len(), self.run, self.code.clone());
                self.out.push('[');
                self.inlines(inner, Some(']'));
                let opens_line = self.out[..start].trim().is_empty();
                charge(self.out.len() - start);
                if opens_line && defines_a_reference(&self.out[start + 1..]) {
                    self.out.truncate(start);
                    (self.run, self.code) = (run, code);
                    self.inlines(inner, next);
                    return;
                }
                self.target(href, title.as_deref());
            }
            Inline::Image(image) => self.image(image),
            Inline::Break => self.line_break(),
            Inline::Anchor(name) => {
                self.out.push_str(&format!(
                    "<a id=\"{}\"></a>",
                    escape::html(name).replace('"', "&quot;")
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
        let start = self.out.len();
        self.out.push_str("](");
        self.out.push_str(&escape::destination(destination));
        if let Some(title) = title {
            self.out.push(' ');
            self.out.push_str(&escape::title(title));
        }
        self.out.push(')');
        self.escape_dollars_from(start);
    }

    fn text(&mut self, text: &str) {
        let start = self.out.len();
        escape::text(text, &mut self.out);
        self.escape_dollars_from(start);
    }

    fn escape_dollars_from(&mut self, start: usize) {
        charge(self.out.len() - start);
        if self.escapes_dollars && self.out[start..].contains('$') {
            let escaped = self.out[start..].replace('$', "\\$");
            self.out.truncate(start);
            self.out.push_str(&escaped);
        }
    }

    fn image(&mut self, image: &ImageRef) {
        // One that is not referred to by an address has nothing to point at here.
        let ImageSource::Remote(destination) = &image.source else {
            self.text(&image.alt);
            return;
        };
        self.out.push_str("![");
        self.text(&image.alt);
        self.target(destination, image.title.as_deref());
    }

    /// Two spans side by side would be read as one that holds the backticks between them, and
    /// everything after as code where it is text. They are two only because a format of one
    /// could not be written, so they are written as one.
    fn code(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let at = self.out.len();
        match self.code.take().filter(|last| last.end == at) {
            Some(LastCode {
                start,
                text: Some(before),
                ..
            }) => {
                self.out.truncate(start);
                self.code_alone(&(before + text));
            }
            Some(_) => {
                self.out.push(' ');
                self.code_alone(text);
            }
            None => self.code_alone(text),
        }
    }

    fn code_alone(&mut self, text: &str) {
        charge(text.len());
        let start = self.out.len();
        let fence = "`".repeat(escape::longest_run(text, '`') + 1);
        // One space each side is taken off again, so one is added where the content needs
        // it: against a backtick of its own, or around spaces that would be taken.
        let spaced = text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty();
        let pad = if text.starts_with('`') || text.ends_with('`') || spaced {
            " "
        } else {
            ""
        };
        let shown = text.replace(['\n', '\r'], " ");
        self.out
            .push_str(&format!("{fence}{pad}{shown}{pad}{fence}"));
        self.code = Some(LastCode {
            start,
            end: self.out.len(),
            text: (text.len() <= MAX_MERGED_CODE).then(|| text.to_owned()),
        });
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
        // Spaces at the ends are written outside the marks, so they are not what is there.
        let ends = trimmed(inner);
        let is_usable = is_text(ends.first(), |i| trimmed(i).first())
            && is_text(ends.last(), |i| trimmed(i).last())
            // After a brace these marks would open a review annotation.
            && !self.out.ends_with('{');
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
            // A brace before the closing marks opens an annotation as one before the opening
            // marks does, and a character like theirs would be read as one of them.
            fits(content) && !content.ends_with('{') && !ends_as(mark, content)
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
        let joins = self.joins_closed_marks(mark);
        let (run, code, closed) = (self.run, self.code.clone(), self.closed.take());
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
        // Known by their positions alone, which something else may reach now.
        (self.run, self.code, self.closed) = (run, code, closed);

        let content = written.trim_matches(' ');
        if content.is_empty() {
            self.out.push_str(&written);
            return;
        }
        let (lead, rest) = written.split_at(written.len() - written.trim_start_matches(' ').len());
        let trail = &rest[content.len()..];
        let before = if lead.is_empty() { before } else { Some(' ') };
        let after = if trail.is_empty() { next } else { Some(' ') };
        // Marks that would be read as more of those before them need a space between.
        let is_apart = !joins || !lead.is_empty() || self.follows_closed(mark, content);
        if is_apart && fits(before, content, after) {
            let marked = format!("{lead}{mark}{content}{mark}");
            self.out.push_str(&marked);
            if mark.starts_with('*') && self.emphasis.len() == 1 && !content.ends_with('*') {
                self.closed = Some((self.out.len(), mark.to_owned()));
            }
            self.out.push_str(trail);
        } else {
            self.inlines(inner, next);
        }
    }

    /// Whether `mark` before `content` can stand against marks just closed, because the two
    /// are of different lengths and letters stand either side: of the three stars in
    /// `**a***b*`, a parser closes with the first two and opens with the last.
    fn follows_closed(&self, mark: &str, content: &str) -> bool {
        let Some((end, closed)) = &self.closed else {
            return false;
        };
        let last = self.out.trim_end_matches('*').chars().next_back();
        *end == self.out.len()
            && closed != mark
            && self.emphasis.len() == 1
            && last.is_some_and(char::is_alphanumeric)
            && content.starts_with(char::is_alphanumeric)
            && content.ends_with(char::is_alphanumeric)
    }

    /// The character a parser sees before marks written here.
    fn before_marks(&self) -> Option<char> {
        match self.run {
            Some((at, before)) if at == self.out.len() => before,
            _ => self.out.chars().next_back().or(self.before),
        }
    }

    /// Whether marks have just closed here that `mark` would be read as more of.
    fn joins_closed_marks(&self, mark: &str) -> bool {
        let is_run_start = self.run.is_some_and(|(at, _)| at == self.out.len());
        if self.out.is_empty() && self.before.is_some() && self.before == mark.chars().next() {
            return true;
        }
        !is_run_start && ends_as(mark, &self.out)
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
    inlines.iter().find_map(|inline| {
        charge(1);
        match inline {
            Inline::Text { text, .. } => text.chars().next(),
            Inline::Code { .. } => Some('`'),
            Inline::Link { .. } => Some('['),
            Inline::Image(_) => Some('!'),
            Inline::Break => Some(' '),
            Inline::Anchor(_) => Some('<'),
            Inline::Emphasis(inner)
            | Inline::Strong(inner)
            | Inline::Strikethrough(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
            | Inline::Highlight(inner)
            | Inline::Claim { inner, .. } => {
                // A space is written before the marks.
                let first = first_char(inner);
                Some(first.filter(|c| *c == ' ').unwrap_or(WORST_CASE))
            }
        }
    })
}

/// Whether `content` ends with the character `mark` is made of, unescaped.
fn ends_as(mark: &str, content: &str) -> bool {
    let Some(before) = mark.chars().next().and_then(|c| content.strip_suffix(c)) else {
        return false;
    };
    let backslashes = before.len() - before.trim_end_matches('\\').len();
    backslashes % 2 == 0
}

/// Whether a line that starts with a bracket and then `label` is read as a link reference
/// definition, which shows nothing. Only code can hold the `]:` that does it, because
/// there it cannot be escaped.
fn defines_a_reference(label: &str) -> bool {
    label.match_indices("]:").any(|(at, _)| {
        let before = &label[..at];
        (before.len() - before.trim_end_matches('\\').len()).is_multiple_of(2)
    })
}

/// Whether code here holds what would matter if it were not read as code.
fn may_lose_code(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Code { text, .. } => text.contains(['$', '{']),
        other => other.nested().is_some_and(|inner| may_lose_code(inner)),
    })
}

/// `inlines` without the spaces at either end.
fn trimmed(inlines: &[Inline]) -> &[Inline] {
    let shows = |inline: &Inline| shows_something(std::slice::from_ref(inline));
    let first = inlines.iter().position(shows).unwrap_or_default();
    let end = inlines.iter().rposition(shows).map_or(first, |at| at + 1);
    &inlines[first..end]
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

pub(super) fn shows_something(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Text { text, .. } | Inline::Code { text, .. } => !text.trim().is_empty(),
        Inline::Image(_) => true,
        _ => inline.nested().is_some_and(|inner| shows_something(inner)),
    })
}

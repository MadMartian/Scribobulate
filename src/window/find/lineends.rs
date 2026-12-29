//! The editor's own match list: what a regular expression finds there, and every replacement
//! (TDD 11.26, 11.27).
//!
//! **A regular expression is searched by this module, in every document**, so that one list
//! answers for the count, the highlight, the steps and both kinds of Replace. The editor's
//! engine checks each match again, alone, as it replaces it: a match that needed the text
//! after it, or that an earlier replacement had changed the surroundings of, is then missed or
//! replaced wrongly. **No replacement is made by the engine**, of a literal query either,
//! whose matches are asked of it first and replaced from the end.
//!
//! In a document whose lines end in `\r\n` the reader does not see that such an ending is two
//! characters, and a regular expression run on the buffer does: `\n` is the second of them, a
//! lookbehind finds the first in front of it, and `[^\n]*` takes the first with the rest of
//! the line. So it is run on [the same text with `\n` endings](LfText), and what it finds is
//! mapped back. A match then holds an ending whole or not at all, and lookarounds and captured
//! groups see what they see in the LF document. A query that names the `\r` itself, and not as
//! an optional one, means it, and is run on the buffer's text as it is.
//!
//! The engine stays in charge of the highlight wherever it finds the same matches (nearly every
//! query): it lights only the lines on screen, and a document can hold a match in every word.

use super::matcher::Matcher;
use super::*;
use crate::saferizer::regex_match;
use gtk::glib::{GString, MatchInfo, RegexMatchFlags};
use std::cell::RefCell;
use std::ops::ControlFlow;

/// A match, in buffer chars.
type Span = (i32, i32);

/// A document's text with every `\r\n` made `\n`, and the way back.
struct LfText {
    text: GString,
    /// Every `\n` of `text`, by its byte, and whether the document has a `\r\n` there. Empty
    /// for a text [as it is](Self::as_it_is).
    endings: Vec<(usize, bool)>,
}

impl LfText {
    /// `document` with LF endings. One without a `\r\n` is [as it is](Self::as_it_is).
    /// `None` only for a text holding a NUL, which no document does (TDD 1.4a).
    fn of(document: &str) -> Option<Self> {
        let Some(first) = document.find("\r\n") else {
            return Self::as_it_is(document);
        };
        let mut text = String::with_capacity(document.len());
        let mut endings: Vec<_> = (document[..first].match_indices('\n'))
            .map(|(at, _)| (at, false))
            .collect();
        for line in document.split_inclusive('\n') {
            let whole = line.strip_suffix("\r\n");
            text.push_str(whole.unwrap_or(line));
            if whole.is_some() {
                text.push('\n');
            }
            if line.ends_with('\n') && text.len() > first {
                endings.push((text.len() - 1, whole.is_some()));
            }
        }
        let text = GString::from_string_checked(text).ok()?;
        Some(Self { text, endings })
    }

    /// The document's own text, for a query that names the `\r`, and for a document with no
    /// `\r\n` in it.
    fn as_it_is(document: &str) -> Option<Self> {
        Some(Self {
            text: GString::from_string_checked(document.to_string()).ok()?,
            endings: Vec::new(),
        })
    }

    /// `text`, put in at byte `at`, with its line breaks as the line it goes in ends.
    fn fitted(&self, text: &str, at: usize) -> String {
        if self.endings.is_empty() {
            return text.to_string(); // as the reader says it
        }
        fitted_to(text, self.ending_at(at))
    }

    /// Whether byte `at` lies between a `\r` and its `\n`, which only a text as it is has.
    fn is_inside_ending(&self, at: usize) -> bool {
        self.text[..at].ends_with('\r') && self.text[at..].starts_with('\n')
    }

    /// The ending a line break put in at byte `at` takes: that of the line it is put in, or on
    /// a last line without one, of the line before.
    fn ending_at(&self, at: usize) -> &'static str {
        let next = self.endings.partition_point(|&(ending, _)| ending < at);
        match self.endings.get(next).or(self.endings.last()) {
            Some((_, true)) => "\r\n",
            _ => "\n",
        }
    }
}

/// `text` with every line break in it, however it is spelt, made `ending`. A lone `\r` is one:
/// the buffer makes a `\n` of it as it goes in.
fn fitted_to(text: &str, ending: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.replace('\n', ending)
}

/// Turns ascending bytes of an [`LfText`] into chars of the document, in one walk of it.
struct Places<'a> {
    lf: &'a LfText,
    byte: usize,
    char: i32,
    ending: usize,
}

impl<'a> Places<'a> {
    fn new(lf: &'a LfText) -> Self {
        Self {
            lf,
            byte: 0,
            char: 0,
            ending: 0,
        }
    }

    fn at(&mut self, byte: usize) -> i32 {
        self.char += self.lf.text[self.byte..byte].chars().count() as i32;
        self.byte = byte;
        while let Some((_, crlf)) = (self.lf.endings.get(self.ending)).filter(|(at, _)| *at < byte)
        {
            self.char += i32::from(*crlf);
            self.ending += 1;
        }
        self.char
    }
}

/// Every match in `text`, as bytes and, for a regular expression, with what
/// it captured. An empty match is passed over, as the engine passes it over.
fn each_match(
    matcher: &Matcher,
    text: &GString,
    mut found: impl FnMut(std::ops::Range<usize>, Option<&MatchInfo>) -> ControlFlow<()>,
) {
    let Matcher::Regex(re) = matcher else {
        let mut all = matcher.ranges(text).into_iter();
        let _ = all.try_for_each(|m| found(m.start..m.end, None));
        return;
    };
    // An error is a pattern that asks too much of the text (a backtracking limit): the matches
    // before it stand.
    let subject = text.as_gstr();
    let Ok(info) = regex_match::match_full(re, subject, RegexMatchFlags::NOTEMPTY) else {
        return;
    };
    let mut past = 0;
    while info.matches() {
        let Some((Ok(start), Ok(end))) =
            (info.fetch_pos(0)).map(|(start, end)| (usize::try_from(start), usize::try_from(end)))
        else {
            break;
        };
        // `\K` in a lookahead ends a match before it starts, and `\C` inside a character:
        // neither is a place in the document.
        let placed = past <= start
            && start <= end
            && text.is_char_boundary(start)
            && text.is_char_boundary(end);
        if !placed {
            break;
        }
        past = end;
        if found(start..end, Some(&info)).is_break() || info.next().is_err() {
            break;
        }
    }
}

/// [`each_match`] of the document that lies inside `within`, or every one, with its place there
/// too. The whole text is searched for either: a passage narrows what is found, and does not
/// change it.
fn each_match_in(
    matcher: &Matcher,
    lf: &LfText,
    within: Option<Span>,
    mut found: impl FnMut(Span, usize, Option<&MatchInfo>) -> ControlFlow<()>,
) {
    let mut places = Places::new(lf);
    each_match(matcher, &lf.text, |bytes, info| {
        let span = (places.at(bytes.start), places.at(bytes.end));
        match within {
            Some((_, hi)) if span.0 >= hi => ControlFlow::Break(()),
            Some((lo, hi)) if !scope::editor_match_is_inside(span.0, span.1, lo, hi) => {
                ControlFlow::Continue(())
            }
            _ => found(span, bytes.start, info),
        }
    });
}

/// The length of the carriage return that `query` begins with, as itself or as one of a regular
/// expression's escapes for it, given the number of groups it captures. `\R`, which is any line
/// ending, is none.
fn cr_at_start(query: &str, groups: i32) -> Option<usize> {
    const CR: u32 = '\r' as u32;
    if query.starts_with('\r') {
        return Some(1);
    }
    let escape = query.strip_prefix('\\')?;
    // How much of `after` is digits of `radix` in braces, or up to `most` without, if they
    // spell the carriage return.
    let braced = |after: &str, radix: u32| {
        let (digits, _) = after.strip_prefix('{')?.split_once('}')?;
        (u32::from_str_radix(digits, radix) == Ok(CR)).then_some(digits.len() + 2)
    };
    let bare = |after: &str, radix: u32, most: usize| {
        let len = (after.chars().take(most))
            .take_while(|c| c.is_digit(radix))
            .count();
        (u32::from_str_radix(&after[..len], radix) == Ok(CR)).then_some(len)
    };
    // The letter's case counts: `\Cm` is any byte and an `m`.
    let len = match escape.chars().next()? {
        'r' => 1,
        'c' if escape[1..].starts_with(['m', 'M']) => 2,
        'x' if escape[1..].starts_with('{') => 1 + braced(&escape[1..], 16)?,
        'x' => 1 + bare(&escape[1..], 16, 2)?,
        'o' => 1 + braced(&escape[1..], 8)?,
        'N' => {
            let code = escape[1..].strip_prefix("{U+")?;
            let (digits, _) = code.split_once('}')?;
            (u32::from_str_radix(digits, 16) == Ok(CR)).then_some(digits.len() + 5)?
        }
        '0' => bare(escape, 8, 3)?,
        // Without a leading zero it is a back reference where there are that many groups.
        '1'..='7' => bare(escape, 8, 3).filter(|_| groups < 15)?,
        _ => return None,
    };
    Some(1 + len)
}

/// Whether a query names the carriage return. One that a regular expression makes optional is
/// not named: `\r?\n` is how to write "any line ending", and means what `\n` means in LF text.
fn names_cr(query: &str, regex: bool) -> bool {
    if !regex {
        return query.contains('\r');
    }
    let groups = gtk::glib::Regex::new(
        query,
        gtk::glib::RegexCompileFlags::DEFAULT,
        RegexMatchFlags::DEFAULT,
    )
    .ok()
    .flatten()
    .map_or(0, |re| re.capture_count());
    let (mut rest, mut in_class) = (query, false);
    while let Some(first) = rest.chars().next() {
        if let Some(len) = cr_at_start(rest, groups) {
            rest = &rest[len..];
            // Inside a class these are characters like any other.
            let optional = ["?", "*", "{0,", "{0}"].iter().any(|q| rest.starts_with(q));
            if in_class || !optional {
                return true;
            }
            continue;
        }
        rest = &rest[first.len_utf8()..];
        match first {
            // Past what is escaped, which may be a backslash or a bracket.
            '\\' => rest = &rest[rest.chars().next().map_or(0, char::len_utf8)..],
            '[' if !in_class => {
                in_class = true;
                rest = rest.strip_prefix('^').unwrap_or(rest);
                // A `]` in the first place is one of the class.
                rest = rest.strip_prefix(']').unwrap_or(rest);
            }
            ']' => in_class = false,
            _ => {}
        }
    }
    false
}

/// The matcher for `query`, when this module is to search for it, and whether it is to search
/// the text as it is. `None` for a literal query holding no line break, which the engine finds,
/// and for one that does not compile, which is reported.
fn matcher_for(query: &str, options: FindOptions) -> Option<(Matcher, bool)> {
    if !(options.regex || query.contains(['\r', '\n'])) {
        return None;
    }
    let matcher = Matcher::compile(query, options).ok()?;
    Some((matcher, names_cr(query, options.regex)))
}

/// Whether [`search`] would search the text itself.
pub(super) fn may_search(st: &TabState) -> bool {
    matcher_for(&st.find_query.borrow(), st.find_options.get()).is_some()
}

/// The text to search for `query`'s matches, and the matcher to search it with.
fn to_search(document: &str, query: &str, options: FindOptions) -> Option<(Matcher, LfText)> {
    let (matcher, as_it_is) = matcher_for(query, options)?;
    let text = if as_it_is {
        LfText::as_it_is(document)
    } else {
        LfText::of(document)
    };
    Some((matcher, text?))
}

/// What [`search`] finds.
pub(super) struct Found {
    /// Ascending, in buffer chars.
    pub(super) matches: Rc<[Span]>,
    /// Whether the engine finds other matches in the buffer than these.
    pub(super) engine_differs: bool,
}

impl Found {
    fn of(document: &str, query: &str, options: FindOptions, within: Option<Span>) -> Option<Self> {
        let (matcher, lf) = to_search(document, query, options)?;
        let mut matches = Vec::new();
        each_match_in(&matcher, &lf, within, |span, _, _| {
            matches.push(span);
            ControlFlow::Continue(())
        });
        // Asked only of a whole document: inside a passage the list is lit either way.
        let engine_differs = within.is_some()
            || (!lf.endings.is_empty() && {
                let raw = GString::from_string_checked(document.to_string()).ok()?;
                let mut mine = matches.iter();
                let (mut byte, mut char, mut same) = (0, 0, true);
                each_match(&matcher, &raw, |bytes, _| {
                    let start = char + raw[byte..bytes.start].chars().count() as i32;
                    char = start + raw[bytes.clone()].chars().count() as i32;
                    byte = bytes.end;
                    same = mine.next() == Some(&(start, char));
                    match same {
                        true => ControlFlow::Continue(()),
                        false => ControlFlow::Break(()),
                    }
                });
                !same || mine.next().is_some()
            });
        Some(Self {
            matches: matches.into(),
            engine_differs,
        })
    }
}

/// The question a remembered answer is the answer to.
#[derive(PartialEq)]
struct Asked {
    query: String,
    options: FindOptions,
    within: Option<Span>,
}

type Answer = Option<(Asked, Option<Rc<Found>>)>;

/// The last search of a tab's editor, remembered until its text changes: the count, the
/// highlight and a step each ask for it. And what of it is lit.
pub(crate) struct Searched {
    answer: Rc<RefCell<Answer>>,
    /// The list whose matches are lit in the buffer.
    lit: RefCell<Option<Rc<[Span]>>>,
}

impl Searched {
    pub(crate) fn of(buffer: &sourceview::Buffer) -> Self {
        let answer = Rc::new(RefCell::new(None));
        // Before the text changes and after, so that nothing asked in between is kept.
        buffer.connect_insert_text({
            let answer = Rc::clone(&answer);
            move |_, _, _| drop(answer.take())
        });
        buffer.connect_delete_range({
            let answer = Rc::clone(&answer);
            move |_, _, _| drop(answer.take())
        });
        buffer.connect_changed({
            let answer = Rc::clone(&answer);
            move |_| drop(answer.take())
        });
        Self {
            answer,
            lit: RefCell::new(None),
        }
    }

    /// Remember that the matches of `list` are the ones lit, or none, and say whether that is
    /// news. The same list twice means the same text too: a change to it makes a new one.
    pub(super) fn is_newly_lit(&self, list: Option<&Rc<[Span]>>) -> bool {
        let before = self.lit.replace(list.cloned());
        !matches!((before, list), (Some(before), Some(list)) if Rc::ptr_eq(&before, list))
    }
}

/// What the search finds in `st`'s editor inside its captured passage, or in all of it, by this
/// module's way of searching; `None` where the engine's on the buffer is the right one.
///
/// And where the engine has given up on the pattern: it refuses a few that compile, and the
/// reader is told so rather than shown matches beside it.
pub(super) fn search(st: &TabState, within: Option<Span>) -> Option<Rc<Found>> {
    if editor_pattern_error(st).is_some() {
        return None;
    }
    let asked = Asked {
        query: st.find_query.borrow().clone(),
        options: st.find_options.get(),
        within,
    };
    if let Some((of, found)) = st.find_searched.answer.borrow().as_ref() {
        if *of == asked {
            return found.clone();
        }
    }
    // Before the text is copied out: most searches are literal ones.
    matcher_for(&asked.query, asked.options)?;
    let found = Found::of(&st.editor_text(), &asked.query, asked.options, within).map(Rc::new);
    st.find_searched
        .answer
        .replace(Some((asked, found.clone())));
    found
}

/// One replacement to make: `span` of the document becomes `text`.
#[derive(Debug, PartialEq, Eq)]
struct Edit {
    span: Span,
    text: String,
    /// The matches it replaces.
    matches: u32,
}

/// What to put in for each match, or for `only` that one: what `replacement` makes of the match
/// in the LF text, its line breaks as the line it goes in ends. `Err` for a malformed
/// replacement.
fn plan(
    lf: &LfText,
    matcher: &Matcher,
    within: Option<Span>,
    only: Option<Span>,
    replacement: &str,
) -> Result<Vec<Edit>, gtk::glib::Error> {
    let mut edits: Vec<Edit> = Vec::new();
    let mut failure = None;
    each_match_in(matcher, lf, within, |span, start, info| {
        if only.is_some_and(|only| only != span) {
            return ControlFlow::Continue(());
        }
        let text = match info.map(|info| info.expand_references(replacement)) {
            None => replacement.to_string(),
            Some(Ok(Some(text))) => text.into(),
            Some(Ok(None)) => return ControlFlow::Continue(()),
            Some(Err(e)) => {
                failure = Some(e);
                return ControlFlow::Break(());
            }
        };
        let mut span = span;
        let text = lf.fitted(&text, start);
        let between = lf.is_inside_ending(start);
        match edits.last_mut() {
            // The match before took the `\r`: one edit of the two. Apart, Undo would put that
            // `\r` back while no `\n` followed it, and the buffer makes a `\n` of a lone one.
            Some(before) if between && before.span.1 == span.0 => {
                before.span.1 = span.1;
                before.text.push_str(&text);
                before.matches += 1;
            }
            _ => {
                // The `\r` before it would be left alone.
                if between {
                    span.0 -= 1;
                }
                edits.push(Edit {
                    span,
                    text,
                    matches: 1,
                });
            }
        }
        match only {
            Some(_) => ControlFlow::Break(()),
            None => ControlFlow::Continue(()),
        }
    });
    failure.map_or(Ok(edits), Err)
}

/// Whether `replacement` holds a `\x{…}` that is no character: a surrogate, or a number past
/// the last one. GRegex takes it and expands it to bytes that are not UTF-8.
fn names_no_character(replacement: &str) -> bool {
    let mut rest = replacement;
    while let Some((_, escape)) = rest.split_once('\\') {
        if let Some((digits, _)) = (escape.strip_prefix("x{")).and_then(|d| d.split_once('}')) {
            if u32::from_str_radix(digits, 16)
                .ok()
                .and_then(char::from_u32)
                .is_none()
            {
                return true;
            }
        }
        // Past what is escaped, which may be a backslash.
        rest = &escape[escape.chars().next().map_or(0, char::len_utf8)..];
    }
    false
}

/// The ending of the line holding buffer char `at`, or on a last line without one, of the
/// line before.
fn ending_of_line(buffer: &sourceview::Buffer, at: i32) -> &'static str {
    let mut end = buffer.iter_at_offset(at);
    if !end.ends_line() {
        end.forward_to_line_end();
    }
    if end.is_end() {
        end.set_line_offset(0);
        if !end.backward_char() {
            return "\n";
        }
        // Onto the ending of the line before, at its first character.
        let mut before = end;
        if before.backward_char() && before.char() == '\r' {
            return "\r\n";
        }
    }
    match end.char() {
        '\r' => "\r\n",
        _ => "\n",
    }
}

/// The edits for a query the engine finds: `replacement` as typed for each of its matches, a
/// line break in it ending its line as that line ends.
fn literal_edits(
    st: &Rc<TabState>,
    within: Option<Span>,
    only: Option<Span>,
    replacement: &str,
) -> Vec<Edit> {
    let buf = &st.editor_buf;
    let spans = match only {
        Some(span) => vec![span],
        None => editor_matches_between(st, within.unwrap_or((0, buf.char_count()))),
    };
    // Looked up only for a text that holds a break, in a document that has a `\r\n` to keep.
    let fits = replacement.contains(['\r', '\n']) && st.editor_text().contains("\r\n");
    (spans.into_iter())
        .map(|span| Edit {
            matches: 1,
            span,
            text: match fits {
                true => fitted_to(replacement, ending_of_line(buf, span.0)),
                false => replacement.to_string(),
            },
        })
        .collect()
}

/// The edits for the current query, or why there are none to be had.
fn edits(
    st: &Rc<TabState>,
    within: Option<Span>,
    only: Option<Span>,
    replacement: &str,
) -> Result<Vec<Edit>, String> {
    if let Some(e) = editor_pattern_error(st) {
        return Err(e);
    }
    let (query, options) = (st.find_query.borrow().clone(), st.find_options.get());
    if options.regex {
        // Before the search, so that a malformed one is told of where nothing matches too.
        gtk::glib::Regex::check_replacement(replacement).map_err(|e| e.message().to_string())?;
        if names_no_character(replacement) {
            return Err("\\x{…} in the replacement names no character".to_string());
        }
    }
    if matcher_for(&query, options).is_none() {
        return Ok(literal_edits(st, within, only, replacement));
    }
    match to_search(&st.editor_text(), &query, options) {
        Some((matcher, lf)) => {
            plan(&lf, &matcher, within, only, replacement).map_err(|e| e.message().to_string())
        }
        None => Ok(Vec::new()),
    }
}

/// How a replacement went: how many were made, and why it stopped if it failed.
pub(super) struct Outcome {
    pub(super) replaced: u32,
    pub(super) error: Option<String>,
}

/// Replace every match in the editor inside `within`, or in all of it, or `only` the one, as
/// one undo step.
pub(super) fn replace(
    st: &Rc<TabState>,
    within: Option<Span>,
    only: Option<Span>,
    replacement: &str,
) -> Outcome {
    let edits = match edits(st, within, only, replacement) {
        Ok(edits) => edits,
        Err(error) => {
            return Outcome {
                replaced: 0,
                error: Some(error),
            }
        }
    };
    let replaced = edits.iter().map(|edit| edit.matches).sum();
    if replaced > 0 {
        let buf = &st.editor_buf;
        // The engine says after every edit that its count has changed, and the readout
        // answers with a search of the whole text; and each edit refreshes what follows the
        // document. Once each, at the end.
        let _once = st.search_context.freeze_notify();
        let _held = crate::window::tabs::EditRefreshHold::new(st);
        let _grp = crate::window::undo::UndoGroup::new(buf);
        // From the last back, so that the places still to come stay right.
        for Edit { span, text, .. } in edits.iter().rev() {
            let (start, end) = *span;
            buf.delete(&mut buf.iter_at_offset(start), &mut buf.iter_at_offset(end));
            buf.insert(&mut buf.iter_at_offset(start), text);
        }
    }
    Outcome {
        replaced,
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGEX: FindOptions = FindOptions {
        case_sensitive: false,
        whole_word: false,
        regex: true,
    };

    /// `document` with `query` replaced throughout, or `None` when that is the engine's.
    fn replaced(document: &str, query: &str, replacement: &str) -> Option<String> {
        let (matcher, lf) = to_search(document, query, REGEX)?;
        let edits = plan(&lf, &matcher, None, None, replacement).expect("a sound replacement");
        let mut out: Vec<char> = document.chars().collect();
        for Edit { span, text, .. } in edits.iter().rev() {
            out.splice(span.0 as usize..span.1 as usize, text.chars());
        }
        Some(out.into_iter().collect())
    }

    /// A reference to a group the pattern does not have expands to nothing and is no error,
    /// which is GRegex's rule; a lone backslash at the end is one.
    #[test]
    fn a_replacement_expands_a_reference_against_its_match() {
        let fixture = "alpha beta\n";
        for (with, want) in [
            (r"\2 \1", "beta alpha\n"),
            (r"\9", "\n"),
            (r"a\nb", "a\nb\n"),
        ] {
            assert_eq!(
                replaced(fixture, r"(\w+) (\w+)", with).as_deref(),
                Some(want),
                "{with:?}"
            );
        }
        assert!(gtk::glib::Regex::check_replacement("\\").is_err());
    }

    /// TDD 11.26: a query may name the carriage return by any of the regular expression's
    /// spellings of it, and then it is found in the text as it is.
    #[test]
    fn every_spelling_of_the_carriage_return_is_one() {
        for cr in [
            r"\r",
            r"\cM",
            r"\x0D",
            r"\xD",
            r"\x{d}",
            r"\x{000D}",
            r"\15",
            r"\015",
            r"\o{15}",
            r"[\x{d}]",
        ] {
            assert!(names_cr(cr, true), "{cr}");
            assert_eq!(
                replaced("a\r\nb\r\n", cr, "").as_deref(),
                Some("a\nb\n"),
                "{cr}"
            );
        }
        for other in [
            r"\x0", r"\x{dd}", r"\16", r"\150", r"\R", r"\\r", r"\x0D?", r"\n",
        ] {
            assert!(!names_cr(other, true), "{other}");
        }
        // PCRE2's alone, so only the name is asked for: GLib before 2.74 has PCRE1.
        assert!(names_cr(r"\N{U+000D}", true));
        let fifteen = format!(r"{}\15", "(a)".repeat(15));
        assert!(!names_cr(&fifteen, true), "a reference to a group");
    }

    /// TDD 11.26: a replacement's line breaks are as typed where the text is searched as it
    /// is, and one CRLF each, never a `\r` too many, where it is not.
    #[test]
    fn a_break_in_a_replacement_is_written_once() {
        assert_eq!(
            replaced("a\r\nb\r\n", r"\r\n", r"\r\n").as_deref(),
            Some("a\r\nb\r\n")
        );
        assert_eq!(replaced("a\nb", r"\n", r"\r\n").as_deref(), Some("a\r\nb"));
        assert_eq!(
            replaced("a-\r\nb", "-", r"\r\n").as_deref(),
            Some("a\r\n\r\nb")
        );
    }

    /// A search that gives a place inside a character, or one that ends before it starts,
    /// gives no more matches: nothing is sliced there. The refusal of `\C` comes first, so this
    /// is compiled here without it.
    #[test]
    fn a_match_that_is_no_place_in_the_text_ends_the_search() {
        use gtk::glib::{Regex, RegexCompileFlags, RegexMatchFlags as Flags};
        let text = GString::from("é ab é");
        for pattern in [r"\C", r"(?=ab\K)"] {
            let Ok(Some(re)) = Regex::new(pattern, RegexCompileFlags::DEFAULT, Flags::DEFAULT)
            else {
                continue; // the library's to refuse
            };
            let mut past = 0;
            each_match(&Matcher::Regex(re), &text, |found, _| {
                assert!(past <= found.start && found.start <= found.end, "{pattern}");
                assert!(text.get(found.clone()).is_some(), "{pattern}: {found:?}");
                past = found.end;
                ControlFlow::Continue(())
            });
        }
    }

    /// TDD 11.26: each line ending that is left stays what it was, and a line break put in
    /// ends its line as that line ended.
    #[test]
    fn a_document_with_both_endings_keeps_each_line_its_own() {
        let mixed = "é one\ntwo \r\nthree\nfour\r\nfive";
        for (query, replacement, want) in [
            (r"\s+$", "", "é one\ntwo\r\nthree\nfour\r\nfive"),
            (
                r"$\n",
                r"\0> ",
                "é one\n> two \r\n> three\n> four\r\n> five",
            ),
            (r"o", r"o\n", "é o\nne\ntwo\r\n \r\nthree\nfo\r\nur\r\nfive"),
            (r"v", r"\n", "é one\ntwo \r\nthree\nfour\r\nfi\r\ne"),
            (r"(?<=e)\n", "+", "é one+two \r\nthree+four\r\nfive"),
            (
                r"([^\n]+)",
                r"<\1>",
                "<é one>\n<two >\r\n<three>\n<four>\r\n<five>",
            ),
        ] {
            assert_eq!(
                replaced(mixed, query, replacement).as_deref(),
                Some(want),
                "{query:?} by {replacement:?}"
            );
        }
    }

    /// Whitespace at the ends of lines goes, and the lines stay lines.
    #[test]
    fn stripping_trailing_whitespace_keeps_the_line_endings() {
        assert_eq!(
            replaced("a \r\nb\r\nc\t\r\nd", r"[ \t]+$", "").as_deref(),
            Some("a\r\nb\r\nc\r\nd")
        );
    }

    /// The document's own characters come back for the LF text's bytes.
    #[test]
    fn a_byte_of_the_lf_text_has_its_place_in_the_document() {
        let document = "é\r\n\n\r\nab\nü";
        let lf = LfText::of(document).expect("it has a CRLF");
        assert_eq!(lf.text.as_str(), "é\n\n\nab\nü");
        let mut places = Places::new(&lf);
        let chars: Vec<char> = document.chars().collect();
        for (byte, c) in lf.text.char_indices() {
            let at = places.at(byte);
            let there = chars[at as usize];
            assert!(
                there == c || (c == '\n' && there == '\r'),
                "{at}: {there:?}"
            );
        }
        assert_eq!(places.at(lf.text.len()), chars.len() as i32);
        assert!(LfText::of("a\nb").expect("no NUL").endings.is_empty());
    }

    /// Line breaks put in, blank lines, and groups that hold a line break: each as in the LF
    /// document.
    #[test]
    fn every_line_break_put_in_is_the_documents() {
        for (document, query, replacement, want) in [
            ("a \r\n\r\nb\r\n", r"\s+\n", r"\n", "a\r\nb\r\n"),
            ("- a b\r\nc\r\n", r"- a[^\n]*", r"p\nq", "p\r\nq\r\nc\r\n"),
            ("a\r\n\r\nb\r\n", r"[^\n]+", r"- \0", "- a\r\n\r\n- b\r\n"),
            (
                "a.\r\n\r\nb\r\nc\r\n",
                r"([^\n])\n([^\n])",
                r"\1 \2",
                "a.\r\n\r\nb c\r\n",
            ),
            ("ab\r\ncd\r\n", r"(\w+\n)(\w+)", r"\2-\1", "cd-ab\r\n\r\n"),
        ] {
            assert_eq!(
                replaced(document, query, replacement).as_deref(),
                Some(want),
                "{query:?} by {replacement:?}"
            );
        }
    }

    /// A query that names the `\r` converts line endings, as it says, and leaves no lone one.
    #[test]
    fn naming_the_carriage_return_means_it() {
        for (query, replacement, want) in [
            (r"\r", "", "a\nb\n"),
            (r"\r\n", r"\n", "a\nb\n"),
            (r"\r?\n", " ", "a b "),
            (r"\r|\n", "", "ab"),
            (r"(?<=\r)\n", " ", "a b "),
            (r"[^\r]\r\n[^\r]", "x", "x\r\n"),
        ] {
            assert_eq!(
                replaced("a\r\nb\r\n", query, replacement).as_deref(),
                Some(want),
                "{query:?} by {replacement:?}"
            );
        }
    }

    /// `\r?\n` is any line ending: it names no `\r`, and finds what it finds in the LF document.
    #[test]
    fn an_optional_carriage_return_is_not_named() {
        let document = "one two\r\nthree.\r\n\r\nfour\r\nfive\r\n";
        for (query, replacement, want) in [
            (
                r"(?<!\n)\r?\n(?!\n)",
                " ",
                "one two three.\r\n\r\nfour five ",
            ),
            (
                r"([^\n])\r?\n([^\n])",
                r"\1 \2",
                "one two three.\r\n\r\nfour five\r\n",
            ),
            (r"([^\n]*)\r?\n", r"\1; ", "one two; three.; ; four; five; "),
            (r"\s*\r*\n", r"\n", "one two\r\nthree.\r\nfour\r\nfive\r\n"),
        ] {
            assert_eq!(
                replaced(document, query, replacement).as_deref(),
                Some(want),
                "{query:?} by {replacement:?}"
            );
        }
    }

    /// What names the `\r`, and what only looks as if it did.
    #[test]
    fn a_query_that_names_the_carriage_return_is_the_engines() {
        for query in [
            r"\r",
            r"a\\\r",
            r"[^\r\n]",
            r"\x0D",
            r"\x{d}",
            r"\x{0D}",
            r"\015",
            "a\r",
            r"\cM",
            r"\r?\n\r",
            r"\r+",
            r"\r{2}",
            r"[\r?]",
            "é[^]\r*]",
            r"\[\r]",
            r"(\r)?",
        ] {
            assert!(names_cr(query, true), "{query:?}");
        }
        for query in [
            r"\\r", r"\\ref", r"\R", r"r\n", r"\\\\r", "é\\é", "\\", r"\r?\n", r"\r*", r"\r??a",
            r"\x0D?", r"\x{0d}*", r"\cM?", r"\015?", "\r?", r"\r{0,1}", r"[a]\r?", r"\[\r?",
        ] {
            assert!(!names_cr(query, true), "{query:?}");
        }
        assert!(!names_cr(r"\r", false), "two characters, in a literal one");
        assert!(matcher_for("two words", FindOptions::default()).is_none());
        assert!(matcher_for("a\nb", FindOptions::default()).is_some());
    }

    /// The engine keeps the count and the highlight where it finds the same, and only there.
    #[test]
    fn the_engine_is_asked_where_it_finds_the_same() {
        let document = "one two\r\nthree.\r\n\r\nfour\r\n";
        let differs = |query: &str| {
            Found::of(document, query, REGEX, None)
                .expect("searched here")
                .engine_differs
        };
        for query in ["o", r"\w+", r"^\w", r"\w$", ".+"] {
            assert!(!differs(query), "{query:?}");
        }
        for query in [r"\n", r"(?<!\n)\n(?!\n)", r"[^\n]+", r"\w(?=\n)", r"\.\n"] {
            assert!(differs(query), "{query:?}");
        }
    }
}

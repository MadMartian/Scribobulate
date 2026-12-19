//! Which text of a document is prose, and so spell-checked (TDD 31.2).
//!
//! The question is asked the safe way round: a document's prose is what the Markdown
//! parser reports as TEXT, and everything else is skipped without being listed — code,
//! link and image destinations, HTML tags and their attributes, reference definitions,
//! the markup itself. A construct nobody thought of is then left unmarked rather than
//! marked wrongly. Two kinds of text are taken back out: the inside of a code block, and
//! web and mail addresses written bare, which are text to the parser.
//!
//! The editor highlighter's own `no-spell-check` classes are not the source: reading them
//! for a whole document forces GtkSourceView to highlight all of it, and they miss bare
//! addresses and HTML attributes (MEASURED, GtkSourceView 5.4.1).

use super::ranges::Ranges;
use crate::renderer::frontmatter;
use crate::renderer::NormalizedMd;
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

/// The prose of `md`, in character offsets.
pub(crate) fn prose(md: &str) -> Ranges {
    // Front matter is data, not prose, and the parser would read it as a heading.
    let body = frontmatter::scan(md).map_or(0, |f| f.end());
    let normalized = NormalizedMd::new(&md[body..]);
    let mut stretches: Vec<Vec<Range<usize>>> = Vec::new();
    let mut in_stretch = false;
    let mut in_code_block = false;
    let mut code_elements = 0_usize;
    for (event, at) in normalized.parse().into_offset_iter() {
        match event {
            // Markup inside a run of text, which a bare address may hold (`__init__`).
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough)
            | Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough)
            | Event::Code(_) => {}
            Event::Text(_) if !in_code_block && code_elements == 0 => {
                let at = body + at.start..body + at.end;
                if !in_stretch {
                    stretches.push(Vec::new());
                    in_stretch = true;
                }
                if let Some(stretch) = stretches.last_mut().filter(|_| !is_entity(&md[at.clone()]))
                {
                    stretch.push(at);
                }
            }
            event => {
                in_stretch = false;
                match event {
                    Event::Start(Tag::CodeBlock(_)) => in_code_block = true,
                    Event::End(TagEnd::CodeBlock) => in_code_block = false,
                    Event::InlineHtml(tag) => match code_tag(&tag) {
                        Some(true) => code_elements += 1,
                        Some(false) => code_elements = code_elements.saturating_sub(1),
                        None => {}
                    },
                    // An element left open ends with the text it is in.
                    Event::Start(
                        Tag::Paragraph | Tag::Heading { .. } | Tag::Item | Tag::TableCell,
                    ) => code_elements = 0,
                    // dispatch-selector: only text outside code is prose.
                    _ => {}
                }
            }
        }
    }
    let mut spans = Vec::new();
    for pieces in &stretches {
        outside_addresses(md, pieces, &mut spans);
    }
    in_characters(md, &spans)
}

/// Whether an inline HTML tag opens (`true`) or closes (`false`) an element whose text is
/// code rather than prose. `None` for any other tag.
fn code_tag(tag: &str) -> Option<bool> {
    let name = tag.strip_prefix('<')?;
    let (opens, name) = match name.strip_prefix('/') {
        Some(name) => (false, name),
        None => (true, name),
    };
    let name = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .next()?
        .to_ascii_lowercase();
    let is_code = matches!(name.as_str(), "code" | "kbd" | "samp" | "pre");
    is_code.then_some(opens)
}

/// Whether `source` is a character reference (`&nbsp;`), which the parser reports as the
/// text it stands for while the reader sees the reference.
fn is_entity(source: &str) -> bool {
    source.len() > 2
        && source.starts_with('&')
        && source.ends_with(';')
        && !source.contains(char::is_whitespace)
}

/// Push the parts of `pieces` that are not in a web or mail address. They are one
/// stretch of text as the parser cut it up: at an escape, an entity, and anywhere a
/// character might have been markup, all of which an address may hold.
///
/// An address runs to the next whitespace or angle bracket, which a bare one never
/// contains. The whole run is skipped, trailing punctuation included: there is no word in
/// it either way.
fn outside_addresses(md: &str, pieces: &[Range<usize>], out: &mut Vec<Range<usize>>) {
    let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else {
        return;
    };
    let is_break = |c: char| c.is_whitespace() || matches!(c, '<' | '>');
    let mut addresses: Vec<Range<usize>> = Vec::new();
    let (mut start, stop) = (first.start, last.end);
    let mut piece = pieces.iter().peekable();
    while start < stop {
        let end = md[start..stop].find(is_break).map_or(stop, |i| start + i);
        if let Some(address) = address_start(&md[start..end]).map(|i| start + i) {
            while piece.next_if(|p| p.end <= address).is_some() {}
            // One inside a code span is not text, and what follows the span is.
            if piece.peek().is_some_and(|p| p.start <= address) {
                addresses.push(address..end);
            }
        }
        start = end + md[end..stop].chars().next().map_or(1, char::len_utf8);
    }
    let mut addresses = addresses.iter().peekable();
    for piece in pieces {
        let mut from = piece.start;
        while let Some(address) = addresses.peek().filter(|a| a.start < piece.end) {
            if address.start > from {
                push_joined(out, from..address.start);
            }
            from = from.max(address.end);
            if address.end > piece.end {
                break;
            }
            addresses.next();
        }
        if from < piece.end {
            push_joined(out, from..piece.end);
        }
    }
}

/// Add `span`, as part of the last one where they touch.
fn push_joined(out: &mut Vec<Range<usize>>, span: Range<usize>) {
    match out.last_mut() {
        Some(last) if last.end == span.start => last.end = span.end,
        _ => out.push(span),
    }
}

/// Where an address begins in `run`, which holds no whitespace: at `scheme://` (or the
/// scheme's first letter), at `www.`, or at the run's start for a mail address.
fn address_start(run: &str) -> Option<usize> {
    if let Some(colon) = run.find("://") {
        let scheme = run[..colon]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
            .map_or(0, |i| i + run[i..].chars().next().map_or(1, char::len_utf8));
        if scheme < colon {
            return Some(scheme);
        }
    }
    let at_word_start = |i: usize| !run[..i].ends_with(char::is_alphanumeric);
    if let Some(www) = run.find("www.").filter(|i| at_word_start(*i)) {
        return Some(www);
    }
    let (user, host) = run.split_once('@')?;
    let mail = user.ends_with(char::is_alphanumeric)
        && host.starts_with(char::is_alphanumeric)
        && host.contains('.');
    mail.then_some(0)
}

/// Sorted byte spans of `md` as character [`Ranges`], read in one pass.
fn in_characters(md: &str, spans: &[Range<usize>]) -> Ranges {
    let mut out = Ranges::default();
    let (mut byte, mut chars) = (0, 0);
    let mut char_at = |to: usize| {
        chars += md[byte..to].chars().count();
        byte = to;
        chars
    };
    for span in spans.iter().filter(|s| !s.is_empty()) {
        let start = char_at(span.start);
        out.push(start..char_at(span.end));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::prose;

    /// The document's prose, each stretch as its own string.
    fn prose_of(md: &str) -> Vec<String> {
        let chars: Vec<char> = md.chars().collect();
        prose(md)
            .as_slice()
            .iter()
            .map(|r| chars[r.clone()].iter().collect())
            .collect()
    }

    fn is_prose(md: &str, word: &str) -> bool {
        prose_of(md).iter().any(|p| p.contains(word))
    }

    /// TDD 31.2, each place a word is never checked. `zzq` appears only there.
    #[test]
    fn code_addresses_and_markup_are_not_prose() {
        for md in [
            "Run `zzq` now",
            "```\nzzq\n```\n",
            "```zzq\ncode\n```\n",
            "~~~\nzzq",
            "para\n\n    zzq indented\n",
            "[text](zzq.md)",
            "[text](a.md \"zzq\")",
            "![alt](zzq.png)",
            "[text][ref]\n\n[ref]: zzq.md\n",
            "see https://example.com/zzq/page now",
            "see (https://example.com/zzq)",
            "see https://example.com/a_zzq_b",
            "see <https://example.com/zzq>",
            "see https://example.com/pkg/__zzq__.py now",
            "see https://example.com/*a*/zzq now",
            "see https://example.com/~~a~~/zzq now",
            "see https://example.com/a\\_zzq/b now",
            "see https://example.com/?a=1&amp;zzq=2 now",
            "see https://example.com/`a`/zzq now",
            "see www.zzq.example",
            "write to zzq@example.com",
            "write to zzq*a@example.com",
            "write to [zzq@example.com",
            "see https://example.com/[a*zzq",
            "a <span class=\"zzq\">b</span>",
            "a <code>zzq</code> b",
            "a <KBD class=x>zzq</kbd> b",
            "<div title=\"zzq\">\n\ntext\n\n</div>\n",
            "---\ntitle: zzq\n---\n\nbody\n",
        ] {
            assert!(!is_prose(md, "zzq"), "{md:?} gave {:?}", prose_of(md));
        }
        assert!(!is_prose("a&nbsp;b", "nbsp"));
    }

    /// TDD 31.2's other half, and the text around each skipped construct.
    #[test]
    fn visible_text_is_prose_wherever_it_sits() {
        for md in [
            "zzq",
            "[zzq](a.md)",
            "![zzq](a.png)",
            "# zzq",
            "- [ ] zzq",
            "> zzq",
            "| zzq | b |\n|---|---|\n| c | d |\n",
            "a <span class=\"x\">zzq</span>",
            "https://example.com zzq",
            "zzq https://example.com",
            "**zzq**",
            "`code` zzq",
            "<code>x</code> zzq",
            "<code>left open\n\nzzq",
            "# <code>left open\n\nzzq",
            "- <code>left open\n- zzq",
            "- <code>left open\n  - zzq",
            "| <code>a | zzq |\n|---|---|\n| c | d |\n",
            "a `https://example.com`-zzq",
            "https://example.com/__a__ zzq",
            "a\\_b zzq",
            "[a](https://x.org)-zzq",
            "[a](https://x.org),[zzq](b.md)",
            "über ünï zzq",
            "---\ntitle: x\n---\n\nzzq\n",
            "a @ zzq",
        ] {
            assert!(is_prose(md, "zzq"), "{md:?} gave {:?}", prose_of(md));
        }
    }

    /// A contraction is cut into pieces by the parser's smart punctuation; the pieces
    /// touch, so they are one stretch and the word stays whole.
    #[test]
    fn a_contraction_is_one_stretch() {
        assert_eq!(prose_of("it don't \"matter\""), ["it don't \"matter\""]);
    }

    #[test]
    fn offsets_count_characters() {
        assert_eq!(prose("é `x` ü").as_slice(), [0..2, 5..7]);
    }

    /// An opened fence turns everything after it into code (TDD 31.10).
    #[test]
    fn an_opened_fence_takes_the_rest_of_the_document() {
        let before = prose("one\n\ntwo\n\nthree\n");
        let after = prose("one\n\n```\n\nthree\n");
        assert!(before.covers(&(10..15)));
        assert!(!after.covers(&(10..15)));
    }
}

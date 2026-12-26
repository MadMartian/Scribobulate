//! A collapsible section that begins a task item, read as the block it is anywhere else.
//!
//! CommonMark decides whether a line begins a raw-HTML block from the line's first
//! characters. Behind a bullet or a number that is `<details>`; behind a task box it is
//! `[ ]`, so the parser reads a paragraph and hands the same tags over one by one as inline
//! HTML. A browser draws the section either way, but a disclosure is a block construct to
//! every walk here (`disclosure::scan_document`).
//!
//! So the paragraph is cut at its disclosure tags: each `<details>`, with the `<summary>`
//! that follows it, and each `</details>` becomes a raw-HTML block, and what stands between
//! them stays the Markdown it was read as. This runs inside the one seam every walk of a
//! document reads its events through, so the page, the closed-block scan, find, the outline
//! and each export meet the same blocks in the same order.
//!
//! **Only where the item begins with the tag.** A tag further along a line is one the text
//! mentions, in a task as in a bullet or a paragraph, and it is still dropped. The blocks
//! made here go through the one raw-HTML reading every other block takes, so nothing is
//! drawn from a task that would not be drawn from a bullet.

use super::rawhtml::{recognise_html_element, RawHtmlElement};
use super::segments::{is_inline_tag, is_inline_tag_end};
use pulldown_cmark::{CowStr, Event, Tag, TagEnd};
use std::collections::VecDeque;
use std::iter::Peekable;
use std::ops::Range;

type Placed<'a> = (Event<'a>, Range<usize>);

/// `events`, with every section that begins a task item as blocks of its own.
pub(super) fn read_task_sections<'a>(
    events: impl Iterator<Item = Placed<'a>>,
) -> impl Iterator<Item = Placed<'a>> {
    let mut events = events.peekable();
    let mut ready: VecDeque<Placed<'a>> = VecDeque::new();
    std::iter::from_fn(move || {
        if let Some(event) = ready.pop_front() {
            return Some(event);
        }
        let first = events.next()?;
        // The box stands inside the item's paragraph, or alone where the item has none.
        let (paragraph, marker) = match &first.0 {
            Event::TaskListMarker(_) => (None, first),
            Event::Start(Tag::Paragraph) => {
                match events.next_if(|(ev, _)| matches!(ev, Event::TaskListMarker(_))) {
                    Some(marker) => (Some(first), marker),
                    None => return Some(first),
                }
            }
            // dispatch-selector: only a task box is looked for; the rest passes unchanged.
            _ => return Some(first),
        };
        if events.peek().is_some_and(opens_section) {
            read_section(&mut events, paragraph.is_some(), &mut ready);
            return Some(marker);
        }
        let Some(start) = paragraph else {
            return Some(marker);
        };
        ready.push_back(marker);
        Some(start)
    })
}

/// Take the rest of the paragraph that begins with a section, and queue it as blocks.
fn read_section<'a, I: Iterator<Item = Placed<'a>>>(
    events: &mut Peekable<I>,
    in_paragraph: bool,
    ready: &mut VecDeque<Placed<'a>>,
) {
    let mut rest = VecDeque::new();
    while let Some(event) = events.next_if(|(ev, _)| is_inline(ev)) {
        rest.push_back(event);
    }
    if in_paragraph {
        events.next_if(|(ev, _)| matches!(ev, Event::End(TagEnd::Paragraph)));
    }

    let mut text: Vec<Placed<'a>> = Vec::new();
    let mut depth = 0usize;
    while let Some(event) = rest.pop_front() {
        match &event.0 {
            Event::Start(_) => depth += 1,
            // Its start left with a section's label, which is its words alone, so the end
            // goes too: passed on, it closed whatever stood open around it.
            Event::End(_) if depth == 0 => continue,
            Event::End(_) => depth -= 1,
            // dispatch-selector: only what nests is counted.
            _ => {}
        }
        // A tag inside emphasis or a link cannot end the paragraph around it.
        if depth > 0 || !(opens_section(&event) || closes_section(&event)) {
            text.push(event);
            continue;
        }
        queue_paragraph(std::mem::take(&mut text), ready);
        let opens = opens_section(&event);
        let mut html = vec![as_html(event)];
        if opens {
            take_label(&mut rest, &mut html);
            // A `<summary>` on a line of its own is a block to the parser, and a label is
            // only looked for in the block that opened the section.
            if html.len() == 1 && rest.is_empty() {
                take_next_block(events, &mut html);
            }
        }
        queue_block(html, Tag::HtmlBlock, TagEnd::HtmlBlock, ready);
    }
    queue_paragraph(text, ready);
}

/// Move the `<summary>…</summary>` directly ahead, if one is, from `rest` into `html`.
///
/// It looks ahead in place and stops at the next section's tag, so a paragraph of many
/// sections is read once; a copy of the rest for each of them froze the window.
fn take_label<'a>(rest: &mut VecDeque<Placed<'a>>, html: &mut Vec<Placed<'a>>) {
    let mut is_open = false;
    let mut close = None;
    for (at, event) in rest.iter().enumerate() {
        match element(event) {
            Some(RawHtmlElement::SummaryOpen) => is_open = true,
            Some(RawHtmlElement::SummaryClose) if is_open => {
                close = Some(at);
                break;
            }
            Some(RawHtmlElement::DetailsOpen | RawHtmlElement::DetailsClose) => return,
            Some(_) | None if is_open || is_blank(event) => {}
            Some(_) | None => return,
        }
    }
    if let Some(close) = close {
        html.extend(rest.drain(..=close).map(as_html));
    }
}

/// Join the raw-HTML block directly ahead, if one is, to the `<details>` in `html`.
fn take_next_block<'a, I: Iterator<Item = Placed<'a>>>(
    events: &mut Peekable<I>,
    html: &mut Vec<Placed<'a>>,
) {
    let Some((_, block)) = events.next_if(|(ev, _)| matches!(ev, Event::Start(Tag::HtmlBlock)))
    else {
        return;
    };
    let end = html.last().map_or(block.start, |(_, src)| src.end);
    html.push((Event::Html("\n".into()), end..block.start.max(end)));
    while let Some(line) = events.next_if(|(ev, _)| matches!(ev, Event::Html(_))) {
        html.push(line);
    }
    events.next_if(|(ev, _)| matches!(ev, Event::End(TagEnd::HtmlBlock)));
}

/// Queue `text` as a paragraph, without the space and line breaks at its two ends. Nothing
/// at all is queued when that is all there is.
fn queue_paragraph<'a>(mut text: Vec<Placed<'a>>, ready: &mut VecDeque<Placed<'a>>) {
    let first = text.iter().position(|event| !is_blank(event));
    text.drain(..first.unwrap_or(text.len()));
    while text.last().is_some_and(is_blank) {
        text.pop();
    }
    if let Some((Event::Text(t), src)) = text.first_mut() {
        let kept = t.trim_start().to_owned();
        src.start = (src.start + t.len() - kept.len()).min(src.end);
        *t = kept.into();
    }
    if let Some((Event::Text(t), src)) = text.last_mut() {
        let kept = t.trim_end().to_owned();
        src.end = src.end.saturating_sub(t.len() - kept.len()).max(src.start);
        *t = kept.into();
    }
    queue_block(text, Tag::Paragraph, TagEnd::Paragraph, ready);
}

fn queue_block<'a>(
    inside: Vec<Placed<'a>>,
    start: Tag<'a>,
    end: TagEnd,
    ready: &mut VecDeque<Placed<'a>>,
) {
    let (Some((_, first)), Some((_, last))) = (inside.first(), inside.last()) else {
        return;
    };
    let src = first.start..last.end;
    ready.push_back((Event::Start(start), src.clone()));
    ready.extend(inside);
    ready.push_back((Event::End(end), src));
}

/// An inline event as a piece of raw HTML. A label is plain text on every surface, so
/// emphasis inside one leaves its words; text is escaped, so no `<` the author escaped
/// becomes a tag here.
fn as_html<'a>((event, src): Placed<'a>) -> Placed<'a> {
    let html: CowStr<'a> = match event {
        Event::InlineHtml(tag) | Event::Html(tag) => tag,
        Event::Text(text) | Event::Code(text) => {
            text.replace('&', "&amp;").replace('<', "&lt;").into()
        }
        Event::SoftBreak | Event::HardBreak => "\n".into(),
        // dispatch-selector: the rest is markup around the words, or off in `md_options`.
        _ => "".into(),
    };
    (Event::Html(html), src)
}

/// Whether a tight item's text goes on through `event`.
fn is_inline(event: &Event<'_>) -> bool {
    match event {
        Event::Start(tag) => is_inline_tag(tag),
        Event::End(end) => is_inline_tag_end(end),
        Event::Text(_)
        | Event::Code(_)
        | Event::InlineHtml(_)
        | Event::InlineMath(_)
        | Event::DisplayMath(_)
        | Event::FootnoteReference(_)
        | Event::SoftBreak
        | Event::HardBreak => true,
        Event::Html(_) | Event::Rule | Event::TaskListMarker(_) => false,
    }
}

fn is_blank((event, _): &Placed<'_>) -> bool {
    match event {
        Event::SoftBreak | Event::HardBreak => true,
        Event::Text(text) => text.trim().is_empty(),
        // dispatch-selector: anything else draws something, or may.
        _ => false,
    }
}

fn element((event, _): &Placed<'_>) -> Option<RawHtmlElement> {
    match event {
        Event::InlineHtml(tag) => recognise_html_element(&tag.to_ascii_lowercase()),
        // dispatch-selector: a tag inside a line is inline HTML and nothing else.
        _ => None,
    }
}

fn opens_section(event: &Placed<'_>) -> bool {
    element(event) == Some(RawHtmlElement::DetailsOpen)
}

fn closes_section(event: &Placed<'_>) -> bool {
    element(event) == Some(RawHtmlElement::DetailsClose)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::disclosure::scan_document;
    use crate::renderer::frontmatter::Show;
    use crate::renderer::NormalizedMd;

    /// The blocks `md` holds: `[html]`, `(paragraph)`, `x` for a box, `*` for an item.
    fn shape(md: &str) -> String {
        let mut out = String::new();
        for (event, _) in NormalizedMd::new(md).parse_with_ranges() {
            match event {
                Event::Start(Tag::Item) => out.push('*'),
                Event::TaskListMarker(_) => out.push('x'),
                Event::Start(Tag::HtmlBlock) => out.push('['),
                Event::End(TagEnd::HtmlBlock) => out.push(']'),
                Event::Start(Tag::Paragraph) => out.push('('),
                Event::End(TagEnd::Paragraph) => out.push(')'),
                Event::Html(t) | Event::Text(t) => out.push_str(&t.replace('\n', "|")),
                Event::InlineHtml(t) => out.push_str(&t.replace('<', "?")),
                Event::SoftBreak => out.push('_'),
                Event::HardBreak => out.push('/'),
                // dispatch-selector: the shape is only what the cases below state.
                _ => {}
            }
        }
        out
    }

    #[test]
    fn a_section_that_begins_a_task_is_a_block_with_its_label() {
        for (md, expected) in [
            (
                "- [ ] <details><summary>T</summary>\n\n  Body\n\n  </details>\n",
                "*x[<details><summary>T</summary>](Body)[</details>|]",
            ),
            (
                "- [x] <details open>\n  <summary>T</summary>\n\n  Body\n\n  </details>\n",
                "*x[<details open>|<summary>T</summary>|](Body)[</details>|]",
            ),
            (
                "> 1. [ ] <details>\n>    <summary>T</summary>\n>\n>    Body\n>\n>    </details>\n",
                "*x[<details>|<summary>T</summary>|](Body)[</details>|]",
            ),
            (
                "- [ ] <details>\n      <summary>T</summary>\n  Body\n  </details>\n",
                "*x[<details>|<summary>T</summary>](Body)[</details>|]",
            ),
            // All on one line, in an item that has no paragraph of its own.
            (
                "- [ ] <details><summary>T</summary>Body **b**</details>\n- [x] next\n",
                "*x[<details><summary>T</summary>](Body b)[</details>]*xnext",
            ),
            (
                "- [ ] <details><summary>A</summary>a<details><summary>B</summary>b</details></details> c\n",
                "*x[<details><summary>A</summary>](a)[<details><summary>B</summary>](b)[</details>][</details>](c)",
            ),
            // Never closed: the label is the block's own, and the item's text goes on.
            (
                "- [ ] <details><summary>T</summary> Body\n\nafter\n",
                "*x[<details><summary>T</summary>](Body)(after)",
            ),
            ("- [ ] <details>\n", "*x[<details>]"),
        ] {
            assert_eq!(shape(md), expected, "{md:?}");
        }
    }

    #[test]
    fn a_tag_that_does_not_begin_a_task_is_left_as_the_text_it_stands_in() {
        for (md, expected) in [
            (
                "- [ ] see <details>x</details>\n",
                "*xsee ?details>x?/details>",
            ),
            ("- see <details>x</details>\n", "*see ?details>x?/details>"),
            ("- [ ] </details> x\n", "*x?/details> x"),
            ("- [ ] <summary>T</summary>\n", "*x?summary>T?/summary>"),
            ("- [ ] <script>x</script>\n", "*x?script>x?/script>"),
            ("- [ ] **<details>**\n", "*x?details>"),
        ] {
            assert_eq!(shape(md), expected, "{md:?}");
        }
    }

    #[test]
    fn a_label_is_its_words_and_an_escaped_tag_in_it_stays_text() {
        assert_eq!(
            shape("- [ ] <details><summary>a **b** `c<d` \\<script> &amp;</summary>x</details>\n"),
            "*x[<details><summary>a b c&lt;d &lt;script> &amp;</summary>](x)[</details>]",
        );
    }

    /// A fold is keyed on where its tag stands, and copying reads a block's source from
    /// these ranges.
    #[test]
    fn each_piece_keeps_the_place_it_was_written_at() {
        let md = "> - [ ] <details>\n>   <summary>T</summary>\n>\n>   Body\n>\n>   </details>\n\
                  > - [ ] <details><summary>U</summary> one\n>   two </details>\n";
        let spans = scan_document(md, Show::Omitted);
        let tags: Vec<_> = spans
            .iter()
            .map(|span| {
                (
                    &md[span.fold_key().source_offset()..][..9],
                    span.body.is_some(),
                )
            })
            .collect();
        assert_eq!(tags, [("<details>", true), ("<details>", true)]);
        for (event, src) in NormalizedMd::new(md).parse_with_ranges() {
            if let Event::Text(t) = event {
                assert_eq!(&md[src], &*t);
            }
        }
    }

    /// Emphasis or a link that opens in a task section's label and closes after it goes on
    /// over the text after the label; left unmatched, its end closed the section early and
    /// the body fell outside it.
    #[test]
    fn markup_that_leaves_a_label_does_not_cut_the_section_short() {
        for open_close in [("**", "**"), ("*", "*"), ("~~", "~~"), ("[", "](u)")] {
            let (open, close) = open_close;
            let md = format!(
                "- [ ] <details><summary>{open}T</summary> words{close}\n\n  Body\n\n  </details>\n"
            );
            let mut depth = 0i32;
            for (event, _) in NormalizedMd::new(&md).parse_with_ranges() {
                match event {
                    Event::Start(_) => depth += 1,
                    Event::End(_) => depth -= 1,
                    // dispatch-selector: only nesting is counted.
                    _ => {}
                }
                assert!(depth >= 0, "{md:?}: an end with no start");
            }
            assert_eq!(depth, 0, "{md:?}");
            let spans = scan_document(&md, Show::Omitted);
            assert_eq!(spans.len(), 1, "{md:?}");
            let body = spans[0].body.clone().expect("a body");
            assert!(md[body.clone()].contains("Body"), "{md:?}: {:?}", &md[body]);
            let doc = crate::export::doc::build(&md, &crate::export::RenderOptions::default());
            let blocks = format!("{:?}", doc.blocks);
            let (_, inside) = blocks
                .split_once("Disclosure {")
                .expect("a disclosure in the export");
            for kept in ["words", "Body"] {
                assert!(inside.contains(kept), "{md:?}: {kept}: {blocks}");
            }
        }
    }

    /// The document is the reader's file and may be made to be slow: looking ahead for each
    /// section's label must not cost what is left of the paragraph.
    /// Mutation: copying the rest of the paragraph for each `<details>` is quadratic.
    #[test]
    fn many_sections_in_one_task_are_read_in_linear_time() {
        const SMALL: usize = 1_500;
        const SPAN: u32 = 8;
        const CEILING: std::time::Duration = std::time::Duration::from_secs(5);
        for piece in ["<details>x</details>", "<details><summary>x", "<details> "] {
            let doc = |n: usize| format!("- [ ] {}\n", piece.repeat(n));
            let (small, large) = (doc(SMALL), doc(SMALL * SPAN as usize));
            let run = |md: &str| {
                std::hint::black_box(NormalizedMd::new(md).parse_with_ranges().count());
            };
            let growth =
                crate::testtiming::matched_growth(SPAN, || run(&small), || run(&large), CEILING);
            assert!(
                growth.is_linear(),
                "{piece}: {growth:?}: {:.1}",
                growth.ratio()
            );
        }
    }
}

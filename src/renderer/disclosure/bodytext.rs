//! The plain text of a collapsed body, wherever in the document the block stands.
//!
//! [`body_plain_text`] reduces a slice of source as though it were a document.
//! That holds for a block no container encloses. Inside a quote or a list item every
//! line after the first carries the container's marker or indent, and the slice begins
//! after the first line's own: read alone, the `>` ending what should be a blank line is
//! one more line of the `<details>` tag's raw HTML, which then runs to the end of the
//! body and leaves no text at all. MEASURED: such a block previewed nothing, and find
//! reported no match for a word in it.
//!
//! So a contained body is read from the parse of the whole document, where the container
//! is known, rather than from a copy with the markers taken off: which `>` is a marker and
//! which is the author's own (a nested quote, a line of code, a lazy continuation) is the
//! parser's answer, and a second set of rules here could only disagree with it.

use super::super::frontmatter::{self, Show};
use super::super::{is_inline_tag, is_inline_tag_end, BlockScripts, NormalizedMd};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::cell::OnceCell;
use std::ops::Range;

/// The text a disclosure body WOULD render as, for the consumers that must ask a
/// question about content this render withheld.
///
/// Find is the one that needs it (rubric 11.10): a collapsed body is in no buffer and
/// no label, so "does it contain the query?" can only be asked of the source — and
/// asking it of the *Markdown* source is wrong in both directions. Searching the raw
/// text finds `*` in every emphasised word, a match the reader could never see, and
/// misses `foobar` in `foo*bar*`, a match they can see the moment the block opens.
///
/// So the body is parsed and its text and code runs are concatenated: the same
/// reduction [`crate::outline`] performs to get a heading's display text, and for the
/// same reason — it is the closest a display-free walk gets to what the page will say.
/// Run separators are emitted as newlines so a query cannot match ACROSS a gap the
/// reader will see, claiming a hit the page does not have.
///
/// **The residue, stated:** content that renders into a WIDGET rather than into buffer
/// text — a table cell, an image's alt — is reported here as its source text, which is
/// not what a cell search would index. A query matching only inside a collapsed
/// table's cells may therefore be counted here and land, after expansion, on the cell
/// hit the ordinary widget-tree scan finds; the count is right, the intermediate
/// position is approximate.
pub(crate) fn body_plain_text(body_src: &str) -> String {
    // One document, like every other parse site (`super::super::normalize`) — and here the
    // pre-pass genuinely changes the answer: unnormalised, a tab-padded table is one
    // paragraph whose text carries the `|` separators, so a query spanning two cells
    // matches text the rendered page never shows.
    let normalized = NormalizedMd::new(body_src);
    // The tight-construct delimiters (`^`, `~`, `==`, `~~`) are SOURCE, never rendered,
    // so they must not reach text that find searches — a `^note^` here would otherwise
    // report matches on a `^` the reader cannot see, and miss a search for the word as
    // the page shows it. Scanned over the same normalised text the walk below parses, so
    // the offsets agree; the outline's heading labels go through the same reduction, and
    // this copy having omitted it is exactly why it is now one function.
    let scripts = BlockScripts::scan(normalized.as_str());
    let mut plain = String::new();
    for (ev, src) in normalized.parse_with_ranges() {
        push_plain(&ev, src.start, &scripts, &mut plain);
    }
    plain
}

/// Append what one event of a body contributes to its plain text. `start` is where the
/// event's source begins in the text `scripts` was scanned over.
fn push_plain(ev: &Event<'_>, start: usize, scripts: &BlockScripts, plain: &mut String) {
    match ev {
        Event::Text(t) => scripts.push_rendered_text(start, t, plain),
        // Inline code is literal by definition — a `^` inside a code span IS shown,
        // so it must not go through the delimiter reduction.
        Event::Code(t) => plain.push_str(t),
        // A soft break renders as a space (TDD 2.20), so a phrase across one
        // matches as it does on the page. A hard break or a rule separates two
        // runs the reader sees apart.
        Event::SoftBreak => plain.push(' '),
        Event::HardBreak | Event::Rule => plain.push('\n'),
        // A BLOCK boundary separates runs; an INLINE one does not. `foo*bar*`
        // renders as the single word `foobar`, so treating its emphasis boundary
        // as a separator would make a search for that word miss it — which is one
        // of the two failures this whole reduction exists to avoid.
        Event::Start(tag) => {
            if !is_inline_tag(tag) {
                plain.push('\n');
            }
        }
        Event::End(end) => {
            if !is_inline_tag_end(end) {
                plain.push('\n');
            }
        }
        // Raw HTML is sanitised by omission, exactly as the renderer omits it, so
        // it contributes no searchable text — including a nested disclosure's own
        // tags, whose body text still arrives above as ordinary events.
        Event::Html(_) | Event::InlineHtml(_) => {}
        // A checkbox is drawn, not written.
        Event::TaskListMarker(_) => {}
        // Never emitted: `md_options` enables neither the math nor the footnote
        // extension (TDD 2.25).
        Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {}
    }
}

/// Reads the bodies of ONE document's disclosures.
///
/// The whole document is parsed at most once, and only when a contained body is asked
/// for, so a document of many quoted blocks costs one walk rather than one each. Every
/// call must pass the same `md`.
#[derive(Default)]
pub(crate) struct BodyTexts {
    whole: OnceCell<Whole>,
}

impl BodyTexts {
    /// The text the body at `body` ([`super::DisclosureSpan::body`]) would render as, or
    /// `None` when that range does not index `md`.
    pub(crate) fn text(&self, md: &str, body: &Range<usize>) -> Option<String> {
        let source = md.get(body.clone())?;
        // Nothing stands before the body on its line, so nothing encloses it.
        if md[..body.start].ends_with('\n') || body.start == 0 {
            return Some(body_plain_text(source));
        }
        let whole = self.whole.get_or_init(|| Whole::read(md));
        if !covers(&whole.containers, body) {
            return Some(body_plain_text(source));
        }
        if covers(&whole.html_blocks, body) {
            return Some(body_plain_text(&whole.html_source(md, body)));
        }
        Some(whole.slice(body).to_owned())
    }
}

/// Is `inner` inside one of `ranges`, which are in document order and do not overlap?
fn covers(ranges: &[Range<usize>], inner: &Range<usize>) -> bool {
    ranges[..ranges.partition_point(|r| r.start <= inner.start)]
        .last()
        .is_some_and(|r| inner.end <= r.end)
}

/// What one walk of the document yields.
#[derive(Default)]
struct Whole {
    /// The whole document's plain text.
    plain: String,
    /// `(source, plain)`: where each event's source begins, and where its text begins in
    /// [`Self::plain`]. Both ascend.
    marks: Vec<(usize, usize)>,
    /// The outermost block quotes and lists.
    containers: Vec<Range<usize>>,
    html_blocks: Vec<Range<usize>>,
    /// Every raw-HTML line, without its container's marker.
    html_lines: Vec<Range<usize>>,
}

impl Whole {
    fn read(md: &str) -> Self {
        let normalized = NormalizedMd::new(md);
        let md = normalized.as_str();
        let scripts = BlockScripts::scan(md);
        let mut whole = Self::default();
        let mut depth = 0usize;
        // `AsDisclosure`: the bodies asked about come from the preview's own walk.
        for (ev, src) in frontmatter::events(md, Show::AsDisclosure) {
            if let Event::Start(Tag::BlockQuote(_) | Tag::List(_)) = ev {
                if depth == 0 {
                    whole.containers.push(src.clone());
                }
                depth += 1;
            } else if let Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_)) = ev {
                depth = depth.saturating_sub(1);
            } else if let Event::Start(Tag::HtmlBlock) = ev {
                whole.html_blocks.push(src.clone());
            } else if let Event::Html(_) = ev {
                whole.html_lines.push(src.clone());
            }
            // An `End` carries its whole construct's range, so it would step backwards.
            if !matches!(ev, Event::End(_)) {
                whole.marks.push((src.start, whole.plain.len()));
            }
            push_plain(&ev, src.start, &scripts, &mut whole.plain);
        }
        whole
    }

    /// The text of the events beginning inside `body`.
    fn slice(&self, body: &Range<usize>) -> &str {
        let at = |source: usize| {
            self.marks
                .get(self.marks.partition_point(|(src, _)| *src < source))
                .map_or(self.plain.len(), |(_, plain)| *plain)
        };
        &self.plain[at(body.start)..at(body.end)]
    }

    /// `body`'s source without its container's markers, for a body that is part of one
    /// raw-HTML block and so reached no Markdown event.
    fn html_source(&self, md: &str, body: &Range<usize>) -> String {
        let first = self.html_lines.partition_point(|l| l.end <= body.start);
        self.html_lines[first..]
            .iter()
            .take_while(|line| line.start < body.end)
            .map(|line| &md[line.start.max(body.start)..line.end.min(body.end)])
            .collect()
    }
}

#[cfg(test)]
mod body_text_tests {
    use super::body_plain_text;

    #[test]
    fn emphasis_markers_are_stripped_so_a_query_matches_what_the_reader_would_see() {
        // Both directions of the defect this exists to avoid, in one fixture.
        let plain = super::body_plain_text("some **bold** and `code` here\n");
        assert!(plain.contains("bold"), "{plain:?}");
        assert!(plain.contains("code"), "{plain:?}");
        assert!(
            !plain.contains('*'),
            "a marker the page never shows: {plain:?}"
        );
        assert!(
            !plain.contains('`'),
            "a marker the page never shows: {plain:?}"
        );
    }

    #[test]
    fn a_query_split_by_markup_still_matches_the_rendered_word() {
        // `foo*bar*` renders as `foobar`, so searching the SOURCE would miss it.
        assert!(body_plain_text("foo*bar*\n").contains("foobar"));
    }

    #[test]
    fn separate_runs_do_not_run_together() {
        // Two paragraphs the reader sees apart must not form a match across the gap.
        let plain = super::body_plain_text("alpha\n\nbeta\n");
        assert!(!plain.contains("alphabeta"), "{plain:?}");
        assert!(plain.contains("alpha") && plain.contains("beta"));
    }

    #[test]
    fn a_tab_padded_table_reads_as_a_table_and_not_as_its_own_separators() {
        // The pre-pass case, stated as a behaviour: unnormalised this is ONE
        // paragraph whose text includes the `|`s, so `a | b` would match text the
        // rendered page never shows.
        let plain = super::body_plain_text("| a\t| b\t|\n|---\t|---\t|\n| c\t| d\t|\n");
        assert!(
            !plain.contains('|'),
            "cell separators are not text: {plain:?}"
        );
        for cell in ["a", "b", "c", "d"] {
            assert!(plain.contains(cell), "cell {cell:?} missing from {plain:?}");
        }
    }

    #[test]
    fn raw_html_inside_a_body_contributes_no_text() {
        let plain = super::body_plain_text("<div>markup</div>\n\nreal text\n");
        assert!(plain.contains("real text"));
        assert!(!plain.contains("div"), "{plain:?}");
    }

    #[test]
    fn a_soft_break_is_a_space_so_a_phrase_across_it_matches() {
        // The page shows `one two` (TDD 2.20), so find must too — and a hard break
        // still separates two lines the reader sees apart.
        // Under both line endings (a CRLF break is the same event, two bytes wide).
        for nl in ["\n", "\r\n"] {
            let soft = body_plain_text(&format!("one{nl}two{nl}"));
            assert!(soft.contains("one two"), "{soft:?}");
            let hard = body_plain_text(&format!("one\\{nl}two{nl}"));
            assert!(!hard.contains("one two"), "{hard:?}");
        }
    }

    #[test]
    fn an_empty_body_is_empty() {
        assert!(body_plain_text("").is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::super::scan_document;
    use super::*;

    /// Every closed body's text, one line per body, whitespace runs as one space.
    fn texts(md: &str) -> Vec<String> {
        let bodies = BodyTexts::default();
        scan_document(md, Show::AsDisclosure)
            .into_iter()
            .filter_map(|span| span.body)
            .map(|body| {
                let text = bodies.text(md, &body).expect("the body indexes md");
                text.split_whitespace().collect::<Vec<_>>().join(" ")
            })
            .collect()
    }

    /// `md` with `first` before its first line and `rest` before each later one.
    fn within(md: &str, first: &str, rest: &str) -> String {
        md.lines()
            .enumerate()
            .map(|(i, line)| {
                let marker = if i == 0 { first } else { rest };
                format!("{}\n", format!("{marker}{line}").trim_end())
            })
            .collect()
    }

    /// Bodies holding what a container's marker could be mistaken for.
    const SECTION: &str = concat!(
        "<details>\n<summary>Label</summary>\n\n",
        "Opening *words* of\nthe body.\n\n",
        "> its own quote\n\n",
        "```\n> code line\n  > indented\n```\n\n",
        "- item one\n- item two\n\nprose\n\n",
        "    > indented code\n\n",
        "</details>\n",
    );
    const SECTION_TEXT: &str = "Opening words of the body. its own quote > code line \
         > indented item one item two prose > indented code";

    /// The defect: in every container the body reads exactly as it does at top level.
    /// Without the whole-document walk the quoted ones read as nothing.
    #[test]
    fn a_body_reads_the_same_in_every_container() {
        assert_eq!(texts(SECTION), [SECTION_TEXT], "control: at top level");
        for (first, rest) in [
            ("> ", "> "),
            ("> > ", "> > "),
            (">> ", ">> "),
            ("- ", "  "),
            // Indented this far, a line read alone is code and keeps its `*`.
            ("100. ", "     "),
            ("- - - ", "      "),
            ("- > ", "  > "),
            ("> - ", ">   "),
            ("> 100. > ", ">      > "),
        ] {
            for eol in ["\n", "\r\n"] {
                let md = within(SECTION, first, rest).replace('\n', eol);
                assert_eq!(texts(&md), [SECTION_TEXT], "{md}");
            }
        }
    }

    #[test]
    fn a_lazy_continuation_line_is_part_of_the_body() {
        let md = "> > <details>\n> > <summary>S</summary>\n> >\n> > one\n> two\nthree\n> >\n> > </details>\n";
        assert_eq!(texts(md), ["one two three"]);
    }

    #[test]
    fn a_body_with_no_blank_lines_reads_whole_and_without_its_markers() {
        let md = "<details><summary>S</summary>\nline one\nline two\n</details>\n";
        assert_eq!(texts(md), ["line one line two"]);
        assert_eq!(texts(&within(md, "> ", "> ")), ["line one line two"]);
        assert_eq!(texts(&within(md, "> - ", ">   ")), ["line one line two"]);
    }

    /// Each block's text is its own: not the prose around it, not its neighbour's.
    #[test]
    fn neighbouring_and_nested_blocks_keep_to_their_own_text() {
        let md = concat!(
            "Before.\n\n> Lead.\n>\n",
            "> <details>\n> <summary>A</summary>\n>\n> alpha\n>\n> </details>\n",
            "> <details>\n> <summary>B</summary>\n>\n> beta\n>\n",
            "> <details>\n> <summary>C</summary>\n>\n> gamma\n>\n> </details>\n>\n",
            "> </details>\n>\n> Tail.\n\nAfter.\n",
        );
        assert_eq!(texts(md), ["alpha", "beta gamma", "gamma"]);
    }

    /// A block no container encloses is still reduced from its own slice alone, however
    /// it is indented and whatever else the document holds.
    #[test]
    fn an_uncontained_body_is_reduced_as_it_always_was() {
        let md = format!(
            "---\ntitle: \"T\"\n---\n\n> quote\n\n{SECTION}\n   {}\n<details><summary>S</summary>a *b*</details>\n\n[r]: /x\n",
            "<details>\n<summary>I</summary>\n\nsee [it][r]\n\n</details>\n"
        );
        let bodies = BodyTexts::default();
        let spans = scan_document(&md, Show::AsDisclosure);
        assert_eq!(spans.len(), 4, "precondition: {spans:?}");
        for body in spans.into_iter().filter_map(|s| s.body) {
            assert_eq!(
                bodies.text(&md, &body).as_deref(),
                Some(body_plain_text(&md[body]).as_str())
            );
        }
    }

    #[test]
    fn a_range_outside_the_document_has_no_text() {
        assert_eq!(BodyTexts::default().text("short", &(10..20)), None);
    }
}

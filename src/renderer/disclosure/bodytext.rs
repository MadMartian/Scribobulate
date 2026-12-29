//! The plain text of a collapsed body, wherever in the document the block stands.
//!
//! A body is read from the parse of the whole document and never from a copy of its
//! source, because neither of its ends is a place a copy can be cut:
//!
//! - inside a quote or a list item every line after the first carries the container's
//!   marker or indent, and which `>` is a marker and which is the author's own is the
//!   parser's answer. MEASURED on a copy: a quoted block previewed nothing, and find
//!   reported no match for a word in it.
//! - where no blank line stands between a tag and the text beside it, one raw-HTML block
//!   holds both. That text is literal, and only [`scan_html_block`] says which of it the
//!   page shows. MEASURED on a copy: find counted one match in a closed section that
//!   showed two when opened.
//!
//! So the walk below replays the tags as the renderer does and notes what each block's
//! body adds to the page.

use super::super::frontmatter::{self, Show};
use super::super::htmlblock::{scan_html_block, HtmlItem, PlacedItem};
use super::super::picture::{scan_image_tags, ImgTag};
use super::super::{
    is_inline_tag, is_inline_tag_end, BlockScripts, NormalizedMd, DEFAULT_SUMMARY_LABEL,
};
use super::{scan_document, DetailsTag};
use crate::fold::FoldKey;
use pulldown_cmark::{Event, Tag, TagEnd};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;

/// Append what one event of a body contributes to its plain text: its text and code runs,
/// with a newline wherever the reader sees two runs apart, so a query cannot match ACROSS
/// the gap. It is the reduction [`crate::outline`] performs to get a heading's display
/// text. `start` is where the event's source begins in the text `scripts` was scanned over.
///
/// **The residue, stated:** content that renders into a WIDGET rather than into buffer
/// text — a table cell — is reported here as its source text, which is not what a cell
/// search would index. A query matching only inside a collapsed table's
/// cells may therefore land, after expansion, on the cell hit the ordinary widget-tree
/// scan finds; the count is right, the intermediate position is approximate.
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
        // A block's text is `Whole::html_block`'s to read; an inline tag draws none.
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
/// The document is read only when a body is asked for, and at most once (with the pre-scan
/// for its labels), so a document of many closed blocks costs that once rather than each. Every call must pass the
/// same `md`.
#[derive(Default)]
pub(crate) struct BodyTexts {
    whole: OnceCell<Whole>,
}

impl BodyTexts {
    /// What the body of the disclosure `key` adds to the page once it is open, the blocks
    /// nested in it included with their labels — or `None` when `md` closes no such block.
    pub(crate) fn text(&self, md: &str, key: FoldKey) -> Option<&str> {
        let whole = self.whole.get_or_init(|| Whole::read(md));
        whole.plain.get(whole.bodies.get(&key)?.clone())
    }
}

/// What one walk of the document yields.
#[derive(Default)]
struct Whole {
    /// The text of every disclosure body, in document order; a nested one's once.
    plain: String,
    /// Where in [`Self::plain`] each closed disclosure's body is.
    bodies: HashMap<FoldKey, Range<usize>>,
}

/// A disclosure the walk is inside.
struct Frame {
    key: FoldKey,
    label: Option<String>,
    /// Whether the `<summary>` saying [`Self::label`] has gone by.
    label_read: bool,
    /// Where its body begins in the plain text, once its summary line is written.
    body: Option<usize>,
}

#[cfg(test)]
thread_local! {
    /// How many documents this thread has read, for a test that a reader is kept.
    pub(crate) static READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl Whole {
    fn read(md: &str) -> Self {
        #[cfg(test)]
        READS.with(|reads| reads.set(reads.get() + 1));
        // One document, like every other parse site (`super::super::normalize`) — and here
        // the pre-pass genuinely changes the answer: unnormalised, a tab-padded table is one
        // paragraph whose text carries the `|` separators.
        let normalized = NormalizedMd::new(md);
        let md = normalized.as_str();
        // The tight-construct delimiters (`^`, `~`, `==`, `~~`) are source, never rendered,
        // so they must not reach text that find searches.
        let scripts = BlockScripts::scan(md);
        let mut whole = Self::default();
        let mut open: Vec<Frame> = Vec::new();
        let mut labels: HashMap<FoldKey, String> = scan_document(md, Show::AsDisclosure)
            .into_iter()
            .filter_map(|span| Some((span.fold_key(), span.label?)))
            .collect();
        // The raw-HTML block being read: where it starts, and its lines without their
        // container's markers.
        let mut block: Option<(usize, String)> = None;
        // How many images the walk is inside. An image's alt text is never on the page: a
        // picture is, or a placeholder (`Renderer::alt_suppressed`).
        let mut images = 0_u32;
        // A cell's text is a label of its own, which an image is drawn beside and not in.
        let mut in_cell = false;
        // `AsDisclosure`: the bodies asked about come from the preview's own walk.
        for (ev, src) in frontmatter::events(md, Show::AsDisclosure) {
            match &ev {
                Event::Start(Tag::HtmlBlock) => block = Some((src.start, String::new())),
                Event::Html(line) => {
                    if let Some((_, html)) = &mut block {
                        html.push_str(line);
                    }
                }
                Event::End(TagEnd::HtmlBlock) => {
                    if let Some((start, html)) = block.take() {
                        whole.html_block(start, &html, &mut open, &mut labels);
                    }
                }
                // dispatch-selector: whether a body is being read, not which event arrived.
                _ if open.is_empty() => {}
                Event::Start(Tag::Image { .. }) => {
                    // Outside a cell it stands between the text before it and after it.
                    if images == 0 && !in_cell {
                        whole.plain.push('\n');
                    }
                    images += 1;
                }
                Event::End(TagEnd::Image) => images = images.saturating_sub(1),
                // dispatch-selector: whether an image is being read, not which event arrived.
                _ if images > 0 => {}
                Event::InlineHtml(html) => {
                    let draws = |tag: &ImgTag| matches!(tag, ImgTag::Candidate(_));
                    if !in_cell && scan_image_tags(html).iter().any(draws) {
                        whole.plain.push('\n');
                    }
                }
                // dispatch-selector: every other event goes to `push_plain`, which names them.
                _ => {
                    if matches!(
                        ev,
                        Event::Start(Tag::TableCell) | Event::End(TagEnd::TableCell)
                    ) {
                        in_cell = !in_cell;
                    }
                    push_plain(&ev, src.start, &scripts, &mut whole.plain);
                }
            }
        }
        whole
    }

    /// Replay one raw-HTML block beginning at source byte `start`, as the renderer's
    /// `feed_details_tag` does.
    fn html_block(
        &mut self,
        start: usize,
        html: &str,
        open: &mut Vec<Frame>,
        labels: &mut HashMap<FoldKey, String>,
    ) {
        let items = scan_html_block(html);
        let mut rest: &[PlacedItem] = &items;
        while let Some((placed, after)) = rest.split_first() {
            rest = after;
            match &placed.item {
                HtmlItem::Anchor(_) | HtmlItem::Image(ImgTag::Declared(_)) => {}
                HtmlItem::Image(_) => self.summary_line(open),
                HtmlItem::Disclosure(tag) => match tag {
                    DetailsTag::DetailsOpen { at, .. } => {
                        self.summary_line(open);
                        let key = FoldKey::from_source_offset(start + at);
                        open.push(Frame {
                            key,
                            label: labels.remove(&key),
                            label_read: false,
                            body: None,
                        });
                    }
                    DetailsTag::Text { text, .. } => self.body_line(text, open),
                    // The label was found when the block opened; another is text.
                    DetailsTag::SummaryText(text) => match open.last_mut() {
                        Some(frame)
                            if !frame.label_read
                                && frame.label.as_deref() == Some(text.as_str()) =>
                        {
                            frame.label_read = true;
                        }
                        _ => self.body_line(text, open),
                    },
                    DetailsTag::SummaryOpen => {}
                    DetailsTag::SummaryClose => self.summary_line(open),
                    DetailsTag::DetailsClose => {
                        if let Some(frame) = open.pop() {
                            let end = self.plain.len();
                            self.bodies
                                .insert(frame.key, frame.body.unwrap_or(end)..end);
                        }
                    }
                },
            }
        }
        // What follows is Markdown, and is body whatever the tags so far amounted to.
        self.summary_line(open);
    }

    /// Add `text`, which a raw-HTML block shows as it stands, to the body it is in.
    fn body_line(&mut self, text: &str, open: &mut [Frame]) {
        self.summary_line(open);
        if !open.is_empty() {
            self.line(text);
        }
    }

    /// Write the innermost block's summary line, if it has none yet. The label is part of
    /// the body AROUND it and not of its own: the reader sees it while the block is closed.
    fn summary_line(&mut self, open: &mut [Frame]) {
        let Some((frame, around)) = open.split_last_mut() else {
            return;
        };
        if frame.body.is_some() {
            return;
        }
        if !around.is_empty() {
            self.line(frame.label.as_deref().unwrap_or(DEFAULT_SUMMARY_LABEL));
        }
        frame.body = Some(self.plain.len());
    }

    /// Append `text` as lines of its own.
    fn line(&mut self, text: &str) {
        self.plain.push('\n');
        self.plain.push_str(text);
        self.plain.push('\n');
    }
}

/// The text of `body_src` as the body of a block of its own.
#[cfg(test)]
pub(crate) fn body_plain_text(body_src: &str) -> String {
    let md = in_section(body_src);
    BodyTexts::default()
        .text(&md, FoldKey::from_source_offset(0))
        .expect("the section is closed")
        .to_owned()
}

/// `body_src` as the spaced body of a section that starts the document.
#[cfg(test)]
pub(crate) fn in_section(body_src: &str) -> String {
    format!("<details>\n<summary>S</summary>\n\n{body_src}\n\n</details>\n")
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
        assert_eq!(body_plain_text("").trim(), "");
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
            .filter(|span| span.body.is_some())
            .map(|span| {
                let text = bodies.text(md, span.fold_key()).expect("a closed block");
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

    /// TDD 2.26s: find reaches a closed section's second label as it does any body text.
    #[test]
    fn a_label_that_labels_nothing_is_part_of_the_body_it_is_in() {
        for md in [
            "<details>\n<summary>A</summary>\n<summary>Bravo</summary>\n\nCharlie\n\n</details>\n",
            "<details>\n<summary>A\n<summary>Bravo\n\nCharlie\n\n</details>\n",
            "<details>\n<summary>A</summary>\n\n<summary>Bravo</summary>\n\nCharlie\n\n</details>\n",
        ] {
            assert_eq!(texts(md), ["Bravo Charlie"], "{md}");
        }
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
        assert_eq!(texts(md), ["alpha", "beta C gamma", "gamma"]);
    }

    /// What a block shares with its own tags is literal, and is read as the page shows it.
    #[test]
    fn text_in_a_block_with_the_tags_is_read_as_the_page_shows_it() {
        for (md, want) in [
            (
                "<details><summary>S</summary>a b\n\nc *d*\n\n</details>\n",
                "a b c d",
            ),
            (
                "<details>\n<summary>S</summary>\na\n\nb\n\n</details>\n",
                "a b",
            ),
            (
                "<details>\n<summary>S</summary>\n\na\n\n</p>b</details>\n",
                "a b",
            ),
            (
                "<details><summary>S</summary>a *b* &c</details>\n",
                "a *b* &c",
            ),
            ("<details>a<summary>S</summary>b</details>\n", "a b"),
            (
                "<details><summary>S</summary>a<script>x</script></details>\n",
                "a",
            ),
            ("<details><summary>S</summary></details>\n", ""),
            ("<details></details>\n", ""),
        ] {
            assert_eq!(texts(md), [want], "{md:?}");
            assert_eq!(texts(&within(md, "> ", "> ")), [want], "quoted {md:?}");
            assert_eq!(texts(&within(md, "- ", "  ")), [want], "listed {md:?}");
        }
    }

    /// An inner block's label is on the page only while the outer one is open, so it is
    /// part of the outer body; its own body is read without it.
    #[test]
    fn a_nested_label_belongs_to_the_body_around_it() {
        for (inner, label) in [
            ("<details><summary>In</summary>x</details>", "In"),
            ("<details>x</details>", "Details"),
        ] {
            for md in [
                format!("<details><summary>Out</summary>{inner}</details>\n"),
                format!("<details><summary>Out</summary>\n\n{inner}\n\n</details>\n"),
            ] {
                assert_eq!(texts(&md), [format!("{label} x"), "x".to_owned()], "{md:?}");
            }
        }
    }

    #[test]
    fn an_image_adds_no_text_and_parts_the_text_around_it() {
        for (body, want) in [
            ("a![*b* `c` ![d](e)](f)g", "a g"),
            ("a<img src=\"f\" alt=\"b\">g", "a g"),
            ("a<b>g</b>", "ag"),
            ("![b](f)", ""),
            // A cell's picture is drawn beside its text.
            ("| h |\n|---|\n| a![b](f)g |\n\ni![b](f)j", "h ag i j"),
        ] {
            assert_eq!(texts(&in_section(body)), [want], "{body:?}");
        }
    }

    /// The page resolves a link by a definition outside the block, so the body does too.
    #[test]
    fn a_reference_defined_outside_the_body_is_resolved() {
        let md = format!("{}\n[r]: /x\n", in_section("see [it][r] now"));
        assert_eq!(texts(&md), ["see it now"]);
    }

    #[test]
    fn front_matter_is_read_verbatim() {
        let md = "+++\ntitle = \"T*x*\"\n+++\n\n> quote\n";
        assert_eq!(texts(md), ["title = \"T*x*\""]);
    }

    #[test]
    fn a_block_the_document_does_not_close_has_no_text() {
        let bodies = BodyTexts::default();
        let md = "<details>\n<summary>S</summary>\n\ntext\n";
        assert_eq!(bodies.text(md, FoldKey::from_source_offset(0)), None);
        assert_eq!(bodies.text(md, FoldKey::from_source_offset(9)), None);
    }
}

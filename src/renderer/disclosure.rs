//! Pure scan of the disclosure tags in a raw-HTML fragment — `<details>`,
//! `</details>`, `<summary>`, `</summary>`. No GTK; fully unit-tested.
//!
//! Sibling of [`super::picture`], reading the same allowlist from
//! [`super::rawhtml`]. Two scanners rather than one because they answer different
//! questions about different elements; one allowlist because the *permitted set* is a
//! security posture and must have a single owner.
//!
//! # Why the grouping state cannot live in here
//!
//! A disclosure is not a fragment — it is a **span of the document**, and the parser
//! hands us its pieces separately. With the blank lines CommonMark requires,
//! pulldown-cmark emits:
//!
//! ```text
//!   HtmlBlock(<details><summary>Title</summary>)   <- one raw-HTML event
//!   Start(Paragraph) Text(…) End(Paragraph)        <- ORDINARY Markdown events
//!   HtmlBlock(</details>)                          <- another raw-HTML event
//! ```
//!
//! So the body needs no special rendering path at all — it is ordinary document
//! content, which is why rubric 2.26c can promise that everything renders exactly as
//! it does at top level. What the renderer must carry is the *pairing*, across events
//! this module never sees together. That state belongs to the renderer, exactly as
//! `<picture>`'s grouping does (ScrAP-147), and nesting makes it a **stack** rather
//! than a flag.
//!
//! # What "malformed" means here
//!
//! This scanner reports what it finds and judges nothing. An unclosed `<details>`, a
//! `<summary>` with no `<details>`, a second `<summary>` — all are emitted in
//! document order for the renderer to resolve, because the *recovery* rule is a
//! rendering decision (rubric 2.26d) and a scanner that silently dropped an unpaired
//! tag would deny the renderer the information it needs to recover well.

use super::rawhtml::{has_attr, RawHtml, RawHtmlElement, RawItem, TagKind};

/// The collapsed-summary body-preview shortening rule (TDD 2.26) — split out rather
/// than grown in here, per the file-size soft limit (`sdd/POLICY.md` § Code style),
/// mirroring how `tags.rs`/`tags/spec.rs` already split registration from decision.
mod preview;
pub(crate) use preview::preview_insert_text;

/// A body's plain text read in place, so neither a container's line markers nor the tags it
/// shares a line with are taken for it.
mod bodytext;
#[cfg(test)]
pub(crate) use bodytext::body_plain_text;
pub(crate) use bodytext::BodyTexts;
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use bodytext::READS;

/// What a block is CALLED, so a control built by one render can find it again in a
/// document that has since moved — the identity half of the fold key.
mod identity;
pub(crate) use identity::opening_delimiter;

/// Which `</details>` closes which `<details>`, and what labels each.
mod pairing;
pub(crate) use pairing::{scan_document, DisclosureSpan, Opening, SpanCursor};

/// The malformed section labels every surface is tested on.
#[cfg(test)]
pub(crate) mod malformed;

/// Which part of one raw-HTML event each disclosure was written from.
mod claims;
pub(crate) use claims::{Claimant, EventCuts, HtmlClaim, LineSources};

/// One disclosure-relevant tag from a raw-HTML fragment, in document order.
#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) enum DetailsTag {
    /// `<details>` — opens a disclosure block. `open` carries the HTML `open`
    /// attribute, which renders the block expanded (rubric 2.26b).
    ///
    /// `at` is the tag's own byte offset **within the fragment**, and it is what gives
    /// two `<details>` in ONE raw-HTML block two identities. Without it a block's
    /// offset was the whole of a disclosure's identity, so the compact GitHub form —
    /// two adjacent `<details>` with no blank line between them, which is one
    /// CommonMark type-6 block — gave both the same `FoldKey`: collapsing one
    /// collapsed both, and every lookup keyed on the offset answered with whichever
    /// came first (F-TEST-B-005).
    DetailsOpen { open: bool, at: usize },
    /// `</details>` — closes the innermost open disclosure block.
    DetailsClose,
    /// `<summary>` — opens the summary line.
    SummaryOpen,
    /// The literal text between `<summary>` and `</summary>`, whitespace-trimmed.
    ///
    /// **The summary's text arrives inside the raw HTML, not as a Markdown `Text`
    /// event** — `<details><summary>Title</summary>` is one `Tag::HtmlBlock`, so
    /// "Title" never reaches the renderer's ordinary event path. Extracting it here
    /// keeps this module the only place that has to understand the fragment; the
    /// alternative is the renderer re-scanning the same string for a second purpose.
    ///
    /// Emitted only for a non-empty run, so `<summary></summary>` yields no text and
    /// the renderer applies its default label (rubric 2.26d).
    SummaryText(String),
    /// `</summary>` — closes the summary line.
    SummaryClose,
    /// A literal-text run the block contributes to the page, in document order with
    /// the tags around it.
    ///
    /// **Interleaved rather than collected**, because WHERE a run sits decides which
    /// frame it belongs to. A run between `</summary>` and `</details>` is the block's
    /// BODY — the unspaced case rubric 2.26d covers, where the whole construct is one
    /// raw-HTML block and the body never becomes Markdown events. Emitted after the
    /// whole tag stream instead, it landed *outside* the disclosure: a collapsed block
    /// printed its body anyway and its toggle became a visible no-op, and the export
    /// dropped the run entirely.
    ///
    /// Which runs exist at all is [`super::rawhtml::RawHtml`]'s decision —
    /// the allowlist still governs, so a `<script>`'s text is not here.
    ///
    /// `at` is the run's byte offset **within the fragment**, which is what lets
    /// [`scan_document`] give an unspaced block a real source range for its body — the
    /// range the fold splice re-renders from when the reader opens it again.
    Text { at: usize, text: String },
}

/// Scan a raw-HTML fragment for the ordered disclosure tag stream.
///
/// Every consumer reads a tag through [`DisclosureReader`], never its own tag walk — the
/// preview renderer and the export sink alike — so the permitted set cannot be reproduced
/// approximately anywhere (CAM Document Rendering row 17: a construct taught to the
/// renderer alone is silently absent from every exported artefact).
pub(crate) fn scan_disclosure_tags(html: &str) -> Vec<DetailsTag> {
    // **One lexer, one input** (`rawhtml::lex`). The tags and the literal-text runs
    // arrive already interleaved in document order, from the same walk — so this
    // scanner cannot disagree with `literal_text_runs` about what a tag is. It did:
    // this loop found its own `<`s and knew nothing about raw-text elements, so a
    // `<summary>` written inside a `<script>` supplied a real disclosure's label
    // (F-SEC-210).
    let doc = RawHtml::lex(html);
    let mut reader = DisclosureReader::default();
    let mut tags = Vec::new();
    for item in doc.items() {
        reader.read(doc.src(), &item, |tag, _| tags.push(tag));
    }
    reader.finish(doc.src(), doc.lexed_end(), |tag, _| tags.push(tag));
    tags
}

/// Reads a lexed fragment's disclosure tags, one item at a time: what
/// [`scan_disclosure_tags`] is made of, and what `renderer::htmlblock` reads beside the
/// block's images and anchors.
#[derive(Debug, Default)]
pub(super) struct DisclosureReader {
    /// Byte offset just past the last `<summary>`'s `>`, while one is open.
    ///
    /// A label never closed still ends: at the next `<details>`, `</details>` or
    /// `<summary>`, or else with its raw-HTML block. So its words are never lost, and it
    /// takes nothing from the Markdown below, as a half-typed tag must not.
    summary_from: Option<usize>,
}

impl DisclosureReader {
    /// End a `<summary>` still open at byte `at` of `src`, as its `</summary>` would.
    pub(super) fn finish(&mut self, src: &str, at: usize, mut push: impl FnMut(DetailsTag, usize)) {
        if let Some(from) = self.summary_from.take() {
            label_text(&src[from..at.max(from)], at, &mut push);
            push(DetailsTag::SummaryClose, at);
        }
    }

    /// Hand `push` each disclosure tag `item` of the fragment `src` amounts to, with the
    /// byte offset just past it.
    pub(super) fn read(
        &mut self,
        src: &str,
        item: &RawItem<'_>,
        mut push: impl FnMut(DetailsTag, usize),
    ) {
        let tag = match item {
            RawItem::Text(run) => {
                if let Some((text, end)) = literal_run(run.at, run.text) {
                    push(text, end);
                }
                return;
            }
            RawItem::Tag(tag) => tag,
        };
        let TagKind::Known(el) = tag.kind else {
            // An unrecognised element contributes no disclosure tag. Its *text* was
            // already decided by the lexer, which is the point of reading one stream.
            return;
        };
        if matches!(
            el,
            RawHtmlElement::DetailsOpen
                | RawHtmlElement::DetailsClose
                | RawHtmlElement::SummaryOpen
        ) {
            self.finish(src, tag.at, &mut push);
        }
        match el {
            RawHtmlElement::DetailsOpen => push(
                DetailsTag::DetailsOpen {
                    // `open` is boolean: presence is the whole signal.
                    open: has_attr(tag.lower, "open"),
                    at: tag.at,
                },
                tag.end,
            ),
            RawHtmlElement::DetailsClose => push(DetailsTag::DetailsClose, tag.end),
            RawHtmlElement::SummaryOpen => {
                push(DetailsTag::SummaryOpen, tag.end);
                self.summary_from = Some(tag.end);
            }
            RawHtmlElement::SummaryClose => {
                if let Some(from) = self.summary_from.take() {
                    label_text(&src[from..tag.at], tag.end, &mut push);
                }
                push(DetailsTag::SummaryClose, tag.end);
            }
            // Image elements are allowlisted but belong to `renderer::picture`. Named
            // explicitly rather than caught by a `_` arm so that adding an element to
            // the allowlist fails to compile here until someone decides whether this
            // scanner cares about it — a wildcard would render it as nothing, silently.
            RawHtmlElement::PictureOpen
            | RawHtmlElement::PictureClose
            | RawHtmlElement::Source
            | RawHtmlElement::Img => {}
        }
    }
}

/// The words of a label, as the tag that carries them; nothing for an empty one.
fn label_text(raw: &str, end: usize, push: &mut impl FnMut(DetailsTag, usize)) {
    let text = htmlmark::read::one_line(raw);
    if !text.is_empty() {
        push(DetailsTag::SummaryText(text), end);
    }
}

/// One literal run, trimmed, and the offset just past it; `None` when nothing but
/// whitespace is left — the block separator around it is the renderer's to decide, not the
/// document's.
fn literal_run(at: usize, text: &str) -> Option<(DetailsTag, usize)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    // The offset follows the TRIM, so it names the first character actually shown.
    let at = at + (text.len() - text.trim_start().len());
    Some((
        DetailsTag::Text {
            at,
            text: trimmed.to_owned(),
        },
        at + trimmed.len(),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::frontmatter::Show;
    use super::{scan_disclosure_tags, scan_document, DetailsTag};

    fn open_at(at: usize) -> DetailsTag {
        DetailsTag::DetailsOpen { open: false, at }
    }
    fn open() -> DetailsTag {
        open_at(0)
    }
    fn open_expanded_at(at: usize) -> DetailsTag {
        DetailsTag::DetailsOpen { open: true, at }
    }
    fn open_expanded() -> DetailsTag {
        open_expanded_at(0)
    }
    fn text_at(at: usize, text: &str) -> DetailsTag {
        DetailsTag::Text {
            at,
            text: text.to_owned(),
        }
    }

    #[test]
    fn scans_a_whole_disclosure_header_in_order() {
        assert_eq!(
            scan_disclosure_tags("<details><summary>Title</summary>"),
            vec![
                open(),
                DetailsTag::SummaryOpen,
                DetailsTag::SummaryText("Title".into()),
                DetailsTag::SummaryClose
            ]
        );
    }

    #[test]
    fn the_open_attribute_is_detected_in_every_html_spelling() {
        // HTML boolean attributes: presence is the signal, whatever the value says.
        for src in [
            "<details open>",
            "<details OPEN>",
            "<details open=\"\">",
            "<details open=\"open\">",
            "<details open=\"false\">",
            "<details\topen>",
            "<details open >",
        ] {
            assert_eq!(
                scan_disclosure_tags(src),
                vec![open_expanded()],
                "{src} should scan as expanded"
            );
        }
    }

    #[test]
    fn a_details_without_open_is_collapsed() {
        assert_eq!(scan_disclosure_tags("<details>"), vec![open()]);
        assert_eq!(scan_disclosure_tags("<details class=\"x\">"), vec![open()]);
    }

    #[test]
    fn an_attribute_merely_starting_with_open_does_not_expand() {
        // `opened` and `open-thing` are not the `open` attribute. Without the
        // name-end check this scans as expanded and a collapsed block silently
        // renders open — a wrong render with nothing to indicate it.
        assert_eq!(scan_disclosure_tags("<details opened>"), vec![open()]);
        assert_eq!(scan_disclosure_tags("<details data-open>"), vec![open()]);
    }

    #[test]
    fn close_tags_are_not_read_as_open_tags() {
        assert_eq!(
            scan_disclosure_tags("</details></summary>"),
            vec![DetailsTag::DetailsClose, DetailsTag::SummaryClose]
        );
    }

    #[test]
    fn nesting_is_reported_flat_for_the_renderer_to_stack() {
        // The scanner does not pair; the renderer carries the stack across events.
        assert_eq!(
            scan_disclosure_tags("<details><details open></details></details>"),
            vec![
                open_at(0),
                // Each `<details>` carries its OWN offset, which is what gives two in
                // one block two identities.
                open_expanded_at(9),
                DetailsTag::DetailsClose,
                DetailsTag::DetailsClose
            ]
        );
    }

    #[test]
    fn malformed_input_is_reported_not_judged() {
        // Recovery is the renderer's decision (rubric 2.26d), so an unpaired tag must
        // reach it rather than being swallowed here.
        assert_eq!(
            scan_disclosure_tags("</details>"),
            vec![DetailsTag::DetailsClose]
        );
        assert_eq!(
            scan_disclosure_tags("<summary>orphan</summary>"),
            vec![
                DetailsTag::SummaryOpen,
                DetailsTag::SummaryText("orphan".into()),
                DetailsTag::SummaryClose
            ]
        );
        assert_eq!(scan_disclosure_tags("<details>"), vec![open()]);
    }

    #[test]
    fn unterminated_tag_does_not_hang_or_panic() {
        // A document is untrusted input (TDD 2.7); a truncated tag must terminate the
        // scan rather than loop.
        assert_eq!(scan_disclosure_tags("<details"), vec![]);
        assert_eq!(scan_disclosure_tags("<details><summary"), vec![open()]);
    }

    /// F-010 in this scanner: `find('>')` split the tag at a `>` inside a quoted
    /// attribute value, so the tag's own tail was re-scanned as markup.
    #[test]
    fn a_bracket_inside_a_quoted_attribute_does_not_split_the_tag() {
        assert_eq!(
            scan_disclosure_tags("<details title=\"a>b\"><summary>S</summary></details>"),
            vec![
                open(),
                DetailsTag::SummaryOpen,
                DetailsTag::SummaryText("S".into()),
                DetailsTag::SummaryClose,
                DetailsTag::DetailsClose,
            ]
        );
    }

    /// F-SEC-004: `open` was read out of a *different* attribute's quoted value, so a
    /// document could force a disclosure open by titling it.
    #[test]
    fn open_is_not_read_out_of_another_attributes_value() {
        assert_eq!(
            scan_disclosure_tags("<details title=\"open\"></details>"),
            vec![open(), DetailsTag::DetailsClose]
        );
    }

    #[test]
    fn image_elements_are_ignored_by_this_scanner() {
        // They are allowlisted, but they are `renderer::picture`'s to interpret.
        assert_eq!(
            scan_disclosure_tags("<picture><img src=\"a.png\"></picture>"),
            vec![]
        );
    }

    #[test]
    fn unpermitted_elements_are_dropped() {
        assert_eq!(
            scan_disclosure_tags("<script>alert(1)</script><div>x</div>"),
            vec![]
        );
    }

    /// **F-SEC-210.** This scanner used to walk its own tags, knowing nothing about
    /// raw-text elements — so a `<summary>` written inside a `<script>` supplied a
    /// real disclosure's LABEL, and a `<details>` inside one opened a real, foldable
    /// block. `literal_text_runs` answered the same input with nothing, which is the
    /// two-walks-one-string divergence the shared lexer removes.
    #[test]
    fn a_disclosure_tag_inside_a_script_is_not_a_tag() {
        assert_eq!(
            scan_disclosure_tags(
                "<details>\n<script>\n<summary>SCRIPT SOURCE AS LABEL</summary>\n</script>\n</details>"
            ),
            vec![open(), DetailsTag::DetailsClose],
            "no SummaryText, and no summary frame"
        );
        assert_eq!(
            scan_disclosure_tags("<details>a<script><details open></script>b</details>"),
            vec![
                open(),
                DetailsTag::Text {
                    at: 9,
                    text: "a".into()
                },
                DetailsTag::Text {
                    at: 41,
                    text: "b".into()
                },
                DetailsTag::DetailsClose
            ],
            "the second `<details>` is script source, not a disclosure"
        );
        for name in [
            "style", "textarea", "title", "xmp", "iframe", "noembed", "noframes",
        ] {
            let src = format!("<details><{name}><summary>L</summary></{name}></details>");
            assert_eq!(
                scan_disclosure_tags(&src),
                vec![open(), DetailsTag::DetailsClose],
                "<{name}> content is not markup"
            );
        }
    }

    /// The summary label is the one string in this feature that carries RAW markup
    /// rather than escaped text, so what can reach it matters. With the shared lexer
    /// a script cannot; an ordinary unrecognised element still can, and this pins
    /// that as the deliberate state rather than an oversight.
    #[test]
    fn a_summary_label_is_the_fragments_own_bytes() {
        assert_eq!(
            scan_disclosure_tags("<details><summary>a<b>c</b>d</summary></details>"),
            vec![
                open(),
                DetailsTag::SummaryOpen,
                DetailsTag::SummaryText("a<b>c</b>d".into()),
                DetailsTag::SummaryClose,
                DetailsTag::DetailsClose
            ]
        );
        // Its character references are read, as the page they are on would be.
        assert!(
            scan_disclosure_tags("<details><summary>Q&amp;A &lt; 4</summary></details>")
                .contains(&DetailsTag::SummaryText("Q&A < 4".into()))
        );
    }

    /// Text is given to the innermost open disclosure alone, and reaches those around it as
    /// each closes.
    #[test]
    fn text_in_many_disclosures_is_scanned_at_once_and_still_belongs_to_each() {
        let md = "<details>a<details>b</details>c<details>d</details></details>";
        let bodies: Vec<_> = scan_document(md, Show::AsDisclosure)
            .into_iter()
            .map(|span| span.body.map(|body| &md[body]))
            .collect();
        assert_eq!(
            bodies,
            [
                Some("a<details>b</details>c<details>d"),
                Some("b"),
                Some("d")
            ]
        );
        // Counted, not timed: text given to every open disclosure is looked at once each.
        const PER_BYTE: usize = 4;
        let many = "<details>x".repeat(60_000);
        let (spans, _) = htmlmark::work::within(PER_BYTE * many.len(), || {
            scan_document(&many, Show::AsDisclosure)
        });
        assert_eq!(spans.len(), 60_000);
    }

    #[test]
    fn tags_are_found_amongst_surrounding_text() {
        // And the text between them is interleaved in document order, so each run
        // reaches the frame it sits inside rather than following the whole stream.
        assert_eq!(
            scan_disclosure_tags("lead <details open> trail </details> end"),
            vec![
                text_at(0, "lead"),
                open_expanded_at(5),
                text_at(20, "trail"),
                DetailsTag::DetailsClose,
                text_at(37, "end"),
            ]
        );
    }

    #[test]
    fn summary_text_is_extracted_and_trimmed() {
        // The renderer cannot get this from a Markdown Text event — it is inside the
        // raw HTML block — so the scanner is the only place it can come from.
        assert_eq!(
            scan_disclosure_tags("<details>\n<summary>  Spaced  </summary>\n"),
            vec![
                open(),
                DetailsTag::SummaryOpen,
                DetailsTag::SummaryText("Spaced".into()),
                DetailsTag::SummaryClose
            ]
        );
    }

    #[test]
    fn an_empty_summary_yields_no_text_so_the_renderer_can_default_it() {
        // Rubric 2.26d: a missing label shows "Details". Emitting an empty SummaryText
        // would make the renderer decide between "" and absent, which is a distinction
        // with no meaning here.
        assert_eq!(
            scan_disclosure_tags("<summary></summary>"),
            vec![DetailsTag::SummaryOpen, DetailsTag::SummaryClose]
        );
        assert_eq!(
            scan_disclosure_tags("<summary>   </summary>"),
            vec![DetailsTag::SummaryOpen, DetailsTag::SummaryClose]
        );
    }

    /// TDD 2.26s: an unclosed label keeps its words and ends where a parser would end it,
    /// taking nothing that follows its section.
    #[test]
    fn an_unclosed_summary_ends_at_its_sections_tags_or_its_block() {
        let label = |text: &str| {
            [
                DetailsTag::SummaryOpen,
                DetailsTag::SummaryText(text.into()),
                DetailsTag::SummaryClose,
            ]
        };
        let tags = |html: &str| scan_disclosure_tags(html);
        assert_eq!(
            tags("<details><summary>Title"),
            [vec![open()], label("Title").to_vec()].concat()
        );
        assert_eq!(
            tags("<details><summary>A</details>after"),
            [
                vec![open()],
                label("A").to_vec(),
                vec![DetailsTag::DetailsClose, text_at(29, "after")]
            ]
            .concat()
        );
        assert_eq!(
            tags("<summary>A<summary>B</summary>"),
            [label("A"), label("B")].concat()
        );
        // A tag left half typed is not part of the words.
        assert_eq!(tags("<summary>A</summ"), label("A"));
    }

    #[test]
    fn a_bodys_tight_construct_markers_never_reach_the_searchable_text() {
        // The defect: `^` and `~` are SOURCE delimiters the page never shows, and this
        // reduction used to pass them straight through. Find then counted a match on a
        // character the reader cannot see, and a search for the word as RENDERED missed.
        let plain = super::body_plain_text("The 5^th^ of H~2~O.\n");
        assert!(
            plain.contains("5th"),
            "the rendered word is searchable: {plain:?}"
        );
        assert!(
            plain.contains("H2O"),
            "and so is the subscript's: {plain:?}"
        );
        assert!(
            !plain.contains('^'),
            "no superscript delimiter survives: {plain:?}"
        );
        assert!(
            !plain.contains('~'),
            "no subscript delimiter survives: {plain:?}"
        );
    }

    #[test]
    fn a_delimiter_inside_inline_code_is_kept_because_the_page_shows_it() {
        // The other side of the same rule, and the reason `Event::Code` does NOT go
        // through the reduction: inside a code span the character is literal content, so
        // suppressing it would make text the reader CAN see unsearchable.
        let plain = super::body_plain_text("Use `a^b` in the shell.\n");
        assert!(
            plain.contains("a^b"),
            "a caret inside inline code is real text: {plain:?}"
        );
    }
}

#[cfg(test)]
mod document_scan_tests {
    use super::super::frontmatter::Show;
    use super::{scan_document, DisclosureSpan};

    fn shape(md: &str) -> Vec<(usize, bool, bool)> {
        scan_document(md, Show::AsDisclosure)
            .into_iter()
            .map(
                |DisclosureSpan {
                     start, open, body, ..
                 }| (start, open, body.is_some()),
            )
            .collect()
    }

    /// **F-TEST-B-005 and F-AUD-201, which always co-occur.** Two `<details>` with no
    /// blank line between them are ONE CommonMark type-6 HTML block — ordinary
    /// GitHub-flavoured Markdown, and what a compact hand-written document looks like.
    /// Keyed on the block alone, both took one `FoldKey`: collapsing one collapsed
    /// both, `foldreveal`'s lookup answered with whichever came first, and find's
    /// hidden-hit list emitted two hits carrying one key. The body accumulator was per
    /// block too, so the second block's recorded body began inside the first's — and
    /// the fold splice re-renders from exactly that range.
    #[test]
    fn two_disclosures_in_one_block_have_two_identities() {
        let md = "<details><summary>A</summary>alpha</details>\n                  <details><summary>B</summary>beta</details>\n";
        let spans = scan_document(md, Show::AsDisclosure);
        assert_eq!(spans.len(), 2, "two disclosures: {spans:?}");
        assert_eq!(
            spans[0].start, spans[1].start,
            "precondition: they really are one raw-HTML block"
        );
        assert_ne!(
            spans[0].fold_key(),
            spans[1].fold_key(),
            "but two identities: {spans:?}"
        );

        let (first, second) = (
            spans[0].body.clone().expect("closed"),
            spans[1].body.clone().expect("closed"),
        );
        assert_eq!(&md[first.clone()], "alpha", "the first block's own body");
        assert_eq!(&md[second.clone()], "beta", "the second block's own body");
        assert!(
            first.end <= second.start,
            "and they do not overlap: {first:?} vs {second:?}"
        );
    }

    /// The compact single-line form, which is the same shape one level down.
    #[test]
    fn a_single_line_disclosure_keys_on_its_own_tag() {
        let md = "<details><summary>S</summary>body</details>\n";
        let spans = scan_document(md, Show::AsDisclosure);
        assert_eq!(spans.len(), 1);
        assert_eq!(
            spans[0].fold_key(),
            crate::fold::FoldKey::from_source_offset(0),
            "one block, one tag, at the block's own offset"
        );
        assert_eq!(&md[spans[0].body.clone().expect("closed")], "body");
    }

    /// Text before the first `<details>` in a block belongs to no disclosure, so it
    /// must not extend one's body downwards. (`<hr>` opens the raw-HTML block and is
    /// void, so `lead` is an ordinary shown run at the block's top level.)
    #[test]
    fn text_outside_a_disclosure_extends_no_body() {
        let md = "<hr>lead\n<details><summary>S</summary>body</details>\n";
        let spans = scan_document(md, Show::AsDisclosure);
        assert_eq!(spans.len(), 1, "one disclosure: {spans:?}");
        assert_eq!(&md[spans[0].body.clone().expect("closed")], "body");
    }

    #[test]
    fn a_closed_block_reports_its_body() {
        let md = "before\n\n<details>\n<summary>S</summary>\n\nbody\n\n</details>\n";
        let spans = scan_document(md, Show::AsDisclosure);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].start, md.find("<details>").unwrap());
        let body = spans[0].body.clone().expect("a closed block has a body");
        assert!(
            md[body.clone()].contains("body"),
            "the body spans the content between the tags: {:?}",
            &md[body]
        );
    }

    /// TDD 2.26s: which `<summary>` labels which section is decided once, here.
    #[test]
    fn a_section_is_labelled_by_the_first_summary_ahead_of_its_content() {
        let labels = |md: &str| -> Vec<Option<String>> {
            scan_document(md, Show::AsDisclosure)
                .into_iter()
                .map(|span| span.label)
                .collect()
        };
        let s = Some("S".to_owned());
        for md in [
            "<details><img src=a.png>text<summary>S</summary></details>",
            "<details>\n<summary>S\n\nbody\n\n</details>\n",
            "<details>\n\n<summary>S</summary>\n\nbody\n\n</details>\n",
            "<details>\n<summary>S</summary>\n<summary>T</summary>\n</details>\n",
        ] {
            assert_eq!(labels(md), std::slice::from_ref(&s), "{md}");
        }
        for md in [
            "<details></details>\n<summary>S</summary>\n",
            "<details><summary></summary><summary>S</summary></details>",
            "<details>\n\nbody\n\n<summary>S</summary>\n\n</details>\n",
            "<details>\n\n> <summary>S</summary>\n\n</details>\n",
        ] {
            assert_eq!(labels(md), [None], "{md}");
        }
        assert_eq!(
            labels("<details><details><summary>S</summary></details></details>"),
            [None, s]
        );
    }

    #[test]
    fn an_unclosed_block_reports_no_body() {
        // The whole reason this scan exists: the renderer must not collapse this one,
        // because a frame that never pops suppresses the rest of the document.
        let md = "<details>\n<summary>S</summary>\n\nbody\n\n## After\n";
        assert_eq!(shape(md), vec![(0, false, false)]);
    }

    #[test]
    fn the_open_attribute_is_carried_through() {
        let md = "<details open>\n<summary>S</summary>\n\nbody\n\n</details>\n";
        assert_eq!(shape(md), vec![(0, true, true)]);
    }

    #[test]
    fn nesting_pairs_innermost_first() {
        let md = concat!(
            "<details>\n<summary>Outer</summary>\n\n",
            "<details>\n<summary>Inner</summary>\n\ninner\n\n</details>\n\n",
            "</details>\n"
        );
        let spans = scan_document(md, Show::AsDisclosure);
        assert_eq!(spans.len(), 2);
        assert!(spans[0].body.is_some(), "the outer block closes");
        assert!(spans[1].body.is_some(), "the inner block closes");
        let (outer, inner) = (
            spans[0].body.clone().unwrap(),
            spans[1].body.clone().unwrap(),
        );
        assert!(
            outer.start < inner.start && inner.end < outer.end,
            "the inner body nests inside the outer one: {outer:?} vs {inner:?}"
        );
    }

    #[test]
    fn an_unclosed_inner_block_takes_the_only_close_tag() {
        // `</details>` closes the INNERMOST open block, so with one close tag between
        // two openers it is the inner one that closes and the OUTER one that is left
        // unpaired. Stated as a test because the opposite reading is the intuitive
        // one, and it decides which block the renderer refuses to fold.
        let md = concat!(
            "<details>\n<summary>Outer</summary>\n\n",
            "<details>\n<summary>Inner</summary>\n\ninner\n\n</details>\n\n",
            "after\n"
        );
        let spans = scan_document(md, Show::AsDisclosure);
        assert_eq!(spans.len(), 2);
        assert!(spans[0].body.is_none(), "the outer block never closes");
        assert!(spans[1].body.is_some(), "the inner block does");
    }

    #[test]
    fn a_stray_close_tag_pairs_with_nothing() {
        // It must not underflow, and it must not retroactively close a later block.
        let md = "</details>\n\n<details>\n<summary>S</summary>\n\nbody\n";
        assert_eq!(
            shape(md),
            vec![(md.find("<details>").unwrap(), false, false)]
        );
    }

    #[test]
    fn a_document_with_no_disclosures_scans_to_nothing() {
        assert!(scan_document("# Just a heading\n\nand prose.\n", Show::AsDisclosure).is_empty());
        assert!(scan_document("", Show::AsDisclosure).is_empty());
    }

    #[test]
    fn two_siblings_are_reported_separately_and_in_order() {
        let md = concat!(
            "<details>\n<summary>One</summary>\n\na\n\n</details>\n\n",
            "<details open>\n<summary>Two</summary>\n\nb\n\n</details>\n"
        );
        let spans = scan_document(md, Show::AsDisclosure);
        assert_eq!(spans.len(), 2);
        assert!(spans[0].start < spans[1].start, "document order");
        assert!(
            !spans[0].open && spans[1].open,
            "each carries its own attribute"
        );
        assert!(spans.iter().all(|s| s.body.is_some()));
    }

    #[test]
    fn the_scan_agrees_with_the_fragment_scanner_about_what_a_details_is() {
        // One allowlist, one recogniser: a shape the fragment scanner refuses must not
        // appear here either, or the renderer would consult a pairing for a block it
        // never opens and every later ordinal would be off by one.
        for md in [
            "<detailsx>\n\nbody\n",
            "<div>\n\nbody\n",
            "<script>\n\nbody\n",
        ] {
            assert!(
                scan_document(md, Show::AsDisclosure).is_empty(),
                "{md:?} is not a disclosure"
            );
        }
    }
}

#[cfg(test)]
mod span_cursor_tests {
    use super::{DisclosureSpan, SpanCursor};

    fn span(start: usize, closed: bool) -> DisclosureSpan {
        DisclosureSpan {
            start,
            at: 0,
            open: false,
            label: None,
            body: closed.then(|| start..start + 10),
        }
    }

    #[test]
    fn it_answers_each_span_in_document_order() {
        let spans = [span(0, true), span(50, false), span(90, true)];
        let mut cursor = SpanCursor::default();
        assert!(cursor.opening(&spans, 0).closed);
        assert!(!cursor.opening(&spans, 50).closed);
        assert!(cursor.opening(&spans, 90).closed);
        assert_eq!(cursor.seen(), 3);
    }

    /// The fail-safe. A walk that disagrees with the pre-scan is answered "not
    /// closed", which can only ever render MORE of the document — a wrong "closed"
    /// collapses a frame that never pops and deletes everything after it.
    #[test]
    fn a_disagreement_answers_unclosed_and_still_advances() {
        let spans = [span(0, true), span(50, true)];
        let mut cursor = SpanCursor::default();
        assert!(
            !cursor.opening(&spans, 7).closed,
            "offset 7 is not the span's own start"
        );
        assert_eq!(cursor.seen(), 1, "and the cursor still advanced past it");
        assert!(
            !cursor.opening(&spans, 999).closed,
            "the walk is now one ahead of the scan, so every later block disagrees too"
        );
    }

    #[test]
    fn running_past_the_end_is_a_disagreement_not_a_panic() {
        let mut cursor = SpanCursor::default();
        assert!(!cursor.opening(&[], 0).closed);
    }

    #[test]
    fn a_resumed_cursor_starts_where_the_scratch_walk_stood() {
        // A region render resumes by CLONING the scratch walk's cursor whole (it
        // travels inside `RegionSeed`), not by rebuilding one from a count — so what
        // is pinned here is that the clone answers for the span the original had
        // reached, not the one it started at.
        let spans = [span(0, false), span(50, true)];
        let mut scratch = SpanCursor::default();
        assert!(!scratch.opening(&spans, 0).closed);
        let mut resumed = scratch.clone();
        assert!(resumed.opening(&spans, 50).closed);
    }
}

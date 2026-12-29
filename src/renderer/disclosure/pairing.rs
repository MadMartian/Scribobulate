//! The document's `<details>` blocks, paired with their `</details>` and their labels by one
//! walk of the whole document, which the forward-only walks of each sink index into.

use super::super::frontmatter::{self, Show};
use super::super::NormalizedMd;
use super::{scan_disclosure_tags, DetailsTag, LineSources};

/// Widen `range` to hold `run` as well.
fn extend(range: &mut Option<std::ops::Range<usize>>, run: &std::ops::Range<usize>) {
    htmlmark::work::charge(1);
    *range = Some(match range.take() {
        Some(held) => held.start.min(run.start)..held.end.max(run.end),
        None => run.clone(),
    });
}

/// One `<details>` block the document declares, in document order.
///
/// Produced by [`scan_document`], which walks the same event stream the renderer
/// walks — so the Nth span is the Nth `<details>` the renderer will open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisclosureSpan {
    /// Source byte offset where the opening raw-HTML **block** begins.
    ///
    /// This is the BLOCK's offset, which is what the renderer's walk knows when it
    /// reaches the block — so it is what the cursor's cross-check compares. It is
    /// deliberately NOT the disclosure's identity: see [`Self::at`].
    pub start: usize,
    /// The `<details>` tag's own byte offset **within** that block.
    ///
    /// `start + at` is the disclosure's identity ([`Self::fold_key`]). Two `<details>`
    /// in one raw-HTML block share `start` and differ here, which is the whole reason
    /// this field exists (F-TEST-B-005).
    pub at: usize,
    /// The HTML `open` attribute, which renders the block expanded (rubric 2.26b).
    pub open: bool,
    /// The words of the `<summary>` that labels the block, or `None` where it names
    /// itself nothing.
    ///
    /// The first `<summary>` after the `<details>`, with no other disclosure tag between
    /// them: in the same raw-HTML block, or in one that follows it with nothing but raw
    /// HTML that shows no text in between. Every other `<summary>` is ordinary text.
    pub label: Option<String>,
    /// Source byte range of the block's BODY: everything after the opening raw-HTML
    /// block up to the `</details>` that closes it.
    ///
    /// `None` when the block is **never closed** — and that distinction is the whole
    /// reason this scan exists. See [`scan_document`].
    pub body: Option<std::ops::Range<usize>>,
}

impl DisclosureSpan {
    /// This disclosure's identity — the source byte offset of its own `<details>` tag.
    ///
    /// **The one place the key is derived from a span**, so a consumer cannot mint one
    /// from `start` alone and collide with a sibling in the same block. The renderer
    /// mints the same value from its own walk (`start.rs`, `event_src.start + at`);
    /// that the two agree is what `SpanCursor` cross-checks.
    pub(crate) fn fold_key(&self) -> crate::fold::FoldKey {
        crate::fold::FoldKey::from_source_offset(self.start + self.at)
    }
}

/// A document-order cursor over [`scan_document`]'s spans — the ONE answer to "is the
/// Nth `<details>` closed?", held by every walk that asks it.
///
/// **Both sinks ask, and the fail-safe is the answer's whole value.** The preview
/// renderer and the export walk each open frames from the same pre-scan, so each needs
/// the cursor; when each carried its own, the export's copy had lost the `start`
/// cross-check and the diagnostic with it, so a divergence between the two walks was
/// silent there and loud here. Divergence cannot happen while both parse the same
/// string with the same options — which is exactly why the check must exist: nothing
/// else would ever report that the premise had stopped holding.
#[derive(Debug, Clone, Default)]
pub(crate) struct SpanCursor {
    seen: usize,
}

impl SpanCursor {
    /// How many `<details>` this cursor has answered for — the index of the span the
    /// NEXT call will consume, which is a frame's identity in the pre-scan.
    #[cfg(test)]
    pub(crate) fn seen(&self) -> usize {
        self.seen
    }

    /// Is the `<details>` opening at source byte `block_start` ever CLOSED, and what is
    /// it labelled?
    ///
    /// Only a closed block may collapse: a collapsed frame that never pops suppresses
    /// every remaining event, so an unclosed one would delete the rest of the document
    /// (rubric 2.26d).
    ///
    /// Advances once per `<details>` however the block turns out. A disagreement
    /// between the pre-scan's offset and the walk's is logged and answered **`false`**
    /// — the reply that can only ever render MORE of the document, never less.
    pub(crate) fn opening<'a>(
        &mut self,
        spans: &'a [DisclosureSpan],
        block_start: usize,
    ) -> Opening<'a> {
        let span = spans.get(self.seen);
        self.seen += 1;
        match span {
            Some(span) if span.start == block_start => Opening {
                closed: span.body.is_some(),
                label: span.label.as_deref(),
            },
            other => {
                log::error!(
                    "disclosure pre-scan disagrees with the render walk at source byte \
                     {block_start} (scan says {:?}); treating the block as unclosed so \
                     nothing after it can be suppressed",
                    other.map(|s| s.start)
                );
                Opening::default()
            }
        }
    }
}

/// What the pre-scan says of one `<details>`.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Opening<'a> {
    pub closed: bool,
    pub label: Option<&'a str>,
}

/// Every `<details>` the document declares, in document order, each paired with the
/// `</details>` that closes it — or marked as never closed.
///
/// # Why the renderer cannot answer this itself
///
/// The renderer walks the event stream once, forwards. When it meets a `<details>`
/// it must decide *there and then* whether to collapse the body, and "is this block
/// ever closed?" is a fact about source it has not read yet. Guessing "yes" is what
/// it used to do, and the consequence is not a cosmetic one: a collapsed frame that
/// never pops suppresses every event to the end of the stream, so **an unclosed
/// `<details>` renders its summary line and deletes the entire rest of the
/// document**. MEASURED on `before` + `<details><summary>S</summary>` + a body +
/// `## After`: the buffer held `before` and the summary line, and nothing else. That
/// is rubric 2.26d's exact prohibition, and for an untrusted document (TDD 2.7) one
/// stray tag blanks the page.
///
/// Browsers close an unclosed `<details>` implicitly at the end of its parent, which
/// makes the remainder of the document its body — deliberately NOT copied here, for
/// the reason above: an authoring slip, or a half-typed tag in a live-preview
/// session, must not be able to hide a document.
///
/// # Why the pairing is by ORDINAL, not by offset
///
/// A block's key is the offset of the raw-HTML *block* it opens in, and consecutive
/// raw-HTML lines with no blank line between them are ONE block — so two `<details>`
/// can share an offset. Document order cannot collide, and both this scan and the
/// renderer walk the same events in the same order, so the Nth here is the Nth
/// there. The caller checks the offsets agree anyway and fails safe if they do not.
///
/// # Why the caller states how front matter is shown
///
/// The cursor above pairs by ORDINAL, so this scan and the walk that consumes it must
/// meet the same `<details>` in the same order. Front matter renders as one in the
/// preview and not at all in an export ([`super::frontmatter`]), so a scan that assumed
/// either would be off by one for every real disclosure in the other sink — and the
/// cross-check would report each of them as a disagreement and render it unfoldable.
/// The mode is the caller's to state for that reason: it is a property of the walk, not
/// of the document.
pub(crate) fn scan_document(md: &str, show: Show) -> Vec<DisclosureSpan> {
    use pulldown_cmark::{Event, Tag, TagEnd};

    // **One document, like every other parse site** (`super::normalize`), so this scan
    // and the renderer's walk agree about where blocks begin — which is what makes the
    // Nth span here the Nth `<details>` there.
    //
    // **No divergence is currently constructible, and that is stated rather than
    // implied.** The pre-pass changes block boundaries by making a tab-padded table
    // parse as a table instead of a paragraph, but `details` and `summary` are
    // CommonMark type-6 HTML blocks, which interrupt a paragraph — so the tags form
    // their own block either way. MEASURED over eight tab-padded shapes (a table above
    // the block, below it, a closer inside a cell, tabs in the tags and in the label,
    // a quoted table): identical spans every time. The call stays because the property
    // it buys is about the CALLER, not about tabs — a caller handing an unnormalised
    // document (the editor's raw source, say) would otherwise be parsing a different
    // document from the renderer, and the ordinal correspondence above is the thing
    // that breaks. The pre-pass preserves length and position, so every offset below
    // still indexes the caller's string.
    let normalized = NormalizedMd::new(md);
    let md = normalized.as_str();

    let mut spans: Vec<DisclosureSpan> = Vec::new();
    // Each span's own literal-text extent, parallel to `spans`. See the accumulation
    // at `DetailsTag::Text` below for why it is per span rather than per block.
    let mut literal: Vec<Option<std::ops::Range<usize>>> = Vec::new();
    // Indices into `spans` for the blocks still open, innermost last.
    let mut open_stack: Vec<usize> = Vec::new();
    // The block whose label may still come.
    let mut unlabelled: Option<usize> = None;
    // The raw-HTML block currently being accumulated: its source range, and the
    // text of its lines. Mirrors the renderer's own `html_acc`/`in_html_block`,
    // because a block's tags are only complete at its `End` event.
    let mut block: Option<(std::ops::Range<usize>, String)> = None;
    // Where each of those lines came from: inside a container the accumulated text has no
    // line markers in it, so an offset into it is not an offset from the block's start.
    let mut lines = LineSources::default();

    // `AsDisclosure`, matching the preview walk this scan indexes FOR: front matter
    // renders as a `<details>`, so it must be counted here or the ordinal cross-check
    // in `SpanCursor` would fail on every real disclosure below it.
    for (ev, src) in frontmatter::events(md, show) {
        // Markdown is content, and a label stands ahead of the content.
        if !matches!(
            ev,
            Event::Start(Tag::HtmlBlock) | Event::Html(_) | Event::End(TagEnd::HtmlBlock)
        ) {
            unlabelled = None;
        }
        match ev {
            Event::Start(Tag::HtmlBlock) => {
                block = Some((src, String::new()));
                lines.clear();
            }
            Event::Html(t) => {
                if let Some((_, acc)) = &mut block {
                    lines.push(acc.len(), src);
                    acc.push_str(&t);
                }
            }
            Event::End(TagEnd::HtmlBlock) => {
                let Some((range, html)) = block.take() else {
                    continue;
                };
                // Where each open disclosure's own literal text sits in the SOURCE.
                // An unspaced `<details>` opens and closes inside ONE block, so its
                // body is this text rather than a run of Markdown events between two
                // blocks — and a body recorded as the degenerate `start..start` is a
                // block the reader can collapse and never open again, because the
                // fold splice re-renders from exactly that range.
                //
                // **Per open FRAME, not per block** (F-AUD-201). One accumulator for
                // the whole block gave a second `<details>` in it a body range
                // beginning inside the FIRST one's body — measured as `31..36` and
                // `31..84` for two siblings — so expanding the second re-rendered the
                // first block's text as part of it. A run also belongs only to the
                // frames enclosing it, so text before the first `<details>` extends
                // nothing.
                for tag in scan_disclosure_tags(&html) {
                    htmlmark::work::charge(1);
                    match tag {
                        DetailsTag::Text { at, ref text } => {
                            // Words in the `<details>`'s own block may stand ahead of
                            // its label, those of a later block may not.
                            if unlabelled.is_some_and(|i| spans[i].start != range.start) {
                                unlabelled = None;
                            }
                            let run = lines.of(&(at..at + text.len()));
                            // Only the innermost: what it holds is handed to the frame
                            // around it when it closes, so that text in many open
                            // frames is not written to each. A frame opened in an
                            // EARLIER block takes the block-to-block range instead, so
                            // this text is not its body.
                            if let Some(&i) = open_stack.last() {
                                if spans[i].start == range.start {
                                    extend(&mut literal[i], &run);
                                }
                            }
                        }
                        DetailsTag::DetailsOpen { open, at } => {
                            open_stack.push(spans.len());
                            unlabelled = Some(spans.len());
                            literal.push(None);
                            spans.push(DisclosureSpan {
                                start: range.start,
                                at,
                                open,
                                label: None,
                                // Filled in by the `</details>` that closes it; a
                                // block never closed keeps `None`, which is the
                                // answer this whole scan exists to give.
                                body: None,
                            });
                        }
                        DetailsTag::DetailsClose => {
                            unlabelled = None;
                            // A stray `</details>` closes nothing rather than
                            // underflowing — malformed input is reported, not
                            // judged (rubric 2.26d).
                            if let Some(i) = open_stack.pop() {
                                let around = open_stack.last().copied();
                                if let (Some(outer), Some(run)) = (around, literal[i].clone()) {
                                    if spans[outer].start == range.start {
                                        extend(&mut literal[outer], &run);
                                    }
                                }
                                // Opened in THIS block: unspaced, so the body is the
                                // literal text the block itself carries.
                                spans[i].body = Some(if spans[i].start == range.start {
                                    literal[i].clone().unwrap_or(range.start..range.start)
                                } else {
                                    spans[i].start..range.start
                                });
                            }
                        }
                        DetailsTag::SummaryText(text) => {
                            if let Some(i) = unlabelled.take() {
                                spans[i].label = Some(text);
                            }
                        }
                        DetailsTag::SummaryClose => unlabelled = None,
                        DetailsTag::SummaryOpen => {}
                    }
                }
            }
            // ── everything else, each named rather than swallowed (lint check 15) ──

            // An inline raw-HTML run is not a block, so it opens no disclosure this
            // scan would honour: a `<details>` that is not at block level has no
            // block offset to be keyed on. **Both sinks decline it too**, which is
            // what keeps the walks agreed rather than merely hoping they are —
            // `renderer::start::feed_inline_html` and `export::walk::inline_html`
            // each take the image scanner alone, and each says so. This claim was
            // once made here while the renderer did the opposite, and a paragraph
            // that merely MENTIONED `<details>` then disabled the feature for the
            // rest of the document.
            Event::InlineHtml(_) => {}
            // Every other container. A disclosure tag can only arrive inside raw
            // HTML, so no other construct's boundaries can open or close one — but
            // a `Tag::HtmlBlock` nested in one of these still reaches the arms
            // above, which is what lets a disclosure live inside a blockquote or a
            // list item (rubric 2.26c).
            Event::Start(_) | Event::End(_) => {}
            // Content, not markup: these carry no tags for this scan to pair.
            Event::Text(_)
            | Event::Code(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::Rule
            | Event::TaskListMarker(_) => {}
            // Never emitted — `md_options` enables neither the math nor the footnote
            // extension (TDD 2.25). Named so that enabling one is a visible change
            // here rather than a silent omission from the pairing.
            Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {}
        }
    }
    spans
}

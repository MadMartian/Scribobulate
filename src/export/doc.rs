//! Display-free: Markdown source → [`ExportDoc`].
//!
//! Enters through **the conditions the preview enters through** — tab normalisation,
//! CriticMarkup extraction, [`md_options`](crate::renderer::md_options), the
//! pulldown-cmark offset iterator, plus `scan_script_spans` for the four constructs
//! pulldown never sees — so the export agrees with the preview by construction. Every
//! decision about *what a construct is* was already made upstream; nothing here
//! re-decides one.
//!
//! **No GTK, no display, no filesystem beyond reading an image the containment gate
//! already admitted.** That is what puts this file inside the coverage gate and lets
//! TDD 25.2 (a never-rendered tab exports identically) be a unit test rather than a
//! human opening a file.

use super::walk::{Builder, Destinations};
use super::{Block, ExportAnnotation, ExportDoc, Inline, RenderOptions};
use crate::renderer::frontmatter;

/// Build the export model for `source`, or `None` for a document nested deeper than
/// [`crate::limits::MAX_NEST_DEPTH`]: the model is written, walked and dropped by recursion,
/// and a stack overflow takes every open window with it.
///
/// `source` is the document's **buffer** text, never the bytes on disk: an export is
/// of what the reader is looking at, including unsaved edits and an untitled buffer
/// that has never been written (TDD 25.5).
pub(crate) fn build_bounded(source: &str, opts: &RenderOptions) -> Option<ExportDoc> {
    build_with(
        source,
        opts,
        Destinations::Resolved,
        crate::limits::MAX_NEST_DEPTH,
    )
}

/// [`build_bounded`] of a document a test knows to be within the limit.
#[cfg(test)]
pub(crate) fn build(source: &str, opts: &RenderOptions) -> ExportDoc {
    build_bounded(source, opts).expect("within the nesting limit")
}

/// Build the model of a copied selection, whose links and images keep the destination
/// the document wrote.
///
/// Nothing is looked up, so no image is read from disk: what is copied may be pasted
/// beside the file an image names, and the receiving application does its own finding.
///
/// `None` for a document [`build_bounded`] refuses, or one whose suggested deletions cost
/// more than [`crate::limits::MAX_COPIED_DELETION_READS`]: a copy happens on a keystroke.
pub(crate) fn build_for_clipboard(source: &str) -> Option<ExportDoc> {
    build_with(
        source,
        &RenderOptions::default(),
        Destinations::AsWritten,
        crate::limits::MAX_NEST_DEPTH,
    )
}

/// `None` when [`mark_deletions`] refuses, or when the document nests deeper than `depth`,
/// found as it is built so that a
/// disclosure, which the parser reports as a tag and not as a container, counts too.
fn build_with(
    source: &str,
    opts: &RenderOptions,
    destinations: Destinations,
    depth: usize,
) -> Option<ExportDoc> {
    // Normalise inline hard tabs exactly as the preview does, so a tab-separated
    // table row parses as a GFM table here too (ScrAP-75). Length- and
    // position-preserving, so every offset below indexes both texts identically.
    let normalised = crate::renderer::NormalizedMd::new(source);
    // Lift CriticMarkup out before pulldown sees it, and render the cleaned text —
    // the same pre-parse pass the preview runs, so the two cannot disagree about
    // what is document content and what is review apparatus.
    let extraction = crate::annotate::extract(normalised.as_str());
    let cleaned = extraction.cleaned.as_str();

    // One block-scope scan of the same cleaned text the walk below parses, so the
    // export segments every tight construct exactly as the preview does — and the
    // claim mapper below reads the same table, so a fence split across events places
    // a claim the way the walk rendered it.
    let scripts = crate::renderer::BlockScripts::scan(cleaned);
    let mut builder = Builder::new(
        opts,
        destinations,
        scripts.clone(),
        crate::renderer::disclosure::scan_document(cleaned, frontmatter::Show::Omitted),
        depth,
    );
    // Front matter omitted: it is the document's metadata, not its content, and an
    // exported page or PDF carries content (TDD 2.27).
    for (ev, src) in frontmatter::events(cleaned, frontmatter::Show::Omitted) {
        builder.event(ev, src);
        if builder.too_deep() {
            return None;
        }
    }
    let mut doc = builder.finish();
    // Taken once: the records exist to place claims and are of no interest to a sink.
    let content_evs = std::mem::take(&mut doc.content_evs);

    // Annotations: membership is `is_listed`'s — the same predicate the margin chips
    // and the annotations viewer use, so the export cannot hold a different opinion
    // about what an annotation is (TDD 20.2's shared-predicate rule).
    let listed: Vec<&crate::annotate::Annotation> = extraction
        .annotations
        .iter()
        .filter(|a| a.is_listed())
        .collect();
    if destinations == Destinations::AsWritten {
        mark_deletions(&mut doc.blocks, &listed, cleaned, &content_evs, &scripts)?;
        return Some(doc);
    }
    for (idx, ann) in listed.iter().enumerate() {
        let (hs, he) = (
            ann.cleaned_content.start.raw(),
            ann.cleaned_content.end.raw(),
        );
        if ann.kind == crate::annotate::AnnKind::Comment {
            // A point comment has no claim to highlight, so the mapper below has nothing
            // to map. It is placed where the preview puts its margin marker (the same
            // anchor), as an EMPTY claim: no highlight, but the comment's aside or margin
            // note and the anchor its back-link needs. It used to be dropped here, so it
            // reached neither body nor (usefully) the summary.
            let anchor = crate::annotate::chip_anchor(normalised.as_str(), ann);
            place_point_comment(&mut doc.blocks, idx, cleaned, anchor, &content_evs);
            doc.annotations.push(ExportAnnotation {
                comment: ann.comment.clone().unwrap_or_default(),
                claim: String::new(),
            });
            continue;
        }
        // The SAME mapper the preview places its claim highlight with, so the extent
        // obligation (Document Rendering CAM row 3) is satisfied by one implementation
        // rather than two that agree today.
        // Each run in its own style — a replacement's old side struck in the deletion
        // colours before its new side in the addition colours, as the page shows them
        // (TDD 17.71; CAM Document Rendering row 17).
        for (run, style) in ann.styled_runs() {
            for range in crate::annotate::map_cleaned_highlight_to_local(
                cleaned,
                run.start,
                run.end,
                &content_evs,
                &scripts,
            ) {
                mark_claim(&mut doc.blocks, idx, range, style);
            }
        }
        // The LAST fragment of this claim, in document order, is the one that carries
        // the comment. Only knowable after every range for `idx` has been marked, since
        // the mapper may return several and each may split further (F-AP-B-204).
        mark_tail(&mut doc.blocks, idx);
        doc.annotations.push(ExportAnnotation {
            comment: ann.comment.clone().unwrap_or_default(),
            // A suggested edit is quoted as its change, as the viewer's row quotes it.
            claim: match crate::annotate::Suggestion::of(normalised.as_str(), ann) {
                Some(s) => crate::sidebarfilter::suggestion_text(&s),
                None => claim_text(cleaned, hs, he),
            },
        });
    }
    Some(doc)
}

/// Mark the text that suggested edits would delete: the one thing about a review that a
/// copied selection shows. `None` where they cost too much to mark on a keystroke.
fn mark_deletions(
    blocks: &mut [Block],
    listed: &[&crate::annotate::Annotation],
    cleaned: &str,
    content_evs: &[(usize, usize, i32, i32)],
    scripts: &crate::renderer::BlockScripts,
) -> Option<()> {
    let style = crate::annotate::ClaimStyle::Deletion;
    let deletions: Vec<_> = listed
        .iter()
        .enumerate()
        .flat_map(|(idx, ann)| ann.styled_runs().into_iter().map(move |run| (idx, run)))
        .filter(|(_, (_, of))| *of == style)
        .collect();
    // Everything here is in document order, so each deletion looks only at its own events
    // and all of them are marked in one walk.
    let mut marks = Vec::with_capacity(deletions.len());
    let mut unread = crate::limits::MAX_COPIED_DELETION_READS;
    for (idx, (run, _)) in deletions {
        let from = content_evs.partition_point(|&(_, end, _, _)| end <= run.start);
        let to = content_evs.partition_point(|&(start, _, _, _)| start < run.end);
        let events = content_evs.get(from..to).unwrap_or_default();
        let reads = events.iter().map(|&(start, end, _, _)| end - start).sum();
        unread = unread.checked_sub(reads)?;
        let placed = crate::annotate::map_cleaned_highlight_to_local(
            cleaned, run.start, run.end, events, scripts,
        );
        marks.extend(placed.into_iter().map(|range| Mark { idx, range, style }));
    }
    for_each_line(blocks, &mut |line| mark_inlines(line, &marks));
    Some(())
}

/// Put an empty, tail [`Inline::Claim`] carrying annotation `idx` at the rendered
/// position the cleaned byte `anchor` falls at: inside the content event holding it, else
/// right after the nearest event before it, else before the first event after it.
/// Left out (the annotation is still listed) only where no inline text is nearby, such as
/// a comment inside a code block.
fn place_point_comment(
    blocks: &mut [Block],
    idx: usize,
    cleaned: &str,
    anchor: usize,
    evs: &[(usize, usize, i32, i32)],
) {
    let containing = evs.iter().find(|&&(s, e, _, _)| s <= anchor && anchor < e);
    let (pos, after) = if let Some(&(s, e, before, after)) = containing {
        let run = cleaned.get(s..e).unwrap_or("");
        let head = cleaned.get(s..anchor).unwrap_or("");
        // Char-precise only where the run rendered 1:1; otherwise the run's start.
        let exact = run.chars().count() as i32 == after - before;
        (
            if exact {
                before + head.chars().count() as i32
            } else {
                before
            },
            false,
        )
    } else if let Some(&(_, _, _, after)) = evs.iter().rev().find(|&&(_, e, _, _)| e <= anchor) {
        (after, true)
    } else if let Some(&(_, _, before, _)) = evs.first() {
        (before, false)
    } else {
        return;
    };
    for block in blocks.iter_mut() {
        if insert_point(block, idx, pos, after) {
            return;
        }
    }
}

fn insert_point(block: &mut Block, idx: usize, pos: i32, after: bool) -> bool {
    match block {
        Block::Heading { inlines, .. } | Block::Paragraph(inlines) => {
            insert_point_inlines(inlines, idx, pos, after)
        }
        Block::BlockQuote(inner) => inner.iter_mut().any(|b| insert_point(b, idx, pos, after)),
        Block::Disclosure { body, .. } => body.iter_mut().any(|b| insert_point(b, idx, pos, after)),
        Block::List { items, .. } => items.iter_mut().any(|i| {
            i.blocks
                .iter_mut()
                .any(|b| insert_point(b, idx, pos, after))
        }),
        Block::Table { head, rows, .. } => {
            head.iter_mut()
                .any(|c| insert_point_inlines(c, idx, pos, after))
                || rows.iter_mut().any(|r| {
                    r.iter_mut()
                        .any(|c| insert_point_inlines(c, idx, pos, after))
                })
        }
        Block::CodeBlock { .. } | Block::Rule => false,
    }
}

fn point_marker(idx: usize) -> Inline {
    Inline::Claim {
        idx,
        // A point comment marks no text, so its style draws nothing.
        style: crate::annotate::ClaimStyle::Highlight,
        tail: true,
        inner: Vec::new(),
    }
}

/// Insert the marker at rendered position `pos` among a run of inlines (descending into
/// nesting), splitting a text run when `pos` is inside it. At a boundary between two
/// leaves `after` picks the earlier one's end, else the later one's start.
fn insert_point_inlines(inlines: &mut Vec<Inline>, idx: usize, pos: i32, after: bool) -> bool {
    let mut i = 0;
    while i < inlines.len() {
        let (ts, te) = match &inlines[i] {
            Inline::Text { span, .. } | Inline::Code { span, .. } => *span,
            _ => {
                if let Some(nested) = inlines[i].nested_mut() {
                    if insert_point_inlines(nested, idx, pos, after) {
                        return true;
                    }
                }
                i += 1;
                continue;
            }
        };
        if after && te == pos {
            inlines.insert(i + 1, point_marker(idx));
            return true;
        }
        if !after && ts == pos {
            inlines.insert(i, point_marker(idx));
            return true;
        }
        if ts < pos && pos < te {
            if let Inline::Text { text, .. } = &inlines[i] {
                let chars: Vec<char> = text.chars().collect();
                let k = (pos - ts) as usize;
                let (a, b): (String, String) =
                    (chars[..k].iter().collect(), chars[k..].iter().collect());
                inlines[i] = Inline::Text {
                    text: a,
                    span: (ts, pos),
                };
                inlines.insert(i + 1, point_marker(idx));
                inlines.insert(
                    i + 2,
                    Inline::Text {
                        text: b,
                        span: (pos, te),
                    },
                );
                return true;
            }
        }
        i += 1;
    }
    false
}

/// The claim's own text as the page shows it ([`crate::annotate::plain_claim`], the
/// reduction the chips and the viewer quote with), for a sink that shows a comment away
/// from the run it refers to.
fn claim_text(cleaned: &str, hs: usize, he: usize) -> String {
    match cleaned.get(hs..he) {
        Some(run) if hs < he => crate::annotate::plain_claim(run),
        _ => String::new(),
    }
}

/// Split every [`Inline::Text`] overlapping `range` and wrap the overlap in a
/// [`Inline::Claim`]. Recursive, because a claim can land inside emphasis, a link, a
/// list item or a table cell — every context Document Rendering CAM row 2 names.
fn mark_claim(
    blocks: &mut [Block],
    idx: usize,
    range: (i32, i32),
    style: crate::annotate::ClaimStyle,
) {
    for_each_line(blocks, &mut |line| {
        mark_inlines(line, &[Mark { idx, range, style }])
    });
}

/// Visit every run of inline content an annotation can land in, in document order.
fn for_each_line(blocks: &mut [Block], f: &mut impl FnMut(&mut Vec<Inline>)) {
    for block in blocks {
        match block {
            Block::Heading { inlines, .. } | Block::Paragraph(inlines) => f(inlines),
            Block::BlockQuote(inner) => for_each_line(inner, f),
            // The BODY takes claims like any other content — it is ordinary document
            // text that the preview happened not to draw. The summary does not: it
            // lives inside raw HTML, which carries no annotations.
            Block::Disclosure { body, .. } => for_each_line(body, f),
            Block::List { items, .. } => {
                for item in items {
                    for_each_line(&mut item.blocks, f);
                }
            }
            Block::Table { head, rows, .. } => {
                head.iter_mut().for_each(&mut *f);
                rows.iter_mut().flatten().for_each(&mut *f);
            }
            Block::CodeBlock { .. } | Block::Rule => {}
        }
    }
}

/// Set `tail` on the LAST [`Inline::Claim`] fragment carrying `idx`, in document order.
///
/// **A separate pass, because "last" is not decidable while marking.** The mapper can
/// return several ranges for one claim and each can split further inside emphasis, a
/// link, a list item or a table cell — so the fragment that turns out to be last is only
/// known once the whole tree has been walked. Two cheap walks say that plainly; threading
/// a "furthest so far" through the recursive marker would put the same decision in six
/// places, which is the shape F-AP-B-204 came out of.
fn mark_tail(blocks: &mut [Block], idx: usize) {
    let total = count_claim_fragments(blocks, idx);
    let mut seen = 0usize;
    set_claim_tail(blocks, idx, total, &mut seen);
}

/// How many [`Inline::Claim`] fragments carry `idx`.
fn count_claim_fragments(blocks: &[Block], idx: usize) -> usize {
    let mut n = 0usize;
    for_each_claim(blocks, idx, &mut |_| n += 1);
    n
}

/// Mark the `total`-th fragment as the tail and every other as not.
fn set_claim_tail(blocks: &mut [Block], idx: usize, total: usize, seen: &mut usize) {
    for_each_claim_mut(blocks, idx, &mut |tail| {
        *seen += 1;
        *tail = *seen == total;
    });
}

/// Visit every claim fragment carrying `idx`, in document order.
///
/// The shared walk, so the counting pass and the marking pass cannot disagree about
/// which fragments exist or in what order — the two-walk shape is only safe because
/// they are the same walk.
fn for_each_claim(blocks: &[Block], idx: usize, f: &mut impl FnMut(&Vec<Inline>)) {
    fn inlines(v: &[Inline], idx: usize, f: &mut impl FnMut(&Vec<Inline>)) {
        for inline in v {
            match inline {
                Inline::Claim { idx: i, inner, .. } => {
                    if *i == idx {
                        f(inner);
                    }
                    inlines(inner, idx, f);
                }
                Inline::Emphasis(v)
                | Inline::Strong(v)
                | Inline::Strikethrough(v)
                | Inline::Superscript(v)
                | Inline::Subscript(v)
                | Inline::Highlight(v)
                | Inline::Link { inner: v, .. } => inlines(v, idx, f),
                _ => {}
            }
        }
    }
    for block in blocks {
        match block {
            Block::Heading { inlines: v, .. } | Block::Paragraph(v) => inlines(v, idx, f),
            Block::BlockQuote(inner) => for_each_claim(inner, idx, f),
            Block::Disclosure { body, .. } => for_each_claim(body, idx, f),
            Block::List { items, .. } => {
                for item in items {
                    for_each_claim(&item.blocks, idx, f);
                }
            }
            Block::Table { head, rows, .. } => {
                for cell in head {
                    inlines(cell, idx, f);
                }
                for row in rows {
                    for cell in row {
                        inlines(cell, idx, f);
                    }
                }
            }
            Block::CodeBlock { .. } | Block::Rule => {}
        }
    }
}

/// [`for_each_claim`] with the fragment's `tail` flag handed out for writing.
fn for_each_claim_mut(blocks: &mut [Block], idx: usize, f: &mut impl FnMut(&mut bool)) {
    fn inlines(v: &mut [Inline], idx: usize, f: &mut impl FnMut(&mut bool)) {
        for inline in v.iter_mut() {
            match inline {
                Inline::Claim {
                    idx: i,
                    inner,
                    tail,
                    ..
                } => {
                    if *i == idx {
                        f(tail);
                    }
                    inlines(inner, idx, f);
                }
                Inline::Emphasis(v)
                | Inline::Strong(v)
                | Inline::Strikethrough(v)
                | Inline::Superscript(v)
                | Inline::Subscript(v)
                | Inline::Highlight(v)
                | Inline::Link { inner: v, .. } => inlines(v, idx, f),
                _ => {}
            }
        }
    }
    for block in blocks.iter_mut() {
        match block {
            Block::Heading { inlines: v, .. } | Block::Paragraph(v) => inlines(v, idx, f),
            Block::BlockQuote(inner) => for_each_claim_mut(inner, idx, f),
            Block::Disclosure { body, .. } => for_each_claim_mut(body, idx, f),
            Block::List { items, .. } => {
                for item in items {
                    for_each_claim_mut(&mut item.blocks, idx, f);
                }
            }
            Block::Table { head, rows, .. } => {
                for cell in head {
                    inlines(cell, idx, f);
                }
                for row in rows {
                    for cell in row {
                        inlines(cell, idx, f);
                    }
                }
            }
            Block::CodeBlock { .. } | Block::Rule => {}
        }
    }
}

/// A rendered range to mark for annotation `idx`.
struct Mark {
    idx: usize,
    range: (i32, i32),
    style: crate::annotate::ClaimStyle,
}

/// Mark each of `marks`, which are in document order, where it covers `inlines`.
fn mark_inlines(inlines: &mut Vec<Inline>, marks: &[Mark]) {
    let mut out: Vec<Inline> = Vec::with_capacity(inlines.len());
    for inline in std::mem::take(inlines) {
        match inline {
            Inline::Text { text, span } => {
                let leaf = |text, span| Inline::Text { text, span };
                mark_leaf(text, span, leaf, marks, &mut out);
            }
            // A code span is a leaf with a rendered extent, like a text run, and the
            // claim covers it the same way: it was left out of this pass, so
            // `{==see `code` here==}` highlighted `see` and `here` and not `code`, and the
            // tail fragment (which carries the comment) fell before it.
            Inline::Code { text, span } => {
                let leaf = |text, span| Inline::Code { text, span };
                mark_leaf(text, span, leaf, marks, &mut out);
            }
            // Every nesting variant, from the one place that knows which they are.
            // This arm used to be six hand-written cases followed by a catch-all, so a
            // new nesting variant would have fallen through as a leaf and its children
            // never marked — losing the claim highlight inside it, silently.
            mut other => {
                if let Some(nested) = other.nested_mut() {
                    mark_inlines(nested, marks);
                }
                out.push(other);
            }
        }
    }
    *inlines = out;
}

/// Add the leaf `text`, rendered at `span`, to `out`, cut where `marks` begin and end and
/// each marked piece wrapped in its claim.
fn mark_leaf(
    text: String,
    span: (i32, i32),
    leaf: impl Fn(String, (i32, i32)) -> Inline,
    marks: &[Mark],
    out: &mut Vec<Inline>,
) {
    let (start, end) = span;
    let from = marks.partition_point(|mark| mark.range.1 <= start);
    let mut covering = marks[from..]
        .iter()
        .take_while(|mark| mark.range.0 < end)
        .peekable();
    if covering.peek().is_none() {
        out.push(leaf(text, span));
        return;
    }
    // Split on CHAR boundaries: `span` counts rendered chars, which is what the mapper
    // answers in, so a byte index would tear multi-byte text apart at the first accented
    // character.
    let mut chars = text.chars();
    let mut at = start;
    let mut cut = |to: i32| -> Option<Inline> {
        let from = std::mem::replace(&mut at, to);
        let piece: String = chars.by_ref().take((to - from).max(0) as usize).collect();
        (!piece.is_empty()).then(|| leaf(piece, (from, to)))
    };
    let mut done = start;
    for mark in covering {
        let (from, to) = (mark.range.0.max(done), mark.range.1.min(end));
        if from >= to {
            continue;
        }
        out.extend(cut(from));
        out.extend(cut(to).map(|piece| Inline::Claim {
            idx: mark.idx,
            style: mark.style,
            // Set by `mark_tail` once the whole tree is marked — only then is it known
            // which fragment is last.
            tail: false,
            inner: vec![piece],
        }));
        done = to;
    }
    out.extend(cut(end));
}

/// Read an image the containment gate already admitted, and infer its type from its
/// **magic number** rather than its filename — an untrusted document chooses the
/// extension, so trusting it would let the document mislabel what a reader's browser
/// is told to decode.
///
/// Goes through [`crate::imagedecode::read_local`] — the SAME admission every other
/// image read in this application uses, and for the same reasons: a regular file, within
/// the configured IMAGE byte cap, with the read itself bounded.
///
/// **It used to stat-then-`std::fs::read`, which is not the same thing** (QA round 2,
/// F-DEC2-7/F-SEC2-3). The type-and-size check was there and was correct, but it ran
/// against `stat`-time metadata and the read that followed was unbounded: a file that
/// grew after the check was read whole, so the cap bounded the *decision* and not the
/// *read*. `read_local` closes that with `Read::take(cap + 1)`. It also applies the
/// image cap rather than the document cap this path was borrowing, and it makes
/// `imagedecode`'s module-doc claim — that every local image is admitted through
/// `read_local` — true of the export route as well, which it was not.
pub(super) fn read_image(path: &std::path::Path) -> Option<(Vec<u8>, &'static str)> {
    let bytes = match crate::imagedecode::read_local(path) {
        Ok(bytes) => bytes,
        Err(refusal) => {
            log::warn!(
                "image not embedded in export: {} ({refusal})",
                path.display()
            );
            return None;
        }
    };
    let mime = sniff_image_mime(&bytes)?;
    Some((bytes.to_vec(), mime))
}

/// The image type a byte string actually is. `None` for anything unrecognised, which
/// becomes a placeholder rather than an embed — an export never asserts a type it did
/// not verify.
fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    // Content-sniffed through `richimg::sniff` rather
    // than a hand-rolled RIFF/WEBP magic check, so this project has exactly one
    // definition of "these bytes are a WebP" rather than two that could drift.
    if richimg::sniff(bytes) == Some(richimg::Format::WebP) {
        return Some("image/webp");
    }
    if bytes.starts_with(b"BM") {
        return Some("image/bmp");
    }
    // SVG is text, so it is accepted only on an XML or `<svg` lead-in — after a BOM
    // and leading whitespace — rather than by extension, so an arbitrary text file is
    // never embedded as an image.
    let head = bytes.get(..512).unwrap_or(bytes);
    let head = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    let text = String::from_utf8_lossy(head);
    let trimmed = text.trim_start();
    if trimmed.starts_with("<?xml") || trimmed.starts_with("<svg") {
        return Some("image/svg+xml");
    }
    None
}

#[cfg(test)]
mod export_doc_tests {
    use super::*;
    use crate::export::{Align, ImageSource, RenderOptions};

    fn doc_of(md: &str) -> ExportDoc {
        build(md, &RenderOptions::default())
    }

    /// The plain text of a whole document, for assertions about content rather than
    /// shape.
    fn text_of(doc: &ExportDoc) -> String {
        fn blocks(bs: &[Block], out: &mut String) {
            for b in bs {
                match b {
                    Block::Heading { inlines, .. } | Block::Paragraph(inlines) => {
                        out.push_str(&crate::export::plain_text(inlines));
                        out.push('\n');
                    }
                    Block::CodeBlock { text, .. } => out.push_str(text),
                    Block::BlockQuote(inner) => blocks(inner, out),
                    Block::Disclosure { summary, body, .. } => {
                        out.push_str(&crate::export::plain_text(summary));
                        out.push('\n');
                        blocks(body, out);
                    }
                    Block::List { items, .. } => {
                        for i in items {
                            blocks(&i.blocks, out);
                        }
                    }
                    Block::Table { head, rows, .. } => {
                        for c in head {
                            out.push_str(&crate::export::plain_text(c));
                            out.push('\n');
                        }
                        for r in rows {
                            for c in r {
                                out.push_str(&crate::export::plain_text(c));
                                out.push('\n');
                            }
                        }
                    }
                    Block::Rule => out.push_str("---\n"),
                }
            }
        }
        let mut out = String::new();
        blocks(&doc.blocks, &mut out);
        out
    }

    #[test]
    fn headings_carry_their_level_and_a_unique_anchor_slug() {
        let doc = doc_of("# Title\n\n## Notes\n\n## Notes\n");
        let ids: Vec<(u8, String)> = doc
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Heading { level, id, .. } => Some((*level, id.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            ids,
            vec![
                (1, "title".to_string()),
                (2, "notes".to_string()),
                (2, "notes-1".to_string())
            ]
        );
        assert_eq!(doc.title.as_deref(), Some("Title"));
    }

    #[test]
    fn h6_keeps_its_own_level_rather_than_folding_into_h5() {
        // The preview folds h6 onto the h5 TAG because it has five heading tags. An
        // export has no such constraint, so the level the document stated survives.
        let doc = doc_of("###### Deep\n");
        assert!(matches!(
            doc.blocks.as_slice(),
            [Block::Heading { level: 6, .. }]
        ));
    }

    /// Document Rendering CAM row 17 — exports as it renders.
    ///
    /// A `~~ … ~~` fence wrapping other inline markup is split across events by
    /// pulldown; the export walks the same block-scope table the preview does, so
    /// the artefact must carry the strike rather than two literal `~~`.
    #[test]
    fn a_fence_wrapping_inline_markup_exports_struck() {
        let doc = doc_of("~~a **bold** b~~\n");
        let Some(Block::Paragraph(inlines)) = doc.blocks.first() else {
            panic!("expected a paragraph, got {:?}", doc.blocks);
        };
        // Every rendered run is struck, and no `~~` reaches the artefact.
        assert!(
            inlines
                .iter()
                .all(|i| matches!(i, Inline::Strikethrough(_) | Inline::Strong(_))),
            "unstruck run in {inlines:?}"
        );
        assert!(
            !crate::export::plain_text(inlines).contains('~'),
            "a delimiter reached the export: {inlines:?}"
        );
        assert_eq!(crate::export::plain_text(inlines), "a bold b");
    }

    #[test]
    fn the_four_tight_constructs_pulldown_never_sees_become_their_own_inlines() {
        // Each arrives from pulldown as plain `Text`; only `scan_scripts` knows what
        // it is (`renderer::segments`, ScrAP-66/ScrAP-195). A second parse would emit
        // all four literally.
        let doc = doc_of("H~2~O and E=mc^2^ and ~~gone~~ and ==marked==\n");
        let Some(Block::Paragraph(inlines)) = doc.blocks.first() else {
            panic!("expected a paragraph, got {:?}", doc.blocks);
        };
        let kinds: Vec<&str> = inlines
            .iter()
            .map(|i| match i {
                Inline::Subscript(_) => "sub",
                Inline::Superscript(_) => "sup",
                Inline::Strikethrough(_) => "strike",
                Inline::Highlight(_) => "mark",
                Inline::Text { .. } => "text",
                _ => "other",
            })
            .collect();
        assert!(kinds.contains(&"sub"), "no subscript in {kinds:?}");
        assert!(kinds.contains(&"sup"), "no superscript in {kinds:?}");
        assert!(kinds.contains(&"strike"), "no strikethrough in {kinds:?}");
        assert!(kinds.contains(&"mark"), "no highlight in {kinds:?}");
        // …and the delimiters never reach the text.
        let text = text_of(&doc);
        for delim in ["~~", "==", "^"] {
            assert!(!text.contains(delim), "{delim} survived into {text:?}");
        }
    }

    #[test]
    fn raw_html_is_dropped_not_escaped_and_not_passed_through() {
        // TDD 25.4: the export reproduces the preview's omission. Escaping would put
        // text on the page the preview never showed; passing through would put
        // executable markup from an untrusted document into a file about to be sent.
        let doc = doc_of(
            "before\n\n<script>alert(1)</script>\n\n<div class=\"x\">hi</div>\n\n\
             <iframe src=\"http://e.example\"></iframe>\n\nafter\n",
        );
        let text = text_of(&doc);
        assert!(text.contains("before") && text.contains("after"));
        for dropped in ["script", "alert", "iframe", "div", "<", ">"] {
            assert!(
                !text.contains(dropped),
                "{dropped:?} survived the drop: {text:?}"
            );
        }
    }

    /// **F-AP-B-201.** The same fixtures as above with one thing changed: a line
    /// break. pulldown-cmark emits a raw-HTML block's content as one `Event::Html`
    /// PER SOURCE LINE, and this sink used to scan each line on its own — resetting
    /// the suppressor stack at every newline, so an element whose open and close tags
    /// sat on different lines lost its suppression HERE while the preview, which
    /// accumulates the block, kept it. Multi-line raw HTML is how everyone writes it.
    ///
    /// The mutation guard is the fixture itself: revert the accumulator and the
    /// single-line test above still passes while this one goes red.
    #[test]
    fn multi_line_raw_html_is_dropped_too() {
        let doc = doc_of("before\n\n<script>\nalert(1)\n</script>\n\nafter\n");
        let text = text_of(&doc);
        assert!(text.contains("before") && text.contains("after"));
        assert!(!text.contains("alert"), "{text:?}");

        // The same shape inside a disclosure, where the body IS shown as literal text
        // — so the `<div>`'s suppression is the only thing keeping its content off
        // the page.
        let doc =
            doc_of("<details>\n<summary>S</summary>\n<div>\nhidden text\n</div>\n</details>\n");
        let text = text_of(&doc);
        assert!(text.contains('S'), "the summary label survives: {text:?}");
        assert!(!text.contains("hidden"), "{text:?}");
    }

    /// **Regression.** A **tight** list item's content arrives from pulldown-cmark as
    /// bare inline events with **no `Tag::Paragraph` around them** — unlike a loose
    /// item, which is wrapped. An item's inlines must still land in ONE paragraph.
    ///
    /// The defect this pins shipped: every inline event in a tight item became its own
    /// block, so an item containing inline code, a link or a soft break was exploded
    /// into one paragraph per token — visible in both sinks as a line break after
    /// almost every word.
    ///
    /// **Why the original tests missed it**, which is the part worth keeping: they all
    /// used single-word items (`- one`), and for an item whose content is a *single*
    /// inline event the broken path produces exactly one paragraph — indistinguishable
    /// from correct. The bug needs **two or more** inline events in one item to appear
    /// at all, so the fixture must have them.
    #[test]
    fn a_tight_list_item_with_several_inlines_is_one_paragraph_not_one_per_token() {
        let doc = doc_of("1. **Bold lead.** See `POLICY.md`\n   and then some more prose.\n");
        let Some(Block::List { items, .. }) = doc.blocks.first() else {
            panic!("expected a list, got {:?}", doc.blocks);
        };
        assert_eq!(items.len(), 1, "one item");
        assert_eq!(
            items[0].blocks.len(),
            1,
            "a tight item's content is ONE paragraph, got {} blocks: {:?}",
            items[0].blocks.len(),
            items[0].blocks
        );
        let Some(Block::Paragraph(inlines)) = items[0].blocks.first() else {
            panic!("expected a paragraph, got {:?}", items[0].blocks);
        };
        // …and it holds every one of its inlines, in order.
        assert!(
            inlines.len() >= 4,
            "the paragraph should hold the strong run, the code span and the prose \
             around them, got {inlines:?}"
        );
        let text = crate::export::plain_text(inlines);
        assert!(text.contains("Bold lead."), "{text:?}");
        assert!(text.contains("POLICY.md"), "{text:?}");
        assert!(text.contains("and then some more prose."), "{text:?}");
    }

    /// The same defect through its other trigger: a **link** inside a tight item, which
    /// is the shape the real document that surfaced this used.
    #[test]
    fn a_tight_item_containing_a_link_stays_one_paragraph() {
        let doc = doc_of("1. Parity is a tax. [`POLICY.md`](POLICY.md) requires one key.\n");
        let Some(Block::List { items, .. }) = doc.blocks.first() else {
            panic!("expected a list");
        };
        assert_eq!(items[0].blocks.len(), 1, "got {:?}", items[0].blocks);
    }

    /// A **loose** item — one pulldown *does* wrap in `Tag::Paragraph` — must be
    /// unaffected, and a multi-paragraph item must keep both paragraphs.
    #[test]
    fn a_loose_item_keeps_each_of_its_paragraphs() {
        let doc = doc_of("1. First para.\n\n   Second para.\n\n2. Another item.\n");
        let Some(Block::List { items, .. }) = doc.blocks.first() else {
            panic!("expected a list, got {:?}", doc.blocks);
        };
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0].blocks.len(),
            2,
            "a loose item with two paragraphs keeps both, got {:?}",
            items[0].blocks
        );
    }

    /// A nested list inside a tight item: the item's own text must be flushed into its
    /// paragraph *before* the sublist, not merged into it or dropped.
    #[test]
    fn a_tight_item_with_a_sublist_flushes_its_own_text_first() {
        let doc = doc_of("- outer text with `code`\n  - inner\n");
        let Some(Block::List { items, .. }) = doc.blocks.first() else {
            panic!("expected a list");
        };
        let blocks = &items[0].blocks;
        assert_eq!(blocks.len(), 2, "a paragraph then a list, got {blocks:?}");
        assert!(matches!(blocks[0], Block::Paragraph(_)), "{blocks:?}");
        assert!(matches!(blocks[1], Block::List { .. }), "{blocks:?}");
        let Block::Paragraph(inlines) = &blocks[0] else {
            unreachable!()
        };
        assert!(crate::export::plain_text(inlines).contains("outer text with code"));
    }

    #[test]
    fn a_task_list_item_carries_its_checkbox_state() {
        let doc = doc_of("- [x] done\n- [ ] todo\n");
        let Some(Block::List { items, .. }) = doc.blocks.first() else {
            panic!("expected a list, got {:?}", doc.blocks);
        };
        assert_eq!(
            items.iter().map(|i| i.task).collect::<Vec<_>>(),
            vec![Some(true), Some(false)]
        );
    }

    #[test]
    fn a_table_keeps_its_head_rows_and_alignments() {
        let doc = doc_of("| a | b |\n|:--|--:|\n| 1 | 2 |\n| 3 | 4 |\n");
        let Some(Block::Table { aligns, head, rows }) = doc.blocks.first() else {
            panic!("expected a table, got {:?}", doc.blocks);
        };
        assert_eq!(aligns, &vec![Align::Left, Align::Right]);
        assert_eq!(head.len(), 2);
        assert_eq!(rows.len(), 2, "two body rows");
        assert_eq!(rows[0].len(), 2);
    }

    #[test]
    fn nesting_survives_a_list_inside_a_quote_inside_a_list() {
        // Document Rendering CAM row 2: every container context, including the
        // combinations. The stacks make this fall out rather than need a case.
        let doc = doc_of("- outer\n  > quoted\n  >\n  > - inner\n");
        let Some(Block::List { items, .. }) = doc.blocks.first() else {
            panic!("expected a list, got {:?}", doc.blocks);
        };
        let quoted = items[0]
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::BlockQuote(inner) => Some(inner),
                _ => None,
            })
            .expect("a block quote inside the item");
        assert!(
            quoted.iter().any(|b| matches!(b, Block::List { .. })),
            "a list inside the quote inside the item: {quoted:?}"
        );
    }

    #[test]
    fn a_code_fence_keeps_its_language_and_its_text_verbatim() {
        // `~~` and `==` inside a fence are code, not constructs.
        let doc = doc_of("```rust\nlet x = a ~~ b == c;\n```\n");
        let Some(Block::CodeBlock { lang, text }) = doc.blocks.first() else {
            panic!("expected a code block, got {:?}", doc.blocks);
        };
        assert_eq!(lang.as_deref(), Some("rust"));
        assert_eq!(text, "let x = a ~~ b == c;\n");
    }

    /// Parameterised over scheme × fragment-presence, because the version that was
    /// not could not see the defect it was written to guard. It used
    /// `javascript:alert(1)` — no fragment — so the refused-scheme limb decided it
    /// alone and the test stayed green while `javascript:alert(1)//#x` was emitted
    /// with its destination intact: the fragment limb answered first, and the `#x`
    /// it matched was commented out by the payload's own `//`. Any new gate here
    /// must keep every `false` row below refused.
    #[test]
    fn a_links_destination_survives_export_only_when_its_scheme_is_allowed() {
        // (href, is the destination expected to survive)
        let cases: &[(&str, bool)] = &[
            ("https://example.com", true),
            ("https://example.com/page#frag", true),
            ("mailto:user@example.com", true),
            ("TECH.md#module-map", true), // relative, fragment — resolvable in the artefact
            ("#section", true),           // same-document anchor
            ("javascript:alert(1)", false),
            ("javascript:alert(1)//#x", false), // the defect: fragment present, scheme hostile
            ("javascript:alert(1)#x", false),
            ("JaVaScRiPt:alert(1)#x", false), // scheme grammar is case-insensitive
            ("data:text/html,<script>alert(1)</script>#x", false),
            ("vbscript:msgbox(1)#x", false),
            ("file:///etc/passwd#x", false),
            ("TECH.md", false), // relative, no fragment — refused before and still is
        ];
        for (href, survives) in cases {
            let doc = doc_of(&format!("[click]({href})\n"));
            let Some(Block::Paragraph(inlines)) = doc.blocks.first() else {
                panic!("expected a paragraph for {href:?}");
            };
            let hrefs: Vec<String> = inlines
                .iter()
                .filter_map(|i| match i {
                    Inline::Link { href, .. } => Some(href.clone()),
                    _ => None,
                })
                .collect();
            let expected: Vec<String> = if *survives {
                vec![(*href).to_string()]
            } else {
                vec![]
            };
            assert_eq!(hrefs, expected, "href {href:?}");
            // Whatever the verdict, the reader still sees the link's text.
            assert!(text_of(&doc).contains("click"), "text survives {href:?}");
        }
    }

    #[test]
    fn a_claim_crossing_bold_lists_without_its_markers() {
        let doc = doc_of("The {==a **bold** word==}{>>c<<} end.\n");
        assert_eq!(doc.annotations[0].claim, "a bold word");
    }

    #[test]
    fn a_task_item_with_a_nested_list_keeps_its_checkbox() {
        let doc = doc_of("- [x] outer\n  - inner\n  - [ ] inner task\n- [ ] next\n");
        let Some(Block::List { items, .. }) = doc.blocks.first() else {
            panic!("expected a list, got {:?}", doc.blocks);
        };
        assert_eq!(items[0].task, Some(true));
        assert_eq!(items[1].task, Some(false));
        let Some(Block::List { items: inner, .. }) = items[0]
            .blocks
            .iter()
            .find(|b| matches!(b, Block::List { .. }))
        else {
            panic!("no nested list");
        };
        assert_eq!(
            inner.iter().map(|i| i.task).collect::<Vec<_>>(),
            vec![None, Some(false)]
        );
    }

    #[test]
    fn an_annotated_claim_is_marked_over_exactly_its_own_characters() {
        // TDD 25.13's extent clause, through the SAME mapper the preview uses.
        let doc = doc_of("The {==sky is green==}{>>No, it is blue.<<} today.\n");
        assert_eq!(doc.annotations.len(), 1);
        assert_eq!(doc.annotations[0].comment, "No, it is blue.");
        assert_eq!(doc.annotations[0].claim, "sky is green");
        let Some(Block::Paragraph(inlines)) = doc.blocks.first() else {
            panic!("expected a paragraph, got {:?}", doc.blocks);
        };
        let claimed: Vec<String> = inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Claim { inner: v, .. } => Some(crate::export::plain_text(v)),
                _ => None,
            })
            .collect();
        assert_eq!(claimed, vec!["sky is green".to_string()]);
        // The CriticMarkup delimiters never reach the document text.
        let text = text_of(&doc);
        assert!(!text.contains("{==") && !text.contains("<<"), "{text:?}");
        assert!(text.contains("The sky is green today."), "{text:?}");
    }

    /// MANUAL-TEST 10.10b: a claim over a `~~` fence that WRAPS other inline markup.
    /// pulldown splits the fence across three `Text` events (`"…~~a "`, `"bold"`,
    /// `" b~~ …"`), so neither half sees its partner when scanned alone; the claim
    /// must still cover exactly the rendered `a bold b`, never the prose either side.
    #[test]
    fn a_claim_on_a_fence_wrapping_markup_is_marked_over_its_content_only() {
        let doc = doc_of(
            "Fence wrapping markup: {==~~a **bold** b~~==}{>>xnote<<} must strike ALL of \"a bold b\".\n",
        );
        assert_eq!(doc.annotations.len(), 1);
        let mut claimed = String::new();
        for_each_claim(&doc.blocks, 0, &mut |inner| {
            claimed.push_str(&crate::export::plain_text(inner))
        });
        assert_eq!(claimed, "a bold b");
        // The comment rides the tail fragment, which must be the claim's own last
        // fragment — the HTML's aside and the PDF's `[note]` sit right after `b`.
        let theme = crate::theme::active();
        let ink = gtk::gdk::RGBA::BLACK;
        let palette = crate::palette::Palette::from_base(
            gtk::gdk::RGBA::WHITE,
            ink,
            ink,
            gtk::gdk::RGBA::new(0.2, 0.5, 0.9, 1.0),
            &theme,
        );
        let html = crate::export::html::render(&doc, &palette, &theme);
        let tail = html.find("id=\"claim-1\"").expect("tail fragment");
        let after_tail = &html[tail..];
        let aside = after_tail.find("<aside").expect("aside");
        assert!(
            !after_tail[..aside].contains("must"),
            "the comment must follow `b`, not the prose after the fence: {after_tail:?}"
        );
    }

    #[test]
    fn a_bare_highlight_is_an_annotation_with_no_comment() {
        // `is_listed`'s predicate — the same one the chips and the viewer use (TDD 17.67).
        let doc = doc_of("A {==claim==} with no comment.\n");
        assert_eq!(doc.annotations.len(), 1, "{:?}", doc.annotations);
        assert_eq!(doc.annotations[0].comment, "");
        assert_eq!(doc.annotations[0].claim, "claim");
    }

    #[test]
    fn a_claim_covers_inline_code_it_contains() {
        let doc = doc_of("{==see `code` here==}{>>c<<}\n");
        let Some(Block::Paragraph(v)) = doc.blocks.first() else {
            panic!("{:?}", doc.blocks);
        };
        let claimed: String = v
            .iter()
            .filter_map(|i| match i {
                Inline::Claim { inner, .. } => Some(crate::export::plain_text(inner)),
                _ => None,
            })
            .collect();
        assert_eq!(claimed, "see code here", "{v:?}");
        assert!(
            matches!(v.last(), Some(Inline::Claim { tail: true, .. })),
            "the tail fragment must close the claim: {v:?}"
        );
    }

    #[test]
    fn a_suggested_replacement_exports_both_sides_styled_and_its_change_listed() {
        // TDD 17.71 / CAM Document Rendering row 17: the export shows the change as the
        // page does, and the summary quotes it as every other surface does.
        let doc = doc_of("Dear sir{~~,~>:~~}{>>colon<<} hello\n");
        assert_eq!(doc.annotations.len(), 1, "{:?}", doc.annotations);
        assert_eq!(doc.annotations[0].comment, "colon");
        assert_eq!(doc.annotations[0].claim, ", \u{2192} :");
        let Some(Block::Paragraph(v)) = doc.blocks.first() else {
            panic!("{:?}", doc.blocks);
        };
        // Both sides, as the page shows them: the old struck in the deletion style, then
        // the new in the addition style, which carries the note (TDD 17.71).
        let runs: Vec<_> = v
            .iter()
            .filter_map(|i| match i {
                Inline::Claim {
                    inner, style, tail, ..
                } => Some((crate::export::plain_text(inner), *style, *tail)),
                _ => None,
            })
            .collect();
        use crate::annotate::ClaimStyle;
        assert_eq!(
            runs,
            [
                (",".to_string(), ClaimStyle::Deletion, false),
                (":".to_string(), ClaimStyle::Addition, true)
            ],
            "{v:?}"
        );
    }

    #[test]
    fn a_claimless_comment_is_one_listed_annotation_placed_in_the_body() {
        let doc = doc_of("First words. {>>a note<<}\n");
        assert_eq!(doc.annotations.len(), 1, "{:?}", doc.annotations);
        assert_eq!(doc.annotations[0].comment, "a note");
        assert_eq!(doc.annotations[0].claim, "");
        let Some(Block::Paragraph(v)) = doc.blocks.first() else {
            panic!("{:?}", doc.blocks);
        };
        let tails = v
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    Inline::Claim {
                        idx: 0,
                        tail: true,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(tails, 1, "the comment is absent from the body: {v:?}");
    }

    #[test]
    fn an_exported_claim_is_quoted_as_the_page_shows_it() {
        let doc = doc_of("A {==**bold** and [a link](u)==}{>>c<<} here.\n");
        assert_eq!(doc.annotations[0].claim, "bold and a link");
    }

    #[test]
    fn a_remote_image_is_referenced_and_never_fetched_when_the_gate_is_off() {
        // Gate off: refused, exactly as the preview refuses it.
        let doc = build(
            "![a](https://example.com/x.png)\n",
            &RenderOptions {
                doc_dir: None,
                allow_unsafe_images: false,
            },
        );
        let img = find_image(&doc).expect("an image");
        assert!(
            matches!(&img.source, ImageSource::Missing(r) if r.contains("Show Unsafe Images")),
            "{:?}",
            img.source
        );
        assert!(!doc.has_unembedded_remote_images);
    }

    #[test]
    fn a_remote_image_with_the_gate_on_is_referenced_by_url_not_downloaded() {
        let doc = build(
            "![a](https://example.com/x.png)\n",
            &RenderOptions {
                doc_dir: None,
                allow_unsafe_images: true,
            },
        );
        let img = find_image(&doc).expect("an image");
        assert_eq!(
            img.source,
            ImageSource::Remote("https://example.com/x.png".to_string())
        );
        // The flag is what lets a sink that cannot follow a URL say so (TDD 25.12).
        assert!(doc.has_unembedded_remote_images);
    }

    /// TDD 2.21b — an `<img>`'s declared size reaches the model (a `<picture>`'s too, from
    /// the fallback `<img>` after its `<source>`), and the HTML sink writes it.
    #[test]
    fn a_declared_img_size_reaches_the_model_and_the_html() {
        let opts = RenderOptions {
            doc_dir: None,
            allow_unsafe_images: true,
        };
        let size = |w, h| {
            Some(crate::renderer::DeclaredSize {
                width: w,
                height: h,
            })
        };
        let bare = find_image(&build(
            "<img src=\"https://e.com/a.png\" width=\"100\">\n",
            &opts,
        ))
        .expect("an image");
        assert_eq!(bare.declared, size(Some(100), None));
        let pic = find_image(&build(
            "<picture><source srcset=\"https://e.com/a.webp\"><img src=\"https://e.com/a.png\" height=\"40\"></picture>\n",
            &opts,
        ))
        .expect("an image");
        assert_eq!(pic.declared, size(None, Some(40)));
        let md = find_image(&build("![a](https://e.com/a.png)\n", &opts)).expect("an image");
        assert_eq!(md.declared, None);

        let doc = build("<img src=\"https://e.com/a.png\" width=\"100\">\n", &opts);
        let theme = crate::theme::active();
        let ink = gtk::gdk::RGBA::BLACK;
        let palette = crate::palette::Palette::from_base(
            gtk::gdk::RGBA::WHITE,
            ink,
            ink,
            gtk::gdk::RGBA::new(0.2, 0.5, 0.9, 1.0),
            &theme,
        );
        let html = crate::export::html::render(&doc, &palette, &theme);
        assert!(
            html.contains("style=\"width:100px;height:auto\" src=\"https://e.com/a.png\""),
            "{html}"
        );
    }

    fn find_image(doc: &ExportDoc) -> Option<crate::export::ImageRef> {
        fn walk(bs: &[Block]) -> Option<crate::export::ImageRef> {
            for b in bs {
                let inlines = match b {
                    Block::Paragraph(i) | Block::Heading { inlines: i, .. } => i,
                    Block::BlockQuote(inner) => return walk(inner),
                    _ => continue,
                };
                for i in inlines {
                    if let Inline::Image(img) = i {
                        return Some(img.clone());
                    }
                }
            }
            None
        }
        walk(&doc.blocks)
    }
}

#[cfg(test)]
mod export_independence_tests {
    use super::build;
    use crate::export::RenderOptions;

    /// **TDD 25.2** — a never-rendered tab exports identically.
    ///
    /// The strongest form of this rubric is structural rather than behavioural: the
    /// builder's inputs are the document's **text** and its options, and nothing else
    /// is reachable from here. There is no preview to consult, no widget to read, no
    /// buffer to be allocated — so "the same source exports the same bytes whatever the
    /// reader did beforehand" is a property of the signature, and this test pins that
    /// the signature has not quietly grown a second input.
    #[test]
    fn the_same_source_produces_the_same_model_every_time() {
        const SRC: &str = "# T\n\nBody with **bold** and a [link](https://e.example).\n\n\
            - one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let a = build(SRC, &RenderOptions::default());
        let b = build(SRC, &RenderOptions::default());
        assert_eq!(a, b, "the builder is not a pure function of its inputs");
        assert!(!a.blocks.is_empty(), "and it produced something");
    }

    /// **TDD 25.5** — an unsaved buffer exports the buffer, not the file on disk.
    ///
    /// Also structural: the builder takes the text, never a path to read. A source with
    /// no corresponding file on disk exports exactly as one with a file does, and there
    /// is no code path by which the disk could be consulted for content.
    #[test]
    fn a_source_with_no_file_behind_it_exports_its_own_text() {
        let doc = build(
            "# Never saved\n\nTyped just now.\n",
            &RenderOptions {
                doc_dir: None,
                allow_unsafe_images: false,
            },
        );
        assert_eq!(doc.title.as_deref(), Some("Never saved"));
        assert_eq!(doc.blocks.len(), 2);
    }

    /// A document's text is what reaches the artefact, so a change to the text changes
    /// the artefact — the other half of 25.5, which the equality test above cannot show.
    #[test]
    fn editing_the_source_changes_what_is_exported() {
        let before = build("original\n", &RenderOptions::default());
        let after = build("edited\n", &RenderOptions::default());
        assert_ne!(before, after);
    }
}

#[cfg(test)]
mod disclosure_export_tests {
    use super::build;
    use crate::export::{Block, RenderOptions};

    const MD: &str = concat!(
        "# Doc\n\n",
        "<details>\n<summary>Show me</summary>\n\n",
        "body **text**\n\n",
        "</details>\n\n",
        "after\n"
    );

    fn doc_of(md: &str) -> crate::export::ExportDoc {
        build(md, &RenderOptions::default())
    }

    /// Every paragraph and heading's plain text, for assertions about CONTENT rather
    /// than block shape.
    fn text_of(doc: &crate::export::ExportDoc) -> String {
        fn blocks(bs: &[Block], out: &mut String) {
            for b in bs {
                match b {
                    Block::Heading { inlines, .. } | Block::Paragraph(inlines) => {
                        out.push_str(&crate::export::plain_text(inlines));
                        out.push('\n');
                    }
                    Block::Disclosure { summary, body, .. } => {
                        out.push_str(&crate::export::plain_text(summary));
                        out.push('\n');
                        blocks(body, out);
                    }
                    _ => {}
                }
            }
        }
        let mut out = String::new();
        blocks(&doc.blocks, &mut out);
        out
    }

    /// **Rubric 2.26g — a disclosure exports as it renders.**
    ///
    /// MEASURED before this: the body exported fine, because it is ordinary Markdown
    /// events the walk never had to be taught, and the SUMMARY was dropped entirely —
    /// so every artefact was missing the one piece of the construct that names it,
    /// while still opening looking finished (Document Rendering CAM row 17).
    #[test]
    fn a_disclosures_summary_and_body_both_reach_the_model() {
        let doc = doc_of(MD);
        let disclosure = doc
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Disclosure { summary, body, .. } => Some((summary, body)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected a Disclosure block, got {:?}", doc.blocks));
        assert_eq!(
            crate::export::plain_text(disclosure.0),
            "Show me",
            "the summary label reaches the artefact"
        );
        assert!(
            matches!(disclosure.1.first(), Some(Block::Paragraph(_))),
            "the body is nested inside it, as Markdown: {:?}",
            disclosure.1
        );
        // And the content around it is untouched.
        assert!(matches!(doc.blocks.first(), Some(Block::Heading { .. })));
        assert!(matches!(doc.blocks.last(), Some(Block::Paragraph(_))));
    }

    /// A collapsed block exports exactly as an open one does. The preview's fold state
    /// is not an input to this builder at all — the document's own `open` attribute is
    /// the only thing that differs, and only in the flag a sink may offer.
    #[test]
    fn the_readers_fold_state_is_not_an_input_to_the_export() {
        let closed = doc_of(MD);
        let opened = doc_of(&MD.replace("<details>", "<details open>"));
        let body_of = |d: &crate::export::ExportDoc| {
            d.blocks.iter().find_map(|b| match b {
                Block::Disclosure { body, .. } => Some(body.clone()),
                _ => None,
            })
        };
        assert_eq!(
            body_of(&closed),
            body_of(&opened),
            "the same body, whichever way the document asked it to be shown"
        );
        let open_flag = |d: &crate::export::ExportDoc| {
            d.blocks.iter().find_map(|b| match b {
                Block::Disclosure { open, .. } => Some(*open),
                _ => None,
            })
        };
        assert_eq!(open_flag(&closed), Some(false));
        assert_eq!(open_flag(&opened), Some(true));
    }

    /// **F-SPEC-002.** An unspaced disclosure's body is literal text rather than
    /// Markdown events, and it reached the preview through one owner and the export
    /// through none — the construct half-taught in exactly the way Document Rendering
    /// CAM row 17 warns about. Both sinks now read the same interleaved stream, so the
    /// run lands INSIDE the disclosure in the artefact too.
    #[test]
    fn an_unspaced_bodys_literal_text_reaches_the_artefact() {
        let doc = doc_of("<details>\n<summary>S</summary>\nnot separated\n</details>\n");
        let body = doc
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Disclosure { body, .. } => Some(body.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected a Disclosure block, got {:?}", doc.blocks));
        let text: String = body
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(inlines) => Some(crate::export::plain_text(inlines)),
                _ => None,
            })
            .collect();
        assert!(
            text.contains("not separated"),
            "the body is in the artefact, inside its own disclosure: {body:?}"
        );
    }

    /// **F-003, the export half.** A `<details>` merely MENTIONED in prose used to be
    /// scanned as a real tag, and its phantom frame was flushed with the next real
    /// block's — so two sibling disclosures below the mention nested into one another,
    /// and the outer one took the phantom's `open: false` in place of its own
    /// `<details open>`.
    ///
    /// **Two real blocks are required to see it.** With one, the phantom's frame opens
    /// at exactly the point the real one would have and the off-by-one cancels; a
    /// one-block fixture passes against the defect and reads as proof.
    #[test]
    fn a_details_mentioned_in_prose_does_not_re_nest_the_real_ones() {
        let doc = doc_of(concat!(
            "Wrap an aside in <details> to fold it away.\n\n",
            "<details>\n<summary>One</summary>\n\nBODY1\n\n</details>\n\n",
            "<details open>\n<summary>Two</summary>\n\nBODY2\n\n</details>\n"
        ));
        let disclosures: Vec<_> = doc
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Disclosure { summary, open, .. } => {
                    Some((crate::export::plain_text(summary), *open))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            disclosures,
            vec![("One".to_owned(), false), ("Two".to_owned(), true)],
            "two SIBLINGS, each with its own summary and its own `open`: {:?}",
            doc.blocks
        );
    }

    /// Nesting falls out of the frame stack, exactly as it does for a blockquote in a
    /// list item — so a disclosure inside a disclosure needs no case of its own.
    #[test]
    fn a_nested_disclosure_nests_in_the_model() {
        let doc = doc_of(concat!(
            "<details>\n<summary>Outer</summary>\n\n",
            "<details>\n<summary>Inner</summary>\n\ninner body\n\n</details>\n\n",
            "</details>\n"
        ));
        let Some(Block::Disclosure { body, .. }) = doc.blocks.first() else {
            panic!("expected an outer Disclosure, got {:?}", doc.blocks);
        };
        assert!(
            body.iter().any(|b| matches!(b, Block::Disclosure { .. })),
            "the inner block nests inside the outer one: {body:?}"
        );
    }

    /// An UNCLOSED `<details>` groups nothing — the same recovery the preview applies
    /// (rubric 2.26d), and it is the same pre-scan that decides it in both, so the two
    /// cannot disagree about which blocks are real.
    #[test]
    fn an_unclosed_disclosure_groups_nothing_and_loses_nothing() {
        let doc = doc_of("<details>\n<summary>Never closed</summary>\n\nbody\n\n## After\n");
        assert!(
            !doc.blocks
                .iter()
                .any(|b| matches!(b, Block::Disclosure { .. })),
            "an unpaired block is not a disclosure: {:?}",
            doc.blocks
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, Block::Heading { .. })),
            "and nothing after it is swallowed: {:?}",
            doc.blocks
        );
        // **F-AP-B-203.** "Loses nothing" is half the name and used to be the whole
        // of what was checked: the label is authored content, the preview writes it
        // as an ordinary line, and this sink dropped it on the floor. The two sinks
        // must name the construct the same thing.
        assert!(
            text_of(&doc).contains("Never closed"),
            "the authored label survives as an ordinary line: {:?}",
            doc.blocks
        );
        // And with no `<summary>` at all it takes the same default the preview does.
        let doc = doc_of("<details>\n\nbody\n\n## After\n");
        assert!(
            text_of(&doc).contains(crate::renderer::DEFAULT_SUMMARY_LABEL),
            "an unclosed, summaryless block still names itself: {:?}",
            doc.blocks
        );
    }

    /// A `<details>` with no `<summary>` takes the same default label the preview
    /// shows, so the two do not name one construct two different things.
    #[test]
    fn a_summaryless_disclosure_takes_the_default_label() {
        let doc = doc_of("<details>\n\nbody\n\n</details>\n");
        let Some(Block::Disclosure { summary, .. }) = doc.blocks.first() else {
            panic!("expected a Disclosure, got {:?}", doc.blocks);
        };
        assert_eq!(
            crate::export::plain_text(summary),
            crate::renderer::DEFAULT_SUMMARY_LABEL
        );
    }
    /// **F-AP-B-204: one claim, one comment, one `id`.**
    ///
    /// A claim spanning inline markup — `{==a **bold** word==}` — is split at every
    /// construct boundary, so `Inline::Claim` appears once per fragment. Both sinks
    /// emitted the comment per fragment, and HTML emitted `id="claim-N"` with it: the
    /// note printed three times, and the artefact carried three elements with one id,
    /// which is invalid and makes the aside's own back-link ambiguous.
    ///
    /// The fixture's claim MUST cross a construct boundary — that is the whole design
    /// of it. A claim over plain text is one fragment, and this passes against the
    /// unfixed code.
    #[test]
    fn a_claim_spanning_inline_markup_emits_its_comment_once() {
        use crate::export::Inline;
        let md = "A paragraph with {==a **bold** word==}{>>the note<<} in it.\n";
        let doc = build(md, &RenderOptions::default());

        // The precondition, stated rather than assumed: several fragments exist.
        fn claims(v: &[Inline], n: &mut usize, tails: &mut usize) {
            for inline in v {
                match inline {
                    Inline::Claim { tail, inner, .. } => {
                        *n += 1;
                        *tails += usize::from(*tail);
                        claims(inner, n, tails);
                    }
                    Inline::Emphasis(v)
                    | Inline::Strong(v)
                    | Inline::Strikethrough(v)
                    | Inline::Superscript(v)
                    | Inline::Subscript(v)
                    | Inline::Highlight(v)
                    | Inline::Link { inner: v, .. } => claims(v, n, tails),
                    _ => {}
                }
            }
        }
        let (mut n, mut tails) = (0usize, 0usize);
        for block in &doc.blocks {
            if let Block::Paragraph(v) = block {
                claims(v, &mut n, &mut tails);
            }
        }
        assert!(
            n > 1,
            "precondition: the claim really is split by the bold run — with one \
             fragment this test passes against the defect"
        );
        assert_eq!(tails, 1, "exactly one fragment is the tail: {n} fragments");

        let theme = crate::theme::active();
        let ink = gtk::gdk::RGBA::BLACK;
        let palette = crate::palette::Palette::from_base(
            gtk::gdk::RGBA::WHITE,
            ink,
            ink,
            gtk::gdk::RGBA::new(0.2, 0.5, 0.9, 1.0),
            &theme,
        );
        let html = crate::export::html::render(&doc, &palette, &theme);
        assert_eq!(
            html.matches("<aside class=\"comment\">").count(),
            1,
            "the comment is written once, not once per fragment"
        );
        assert_eq!(
            html.matches("id=\"claim-1\"").count(),
            1,
            "and exactly one element carries the id an anchor points at"
        );
        assert!(
            html.matches("class=\"claim\"").count() >= n,
            "while every fragment still carries the highlight class"
        );
    }
}

#[cfg(test)]
mod nesting_tests {
    use super::{build_bounded, RenderOptions};
    use crate::winstate::statusbar::TextCount;

    /// Run `f` on a stack the size of a Linux pool thread's (macOS gives less), where a
    /// document nested this far overflows whatever recurses over it.
    fn on_a_thread(f: impl FnOnce() + Send + 'static) {
        std::thread::Builder::new()
            .stack_size(8 << 20)
            .spawn(f)
            .expect("spawn")
            .join()
            .expect("no panic");
    }

    fn details(levels: usize) -> String {
        // No blank line: the whole nest is one raw-HTML block, one parser event.
        "<details>\n".repeat(levels) + &"</details>\n".repeat(levels)
    }

    /// TDD 25.28. Mutations: export without a limit; check it only between events.
    #[test]
    fn a_document_nested_past_the_limit_is_refused() {
        on_a_thread(|| {
            for source in ["> ".repeat(20_000) + "a", details(20_000)] {
                assert!(build_bounded(&source, &RenderOptions::default()).is_none());
            }
            let within = "> ".repeat(crate::limits::MAX_NEST_DEPTH - 2) + "a";
            assert!(build_bounded(&within, &RenderOptions::default()).is_some());
        });
    }

    /// The status bar counts any open document, so its count must not overflow either.
    #[test]
    fn a_deeply_nested_documents_words_are_still_counted() {
        on_a_thread(|| {
            let count = TextCount::of_markdown(&("> ".repeat(20_000) + "two words"));
            assert_eq!(count.words, 2);
        });
    }
}

#[cfg(test)]
mod annotation_placement_tests {
    use super::*;

    /// A line as text, with each annotation claim written `[idx:inner]`, or `[idx.inner]`
    /// for a fragment that is not the claim's last.
    fn line(inlines: &[Inline]) -> String {
        inlines
            .iter()
            .map(|i| match i {
                Inline::Text { text, .. } | Inline::Code { text, .. } => text.clone(),
                Inline::Claim {
                    idx, tail, inner, ..
                } => format!("[{idx}{}{}]", if *tail { ':' } else { '.' }, line(inner)),
                Inline::Emphasis(v)
                | Inline::Strong(v)
                | Inline::Strikethrough(v)
                | Inline::Superscript(v)
                | Inline::Subscript(v)
                | Inline::Highlight(v)
                | Inline::Link { inner: v, .. } => line(v),
                _ => String::new(),
            })
            .collect()
    }

    fn lines(blocks: &[Block]) -> Vec<String> {
        let mut out = Vec::new();
        for block in blocks {
            match block {
                Block::Heading { inlines, .. } | Block::Paragraph(inlines) => {
                    out.push(line(inlines))
                }
                Block::BlockQuote(inner) => out.extend(lines(inner)),
                Block::Disclosure { body, .. } => out.extend(lines(body)),
                Block::List { items, .. } => {
                    for item in items {
                        out.extend(lines(&item.blocks));
                    }
                }
                Block::Table { head, rows, .. } => {
                    out.extend(head.iter().map(|c| line(c)));
                    out.extend(rows.iter().flatten().map(|c| line(c)));
                }
                Block::CodeBlock { text, .. } => out.push(text.clone()),
                Block::Rule => {}
            }
        }
        out
    }

    fn marked(md: &str) -> Vec<String> {
        lines(&build(md, &RenderOptions::default()).blocks)
    }

    /// TDD 20.2: a comment with no claim is placed where it was written, in whichever
    /// kind of block holds that place.
    #[test]
    fn a_point_comment_is_placed_inside_every_kind_of_block() {
        for (md, expected) in [
            ("# Title{>>n<<}\n", vec!["Title[0:]"]),
            ("one{>>n<<} two\n", vec!["one[0:] two"]),
            ("> quoted{>>n<<} text\n", vec!["quoted[0:] text"]),
            ("- first\n- second{>>n<<}\n", vec!["first", "second[0:]"]),
            (
                "| h{>>n<<} | i |\n|---|---|\n| c | d |\n",
                vec!["h[0:]", "i", "c", "d"],
            ),
            (
                "| h | i |\n|---|---|\n| c | d{>>n<<} |\n",
                vec!["h", "i", "c", "d[0:]"],
            ),
            (
                "<details>\n<summary>S</summary>\n\nbody{>>n<<}\n\n</details>\n",
                vec!["body[0:]"],
            ),
            ("**bold{>>n<<}** rest\n", vec!["bold[0:] rest"]),
        ] {
            assert_eq!(marked(md), expected, "{md:?}");
        }
    }

    /// A comment with no inline text near it stays listed and marks nothing.
    #[test]
    fn a_point_comment_with_nowhere_to_go_is_still_listed() {
        let doc = build("```\ncode\n```\n\n{>>n<<}\n", &RenderOptions::default());
        assert_eq!(doc.annotations.len(), 1);
        assert_eq!(lines(&doc.blocks), ["code\n"]);
    }

    /// A claim split by formatting is several fragments, of which only the last carries
    /// the comment (the flag a sink hangs the aside on), wherever the claim sits.
    #[test]
    fn only_a_claims_last_fragment_is_its_tail_in_every_kind_of_block() {
        const CLAIM: &str = "{==a **b**==}{>>n<<}";
        for md in [
            format!("# {CLAIM}\n"),
            format!("> {CLAIM}\n"),
            format!("- {CLAIM}\n"),
            format!("| {CLAIM} |\n|---|\n| c |\n"),
            format!("| h |\n|---|\n| {CLAIM} |\n"),
            format!("<details>\n<summary>S</summary>\n\n{CLAIM}\n\n</details>\n"),
        ] {
            let all = marked(&md).join("");
            assert_eq!(all.matches("[0.").count(), 1, "{md:?}: {all:?}");
            assert_eq!(all.matches("[0:").count(), 1, "{md:?}: {all:?}");
            assert!(all.find("[0.") < all.find("[0:"), "{md:?}: {all:?}");
        }
    }

    /// TDD 17.77: a copied selection shows what a suggested edit would remove, wherever
    /// it is, and nothing of the rest of the review.
    #[test]
    fn a_copy_marks_suggested_deletions_in_every_kind_of_block() {
        let md = "# {--a--}\n\n> {--b--}\n\n- {--c--}\n\n| {--d--} |\n|---|\n| {--e--} |\n\n\
                  {==kept==}{>>n<<}\n";
        let doc = build_for_clipboard(md).expect("cheap to mark");
        assert_eq!(
            lines(&doc.blocks),
            ["[0.a]", "[1.b]", "[2.c]", "[3.d]", "[4.e]", "kept"]
        );
    }

    #[test]
    fn a_copy_of_a_document_nested_past_the_limit_is_refused() {
        let md = format!("{}x\n", "> ".repeat(crate::limits::MAX_NEST_DEPTH + 1));
        assert_eq!(build_for_clipboard(&md), None);
    }

    /// An image is embedded by what its bytes are, never by what it is called.
    #[test]
    fn an_images_type_is_read_from_its_bytes() {
        for (bytes, mime) in [
            (&b"\x89PNG\r\n\x1a\nrest"[..], Some("image/png")),
            (&[0xFF, 0xD8, 0xFF, 0xE0], Some("image/jpeg")),
            (b"GIF87a..", Some("image/gif")),
            (b"GIF89a..", Some("image/gif")),
            (b"BM....", Some("image/bmp")),
            (b"<?xml version=\"1.0\"?><svg/>", Some("image/svg+xml")),
            (b"\xEF\xBB\xBF \n<svg/>", Some("image/svg+xml")),
            (b"plain text", None),
        ] {
            assert_eq!(sniff_image_mime(bytes), mime, "{bytes:?}");
        }
    }
}

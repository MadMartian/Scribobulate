//! The event walk: pulldown-cmark's stream → the [`ExportDoc`] tree.
//!
//! Display-free. Nesting — a list inside a block quote inside a list — falls out of
//! the stack of open frames rather than needing a case per combination, which is what
//! makes Document Rendering CAM row 2 (every container context) a property of the shape
//! rather than a checklist walked by hand. A frame that holds blocks holds them itself,
//! so nothing that ends one, in whatever order, can leave its content behind.

use super::{align_of, heading_level, plain_text};
use super::{Align, Block, ExportDoc, ImageRef, ImageSource, Inline, ListItem, RenderOptions};
use crate::links::{self, ImageResolution};
use crate::renderer::disclosure::DetailsTag;
use crate::renderer::htmlblock::{scan_html_block, HtmlItem};
use crate::renderer::{is_inline_tag, BlockScripts, ImgTag, Script};
use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use std::collections::{HashSet, VecDeque};

pub(super) mod comments;
pub(crate) mod sections;

pub(super) struct Builder<'a> {
    opts: &'a RenderOptions,
    destinations: Destinations,
    /// The document's own blocks. Those of a container are in its frame.
    blocks: Vec<Block>,
    /// Open inline containers, innermost last.
    inline_stack: Vec<Vec<Inline>>,
    /// What is open, innermost last.
    open: Vec<Open>,
    /// The sections whose `</details>` is still to come, innermost last.
    awaited: Vec<sections::Awaited>,
    /// Running rendered-char counter — the coordinate `Inline::Text::span` and the
    /// claim mapper both count in.
    rendered: i32,
    content_evs: Vec<(usize, usize, i32, i32)>,
    /// Issues heading slugs, so a repeated heading gets `-1`, `-2`… exactly as the
    /// preview's anchors do — an in-document link that works on screen works in the
    /// artefact.
    slugger: crate::anchors::HeadingSlugger,
    title: Option<String>,
    table: Option<TableBuild>,
    in_table_head: bool,
    /// Fenced code text accumulates here between the block's start and end events.
    code: Option<(Option<String>, String)>,
    /// `<picture>` grouping carried ACROSS events, because a single-line
    /// `<picture>…</picture>` is not a CommonMark HTML block and arrives as separate
    /// inline events — grouping inside one parse call loses it (ScrAP-147).
    picture_open: bool,
    picture_taken: bool,
    /// The size an `<img>` declared, held for the candidate that follows it.
    pending_declared: Option<crate::renderer::DeclaredSize>,
    /// Every `<details>` the document declares, paired with its `</details>` — the
    /// same pre-scan the preview renderer consults, so the two sinks agree about
    /// which blocks are real disclosures and which are unclosed markup (rubric
    /// 2.26d). Consumed in document order.
    /// The most constructs that may be open at once, and whether more have been.
    limit: usize,
    too_deep: bool,
    disclosures: Vec<crate::renderer::disclosure::DisclosureSpan>,
    /// The document-order cursor over `disclosures`, the SAME type the preview
    /// renderer holds — so the offset cross-check and its diagnostic reach both walks
    /// rather than only the one that happened to be written first.
    disclosure_cursor: crate::renderer::disclosure::SpanCursor,
    /// The pre-scan's label of the newest `<details>`, until its `<summary>` goes by.
    awaited_label: Option<AwaitedLabel>,
    /// Source range of the event being handled, so a raw-HTML block's own start offset
    /// is available where its disclosure frames are applied.
    event_src: std::ops::Range<usize>,
    /// Is a `Tag::HtmlBlock` open, and the block's text so far.
    ///
    /// **The block is scanned once, when it CLOSES** — mirroring `renderer::end`'s
    /// `html_acc`, and for the reason that makes the two sinks comparable at all.
    /// pulldown-cmark emits a block's content as one `Event::Html` **per source
    /// line**, and `rawhtml`'s lexer carries per-call state (the suppressor stack, the
    /// summary flag, the raw-text cursor). Scanning line by line reset all three at
    /// every newline, so an element whose open and close tags sat on different lines
    /// lost its suppression here while the preview kept it: a `<script>` written the
    /// way everyone writes one reached both exported artefacts as visible prose
    /// (F-AP-B-201). All three walks now scan byte-identical input.
    in_html_block: bool,
    html_acc: String,
    /// Where each piece of `html_acc` came from: its offset there, and in the source. A block
    /// in a quote is not one run of the source, for each line has the quote's mark before it.
    html_from: Vec<(usize, usize)>,
    /// The comments with nothing highlighted that the walk has yet to pass, in document
    /// order.
    comments: VecDeque<comments::Pending>,
    has_unembedded_remote: bool,
    /// The block-scope tight-construct table for the document being walked, so a
    /// `~~ … ~~` fence wrapping other inline markup exports struck rather than as
    /// two literal `~~` — Document Rendering CAM row 17 (exports as it renders).
    scripts: BlockScripts,
}

/// What the model is for, which decides what a link's or image's destination becomes and,
/// in [`super::doc`], how much of a review it carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Destinations {
    /// What an exported artefact can use: images looked up and read, and only links that
    /// still lead somewhere from wherever the artefact ends up.
    Resolved,
    /// As the document wrote them, nothing looked up. For the clipboard, which also leaves
    /// out every mark of a review but a suggested deletion, and lists no annotations.
    AsWritten,
}

/// A section label the walk has yet to meet.
struct AwaitedLabel {
    text: String,
    /// Already on the page, its section having been left unopened.
    is_written: bool,
}

/// An open construct, with the blocks it holds so far if it is one that holds blocks.
enum Open {
    Heading(u8),
    Paragraph,
    /// A paragraph **pulldown-cmark never opened**.
    ///
    /// A *tight* list item's content arrives as bare inline events with no
    /// `Tag::Paragraph` around them, unlike a loose item's, which is wrapped. Without
    /// a frame to collect them, every inline in such an item becomes its own block —
    /// so an item holding inline code, a link or a soft break is exploded into one
    /// paragraph per token. Opened lazily by [`Builder::push_inline`] and closed by
    /// [`Builder::flush_implicit`] at the next block boundary.
    ImplicitParagraph,
    BlockQuote(Vec<Block>),
    List {
        start: Option<u64>,
        items: Vec<ListItem>,
    },
    Item {
        task: Option<bool>,
        blocks: Vec<Block>,
        /// It is what is left of an item that a section ended in.
        is_rest: bool,
    },
    Emphasis,
    Strong,
    Strikethrough,
    Link {
        href: String,
        title: Option<String>,
    },
    Image {
        url: String,
        title: Option<String>,
    },
    TableCell,
    /// An HTML `<details>` ([`sections`]). Carries the summary label and the `open`
    /// attribute, both of which arrive at the OPENING tag while the body arrives as
    /// ordinary Markdown events in between.
    Disclosure {
        summary: Vec<Inline>,
        open: bool,
        body: Vec<Block>,
        /// Its `<summary>` is being read.
        in_summary: bool,
        /// Its place in [`Builder::awaited`].
        awaited: usize,
    },
    /// Collected but emitting nothing of its own.
    Transparent,
}

struct TableBuild {
    aligns: Vec<Align>,
    head: Vec<Vec<Inline>>,
    rows: Vec<Vec<Vec<Inline>>>,
    row: Vec<Vec<Inline>>,
}

impl<'a> Builder<'a> {
    pub(super) fn new(
        opts: &'a RenderOptions,
        destinations: Destinations,
        scripts: BlockScripts,
        disclosures: Vec<crate::renderer::disclosure::DisclosureSpan>,
        limit: usize,
        comments: Vec<comments::Pending>,
    ) -> Self {
        Self {
            opts,
            destinations,
            scripts,
            blocks: Vec::new(),
            inline_stack: Vec::new(),
            open: Vec::new(),
            awaited: Vec::new(),
            rendered: 0,
            content_evs: Vec::new(),
            slugger: crate::anchors::HeadingSlugger::default(),
            title: None,
            table: None,
            in_table_head: false,
            code: None,
            picture_open: false,
            picture_taken: false,
            pending_declared: None,
            limit,
            too_deep: false,
            disclosures,
            disclosure_cursor: crate::renderer::disclosure::SpanCursor::default(),
            awaited_label: None,
            event_src: 0..0,
            in_html_block: false,
            html_acc: String::new(),
            html_from: Vec::new(),
            comments: comments.into(),
            has_unembedded_remote: false,
        }
    }

    pub(super) fn finish(mut self) -> ExportDoc {
        // Pulldown wraps top-level content in a paragraph, so this is normally a no-op
        // — but a document that ends mid-frame must not silently lose its last run.
        self.flush_implicit();
        while !self.open.is_empty() {
            self.close_top();
        }
        self.place_remaining_comments();
        let mut blocks = std::mem::take(&mut self.blocks);
        settle_named_positions(&mut blocks, &self.slugger);
        ExportDoc {
            title: self.title.take(),
            blocks,
            annotations: Vec::new(),
            has_unembedded_remote_images: self.has_unembedded_remote,
            content_evs: self.content_evs,
        }
    }

    fn push_inline(&mut self, inline: Inline) {
        // No open container: a tight list item's content, or a bare `<img>` line. Open
        // an implicit paragraph and let every following inline join it, rather than
        // making each one a block of its own.
        if self.inline_stack.is_empty() {
            self.inline_stack.push(Vec::new());
            self.open.push(Open::ImplicitParagraph);
        }
        if let Some(top) = self.inline_stack.last_mut() {
            top.push(inline);
        }
    }

    /// Close an implicit paragraph, if one is open, into the enclosing block frame.
    ///
    /// Called at every block boundary — before a construct starts, before one ends, and
    /// before a block-level event of its own — because an implicit paragraph has no end
    /// event to close it. **Before** `end()` pops its own frame, so the paragraph lands
    /// inside the item that owned it rather than beside it.
    fn flush_implicit(&mut self) {
        if !matches!(self.open.last(), Some(Open::ImplicitParagraph)) {
            return;
        }
        self.open.pop();
        let inlines = self.close_inlines();
        if !inlines.is_empty() {
            self.push_block(Block::Paragraph(inlines));
        }
    }

    fn close_inlines(&mut self) -> Vec<Inline> {
        self.inline_stack.pop().unwrap_or_default()
    }

    pub(super) fn event(&mut self, ev: Event<'_>, src: std::ops::Range<usize>) {
        self.event_src = src.clone();
        self.place_comments(&ev, &src);
        match ev {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => self.text(&t, src),
            Event::Code(c) => {
                let before = self.rendered;
                self.rendered += c.chars().count() as i32;
                self.content_evs
                    .push((src.start, src.end, before, self.rendered));
                self.push_inline(Inline::Code {
                    text: c.to_string(),
                    span: (before, self.rendered),
                });
            }
            // CommonMark line breaks, as the preview renders them (TDD 2.20): a soft
            // break is a space, a hard break the one `Inline::Break` a sink draws as a
            // line break. Either is one rendered char, the unit the claim mapper counts.
            Event::SoftBreak | Event::HardBreak => {
                let before = self.rendered;
                self.rendered += 1;
                self.content_evs
                    .push((src.start, src.end, before, self.rendered));
                self.push_inline(if matches!(ev, Event::SoftBreak) {
                    Inline::Text {
                        text: " ".to_string(),
                        span: (before, self.rendered),
                    }
                } else {
                    Inline::Break
                });
            }
            Event::Rule => {
                self.flush_implicit();
                self.push_block(Block::Rule);
            }
            // The marker belongs to the item already open around it; it is held
            // until that item closes rather than emitted, because a task marker is
            // a property of the item and not content inside it.
            Event::TaskListMarker(checked) => {
                let item = self.open.iter_mut().rev().find_map(|open| match open {
                    Open::Item { task, .. } => Some(task),
                    _ => None,
                });
                if let Some(task) = item {
                    *task = Some(checked);
                }
            }
            // Raw HTML is DROPPED, exactly as the preview drops it — except the image
            // elements the one allowlist names. Not escaped (that would put text on
            // the page the preview never showed) and never passed through (that would
            // put an untrusted document's markup into a file the reader is about to
            // send). TDD 25.4.
            Event::Html(h) => {
                if self.in_html_block {
                    self.html_from.push((self.html_acc.len(), src.start));
                    self.html_acc.push_str(&h);
                }
            }
            // INLINE raw HTML takes the image scanner alone, matching the preview's
            // split for the same reason: `disclosure::scan_document` indexes block
            // spans only, so a `<details>` a paragraph merely mentions would open a
            // frame the pre-scan never counted and re-nest every real disclosure
            // below it. `renderer::start::feed_inline_html` is the preview's half.
            Event::InlineHtml(h) => self.inline_html(&h),
            // Not enabled in `md_options`, so these never arrive; the arm is explicit
            // so enabling one later is a visible change here rather than a silent
            // omission from every export.
            Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {}
        }
    }

    fn text(&mut self, t: &str, src: std::ops::Range<usize>) {
        // Code-block text is literal: it accumulates verbatim, with no tight-construct
        // scanning, because `~~` and `==` inside a fence are code.
        if let Some((_, body)) = self.code.as_mut() {
            body.push_str(t);
            return;
        }
        // The four tight constructs pulldown never sees arrive here as plain text.
        // `scan_scripts` is their single definition; consulting it is what keeps this
        // from being the *different renderer* a second parse would make it
        // (ScrAP-66, ScrAP-195).
        let before = self.rendered;
        for seg in self.scripts.segments(src.start, t) {
            while self.comment_in_text(t, &src, seg.range.start).is_some() {
                self.place_comment_in_text();
            }
            // A delimiter is source, not content: it owns no rendered char, so it
            // must not advance the counter `Inline::Text::span` and the claim
            // mapper both count in.
            if seg.marker {
                continue;
            }
            // Cut where a comment stands in it, each piece in the segment's own style.
            let mut from = seg.range.start;
            while let Some(at) = self.comment_in_text(t, &src, seg.range.end.saturating_sub(1)) {
                self.push_run(t.get(from..at).unwrap_or_default(), seg.script);
                self.place_comment_in_text();
                from = at;
            }
            self.push_run(t.get(from..seg.range.end).unwrap_or_default(), seg.script);
        }
        self.content_evs
            .push((src.start, src.end, before, self.rendered));
    }

    /// One run of rendered text, in the style of the tight construct it is in.
    fn push_run(&mut self, text: &str, script: Script) {
        if text.is_empty() {
            return;
        }
        let start = self.rendered;
        self.rendered += text.chars().count() as i32;
        let run = Inline::Text {
            text: text.to_string(),
            span: (start, self.rendered),
        };
        self.push_inline(match script {
            Script::None => run,
            Script::Superscript => Inline::Superscript(vec![run]),
            Script::Subscript => Inline::Subscript(vec![run]),
            Script::Strikethrough => Inline::Strikethrough(vec![run]),
            Script::Highlight => Inline::Highlight(vec![run]),
        });
    }

    fn start(&mut self, tag: Tag<'_>) {
        // A BLOCK construct opening ends any implicit paragraph before it — a sublist
        // inside a tight item must not swallow the item's own text. An INLINE one must
        // not: a link belongs *inside* the paragraph, and closing at its edge is what
        // splits an item into one paragraph per token.
        if is_block_start(&tag) {
            self.flush_implicit();
        }
        match tag {
            Tag::Heading { level, .. } => {
                self.inline_stack.push(Vec::new());
                self.open.push(Open::Heading(heading_level(level)));
            }
            Tag::Paragraph => {
                self.inline_stack.push(Vec::new());
                self.open.push(Open::Paragraph);
            }
            Tag::BlockQuote(_) => self.open.push(Open::BlockQuote(Vec::new())),
            Tag::List(start) => self.open.push(Open::List {
                start,
                items: Vec::new(),
            }),
            Tag::Item => self.open.push(Open::Item {
                task: None,
                blocks: Vec::new(),
                is_rest: false,
            }),
            Tag::CodeBlock(kind) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        // The info string's first word is the language; the rest is
                        // metadata this application does not act on.
                        info.split_whitespace().next().map(str::to_string)
                    }
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((lang, String::new()));
                self.open.push(Open::Transparent);
            }
            Tag::Emphasis => {
                self.inline_stack.push(Vec::new());
                self.open.push(Open::Emphasis);
            }
            Tag::Strong => {
                self.inline_stack.push(Vec::new());
                self.open.push(Open::Strong);
            }
            Tag::Strikethrough => {
                self.inline_stack.push(Vec::new());
                self.open.push(Open::Strikethrough);
            }
            Tag::Link {
                dest_url, title, ..
            } => {
                self.inline_stack.push(Vec::new());
                self.open.push(Open::Link {
                    href: dest_url.to_string(),
                    title: (!title.is_empty()).then(|| title.to_string()),
                });
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                // An image's inner events are its alt text, so it opens an inline
                // frame and resolves at its end when the alt is known.
                self.inline_stack.push(Vec::new());
                self.open.push(Open::Image {
                    url: dest_url.to_string(),
                    title: (!title.is_empty()).then(|| title.to_string()),
                });
            }
            Tag::Table(aligns) => {
                self.table = Some(TableBuild {
                    aligns: aligns.into_iter().map(align_of).collect(),
                    head: Vec::new(),
                    rows: Vec::new(),
                    row: Vec::new(),
                });
                self.open.push(Open::Transparent);
            }
            Tag::TableHead => {
                self.in_table_head = true;
                self.open.push(Open::Transparent);
            }
            Tag::TableRow => self.open.push(Open::Transparent),
            Tag::TableCell => {
                self.inline_stack.push(Vec::new());
                self.open.push(Open::TableCell);
            }
            // ── collected transparently, each for a stated reason ─────────────
            // Named rather than swallowed by a `_` arm (lint check 15). This is the
            // EXPORT sink, so a construct that lands here unexamined is one that is
            // silently absent from every exported artefact while the file still opens
            // and still looks finished — CAM Document Rendering row 17's exact failure.

            // Raw HTML's content is ACCUMULATED here and scanned once at the block's
            // close — see `html_acc`. Cleared rather than assumed empty, so a block
            // that ended abnormally cannot bleed its bytes into the next one.
            Tag::HtmlBlock => {
                self.in_html_block = true;
                self.html_acc.clear();
                self.html_from.clear();
                self.open.push(Open::Transparent);
            }

            // The tight constructs this crate scans itself: pulldown never emits them
            // (disabled in `md_options`) and they arrive as plain `Text`.
            Tag::Superscript | Tag::Subscript => self.open.push(Open::Transparent),

            // Never emitted: `md_options()` enables neither footnotes, definition
            // lists nor metadata blocks (TDD 2.25). Collected transparently anyway so
            // that a stray one cannot unbalance the stacks.
            Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::MetadataBlock(_) => self.open.push(Open::Transparent),
        }
    }

    fn end(&mut self, tag: TagEnd) {
        // Same rule as `start`, and for the same reason: only a block construct's close
        // is a paragraph boundary. Flushed BEFORE the frame is popped, so the paragraph
        // lands inside the item that owned it rather than beside it.
        if is_block_end(&tag) {
            self.flush_implicit();
            self.end_sections();
        }
        // A raw-HTML block is complete only NOW, so this is where it is scanned — and its
        // own frame is off the stack, so what it opens, closes or draws nests against the
        // document's blocks rather than against the block that spelled it.
        if tag == TagEnd::HtmlBlock {
            self.open.pop();
            self.in_html_block = false;
            let html = std::mem::take(&mut self.html_acc);
            self.html_block(self.event_src.start, &html);
            return;
        }
        self.close_top();
    }

    /// Close the innermost open construct.
    fn close_top(&mut self) {
        if let Some(open) = self.open.pop() {
            self.close(open);
        }
    }

    /// Put a construct that has ended, already off the stack, into what it was in.
    fn close(&mut self, open: Open) {
        match open {
            Open::Heading(level) => {
                let inlines = self.close_inlines();
                let text = plain_text(&inlines);
                let crate::anchors::HeadingSlugs { slug: id, alias } = self.slugger.next(&text);
                if level == 1 && self.title.is_none() {
                    self.title = Some(text);
                }
                self.push_block(Block::Heading {
                    level,
                    id,
                    alias,
                    inlines,
                });
            }
            // `flush_implicit` above pops an implicit paragraph before this match, so
            // the second arm is not reachable today. It closes the same way rather than
            // panicking: an implicit paragraph IS a paragraph, and a total match here
            // costs nothing while an `unreachable!` would turn a future ordering change
            // into a crash instead of correct output.
            Open::Paragraph | Open::ImplicitParagraph => {
                let inlines = self.close_inlines();
                if !inlines.is_empty() {
                    self.push_block(Block::Paragraph(inlines));
                }
            }
            Open::BlockQuote(blocks) => self.push_block(Block::BlockQuote(blocks)),
            Open::Disclosure {
                summary,
                open,
                body,
                in_summary: _,
                awaited: _,
            } => self.push_section(summary, open, body),
            Open::List { start, items } => {
                // One ended for a block after its last item has nothing left to write.
                if !items.is_empty() {
                    self.push_block(Block::List { start, items });
                }
            }
            Open::Item {
                task,
                blocks,
                is_rest,
            } => self.push_item(task, blocks, is_rest),
            Open::Emphasis => {
                let v = self.close_inlines();
                self.push_inline(Inline::Emphasis(v));
            }
            Open::Strong => {
                let v = self.close_inlines();
                self.push_inline(Inline::Strong(v));
            }
            Open::Strikethrough => {
                let v = self.close_inlines();
                self.push_inline(Inline::Strikethrough(v));
            }
            Open::Link { href, title } => {
                let inner = self.close_inlines();
                // The scheme decision is `links`', consulted rather than re-decided.
                // A link the application would refuse to open is emitted as its text
                // alone, so the artefact shows what the preview shows and carries no
                // destination this project would not follow itself.
                let admitted = match self.destinations {
                    Destinations::Resolved => links::is_exportable_href(&href).then_some(href),
                    Destinations::AsWritten => links::clipboard_destination(&href),
                };
                if let Some(href) = admitted {
                    self.push_inline(Inline::Link { href, title, inner });
                } else {
                    for i in inner {
                        self.push_inline(i);
                    }
                }
            }
            Open::Image { url, title } => {
                let alt_inlines = self.close_inlines();
                let alt = plain_text(&alt_inlines);
                let image = self.resolve(&url, alt, title);
                self.push_inline(Inline::Image(image));
            }
            Open::TableCell => {
                let cell = self.close_inlines();
                if let Some(t) = self.table.as_mut() {
                    t.row.push(cell);
                }
            }
            Open::Transparent => self.close_transparent(),
        }
    }

    /// Close whichever transparent construct is finishing: a code block, a table, its
    /// head, or a row. Each is identified by the state it left behind rather than by
    /// the tag, so the stacks stay balanced whatever pulldown emits.
    fn close_transparent(&mut self) {
        if let Some((lang, text)) = self.code.take() {
            self.push_block(Block::CodeBlock { lang, text });
            return;
        }
        let Some(t) = self.table.as_mut() else { return };
        if !t.row.is_empty() {
            let row = std::mem::take(&mut t.row);
            if self.in_table_head {
                t.head = row;
                self.in_table_head = false;
            } else {
                t.rows.push(row);
            }
            return;
        }
        if self.in_table_head {
            self.in_table_head = false;
            return;
        }
        // No pending row and not in the head — this closes the table itself.
        let Some(t) = self.table.take() else { return };
        self.push_block(Block::Table {
            aligns: t.aligns,
            head: t.head,
            rows: t.rows,
        });
    }

    /// Replay one whole raw-HTML BLOCK — disclosure tags and text, images and named
    /// anchors — in the order the document wrote them, as the preview does, and from the
    /// SAME scan: the permitted set is a security posture with one owner, and a construct
    /// taught to the renderer alone is silently absent from every artefact (Document
    /// Rendering CAM row 17).
    ///
    /// Only a disclosure the pre-scan says is CLOSED opens a frame. An unclosed
    /// `<details>` groups nothing: its label becomes an ordinary paragraph and the
    /// content after it stays where it was, which is the same recovery the preview
    /// applies (rubric 2.26d) — and the reason the two agree is that they read the
    /// same pre-scan rather than each guessing.
    fn html_block(&mut self, block_start: usize, html: &str) {
        let items = scan_html_block(html);
        // Where the tag or text before the one being read ended, in the source.
        let mut read_to = block_start;
        let mut is_in_label = false;
        for placed in &items {
            let end = self.html_source_offset(placed.end);
            // A comment before a tag is put down before it. One within a text has no place in
            // it, for its spaces are not the source's, and follows it.
            let is_text = matches!(
                placed.item,
                HtmlItem::Disclosure(DetailsTag::Text { .. } | DetailsTag::SummaryText(_))
            );
            let passed = if is_text { read_to + 1 } else { end };
            self.place_comments_in_html(passed, is_in_label);
            read_to = end;
            let tag = match &placed.item {
                HtmlItem::Anchor(name) => {
                    self.push_inline(Inline::Anchor(name.clone()));
                    continue;
                }
                HtmlItem::Image(tag) => {
                    self.image_tag(tag.clone());
                    continue;
                }
                HtmlItem::Disclosure(tag) => tag,
            };
            self.flush_implicit();
            // A `<picture>` belongs to one side of a tag, as in the preview.
            if !matches!(tag, DetailsTag::Text { .. }) {
                self.end_picture();
                self.leave_summary();
            }
            match tag {
                DetailsTag::DetailsOpen { open, .. } => {
                    let opening = self
                        .disclosure_cursor
                        .opening(&self.disclosures, block_start);
                    let (is_closed, label) = (opening.closed, opening.label.map(str::to_owned));
                    self.awaited_label = label.clone().map(|text| AwaitedLabel {
                        text,
                        is_written: !is_closed,
                    });
                    if !is_closed {
                        // **The label is authored content and survives; only the
                        // grouping is refused** — the same recovery the preview
                        // applies (`renderer::start`, rubric 2.26d). Dropping the
                        // whole construct lost the reader's own words from the
                        // artefact while the pane still showed them (F-AP-B-203).
                        self.push_literal(
                            label
                                .as_deref()
                                .unwrap_or(crate::renderer::DEFAULT_SUMMARY_LABEL),
                        );
                    } else {
                        self.open_section(*open);
                        // One block can open and close any number of them, so the
                        // caller's check between events would come after the tree.
                        if self.open.len() > self.limit {
                            self.too_deep = true;
                            return;
                        }
                    }
                }
                // F-SPEC-002: an allowlisted block's literal text reached the preview
                // and no exported artefact — the construct half-taught in exactly the
                // way Document Rendering CAM row 17 warns about. It arrives here in
                // document order, so it lands in the frame it belongs to.
                DetailsTag::Text { text, .. } => self.push_literal(text),
                DetailsTag::SummaryOpen => {
                    let is_written = self.awaited_label.as_ref().is_some_and(|l| l.is_written);
                    is_in_label = !is_written && self.enter_summary();
                }
                // The pre-scan's label labels its section, or is already on the page where
                // that section was never closed. Any other is words like any others.
                DetailsTag::SummaryText(text) => {
                    match self.awaited_label.take_if(|l| l.text == *text) {
                        Some(label) if !label.is_written => self.label_section(text),
                        Some(_) => {}
                        None => {
                            self.leave_summary();
                            self.push_literal(text);
                        }
                    }
                }
                DetailsTag::SummaryClose => {
                    self.awaited_label = None;
                    is_in_label = false;
                }
                DetailsTag::DetailsClose => {
                    self.awaited_label = None;
                    self.close_section();
                }
            }
        }
        self.flush_implicit();
        self.end_picture();
        self.leave_summary();
        self.place_comments_in_html(self.event_src.end, false);
    }

    /// Where the byte `at` of the raw-HTML block being read stands in the source.
    fn html_source_offset(&self, at: usize) -> usize {
        let piece = self.html_from.partition_point(|&(from, _)| from < at);
        match piece.checked_sub(1).and_then(|i| self.html_from.get(i)) {
            Some((from, source)) => source + (at - from),
            None => at,
        }
    }

    /// A paragraph of a raw-HTML block's own text.
    fn push_literal(&mut self, text: &str) {
        let start = self.rendered;
        self.rendered += text.chars().count() as i32;
        self.push_block(Block::Paragraph(vec![Inline::Text {
            text: text.to_owned(),
            span: (start, self.rendered),
        }]));
    }

    /// One INLINE raw-HTML tag: images and named anchors only. See the
    /// `Event::InlineHtml` arm.
    fn inline_html(&mut self, html: &str) {
        for name in crate::anchors::scan_named_anchors(html) {
            self.push_inline(Inline::Anchor(name));
        }
        for tag in crate::renderer::scan_image_tags(html) {
            self.image_tag(tag);
        }
    }

    /// One image tag, against the `<picture>` grouping state.
    fn image_tag(&mut self, tag: ImgTag) {
        match tag {
            // The declared size belongs to the SLOT, as in the preview: inside a
            // `<picture>` whose winner was already pushed from a `<source>`, it is
            // applied to that image; otherwise the next candidate takes it.
            ImgTag::Declared(size) => {
                let winner = if self.picture_open && self.picture_taken {
                    match self.inline_stack.last_mut().and_then(|v| v.last_mut()) {
                        Some(Inline::Image(img)) => Some(img),
                        _ => None,
                    }
                } else {
                    None
                };
                match winner {
                    Some(img) => img.declared = Some(size),
                    None => self.pending_declared = Some(size),
                }
            }
            ImgTag::PictureOpen => {
                self.picture_open = true;
                self.picture_taken = false;
            }
            ImgTag::PictureClose => self.end_picture(),
            ImgTag::Candidate(src) => {
                // Inside a `<picture>` the first candidate that resolves wins and
                // the rest are its fallbacks; outside one, every candidate is its
                // own independent image — nothing links them (ScrAP-147).
                if self.picture_open && self.picture_taken {
                    return;
                }
                let mut image = self.resolve(&src, String::new(), None);
                image.declared = self.pending_declared.take();
                let usable = !matches!(image.source, ImageSource::Missing(_));
                if self.picture_open {
                    if !usable {
                        return;
                    }
                    self.picture_taken = true;
                }
                self.push_inline(Inline::Image(image));
            }
        }
    }

    /// End a `<picture>` group: nothing after it is one of its fallbacks, or its size.
    fn end_picture(&mut self) {
        self.picture_open = false;
        self.picture_taken = false;
        self.pending_declared = None;
    }

    /// Whether the document has nested past the limit, after which the model is not
    /// to be finished.
    pub(super) fn too_deep(&self) -> bool {
        self.too_deep || self.open.len() > self.limit
    }

    /// Resolve an image `src` through the SAME gate the preview resolves it through,
    /// and read its bytes only where that gate admitted them. A copy looks nothing up: its
    /// images keep the destination the document wrote.
    fn resolve(&mut self, src: &str, alt: String, title: Option<String>) -> ImageRef {
        if self.destinations == Destinations::AsWritten {
            let source = match links::clipboard_destination(src) {
                Some(destination) => ImageSource::Remote(destination),
                None => ImageSource::Missing(String::new()),
            };
            return ImageRef {
                alt,
                title,
                source,
                declared: None,
            };
        }
        let resolution = links::resolve_image(
            src,
            self.opts.doc_dir.as_deref(),
            self.opts.allow_unsafe_images,
        );
        let placeholder = |res: &ImageResolution| {
            ImageSource::Missing(
                crate::renderer::image_placeholder_tooltip(res, false, src).unwrap_or_default(),
            )
        };
        let source = match &resolution {
            ImageResolution::Local(path) => match super::doc::read_image(path) {
                Some((bytes, mime)) => ImageSource::Embedded { bytes, mime },
                None => placeholder(&resolution),
            },
            // Referenced, never fetched at export time. Reaching the network here
            // would be a second network path with its own timeouts, trust store and
            // proxy rule, which POLICY routes through `fetch` alone — and the
            // reader consented to these images being *shown*, not to this application
            // downloading them while a save dialog is open.
            ImageResolution::Remote(url) => {
                self.has_unembedded_remote = true;
                ImageSource::Remote(url.clone())
            }
            ImageResolution::Refused | ImageResolution::NetworkShare | ImageResolution::Missing => {
                placeholder(&resolution)
            }
        };
        ImageRef {
            alt,
            title,
            source,
            declared: None,
        }
    }
}

/// Make the artefact's ids answer as `anchors::HeadingAnchors::new` does: a heading's
/// `id`, then the first anchor of a name, then an emoji-free alias. Only possible once
/// the walk is over, because the name that shadows another may come after it. Left in
/// place, the shadowed `id` could come FIRST in the document and capture the fragment,
/// which would make the artefact disagree with the preview.
fn settle_named_positions(blocks: &mut [Block], slugger: &crate::anchors::HeadingSlugger) {
    let mut kept = HashSet::new();
    keep_first_anchors(blocks, slugger, &mut kept);
    drop_shadowed_aliases(blocks, slugger, &kept);
}

fn keep_first_anchors(
    blocks: &mut [Block],
    slugger: &crate::anchors::HeadingSlugger,
    kept: &mut HashSet<String>,
) {
    for block in blocks {
        match block {
            Block::Heading { inlines, .. } | Block::Paragraph(inlines) => {
                keep_first_inline_anchors(inlines, slugger, kept);
            }
            Block::BlockQuote(inner) => keep_first_anchors(inner, slugger, kept),
            Block::Disclosure { summary, body, .. } => {
                keep_first_inline_anchors(summary, slugger, kept);
                keep_first_anchors(body, slugger, kept);
            }
            Block::List { items, .. } => {
                for item in items {
                    keep_first_anchors(&mut item.blocks, slugger, kept);
                }
            }
            Block::Table { head, rows, .. } => {
                for cell in head.iter_mut().chain(rows.iter_mut().flatten()) {
                    keep_first_inline_anchors(cell, slugger, kept);
                }
            }
            Block::CodeBlock { .. } | Block::Rule | Block::Comment { .. } => {}
        }
    }
}

fn keep_first_inline_anchors(
    inlines: &mut Vec<Inline>,
    slugger: &crate::anchors::HeadingSlugger,
    kept: &mut HashSet<String>,
) {
    inlines.retain_mut(|inline| {
        if let Some(nested) = inline.nested_mut() {
            keep_first_inline_anchors(nested, slugger, kept);
        }
        match inline {
            Inline::Anchor(name) => !slugger.issued(name) && kept.insert(name.clone()),
            _ => true,
        }
    });
}

fn drop_shadowed_aliases(
    blocks: &mut [Block],
    slugger: &crate::anchors::HeadingSlugger,
    anchors: &HashSet<String>,
) {
    for block in blocks {
        match block {
            Block::Heading { alias, .. } => {
                if alias
                    .as_deref()
                    .is_some_and(|a| slugger.issued(a) || anchors.contains(a))
                {
                    *alias = None;
                }
            }
            Block::BlockQuote(inner) | Block::Disclosure { body: inner, .. } => {
                drop_shadowed_aliases(inner, slugger, anchors);
            }
            Block::List { items, .. } => {
                for item in items {
                    drop_shadowed_aliases(&mut item.blocks, slugger, anchors);
                }
            }
            Block::Paragraph(_)
            | Block::CodeBlock { .. }
            | Block::Table { .. }
            | Block::Rule
            | Block::Comment { .. } => {}
        }
    }
}

/// Whether a start tag opens a **block**-level construct — the boundary at which an
/// implicit paragraph closes.
///
/// Written as "not one of the inline set" rather than by listing the block set: the
/// inline constructs are few and closed, while the block ones grow with the parser, so
/// a construct pulldown adds later defaults to *block* and closes a paragraph — the
/// safe direction. Getting this backwards is the defect that split a tight list item
/// into one paragraph per token.
/// Whether `tag` opens a BLOCK — the complement of the inline set, which
/// `renderer::segments` owns because the same split decides where a tight fence
/// may span (one definition, two consumers).
pub(crate) fn is_block_start(tag: &Tag<'_>) -> bool {
    !is_inline_tag(tag)
}

/// [`is_block_start`]'s counterpart for an end tag.
fn is_block_end(tag: &TagEnd) -> bool {
    !matches!(
        tag,
        TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Superscript
            | TagEnd::Subscript
            | TagEnd::Link
            | TagEnd::Image
    )
}

#[cfg(test)]
mod tests;

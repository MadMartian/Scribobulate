//! The event walk: pulldown-cmark's stream → the [`ExportDoc`] tree.
//!
//! Display-free. Nesting — a list inside a block quote inside a list — falls out of
//! the two stacks rather than needing a case per combination, which is what makes
//! Document Rendering CAM row 2 (every container context) a property of the shape
//! rather than a checklist walked by hand.

use super::{align_of, heading_level, plain_text};
use super::{Align, Block, ExportDoc, ImageRef, ImageSource, Inline, ListItem, RenderOptions};
use crate::links::{self, ImageResolution};
use crate::renderer::{is_inline_tag, BlockScripts, Script};
use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use std::collections::HashSet;

pub(super) struct Builder<'a> {
    opts: &'a RenderOptions,
    destinations: Destinations,
    /// Completed blocks at each nesting depth, innermost last. Never empty.
    block_stack: Vec<Vec<Block>>,
    /// Open inline containers, innermost last.
    inline_stack: Vec<Vec<Inline>>,
    /// What each open frame closes into, innermost last.
    open: Vec<Open>,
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
    /// Items collected for each open list, innermost last.
    list_items: Vec<Vec<ListItem>>,
    /// A task-list marker seen inside the item currently open, if any.
    pending_task: Vec<Option<bool>>,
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
    disclosures: Vec<crate::renderer::disclosure::DisclosureSpan>,
    /// The document-order cursor over `disclosures`, the SAME type the preview
    /// renderer holds — so the offset cross-check and its diagnostic reach both walks
    /// rather than only the one that happened to be written first.
    disclosure_cursor: crate::renderer::disclosure::SpanCursor,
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
    /// Disclosure tags seen inside the raw-HTML block currently open, applied when
    /// that block ENDS.
    ///
    /// Deferred rather than applied as each `Event::Html` line arrives, because a
    /// `Tag::HtmlBlock` has its own frame on `self.open` for the duration; opening a
    /// disclosure frame on top of it would have the block's own `End` pop the
    /// disclosure instead.
    pending_details: Vec<crate::renderer::disclosure::DetailsTag>,
    has_unembedded_remote: bool,
    /// The block-scope tight-construct table for the document being walked, so a
    /// `~~ … ~~` fence wrapping other inline markup exports struck rather than as
    /// two literal `~~` — Document Rendering CAM row 17 (exports as it renders).
    scripts: BlockScripts,
}

/// The label an UNCLOSED `<details>` renders as an ordinary line, and the index just
/// past the tags that supplied it.
///
/// Scans forward only to the `</summary>` that belongs to this tag — a `<details>` or
/// `</details>` ends the search, so an unclosed block never borrows a sibling's label.
/// With no `<summary>` of its own it takes the same default the preview applies.
fn unclosed_label(
    tags: &[crate::renderer::disclosure::DetailsTag],
    from: usize,
) -> (String, usize) {
    use crate::renderer::disclosure::DetailsTag;
    let mut label = None;
    let mut i = from;
    while i < tags.len() {
        match &tags[i] {
            DetailsTag::SummaryText(text) => label = Some(text.clone()),
            DetailsTag::SummaryClose => {
                i += 1;
                break;
            }
            DetailsTag::SummaryOpen => {}
            DetailsTag::DetailsOpen { .. } | DetailsTag::DetailsClose | DetailsTag::Text { .. } => {
                break
            }
        }
        i += 1;
    }
    (
        label.unwrap_or_else(|| crate::renderer::DEFAULT_SUMMARY_LABEL.to_string()),
        i,
    )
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

/// A construct whose end event closes a frame.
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
    BlockQuote,
    List(Option<u64>),
    Item,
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
    /// An HTML `<details>` whose `</details>` is what closes it. Carries the summary
    /// label and the `open` attribute, both of which arrive at the OPENING tag while
    /// the body arrives as ordinary Markdown events in between.
    Disclosure {
        summary: String,
        open: bool,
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
    ) -> Self {
        Self {
            opts,
            destinations,
            scripts,
            block_stack: vec![Vec::new()],
            inline_stack: Vec::new(),
            open: Vec::new(),
            rendered: 0,
            content_evs: Vec::new(),
            slugger: crate::anchors::HeadingSlugger::default(),
            title: None,
            table: None,
            in_table_head: false,
            list_items: Vec::new(),
            pending_task: Vec::new(),
            code: None,
            picture_open: false,
            picture_taken: false,
            pending_declared: None,
            disclosures,
            disclosure_cursor: crate::renderer::disclosure::SpanCursor::default(),
            event_src: 0..0,
            in_html_block: false,
            html_acc: String::new(),
            pending_details: Vec::new(),
            has_unembedded_remote: false,
        }
    }

    pub(super) fn finish(mut self) -> ExportDoc {
        // Pulldown wraps top-level content in a paragraph, so this is normally a no-op
        // — but a document that ends mid-frame must not silently lose its last run.
        self.flush_implicit();
        let mut blocks = self.block_stack.pop().unwrap_or_default();
        settle_named_positions(&mut blocks, &self.slugger);
        ExportDoc {
            title: self.title.take(),
            blocks,
            annotations: Vec::new(),
            has_unembedded_remote_images: self.has_unembedded_remote,
            content_evs: self.content_evs,
        }
    }

    fn push_block(&mut self, block: Block) {
        if let Some(top) = self.block_stack.last_mut() {
            top.push(block);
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
                if let Some(top) = self.pending_task.last_mut() {
                    *top = Some(checked);
                }
            }
            // Raw HTML is DROPPED, exactly as the preview drops it — except the image
            // elements the one allowlist names. Not escaped (that would put text on
            // the page the preview never showed) and never passed through (that would
            // put an untrusted document's markup into a file the reader is about to
            // send). TDD 25.4.
            Event::Html(h) => {
                if self.in_html_block {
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
            // A delimiter is source, not content: it owns no rendered char, so it
            // must not advance the counter `Inline::Text::span` and the claim
            // mapper both count in.
            if seg.marker {
                continue;
            }
            let text = seg.text(t);
            if text.is_empty() {
                continue;
            }
            let start = self.rendered;
            self.rendered += text.chars().count() as i32;
            let run = Inline::Text {
                text: text.to_string(),
                span: (start, self.rendered),
            };
            self.push_inline(match seg.script {
                Script::None => run,
                Script::Superscript => Inline::Superscript(vec![run]),
                Script::Subscript => Inline::Subscript(vec![run]),
                Script::Strikethrough => Inline::Strikethrough(vec![run]),
                Script::Highlight => Inline::Highlight(vec![run]),
            });
        }
        self.content_evs
            .push((src.start, src.end, before, self.rendered));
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
            Tag::BlockQuote(_) => {
                self.block_stack.push(Vec::new());
                self.open.push(Open::BlockQuote);
            }
            Tag::List(start) => {
                self.open.push(Open::List(start));
                self.list_items.push(Vec::new());
            }
            Tag::Item => {
                self.block_stack.push(Vec::new());
                self.open.push(Open::Item);
                // One slot per open item: a nested item opening must not clear the
                // marker its parent already read.
                self.pending_task.push(None);
            }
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
        }
        // A raw-HTML block's tags are complete only now, and its own frame is off the
        // stack as of the pop below — so the disclosure frames it opens or closes are
        // applied after that, where they nest against the document's blocks rather
        // than against the block that spelled them.
        let details = (tag == TagEnd::HtmlBlock).then(|| {
            // The block's tags are complete only NOW, so this is where it is scanned.
            self.in_html_block = false;
            let html = std::mem::take(&mut self.html_acc);
            self.html_block(&html);
            (
                self.event_src.start,
                std::mem::take(&mut self.pending_details),
            )
        });
        let popped = self.open.pop();
        if let Some((block_start, details)) = details {
            self.apply_details(block_start, details);
        }
        let Some(open) = popped else { return };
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
            Open::BlockQuote => {
                let inner = self.block_stack.pop().unwrap_or_default();
                self.push_block(Block::BlockQuote(inner));
            }
            // Opened and closed by `apply_details`, from the raw-HTML tags that
            // delimit it, never by a `TagEnd` — so reaching here means a Markdown
            // construct closed while a disclosure frame was on top, which the
            // interleaving above prevents. Closed rather than dropped: losing the
            // body would be silent.
            Open::Disclosure { summary, open } => self.close_disclosure(summary, open),
            Open::List(start) => {
                let items = self.list_items.pop().unwrap_or_default();
                self.push_block(Block::List { start, items });
            }
            Open::Item => {
                let blocks = self.block_stack.pop().unwrap_or_default();
                let task = self.pending_task.pop().flatten();
                if let Some(items) = self.list_items.last_mut() {
                    items.push(ListItem { task, blocks });
                }
            }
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

    /// Apply the disclosure tags a raw-HTML block carried.
    ///
    /// Only a block the pre-scan says is CLOSED opens a frame. An unclosed
    /// `<details>` groups nothing: its label becomes an ordinary paragraph and the
    /// content after it stays where it was, which is the same recovery the preview
    /// applies (rubric 2.26d) — and the reason the two agree is that they read the
    /// same pre-scan rather than each guessing.
    fn apply_details(
        &mut self,
        block_start: usize,
        tags: Vec<crate::renderer::disclosure::DetailsTag>,
    ) {
        use crate::renderer::disclosure::DetailsTag;
        let mut i = 0;
        while i < tags.len() {
            let tag = tags[i].clone();
            i += 1;
            match tag {
                DetailsTag::DetailsOpen { open, .. } => {
                    let closed = self
                        .disclosure_cursor
                        .opening_is_closed(&self.disclosures, block_start);
                    if !closed {
                        // **The label is authored content and survives; only the
                        // grouping is refused** — the same recovery the preview
                        // applies (`renderer::start`, rubric 2.26d). Dropping the
                        // whole construct lost the reader's own words from the
                        // artefact while the pane still showed them (F-AP-B-203).
                        //
                        // Read ahead for it rather than waiting for `SummaryText`:
                        // there is no frame for that arm to write onto, and the
                        // consumed tags must not then also reach it.
                        let (label, next) = unclosed_label(&tags, i);
                        i = next;
                        self.flush_implicit();
                        let start = self.rendered;
                        self.rendered += label.chars().count() as i32;
                        self.push_block(Block::Paragraph(vec![Inline::Text {
                            text: label,
                            span: (start, self.rendered),
                        }]));
                        continue;
                    }
                    self.flush_implicit();
                    self.block_stack.push(Vec::new());
                    self.open.push(Open::Disclosure {
                        summary: String::new(),
                        open,
                    });
                }
                // The label arrives inside the same raw-HTML block as the tag that
                // opened the frame, so it is written onto the frame already on the
                // stack rather than carried in a second pending slot.
                // F-SPEC-002: an allowlisted block's literal text reached the preview
                // and no exported artefact — the construct half-taught in exactly the
                // way Document Rendering CAM row 17 warns about. It arrives here in
                // document order, so it lands in the frame it belongs to.
                DetailsTag::Text { text, .. } => {
                    let start = self.rendered;
                    self.rendered += text.chars().count() as i32;
                    self.flush_implicit();
                    self.push_block(Block::Paragraph(vec![Inline::Text {
                        text,
                        span: (start, self.rendered),
                    }]));
                }
                DetailsTag::SummaryText(text) => {
                    if let Some(Open::Disclosure { summary, .. }) = self.open.last_mut() {
                        *summary = text;
                    }
                }
                DetailsTag::DetailsClose => {
                    if matches!(self.open.last(), Some(Open::Disclosure { .. })) {
                        self.flush_implicit();
                        let frame = self.open.pop();
                        if let Some(Open::Disclosure { summary, open }) = frame {
                            self.close_disclosure(summary, open);
                        }
                    }
                }
                // The summary's delimiters carry nothing this sink needs; its text
                // arrives as `SummaryText` above.
                DetailsTag::SummaryOpen | DetailsTag::SummaryClose => {}
            }
        }
    }

    /// Pop a disclosure's collected body and emit the block.
    fn close_disclosure(&mut self, summary: String, open: bool) {
        let body = self.block_stack.pop().unwrap_or_default();
        let span = (self.rendered, self.rendered);
        let summary = if summary.is_empty() {
            crate::renderer::DEFAULT_SUMMARY_LABEL.to_string()
        } else {
            summary
        };
        self.push_block(Block::Disclosure {
            // A zero-width span at the current position: the label lives inside raw
            // HTML, so no annotation can cover it and no claim is ever mapped onto it.
            // A span it cannot be asked about beats a fabricated extent the claim
            // mapper might land inside.
            summary: vec![Inline::Text {
                text: summary,
                span,
            }],
            open,
            body,
        });
    }

    /// A whole raw-HTML BLOCK: images and disclosures both.
    fn html_block(&mut self, html: &str) {
        // The SAME scanner the preview reads, never a second tag walk — the permitted
        // set is a security posture with one owner, and a construct taught to the
        // renderer alone is silently absent from every artefact (Document Rendering
        // CAM row 17, which is the defect this arm closes).
        self.pending_details
            .extend(crate::renderer::disclosure::scan_disclosure_tags(html));
        self.inline_html(html);
    }

    /// One INLINE raw-HTML tag: images only. See the `Event::InlineHtml` arm.
    fn inline_html(&mut self, html: &str) {
        for name in crate::anchors::scan_named_anchors(html) {
            self.push_inline(Inline::Anchor(name));
        }
        for tag in crate::renderer::scan_image_tags(html) {
            match tag {
                // The declared size belongs to the SLOT, as in the preview: inside a
                // `<picture>` whose winner was already pushed from a `<source>`, it is
                // applied to that image; otherwise the next candidate takes it.
                crate::renderer::ImgTag::Declared(size) => {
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
                crate::renderer::ImgTag::PictureOpen => {
                    self.picture_open = true;
                    self.picture_taken = false;
                }
                crate::renderer::ImgTag::PictureClose => {
                    self.picture_open = false;
                    self.picture_taken = false;
                }
                crate::renderer::ImgTag::Candidate(src) => {
                    // Inside a `<picture>` the first candidate that resolves wins and
                    // the rest are its fallbacks; outside one, every candidate is its
                    // own independent image — nothing links them (ScrAP-147).
                    if self.picture_open && self.picture_taken {
                        continue;
                    }
                    let mut image = self.resolve(&src, String::new(), None);
                    image.declared = self.pending_declared.take();
                    let usable = !matches!(image.source, ImageSource::Missing(_));
                    if self.picture_open {
                        if !usable {
                            continue;
                        }
                        self.picture_taken = true;
                    }
                    self.push_inline(Inline::Image(image));
                }
            }
        }
    }

    /// How many constructs are open.
    pub(super) fn depth(&self) -> usize {
        self.open.len()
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
            // proxy rule, which POLICY routes through `imagefetch` alone — and the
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
            Block::CodeBlock { .. } | Block::Rule => {}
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
            Block::Paragraph(_) | Block::CodeBlock { .. } | Block::Table { .. } | Block::Rule => {}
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
fn is_block_start(tag: &Tag<'_>) -> bool {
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

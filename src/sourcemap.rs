//! Character-precise copy-as-Markdown for the preview pane (TDD 2.8).
//! A **pure**, unit-tested resolver over a buffer-annotated construct
//! tree built in the render loop, where the *real* preview buffer offsets are
//! known (they cannot be re-derived from source alone — the renderer strips
//! syntax and synthesises content, GTK4Rs/AP-5).
//!
//! # The one rule (the uniform resolver model)
//!
//! Reconstruct source for a buffer selection `[a, b)` by walking the tree. For a
//! construct with **content** buffer-range `[c0, c1)`:
//! - **Leaves** (literal text runs) contribute source **character-precise**,
//!   never any delimiter bytes.
//! - **Constructs** emit `open_delim + inner + close_delim` **iff** a boundary is
//!   crossed (`a < c0 || b > c1`); otherwise just `inner`.
//! - Delimiters are **always reconstructed whole from source**, so output is
//!   always balanced (the artificial completion of constraint C falls out).
//! - A **whole-buffer** selection returns the entire source (= Copy Document,
//!   constraint B) — handled in [`resolve`].
//!
//! A, B, C and D (the operator's copy constraints) are facets of this single rule.
//!
//! # Staleness safety
//!
//! The [`SourceMap`] is a **pure function of the rendered source**, rebuilt
//! wholesale in the same pass that fills the preview buffer
//! (`preview::build_render_products`). It is never incrementally mutated to track
//! edits, so buffer and tree are always mutually consistent — the same contract
//! the existing `waypoint_map` honours (the source map is purely additive to it).

use crate::limits;
use crate::renderer::{BlockScripts, Script, Seg};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

/// Marks a child anchor as DECORATION — it stands for no source, so no source map node
/// claims its `U+FFFC` and copy is right to omit it. Read by [`debug_verify`]'s
/// unclaimed-character check.
const DECORATION_ANCHOR: crate::saferizer::qdata_key::QdataKey<bool> =
    crate::saferizer::qdata_key::QdataKey::new("scrib-decoration-anchor");

/// Mark `anchor` as standing for no source (ScrAP-346). The mark rides on the anchor
/// OBJECT, which is what the check reaches through the buffer — never an offset
/// recorded at render time, which a splice re-bases.
pub(crate) fn mark_decoration_anchor(anchor: &gtk::TextChildAnchor) {
    DECORATION_ANCHOR.set(anchor, true);
}

/// Whether `anchor` was marked by [`mark_decoration_anchor`].
#[cfg(debug_assertions)]
fn is_decoration_anchor(anchor: &gtk::TextChildAnchor) -> bool {
    DECORATION_ANCHOR.get(anchor).unwrap_or(false)
}

/// The Markdown constructs the copy resolver distinguishes. Table/cell internals
/// are deliberately absent — a table is [`opaque`](Node::Opaque) and its inner
/// events are skipped wholesale.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Construct {
    Emphasis,
    Strong,
    Link,
    Heading,
    Paragraph,
    BlockQuote,
    List,
    Item,
    CodeBlock,
    Table,
    Image,
}

/// One render event, classified for the source map and carrying the two facts only
/// the live render knows: the **buffer** char range it produced and its
/// **source** byte range.
#[derive(Clone, Debug)]
pub(crate) enum RawKind {
    Start(Construct),
    End(Construct),
    /// A literal text run — the *rendered* (post-`scan_scripts`, un-escaped) text.
    Text(String),
    /// An inline code span — the *rendered* code text (backticks stripped).
    Code(String),
    /// A soft/hard line break (one buffer `\n`).
    Break,
    /// An opaque single unit that owns buffer glyphs but no reconstructable
    /// interior: a horizontal rule, a task-list checkbox.
    Atomic,
}

/// A half-open buffer char range, `[start, end)`.
///
/// A named pair rather than `(i32, i32)`, and the reason is one shape in particular:
/// this module composes spans by taking one span's START and another's END, at three
/// sites that cross a construct's opening event with its closing one. Positionally
/// that reads `(start.buf.0, end.buf.1)`, its transposition `(start.buf.1, end.buf.0)`
/// compiles, both are `(i32, i32)`, and the result is a silently inverted range — the
/// exact hazard POLICY § Code style's "destructure tuples by name" rule names.
///
/// Naming the fields alone would not have closed it, because both fields are `i32` and
/// a swap still type-checks. So the compositions are METHODS with directional names
/// ([`Self::through`], [`Self::between`]) and the call sites do not touch a field at
/// all; there is no longer an expression there to get backwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BufSpan {
    pub start: i32,
    pub end: i32,
}

impl BufSpan {
    pub(crate) const fn new(start: i32, end: i32) -> Self {
        Self { start, end }
    }

    /// The span reaching from this one's start THROUGH `other`'s end — a construct's
    /// full extent, from its opening event to its closing one.
    pub(crate) const fn through(self, other: Self) -> Self {
        Self {
            start: self.start,
            end: other.end,
        }
    }

    /// The span BETWEEN the two: from this one's end to `other`'s start — a
    /// construct's content, with both delimiters excluded.
    pub(crate) const fn between(self, other: Self) -> Self {
        Self {
            start: self.end,
            end: other.start,
        }
    }

    /// The range as `usize`s, for slicing. `None` if it is inverted or negative,
    /// which a caller must treat as "no text" rather than panicking.
    ///
    /// Gated to match its only caller, `debug_verify`, which is `debug_assertions`-only —
    /// otherwise a release build warns it is dead. `test` is in the condition so the
    /// function and its unit tests survive `cargo test --release`, where
    /// `debug_assertions` is off.
    #[cfg(any(debug_assertions, test))]
    pub(crate) fn as_usize(self) -> Option<std::ops::Range<usize>> {
        let start = usize::try_from(self.start).ok()?;
        let end = usize::try_from(self.end).ok()?;
        (start <= end).then_some(start..end)
    }
}

/// A classified render event with its live buffer + source coordinates.
#[derive(Clone, Debug)]
pub(crate) struct RawEv {
    /// Buffer char range `[before, after)` the event's processing produced.
    pub buf: BufSpan,
    /// Source byte range of the event (from pulldown's offset iterator).
    pub src: Range<usize>,
    pub kind: RawKind,
}

/// Classify a pulldown event for the source map, or `None` to ignore it (events
/// that produce no buffer text in this renderer, or table-internal structure
/// that an opaque `Table` skips). The caller pairs this with the live buffer
/// range and source range to build a [`RawEv`].
pub(crate) fn classify(ev: &Event) -> Option<RawKind> {
    Some(match ev {
        // ── events that carry reconstructable interior ────────────────────────
        Event::Start(tag) => RawKind::Start(construct_of_tag(tag)?),
        Event::Text(t) => RawKind::Text(t.to_string()),
        Event::Code(t) => RawKind::Code(t.to_string()),
        Event::SoftBreak | Event::HardBreak => RawKind::Break,

        // ── opaque: owns buffer glyphs, no reconstructable interior ───────────
        Event::Rule | Event::TaskListMarker(_) => RawKind::Atomic,

        // A raw-HTML BLOCK is inserted by the renderer at its END event, which is
        // also the only event whose source range spans the whole block (MEASURED:
        // `Start(HtmlBlock)` and `End(HtmlBlock)` both report the block's range,
        // and the per-line `Html` events report one line each). So the End event is
        // where the buffer content and the source it came from coincide, and it is
        // the one that earns the node. `preview::build` divides that node among the
        // disclosures the block holds (`renderer::disclosure::HtmlClaim`).
        Event::End(TagEnd::HtmlBlock) => RawKind::Atomic,
        Event::End(end) => RawKind::End(construct_of_tagend(*end)?),

        // A single-line raw-HTML construct is not a CommonMark HTML block, so its
        // tags arrive as separate InlineHtml events and the renderer inserts at
        // each one (ScrAP-147).
        Event::InlineHtml(_) => RawKind::Atomic,

        // ── events that deliberately earn no node ─────────────────────────────
        // Each of these is a DECISION, written out rather than swallowed by a `_`
        // arm. That is the whole point of this match being exhaustive: a
        // pulldown-cmark upgrade that adds a variant must fail to compile here, so
        // nobody can add a construct that puts glyphs in the buffer and silently
        // acquires no copy node — which is exactly how raw HTML came to have none.

        // Accumulated per line inside a `Tag::HtmlBlock` and inserted at the block's
        // End (above). These events change no buffer text, so a node here would be
        // empty and would claim source the End event already claims.
        Event::Html(_) => return None,

        // Never emitted: `renderer::md_options()` does not enable the math or
        // footnote extensions, and TDD 2.25 requires that the parser be asked only
        // for extensions the renderer handles — an enabled-but-unhandled extension
        // is DROPPED rather than degraded (ScrAP-78). If one of these ever appears
        // here, that contract has broken upstream of this function.
        Event::InlineMath(_) | Event::DisplayMath(_) | Event::FootnoteReference(_) => return None,
    })
}

/// The `Tag`/`TagEnd` correspondence, declared ONCE and expanded into both directions.
///
/// These two functions are mirrors, and they used to be mirrors by comment: a construct
/// reconstructable on one side and not the other is a branch that opens and never
/// closes, and nothing but a reader could catch it. Declaring the pairs together makes
/// the mirror structural — a `Construct` cannot be given a `Tag` arm without a `TagEnd`
/// arm, because they are written as one row.
///
/// **Exhaustiveness is preserved and matters.** Neither expansion has a `_` arm, so a
/// `pulldown-cmark` upgrade that adds a variant fails to COMPILE rather than silently
/// copying as nothing — the failure mode `cargo xtask lint-references` check 15 exists to
/// catch, and which `classify` shipped for as long as `<picture>` had existed.
macro_rules! tag_constructs {
    (
        mapped { $( $construct:ident => ($tag:pat, $end:pat) ),+ $(,)? }
        unmapped { $( $(#[$why:meta])* ($utag:pat, $uend:pat) ),+ $(,)? }
    ) => {
        fn construct_of_tag(tag: &Tag) -> Option<Construct> {
            Some(match tag {
                $( $tag => Construct::$construct, )+
                $( $utag => return None, )+
            })
        }

        fn construct_of_tagend(end: TagEnd) -> Option<Construct> {
            Some(match end {
                $( $end => Construct::$construct, )+
                $( $uend => return None, )+
            })
        }
    };
}

tag_constructs! {
    mapped {
        Emphasis   => (Tag::Emphasis,       TagEnd::Emphasis),
        Strong     => (Tag::Strong,         TagEnd::Strong),
        Link       => (Tag::Link { .. },    TagEnd::Link),
        Heading    => (Tag::Heading { .. }, TagEnd::Heading(_)),
        Paragraph  => (Tag::Paragraph,      TagEnd::Paragraph),
        BlockQuote => (Tag::BlockQuote(_),  TagEnd::BlockQuote(_)),
        List       => (Tag::List(_),        TagEnd::List(_)),
        Item       => (Tag::Item,           TagEnd::Item),
        CodeBlock  => (Tag::CodeBlock(_),   TagEnd::CodeBlock),
        Table      => (Tag::Table(_),       TagEnd::Table),
        Image      => (Tag::Image { .. },   TagEnd::Image),
    }

    // ── deliberately not independently reconstructable ────────────────────────
    // Written out rather than swallowed by a `_` arm (lint check 15): a construct
    // that reaches the buffer without a deliberate row here is one that copies as
    // nothing.
    unmapped {
        // Table structure. A cell's CONTENT is reconstructed through its own
        // per-cell source map (`preview::build`'s cell capture), so the structural tags
        // own no buffer range of their own to map.
        (
            Tag::TableHead | Tag::TableRow | Tag::TableCell,
            TagEnd::TableHead | TagEnd::TableRow | TagEnd::TableCell
        ),

        // A raw-HTML block owns buffer glyphs, but they are claimed at its END event,
        // where the source range spans the whole block — see `classify`, which
        // intercepts `TagEnd::HtmlBlock` before this function is reached. That is why
        // the row is `None` on both sides rather than asymmetric.
        (Tag::HtmlBlock, TagEnd::HtmlBlock),

        // The tight constructs this crate scans itself: pulldown never emits them
        // (they are disabled in `md_options`) and they reach the renderer as plain
        // `Text` for `renderer::scan_script_spans` to segment (ScrAP-66).
        (
            Tag::Strikethrough | Tag::Superscript | Tag::Subscript,
            TagEnd::Strikethrough | TagEnd::Superscript | TagEnd::Subscript
        ),

        // Never emitted: `md_options()` does not enable footnotes, definition lists or
        // metadata blocks, and TDD 2.25 requires the parser be asked only for
        // extensions the renderer handles (ScrAP-78).
        (
            Tag::FootnoteDefinition(_)
                | Tag::DefinitionList
                | Tag::DefinitionListTitle
                | Tag::DefinitionListDefinition
                | Tag::MetadataBlock(_),
            TagEnd::FootnoteDefinition
                | TagEnd::DefinitionList
                | TagEnd::DefinitionListTitle
                | TagEnd::DefinitionListDefinition
                | TagEnd::MetadataBlock(_)
        ),
    }
}

// ── the tree ──────────────────────────────────────────────────────────────────

// `PartialEq` for the splice's differential oracle, which compares a spliced pane's
// whole map set against a full re-render's: a Debug-string comparison is not usable
// here, because `BlockScripts` holds a `HashMap` whose Debug order varies per run.
#[derive(Clone, Debug, PartialEq)]
enum Node {
    /// A literal run. `src` is the *content* source (no delimiters); when
    /// `one_to_one`, buffer chars align 1:1 with `src`'s chars and a partial
    /// selection is interpolated char-precisely. When not (escapes, entities,
    /// smart-punctuation, super/sub runs that aren't 1:1), any overlap copies the
    /// whole run source — the atomicity guarantee (no half-token).
    Leaf {
        buf: BufSpan,
        src: Range<usize>,
        one_to_one: bool,
    },
    /// An opaque construct (an image or a table, plus any construct whose
    /// reconstruction could not be proven — see [`code_block_node`]): any buffer
    /// overlap copies its whole source.
    Opaque { buf: BufSpan, src: Range<usize> },
    /// A paired/leading-marker construct reconstructed from source delimiters,
    /// or a delimiter-free container (document root, list, paragraph).
    Branch {
        /// Content buffer range `[c0, c1)`.
        buf: BufSpan,
        /// Source range of the open delimiter (empty for a container).
        open: Range<usize>,
        /// Source range of the close delimiter (empty for a container).
        close: Range<usize>,
        /// How those two delimiters behave — see [`BranchKind`].
        kind: BranchKind,
        children: Vec<Node>,
    },
}

/// What a [`Node::Branch`]'s `open`/`close` delimiters *are*, which is what
/// decides when they are emitted and whether the construct may be split.
///
/// **Always set from the `Construct` kind at build time, never inferred from the
/// delimiter byte ranges**: a paragraph can have a non-empty source `close`
/// (trailing bytes past its last child), so a delimiter-emptiness heuristic
/// flagged it inline and copy/annotate engulfed whole paragraphs (ScrAP-97).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BranchKind {
    /// A delimiter-free container: the document root, a list, a paragraph. Its
    /// `close` is a line terminator, not a delimiter, so it is emitted only when
    /// the selection crosses out the *bottom*; its inter-sibling gaps are ordinary
    /// content.
    Container,
    /// A **leading-marker block** (heading, blockquote, list item): its per-line
    /// markers (`> `, the list continuation indent, …) live in the inter-sibling
    /// source gaps and must be **suppressed** when the selection stays *within* the
    /// block (constraint A — exclude the block's own markers) but **emitted** when
    /// it crosses out. That gate runs over the whole subtree. Its `close` is a line
    /// terminator, as `Container`'s is.
    LineMarker,
    /// A **paired inline construct** whose content is read verbatim or whose
    /// delimiters collide with CriticMarkup's — an inline code span, a
    /// `^sup^`/`~~s~~`/`==m==` script marker: two halves of a delimiter that must
    /// never be separated, and nothing may be written between them.
    Paired,
    /// A **paired inline construct over ordinary inline text** — emphasis, strong,
    /// a link's text. Its delimiters must never be separated either, but a span
    /// lying wholly inside its content splits nothing, so [`wrap_span`] enters it
    /// rather than taking it whole (TDD 17.18).
    Enterable,
    /// A **fenced code block**: paired exactly like `Paired`, plus one rule of its
    /// own — a closing fence only closes the block when it *begins a line*, so a
    /// selection that stops mid-line takes a newline before the fence.
    Fence,
}

impl BranchKind {
    /// Whether the delimiters are a matched pair that must never be split. Two
    /// consequences, both of "the pair is indivisible": [`resolve_node`]
    /// reconstructs the `close` on *any* crossing (so a copy out of the construct
    /// is balanced, 2.8b), and [`wrap_span`] takes the construct WHOLE when the
    /// selection crosses it, or touches it at all unless it is `Enterable` (so a
    /// `{==…==}` annotation never lands between a `**`, a `` ` `` or a
    /// ```` ``` ```` and its partner).
    fn paired(self) -> bool {
        matches!(
            self,
            BranchKind::Paired | BranchKind::Enterable | BranchKind::Fence
        )
    }

    /// Whether the construct's markers live in its inter-sibling gaps and are
    /// gated on it being crossed.
    fn line_marker(self) -> bool {
        matches!(self, BranchKind::LineMarker)
    }
}

impl Node {
    fn buf(&self) -> BufSpan {
        match self {
            Node::Leaf { buf, .. } | Node::Opaque { buf, .. } | Node::Branch { buf, .. } => *buf,
        }
    }

    /// The node's full source range (delimiters included), used by a parent to
    /// splice inter-sibling source (block separators, list-item newlines).
    fn src(&self) -> Range<usize> {
        self.src_start()..self.src_end()
    }

    /// Where the node's source begins: its own `open` delimiter, or — a delimiter-free
    /// container's case — wherever its first child begins.
    ///
    /// Split from [`Node::src_end`] on purpose. Asking a child for its whole range just to
    /// read one end of it makes every level of a delimiter-free chain (a list holding an
    /// item holding a list …) compute BOTH ends, so the cost doubles per level of nesting:
    /// a 30-deep list took minutes to render. Each end follows one path, so the cost is the
    /// depth.
    fn src_start(&self) -> usize {
        htmlmark::work::charge(1);
        match self {
            Node::Leaf { src, .. } | Node::Opaque { src, .. } => src.start,
            Node::Branch { open, children, .. } => {
                if open.start != open.end {
                    open.start
                } else {
                    children.first().map_or(open.start, Node::src_start)
                }
            }
        }
    }

    /// Where the node's source ends; the mirror of [`Node::src_start`].
    fn src_end(&self) -> usize {
        htmlmark::work::charge(1);
        match self {
            Node::Leaf { src, .. } | Node::Opaque { src, .. } => src.end,
            Node::Branch {
                close, children, ..
            } => {
                if close.start != close.end {
                    close.end
                } else {
                    children.last().map_or(close.end, Node::src_end)
                }
            }
        }
    }
}

/// A buffer-annotated construct tree for one render, plus the buffer's total char
/// count (for the whole-document = Copy Document special case).
///
/// [`Default`] is an EMPTY tree over an empty document — a legitimate value (a render of
/// nothing produces one), and it exists so `RenderData` can be composed from its default
/// rather than assembled field by field in two places (F-DRY-A-004).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SourceMap {
    root: Node,
    char_count: i32,
    /// The tight constructs of the document this map was built from.
    ///
    /// Held rather than re-scanned because [`wrap_span`] must widen an annotation
    /// to a WHOLE construct, and a fence that spans several events is not one node
    /// of the tree below — it is two half-delimited branches with the nested markup
    /// between them, so the tree alone cannot answer "what is the whole of this".
    scripts: std::rc::Rc<BlockScripts>,
    /// Source byte ranges a copy leaves out: what a suggested edit would remove, which is
    /// on the page struck through but not part of the text as it would read once accepted
    /// (TDD 17.77). Sorted, non-overlapping.
    omit: Vec<Range<usize>>,
}

impl Default for SourceMap {
    /// The tree of an empty document: no nodes, no characters, no tight constructs.
    ///
    /// Hand-written rather than derived because [`Node`] carries no meaningful default —
    /// the root is a `Branch` over nothing, which is what a walk of an empty event
    /// stream produces, and a derived `Default` would have to invent one.
    fn default() -> Self {
        Self {
            root: Node::Branch {
                buf: BufSpan::new(0, 0),
                open: 0..0,
                close: 0..0,
                kind: BranchKind::Container,
                children: Vec::new(),
            },
            char_count: 0,
            scripts: std::rc::Rc::new(BlockScripts::default()),
            omit: Vec::new(),
        }
    }
}

// ── building ──────────────────────────────────────────────────────────────────

impl SourceMap {
    /// Leave `ranges` (source bytes) out of every copy resolved through this map.
    pub(crate) fn omit(&mut self, mut ranges: Vec<Range<usize>>) {
        ranges.retain(|r| r.start < r.end);
        ranges.sort_by_key(|r| r.start);
        self.omit = ranges;
    }

    /// The buffer char count this map was built against.
    ///
    /// Exposed for the one release-safe invariant the fold splice can afford: a spliced
    /// buffer whose length disagrees with the map about to be installed over it is a
    /// desync, and every offset below the splice is then wrong. See
    /// `preview::splice::splice`.
    pub(crate) fn char_count(&self) -> i32 {
        self.char_count
    }
}

/// Add `ev` to the stream [`build`] reads. `hidden` says a collapsed body kept its
/// content off the page, which only a container's two ends can still arrive from.
///
/// A container opened and closed with nothing recorded between the two is taken out
/// again: all of it is inside the body, whose source the disclosure's own node holds,
/// and a second node over the same bytes would copy them twice.
pub(crate) fn record(evs: &mut Vec<RawEv>, ev: RawEv, hidden: bool) {
    let closes_unseen = hidden
        && matches!(
            (&ev.kind, evs.last().map(|last| &last.kind)),
            (RawKind::End(end), Some(RawKind::Start(start))) if start == end
        );
    if closes_unseen {
        evs.pop();
    } else {
        evs.push(ev);
    }
}

/// Build the source map from the classified render-event stream. `char_count` is
/// the finished buffer's char count. Pure: no GTK, fully unit-testable.
pub(crate) fn build(
    md: &str,
    evs: &[RawEv],
    char_count: i32,
    scripts: &std::rc::Rc<BlockScripts>,
) -> SourceMap {
    let mut b = Builder {
        md,
        evs,
        i: 0,
        depth: 0,
        scripts,
    };
    let children = b.children(None);
    let root = Node::Branch {
        buf: BufSpan::new(0, char_count),
        open: 0..0,
        close: md.len()..md.len(),
        kind: BranchKind::Container,
        children,
    };
    SourceMap {
        root,
        char_count,
        scripts: std::rc::Rc::clone(scripts),
        omit: Vec::new(),
    }
}

/// Report a source map drift: **fatal under test, loud everywhere else.**
///
/// QA round 3, P-9. `debug_verify`'s assertions are driven by DOCUMENT content,
/// so in a debug build of the application they turn a malformed or merely
/// unanticipated document into a process abort. That is not theoretical — the
/// regression test titled *"live crash on a doc with tables"* in
/// `sourcemap/tests.rs` exists because it happened.
///
/// The check itself is valuable and stays: it is what catches drift between the
/// renderer's insertions and the offset capture, and losing it would cost more
/// than it saves. What changes is who pays for a failure. Under `cfg(test)` the
/// assertion is hard, so every existing test keeps exactly the protection it
/// had — including the mutation-tested drift regressions. Running the debug
/// application, the same condition is logged at error level and the document
/// still opens, because a copy that is imprecise in one leaf is a far better
/// outcome for the person holding unsaved work than an abort.
#[cfg(debug_assertions)]
macro_rules! drift {
    ($left:expr, $right:expr, $($msg:tt)+) => {
        if $left != $right {
            if cfg!(test) {
                panic!("source map {}: {:?} != {:?}", format_args!($($msg)+), $left, $right);
            } else {
                log::error!(
                    "sourcemap drift — {}: {:?} != {:?}. Copy may be imprecise here; \
                     this is a renderer/sourcemap consistency bug, please report it.",
                    format_args!($($msg)+),
                    $left,
                    $right
                );
            }
        }
    };
}

/// Debug-only structural check (copy-as-Markdown build-time consistency guard):
/// every 1:1 leaf's source slice must EQUAL the buffer text it claims to cover,
/// catching drift between the renderer's insertions and the offset capture.
/// `buffer_chars` is the finished preview buffer as a char slice — it MUST be the
/// buffer's *slice* (anchored children as one U+FFFC each), not its *text* (which
/// omits anchors), so its indices match `char_count`/iter offsets.
///
/// Failures are reported through [`drift!`] — fatal under test, logged in a
/// running debug build. See that macro for why.
#[cfg(debug_assertions)]
pub(crate) fn debug_verify(
    tree: &SourceMap,
    md: &str,
    buffer_chars: &[char],
    buf: Option<&gtk::TextBuffer>,
) {
    fn walk(node: &Node, md: &str, chars: &[char]) {
        match node {
            Node::Leaf {
                buf,
                src,
                one_to_one,
            } if *one_to_one => {
                // `as_usize` rather than a pair of `max(0)` casts: an inverted span
                // clamps to a BACKWARDS range, which `get` answers `None` to anyway —
                // but silently, so the two failures look alike at the call site.
                let slice: String = buf
                    .as_usize()
                    .and_then(|range| chars.get(range))
                    .map(|c| c.iter().collect())
                    .unwrap_or_default();
                drift!(
                    sl(md, src.clone()),
                    slice.as_str(),
                    "1:1 leaf source/buffer drift at buffer {buf:?}"
                );
            }
            Node::Branch { children, .. } => {
                for c in children {
                    walk(c, md, chars);
                }
            }
            _ => {}
        }
    }
    // ANCHOR COVERAGE — the guard that the old "root miscovers buffer" check only
    // appeared to be. That check compared `tree.root.buf()` against
    // `(0, tree.char_count)`, but the root is CONSTRUCTED as `(0, char_count)` in
    // `build`, so the two sides were the same expression and it could never fail. It
    // read as a whole-buffer coverage assertion and asserted nothing, which is how a
    // raw-HTML anchor came to sit in the buffer with no node covering it for as long
    // as `<picture>` has existed.
    //
    // The real invariant is narrower than "the tree tiles the buffer", because it
    // does NOT: the renderer inserts block separators that no parser event claims,
    // and gaps of that kind are normal and correct. What must never happen is an
    // ANCHORED CHILD with no node — every `U+FFFC` owns a widget whose source must be
    // reconstructable, so an unclaimed one silently omits its construct from copied
    // source rather than failing loudly.
    let mut claimed = vec![false; buffer_chars.len()];
    fn mark(node: &Node, claimed: &mut [bool]) {
        match node {
            Node::Leaf { buf, .. } | Node::Opaque { buf, .. } => {
                let (lo, hi) = (
                    buf.start.max(0) as usize,
                    (buf.end.max(0) as usize).min(claimed.len()),
                );
                for c in claimed.iter_mut().take(hi).skip(lo) {
                    *c = true;
                }
            }
            Node::Branch { children, .. } => {
                for c in children {
                    mark(c, claimed);
                }
            }
        }
    }
    mark(&tree.root, &mut claimed);
    // **Not every `U+FFFC` is an anchored child.** This check assumed one, and that
    // stopped being true when themed decoration began entering the buffer as a Pango
    // SHAPE (`renderer::emit::insert_heading_marker`): `insert_paintable` leaves the
    // same object-replacement character but owns no `GtkTextChildAnchor`.
    //
    // The two need opposite verdicts. An anchored child with no node silently omits its
    // construct from copied source — the bug below. A decoration paintable stands for no
    // source at all, so copy omitting it is CORRECT, and reporting it is a false alarm
    // that trains a reader to ignore a real one.
    //
    // Discriminated by asking the BUFFER whether the position carries a child anchor,
    // never by a list of offsets: the splice route re-bases a region render into the
    // document, so any offset recorded during that render is in the wrong coordinate
    // space by the time this runs. `None` (the unit tests, which have no buffer) keeps
    // the original behaviour of treating every `U+FFFC` as an anchored child.
    //
    // An anchor can stand for no source too: an ANIMATED heading marker is an anchored
    // widget rather than a paintable (`renderer::emit::insert_heading_marker`), so its
    // anchor carries a decoration mark and gets the paintable's verdict.
    use gtk::prelude::TextBufferExt;
    let is_decoration = |i: usize| {
        buf.is_some_and(|b| {
            i32::try_from(i)
                .ok()
                .is_some_and(|off| match b.iter_at_offset(off).child_anchor() {
                    None => true,
                    Some(anchor) => is_decoration_anchor(&anchor),
                })
        })
    };
    for (i, ch) in buffer_chars.iter().enumerate() {
        if *ch == '\u{FFFC}' && !claimed.get(i).copied().unwrap_or(false) && !is_decoration(i) {
            drift!(
                "claimed",
                "unclaimed",
                "anchored child at buffer offset {i} has no source map node — its \
                 construct would be silently omitted from copied source"
            );
        }
    }
    walk(&tree.root, md, buffer_chars);
}

struct Builder<'a> {
    md: &'a str,
    evs: &'a [RawEv],
    i: usize,
    /// Current construct-nesting depth, bounded by [`limits::MAX_NEST_DEPTH`].
    ///
    /// `construct` recurses once per level and the event stream's depth is
    /// attacker-controlled — `pulldown_cmark` is iterative and will happily hand
    /// us 20 000 levels from a 20 KB file, so without this counter a ~1.1 KiB
    /// document of nested `>` overflows the stack and **aborts the process**
    /// (measured; see [`limits::MAX_NEST_DEPTH`]). A stack overflow is not a
    /// catchable panic, so this has to be prevented rather than handled.
    depth: usize,
    /// The document's tight constructs, so this map's nodes agree byte-for-byte
    /// with the runs the renderer actually inserted.
    scripts: &'a std::rc::Rc<BlockScripts>,
}

impl Builder<'_> {
    /// Consume events until `End(stop)` (or end of stream when `stop` is `None`,
    /// for the document root), returning the child nodes in order.
    fn children(&mut self, stop: Option<Construct>) -> Vec<Node> {
        let mut out = Vec::new();
        while self.i < self.evs.len() {
            let ev = &self.evs[self.i];
            match &ev.kind {
                RawKind::End(c) => {
                    self.i += 1;
                    if Some(*c) == stop {
                        return out;
                    }
                    // A stray End (should not happen with well-formed input).
                }
                RawKind::Start(c) => {
                    let c = *c;
                    self.depth += 1;
                    let node = self.construct(c, out.last().map_or(0, Node::src_end));
                    self.depth -= 1;
                    if let Some(node) = node {
                        out.push(node);
                    }
                }
                RawKind::Text(t) => {
                    let (buf, src, t) = (ev.buf, ev.src.clone(), t.clone());
                    let segs = self.scripts.segments(src.start, &t);
                    self.i += 1;
                    out.extend(text_nodes(self.md, buf, src, &t, &segs));
                }
                RawKind::Code(t) => {
                    let node = code_node(self.md, ev.buf, ev.src.clone(), t);
                    self.i += 1;
                    out.push(node);
                }
                RawKind::Break => {
                    self.i += 1;
                    out.push(break_leaf(ev.buf, ev.src.clone()));
                }
                RawKind::Atomic => {
                    let node = Node::Opaque {
                        buf: ev.buf,
                        src: ev.src.clone(),
                    };
                    self.i += 1;
                    out.push(node);
                }
            }
        }
        out
    }

    /// Build the node for the construct whose `Start` is at `self.i`.
    ///
    /// **Depth-bounded.** Past [`limits::MAX_NEST_DEPTH`] the construct is
    /// recorded as one opaque node instead of being recursed into: copy still
    /// reproduces its whole source, it is simply not char-precise *inside*. That
    /// is a real (if invisible) loss of fidelity, accepted because the
    /// alternative is a process abort — and because a document nested that deep
    /// was not written by a person. Degrading is deliberate rather than
    /// erroring: refusing to render a document because one construct is deeply
    /// nested would be a worse answer than rendering it with coarser copy.
    ///
    /// `floor` is where the source already claimed ahead of this construct ends. A
    /// collapsed section's node holds its source through `</details>`, which can lie
    /// inside a container that starts in the hidden body or ends before the tag does;
    /// the container claims none of those bytes a second time.
    fn construct(&mut self, c: Construct, floor: usize) -> Option<Node> {
        let start = self.evs[self.i].clone();
        self.i += 1;

        if is_opaque(c) || self.depth >= limits::MAX_NEST_DEPTH {
            let end = self.skip_to_end(c);
            // (start.before, end.after): spans exactly the construct's glyphs
            // while excluding a following block's separator; a preceding block
            // separator is harmlessly absorbed (overlap-detection only —
            // inter-sibling source is spliced from ranges, not buffer gaps).
            let buf = start.buf.through(end.buf);
            let src = start.src.start..end.src.end;
            return Some(Node::Opaque { buf, src });
        }

        // A code block owns buffer glyphs its interior events never produced (the
        // renderer buffers the whole body and flushes it at `End`), so it cannot
        // use the generic path below — see [`Builder::code_block`].
        if c == Construct::CodeBlock {
            return Some(self.code_block(&start));
        }

        // Char-precise construct: recurse, capturing the matching End for the
        // content buffer range.
        let mut children = Vec::new();
        let mut end_ev = start.clone();
        while self.i < self.evs.len() {
            let ev = &self.evs[self.i];
            match &ev.kind {
                RawKind::End(cc) if *cc == c => {
                    end_ev = ev.clone();
                    self.i += 1;
                    break;
                }
                RawKind::Start(cc) => {
                    let cc = *cc;
                    self.depth += 1;
                    let floor = children.last().map_or(floor, Node::src_end);
                    let node = self.construct(cc, floor);
                    self.depth -= 1;
                    if let Some(node) = node {
                        children.push(node);
                    }
                }
                RawKind::Text(t) => {
                    let (buf, src, t) = (ev.buf, ev.src.clone(), t.clone());
                    let segs = self.scripts.segments(src.start, &t);
                    self.i += 1;
                    children.extend(text_nodes(self.md, buf, src, &t, &segs));
                }
                RawKind::Code(t) => {
                    let node = code_node(self.md, ev.buf, ev.src.clone(), t);
                    self.i += 1;
                    children.push(node);
                }
                RawKind::Break => {
                    self.i += 1;
                    children.push(break_leaf(ev.buf, ev.src.clone()));
                }
                RawKind::Atomic => {
                    children.push(Node::Opaque {
                        buf: ev.buf,
                        src: ev.src.clone(),
                    });
                    self.i += 1;
                }
                RawKind::End(_) => {
                    self.i += 1; // stray End
                }
            }
        }

        // A task's box is drawn in the gutter, so it is markup ahead of the item's text as
        // `- ` is, and not a piece of that text. An item that is nothing but its box keeps it.
        let has_box = matches!(children.first(), Some(Node::Opaque { buf, src })
            if buf.start == buf.end && self.md[src.clone()].starts_with('['));
        if c == Construct::Item && has_box && children.len() > 1 {
            children.remove(0);
        }

        // Content buffer range: after the Start's processing (block separators,
        // markers land before this) up to before the End's processing (a
        // heading's trailing newline lands after this).
        let content_buf = start.buf.between(end_ev.buf);
        let full = start.src.start.max(floor)..end_ev.src.end.max(floor);

        // A construct with no interior (rare/degenerate) falls back to opaque.
        let Some(content_src) = children_span(&children) else {
            return Some(Node::Opaque {
                buf: content_buf,
                src: full,
            });
        };

        // A content span can lie outside the construct's own: a task's box is ahead of
        // the paragraph that holds it, and a collapsed section's node reaches past the
        // item its `<details>` was written in. The closing delimiter is empty there
        // rather than inverted, and so is an opening one the floor pushed past.
        let mut open = full.start..content_src.start.min(full.end);
        if floor > start.src.start {
            open.end = open.end.max(open.start);
        }
        let close = content_src.end.max(full.start)..full.end.max(content_src.end);
        Some(Node::Branch {
            buf: content_buf,
            open,
            close,
            kind: match c {
                // Leading-marker blocks whose per-line markers must be gap-gated.
                Construct::Heading | Construct::BlockQuote | Construct::Item => {
                    BranchKind::LineMarker
                }
                Construct::Emphasis | Construct::Strong | Construct::Link => BranchKind::Enterable,
                _ => BranchKind::Container,
            },
            children,
        })
    }

    /// Skip a nested-aware run of events up to and including the matching
    /// `End(c)`, returning that End event. Depth-counts `c` so a construct that
    /// nests itself (lists, list items, blockquotes) closes correctly.
    fn skip_to_end(&mut self, c: Construct) -> RawEv {
        let mut depth = 1usize;
        while self.i < self.evs.len() {
            let ev = self.evs[self.i].clone();
            self.i += 1;
            match &ev.kind {
                RawKind::Start(cc) if *cc == c => depth += 1,
                RawKind::End(cc) if *cc == c => {
                    depth -= 1;
                    if depth == 0 {
                        return ev;
                    }
                }
                _ => {}
            }
        }
        // Malformed stream: synthesize a zero-width End at the stream tail.
        self.evs.last().cloned().unwrap_or(RawEv {
            buf: BufSpan::new(0, 0),
            src: 0..0,
            kind: RawKind::End(c),
        })
    }

    /// Build the node for the code block whose `Start` event is `start` and whose
    /// events begin at `self.i`; consumes through the matching `End`.
    ///
    /// **Why this construct needs its own builder.** Every other construct's
    /// interior events insert their own glyphs, so each carries a live buffer
    /// range. A code block's do not: the renderer *accumulates* the body and
    /// flushes it in one syntect-highlighted insertion at `TagEnd::CodeBlock`
    /// (`renderer::emit::insert_code_block`), so every interior `Text` event has a
    /// ZERO-WIDTH captured range and the whole block's glyphs are attributed to the
    /// `End` event. Nothing is missing — the interior events still carry their
    /// exact *source* ranges — but the buffer side has to be re-derived by laying
    /// those runs out across the flush's range, which is what this does. Treating
    /// the block as [`Node::Opaque`] instead (which it was) is what made a partial
    /// selection inside a code block copy the ENTIRE fenced block (ScrAP-255).
    ///
    /// **It proves the layout before trusting it.** The buffer text is the
    /// accumulated body with trailing blank lines trimmed and exactly one `\n` per
    /// line, so it can differ in length from the concatenated source runs (trailing
    /// blank lines, or a syntect highlight that yielded no tokens). Unless the
    /// reconstruction accounts for exactly the flushed chars, the block degrades to
    /// the opaque node it used to be — coarse copy, never wrong copy.
    fn code_block(&mut self, start: &RawEv) -> Node {
        let mut texts: Vec<(Range<usize>, String)> = Vec::new();
        // Anything other than Text inside a code block is unmodelled by the
        // renderer's accumulate-and-flush path; refuse to guess where its glyphs
        // came from and keep the whole block opaque.
        let mut interior_ok = true;
        let mut end_ev: Option<RawEv> = None;
        while self.i < self.evs.len() {
            let ev = self.evs[self.i].clone();
            self.i += 1;
            match &ev.kind {
                RawKind::End(Construct::CodeBlock) => {
                    end_ev = Some(ev);
                    break;
                }
                RawKind::Text(t) => texts.push((ev.src.clone(), t.clone())),
                _ => interior_ok = false,
            }
        }
        let end = end_ev.unwrap_or_else(|| {
            // Malformed stream: same tail fallback as `skip_to_end`.
            self.evs.last().cloned().unwrap_or(RawEv {
                buf: BufSpan::new(0, 0),
                src: 0..0,
                kind: RawKind::End(Construct::CodeBlock),
            })
        });
        code_block_node(self.md, start, &end, &texts, interior_ok)
    }
}

/// The pure half of [`Builder::code_block`]: lay the interior source runs out
/// across the buffer range the `End` event flushed, or degrade to one opaque node.
fn code_block_node(
    md: &str,
    start: &RawEv,
    end: &RawEv,
    texts: &[(Range<usize>, String)],
    interior_ok: bool,
) -> Node {
    let full = start.src.start..end.src.end;
    // The fallback keeps the pre-ScrAP-255 node exactly: whole source on any
    // overlap, over the same buffer span the opaque path used.
    let opaque = || Node::Opaque {
        buf: start.buf.through(end.buf),
        src: full.clone(),
    };
    if !interior_ok || texts.is_empty() {
        return opaque();
    }
    // The flush's own buffer range IS the block's content range: the fences are
    // never buffer text, so [b0, b1) holds body glyphs and nothing else. Taking it
    // from `End` (not `start.buf.start`) keeps the preceding block separator OUTSIDE
    // the content, so a selection reaching in from the blank line above reads as a
    // boundary crossing and gets the fences reconstructed.
    let (b0, b1) = (end.buf.start, end.buf.end);
    let concat: String = texts.iter().map(|(_, t)| t.as_str()).collect();
    // Mirrors `insert_code_block`: `text.trim_end_matches('\n')`, then one `\n` per
    // split line — i.e. the body with its trailing blank lines collapsed to one
    // terminator.
    let flushed = format!("{}\n", concat.trim_end_matches('\n'));
    if flushed.chars().count() as i32 != b1 - b0 {
        return opaque();
    }
    let mut children: Vec<Node> = Vec::new();
    let mut cb = b0;
    for (src, t) in texts {
        let n = t.chars().count() as i32;
        let hi = (cb + n).min(b1);
        children.push(Node::Leaf {
            buf: BufSpan::new(cb, hi),
            src: src.clone(),
            // 1:1 only when the buffer kept every char of the run AND the source
            // says the same thing. An indented or quoted block's per-line prefix
            // belongs to the inter-run GAP, not to the run, so each line still
            // matches; a trailing-blank-line run does not, and copies whole.
            one_to_one: hi - cb == n && sl(md, src.clone()) == t,
        });
        cb = hi;
    }
    let Some(content_src) = children_span(&children) else {
        return opaque();
    };
    Node::Branch {
        buf: BufSpan::new(b0, b1),
        open: full.start..content_src.start.min(full.end),
        close: content_src.end.max(full.start)..full.end,
        // The two fences are a matched pair: never split by an annotation, always
        // reconstructed together when a copy crosses out of the block.
        kind: BranchKind::Fence,
        children,
    }
}

/// Constructs always copied opaquely (whole source on any overlap): an image or a
/// table owns buffer glyphs with no reconstructable interior — one `U+FFFC` anchor
/// standing for a whole widget, whose text is not in this buffer at all.
/// Blockquotes AND list items — including nested and loose items — are instead
/// char-precise (leading-marker gap-gated; markers live out of the buffer in the
/// gutter, GTK4Rs/AP-95), so they recurse rather than skip. A **code block** is
/// char-precise too, but by a path of its own ([`Builder::code_block`]): its
/// interior IS in the buffer, just flushed in one go at its `End` event.
fn is_opaque(c: Construct) -> bool {
    matches!(c, Construct::Image | Construct::Table)
}

/// The source span covered by a node's children (their full source ranges).
fn children_span(children: &[Node]) -> Option<Range<usize>> {
    let start = children.first()?.src_start();
    let end = children.iter().map(Node::src_end).max()?;
    Some(start..end)
}

/// A line break's leaf: its one rendered char (a soft break's space, a hard break's
/// newline — TDD 2.20) stands for the whole break source, so it is never 1:1 and any
/// overlap copies that source whole, line ending and any trailing spaces or backslash
/// included. A break's glyph is not its source even when both are one char (an LF
/// soft break's `\n` under a space), so `debug_verify` must not compare them; keying
/// 1:1 on the char count made that depend on the document's line endings (1:1 under
/// LF, not under CRLF) and pushed a soft-break exception into the guard, which then
/// misread a CRLF code block's own one-byte `\n` leaves.
fn break_leaf(buf: BufSpan, src: Range<usize>) -> Node {
    Node::Leaf {
        buf,
        src,
        one_to_one: false,
    }
}

/// Build the node(s) for a `Text` event, re-splitting it with `scan_scripts` so
/// tight strikethrough / super / subscript reconstruct char-precisely (their
/// markers are stripped by the renderer, so they are *not* pulldown events).
///
/// A Text event contributes *several* sibling nodes. When the run contains
/// escapes/entities (its rendered text, with the scan markers reinstated, does
/// not equal the source), it degrades to one opaque leaf — the atomicity
/// guarantee.
///
/// **Iterative on purpose, and the reason is a measurement rather than a
/// suspicion.** The leading-escape peel below used to recurse once per escape,
/// which made its stack depth a function of how pulldown-cmark chooses to split
/// a Text run at escapes — the seventh recursion in this crate, and the one that
/// [`crate::limits::MAX_NEST_DEPTH`] does *not* bound, because it is driven by an
/// event's contents rather than by the built tree (QA round 3, R3).
///
/// So it was measured, both ways, rather than argued about:
///
/// * **The recursion was never deep.** A document of 100 000 consecutive `\*`
///   escapes builds fine under the *recursive* version — pulldown splits the
///   Text run at every escape, so each call peeled exactly one and re-entered on
///   a remainder that had none. Instrumenting the loop below confirms it from
///   the other side: across the whole test suite and that 100 000-escape
///   document, it never iterates more than once.
/// * **Which is precisely why the shape had to change rather than be capped.**
///   The old depth bound was not a property of this code, it was a property of
///   an upstream crate's tokenisation that nothing here pins and no test would
///   notice changing. Peeling in a loop removes the dependency instead of
///   bounding it: there is no depth left to be wrong about, so no cap is needed
///   and none can be outgrown.
///
/// Note for whoever mutation-tests this: restoring the recursion **does not fail
/// any test**, and that is the honest finding, not a gap. No input reachable
/// today drives it deep, so a "deep escapes do not overflow" test would pass on
/// both versions — `GEP-1`'s shape, an assertion that cannot fail. The change is
/// justified by removing an unowned assumption, not by a defect it fixes.
fn text_nodes(
    md: &str,
    buf: BufSpan,
    src: Range<usize>,
    rendered: &str,
    segs: &[Seg],
) -> Vec<Node> {
    // CommonMark backslash-escape: pulldown splits the Text run AT an escape and
    // drops the `\` from every token's range (it belongs to no event — ScrAP-73), so
    // an escaped character begins this run with its escaping backslash sitting
    // just before `src.start`. Peel that first char into an ATOMIC `\x` leaf (its
    // source absorbs the backslash, its buffer stays one glyph) so a selection
    // confined to the bare escaped char copies the backslash too (`\*`, not `*`),
    // while the remainder of the run stays char-precise. The absorbed backslash
    // was the inter-sibling gap byte, so the parent no longer splices it — no
    // double-count. Guard on rendered==source for the first char so we never peel
    // an entity (`&amp;` ≠ `&`, handled whole below).
    //
    // The loop peels EVERY leading escape, exactly as the old recursion did by
    // re-entering on the remainder — same nodes, same order, bounded stack.
    let mut nodes: Vec<Node> = Vec::new();
    let mut buf = buf;
    let mut src = src;
    let mut rendered = rendered;
    let mut peeled = 0usize;
    while let Some(ch) = rendered.chars().next() {
        let clen = ch.len_utf8();
        if !escaped_at(md, src.start) || sl(md, src.start..src.start + clen) != ch.to_string() {
            break;
        }
        // Never peel into a construct. A delimiter and its content are one node
        // below and their offsets are relative to the WHOLE run, so peeling a
        // prefix out from under them would misalign every segment after it — and
        // an escape that lands inside a construct is not a leading escape anyway.
        if !at_plain_offset(segs, peeled) {
            break;
        }
        nodes.push(Node::Leaf {
            buf: BufSpan::new(buf.start, buf.start + 1),
            src: (src.start - 1)..(src.start + clen),
            one_to_one: false, // atomic: any overlap copies the whole `\x`
        });
        buf = BufSpan::new(buf.start + 1, buf.end);
        src = (src.start + clen)..src.end;
        rendered = &rendered[clen..];
        peeled += clen;
    }
    nodes.extend(text_nodes_unescaped(
        md,
        buf,
        src,
        rendered,
        &rebase(segs, peeled),
    ));
    nodes
}

/// Whether byte `at` of the un-peeled run sits in a plain, undecorated segment.
fn at_plain_offset(segs: &[Seg], at: usize) -> bool {
    segs.iter()
        .find(|s| s.range.contains(&at))
        .is_none_or(|s| !s.marker && s.script == Script::None)
}

/// The segments of a run whose first `peeled` bytes have been taken off, rebased
/// onto the remainder. Empty leftovers are dropped, so the result still partitions
/// what is left.
fn rebase(segs: &[Seg], peeled: usize) -> Vec<Seg> {
    if peeled == 0 {
        return segs.to_vec();
    }
    segs.iter()
        .filter(|s| s.range.end > peeled)
        .map(|s| Seg {
            range: s.range.start.max(peeled) - peeled..s.range.end - peeled,
            script: s.script,
            marker: s.marker,
        })
        .collect()
}

/// The remainder of [`text_nodes`] once any leading escapes have been peeled:
/// one node per segment of the run.
///
/// A construct's delimiters become a `Paired` branch around its content, so a
/// selection crossing out of `~~struck~~` reconstructs both halves (2.8b). When a
/// fence WRAPS other inline markup its two halves land in different events, and
/// each event then carries only the half it owns — an opener with an empty
/// `close`, or a closer with an empty `open`, with the nested markup's own nodes
/// sitting between them as ordinary siblings of the paragraph. That is what makes
/// a cross-event fence expressible in a tree at all, and `renderer::segments`
/// refuses any fence for which it would not be (an interleaved one, or one whose
/// delimiter shares its event with no content).
fn text_nodes_unescaped(
    md: &str,
    buf: BufSpan,
    src: Range<usize>,
    rendered: &str,
    segs: &[Seg],
) -> Vec<Node> {
    // The segments partition the run, so their concatenation IS `rendered`; if
    // that is not byte-identical to the source it came from, an escape or an
    // entity intervened and the whole run is atomic — the no-half-token guarantee.
    if rendered != sl(md, src.clone()) {
        return vec![Node::Opaque { buf, src }];
    }

    let mut out = Vec::new();
    let mut sb = src.start; // source cursor
    let mut cb = buf.start; // buffer cursor
    let mut i = 0;
    while i < segs.len() {
        let seg = &segs[i];
        // A plain run: its own leaf, char-precise.
        if !seg.marker && seg.script == Script::None {
            let text = seg.text(rendered);
            let chars = text.chars().count() as i32;
            out.push(Node::Leaf {
                buf: BufSpan::new(cb, cb + chars),
                src: sb..sb + text.len(),
                one_to_one: true,
            });
            sb += text.len();
            cb += chars;
            i += 1;
            continue;
        }
        // Otherwise a construct: an optional opening delimiter, its content, and
        // an optional closing delimiter — whichever of the three this event holds.
        let mut open = sb..sb;
        if seg.marker {
            let len = seg.text(rendered).len();
            open = sb..sb + len;
            sb += len;
            i += 1;
        }
        let Some(content) = segs.get(i).filter(|s| !s.marker) else {
            // Refused by `renderer::segments`, so unreachable — but a delimiter
            // with no content would otherwise silently drop source bytes.
            continue;
        };
        let text = content.text(rendered);
        let chars = text.chars().count() as i32;
        let content_src = sb..sb + text.len();
        let child_buf = BufSpan::new(cb, cb + chars);
        sb = content_src.end;
        cb += chars;
        i += 1;
        let mut close = content_src.end..content_src.end;
        if let Some(m) = segs.get(i).filter(|s| s.marker) {
            let len = m.text(rendered).len();
            close = sb..sb + len;
            sb += len;
            i += 1;
        }
        let child = Node::Leaf {
            buf: child_buf,
            src: content_src,
            one_to_one: true,
        };
        out.push(Node::Branch {
            buf: child_buf,
            open,
            close,
            kind: BranchKind::Paired, // script marker (^sup^/~sub~/~~strike~~/==mark==)
            children: vec![child],
        });
    }
    out
}

/// Build the node for an inline `Code` span. Reconstructs the backtick fence
/// from source when the content aligns 1:1; degrades to opaque otherwise (e.g. a
/// CommonMark one-space strip, doubled fences).
fn code_node(md: &str, buf: BufSpan, src: Range<usize>, rendered: &str) -> Node {
    let s = sl(md, src.clone());
    let ticks = s.bytes().take_while(|&c| c == b'`').count();
    if ticks > 0 && s.len() >= 2 * ticks {
        let content = src.start + ticks..src.end - ticks;
        if sl(md, content.clone()) == rendered
            && rendered.chars().count() as i32 == buf.end - buf.start
        {
            let child = Node::Leaf {
                buf,
                src: content.clone(),
                one_to_one: true,
            };
            return Node::Branch {
                buf,
                open: src.start..src.start + ticks,
                close: src.end - ticks..src.end,
                kind: BranchKind::Paired, // inline code span — whole, so backticks never split
                children: vec![child],
            };
        }
    }
    Node::Opaque { buf, src }
}

/// Whether the source character at byte `pos` is CommonMark backslash-escaped —
/// i.e. it is immediately preceded by an ODD run of `\`. The final backslash of
/// an odd run escapes the next char (each earlier `\\` pair is a literal
/// backslash), so `\*` is escaped but `\\*` (an escaped backslash then a literal
/// `*`) is not. Used to fold a dropped escaping backslash back onto its char.
fn escaped_at(md: &str, pos: usize) -> bool {
    let bytes = md.as_bytes();
    let mut run = 0usize;
    while pos > run && bytes[pos - 1 - run] == b'\\' {
        run += 1;
    }
    run % 2 == 1
}

// ── resolving ─────────────────────────────────────────────────────────────────

/// Translate a preview buffer selection `[a, b)` (char offsets) into the
/// Markdown source it should copy, per the uniform boundary rule.
pub(crate) fn resolve(tree: &SourceMap, md: &str, a: i32, b: i32) -> String {
    // Whole-buffer selection = Copy Document (constraint B): return all source,
    // exactly (guarantees byte-identical leading/trailing source).
    let src = Kept::new(md, &tree.omit);
    if a <= 0 && b >= tree.char_count {
        return src.slice(0..md.len()).into_owned();
    }
    resolve_node(&src, &tree.root, a, b, true)
}

/// Resolve a selection within a single table cell's source map (`a`/`b` are char
/// offsets into the cell label's plain text). Unlike [`resolve`] there is no
/// whole-buffer = Copy-Document special case — a cell has no "whole document", so
/// a whole-cell selection reconstructs the cell's own Markdown (with delimiters).
pub(crate) fn resolve_cell(tree: &SourceMap, md: &str, a: i32, b: i32) -> String {
    resolve_node(&Kept::new(md, &tree.omit), &tree.root, a, b, true)
}

/// The source a copy reads: `md` with the ranges a copy leaves out cut from every slice
/// of it. Offsets stay those of `md` — the cut happens as each slice is taken — so the
/// tree's ranges and the buffer's character counts still line up.
struct Kept<'a> {
    md: &'a str,
    omit: &'a [Range<usize>],
}

impl<'a> Kept<'a> {
    fn new(md: &'a str, omit: &'a [Range<usize>]) -> Self {
        Self { md, omit }
    }

    /// `md[r]` with every omitted byte left out; borrowed when nothing in it is.
    fn slice(&self, r: Range<usize>) -> std::borrow::Cow<'a, str> {
        let whole = sl(self.md, r.clone());
        if !self.omit.iter().any(|o| o.start < r.end && r.start < o.end) {
            return std::borrow::Cow::Borrowed(whole);
        }
        let mut out = String::with_capacity(whole.len());
        let mut at = r.start;
        for o in self
            .omit
            .iter()
            .filter(|o| o.start < r.end && r.start < o.end)
        {
            out.push_str(sl(self.md, at..o.start.max(at)));
            at = at.max(o.end);
        }
        out.push_str(sl(self.md, at.min(r.end)..r.end));
        std::borrow::Cow::Owned(out)
    }
}

/// The number of rendered (plain-text) characters a classified cell event
/// contributes to its table-cell label — the offset basis a per-cell source map is
/// built on (the label's plain text, which `label.selection_bounds()` indexes).
/// `Text`, `Code` and a line break add characters; construct wrappers add none.
pub(crate) fn cell_width(scripts: &BlockScripts, src_start: usize, kind: &RawKind) -> i32 {
    match kind {
        // Segmented, not counted raw: a tight construct's delimiters are stripped
        // by the renderer, so counting them here would push every later offset in
        // the cell one or two characters to the right.
        RawKind::Text(t) => scripts
            .segments(src_start, t)
            .iter()
            .filter(|seg| !seg.marker)
            .map(|seg| seg.text(t).chars().count() as i32)
            .sum(),
        RawKind::Code(t) => t.chars().count() as i32,
        RawKind::Break => 1,
        _ => 0,
    }
}

/// The CLEANED-source byte span to WRAP for an annotation over buffer selection
/// `[a, b)` (the CriticMarkup cleaned↔original mapping). Unlike [`resolve`] (which reconstructs balanced
/// copy *text* and CLIPS inline content), this returns the OUTER source range: an
/// emphasis/strong/link the selection crosses, and an atomic code span or tight
/// construct it touches at all, is included WHOLE, so wrapping the range in
/// `{==…==}` can never split its `**`/`*`/`` ` ``/`[]()` delimiters; a selection
/// lying wholly inside an emphasis/strong/link's content stays inside it. Block containers
/// (paragraph/list/heading) are recursed into, contributing only their touched
/// content. `None` when the selection overlaps nothing.
pub(crate) fn wrap_span(tree: &SourceMap, md: &str, a: i32, b: i32) -> Option<Range<usize>> {
    let span = wrap_span_node(md, &tree.root, a, b)?;
    Some(widen_to_constructs(&tree.scripts, span))
}

/// The CLEANED-source byte span a preview buffer selection `[a, b)` STANDS FOR, as
/// tightly as the render allows — Focus Here in Editor (TDD 9.41).
///
/// The precise sibling of [`wrap_span`]. That one widens to whole constructs so a
/// `{==…==}` can never split a delimiter; this one is for SHOWING the reader the same
/// text in the other pane, so a selection inside a bold word maps to those letters,
/// not to the `**…**` around them. A non-1:1 run (an escape, an entity) and an opaque
/// construct (table, image) still map whole: their interior has no character map.
/// `None` when the selection overlaps no text-bearing node — the caller falls back to
/// [`wrap_span`].
pub(crate) fn select_span(tree: &SourceMap, md: &str, a: i32, b: i32) -> Option<Range<usize>> {
    let (a, b) = (a.min(b), a.max(b));
    select_span_node(md, &tree.root, a, b).or_else(|| wrap_span(tree, md, a, b))
}

fn select_span_node(md: &str, node: &Node, a: i32, b: i32) -> Option<Range<usize>> {
    let BufSpan { start: c0, end: c1 } = node.buf();
    if a.max(c0) >= b.min(c1) {
        return None;
    }
    match node {
        Node::Leaf { .. } | Node::Opaque { .. } => wrap_span_node(md, node, a, b),
        Node::Branch { children, .. } => children
            .iter()
            .filter_map(|c| select_span_node(md, c, a, b))
            .reduce(|l, r| l.start.min(r.start)..l.end.max(r.end)),
    }
}

/// The preview buffer char span that CLEANED-source byte range `[s, e)` renders as —
/// Focus Here in Preview (TDD 9.41). The inverse of [`select_span`].
///
/// Every text-bearing node the range touches contributes: a 1:1 run the characters
/// the range covers, anything else (a non-1:1 run, a table, an image) its whole
/// buffer extent. Source that renders as nothing — a `## ` marker, a `**` alone —
/// touches no node; when the whole range is like that the answer is `None`, and the
/// caller places the caret at the nearest waypoint instead.
pub(crate) fn buffer_span(tree: &SourceMap, md: &str, s: usize, e: usize) -> Option<BufSpan> {
    let (s, e) = (s.min(e), s.max(e));
    buffer_span_node(md, &tree.root, s, e)
}

fn buffer_span_node(md: &str, node: &Node, s: usize, e: usize) -> Option<BufSpan> {
    let union = |l: BufSpan, r: BufSpan| BufSpan::new(l.start.min(r.start), l.end.max(r.end));
    match node {
        Node::Leaf {
            buf,
            src,
            one_to_one,
        } => {
            let (lo, hi) = (s.max(src.start), e.min(src.end));
            if lo >= hi {
                return None;
            }
            if !*one_to_one {
                return Some(*buf);
            }
            let content = sl(md, src.clone());
            // Chars of the run wholly before byte `at` (`ceil` false), or started before
            // it (`ceil` true). A partly covered character stays IN the span: the start
            // rounds down and the end up.
            let count = |at: usize, ceil: bool| -> i32 {
                let rel = at - src.start;
                content
                    .char_indices()
                    .take_while(|&(i, c)| {
                        if ceil {
                            i < rel
                        } else {
                            i + c.len_utf8() <= rel
                        }
                    })
                    .count() as i32
            };
            Some(BufSpan::new(
                buf.start + count(lo, false),
                (buf.start + count(hi, true)).min(buf.end),
            ))
        }
        Node::Opaque { buf, src } => (s.max(src.start) < e.min(src.end)).then_some(*buf),
        Node::Branch { children, .. } => children
            .iter()
            .filter_map(|c| buffer_span_node(md, c, s, e))
            .reduce(union),
    }
}

/// Grow `span` until it contains every tight construct it touches, whole.
///
/// The tree above cannot do this on its own for a fence that WRAPS other inline
/// markup: pulldown splits it across events, so its two delimiters are separate
/// half-`Paired` branches with the nested markup's nodes between them, and
/// `wrap_span_node` reaches only one of them. Iterated because widening onto one
/// construct can newly touch the next; the construct list is finite and each pass
/// either grows the span or stops.
fn widen_to_constructs(scripts: &BlockScripts, span: Range<usize>) -> Range<usize> {
    let mut cur = span;
    for _ in 0..crate::limits::MAX_NEST_DEPTH {
        let mut next = cur.clone();
        for outer in scripts.outers() {
            if outer.start < next.end && next.start < outer.end {
                next.start = next.start.min(outer.start);
                next.end = next.end.max(outer.end);
            }
        }
        if next == cur {
            break;
        }
        cur = next;
    }
    cur
}

fn wrap_span_node(md: &str, node: &Node, a: i32, b: i32) -> Option<Range<usize>> {
    let BufSpan { start: c0, end: c1 } = node.buf();
    if a.max(c0) >= b.min(c1) {
        return None; // no overlap
    }
    match node {
        Node::Leaf {
            buf,
            src,
            one_to_one,
        } => {
            if *one_to_one {
                // Partial plain run: the selected chars' byte sub-range.
                let content = sl(md, src.clone());
                let s_char = (a.max(c0) - buf.start) as usize;
                let e_char = (b.min(c1) - buf.start) as usize;
                let byte_of = |n: usize| {
                    content
                        .char_indices()
                        .nth(n)
                        .map_or(content.len(), |(i, _)| i)
                };
                Some(src.start + byte_of(s_char)..src.start + byte_of(e_char))
            } else {
                Some(src.clone()) // atomic (code span, …): whole run
            }
        }
        Node::Opaque { src, .. } => Some(src.clone()),
        Node::Branch { kind, children, .. } => {
            // A paired-delimiter construct (emphasis/strong/link, a code span, a
            // fenced code block) the selection CROSSES is included WHOLE so its
            // `**`/`*`/`[]()`/```` ``` ```` never split. One over ordinary text that
            // the selection lies wholly inside is entered instead: a span within its
            // content splits no delimiter, and taking it whole would move an
            // addition past the closer and make a replacement or deletion swallow
            // text the reader never selected (TDD 17.18). A container
            // (paragraph/list) or a leading-marker block (heading/blockquote/item)
            // recurses.
            let inside = *kind == BranchKind::Enterable && c0 <= a && b <= c1;
            if kind.paired() && !inside {
                let s = node.src();
                Some(s.start..s.end)
            } else {
                let (mut lo, mut hi): (Option<usize>, Option<usize>) = (None, None);
                for child in children {
                    if let Some(r) = wrap_span_node(md, child, a, b) {
                        lo = Some(lo.map_or(r.start, |l: usize| l.min(r.start)));
                        hi = Some(hi.map_or(r.end, |h: usize| h.max(r.end)));
                    }
                }
                Some(lo?..hi?)
            }
        }
    }
}

/// An open tag in [`balance_source_span`]'s walk: the whole range to swallow when it
/// is an emphasis, strong or link (`None` for any other tag), and its content so far.
type OpenTag = (Option<Range<usize>>, Option<Range<usize>>);

/// The smallest range covering `acc` (when there is one) and `r`.
fn union(acc: Option<Range<usize>>, r: &Range<usize>) -> Range<usize> {
    acc.map_or(r.clone(), |c| c.start.min(r.start)..c.end.max(r.end))
}

/// The EDITOR-pane sibling of [`wrap_span`]: expand a raw source-byte selection
/// `[sel.start, sel.end)` outward until it cannot SPLIT an inline construct, so
/// wrapping the result in `{==…==}` can never land between a `**`/`*`/`~~`/`` ` ``/
/// `[]()` and its partner. A selection lying wholly inside an emphasis, strong or
/// link text is left inside it (TDD 17.33): it splits nothing there. A code span or
/// a tight construct is still swallowed on any touch — code is read verbatim, and
/// a tight construct's `=`/`~`/`^` delimiters collide with CriticMarkup's own.
///
/// **Why this is not [`wrap_span`].** `wrap_span` resolves a *rendered preview*
/// selection and therefore needs a [`SourceMap`], whose construction routes through
/// `text_nodes` — and that helper is intrinsically about the buffer DIFFERING from
/// the source: it peels an escaped `\x` into a 1-buffer-char / 2-source-char atom
/// (ScrAP-73) and re-splits `~~`/`^`/`~` runs whose markers the renderer stripped
/// (ScrAP-66). The editor pane is the **identity render** (every source char IS a
/// buffer char), so both of those would corrupt a tree built over it — silently, and
/// exactly on the escaped/script text where offsets matter most. Hence the shared
/// *rule* ("an inline construct the selection crosses is included WHOLE; code and
/// tight constructs on any touch") is applied
/// here directly against pulldown's source ranges instead. Keep the two adjacent:
/// if the boundary rule changes, it must change in BOTH.
///
/// Block constructs are deliberately NOT expanded into — a selection inside one
/// paragraph must not swallow the whole paragraph; only *inline* constructs
/// (emphasis/strong/link/image), atomic code spans, and the four this crate
/// tokenises itself balance.
/// Iterated to a fixpoint, since expanding to swallow an inner construct can newly
/// straddle an outer one (`**a [link](u) b**`); nesting depth bounds the loop.
///
/// **Two tokenisers, both consulted.** pulldown-cmark's event stream reports only
/// the constructs pulldown parses. `==highlight==`, `~~strikethrough~~`, `^sup^`
/// and `~sub~` are tokenised by this crate instead (`renderer::scan_script_spans`,
/// ScrAP-66/ScrAP-75) — pulldown has no highlight option at all and its
/// caret/tilde flanking rules never match the tight Pandoc forms — so they arrive
/// here as plain `Text` with no event to match, and a pulldown-only walk sees
/// nothing to balance (ScrAP-195). Hence the second source, below: the block-scope
/// table `renderer::segments` builds, whose whole-construct ranges are what an
/// annotation must swallow entire. It is scanned ONCE, outside the fixpoint loop —
/// a construct's extent does not depend on the selection being balanced against it,
/// and re-deriving it per pass would re-parse the document up to 32 times. Note
/// there is deliberately no `Tag::Strikethrough` arm: `md_options()` does not
/// enable pulldown's strikethrough, so such an event can never be emitted — the
/// table is what covers `~~`.
pub(crate) fn balance_source_span(
    md: &crate::renderer::NormalizedMd<'_>,
    sel: Range<usize>,
) -> Range<usize> {
    // The caller normalises (ScrAP-75) — the one discipline every parse site now
    // shares, `NormalizedMd`'s own doc. Without it a tab-padded GFM table is a
    // *paragraph* here while the reader sees a *table*, and the two disagree about
    // where a cell ends — MEASURED, `| **a\t| b** |`: the paragraph reading swallowed
    // `**a\t| b**` as one Strong span, so annotating a word in the first cell wrapped
    // CriticMarkup across the cell boundary. The substitution is length- and
    // position-preserving, so every range below still indexes the caller's original
    // text; that is what makes normalising upstream safe rather than a coordinate
    // change.
    let text = md.as_str();
    // The tight constructs, whole. Sourced from the block-scope table rather than
    // a per-`Text`-event scan so a fence that WRAPS other inline markup
    // (`~~a **bold** b~~`) is one indivisible extent here too — annotating `bold`
    // must not land `{==…==}` between the fence's halves.
    let outers = BlockScripts::scan(text);
    let mut cur = sel;
    // Nesting is finite; the guard only stops a pathological non-convergence.
    for _ in 0..32 {
        let mut next = cur.clone();
        let swallow = |src: Range<usize>, next: &mut Range<usize>| {
            let overlaps = src.start < next.end && next.start < src.end;
            let contained = src.start >= next.start && src.end <= next.end;
            if overlaps && !contained {
                next.start = next.start.min(src.start);
                next.end = next.end.max(src.end);
            }
        };
        // Every open tag, innermost last: the whole range to swallow when it is an
        // emphasis, strong or link the selection does not lie inside (`None` for
        // any other tag), and its content — the union of every event inside it.
        let mut open: Vec<OpenTag> = Vec::new();
        for (ev, src) in md.parse().into_offset_iter() {
            match &ev {
                Event::Start(tag) => {
                    for (_, content) in &mut open {
                        *content = Some(union(content.take(), &src));
                    }
                    // `into_offset_iter` reports a Start tag's range as the WHOLE
                    // construct (delimiters included), which is exactly the span to
                    // swallow. An image shows no text to select inside: whole.
                    if matches!(tag, Tag::Image { .. }) {
                        swallow(src.clone(), &mut next);
                    }
                    let enterable = matches!(tag, Tag::Emphasis | Tag::Strong | Tag::Link { .. });
                    open.push((enterable.then_some(src), None));
                }
                Event::End(_) => {
                    if let Some((Some(whole), content)) = open.pop() {
                        let inside =
                            content.is_some_and(|c| c.start <= next.start && next.end <= c.end);
                        if !inside {
                            swallow(whole, &mut next);
                        }
                    }
                }
                // A code span is read verbatim: swallowed on any touch.
                Event::Code(_) => {
                    for (_, content) in &mut open {
                        *content = Some(union(content.take(), &src));
                    }
                    swallow(src, &mut next);
                }
                // Every other leaf is content of the tags around it, and has no
                // delimiters of its own to keep whole here (math is landing's).
                Event::Text(_)
                | Event::InlineMath(_)
                | Event::DisplayMath(_)
                | Event::Html(_)
                | Event::InlineHtml(_)
                | Event::FootnoteReference(_)
                | Event::SoftBreak
                | Event::HardBreak
                | Event::Rule
                | Event::TaskListMarker(_) => {
                    for (_, content) in &mut open {
                        *content = Some(union(content.take(), &src));
                    }
                }
            }
        }
        for outer in outers.outers() {
            swallow(outer.clone(), &mut next);
        }
        if next == cur {
            break;
        }
        cur = next;
    }
    cur
}

/// `emit_gaps` controls whether inter-sibling source gaps are spliced (see
/// [`reconstruct`]). It is `true` at the root and inherited down, except a
/// leading-marker block (`line_marker`) forces it to its OWN crossing state for
/// its whole subtree: suppress the per-line markers when the selection stays
/// within (constraint A), emit them when it crosses out.
fn resolve_node(md: &Kept, node: &Node, a: i32, b: i32, emit_gaps: bool) -> String {
    let BufSpan { start: c0, end: c1 } = node.buf();
    if a.max(c0) >= b.min(c1) {
        return String::new(); // no overlap
    }
    match node {
        Node::Leaf {
            buf,
            src,
            one_to_one,
        } => {
            if *one_to_one {
                // The selected characters' byte sub-range, counted on the whole run
                // (the buffer shows every character of it), then read through the cut.
                let content = sl(md.md, src.clone());
                let byte_of = |n: usize| {
                    content
                        .char_indices()
                        .nth(n)
                        .map_or(content.len(), |(i, _)| i)
                };
                let s = byte_of((a.max(c0) - buf.start) as usize);
                let e = byte_of((b.min(c1) - buf.start) as usize);
                md.slice(src.start + s..src.start + e).into_owned()
            } else {
                md.slice(src.clone()).into_owned() // atomic: whole run on any overlap
            }
        }
        Node::Opaque { src, .. } => md.slice(src.clone()).into_owned(),
        Node::Branch {
            open,
            close,
            kind,
            children,
            ..
        } => {
            let cross_end = b > c1;
            let crossed = a < c0 || cross_end;
            let child_gaps = if kind.line_marker() {
                crossed
            } else {
                emit_gaps
            };
            let inner = reconstruct(md, children, a, b, child_gaps);
            if !crossed {
                return inner;
            }
            // Only a PAIRED construct (emphasis/strong/link/code span, or a fenced
            // code block) has a true trailing delimiter, reconstructed whenever
            // crossed (2.8b balanced closure). A block — a leading-marker block
            // (heading/blockquote/list item) or a container (paragraph) — has only
            // structure: its `close` is a line terminator that participates in the
            // block separator ONLY when the selection crosses OUT the bottom
            // (`cross_end`). On an *entering* cross (selection ends inside the
            // block) emitting it would append a spurious trailing newline
            // (`a\n  - nested\n`).
            let close_s = if !kind.paired() && !cross_end {
                std::borrow::Cow::Borrowed("")
            } else {
                md.slice(close.clone())
            };
            // A closing FENCE closes nothing unless it begins a line: a selection
            // that stops mid-line would otherwise paste ```` let a``` ````, which
            // CommonMark reads as more code and swallows the rest of the paste. The
            // fence's own newline belongs to the last body line, so it is present
            // whenever the selection ran to the block's end and absent exactly when
            // it did not. (Indented code has no fence — its `close` is empty.)
            let fence_nl =
                *kind == BranchKind::Fence && !close_s.is_empty() && !inner.ends_with('\n');
            let close_s = if fence_nl {
                format!("\n{close_s}")
            } else {
                close_s.to_string()
            };
            // A leading-marker block whose selection begins with an in-block line
            // break — its first selected glyph is a continuation newline, not
            // line-1 content — must NOT prepend line-1's marker: that would emit a
            // spurious empty quoted/indented line (`> \n> b`). The marker for the
            // first *real* content line is already reconstructed inside `inner`
            // (the gap-spliced continuation `> `/indent), so the leading one is
            // redundant. Drop it, keeping the user's selected newline (`\n> b`).
            let open_s = if kind.line_marker() && inner.starts_with('\n') {
                std::borrow::Cow::Borrowed("")
            } else {
                md.slice(open.clone())
            };
            format!("{open_s}{inner}{close_s}")
        }
    }
}

/// Reconstruct a branch's interior: resolve each overlapped child and, when
/// `emit_gaps`, splice the inter-sibling source (block separators, list-item
/// newlines, per-line `> `/indent markers) between two consecutive overlapped
/// children so structure survives even when the buffer has no gap between them.
fn reconstruct(md: &Kept, children: &[Node], a: i32, b: i32, emit_gaps: bool) -> String {
    let mut out = String::new();
    let mut prev_end: Option<usize> = None;
    // Markup since the last overlapped child that drew nothing: a `</details>`, a comment.
    let mut undrawn: Vec<Range<usize>> = Vec::new();
    for child in children {
        let BufSpan { start: k0, end: k1 } = child.buf();
        if a.max(k0) >= b.min(k1) {
            // It has no characters to select, so it is in the copy exactly when what is
            // on either side of it is.
            if let (Node::Opaque { src, .. }, true, true) = (child, k0 == k1, prev_end.is_some()) {
                undrawn.push(src.clone());
            }
            continue; // this child is outside the selection
        }
        if let Some(prev_end) = prev_end {
            let gap = prev_end..child.src_start();
            if gap.start < gap.end {
                let g = md.slice(gap.clone());
                if emit_gaps || emits_leading_marker(child, a, b) {
                    // Full inter-sibling source: block separators, and the per-line
                    // `> `/`- `/indent markers a crossed (or marker-fronting) block
                    // needs — the nested item's marker requires its indent lead-in,
                    // or it would abut the previous line's text (`a- nested`).
                    out.push_str(&g);
                } else {
                    // Within an un-crossed leading-marker block the markers/indent
                    // are suppressed (constraint A), but the gap's structural
                    // BLANK-LINE newlines must survive so stitched siblings keep
                    // their separation — a loose list item's two paragraphs stay
                    // `top\n\nloose para`, not collapsed onto one line.
                    // So must markup that drew nothing: it is content, not a marker, and
                    // without its `</details>` a disclosure would swallow what follows.
                    let mut from = gap.start;
                    for src in undrawn.iter().filter(|u| gap.start <= u.start) {
                        let blank = md.slice(from..src.start.max(from));
                        out.extend(blank.chars().filter(|&c| c == '\n'));
                        out.push_str(&md.slice(src.clone()));
                        from = src.end;
                    }
                    let blank = md.slice(from..gap.end.max(from));
                    out.extend(blank.chars().filter(|&c| c == '\n'));
                }
            }
        }
        out.push_str(&resolve_node(md, child, a, b, emit_gaps));
        prev_end = Some(child.src_end());
        undrawn.clear();
    }
    out
}

/// Whether resolving `node` for selection `[a, b)` begins by emitting a
/// leading-marker block's reconstructed `open` delimiter — i.e. the leftmost
/// selected leaf sits under a **crossed** `line_marker` branch (nested list item,
/// blockquote) whose marker precedes it. Used by [`reconstruct`] to decide
/// whether that marker's structural lead-in gap must be spliced even when the
/// parent block is not itself crossed.
fn emits_leading_marker(node: &Node, a: i32, b: i32) -> bool {
    let Node::Branch {
        buf,
        open,
        kind,
        children,
        ..
    } = node
    else {
        return false;
    };
    let BufSpan { start: c0, end: c1 } = *buf;
    if a.max(c0) >= b.min(c1) {
        return false; // not selected
    }
    if kind.line_marker() && (a < c0 || b > c1) && open.start != open.end {
        return true; // this crossed block emits its own leading marker
    }
    // Otherwise recurse into the first overlapped child (a container, or an
    // un-crossed leading-marker block, may still front a crossed nested one).
    children
        .iter()
        .find(|c| {
            let BufSpan { start: k0, end: k1 } = c.buf();
            a.max(k0) < b.min(k1)
        })
        .is_some_and(|c| emits_leading_marker(c, a, b))
}

/// Byte-range slice that never panics on a bad range (degrade to empty).
fn sl(md: &str, r: Range<usize>) -> &str {
    md.get(r).unwrap_or_default()
}

#[cfg(test)]
mod tests;

#[cfg(all(test, debug_assertions))]
mod anchor_coverage_guard_tests {
    use super::*;

    /// A tree built from events that never claim the anchor position — the exact
    /// shape raw HTML produced before `classify` was taught about it.
    fn tree_without_anchor_node() -> SourceMap {
        let md = "ab";
        let evs = vec![RawEv {
            buf: BufSpan::new(0, 2),
            src: 0..2,
            kind: RawKind::Text("ab".into()),
        }];
        // char_count 3: two text chars plus one anchored child nothing claims.
        build(md, &evs, 3, &std::rc::Rc::new(BlockScripts::default()))
    }

    #[test]
    #[should_panic(expected = "has no source map node")]
    fn an_unclaimed_anchored_child_is_caught() {
        // MUTATION TEST for the guard itself. Before this existed, the check here
        // compared the root's buf against the value the root was constructed with,
        // so it passed on this input — and on every real document containing a
        // `<picture>`. If this test stops panicking, the guard has been neutered.
        let tree = tree_without_anchor_node();
        let chars: Vec<char> = vec!['a', 'b', '\u{FFFC}'];
        debug_verify(&tree, "ab", &chars, None);
    }

    #[test]
    fn an_anchored_child_covered_by_an_atomic_node_passes() {
        // The positive control: the same buffer, with the Atomic node `classify` now
        // produces for raw HTML. Without this, the test above could be passing
        // because the guard fires on everything.
        let md = "ab<img src=\"x.png\">";
        let evs = vec![
            RawEv {
                buf: BufSpan::new(0, 2),
                src: 0..2,
                kind: RawKind::Text("ab".into()),
            },
            RawEv {
                buf: BufSpan::new(2, 3),
                src: 2..md.len(),
                kind: RawKind::Atomic,
            },
        ];
        let tree = build(md, &evs, 3, &std::rc::Rc::new(BlockScripts::default()));
        let chars: Vec<char> = vec!['a', 'b', '\u{FFFC}'];
        debug_verify(&tree, md, &chars, None);
    }

    #[test]
    fn a_buffer_with_no_anchors_is_unaffected() {
        // The guard must not fire on ordinary prose, or it would be noise rather
        // than signal — and gaps between nodes ARE normal (block separators).
        let md = "ab";
        let evs = vec![RawEv {
            buf: BufSpan::new(0, 2),
            src: 0..2,
            kind: RawKind::Text("ab".into()),
        }];
        let tree = build(md, &evs, 3, &std::rc::Rc::new(BlockScripts::default()));
        debug_verify(&tree, md, &['a', 'b', 'c'], None);
    }
}

#[cfg(test)]
mod omit_tests {
    use super::*;

    fn map_of(md: &str) -> SourceMap {
        let evs = vec![RawEv {
            buf: BufSpan::new(0, md.len() as i32),
            src: 0..md.len(),
            kind: RawKind::Text(md.into()),
        }];
        build(
            md,
            &evs,
            md.len() as i32,
            &std::rc::Rc::new(BlockScripts::default()),
        )
    }

    /// TDD 17.77: a copy leaves out the omitted source, whatever order the ranges were
    /// given in, and an empty range omits nothing.
    #[test]
    fn a_copy_leaves_out_every_omitted_range() {
        let md = "keep drop keep gone!";
        let mut map = map_of(md);
        assert_eq!(resolve(&map, md, 0, md.len() as i32), md);
        map.omit(vec![15..19, 3..3, 5..10]);
        assert_eq!(resolve(&map, md, 0, md.len() as i32), "keep keep !");
        assert_eq!(resolve(&map, md, 0, 4), "keep");
    }

    #[test]
    fn the_empty_documents_map_has_no_characters() {
        let map = SourceMap::default();
        assert_eq!(map.char_count(), 0);
        assert_eq!(resolve(&map, "", 0, 0), "");
    }
}

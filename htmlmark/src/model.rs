//! The document model: blocks and inline runs, as the HTML reader builds them, the
//! Markdown writer spells them, and an application's own renderers may consume them.

use crate::table::Align;

/// An `<img>`'s `width` and `height` attributes read as CSS pixels. A value that is not
/// a positive whole number of pixels (`100`, `100px`) — a percentage, `auto`, a unit,
/// zero, nonsense — is absent, so the image keeps its natural size on that axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclaredSize {
    pub width: Option<i32>,
    pub height: Option<i32>,
}

/// How the page marks a run of annotated text: the annotation highlight's wash, or a
/// suggested edit's addition or deletion colours (the deletion struck through).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClaimStyle {
    Highlight,
    Addition,
    Deletion,
}

impl ClaimStyle {
    /// Whether text in this style is left out when the page is copied: what a suggested
    /// edit would remove is not part of the text as it would read once accepted
    /// (TDD 17.77).
    pub fn copied(self) -> bool {
        self != ClaimStyle::Deletion
    }
}

/// A resolved image, ready for a sink to place.
#[derive(Debug, Clone, PartialEq)]
pub enum ImageSource {
    /// Local bytes that passed the containment gate, to be embedded.
    Embedded {
        /// The image file's bytes.
        bytes: Vec<u8>,
        /// The IANA media type inferred from the bytes' magic number — never from
        /// the filename extension, which an untrusted document chooses.
        mime: &'static str,
    },
    /// A remote URL, referenced rather than fetched. HTML can point at it; a PDF
    /// cannot, which is the gap TDD 25.12 requires be communicated.
    Remote(String),
    /// Nothing renderable — refused by the containment gate, absent, or undecodable.
    /// Carries the same reason string the preview's placeholder tooltip shows, so the
    /// artefact says why rather than showing an unexplained gap.
    Missing(String),
}

/// An image as the document referred to it, plus what it resolved to.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageRef {
    pub alt: String,
    pub title: Option<String>,
    pub source: ImageSource,
    /// The `<img>`'s declared `width`/`height` (TDD 2.21b), parsed by the preview's own
    /// scanner. Always `None` for a Markdown image.
    pub declared: Option<DeclaredSize>,
}

/// One inline run. The tree mirrors what the preview shows, not what the source
/// said — the four constructs `scan_script_spans` owns
/// (`^sup^`, `~sub~`, `~~strike~~`, `==highlight==`) appear here as their own
/// variants even though pulldown-cmark delivered them as plain `Text`, which is
/// precisely the blindness that makes a second parse the wrong answer (ScrAP-66,
/// ScrAP-195).
#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    /// A literal text run, with the half-open **rendered char** range it occupies.
    /// The range is what lets an annotation's claim be placed over exactly the
    /// characters it covers even where the rendered text is shorter than its source
    /// (Document Rendering CAM row 3's extent obligation).
    Text {
        text: String,
        span: (i32, i32),
    },
    /// An inline code span, with the rendered char range it occupies, counted exactly
    /// as [`Inline::Text::span`] is, so an annotation's claim can cover it.
    Code {
        text: String,
        span: (i32, i32),
    },
    Emphasis(Vec<Inline>),
    Strong(Vec<Inline>),
    Strikethrough(Vec<Inline>),
    Superscript(Vec<Inline>),
    Subscript(Vec<Inline>),
    /// `==marked==`.
    Highlight(Vec<Inline>),
    Link {
        href: String,
        title: Option<String>,
        inner: Vec<Inline>,
    },
    Image(ImageRef),
    /// A hard line break (a soft break exports as a space, TDD 2.20).
    Break,
    /// A document-named position (`<a id="x">`, TDD 2.17b). Draws nothing. The walk's
    /// post-pass leaves only the anchors the preview's resolver would answer to.
    Anchor(String),
    /// An annotated claim — the index into the application's list of annotations plus the run it
    /// covers. Produced by a post-pass over the built tree, never by the walk, so the
    /// claim's extent is decided by the one mapper the preview uses.
    ///
    /// **One claim can be several of these.** A claim spanning inline markup —
    /// `{==a **bold** word==}` — is split at every construct boundary, so `idx` appears
    /// once per fragment. `tail` is true on the LAST fragment of a given `idx` and false
    /// on the others; a sink emits the comment (and, in HTML, the `id="claim-N"` anchor)
    /// exactly where it is true.
    ///
    /// **Marked here rather than tracked by each sink**, because every sink needs the
    /// same answer and two of them got it wrong the same way: the comment was emitted
    /// once per fragment and the artefact carried N duplicate ids, which is invalid HTML
    /// and makes the aside's own back-link ambiguous (F-AP-B-204).
    Claim {
        idx: usize,
        /// How the run is marked: the claim highlight, or a suggested edit's addition
        /// or deletion colours (TDD 17.71).
        style: ClaimStyle,
        tail: bool,
        inner: Vec<Inline>,
    },
}

impl Inline {
    /// The nested inlines this variant carries, or `None` if it is a leaf.
    ///
    /// **The one answer to "which variants contain inlines", and the reason it exists
    /// is the shape of the sites that used to answer it themselves.** Six places
    /// enumerated the nesting variants by hand, and three of those ended in a catch-all
    /// arm — so a new variant would be routed to "leaf" silently, and its children
    /// simply not visited. Two of the three are the annotation-marking pass and the PDF
    /// image-splitting pass, where not visiting a child is not a cosmetic miss: the
    /// claim highlight, or the image, is dropped from the artefact with nothing said.
    ///
    /// The leaf arm below is ENUMERATED rather than `_`, which is the whole point. A
    /// variant added to this enum stops compiling HERE, in the one place that decides,
    /// instead of compiling everywhere and being wrong in three of them.
    pub fn nested_mut(&mut self) -> Option<&mut Vec<Inline>> {
        match self {
            Inline::Emphasis(v)
            | Inline::Strong(v)
            | Inline::Strikethrough(v)
            | Inline::Superscript(v)
            | Inline::Subscript(v)
            | Inline::Highlight(v)
            | Inline::Link { inner: v, .. }
            | Inline::Claim { inner: v, .. } => Some(v),
            // Leaves. Listed, never `_`.
            Inline::Text { .. }
            | Inline::Code { .. }
            | Inline::Image(_)
            | Inline::Break
            | Inline::Anchor(_) => None,
        }
    }

    /// [`Self::nested_mut`]'s shared-reference twin. Same enumeration, same reason.
    pub fn nested(&self) -> Option<&Vec<Inline>> {
        match self {
            Inline::Emphasis(v)
            | Inline::Strong(v)
            | Inline::Strikethrough(v)
            | Inline::Superscript(v)
            | Inline::Subscript(v)
            | Inline::Highlight(v)
            | Inline::Link { inner: v, .. }
            | Inline::Claim { inner: v, .. } => Some(v),
            Inline::Text { .. }
            | Inline::Code { .. }
            | Inline::Image(_)
            | Inline::Break
            | Inline::Anchor(_) => None,
        }
    }
}

/// One list item. `task` is `Some(checked)` for a task-list item.
#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

/// One block-level construct.
// The `CodeBlock`/`BlockQuote` names echo the enum's own, which clippy flags as a
// naming smell. They are kept: these are the constructs' names in CommonMark, in
// pulldown-cmark's `Tag`, and in HTML, and renaming them to satisfy a lint would make
// every mapping between the three read as a translation rather than an identity.
#[allow(clippy::enum_variant_names)] // CommonMark's own names; see above
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading {
        /// 1–6 as written. The preview folds h6 into h5's *tag*, but the export keeps
        /// the level the document stated: an HTML `<h6>` is a real element and a PDF
        /// scale is a number, so neither has the preview's five-tag constraint.
        level: u8,
        /// The heading's anchor slug, issued by the same
        /// `HeadingSlugger` the preview uses — so an in-document
        /// link that works on screen works in the artefact (TDD 25.1).
        id: String,
        /// The heading's emoji-free alias (`#escalations` for `## 🚨 Escalations`),
        /// when it has one that no heading's `id` shadows — the artefact's half of the
        /// preview's `HeadingAnchors::resolve`. A sink that can carry a second anchor
        /// carries this one too.
        alias: Option<String>,
        inlines: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    CodeBlock {
        lang: Option<String>,
        text: String,
    },
    BlockQuote(Vec<Block>),
    List {
        /// `Some(start)` for an ordered list, `None` for a bullet list.
        start: Option<u64>,
        items: Vec<ListItem>,
    },
    Table {
        aligns: Vec<Align>,
        head: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    /// An HTML `<details>` disclosure: its `<summary>` label and the whole of its
    /// body, whether or not the preview happens to be showing that body.
    ///
    /// **An export is the document, not the viewport** (TDD 2.26g). The preview
    /// withholds a collapsed body by not rendering it, which is a display decision;
    /// an artefact that inherited that decision would be missing content the file it
    /// was made from plainly contains, while still opening looking finished — the
    /// exact failure Document Rendering CAM row 17 exists to catch.
    Disclosure {
        /// The `<summary>` label. Plain text, because it lives inside the raw HTML
        /// and never reaches the ordinary event path where inline markup is built.
        summary: Vec<Inline>,
        /// The document's own `open` attribute, preserved so a sink that CAN offer
        /// the disclosure (HTML) honours the author's intent. A sink that cannot
        /// (PDF) lays the body out regardless — the body is never omitted either way.
        open: bool,
        body: Vec<Block>,
    },
    Rule,
    /// A comment on a line of its own, about no text in particular: the index into the
    /// application's list of annotations. Only an exported artefact has one; a comment
    /// within a line is an empty [`Inline::Claim`] there.
    Comment {
        idx: usize,
    },
}

/// The character for a finished task, where a checkbox cannot be drawn.
pub const TASK_DONE: char = '\u{2611}';

/// The character for an unfinished task.
pub const TASK_OPEN: char = '\u{2610}';

/// The plain text of an inline run — for a heading's anchor slug, an image's alt, and
/// an annotation's claim summary.
pub fn plain_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    collect_text(inlines, &mut out);
    out
}

fn collect_text(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Text { text, .. } => out.push_str(text),
            Inline::Code { text: c, .. } => out.push_str(c),
            Inline::Break => out.push(' '),
            Inline::Anchor(_) => {}
            Inline::Image(img) => out.push_str(&img.alt),
            Inline::Emphasis(v)
            | Inline::Strong(v)
            | Inline::Strikethrough(v)
            | Inline::Superscript(v)
            | Inline::Subscript(v)
            | Inline::Highlight(v)
            | Inline::Claim { inner: v, .. } => collect_text(v, out),
            Inline::Link { inner, .. } => collect_text(inner, out),
        }
    }
}

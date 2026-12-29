//! The element tree, built over the application's one raw-HTML lexer.
//!
//! An arena of nodes rather than nested boxes: dropping it takes no recursion, and a node
//! costs one allocation for its children at most.

use super::entities::References;
use super::style::{self, Style};
use super::{Limits, Stopped};
use crate::rawhtml::{self, RawHtml, RawItem, TagKind};
use crate::work::charge;
use std::borrow::Cow;

/// An index into [`Tree::nodes`].
pub(super) type NodeId = usize;

/// The root's id. It is an element with no name, so it contributes its children only.
pub(super) const ROOT: NodeId = 0;

/// One element: its lowercased name and its attributes as `(name, decoded value)`.
#[derive(Debug, Default)]
pub(super) struct Element {
    pub(super) name: String,
    attributes: Vec<(String, String)>,
    pub(super) children: Vec<NodeId>,
}

impl Element {
    pub(super) fn style(&self) -> Style {
        style::parse(self.attr("style").unwrap_or_default())
    }

    /// The value of attribute `name`, empty for one written without a value.
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        charge(self.attributes.len());
        let is_named = |(n, _): &&(String, String)| n == name;
        self.attributes
            .iter()
            .find(is_named)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
pub(super) enum Node {
    /// Text with its character references decoded and its whitespace as written.
    Text(String),
    Element(Element),
}

#[derive(Debug)]
pub(super) struct Tree {
    nodes: Vec<Node>,
    pub(super) title: Option<String>,
    /// Elements whose content the lexer consumed without reading it.
    pub(super) opaque: usize,
}

impl Tree {
    pub(super) fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    /// The children of `id`; none for text.
    pub(super) fn children(&self, id: NodeId) -> &[NodeId] {
        match &self.nodes[id] {
            Node::Element(e) => &e.children,
            Node::Text(_) => &[],
        }
    }
}

/// Elements that carry no content of the page: what is inside them is skipped whole.
/// (An `annotation` is a formula's source, which no browser shows beside the formula.)
const SKIPPED: [&str; 5] = ["head", "template", "svg", "annotation", "annotation-xml"];

/// What may stand in a head. Anything else begins the page. (Raw-text elements, such as a
/// style sheet, never get this far.)
const IN_HEAD: [&str; 5] = ["meta", "link", "base", "template", "bgsound"];

/// Elements that never enclose anything and that the lexer does not report so: it calls an
/// allowlisted element `Known` either way, and lists only the voids a document plausibly
/// carries.
const VOID: [&str; 10] = [
    "img", "source", "col", "base", "embed", "param", "track", "bgsound", "basefont", "frame",
];

const HEADINGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];

/// Parse `html`. Malformed nesting is repaired the way a browser repairs it, as far as the
/// elements this reader maps are concerned.
pub(super) fn parse(html: &str, limits: &Limits) -> Result<Tree, Stopped> {
    charge(html.len());
    let html = with_bare_brackets_escaped(html);
    let lexed = RawHtml::lex(&html);
    if lexed.ends_inside_a_tag() {
        return Err(Stopped::CutShort);
    }
    let mut builder = Builder {
        tree: Tree {
            nodes: vec![Node::Element(Element::default())],
            title: None,
            opaque: 0,
        },
        open: vec![ROOT],
        limits,
        references: References::default(),
    };
    for item in lexed.every_item() {
        match item {
            RawItem::Text(run) => builder.text(run.text)?,
            RawItem::Tag(tag) => {
                let (closes, name) = rawhtml::tag_name(tag.lower);
                if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    // A comment or a doctype.
                } else if closes && name == "br" {
                    builder.element(name, Vec::new(), false)?;
                } else if closes {
                    builder.close(name);
                } else if rawhtml::is_raw_text_name(name) {
                    builder.tree.opaque += usize::from(name != "title");
                    if name == "title" && builder.tree.title.is_none() {
                        builder.tree.title =
                            title(&lexed.src()[tag.end..], &mut builder.references);
                    }
                } else {
                    let attributes = rawhtml::attributes(tag.text);
                    // An address written without quotes may end in the slash that looks
                    // like the tag's own.
                    let ends_in_address = name == "a"
                        && attributes
                            .last()
                            .and_then(|a| a.value.as_deref())
                            .is_some_and(|value| value.ends_with('/'));
                    let is_empty = tag.kind == TagKind::Empty && !ends_in_address;
                    let attributes = attributes
                        .into_iter()
                        .map(|a| {
                            let value = a.value.unwrap_or_default();
                            (a.name, builder.references.decode(&value).into_owned())
                        })
                        .collect();
                    let encloses = !is_empty && !VOID.contains(&name);
                    builder.element(name, attributes, encloses)?;
                }
            }
        }
    }
    Ok(builder.tree)
}

/// `html` with each `<` that begins no tag written as the text it is, as a browser reads
/// it. Left alone, one in careless prose would reach to the end of the next tag.
fn with_bare_brackets_escaped(html: &str) -> Cow<'_, str> {
    let begins_tag = |after: &str| {
        after.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
    };
    let mut out = String::new();
    let mut copied = 0;
    for (at, _) in html.match_indices('<') {
        if !begins_tag(&html[at + 1..]) {
            out.push_str(&html[copied..at]);
            out.push_str("&lt;");
            copied = at + 1;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(html);
    }
    out.push_str(&html[copied..]);
    Cow::Owned(out)
}

/// The title's text: everything up to its close tag, which the lexer stepped over.
fn title(after: &str, references: &mut References) -> Option<String> {
    let end = after.find("</").unwrap_or(after.len());
    charge(end);
    let text = super::convert::one_line(&references.decode(&after[..end]));
    (!text.is_empty()).then_some(text)
}

struct Builder<'a> {
    tree: Tree,
    /// The open elements, outermost first; never empty, because the root never closes.
    open: Vec<NodeId>,
    limits: &'a Limits,
    references: References,
}

impl Builder<'_> {
    fn text(&mut self, text: &str) -> Result<(), Stopped> {
        if text.is_empty() {
            return Ok(());
        }
        if !text.trim().is_empty() {
            self.end_head();
        }
        let decoded = self.references.decode(text).into_owned();
        self.add(Node::Text(decoded)).map(drop)
    }

    /// The page has begun, so a head still open is over: `</head>` may be left out, and
    /// what is in a head is skipped.
    fn end_head(&mut self) {
        let innermost = self.open.last().copied().unwrap_or(ROOT);
        if self.name_of(innermost) == "head" {
            self.open.pop();
        }
    }

    fn element(
        &mut self,
        name: &str,
        attributes: Vec<(String, String)>,
        encloses: bool,
    ) -> Result<(), Stopped> {
        self.close_implied_by(name);
        let id = self.add(Node::Element(Element {
            name: name.to_owned(),
            attributes,
            children: Vec::new(),
        }))?;
        if encloses {
            if self.open.len() > self.limits.depth {
                return Err(Stopped::TooDeep);
            }
            self.open.push(id);
        }
        Ok(())
    }

    fn add(&mut self, node: Node) -> Result<NodeId, Stopped> {
        if self.tree.nodes.len() > self.limits.nodes {
            return Err(Stopped::TooManyNodes);
        }
        let id = self.tree.nodes.len();
        self.tree.nodes.push(node);
        let parent = self.open.last().copied().unwrap_or(ROOT);
        if let Node::Element(e) = &mut self.tree.nodes[parent] {
            e.children.push(id);
        }
        Ok(id)
    }

    fn name_of(&self, id: NodeId) -> &str {
        match self.tree.node(id) {
            Node::Element(e) => &e.name,
            Node::Text(_) => "",
        }
    }

    /// Close the innermost open element called `name`, and whatever is open inside it. One
    /// that matches nothing closes nothing.
    ///
    /// A formatting element whose blocks are still open ends with them instead: closing
    /// them for it would cut a list or a paragraph short.
    fn close(&mut self, name: &str) {
        // A cell keeps its own mistakes: a stray `</div>` in one must not end the table.
        let bounds: &[&str] = match name {
            "table" => &[],
            "td" | "th" | "tr" | "thead" | "tbody" | "tfoot" => &["table"],
            "li" => &["table", "td", "th", "ul", "ol"],
            _ => &["table", "td", "th"],
        };
        // Whatever level it names, it ends the heading.
        let targets: &[&str] = if HEADINGS.contains(&name) {
            &HEADINGS
        } else {
            &[name]
        };
        let Some(at) = self.innermost(targets, bounds) else {
            return;
        };
        let is_block = |id: &NodeId| super::convert::ends_a_paragraph(self.name_of(*id));
        charge(self.open.len() - at);
        if !is_block(&self.open[at]) && self.open[at + 1..].iter().any(is_block) {
            self.open.remove(at);
        } else {
            self.open.truncate(at);
        }
    }

    /// Close what opening `name` ends without a close tag of its own: HTML lets a list
    /// item, a paragraph, a cell and a row go unclosed.
    fn close_implied_by(&mut self, name: &str) {
        if !IN_HEAD.contains(&name) {
            self.end_head();
        }
        const CELL_BOUNDS: [&str; 3] = ["table", "td", "th"];
        match name {
            "li" => self.close_innermost(&["li"], &["ul", "ol", "table", "td", "th"]),
            "dt" | "dd" => self.close_innermost(&["dt", "dd"], &["dl", "table", "td", "th"]),
            "td" | "th" => self.close_innermost(&["td", "th"], &["tr", "table"]),
            "tr" => self.close_innermost(&["tr"], &["table"]),
            "thead" | "tbody" | "tfoot" => {
                self.close_innermost(&["thead", "tbody", "tfoot"], &["table"]);
            }
            _ if super::convert::ends_a_paragraph(name) => {
                self.close_innermost(&["p"], &CELL_BOUNDS);
                let innermost = self.open.last().copied().unwrap_or(ROOT);
                if HEADINGS.contains(&name) && HEADINGS.contains(&self.name_of(innermost)) {
                    self.open.pop();
                }
            }
            _ => {}
        }
    }

    /// Close the innermost open element named in `targets`, looking no further out than
    /// one named in `bounds`.
    fn close_innermost(&mut self, targets: &[&str], bounds: &[&str]) {
        if let Some(at) = self.innermost(targets, bounds) {
            self.open.truncate(at);
        }
    }

    fn innermost(&self, targets: &[&str], bounds: &[&str]) -> Option<usize> {
        for at in (1..self.open.len()).rev() {
            charge(1);
            let name = self.name_of(self.open[at]);
            if targets.contains(&name) {
                return Some(at);
            }
            if bounds.contains(&name) {
                return None;
            }
        }
        None
    }
}

impl Tree {
    /// Whether everything inside `element` is skipped.
    pub(super) fn is_skipped(element: &Element) -> bool {
        SKIPPED.contains(&element.name.as_str())
    }
}

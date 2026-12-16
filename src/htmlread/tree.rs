//! The element tree, built over the application's one raw-HTML lexer.
//!
//! An arena of nodes rather than nested boxes: dropping it takes no recursion, and a node
//! costs one allocation for its children at most.

use super::entities::References;
use super::{Limits, Stopped};
use crate::renderer::rawhtml::{self, RawHtml, RawItem, TagKind};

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
    /// The value of attribute `name`, empty for one written without a value.
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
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
const SKIPPED: [&str; 3] = ["head", "template", "svg"];

/// What may stand in a head. Anything else begins the page. (Raw-text elements, such as a
/// style sheet, never get this far.)
const IN_HEAD: [&str; 5] = ["meta", "link", "base", "template", "bgsound"];

/// Elements that never enclose anything and that the lexer does not report so: it calls an
/// allowlisted element `Known` either way, and lists only the voids a document plausibly
/// carries.
const VOID: [&str; 7] = ["img", "source", "col", "base", "embed", "param", "track"];

/// Parse `html`. Malformed nesting is repaired the way a browser repairs it, as far as the
/// elements this reader maps are concerned.
pub(super) fn parse(html: &str, limits: &Limits) -> Result<Tree, Stopped> {
    let lexed = RawHtml::lex(html);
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
                    // A comment, a doctype, or a bare `<` in careless prose. Only the last
                    // is text, and it is the one no `!` or `?` follows.
                    if !closes && !name.starts_with(['!', '?']) {
                        builder.text(tag.text)?;
                    }
                } else if closes {
                    builder.close(name);
                } else if rawhtml::is_raw_text_name(name) {
                    builder.tree.opaque += usize::from(name != "title");
                    if name == "title" && builder.tree.title.is_none() {
                        builder.tree.title =
                            title(&lexed.src()[tag.end..], &mut builder.references);
                    }
                } else {
                    let attributes = rawhtml::attributes(tag.text)
                        .into_iter()
                        .map(|a| {
                            let value = a.value.unwrap_or_default();
                            (a.name, builder.references.decode(&value).into_owned())
                        })
                        .collect();
                    let encloses = tag.kind != TagKind::Empty && !VOID.contains(&name);
                    builder.element(name, attributes, encloses)?;
                }
            }
        }
    }
    Ok(builder.tree)
}

/// The title's text: everything up to its close tag, which the lexer stepped over.
fn title(after: &str, references: &mut References) -> Option<String> {
    let end = after.find("</").unwrap_or(after.len());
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
    fn close(&mut self, name: &str) {
        // A cell keeps its own mistakes: a stray `</div>` in one must not end the table.
        let bounds: &[&str] = match name {
            "table" => &[],
            "td" | "th" | "tr" | "thead" | "tbody" | "tfoot" => &["table"],
            _ => &["table", "td", "th"],
        };
        self.close_innermost(&[name], bounds);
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
            }
            _ => {}
        }
    }

    /// Close the innermost open element named in `targets`, looking no further out than
    /// one named in `bounds`.
    fn close_innermost(&mut self, targets: &[&str], bounds: &[&str]) {
        for at in (1..self.open.len()).rev() {
            let name = self.name_of(self.open[at]);
            if targets.contains(&name) {
                self.open.truncate(at);
                return;
            }
            if bounds.contains(&name) {
                return;
            }
        }
    }
}

impl Tree {
    /// Whether everything inside `element` is skipped.
    pub(super) fn is_skipped(element: &Element) -> bool {
        SKIPPED.contains(&element.name.as_str())
    }
}

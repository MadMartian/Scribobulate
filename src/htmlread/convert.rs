//! The element table, and the walk that applies it.

use super::runs::{Format, LinkBudget, LinkTo, Runs};
use super::style::{self, Style};
use super::tree::{Element, Node, NodeId, Tree, ROOT};
use super::{Dropped, Options, Page, Stopped};
use crate::export::{Block, ImageRef, ImageSource, Inline, ListItem, TASK_DONE, TASK_OPEN};
use crate::limits::MAX_CLIPBOARD_LINK_BYTES;
use std::rc::Rc;

/// The most an ordered list may start at: CommonMark reads nine digits.
const MAX_LIST_START: u64 = 999_999_999;

/// What an element becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Construct {
    /// Its content, on lines of its own.
    Group,
    /// Its content, where it stands.
    Transparent,
    /// Its content, with one more property.
    Inline(Property),
    Heading(u8),
    Link,
    Image,
    LineBreak,
    Checkbox,
    Preformatted,
    Quote,
    List,
    Table,
    Disclosure,
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Property {
    Bold,
    Italic,
    Struck,
    Marked,
    Raised,
    Lowered,
    Code,
}

/// The table. `None` is an element with no Markdown equivalent: its text is kept.
fn construct(name: &str) -> Option<Construct> {
    use Construct as C;
    Some(match name {
        "p" | "div" | "section" | "article" | "header" | "footer" | "main" | "nav" | "aside"
        | "address" | "figure" | "figcaption" | "center" | "form" | "fieldset" | "dl" | "dt"
        | "dd" | "li" | "caption" | "tr" | "td" | "th" | "summary" => C::Group,
        "" | "html" | "body" | "span" | "font" | "u" | "ins" | "small" | "big" | "abbr"
        | "label" | "time" | "picture" | "tbody" | "thead" | "tfoot" | "colgroup" | "col"
        | "wbr" | "meta" | "link" | "source" => C::Transparent,
        "b" | "strong" => C::Inline(Property::Bold),
        "i" | "em" => C::Inline(Property::Italic),
        "s" | "del" | "strike" => C::Inline(Property::Struck),
        "mark" => C::Inline(Property::Marked),
        "sup" => C::Inline(Property::Raised),
        "sub" => C::Inline(Property::Lowered),
        "code" | "tt" | "kbd" | "samp" => C::Inline(Property::Code),
        "h1" => C::Heading(1),
        "h2" => C::Heading(2),
        "h3" => C::Heading(3),
        "h4" => C::Heading(4),
        "h5" => C::Heading(5),
        "h6" => C::Heading(6),
        "a" => C::Link,
        "img" => C::Image,
        "br" => C::LineBreak,
        "input" => C::Checkbox,
        "pre" => C::Preformatted,
        "blockquote" => C::Quote,
        "ul" | "ol" => C::List,
        "table" => C::Table,
        "details" => C::Disclosure,
        "hr" => C::Rule,
        _ => return None,
    })
}

/// Whether opening element `name` ends a paragraph left open before it.
pub(super) fn ends_a_paragraph(name: &str) -> bool {
    matches!(
        construct(name),
        Some(
            Construct::Group
                | Construct::Heading(_)
                | Construct::Preformatted
                | Construct::Quote
                | Construct::List
                | Construct::Table
                | Construct::Disclosure
                | Construct::Rule
        )
    )
}

pub(super) fn page(tree: &Tree, options: &Options) -> Result<Page, Stopped> {
    let mut reader = Reader {
        tree,
        options,
        dropped: Dropped {
            opaque: tree.opaque,
            ..Dropped::default()
        },
        generator: None,
        cells: 0,
        // As much as the page itself may be, so one that runs no link on is never short.
        links: LinkBudget::new(options.limits.bytes),
    };
    let mut sink = Sink::blocks(&reader.links);
    reader.flow(tree.children(ROOT), &Format::default(), &mut sink)?;
    let blocks = sink.finish();
    reader.dropped.destinations += reader.links.refused();
    Ok(Page {
        blocks,
        title: tree.title.clone(),
        generator: reader.generator,
        dropped: reader.dropped,
    })
}

/// Where converted content goes: a run of blocks, or one line.
pub(super) struct Sink {
    runs: Runs,
    blocks: Vec<Block>,
    /// Everything is kept as runs, a break standing where a block would have ended: a
    /// table cell, a heading and a summary are one line in Markdown.
    one_line: bool,
    /// For a list item, the state of the checkbox it began with.
    task: Option<bool>,
}

impl Sink {
    fn blocks(links: &Rc<LinkBudget>) -> Self {
        Self {
            runs: Runs::new(links),
            blocks: Vec::new(),
            one_line: false,
            task: None,
        }
    }

    fn one_line(links: &Rc<LinkBudget>) -> Self {
        Self {
            one_line: true,
            ..Self::blocks(links)
        }
    }

    /// End the paragraph in progress.
    fn flush(&mut self) {
        if self.one_line {
            self.runs.boundary();
            return;
        }
        let paragraphs = self.runs.take_paragraphs();
        self.blocks
            .extend(paragraphs.into_iter().map(Block::Paragraph));
    }

    fn block(&mut self, block: Block) {
        self.flush();
        self.blocks.push(block);
    }

    fn finish(mut self) -> Vec<Block> {
        self.flush();
        self.blocks
    }
}

pub(super) struct Reader<'a> {
    pub(super) tree: &'a Tree,
    pub(super) options: &'a Options,
    dropped: Dropped,
    generator: Option<String>,
    /// Table cells made so far, spans expanded, and lines of code in them.
    pub(super) cells: usize,
    links: Rc<LinkBudget>,
}

impl Reader<'_> {
    fn flow(&mut self, ids: &[NodeId], format: &Format, sink: &mut Sink) -> Result<(), Stopped> {
        let tree = self.tree;
        for &id in ids {
            match tree.node(id) {
                Node::Text(text) => sink.runs.text(format, text),
                Node::Element(element) if Tree::is_skipped(element) => {
                    self.note_generator(element);
                }
                Node::Element(element) => self.element(element, format, sink)?,
            }
        }
        Ok(())
    }

    /// Convert `ids` as one line.
    pub(super) fn line(&mut self, ids: &[NodeId], format: &Format) -> Result<Vec<Inline>, Stopped> {
        let mut sink = Sink::one_line(&self.links);
        self.flow(ids, format, &mut sink)?;
        Ok(sink.runs.take())
    }

    /// Convert `ids` as blocks of their own.
    fn nested(&mut self, ids: &[NodeId], format: &Format) -> Result<Vec<Block>, Stopped> {
        let mut sink = Sink::blocks(&self.links);
        self.flow(ids, format, &mut sink)?;
        Ok(sink.finish())
    }

    fn element(
        &mut self,
        element: &Element,
        outer: &Format,
        sink: &mut Sink,
    ) -> Result<(), Stopped> {
        let kind = construct(&element.name).unwrap_or_else(|| {
            self.dropped.unsupported += 1;
            Construct::Transparent
        });
        let style = style::parse(element.attr("style").unwrap_or_default());
        // A heading is its own emphasis, whatever its style says on top.
        if let Construct::Heading(level) = kind {
            if !sink.one_line {
                return self.heading(element, level, outer, sink);
            }
        }
        let format = formatted(outer, kind, &style);
        let children = element.children.as_slice();
        if self.options.keep_ids {
            if let Some(id) = element.attr("id").filter(|id| !id.is_empty()) {
                sink.runs.anchor(id.to_owned());
            }
        }
        let is_code =
            kind == Construct::Preformatted || (kind == Construct::Group && style.preformatted);
        match kind {
            Construct::Image => self.image(element, &format, sink),
            Construct::LineBreak => sink.runs.line_break(&format),
            Construct::Checkbox => checkbox(element, sink),
            Construct::Link => {
                let format = self.linked(element, &format);
                return self.flow(children, &format, sink);
            }
            Construct::Transparent | Construct::Inline(_) => {
                self.note_generator(element);
                return self.flow(children, &format, sink);
            }
            _ if is_code && sink.one_line => {
                let format = Format {
                    code: true,
                    ..format
                };
                sink.runs.boundary();
                self.code_in_line(children, &format, sink)?;
                sink.runs.boundary();
            }
            // Markdown has no block inside a line, so there each is its content alone.
            _ if sink.one_line => return self.group(children, &format, sink),
            _ if is_code => self.code(element, sink),
            Construct::Group | Construct::Preformatted | Construct::Heading(_) => {
                return self.group(children, &format, sink);
            }
            Construct::Rule => sink.block(Block::Rule),
            Construct::Quote => {
                let inner = self.nested(children, &format)?;
                if !inner.is_empty() {
                    sink.block(Block::BlockQuote(inner));
                }
            }
            Construct::List => self.list(element, &format, sink)?,
            Construct::Table => {
                for block in self.table(element, &format)? {
                    sink.block(block);
                }
            }
            Construct::Disclosure => self.disclosure(element, &format, sink)?,
        }
        Ok(())
    }

    fn group(&mut self, ids: &[NodeId], format: &Format, sink: &mut Sink) -> Result<(), Stopped> {
        sink.flush();
        self.flow(ids, format, sink)?;
        sink.flush();
        Ok(())
    }

    fn heading(
        &mut self,
        element: &Element,
        level: u8,
        outer: &Format,
        sink: &mut Sink,
    ) -> Result<(), Stopped> {
        let format = Format {
            bold: false,
            ..outer.clone()
        };
        let inlines = self.line(&element.children, &format)?;
        if !inlines.is_empty() {
            let id = element.attr("id").filter(|_| self.options.keep_ids);
            sink.block(Block::Heading {
                level,
                id: id.unwrap_or_default().to_owned(),
                alias: None,
                inlines,
            });
        }
        Ok(())
    }

    /// `outer` with the link that `element` makes, if its destination is one to keep.
    fn linked(&mut self, element: &Element, outer: &Format) -> Format {
        let mut format = outer.clone();
        if let Some(href) = element.attr("href") {
            match crate::links::clipboard_destination(href) {
                Some(href) if href.len() <= MAX_CLIPBOARD_LINK_BYTES => {
                    let title = title_of(element);
                    format.link = Some(Rc::new(LinkTo { href, title }));
                }
                _ => self.dropped.destinations += 1,
            }
        }
        format
    }

    fn image(&mut self, element: &Element, format: &Format, sink: &mut Sink) {
        let alt = one_line(element.attr("alt").unwrap_or_default());
        let source = element
            .attr("src")
            .and_then(crate::links::clipboard_destination)
            .filter(|source| source.len() <= MAX_CLIPBOARD_LINK_BYTES);
        let Some(source) = source else {
            self.dropped.destinations += 1;
            sink.runs.text(format, &alt);
            return;
        };
        let image = ImageRef {
            alt,
            title: title_of(element),
            source: ImageSource::Remote(source),
            declared: None,
        };
        sink.runs.image(format, image);
    }

    fn note_generator(&mut self, element: &Element) {
        let is_generator = |e: &Element| {
            e.name == "meta"
                && e.attr("name")
                    .is_some_and(|n| n.eq_ignore_ascii_case("generator"))
        };
        let tree = self.tree;
        // A `<head>` is skipped for its content, so its own `<meta>`s are looked at here.
        let within = element.children.iter().filter_map(|&c| match tree.node(c) {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        });
        if let Some(meta) = std::iter::once(element)
            .chain(within)
            .find(|e| is_generator(e))
        {
            self.generator = meta.attr("content").map(str::to_owned);
        }
    }

    fn list(&mut self, element: &Element, format: &Format, sink: &mut Sink) -> Result<(), Stopped> {
        let tree = self.tree;
        let mut items: Vec<ListItem> = Vec::new();
        for &id in &element.children {
            let item = match tree.node(id) {
                Node::Element(e) if e.name == "li" => Some(e),
                _ => None,
            };
            if let Some(li) = item {
                let mut item = Sink::blocks(&self.links);
                let style = style::parse(li.attr("style").unwrap_or_default());
                self.flow(&li.children, &styled(format, &style), &mut item)?;
                let control = item.task;
                let mut blocks = item.finish();
                let task = control.or_else(|| take_drawn_checkbox(&mut blocks));
                items.push(ListItem { task, blocks });
                continue;
            }
            // Word processors put a nested list beside the item it belongs to, not in it.
            let stray = self.nested(&[id], format)?;
            match items.last_mut() {
                _ if stray.is_empty() => {}
                Some(last) => last.blocks.extend(stray),
                None => items.push(ListItem {
                    task: None,
                    blocks: stray,
                }),
            }
        }
        if items.is_empty() {
            return Ok(());
        }
        let start = (element.name == "ol").then(|| {
            let start = element.attr("start").and_then(|s| s.trim().parse().ok());
            start.unwrap_or(1).min(MAX_LIST_START)
        });
        sink.block(Block::List { start, items });
        Ok(())
    }

    fn disclosure(
        &mut self,
        element: &Element,
        format: &Format,
        sink: &mut Sink,
    ) -> Result<(), Stopped> {
        let tree = self.tree;
        let is_summary =
            |id: &NodeId| matches!(tree.node(*id), Node::Element(e) if e.name == "summary");
        let (summaries, body): (Vec<NodeId>, Vec<NodeId>) =
            element.children.iter().partition(|id| is_summary(id));
        let block = Block::Disclosure {
            summary: self.line(&summaries, format)?,
            open: element.attr("open").is_some(),
            body: self.nested(&body, format)?,
        };
        sink.block(block);
        Ok(())
    }

    /// Preformatted text where only one line will do, such as a table cell: code, with its
    /// own line breaks and its links.
    ///
    /// Each line is counted, because each is a piece of its own that no element made.
    fn code_in_line(
        &mut self,
        ids: &[NodeId],
        format: &Format,
        sink: &mut Sink,
    ) -> Result<(), Stopped> {
        let tree = self.tree;
        for &id in ids {
            let element = match tree.node(id) {
                Node::Text(text) => {
                    for (index, line) in text.split('\n').enumerate() {
                        if index > 0 {
                            self.spend(1)?;
                            sink.runs.boundary();
                        }
                        sink.runs.text(format, line);
                    }
                    continue;
                }
                Node::Element(element) if Tree::is_skipped(element) => continue,
                Node::Element(element) => element,
            };
            match construct(&element.name) {
                Some(Construct::LineBreak) => sink.runs.boundary(),
                Some(Construct::Image) => self.image(element, format, sink),
                Some(Construct::Link) => {
                    let format = self.linked(element, format);
                    self.code_in_line(&element.children, &format, sink)?;
                }
                _ if ends_a_paragraph(&element.name) => {
                    sink.runs.boundary();
                    self.code_in_line(&element.children, format, sink)?;
                    sink.runs.boundary();
                }
                _ => self.code_in_line(&element.children, format, sink)?,
            }
        }
        Ok(())
    }

    fn code(&mut self, element: &Element, sink: &mut Sink) {
        let mut text = String::new();
        preformatted(self.tree, &element.children, &mut text);
        // A browser ignores a line break straight after the tag.
        let text = text.strip_prefix('\n').unwrap_or(&text);
        if text.trim().is_empty() {
            return;
        }
        let within = element
            .children
            .iter()
            .filter_map(|&c| match self.tree.node(c) {
                Node::Element(e) if e.name == "code" => Some(e),
                _ => None,
            });
        let lang = std::iter::once(element).chain(within).find_map(language);
        sink.block(Block::CodeBlock {
            lang,
            text: format!("{}\n", text.trim_end_matches('\n')),
        });
    }
}

/// The language a code element names, in the one spelling this application writes.
fn language(element: &Element) -> Option<String> {
    element
        .attr("class")?
        .split_ascii_whitespace()
        .find_map(|class| class.strip_prefix("language-"))
        .filter(|lang| !lang.is_empty())
        .map(str::to_owned)
}

/// Text exactly as written, each block in it on a line of its own: editors copy code as
/// one `<div>` per line.
fn preformatted(tree: &Tree, ids: &[NodeId], out: &mut String) {
    for &id in ids {
        match tree.node(id) {
            Node::Text(text) => out.extend(
                text.replace("\r\n", "\n")
                    .chars()
                    .map(|c| if c == '\u{a0}' { ' ' } else { c })
                    .filter(|c| matches!(c, '\n' | '\t') || !c.is_control()),
            ),
            Node::Element(e) if e.name == "br" => out.push('\n'),
            Node::Element(e) => {
                let own_line = construct(&e.name) == Some(Construct::Group);
                if own_line && !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                let before = out.len();
                preformatted(tree, &e.children, out);
                if own_line && out.len() > before && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
    }
}

/// A checkbox that begins a list item makes it a task; anywhere else it says nothing.
fn checkbox(element: &Element, sink: &mut Sink) {
    let is_checkbox = element
        .attr("type")
        .is_some_and(|t| t.eq_ignore_ascii_case("checkbox"));
    if is_checkbox && sink.task.is_none() && sink.blocks.is_empty() && sink.runs.is_blank() {
        sink.task = Some(element.attr("checked").is_some());
    }
}

/// The state of a checkbox written as a character at the start of an item, which is taken
/// off the item's text. This application copies a task that way, and so do word processors,
/// whose own sign for a ticked box is the crossed one.
fn take_drawn_checkbox(blocks: &mut [Block]) -> Option<bool> {
    let Some(Block::Paragraph(inlines)) = blocks.first_mut() else {
        return None;
    };
    let Some(Inline::Text { text, .. }) = inlines.first_mut() else {
        return None;
    };
    let mut rest = text.chars();
    let done = match rest.next()? {
        TASK_OPEN => false,
        TASK_DONE | '\u{2612}' => true,
        _ => return None,
    };
    let rest = rest.as_str().strip_prefix(' ')?.to_owned();
    *text = rest;
    Some(done)
}

/// `outer` with what this element's kind and style add or take away. A style is read after
/// the tag, because it may contradict it.
fn formatted(outer: &Format, kind: Construct, style: &Style) -> Format {
    let mut format = outer.clone();
    if let Construct::Inline(property) = kind {
        match property {
            Property::Bold => format.bold = true,
            Property::Italic => format.italic = true,
            Property::Struck => format.struck = true,
            Property::Marked => format.marked = true,
            Property::Raised => format.raised = true,
            Property::Lowered => format.lowered = true,
            Property::Code => format.code = true,
        }
    }
    styled(&format, style)
}

/// `outer` with what a `style` attribute adds or takes away.
pub(super) fn styled(outer: &Format, style: &Style) -> Format {
    Format {
        bold: style.bold.unwrap_or(outer.bold),
        italic: style.italic.unwrap_or(outer.italic),
        struck: style.struck || outer.struck,
        ..outer.clone()
    }
}

/// An attribute's text as one line, as running text is read: a line break in it could end
/// the construct it is written into, and a text buffer refuses a NUL.
pub(super) fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        let start = out.len();
        out.extend(word.chars().filter(|c| !c.is_control()));
        if out.len() > start {
            out.push(' ');
        }
    }
    out.pop();
    out
}

/// What a link or an image says in its `title`.
fn title_of(element: &Element) -> Option<String> {
    let title = element
        .attr("title")
        .filter(|t| t.len() <= MAX_CLIPBOARD_LINK_BYTES);
    title.map(one_line).filter(|t| !t.is_empty())
}

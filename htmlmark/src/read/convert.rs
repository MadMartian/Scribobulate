//! The element table, and the walk that applies it.

use super::runs::{code_chars, Format, LinkBudget, LinkTo, Runs};
use super::style::{DrawnList, Style};
use super::tree::{Element, Node, NodeId, Tree, ROOT};
use super::{Dropped, Options, Page, Stopped};
use crate::destination::{clipboard_destination, is_allowed_url, resolve};
use crate::model::{Block, ImageRef, ImageSource, Inline, ListItem, TASK_DONE, TASK_OPEN};
use crate::work::charge;
use std::rc::Rc;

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
        | "wbr" | "meta" | "base" | "link" | "source" => C::Transparent,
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
        base: options.address.map(str::to_owned),
        is_rebased: false,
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
    /// How many blocks there were once the last drawn item was added: while there are no
    /// more, the next one belongs to the same list.
    drawn: Option<usize>,
}

impl Sink {
    fn blocks(links: &Rc<LinkBudget>) -> Self {
        Self {
            runs: Runs::new(links),
            blocks: Vec::new(),
            one_line: false,
            task: None,
            drawn: None,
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

    /// Add an item of a list that was written as paragraphs. `start` is its number, where it
    /// has one, and `level` how deep it is.
    fn drawn_item(&mut self, level: usize, start: Option<u64>, item: ListItem) {
        self.flush();
        // Only the list just written goes on, and only its last item has items within.
        let within = if self.drawn == Some(self.blocks.len()) {
            level
        } else {
            self.blocks.push(Block::List {
                start,
                items: Vec::new(),
            });
            1
        };
        add_drawn(&mut self.blocks, within, start, item);
        self.drawn = Some(self.blocks.len());
    }

    fn finish(mut self) -> Vec<Block> {
        self.flush();
        self.blocks
    }
}

pub(super) struct Reader<'a> {
    pub(super) tree: &'a Tree,
    pub(super) options: &'a Options<'a>,
    /// What a relative destination is relative to, where it is to be made whole: the
    /// page's address, or what its `<base>` says instead.
    base: Option<String>,
    is_rebased: bool,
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
            charge(1);
            match tree.node(id) {
                Node::Text(text) => sink.runs.text(format, text),
                Node::Element(element) if Tree::is_skipped(element) => {
                    self.note_head(element);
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
    pub(super) fn nested(
        &mut self,
        ids: &[NodeId],
        format: &Format,
    ) -> Result<Vec<Block>, Stopped> {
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
        let style = element.style();
        if style.hidden || style.drawn_list == Some(DrawnList::Marker) {
            return Ok(());
        }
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
        if let (Construct::Group, Some(DrawnList::Item(level))) = (kind, style.drawn_list) {
            if !sink.one_line {
                let item = ListItem {
                    task: None,
                    blocks: self.nested(children, &format)?,
                };
                sink.drawn_item(level, self.drawn_start(children), item);
                return Ok(());
            }
        }
        match kind {
            Construct::Image => self.image(element, &format, sink),
            Construct::LineBreak => sink.runs.line_break(&format),
            Construct::Checkbox => checkbox(element, sink),
            Construct::Link => {
                let format = self.linked(element, &format);
                return self.flow(children, &format, sink);
            }
            Construct::Transparent | Construct::Inline(_) => {
                self.note_head(element);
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
            match self.destination(href) {
                Some(href) if href.len() <= self.options.limits.link_bytes => {
                    let title = self.title_of(element);
                    format.link = Some(Rc::new(LinkTo { href, title }));
                }
                _ => self.dropped.destinations += 1,
            }
        }
        format
    }

    /// `href` as it is to be written, or `None` if it may not be.
    fn destination(&self, href: &str) -> Option<String> {
        let whole = self.base.as_deref().map(|base| resolve(base, href));
        clipboard_destination(whole.as_deref().unwrap_or(href))
    }

    /// What a link or an image says in its `title`.
    fn title_of(&self, element: &Element) -> Option<String> {
        let title = element
            .attr("title")
            .filter(|t| t.len() <= self.options.limits.link_bytes);
        title.map(one_line).filter(|t| !t.is_empty())
    }

    fn image(&mut self, element: &Element, format: &Format, sink: &mut Sink) {
        let alt = one_line(element.attr("alt").unwrap_or_default());
        let source = element
            .attr("src")
            .and_then(|src| self.destination(src))
            .filter(|source| source.len() <= self.options.limits.link_bytes);
        let Some(source) = source else {
            self.dropped.destinations += 1;
            sink.runs.text(format, &alt);
            return;
        };
        let image = ImageRef {
            alt,
            title: self.title_of(element),
            source: ImageSource::Remote(source),
            declared: None,
        };
        sink.runs.image(format, image);
    }

    fn note_head(&mut self, element: &Element) {
        let is_generator = |e: &Element| {
            e.name == "meta"
                && e.attr("name")
                    .is_some_and(|n| n.eq_ignore_ascii_case("generator"))
        };
        let tree = self.tree;
        // A `<head>` is skipped for its content, so its own `<meta>`s are looked at here.
        charge(element.children.len());
        let within = element.children.iter().filter_map(|&c| match tree.node(c) {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        });
        let mut here = std::iter::once(element).chain(within);
        if let Some(meta) = here.clone().find(|e| is_generator(e)) {
            self.generator = meta.attr("content").map(str::to_owned);
        }
        // The first `<base>` with an address is the page's only one.
        if let (Some(address), false) = (self.options.address, self.is_rebased) {
            if let Some(href) = here.find_map(|e| e.attr("href").filter(|_| e.name == "base")) {
                self.is_rebased = true;
                let base = resolve(address, href);
                if is_allowed_url(&base) && base.len() <= self.options.limits.link_bytes {
                    self.base = Some(base);
                }
            }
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
                self.flow(&li.children, &styled(format, &li.style()), &mut item)?;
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
            start.unwrap_or(1)
        });
        sink.block(Block::List { start, items });
        Ok(())
    }

    /// The number that the marker among `ids` gives a drawn item, or `None` for a bullet. A
    /// letter or a numeral in another script counts as one.
    fn drawn_start(&self, ids: &[NodeId]) -> Option<u64> {
        let tree = self.tree;
        charge(ids.len());
        let marker = ids.iter().find_map(|&id| match tree.node(id) {
            Node::Element(e) if e.style().drawn_list == Some(DrawnList::Marker) => Some(e),
            _ => None,
        });
        let mut text = String::new();
        match marker {
            Some(marker) => preformatted(tree, &marker.children, &mut text),
            // It may stand inside the item's own formatting.
            None => {
                // An item within has a marker of its own, and is asked for it in its turn:
                // without that, each level would search all the levels below it.
                let is_item = |id| {
                    matches!(tree.node(id), Node::Element(e)
                    if matches!(e.style().drawn_list, Some(DrawnList::Item(_))))
                };
                return ids
                    .iter()
                    .filter(|&&id| !is_item(id))
                    .find_map(|&id| self.drawn_start(tree.children(id)));
            }
        }
        let mark = text
            .trim()
            .trim_start_matches('(')
            .strip_suffix(['.', ')'])?;
        let is_numbered = !mark.is_empty() && mark.chars().all(|c| c.is_alphanumeric() || c == '.');
        // `1.2` numbers a nested item by its parents too.
        let own = mark.rsplit('.').next().unwrap_or_default();
        is_numbered.then(|| own.parse().unwrap_or(1))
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
                        sink.runs.verbatim(format, line);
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

/// Add `item` to the list that ends `blocks`, or to one `level`s deep in its last items, or
/// to a new list after it where that one is of the other kind.
fn add_drawn(blocks: &mut Vec<Block>, level: usize, start: Option<u64>, item: ListItem) {
    if let Some(Block::List {
        start: first,
        items,
    }) = blocks.last_mut()
    {
        if let Some(last) = items.last_mut().filter(|_| level > 1) {
            add_drawn(&mut last.blocks, level - 1, start, item);
            return;
        }
        if first.is_some() == start.is_some() {
            items.push(item);
            return;
        }
    }
    blocks.push(Block::List {
        start,
        items: vec![item],
    });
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
        charge(1);
        match tree.node(id) {
            Node::Text(text) => out.extend(code_chars(text)),
            Node::Element(e) if Tree::is_skipped(e) => {}
            Node::Element(e) if e.name == "br" => out.push('\n'),
            Node::Element(e) if e.name == "img" => {
                out.push_str(&one_line(e.attr("alt").unwrap_or_default()));
            }
            Node::Element(e) => {
                let own_line = ends_a_paragraph(&e.name);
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
fn take_drawn_checkbox(blocks: &mut Vec<Block>) -> Option<bool> {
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
    let rest = rest.as_str();
    let rest = match rest.strip_prefix(' ') {
        Some(rest) => rest.to_owned(),
        None if rest.is_empty() => String::new(),
        None => return None,
    };
    *text = rest;
    if text.is_empty() && inlines.len() == 1 {
        blocks.remove(0);
    }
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

//! Markdown fetched from a web address, with what its links and images are relative to
//! written into them: the new document is not beside the old one's neighbours. Nothing
//! else in it changes.
//!
//! What is relative is read by the Markdown parser and the raw-HTML lexer, never by a
//! search, so an example in a code block is left as it is.

use crate::renderer::NormalizedMd;
use htmlmark::destination::resolve;
use htmlmark::rawhtml::{value_spans, RawHtml, RawItem};
use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
use std::ops::Range;

/// A link or an image whose end has not been reached.
struct Open {
    range: Range<usize>,
    destination: String,
    /// Where what it shows ends, as far as is known.
    shown_to: usize,
    is_inline: bool,
}

/// `markdown`, from `address`, with whole addresses; `None` if that takes over `limit`
/// bytes, as a long address repeated in many short links may.
pub(super) fn whole_links(markdown: &str, address: &str, limit: usize) -> Option<String> {
    let mut edits = Edits {
        text: markdown,
        address,
        made: Vec::new(),
        left: limit.checked_sub(markdown.len())?,
    };
    let mut open: Vec<Open> = Vec::new();
    // Normalising moves nothing, so what this says of it holds for `markdown`.
    let normalized = NormalizedMd::new(markdown);
    let parser = normalized.parse_as_written();
    for (_, definition) in parser.reference_definitions().iter() {
        let span = definition.span.clone();
        if let Some(at) = after(markdown, span.clone(), "]:") {
            edits.destination(at..span.end, &definition.dest)?;
        }
    }
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some(link) = open.pop().filter(|link| link.is_inline) {
                    let closing = link.shown_to..link.range.end;
                    if let Some(at) = after(markdown, closing, "](") {
                        edits.destination(at..link.range.end, &link.destination)?;
                    }
                }
            }
            Event::Start(Tag::HtmlBlock) | Event::InlineHtml(_) => edits.html(range.clone())?,
            // None of these names anything. A link's own start is read below, and an HTML
            // block's lines came with its start.
            Event::Start(_)
            | Event::End(_)
            | Event::Text(_)
            | Event::Code(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::Html(_)
            | Event::FootnoteReference(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::Rule
            | Event::TaskListMarker(_) => {}
        }
        if let Some(outer) = open.last_mut() {
            outer.shown_to = outer.shown_to.max(range.end);
        }
        if let Event::Start(
            Tag::Link {
                link_type,
                dest_url,
                ..
            }
            | Tag::Image {
                link_type,
                dest_url,
                ..
            },
        ) = event
        {
            open.push(Open {
                shown_to: range.start,
                range,
                destination: dest_url.into_string(),
                is_inline: link_type == LinkType::Inline,
            });
        }
    }
    Some(edits.applied())
}

/// Where the first `mark` in `range` of `text` that no backslash escapes ends.
fn after(text: &str, range: Range<usize>, mark: &str) -> Option<usize> {
    let within = text.get(range.clone())?;
    let mut is_escaped = false;
    for (at, c) in within.char_indices() {
        if !is_escaped && within[at..].starts_with(mark) {
            return Some(range.start + at + mark.len());
        }
        is_escaped = c == '\\' && !is_escaped;
    }
    None
}

struct Edits<'a> {
    text: &'a str,
    address: &'a str,
    made: Vec<(Range<usize>, String)>,
    /// How many more bytes the result may hold.
    left: usize,
}

impl Edits<'_> {
    /// Put `whole` at `range`, if it differs. `None` once there is no room.
    fn put(&mut self, range: Range<usize>, whole: String) -> Option<()> {
        if self.text[range.clone()] != whole {
            self.left = self.left.checked_sub(whole.len())?;
            self.made.push((range, whole));
        }
        Some(())
    }

    /// Make whole the destination that `range` starts with, which the parser read as
    /// `meant`.
    fn destination(&mut self, range: Range<usize>, meant: &str) -> Option<()> {
        let rest = &self.text[range.clone()];
        let start = rest.len() - rest.trim_start().len();
        let is_pointed = rest[start..].starts_with('<');
        let start = start + usize::from(is_pointed);
        let mut depth = 0usize;
        let mut is_escaped = false;
        let end = rest[start..].find(|c: char| match c {
            _ if std::mem::take(&mut is_escaped) => false,
            '\\' => {
                is_escaped = true;
                false
            }
            '>' if is_pointed => true,
            _ if is_pointed => false,
            '(' => {
                depth += 1;
                false
            }
            ')' if depth > 0 => {
                depth -= 1;
                false
            }
            _ => c == ')' || c.is_whitespace(),
        });
        let end = end.map_or(rest.len(), |end| start + end);
        let written = &rest[start..end];
        // Escapes are undone to resolve it, so what they guarded is guarded another way.
        let is_plain = written == meant;
        let whole = resolve(self.address, meant);
        if whole == meant {
            return Some(());
        }
        let mut url = String::with_capacity(whole.len());
        for c in whole.chars() {
            match c {
                '&' if !is_plain => url.push_str("&amp;"),
                '(' | ')' if is_plain => url.push(c),
                '(' | ')' | '<' | '>' | '\\' => url.push_str(&format!("%{:02X}", u32::from(c))),
                _ if c.is_ascii_graphic() => url.push(c),
                _ => {
                    for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                        url.push_str(&format!("%{byte:02X}"));
                    }
                }
            }
        }
        self.put(range.start + start..range.start + end, url)
    }

    /// Make whole what the HTML at `range` links to and shows.
    fn html(&mut self, range: Range<usize>) -> Option<()> {
        let text = self.text;
        for item in RawHtml::lex(&text[range.clone()]).items() {
            let RawItem::Tag(tag) = item else { continue };
            for (name, value) in value_spans(tag.text) {
                let at = range.start + tag.at + value.start;
                let written = &tag.text[value];
                match name.as_str() {
                    "href" | "src" => {
                        self.put(at..at + written.len(), resolve(self.address, written))?;
                    }
                    "srcset" => {
                        for url in srcset_urls(written) {
                            let whole = resolve(self.address, &written[url.clone()]);
                            self.put(at + url.start..at + url.end, whole)?;
                        }
                    }
                    _ => {}
                }
            }
        }
        Some(())
    }

    fn applied(mut self) -> String {
        self.made.sort_by_key(|(range, _)| range.start);
        let mut whole = String::with_capacity(self.text.len());
        let mut done = 0;
        for (range, url) in self.made {
            // Two readings of one place cannot both be right, and the first is kept.
            if range.start >= done {
                whole.push_str(&self.text[done..range.start]);
                whole.push_str(&url);
                done = range.end;
            }
        }
        whole.push_str(&self.text[done..]);
        whole
    }
}

/// Where each address in a `srcset` is: `a.png 2x, b.png`.
fn srcset_urls(srcset: &str) -> Vec<Range<usize>> {
    let mut urls = Vec::new();
    let mut at = 0;
    while let Some(skipped) = srcset[at..].find(|c: char| c != ',' && !c.is_whitespace()) {
        let start = at + skipped;
        let rest = &srcset[start..];
        let token = &rest[..rest.find(char::is_whitespace).unwrap_or(rest.len())];
        let url = token.trim_end_matches(',');
        urls.push(start..start + url.len());
        at = start + token.len();
        if url.len() == token.len() {
            // What follows, up to the comma, is its size.
            at += srcset[at..].find(',').unwrap_or(srcset.len() - at);
        }
    }
    urls
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: &str = "https://a.example/b/main/README.md";

    fn whole(markdown: &str) -> String {
        whole_links(markdown, ADDRESS, usize::MAX).expect("no limit")
    }

    #[test]
    fn relative_links_and_images_become_whole() {
        for (written, expected) in [
            ("![i](c.png)", "![i](https://a.example/b/main/c.png)"),
            ("![](./c.png \"t\")", "![](https://a.example/b/main/c.png \"t\")"),
            ("[a *b*]( <c d.md> 't')", "[a *b*]( <https://a.example/b/main/c%20d.md> 't')"),
            ("[a\\](x)](/c_(d).md#e)", "[a\\](x)](https://a.example/c_(d).md#e)"),
            ("[a](c\\).md)", "[a](https://a.example/b/main/c%29.md)"),
            ("[a](c?d&amp;e)", "[a](https://a.example/b/main/c?d&amp;e)"),
            ("[`](`](\u{e9})", "[`](`](https://a.example/b/main/%C3%A9)"),
            (
                "[![i](c.png)](../d.md)",
                "[![i](https://a.example/b/main/c.png)](https://a.example/b/d.md)",
            ),
            (
                "[a][b] ![c]\n\n[b]: d.md 'e'\n[c]: <f.png>\n",
                "[a][b] ![c]\n\n[b]: https://a.example/b/main/d.md 'e'\n[c]: <https://a.example/b/main/f.png>\n",
            ),
            (
                "> - [a](b)\n>   <img src='c.png'>",
                "> - [a](https://a.example/b/main/b)\n>   <img src='https://a.example/b/main/c.png'>",
            ),
            (
                "<p align=center>\n<a href=\"b\"><IMG alt=x SRC=c.png></a>\n</p>\n",
                "<p align=center>\n<a href=\"https://a.example/b/main/b\"><IMG alt=x \
                 SRC=https://a.example/b/main/c.png></a>\n</p>\n",
            ),
            (
                "<picture><source srcset=\"c.png, d.png 2x,e.png\"></picture>",
                "<picture><source srcset=\"https://a.example/b/main/c.png, \
                 https://a.example/b/main/d.png 2x,https://a.example/b/main/e.png\"></picture>",
            ),
        ] {
            assert_eq!(whole(written), expected, "{written}");
            // And what it wrote is whole.
            assert_eq!(whole(expected), expected);
        }
    }

    #[test]
    fn the_rest_of_the_document_is_untouched() {
        let markdown = "\
# A \\[x\\](y) `[a](b)`\r\n\r\n[here](#a) \
<https://c.example> [c](https://c.example/d?e&f) [m](mailto:a@b.example) [none]() \
[text][missing] [x] (y)\r\n\r\n```md\r\n![i](c.png)\r\n<img src=c.png>\r\n```\r\n\r\n    \
[a](b)\r\n\r\n[^1]: note\t \r\n";
        assert_eq!(whole(markdown), markdown);
    }

    #[test]
    fn a_document_its_links_would_swell_past_the_limit_is_refused() {
        let markdown = "[](a)".repeat(100);
        assert_eq!(whole_links(&markdown, ADDRESS, markdown.len() + 1000), None);
        assert_eq!(whole_links("text", ADDRESS, 4).as_deref(), Some("text"));
    }
}

//! One raw-HTML block read as the ordered list of everything in it the page can show or a
//! link can reach: disclosure tags and literal text, images, and named anchors.
//!
//! **One list because their ORDER is the meaning.** With no blank line between them, a
//! `</details>` and the image below it are one block, so whether that image is hidden is
//! decided by which side of the tag it sits on. MEASURED while each kind had a pass of its
//! own over the block: an image or an anchor below a CLOSED disclosure vanished, one
//! inside a closed disclosure's opening block was drawn, and fetched, above it, and an
//! exported disclosure holding an image lost its `<details>`.
//!
//! No GTK. The block is lexed once and each item is read once, so the scan is linear in
//! the block. Which elements are read is each reader's own rule, unchanged by being asked
//! for them together.

use super::disclosure::{DetailsTag, DisclosureReader};
use super::picture::ImgTag;
use super::rawhtml::{RawHtml, RawItem};

/// One thing a raw-HTML block holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HtmlItem {
    Disclosure(DetailsTag),
    Image(ImgTag),
    /// A name an `<a>` open tag declares (TDD 2.17b).
    Anchor(String),
}

/// An [`HtmlItem`] and the byte offset in the block just past what it was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlacedItem {
    pub item: HtmlItem,
    pub end: usize,
}

/// Everything in `html`, one whole raw-HTML block, in document order.
pub(crate) fn scan_html_block(html: &str) -> Vec<PlacedItem> {
    let doc = RawHtml::lex(html);
    let mut disclosures = DisclosureReader::default();
    let mut found = Vec::new();
    for raw in doc.items() {
        disclosures.read(doc.src(), &raw, |tag, end| found.push(disclosed(tag, end)));
        let RawItem::Tag(tag) = raw else { continue };
        let mut push = |item| {
            found.push(PlacedItem { item, end: tag.end });
        };
        super::picture::read_image_tag(&tag, |image| push(HtmlItem::Image(image)));
        for name in crate::anchors::anchor_names(&tag) {
            push(HtmlItem::Anchor(name));
        }
    }
    disclosures.finish(doc.src(), doc.lexed_end(), |tag, end| {
        found.push(disclosed(tag, end));
    });
    found
}

fn disclosed(tag: DetailsTag, end: usize) -> PlacedItem {
    PlacedItem {
        item: HtmlItem::Disclosure(tag),
        end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `html`'s items as one letter each, with the text just before each one's end.
    fn read(html: &str) -> String {
        scan_html_block(html)
            .iter()
            .map(|placed| match &placed.item {
                HtmlItem::Disclosure(DetailsTag::DetailsOpen { .. }) => "<".to_owned(),
                HtmlItem::Disclosure(DetailsTag::DetailsClose) => ">".to_owned(),
                HtmlItem::Disclosure(DetailsTag::SummaryText(t)) => format!("s:{t} "),
                HtmlItem::Disclosure(DetailsTag::Text { text, .. }) => format!("t:{text} "),
                HtmlItem::Disclosure(DetailsTag::SummaryOpen | DetailsTag::SummaryClose) => {
                    "-".to_owned()
                }
                HtmlItem::Image(ImgTag::Candidate(src)) => format!("i:{src} "),
                HtmlItem::Image(_) => "p".to_owned(),
                HtmlItem::Anchor(name) => format!("a:{name} "),
            })
            .collect()
    }

    #[test]
    fn every_kind_arrives_in_one_document_order() {
        assert_eq!(
            read(
                "</details><img src=a.png><a id=x></a>\n<details><summary>S</summary>\n\
                 text<picture><img src=b.png></picture></details>"
            ),
            ">i:a.png a:x <-s:S -t:text pi:b.png p>"
        );
    }

    #[test]
    fn an_item_ends_where_its_own_tag_does() {
        let html = "</details>\n<img src=a.png>\n<a id=x></a>";
        let ends: Vec<&str> = scan_html_block(html)
            .iter()
            .map(|placed| &html[..placed.end])
            .collect();
        assert_eq!(
            ends,
            [
                "</details>",
                "</details>\n<img src=a.png>",
                "</details>\n<img src=a.png>\n<a id=x>"
            ]
        );
    }

    /// The sanitising rules are the lexer's, so reading the kinds together admits nothing.
    #[test]
    fn what_a_script_or_a_comment_holds_is_still_nothing() {
        for inert in [
            "<script><img src=a.png><a id=x></a><details></script>",
            "<!-- <img src=a.png><a id=x></a><details> -->",
            "<iframe src=a.html></iframe><span id=x></span>",
        ] {
            assert_eq!(read(inert), "", "{inert}");
        }
    }

    /// A document is untrusted, and one block can hold any number of tags.
    #[test]
    fn the_scan_is_linear_in_the_block() {
        const SPAN: u32 = 8;
        const SMALL: usize = 1_000;
        const CEILING: std::time::Duration = std::time::Duration::from_secs(10);
        let block = |n: usize| -> String {
            (0..n)
                .map(|i| format!("<a id=x{i}></a><details><img src=a.png>t</details>"))
                .collect()
        };
        let (small, large) = (block(SMALL), block(SMALL * SPAN as usize));
        let run = |html: &str| {
            std::hint::black_box(scan_html_block(html));
        };
        let growth =
            crate::testtiming::matched_growth(SPAN, || run(&small), || run(&large), CEILING);
        assert!(growth.is_linear(), "{growth:?}: {:.1}", growth.ratio());
    }
}

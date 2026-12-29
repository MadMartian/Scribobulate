//! TDD 25.30 and 25.31 in the exported web page: every comment once, where it was written, in HTML a
//! browser reads as it was meant.

use super::render;
use crate::export::walk::comments::tests::{blocks_of_their_own, with_notes, PLACES};
use crate::export::walk::sections::tests::{capitals, NESTINGS};
use crate::export::{doc, RenderOptions};
use crate::palette::Palette;

fn page_of(md: &str, theme: &crate::theme::Theme) -> String {
    let palette = Palette::from_base(
        gtk::gdk::RGBA::WHITE,
        gtk::gdk::RGBA::BLACK,
        gtk::gdk::RGBA::BLACK,
        gtk::gdk::RGBA::new(0.2, 0.5, 0.9, 1.0),
        theme,
    );
    let doc = doc::build(md, &RenderOptions::default());
    render(&doc, &palette, theme)
}

fn html_of(md: &str) -> String {
    let html = page_of(md, &crate::theme::Themes::builtin().resolve("system"));
    let body = html.split_once("<main>").expect("a page").1;
    body.split_once("</main>").expect("a page").0.to_owned()
}

/// Elements an HTML parser ends an open `<p>` or heading at, of those this page is made of.
const BLOCKS: &[&str] = &[
    "aside",
    "blockquote",
    "details",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "ol",
    "p",
    "pre",
    "table",
    "ul",
];

/// What `<aside>` can be a child of here: whatever holds blocks.
const HOLDERS: &[&str] = &["main", "blockquote", "li", "details"];

/// Read `html` strictly, and return each comment's words with the elements around them,
/// outermost first.
fn comments_in(html: &str) -> Vec<(String, Vec<String>)> {
    let mut open = vec!["main".to_owned()];
    let mut found = Vec::new();
    for piece in html.split('<').skip(1) {
        let (tag, text) = piece.split_once('>').expect("a whole tag");
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if tag.starts_with('/') {
            assert_eq!(open.pop().as_ref(), Some(&name), "misnested: {html}");
        } else {
            let holds_text = |e: &String| e == "p" || e == "summary" || e.starts_with('h');
            if BLOCKS.contains(&name.as_str()) {
                assert!(!open.iter().any(holds_text), "<{name}> in a line: {html}");
            }
            assert!(
                name != "a" || !open.contains(&name),
                "a link in a link: {html}"
            );
            if name == "aside" {
                let parent = open.last().expect("the page").as_str();
                assert!(HOLDERS.contains(&parent), "<aside> in <{parent}>: {html}");
            }
            if !matches!(name.as_str(), "img" | "br" | "hr" | "input") {
                open.push(name);
            }
        }
        if let Some(words) = text.trim().strip_suffix(';') {
            if words.starts_with("note ") {
                found.push((words.to_owned(), open.clone()));
            }
        }
    }
    assert_eq!(open, ["main"], "left open: {html}");
    found
}

#[test]
fn every_comment_is_on_the_page_once_and_in_the_element_it_belongs_to() {
    for (md, _) in PLACES {
        let html = html_of(&with_notes(md));
        let own = blocks_of_their_own(&with_notes(md));
        let comments = comments_in(&html);
        let words: Vec<&str> = comments.iter().map(|(words, _)| words.as_str()).collect();
        let expected: Vec<String> = (0..md.matches('@').count())
            .map(|n| format!("note {n}"))
            .collect();
        assert_eq!(words, expected, "{md:?}: {html}");
        for (n, (_, around)) in comments.iter().enumerate() {
            let element = around.last().expect("the page");
            assert_eq!(element == "aside", own.contains(&n), "{md:?}: {html}");
            let id = format!("id=\"claim-{}\"", n + 1);
            let link = format!("href=\"#claim-{}\"", n + 1);
            assert_eq!(html.matches(&id).count(), 1, "{md:?}: {html}");
            assert_eq!(html.matches(&link).count(), 1, "{md:?}: {html}");
        }
    }
}

/// The comment of a highlight inside a link follows the link: it links back to its claim, and
/// HTML has no link within a link.
#[test]
fn a_highlights_comment_in_a_link_follows_the_link() {
    let html = html_of("a [**{==b==}{>>note 0;<<}** c](https://e.example) d\n");
    assert_eq!(comments_in(&html).len(), 1, "{html}");
    let end_of_link = html.find(" c</a>").expect(&html);
    assert!(end_of_link < html.find("note 0;").expect(&html), "{html}");
}

/// What follows a comment in a paragraph is still in the paragraph.
#[test]
fn a_comment_does_not_end_the_paragraph_it_is_in() {
    let html = html_of("before {>>note 0;<<} after\n");
    let paragraph = html.split_once("<p>").expect(&html).1;
    let paragraph = paragraph.split_once("</p>").expect(&html).0;
    assert!(paragraph.contains("after"), "{html}");
    assert!(!html.contains("<aside"), "{html}");
}

/// The comment is on a line of its own, so the hard break it stands before would be a second
/// one, and leave a blank line.
#[test]
fn a_hard_break_after_a_comment_adds_no_blank_line() {
    let theme = crate::theme::Themes::builtin().resolve("system");
    let html = html_of("one {>>note 0;<<}\\\ntwo\n");
    assert!(html.contains("note 0;</span><br>"), "{html}");
    let page = page_of("x\n", &theme);
    assert!(page.contains(".comment + br { display: none; }"), "{page}");
}

/// TDD 25.36: no element that sets text in a look of its own is around a comment, and what the
/// ones that cannot be left out (a heading, a header cell) would give it, the sheet states.
#[test]
fn a_comment_in_a_line_looks_like_every_other() {
    for md in [
        "a **bold {>>note 0;<<} text** b\n",
        "a **{==bold==}{>>note 0;<<} text** b\n",
        "a ***both {>>note 0;<<}*** b\n",
        "a ~~struck {>>note 0;<<}~~ b\n",
        "a ^up {>>note 0;<<}^ b\n",
        "a ~down {>>note 0;<<}~ b\n",
        "a ==marked {>>note 0;<<}== b\n",
        "a **[bold {>>note 0;<<} link](https://e.example)** b\n",
        "## **bold {>>note 0;<<}**\n",
    ] {
        let html = html_of(md);
        let comments = comments_in(&html);
        assert_eq!(comments.len(), 1, "{md:?}: {html}");
        for element in &comments[0].1 {
            assert!(
                matches!(element.as_str(), "main" | "p" | "h2" | "span"),
                "a comment in <{element}>: {md:?}: {html}"
            );
        }
    }
    let html = html_of("a **bold {>>note 0;<<} text** b\n");
    assert!(html.contains("</strong><span class=\"comment\""), "{html}");
    assert!(html.contains("</span><strong> text</strong> b"), "{html}");
    let mut themes = crate::theme::Themes::builtin();
    themes.merge_over_for_test(
        "[themes.loud]\nfont_family = \"serif\"\nheading_font = \"monospace\"\nheading_underline = \"double\"\n",
    );
    let page = page_of("x\n", &themes.resolve("loud"));
    let sheet = page.split_once(".comment {").expect(&page).1;
    let rule = sheet.split_once('}').expect(&page).0;
    for look in [
        "font-family: serif;",
        "font-size: 9.90pt;",
        "font-weight: normal;",
    ] {
        assert!(rule.contains(look), "{look} in {rule}");
    }
    assert!(
        page.contains("h6) .comment { display: inline-block;"),
        "{page}"
    );
    let plain = page_of("x\n", &themes.resolve("system"));
    assert!(!plain.contains("h6) .comment"), "{plain}");
}

/// TDD 25.35 in the exported web page: badly nested section tags leave well nested elements,
/// with every word in them.
#[test]
fn a_badly_nested_section_is_whole_and_well_formed() {
    for (md, _) in NESTINGS {
        let html = html_of(md);
        comments_in(&html);
        let words: String = html
            .split('<')
            .filter_map(|piece| Some(piece.split_once('>')?.1))
            .collect();
        assert_eq!(capitals(&words), capitals(md), "{md:?}: {html}");
    }
}

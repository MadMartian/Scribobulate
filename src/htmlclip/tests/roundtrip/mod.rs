//! `htmlmark` held against the application's own parser and exporter: what its writer
//! spells is read back as what it was written from, and what the exporter writes is read
//! as what it was made of. The crate's other tests are its own.

use htmlmark::model::Block;
use htmlmark::read::{read, Limits, Options, Page};

mod pages;
mod writer;

const FRAGMENT: Options = Options {
    limits: Limits {
        bytes: 1 << 20,
        nodes: 10_000,
        link_bytes: 8 * 1024,
        depth: 64,
    },
    address: None,
    keep_ids: false,
};

fn page(html: &str) -> Page {
    read(html, &FRAGMENT).expect("within the limits")
}

fn written(blocks: &[Block]) -> String {
    htmlmark::write::write(blocks, usize::MAX).expect("no limit to pass")
}

fn markdown(html: &str) -> String {
    written(&page(html).blocks)
}

#[test]
fn every_construct_the_exporter_writes_is_read_back() {
    let source = "# One\n\n## Two\n\nA *b* **c** ~~d~~ ==e== x^2^ H~2~O `f` \
                  [g](h.md \"t\") ![i](j.png)\\\nk\n\n> quote\n>\n> > deeper\n\n\
                  - a\n  - b\n- c\n\n3. x\n4. y\n\n- [x] done\n- [ ] open\n\n\
                  ```rust\nfn f() {}\n\n    g();\n```\n\n___\n\n\
                  | h | i | j | k |\n| --- | :--- | :---: | ---: |\n| 1 | 2 | 3 | 4 |\n\n\
                  <details open>\n<summary>s</summary>\n\nbody\n\n</details>";
    let model = crate::export::doc::build_for_clipboard(source).expect("shallow");
    let html = crate::export::html::fragment(&model);
    assert_eq!(markdown(&html), source);
}

/// Runs of text under every mixture of bold and italic, as an editor writes them: whatever
/// formatting has no spelling, the words are the same and no mark shows.
#[test]
fn no_mixture_of_neighbouring_formats_shows_a_mark() {
    const WORDS: [&str; 12] = [
        "a",
        "I",
        " ",
        "Yes.",
        "\u{2019}ll",
        "(",
        ")",
        "\u{201d}",
        "b c",
        " d",
        "e ",
        ":",
    ];
    const TAGS: [(&str, &str); 7] = [
        ("", ""),
        ("<b>", "</b>"),
        ("<i>", "</i>"),
        ("<b><i>", "</i></b>"),
        ("<code>", "</code>"),
        ("<code><b>", "</b></code>"),
        ("<mark>", "</mark>"),
    ];
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut roll = |sides: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % sides as u64) as usize
    };
    for _ in 0..40_000 {
        let (mut html, mut words) = (String::new(), String::new());
        for _ in 0..2 + roll(5) {
            let (open, close) = TAGS[roll(TAGS.len())];
            let word = WORDS[roll(WORDS.len())];
            html += &format!("{open}{word}{close}");
            words += word;
        }
        let source = markdown(&html);
        let read = crate::export::doc::build_for_clipboard(&source).expect("shallow");
        let shown: String = read
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Paragraph(inlines) => Some(htmlmark::model::plain_text(inlines)),
                _ => None,
            })
            .collect();
        // Full stops in a row are shown as an ellipsis.
        let squeezed = |text: &str| {
            text.replace("...", "\u{2026}")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(squeezed(&shown), squeezed(&words), "{html} as {source}");
    }
}

/// An exported page holds a task's box in an element of its own, and is read as tasks still.
#[test]
fn a_task_in_an_exported_page_is_read_as_a_task() {
    let source = "- [x] done\n\n  more\n- [ ] open";
    let themes = crate::theme::Themes::builtin();
    let model = crate::export::doc::build(source, &crate::export::RenderOptions::default());
    let theme = themes.resolve("system");
    let palette = crate::palette::Palette::from_base(
        gtk::gdk::RGBA::WHITE,
        gtk::gdk::RGBA::BLACK,
        gtk::gdk::RGBA::BLACK,
        gtk::gdk::RGBA::BLUE,
        &theme,
    );
    let html = crate::export::html::render(&model, &palette, &theme);
    let read = markdown(&html);
    assert!(
        read.contains("- [x] done") && read.contains("- [ ] open"),
        "{read}"
    );
}

//! Whole pages put together at random, where the cases beside this file are each chosen.
//!
//! A page is lists, tables, quotes, code and formatting inside one another, with tags left
//! open, closed twice or crossed, and text that would be a link, an annotation or markup if
//! anything let it. Whatever the page, three things hold: every word is kept, once; no link
//! leads where the page had none; and nothing becomes an annotation.

use super::{page, written};
use crate::export::doc::build_for_clipboard;
use std::fmt::Write;

/// How many pages. Enough to meet every pairing of elements many times over, in a few
/// seconds of a debug build; raise it for a longer look after a change to the reader.
const PAGES: usize = 6_000;

/// Elements that may hold anything, and what closes each.
const HOLDERS: [(&str, &str); 34] = [
    ("<p>", "</p>"),
    ("<div>", "</div>"),
    ("<h2>", "</h2>"),
    ("<blockquote>", "</blockquote>"),
    ("<ul>", "</ul>"),
    ("<ol start=7>", "</ol>"),
    ("<li>", "</li>"),
    ("<li><input type=checkbox checked>", "</li>"),
    ("<table>", "</table>"),
    ("<thead>", "</thead>"),
    ("<tbody>", "</tbody>"),
    ("<tr>", "</tr>"),
    ("<tr>", "</tr>"),
    ("<td>", "</td>"),
    ("<td colspan=2>", "</td>"),
    ("<td rowspan=3>", "</td>"),
    ("<th align=right>", "</th>"),
    ("<caption>", "</caption>"),
    ("<pre>", "</pre>"),
    ("<code>", "</code>"),
    ("<b>", "</b>"),
    ("<i>", "</i>"),
    ("<s>", "</s>"),
    ("<mark>", "</mark>"),
    ("<sup>", "</sup>"),
    ("<sub>", "</sub>"),
    ("<a href='https://page.example/a_(b)'>", "</a>"),
    ("<a href='javascript:no'>", "</a>"),
    ("<span style='font-weight:700'>", "</span>"),
    ("<span style='font-style:italic'>", "</span>"),
    ("<details>", "</details>"),
    ("<dl><dt>", "</dt></dl>"),
    ("<section>", "</section>"),
    ("<made-up>", "</made-up>"),
];

/// Text that must come out as the text it is. None holds a lower-case `w`, which is what
/// begins each page's own words.
const HOSTILE: [&str; 26] = [
    "[c](https://hostile.example)",
    "&lt;https://hostile.example&gt;",
    "![c](https://hostile.example)",
    "[c]: https://hostile.example",
    "{&gt;&gt;c&lt;&lt;}",
    "{==c==}",
    "{--c--}",
    "{++c++}",
    "{~~c~&gt;d~~}",
    "{",
    "}",
    "$",
    "a$ ",
    "`",
    "```",
    "|",
    "*",
    "**",
    "~~",
    "==",
    "\\",
    "&lt;b&gt;",
    "# ",
    "- ",
    "!",
    "&amp;lt;",
];

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

fn fill(dice: &mut Dice, depth: usize, words: &mut usize, html: &mut String) {
    for _ in 0..1 + dice.roll(4) {
        match dice.roll(10) {
            0..=3 if depth > 0 => {
                let (open, close) = HOLDERS[dice.roll(HOLDERS.len())];
                html.push_str(open);
                fill(dice, depth - 1, words, html);
                match dice.roll(12) {
                    // Left open, closed twice, or closed as something else.
                    0 => {}
                    1 => html.push_str(&close.repeat(2)),
                    2 => html.push_str(HOLDERS[dice.roll(HOLDERS.len())].1),
                    _ => html.push_str(close),
                }
            }
            4 | 5 => html.push_str(HOSTILE[dice.roll(HOSTILE.len())]),
            6 => html.push_str(["<br>", " ", "\n", "<hr>"][dice.roll(4)]),
            _ => {
                let _ = write!(html, "w{words}z");
                *words += 1;
            }
        }
    }
}

/// `model` without its headings' anchors, which are made from their words.
fn without_anchors(model: &str) -> String {
    let mut out = String::new();
    let mut rest = model;
    while let Some(at) = rest.find("Heading { level") {
        let inlines = rest[at..].find("inlines: ").map_or(rest.len(), |i| at + i);
        out.push_str(&rest[..at]);
        rest = &rest[inlines..];
    }
    out + rest
}

/// How often each of the page's words is in `text`.
fn counted(text: &str, words: usize) -> Vec<usize> {
    let mut counts = vec![0; words];
    for piece in text.split('w').skip(1) {
        let number = piece
            .split('z')
            .next()
            .and_then(|n| n.parse::<usize>().ok());
        if let Some(count) = number.and_then(|n| counts.get_mut(n)) {
            *count += 1;
        }
    }
    counts
}

#[test]
fn a_random_page_keeps_its_words_and_gains_nothing() {
    let mut dice = Dice(0x2545_F491_4F6C_DD1D);
    let (mut tables, mut lists, mut links) = (0, 0, 0);
    for number in 0..PAGES {
        let (mut html, mut words) = (String::new(), 0);
        fill(&mut dice, 6, &mut words, &mut html);
        let source = written(&page(&html).blocks);
        let case = || format!("page {number}: {html}\n--- became ---\n{source}");
        assert!(
            crate::annotate::extract(&source).annotations.is_empty(),
            "an annotation, {}",
            case()
        );
        let read = build_for_clipboard(&source).expect("shallow");
        // What the model holds, in the words of its own `Debug`: text, code and labels.
        let model = without_anchors(&format!("{:?}", read.blocks));
        assert!(
            !model.contains("href: \"https://hostile") && !model.contains("href: \"javascript"),
            "a link the page had not, {}",
            case()
        );
        assert_eq!(counted(&model, words), vec![1; words], "{}", case());
        tables += usize::from(model.contains("Table {"));
        lists += usize::from(model.contains("List {"));
        links += usize::from(model.contains("href: \"https://page"));
    }
    // That the pages are made of what they are meant to be made of.
    for (what, pages) in [("tables", tables), ("lists", lists), ("links", links)] {
        assert!(pages > PAGES / 50, "only {pages} pages hold {what}");
    }
}

/// A phrase pasted where something already stands, some of which could pair with a mark of
/// its own. The document has no more annotations, links or code than it had.
#[test]
fn a_random_phrase_disturbs_nothing_it_is_pasted_beside() {
    use crate::htmlclip::{pasted, Pasted};
    use crate::winstate::statusbar::LineEndings;
    const AROUND: [(&str, &str); 16] = [
        ("", ""),
        ("a ", " b"),
        ("a", "b"),
        ("costs $5 and ", " or $6"),
        ("costs $", ""),
        ("it`s ", ""),
        ("", " it`s"),
        ("`a`", "`b`"),
        ("", "`a$ {>>b<<}`"),
        ("C:\\", ""),
        ("## ", "\nb"),
        ("> # ", ""),
        ("| h |\n| - |\n| ", " |\n| b |"),
        ("| h |\n| - |\n", "\n"),
        ("> | h |\n> | - |\n> | ", " |"),
        ("- a\n- ", "\n- b"),
    ];
    const WRAPS: [(&str, &str); 6] = [
        ("", ""),
        ("<code>", "</code>"),
        ("<code><b>", "</b></code>"),
        ("<mark>", "</mark>"),
        ("<b>", "</b>"),
        ("<s><code>", "</code></s>"),
    ];
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let mut placed = 0;
    for _ in 0..3_000 {
        let mut html = String::new();
        for _ in 0..1 + dice.roll(4) {
            let (open, close) = WRAPS[dice.roll(WRAPS.len())];
            let text = HOSTILE[dice.roll(HOSTILE.len())];
            let _ = write!(html, "{open}{text}{}{close}", ["", "c", " "][dice.roll(3)]);
        }
        let Pasted::Insert(markdown) = pasted(html.as_bytes()) else {
            continue;
        };
        let (before, after) = AROUND[dice.roll(AROUND.len())];
        let written = markdown.placed(before, after, LineEndings::Lf);
        let whole = format!("{before}{written}{after}");
        let case = || format!("{html} in {before:?}, {after:?}\n--- became ---\n{whole}");
        let annotations = &crate::annotate::extract(&whole).annotations;
        assert!(annotations.is_empty(), "an annotation, {}", case());
        let model = format!("{:?}", build_for_clipboard(&whole).expect("shallow").blocks);
        assert!(!model.contains("href: "), "a link, {}", case());
        placed += 1;
    }
    assert!(placed > 2_000, "only {placed} were pasted");
}

//! The contract is the round trip: what is written is read back, by the parser the
//! preview and the export use, as the model it was written from.

use crate::export::{doc, html};
use htmlmark::model::{Block, Inline, ListItem};
use htmlmark::table::Align;
use htmlmark::write::{self, TooLong};

fn write(blocks: &[Block]) -> String {
    write::write(blocks, usize::MAX).expect("no limit to pass")
}

/// Whether `source` holds a review annotation. Asked of the extraction itself: the model
/// read back is the clipboard's, which lists none.
fn annotates(source: &str) -> bool {
    !crate::annotate::extract(source).annotations.is_empty()
}

/// `blocks` and what their Markdown is read back as, both as plain HTML — the form that
/// says what a reader would see and nothing about offsets.
fn round_trip(blocks: &[Block]) -> (String, String, String) {
    let source = write(blocks);
    let read = doc::build_for_clipboard(&source).expect("shallow");
    assert!(!annotates(&source), "an annotation was made of: {source}");
    let shown = |blocks: &[Block]| {
        html::fragment(&crate::export::ExportDoc {
            blocks: blocks.to_vec(),
            ..crate::export::ExportDoc::default()
        })
    };
    (source, shown(blocks), shown(&read.blocks))
}

#[track_caller]
fn survives(blocks: &[Block]) -> String {
    let (source, before, after) = round_trip(blocks);
    assert_eq!(after, before, "written as:\n{source}");
    source
}

fn text(t: &str) -> Inline {
    Inline::Text {
        text: t.to_owned(),
        span: (0, 0),
    }
}

fn paragraph(t: &str) -> Block {
    Block::Paragraph(vec![text(t)])
}

#[test]
fn text_that_looks_like_markup_is_read_as_text() {
    for t in [
        "*a* **b** _c_ __d__ `e` ~f~ ~~g h~~ ==i j== ^k^ \\*",
        "[a](b) ![c](d) [e]: f [^1] <b>g</b> <https://h.example>",
        "{++a++} {--b--} {~~c~>d~~} {==e==}{>>f<<} {>>g<<}",
        "# a",
        "###### b",
        "#",
        "> a",
        "- a",
        "-",
        "+ a",
        "1. a",
        "23) a",
        "1986. A great year",
        "---",
        "- - -",
        "***",
        "___",
        "===",
        "```",
        "~~~ x",
        "+++",
        "| a | b |",
        "&amp; &#35; &eacute; R&D AT&T;",
        "--flag a -- b --- c",
        "snake_case _x y_ a_b_ {#id}",
        "a\\",
        "$x$ and $$y$$",
        "[ ] a",
        "[!NOTE]",
        ":--",
    ] {
        survives(&[paragraph(t)]);
        survives(&[Block::Heading {
            level: 2,
            id: String::new(),
            alias: None,
            inlines: vec![text(t)],
        }]);
        survives(&[Block::List {
            start: None,
            items: vec![ListItem {
                task: None,
                blocks: vec![paragraph(t)],
            }],
        }]);
        survives(&[table_of(vec![text(t)])]);
        // The same at the start of a line that continues a paragraph, where an underline
        // or a table's rule would reach back to the line above.
        survives(&[Block::Paragraph(vec![
            text("x | y"),
            Inline::Break,
            text(t),
        ])]);
    }
}

fn table_of(cell: Vec<Inline>) -> Block {
    Block::Table {
        aligns: vec![Align::None, Align::Right],
        head: vec![vec![text("h")], vec![text("i")]],
        rows: vec![vec![cell.clone(), vec![text("z")]], vec![vec![], cell]],
    }
}

#[test]
fn ordinary_prose_is_not_littered_with_backslashes() {
    let prose = "A well-known fact (see snake_case, 3.5 + 2 = 5, 50% #tag): it's \"so\"! a | b";
    assert_eq!(write(&[paragraph(prose)]), prose);
}

#[test]
fn a_heading_may_end_as_its_closing_marks_do() {
    for t in ["C #", "C ##", "a {#b}", "{.c}"] {
        survives(&[Block::Heading {
            level: 1,
            id: String::new(),
            alias: None,
            inlines: vec![text(t)],
        }]);
    }
}

#[test]
fn code_survives_backticks_spaces_and_pipes() {
    for t in [
        "a`b", "``", "`", " a ", " ", "a|b", "{==a==}", "a*b*", "<b>",
    ] {
        let code = Inline::Code {
            text: t.to_owned(),
            span: (0, 0),
        };
        survives(&[Block::Paragraph(vec![text("x "), code.clone(), text(" y")])]);
        survives(&[table_of(vec![code])]);
    }
    for (lang, t) in [
        (Some("rust"), "a\n\n  b\n"),
        (None, "```\nnested\n```\n"),
        (None, "~~~\n# not a heading\n"),
    ] {
        survives(&[Block::CodeBlock {
            lang: lang.map(str::to_owned),
            text: t.to_owned(),
        }]);
    }
}

#[test]
fn neighbouring_lists_stay_apart_and_nested_blocks_stay_inside() {
    let item = |blocks: Vec<Block>| ListItem { task: None, blocks };
    let bullets = |t: &str| Block::List {
        start: None,
        items: vec![item(vec![paragraph(t)]), item(vec![paragraph("z")])],
    };
    survives(&[bullets("a"), bullets("b"), bullets("c")]);
    let numbered = |start| Block::List {
        start: Some(start),
        items: vec![
            item(vec![paragraph("a"), bullets("b")]),
            item(vec![paragraph("c")]),
        ],
    };
    survives(&[numbered(9), numbered(1)]);
    survives(&[Block::BlockQuote(vec![
        numbered(1),
        Block::BlockQuote(vec![paragraph("> a")]),
        Block::CodeBlock {
            lang: None,
            text: "x\n\ny\n".to_owned(),
        },
        table_of(vec![text("b")]),
    ])]);
}

#[test]
fn emphasis_that_could_not_be_read_is_left_out_and_its_words_kept() {
    let strong = |t: &str| Inline::Strong(vec![text(t)]);
    assert_eq!(
        write(&[Block::Paragraph(vec![text("a"), strong("(b)"), text("c")])]),
        "a(b)c"
    );
    assert_eq!(
        write(&[Block::Paragraph(vec![text("a"), strong(" b "), text("c")])]),
        "a **b** c"
    );
    assert_eq!(
        write(&[Block::Paragraph(vec![Inline::Superscript(vec![text(
            "a b"
        )])])]),
        "a b"
    );
}

#[test]
fn destinations_and_titles_survive() {
    for href in [
        "https://en.wikipedia.org/wiki/A_(b)",
        "https://x.example/a)b(",
        "https://x.example/?a=1&copy;=2&b=*c*",
        "../a%20b.md#c",
        "https://x.example/~me/{++a++}",
        "https://x.example/a b",
    ] {
        let link = Inline::Link {
            href: href.to_owned(),
            title: Some("say \"hi\" \\ {==x==} &amp;".to_owned()),
            inner: vec![text("a"), Inline::Strong(vec![text("b")])],
        };
        let source = write(&[Block::Paragraph(vec![text("see!"), link])]);
        let read = doc::build_for_clipboard(&source).expect("shallow");
        let Block::Paragraph(inlines) = &read.blocks[0] else {
            panic!("{source}");
        };
        let found = inlines.iter().find_map(|i| match i {
            Inline::Link { href, title, .. } => Some((href.as_str(), title.as_deref())),
            _ => None,
        });
        let expected = href.replace('{', "%7B").replace(' ', "%20");
        assert_eq!(
            found,
            Some((expected.as_str(), Some("say \"hi\" \\ {==x==} &amp;"))),
            "{source}"
        );
    }
}

/// A small deterministic generator, so a failure is the same failure next time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        // xorshift64
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

/// Words and punctuation in every arrangement, under every combination of formats: no
/// formatted content is lost, and no character is added to or taken from the text.
#[test]
fn no_arrangement_of_formats_changes_the_words() {
    const WORDS: [&str; 31] = [
        "a", "bc", " ", " d ", "*", "**", "_", "~", "~~", "==", "^", "`", "[", "](", "!", "|",
        "{==", "(e)", "\\", "&lt;", "--", "é", "I", ".", "(", ")", "’ll", "Yes. ", "$", ":", "(d)",
    ];
    fn words(inlines: &[Inline]) -> String {
        // Full stops in a row are shown as an ellipsis.
        crate::export::plain_text(inlines)
            .replace("...", "…")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn inlines(dice: &mut Dice, depth: usize) -> Vec<Inline> {
        (0..=dice.roll(3))
            .map(|_| {
                let kind = if depth == 0 { 0 } else { dice.roll(10) };
                let mut inner = || inlines(dice, depth - 1);
                match kind {
                    1 => Inline::Strong(inner()),
                    2 => Inline::Emphasis(inner()),
                    3 => Inline::Strikethrough(inner()),
                    4 => Inline::Highlight(inner()),
                    5 => Inline::Superscript(inner()),
                    6 => Inline::Subscript(inner()),
                    7 => Inline::Code {
                        text: ["a", "`", "b c", "``<b>", "[x](y) {--z--}", "a$ {--b--}"]
                            [dice.roll(6)]
                        .to_owned(),
                        span: (0, 0),
                    },
                    _ => {
                        let t: String = (0..=dice.roll(3))
                            .map(|_| WORDS[dice.roll(WORDS.len())])
                            .collect();
                        text(&t)
                    }
                }
            })
            .collect()
    }
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    for _ in 0..20_000 {
        let before = inlines(&mut dice, 3);
        let expected = words(&before);
        if expected.is_empty() {
            continue;
        }
        let source = write(&[Block::Paragraph(before.clone())]);
        let read = doc::build_for_clipboard(&source).expect("shallow");
        assert!(!annotates(&source), "{source}");
        let [Block::Paragraph(after)] = read.blocks.as_slice() else {
            panic!("not one paragraph: {source:?} from {before:?}");
        };
        // The preview's parser sets a pair of hyphens as a dash, so one that came back as
        // a dash was not escaped.
        assert_eq!(
            words(after),
            expected,
            "written as {source:?} from {before:?}"
        );
        // A format may be left out where it has no spelling, but never made up.
        let (mut asked, mut given) = (Vec::new(), Vec::new());
        formatted(&before, 0, &mut asked);
        formatted(after, 0, &mut given);
        for ((c, asked), (_, given)) in asked.into_iter().zip(given) {
            assert_eq!(given & !asked, 0, "{c:?} in {source:?} from {before:?}");
        }
    }
}

fn item(blocks: Vec<Block>) -> ListItem {
    ListItem { task: None, blocks }
}

#[test]
fn a_list_under_an_items_text_stays_a_list() {
    let list = |start, items| Block::List { start, items };
    let one = |t: &str| item(vec![paragraph(t)]);
    for nested in [
        vec![list(Some(3), vec![one("b")])],
        vec![list(Some(1), vec![one("b")])],
        vec![list(None, vec![item(vec![]), one("b")])],
        vec![list(Some(1), vec![item(vec![]), one("b")])],
        vec![list(None, vec![one("b")]), list(None, vec![one("c")])],
        vec![list(Some(1), vec![one("b")]), list(Some(1), vec![one("c")])],
    ] {
        let mut blocks = vec![paragraph("a")];
        blocks.extend(nested);
        survives(&[list(None, vec![item(blocks), one("z")])]);
    }
}

#[test]
fn a_mark_after_a_brace_opens_no_annotation() {
    let highlight = Inline::Highlight(vec![text("x")]);
    let struck = Inline::Strikethrough(vec![text("x")]);
    for marked in [highlight, struck] {
        let source = write(&[Block::Paragraph(vec![text("{"), marked, text("}")])]);
        assert_eq!(source, "{x}");
    }
}

/// A label is raw HTML, which a blank line ends: what followed would be live Markdown.
#[test]
fn a_disclosures_label_is_read_as_written() {
    for label in [
        "R&D AT&T; &amp;",
        "> a",
        "{#id}",
        "{++a++} {==b==}",
        "<b>c</b>",
        "3 < 4",
    ] {
        let source = write(&[Block::Disclosure {
            summary: vec![text(label)],
            open: false,
            body: vec![paragraph("e")],
        }]);
        assert!(!annotates(&source), "{source}");
        let read = doc::build_for_clipboard(&source).expect("shallow");
        let Block::Disclosure { summary, .. } = &read.blocks[0] else {
            panic!("{source}");
        };
        assert_eq!(crate::export::plain_text(summary), label);
    }
}

/// The annotation scan reads mathematics, which the preview does not.
#[test]
fn a_dollar_before_code_does_not_open_it() {
    let code = || Inline::Code {
        text: "a$ {>>b<<}".to_owned(),
        span: (0, 0),
    };
    let link = Inline::Link {
        href: "c$d".to_owned(),
        title: None,
        inner: vec![text("e")],
    };
    for before in [text("costs $"), link] {
        let source = write(&[Block::Paragraph(vec![before, code()])]);
        assert!(!annotates(&source), "{source}");
        assert!(source.contains("\\$"), "{source}");
    }
    let source = write(&[Block::Paragraph(vec![text("$5 "), code(), text(" $")])]);
    assert!(!annotates(&source), "{source}");
    // A price is otherwise left alone.
    assert_eq!(write(&[paragraph("$5 or $6")]), "$5 or $6");
}

#[test]
fn a_disclosures_label_is_one_line() {
    let source = write(&[Block::Disclosure {
        summary: vec![text("a\n\n[b](c)\r\nd")],
        open: false,
        body: vec![paragraph("e")],
    }]);
    assert!(
        source.starts_with("<details>\n<summary>a  [b](c)  d</summary>\n"),
        "{source}"
    );
}

/// Nesting multiplies: every line repeats each container's prefix.
#[test]
fn writing_stops_at_its_limit() {
    let mut blocks = vec![paragraph("a"); 1_000];
    for _ in 0..100 {
        blocks = vec![Block::BlockQuote(blocks)];
    }
    assert!(write(&blocks).len() > 200_000);
    assert_eq!(write::write(&blocks, 100_000), Err(TooLong));
    // A tight item's nested lists are added up before the item is done.
    let one = Block::List {
        start: None,
        items: vec![item(vec![paragraph(&"a".repeat(90_000))])],
    };
    let mut blocks = vec![paragraph("a")];
    blocks.extend(std::iter::repeat_n(one, 1_000));
    let list = [Block::List {
        start: None,
        items: vec![item(blocks)],
    }];
    // Written whole first, it is a hundred megabytes. Counted, not timed, so the ceiling
    // is in characters looked at for each byte of the limit.
    const PER_BYTE: usize = 20;
    let (written, _) = htmlmark::work::within(PER_BYTE * 100_000, || write::write(&list, 100_000));
    assert_eq!(written, Err(TooLong));
    let short = [paragraph("abc")];
    assert_eq!(write::write(&short, 2), Err(TooLong));
    assert_eq!(write::write(&short, 3).as_deref(), Ok("abc"));
}

/// Each character shown, with the formats it is shown in.
fn formatted(inlines: &[Inline], within: u8, out: &mut Vec<(char, u8)>) {
    for inline in inlines {
        let own = match inline {
            Inline::Strong(_) => 1,
            Inline::Emphasis(_) => 2,
            Inline::Strikethrough(_) => 4,
            Inline::Highlight(_) => 8,
            Inline::Superscript(_) => 16,
            Inline::Subscript(_) => 32,
            _ => 0,
        };
        match inline.nested() {
            Some(inner) => formatted(inner, within | own, out),
            None => {
                let shown =
                    crate::export::plain_text(std::slice::from_ref(inline)).replace("…", "...");
                let visible = shown.chars().filter(|c| !c.is_whitespace());
                out.extend(visible.map(|c| (c, within)));
            }
        }
    }
}

/// What has a spelling keeps its formats, nested ones too.
#[test]
fn nested_formats_survive() {
    let strong = |inner| Inline::Strong(inner);
    let emphasis = |inner| Inline::Emphasis(inner);
    for inlines in [
        vec![strong(vec![
            text("a "),
            emphasis(vec![text("b")]),
            text(" c"),
        ])],
        vec![emphasis(vec![
            text("a "),
            strong(vec![text("b")]),
            text(" c"),
        ])],
        vec![Inline::Strikethrough(vec![
            strong(vec![text("a")]),
            text(" b"),
        ])],
        vec![Inline::Highlight(vec![
            text("a "),
            emphasis(vec![text("b")]),
        ])],
        vec![text("a"), strong(vec![text("b")]), text("c")],
        vec![strong(vec![emphasis(vec![text("a")])])],
    ] {
        let source = write(&[Block::Paragraph(inlines.clone())]);
        let read = doc::build_for_clipboard(&source).expect("shallow");
        let [Block::Paragraph(after)] = read.blocks.as_slice() else {
            panic!("not one paragraph: {source}");
        };
        // Which of two formats encloses the other shows nowhere, so it is not compared.
        let (mut asked, mut given) = (Vec::new(), Vec::new());
        formatted(&inlines, 0, &mut asked);
        formatted(after, 0, &mut given);
        assert_eq!(given, asked, "{source}");
    }
}

#[test]
fn an_item_of_several_blocks_keeps_them_apart() {
    let code = Block::CodeBlock {
        lang: None,
        text: "b\n".to_owned(),
    };
    let quote = Block::BlockQuote(vec![paragraph("b")]);
    for second in [paragraph("b"), code, quote] {
        survives(&[Block::List {
            start: None,
            items: vec![
                item(vec![paragraph("a"), second]),
                item(vec![paragraph("z")]),
            ],
        }]);
    }
}

/// A marker before a rule must not become part of it.
#[test]
fn an_item_number_is_one_a_list_may_have() {
    let items = |n: usize| (0..n).map(|_| item(vec![paragraph("a")])).collect();
    let list = Block::List {
        start: Some(u64::MAX),
        items: items(3),
    };
    assert_eq!(write(&[list]), "999999997. a\n999999998. a\n999999999. a");
}

#[test]
fn a_task_without_text_is_still_a_task() {
    let list = Block::List {
        start: None,
        items: vec![ListItem {
            task: Some(false),
            blocks: Vec::new(),
        }],
    };
    let source = write(&[list]);
    assert_eq!(source, "- [ ] &nbsp;");
    let html = crate::htmlclip::copied(&source).expect("has HTML");
    assert!(html.contains("☐"), "{html}");
}

#[test]
fn a_rule_in_an_item_stays_in_it() {
    let list = || Block::List {
        start: None,
        items: vec![item(vec![Block::Rule])],
    };
    survives(&[list(), list()]);
    assert_eq!(write(&[Block::Rule]), "___");
}

#[test]
fn a_task_that_begins_with_a_block_keeps_both() {
    let code = Block::CodeBlock {
        lang: None,
        text: "b\n".to_owned(),
    };
    let nested = Block::List {
        start: None,
        items: vec![item(vec![paragraph("b")])],
    };
    for block in [code, nested] {
        let source = write(&[Block::List {
            start: None,
            items: vec![ListItem {
                task: Some(true),
                blocks: vec![block.clone()],
            }],
        }]);
        let read = doc::build_for_clipboard(&source).expect("shallow");
        let [Block::List { items, .. }] = read.blocks.as_slice() else {
            panic!("not one list: {source}");
        };
        assert_eq!(items[0].task, Some(true), "{source}");
        assert_eq!(items[0].blocks.len(), 2, "{source}");
        assert_eq!(
            std::mem::discriminant(&items[0].blocks[1]),
            std::mem::discriminant(&block),
            "{source}"
        );
    }
}

#[test]
fn a_language_that_is_not_a_word_is_left_out() {
    for lang in ["a b", "\0x", "a`"] {
        let block = Block::CodeBlock {
            lang: Some(lang.to_owned()),
            text: "c\n".to_owned(),
        };
        assert_eq!(write(&[block]), "```\nc\n```", "{lang:?}");
    }
}

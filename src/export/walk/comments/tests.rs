use super::carried;
use crate::export::{doc, Block, ExportDoc, Inline, RenderOptions};

/// A document's structure in one line, so an expectation can state it whole. A comment is
/// `(n)` wherever it stands: among the blocks where it is one, in the text where it is there.
fn shape(blocks: &[Block]) -> String {
    let all: Vec<String> = blocks
        .iter()
        .map(|block| match block {
            Block::Heading { level, inlines, .. } => format!("h{level}<{}>", line(inlines)),
            Block::Paragraph(inlines) => format!("p<{}>", line(inlines)),
            Block::CodeBlock { .. } => "code".to_owned(),
            Block::BlockQuote(inner) => format!("quote{{{}}}", shape(inner)),
            Block::Disclosure { summary, body, .. } => {
                format!("details<{}>{{{}}}", line(summary), shape(body))
            }
            Block::List { start, items } => {
                let items: Vec<String> = items
                    .iter()
                    .map(|item| {
                        let task = match item.task {
                            Some(true) => "x",
                            Some(false) => "o",
                            None => "",
                        };
                        format!("{task}{{{}}}", shape(&item.blocks))
                    })
                    .collect();
                let number = start.map(|n| n.to_string()).unwrap_or_default();
                format!("list{number}[{}]", items.join(" "))
            }
            Block::Table { head, rows, .. } => {
                let row = |cells: &Vec<Vec<Inline>>| {
                    cells.iter().map(|c| line(c)).collect::<Vec<_>>().join("|")
                };
                let rows: Vec<String> = std::iter::once(head).chain(rows).map(row).collect();
                format!("table[{}]", rows.join(";"))
            }
            Block::Rule => "rule".to_owned(),
            Block::Comment { idx } => format!("({idx})"),
        })
        .collect();
    all.join(" ")
}

fn line(inlines: &[Inline]) -> String {
    inlines
        .iter()
        .map(|inline| match inline {
            Inline::Text { text, .. } => text.clone(),
            Inline::Code { text, .. } => format!("`{text}`"),
            Inline::Emphasis(v) => format!("_{}_", line(v)),
            Inline::Strong(v) => format!("*{}*", line(v)),
            Inline::Strikethrough(v) => format!("~{}~", line(v)),
            Inline::Superscript(v) => format!("^{}^", line(v)),
            Inline::Subscript(v) => format!(",{},", line(v)),
            Inline::Highlight(v) => format!("={}=", line(v)),
            Inline::Link { inner, .. } => format!("link<{}>", line(inner)),
            Inline::Image(_) => "image".to_owned(),
            Inline::Break => "/".to_owned(),
            Inline::Anchor(_) => "#".to_owned(),
            Inline::Claim {
                idx, tail, inner, ..
            } => {
                let text = match inner.as_slice() {
                    [] => String::new(),
                    inner => format!("[{}]", line(inner)),
                };
                let comment = if *tail {
                    format!("({idx})")
                } else {
                    String::new()
                };
                text + &comment
            }
        })
        .collect()
}

fn doc_of(md: &str) -> ExportDoc {
    doc::build(md, &RenderOptions::default())
}

pub(in crate::export) fn shape_of(md: &str) -> String {
    shape(&doc_of(md).blocks)
}

/// Everywhere a comment with no claim can stand, each `@` one, and the page it makes
/// (TDD 25.30). `html` and `pdf` put the same documents through their sinks.
pub(in crate::export) const PLACES: &[(&str, &str)] = &[
    // On a line of its own: a block of its own, where it was written.
    ("## Head\n\n@\n\n- item\n", "h2<Head> (0) list[{p<item>}]"),
    ("- a\n- b\n\n@\n\nnext\n", "list[{p<a>} {p<b>}] (0) p<next>"),
    ("one\n\n@\n\ntwo\n", "p<one> (0) p<two>"),
    ("one\n@\ntwo\n", "p<one> (0) p<two>"),
    ("# H\n@\nSecond.\n", "h1<H> (0) p<Second.>"),
    ("@\n# H\n", "(0) h1<H>"),
    ("@\n- a\n", "(0) list[{p<a>}]"),
    ("@\n> q\n", "(0) quote{p<q>}"),
    ("```\ncode\n```\n\n@\n", "code (0)"),
    ("```\ncode\n```\n@\n\nnext\n", "code (0) p<next>"),
    ("---\n\n@\n\n---\n", "rule (0) rule"),
    ("![b](u.png)\n@\n", "p<image> (0)"),
    ("![b](u.png)\n\n@\n\n![b](u.png)\n", "p<image> (0) p<image>"),
    ("|h|i|\n|--|--|\n|c|d|\n@\n", "table[h|i;c|d] (0)"),
    (
        "|h|i|\n|--|--|\n|c|d|\n\n@\n\nnext\n",
        "table[h|i;c|d] (0) p<next>",
    ),
    ("<div>dropped</div>\n\n@\n\nnext\n", "(0) p<next>"),
    ("[r]: http://e.example\n@\n", "(0)"),
    ("    code\n\n@\n\n    code\n", "code (0)"),
    // At either end of the document, and as the whole of it.
    ("@", "(0)"),
    ("@\n\ntext\n", "(0) p<text>"),
    ("text\n\n@\n", "p<text> (0)"),
    ("text\n\n@", "p<text> (0)"),
    ("---\ntitle: x\n---\n@\n\nbody\n", "(0) p<body>"),
    // Directly above a paragraph: part of the paragraph it introduces (TDD 17.68).
    ("First.\n\n@\nSecond.\n", "p<First.> p<(0)Second.>"),
    ("@\nOnly.\n", "p<(0)Only.>"),
    ("> @\n> q\n", "quote{p<(0)q>}"),
    ("- a\n\n  @\n  b\n", "list[{p<a> p<(0)b>}]"),
    ("text\n\n   @\n   indented\n", "p<text> p<(0)indented>"),
    // In a quote or an item, first, last, alone and between its blocks.
    ("> q\n>\n> @\n", "quote{p<q> (0)}"),
    ("> q\n>\n> @\n>\n> r\n", "quote{p<q> (0) p<r>}"),
    ("> @\n", "quote{(0)}"),
    ("> ## H\n>\n> @\n", "quote{h2<H> (0)}"),
    ("> q\n\n@\n", "quote{p<q>} (0)"),
    ("> q\n\n@\n\n> r\n", "quote{p<q>} (0) quote{p<r>}"),
    ("- a\n\n  @\n", "list[{p<a> (0)}]"),
    ("- a\n\n  @\n\nnext\n", "list[{p<a> (0)}] p<next>"),
    ("- a\n\n  @\n\n- b\n", "list[{p<a> (0)} {p<b>}]"),
    ("- a\n\n@\n", "list[{p<a>}] (0)"),
    ("- @\n- b\n", "list[{(0)} {p<b>}]"),
    ("- a\n  @\n  - b\n", "list[{p<a> (0) list[{p<b>}]}]"),
    ("- # H\n\n  @\n", "list[{h1<H> (0)}]"),
    ("- ```\n  c\n  ```\n\n  @\n", "list[{code (0)}]"),
    ("- [ ] @\n", "list[o{(0)}]"),
    ("- [ ] t\n\n  @\n", "list[o{p<t> (0)}]"),
    ("- a\n  - b\n\n    @\n", "list[{p<a> list[{p<b> (0)}]}]"),
    ("- a\n  - b\n\n  @\n", "list[{p<a> list[{p<b>}] (0)}]"),
    ("- a\n  - b\n\n@\n", "list[{p<a> list[{p<b>}]}] (0)"),
    (
        "- a\n\n  > q\n\n  @\n\nnext\n",
        "list[{p<a> quote{p<q>} (0)}] p<next>",
    ),
    (
        "- a\n\n  > q\n  >\n  > @\n\nnext\n",
        "list[{p<a> quote{p<q> (0)}}] p<next>",
    ),
    ("> - a\n>\n>   @\n>\n> b\n", "quote{list[{p<a> (0)}] p<b>}"),
    ("> - a\n>\n> @\n>\n> b\n", "quote{list[{p<a>}] (0) p<b>}"),
    // Between two items: the list stops for it, and counts on after it.
    ("- a\n\n@\n\n- b\n", "list[{p<a>}] (0) list[{p<b>}]"),
    (
        "3. a\n4. b\n\n@\n\n5. c\n",
        "list3[{p<a>} {p<b>}] (0) list5[{p<c>}]",
    ),
    (
        "- a\n  - b\n\n@\n\n  - c\n",
        "list[{p<a> list[{p<b>}] (0) list[{p<c>}]}]",
    ),
    ("1. a\n\n@\n\n   more\n", "list1[{p<a> (0) p<more>}]"),
    // In a disclosure, and in raw HTML, of which the page shows no more than it ever did.
    (
        "<details>\n<summary>S</summary>\n\n@\n\nbody\n\n</details>\n",
        "details<S>{(0) p<body>}",
    ),
    (
        "<details>\n<summary>S</summary>\n\nbody\n\n@\n\n</details>\n",
        "details<S>{p<body> (0)}",
    ),
    (
        "<details>\n<summary>S</summary>\n\nbody\n\n</details>\n\n@\n",
        "details<S>{p<body>} (0)",
    ),
    (
        "<details>\n<summary>S</summary>\n\nbody\n\n</details>\n@\n",
        "details<S>{p<body>} (0)",
    ),
    (
        "<details>\n<summary>S @</summary>\n\nbody\n\n</details>\n",
        "details<S(0)>{p<body>}",
    ),
    (
        "<details>\n<summary>@S</summary>\n\nbody\n\n</details>\n",
        "details<(0)S>{p<body>}",
    ),
    (
        "<details>@\n<summary>S</summary>\nliteral @ text\n</details>\n",
        "details<S>{(0) p<literal  text> (1)}",
    ),
    (
        "<details>\n<summary>S</summary>\nliteral\n@</details>\n\nafter\n",
        "details<S>{p<literal> (0)} p<after>",
    ),
    (
        "<details>\n<summary>S</summary>\nunclosed @\n",
        "p<S> p<unclosed> (0)",
    ),
    (
        "> <details>\n> <summary>S</summary>\n> lit @\n> </details>\n>\n> after\n",
        "quote{details<S>{p<lit> (0)} p<after>}",
    ),
    (
        "- [ ] <details><summary>S</summary>\n\n  @\n\n  </details>\n",
        "list[o{details<S>{(0)}}]",
    ),
    ("<div>a @ b</div>\n\nnext\n", "(0) p<next>"),
    ("<!-- @ -->\n\nnext\n", "(0) p<next>"),
    (
        "<img src=\"x.png\">@<img src=\"y.png\">\n",
        "p<image(0)image>",
    ),
    // In what an export leaves out: front matter, and a link's definition.
    ("---\ntitle: x @\n---\n\nbody\n", "(0) p<body>"),
    ("---\ntitle: x @\n---\n", "(0)"),
    (
        "[r]: http://e.example @\n\ntext [r]\n",
        "(0) p<text link<r>>",
    ),
    // In a heading's own line.
    ("# @\n", "h1<(0)>"),
    ("# H @\n", "h1<H(0)>"),
    ("# @H\n", "h1<(0)H>"),
    ("# H @ #\n", "h1<H(0)>"),
    ("# H @ {#id}\n", "h1<H(0)>"),
    ("H @\n===\n", "h1<H(0)>"),
    ("H\n===@\n", "h1<H(0)>"),
    // In a table: the cell it was in, or the last of its row.
    ("|@h|i|\n|--|--|\n|c|d|\n", "table[(0)h|i;c|d]"),
    ("|h@|i|\n|--|--|\n|c|d|\n", "table[h(0)|i;c|d]"),
    ("|h|i|@\n|--|--|\n|c|d|\n", "table[h|i(0);c|d]"),
    ("|h|i|\n|--|--|@\n|c|d|\n", "table[h|i(0);c|d]"),
    ("|h|i|\n|--|--|@\n", "table[h|i(0)]"),
    ("@|h|i|\n|--|--|\n|c|d|\n", "table[(0)h|i;c|d]"),
    ("|h|i|\n|--|--|\n@|c|d|\n", "table[h|i;(0)c|d]"),
    ("|h|i|\n|--|--|\n|c|@d|\n", "table[h|i;c|(0)d]"),
    ("|h|i|\n|--|--|\n| c @ | d |\n", "table[h|i;c(0)|d]"),
    ("|h|i|\n|--|--|\n| c | @ |\n", "table[h|i;c|(0)]"),
    ("|h|i|\n|--|--|\n|c|d| @\n|e|f|\n", "table[h|i;c|d(0);e|f]"),
    (
        "|h|i|\n|--|--|\n|c|d|over@|\n|e|f|\n",
        "table[h|i;c|d(0);e|f]",
    ),
    ("h | i\n--|--\nc | @\n", "table[h|i;c|(0)]"),
    // Beside a break.
    ("one @\\\ntwo\n", "p<one (0)/two>"),
    ("one @  \ntwo\n", "p<one(0)/two>"),
    ("one\\\n@two\n", "p<one/(0)two>"),
    ("one  \n @ two\n", "p<one/(0)two>"),
    ("one @\ntwo\n", "p<one(0) two>"),
    ("one\n@ two\n", "p<one (0)two>"),
    ("one<br>@ two\n", "p<one/(0) two>"),
    // At either end of a line, and by itself behind a rule's marks.
    ("@text\n", "p<(0)text>"),
    ("text@\n", "p<text(0)>"),
    ("text @", "p<text(0)>"),
    ("- a @\n  - b\n", "list[{p<a(0)> list[{p<b>}]}]"),
    ("- [ ] @t\n- [x] t @\n", "list[o{p<(0)t>} x{p<t(1)>}]"),
    ("***@\n", "rule (0)"),
    ("@***\n", "(0) rule"),
    // Beside and inside each inline construct.
    ("a **b@** c\n", "p<a *b(0)* c>"),
    ("a **@b** c\n", "p<a *(0)b* c>"),
    ("a @**b** c\n", "p<a (0)*b* c>"),
    ("a **b**@ c\n", "p<a *b*(0) c>"),
    ("a **b@d** c\n", "p<a *b(0)d* c>"),
    ("a *b @ **c@** d* e\n", "p<a _b (0) *c(1)* d_ e>"),
    ("a [b](https://e.example)@ c\n", "p<a link<b>(0) c>"),
    ("a @[b](https://e.example) c\n", "p<a (0)link<b> c>"),
    ("a [b@d](https://e.example) c\n", "p<a link<b(0)d> c>"),
    ("a [b](https://e.example \"t@\") c\n", "p<a link<b(0)> c>"),
    ("a [b@](javascript:x) c\n", "p<a b(0) c>"),
    ("a ![b](u.png)@ c\n", "p<a image(0) c>"),
    ("a @![b](u.png) c\n", "p<a (0)image c>"),
    ("a ![b@](u.png) c\n", "p<a image(0) c>"),
    ("a ![@b](u.png) c\n", "p<a image(0) c>"),
    ("a ![b **@d**](u.png) c\n", "p<a image(0) c>"),
    ("a `b`@ c\n", "p<a `b`(0) c>"),
    ("a @`b` c\n", "p<a (0)`b` c>"),
    ("a ==b==@ c\n", "p<a =b=(0) c>"),
    ("a @==b== c\n", "p<a (0)=b= c>"),
    ("a ==b@d== c\n", "p<a =b=(0)=d= c>"),
    ("a ~~**d**@~~\n", "p<a *~d~*(0)>"),
    ("a^b@^ c~@d~\n", "p<a^b^(0) c(1),d,>"),
    ("a &amp;@ b\n", "p<a &(0) b>"),
    ("a -@- b\n", "p<a –(0) b>"),
    ("a \"@q\" b\n", "p<a “(0)q” b>"),
    ("a \\*@ b\n", "p<a *(0) b>"),
    ("a <b>x@</b> c\n", "p<a x(0) c>"),
    (
        "<https://e.example>@ x\n",
        "p<link<https://e.example>(0) x>",
    ),
    ("é@é\n", "p<é(0)é>"),
    // Several, in order.
    ("@@\n", "(0) (1)"),
    ("@\n\n- a\n\n  @\n\nnext\n", "(0) list[{p<a> (1)}] p<next>"),
    ("@ @\n\ntext\n", "(0) (1) p<text>"),
    ("@\n@\nText\n", "(0) (1) p<Text>"),
    ("a @@ b\n", "p<a (0)(1) b>"),
    ("# H\n\n@\n\n@\n\n- b\n", "h1<H> (0) (1) list[{p<b>}]"),
    (
        "- a\n\n@\n\n  @\n\n- b\n",
        "list[{p<a>}] (0) (1) list[{p<b>}]",
    ),
    (
        "- a\n\n  @\n\n@\n\n- b\n",
        "list[{p<a> (0)}] (1) list[{p<b>}]",
    ),
];

/// `md` with each `@` a comment of its own: `note 0;`, `note 1;` and so on.
pub(in crate::export) fn with_notes(md: &str) -> String {
    let mut parts = md.split('@');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for (n, part) in parts.enumerate() {
        out.push_str(&format!("{{>>note {n};<<}}{part}"));
    }
    out
}

/// The comments of `md` that are blocks of their own.
pub(in crate::export) fn blocks_of_their_own(md: &str) -> Vec<usize> {
    fn collect(blocks: &[Block], out: &mut Vec<usize>) {
        for block in blocks {
            match block {
                Block::Comment { idx } => out.push(*idx),
                Block::BlockQuote(inner) | Block::Disclosure { body: inner, .. } => {
                    collect(inner, out);
                }
                Block::List { items, .. } => items.iter().for_each(|i| collect(&i.blocks, out)),
                Block::Heading { .. }
                | Block::Paragraph(_)
                | Block::CodeBlock { .. }
                | Block::Table { .. }
                | Block::Rule => {}
            }
        }
    }
    let mut out = Vec::new();
    collect(&doc_of(md).blocks, &mut out);
    out
}

#[test]
fn a_comment_is_placed_once_where_it_was_written() {
    for (md, expected) in PLACES {
        for source in [with_notes(md), with_notes(&md.replace('\n', "\r\n"))] {
            let doc = doc_of(&source);
            assert_eq!(shape(&doc.blocks), *expected, "{source:?}");
            let all: Vec<usize> = (0..doc.annotations.len()).collect();
            assert_eq!(all.len(), md.matches('@').count(), "{source:?}");
            assert_eq!(carried(&doc.blocks), all, "{source:?}");
        }
    }
}

/// Every kind of block, as Markdown and as its shape.
const BLOCKS: &[(&str, &str)] = &[
    ("# H", "h1<H>"),
    ("H\n---", "h2<H>"),
    ("text **b**", "p<text *b*>"),
    ("- a\n- b", "list[{p<a>} {p<b>}]"),
    ("- a\n  - b", "list[{p<a> list[{p<b>}]}]"),
    ("- [ ] t", "list[o{p<t>}]"),
    ("7. n", "list7[{p<n>}]"),
    ("> q", "quote{p<q>}"),
    ("| h |\n|---|\n| c |", "table[h;c]"),
    ("```\nf\n```", "code"),
    ("***", "rule"),
    ("![i](u.png)", "p<image>"),
    (
        "<details>\n<summary>S</summary>\n\nd\n\n</details>",
        "details<S>{p<d>}",
    ),
];

/// A container, as the marks its first line and its other lines begin with, what goes above
/// and below, and its shape around `{}`.
struct Around {
    first: &'static str,
    rest: &'static str,
    above: &'static str,
    below: &'static str,
    shape: (&'static str, &'static str),
}

const fn around(
    first: &'static str,
    rest: &'static str,
    shape: (&'static str, &'static str),
) -> Around {
    Around {
        first,
        rest,
        above: "",
        below: "",
        shape,
    }
}

const CONTAINERS: &[Around] = &[
    around("", "", ("", "")),
    around("> ", "> ", ("quote{", "}")),
    around("- ", "  ", ("list[{", "}]")),
    around("1. ", "   ", ("list1[{", "}]")),
    around("- [x] ", "  ", ("list[x{", "}]")),
    around("> - ", ">   ", ("quote{list[{", "}]}")),
    around("- > ", "  > ", ("list[{quote{", "}}]")),
    Around {
        first: "",
        rest: "",
        above: "<details>\n<summary>S</summary>\n\n",
        below: "\n</details>\n",
        shape: ("details<S>{", "}"),
    },
];

impl Around {
    fn holding(&self, body: &str) -> String {
        let mut out = self.above.to_owned();
        for (n, line) in body.lines().enumerate() {
            let mark = if n == 0 { self.first } else { self.rest };
            out.push_str(format!("{mark}{line}").trim_end());
            out.push('\n');
        }
        out + self.below
    }

    fn shape_of(&self, blocks: &[&str]) -> String {
        format!("{}{}{}", self.shape.0, blocks.join(" "), self.shape.1)
    }
}

/// A comment on its own line is beside its neighbours and no part of them: before, between
/// and after every pair of blocks, in every container.
#[test]
fn a_comment_of_its_own_is_beside_every_block_in_every_container() {
    let mut read = 0;
    for container in CONTAINERS {
        for (a, a_shape) in BLOCKS {
            for (b, b_shape) in BLOCKS {
                // Two numbered lists are one with a comment between them, which has its case in
                // `PLACES`.
                if (*a, *b) == ("7. n", "7. n") {
                    continue;
                }
                // Two bullet lists with no comment between them are one.
                let is_one_list = a.starts_with("- ") && b.starts_with("- ");
                for (is_between, body, blocks) in [
                    (
                        false,
                        format!("@\n\n{a}\n\n{b}"),
                        vec!["(0)", a_shape, b_shape],
                    ),
                    (
                        true,
                        format!("{a}\n\n@\n\n{b}"),
                        vec![*a_shape, "(0)", *b_shape],
                    ),
                    (
                        false,
                        format!("{a}\n\n{b}\n\n@"),
                        vec![*a_shape, *b_shape, "(0)"],
                    ),
                    (
                        true,
                        format!("{a}\n\n@\n\n@\n\n{b}"),
                        vec![*a_shape, "(0)", "(1)", *b_shape],
                    ),
                ] {
                    if is_one_list && !is_between {
                        continue;
                    }
                    // A task's box needs text on its line.
                    if container.first.contains("[x]") && !body.starts_with("text") {
                        continue;
                    }
                    // Without the comment nothing is left on the marker's line, and an item
                    // that begins with a blank line ends at it, in the preview as here.
                    let is_item = !container.first.is_empty() && !container.first.ends_with("> ");
                    if is_item && body.starts_with('@') {
                        continue;
                    }
                    let md = with_notes(&container.holding(&body));
                    assert_eq!(shape_of(&md), container.shape_of(&blocks), "{md:?}");
                    read += 1;
                }
            }
        }
    }
    assert!(read > 4_000, "only {read} documents were read");
}

/// Every inline construct with a comment before, within and after it, and what it makes.
const RUNS: &[(&str, &str)] = &[
    ("@a", "(0)a"),
    ("a@b", "a(0)b"),
    ("a@", "a(0)"),
    ("x @**b** y", "x (0)*b* y"),
    ("x **b@c** y", "x *b(0)c* y"),
    ("x **b**@ y", "x *b*(0) y"),
    ("x *@b* y", "x _(0)b_ y"),
    ("x @`c` y", "x (0)`c` y"),
    ("x `c`@ y", "x `c`(0) y"),
    ("x @[l](https://e.example) y", "x (0)link<l> y"),
    ("x [l@m](https://e.example) y", "x link<l(0)m> y"),
    ("x [l](https://e.example)@ y", "x link<l>(0) y"),
    ("x @![i](u.png) y", "x (0)image y"),
    ("x ![i@](u.png) y", "x image(0) y"),
    ("x ![i](u.png)@ y", "x image(0) y"),
    ("x ==m@n== y", "x =m=(0)=n= y"),
    ("x ~~s~~@ y", "x ~s~(0) y"),
    ("x &amp;@ y", "x &(0) y"),
    ("@@x", "(0)(1)x"),
];

#[test]
fn a_comment_in_a_line_stays_at_its_point_in_every_kind_of_line() {
    let lines: &[(&str, &str, (&str, &str))] = &[
        ("", "\n", ("p<", ">")),
        ("## ", "\n", ("h2<", ">")),
        ("", "\n===\n", ("h1<", ">")),
        ("> ", "\n", ("quote{p<", ">}")),
        ("- ", "\n", ("list[{p<", ">}]")),
        ("- a\n\n  ", "\n", ("list[{p<a> p<", ">}]")),
        ("4. ", "\n5. z\n", ("list4[{p<", ">} {p<z>}]")),
        ("- [ ] ", "\n", ("list[o{p<", ">}]")),
        ("- ", "\n  - z\n", ("list[{p<", "> list[{p<z>}]}]")),
        (
            "| ",
            " | z |\n|---|---|\n| z | z |\n",
            ("table[", "|z;z|z]"),
        ),
        (
            "| z | z |\n|---|---|\n| z | ",
            " |\n",
            ("table[z|z;z|", "]"),
        ),
        (
            "<details>\n<summary>S</summary>\n\n",
            "\n\n</details>\n",
            ("details<S>{p<", ">}"),
        ),
        // Between two lines of one paragraph, and beside a hard break.
        ("one\n", "\ntwo\n", ("p<one ", " two>")),
        ("one\\\n", "\\\ntwo\n", ("p<one/", "/two>")),
        ("one  \n", "  \ntwo\n", ("p<one/", "/two>")),
    ];
    for (before, after, (open, close)) in lines {
        for (run, expected) in RUNS {
            let md = with_notes(&format!("{before}{run}{after}"));
            assert_eq!(shape_of(&md), format!("{open}{expected}{close}"), "{md:?}");
        }
    }
}

/// A highlight's note and a suggested edit's follow the text they are about, and are placed
/// where it ended when the page highlights none of it.
#[test]
fn a_claims_comment_is_carried_whatever_the_claim_is_over() {
    const NOTE: &str = "{>>n<<}";
    for (md, expected) in [
        ("{==a==}! b", "p<[a](0) b>"),
        (
            "{++a++}! {--b--}! {~~c~>d~~}!",
            "p<[a](0) [b](1) [c][d](2)>",
        ),
        ("{~~c~>~~}! {~~~>d~~}!", "p<[c](0) [d](1)>"),
        ("# {==a==}!\n\n- b", "h1<[a](0)> list[{p<b>}]"),
        ("| {==a==}! |\n|---|\n| {--b--}! |", "table[[a](0);[b](1)]"),
        ("[{==a==}!](https://e.example) b", "p<link<[a](0)> b>"),
        // Over nothing drawn as text.
        ("a {==![i](u.png)==}! b", "p<a image(0) b>"),
        (
            "# H\n\n{==![i](u.png)==}!\n\n- b",
            "h1<H> p<image(0)> list[{p<b>}]",
        ),
        ("# H\n\n{++++}!\n\n- b", "h1<H> (0) list[{p<b>}]"),
        ("![{==i==}!](u.png) b", "p<image(0) b>"),
        ("---\nt: {==a==}!\n---\n\nb", "(0) p<b>"),
        (
            "<details>\n<summary>{==S==}!</summary>\n{==lit==}!\n</details>",
            "details<S(0)>{p<lit> (1)}",
        ),
        // One of each kind keeps the order they were written in.
        (
            "{==![i](u.png)==}! {>>p<<} {==a==}!",
            "p<image(0) (1) [a](2)>",
        ),
    ] {
        let source = md.replace('!', NOTE).replace(&format!("{NOTE}["), "![");
        let doc = doc_of(&source);
        assert_eq!(shape(&doc.blocks), expected, "{source:?}");
        let all: Vec<usize> = (0..doc.annotations.len()).collect();
        assert_eq!(carried(&doc.blocks), all, "{source:?}");
    }
}

/// A highlight with no comment over nothing drawn as text puts nothing on the page.
#[test]
fn a_bare_highlight_over_an_image_adds_nothing() {
    assert_eq!(shape_of("a {==![i](u.png)==} b\n"), "p<a image b>");
}

/// TDD 17.77: what is copied is the document without its comments, wherever they stood.
#[test]
fn a_copy_is_the_same_with_a_comment_anywhere_and_with_none() {
    for (md, _) in PLACES {
        let source = with_notes(md);
        let cleaned = crate::annotate::extract(&source).cleaned;
        let copy = doc::build_for_clipboard(&source).expect("within every limit");
        assert_eq!(
            Some(&copy),
            doc::build_for_clipboard(&cleaned).as_ref(),
            "{md:?}"
        );
        assert_eq!(carried(&copy.blocks), [0usize; 0], "{md:?}");
    }
}

/// A document is untrusted, and can hold any number of comments, on one line or nested.
#[test]
fn placing_comments_is_linear_in_the_document() {
    const SPAN: u32 = 8;
    const SMALL: usize = 500;
    const CEILING: std::time::Duration = std::time::Duration::from_secs(10);
    for (unit, end) in [
        ("{>>n<<}", "\n"),
        ("{>>n<<} ", "text\n"),
        ("- a\n\n  {>>n<<}\n\n{>>n<<}\n\n", ""),
        ("> {>>n<<}\n\n", ""),
        ("a {>>n<<}\\\n", "b\n"),
    ] {
        let (small, large) = (
            unit.repeat(SMALL) + end,
            unit.repeat(SMALL * SPAN as usize) + end,
        );
        let run = |md: &str| {
            std::hint::black_box(doc_of(md));
        };
        let growth =
            crate::testtiming::matched_growth(SPAN, || run(&small), || run(&large), CEILING);
        assert!(
            growth.is_linear(),
            "{unit:?}: {growth:?}: {:.1}",
            growth.ratio()
        );
    }
}

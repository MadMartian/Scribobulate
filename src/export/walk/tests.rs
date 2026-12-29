//! A source line break in the export model follows CommonMark (TDD 2.20): a soft break
//! is a space, a hard break is the one [`Inline::Break`] a sink draws as a line break.

use crate::export::{doc, Block, ExportDoc, Inline, RenderOptions};

fn doc_of(md: &str) -> ExportDoc {
    doc::build(md, &RenderOptions::default())
}

/// Every inline of every block, flattened, so an assertion can ask about the whole
/// document whatever container its text sits in.
fn inlines(blocks: &[Block]) -> Vec<Inline> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Heading { inlines: v, .. } | Block::Paragraph(v) => out.extend(v.clone()),
            Block::BlockQuote(inner) => out.extend(inlines(inner)),
            Block::Disclosure { summary, body, .. } => {
                out.extend(summary.clone());
                out.extend(inlines(body));
            }
            Block::List { items, .. } => {
                for item in items {
                    out.extend(inlines(&item.blocks));
                }
            }
            Block::Table { head, rows, .. } => {
                for cell in head.iter().chain(rows.iter().flatten()) {
                    out.extend(cell.clone());
                }
            }
            Block::CodeBlock { .. } | Block::Rule | Block::Comment { .. } => {}
        }
    }
    out
}

fn break_count(md: &str) -> usize {
    inlines(&doc_of(md).blocks)
        .iter()
        .filter(|i| matches!(i, Inline::Break))
        .count()
}

fn plain(md: &str) -> String {
    crate::export::plain_text(&inlines(&doc_of(md).blocks))
}

/// Every fixture under both line endings: a Windows checkout reads each source line
/// break as `\r\n`, which pulldown-cmark reports as the same break event with a
/// two-byte range (MEASURED 0.13.4), so the export must not differ by ending.
fn both_endings(md: &str) -> [String; 2] {
    [md.to_string(), md.replace('\n', "\r\n")]
}

#[test]
fn a_soft_break_exports_as_a_space_in_every_container() {
    for fixture in [
        "Line one\nLine two\n",
        "- first\n  second\n- next\n",
        "- loose\n  wrap\n\n- next\n",
        "> quoted\n> wrap\n",
        "**bold**\n`code`\n[link](https://example.com)\n",
    ] {
        for md in both_endings(fixture) {
            assert_eq!(
                break_count(&md),
                0,
                "a soft break is not a line break: {md:?}"
            );
        }
    }
    for (fixture, shown) in [
        ("Line one\nLine two\n", "Line one Line two"),
        ("- first\n  second\n- next\n", "first second"),
        ("> quoted\n> wrap\n", "quoted wrap"),
        (
            "**bold**\n`code`\n[link](https://example.com)\n",
            "bold code link",
        ),
    ] {
        for md in both_endings(fixture) {
            let text = plain(&md);
            assert!(text.contains(shown), "{md:?} exported {text:?}");
            assert!(!text.contains('\r'), "{md:?} exported {text:?}");
        }
    }
}

#[test]
fn a_hard_break_still_exports_as_a_line_break() {
    for fixture in [
        "two spaces  \nnext\n",
        "backslash\\\nnext\n",
        "- item\\\n  next\n",
    ] {
        for md in both_endings(fixture) {
            assert_eq!(break_count(&md), 1, "{md:?}");
        }
    }
}

#[test]
fn a_soft_break_keeps_the_claim_mapper_counting_one_rendered_char() {
    // The space stands where the break's one rendered char stood, so every span after
    // it keeps its position (the claim mapper counts in the same units as the preview).
    for md in both_endings("ab\ncd\n") {
        let doc = doc_of(&md);
        let spans: Vec<(i32, i32)> = inlines(&doc.blocks)
            .iter()
            .filter_map(|i| match i {
                Inline::Text { span, .. } => Some(*span),
                _ => None,
            })
            .collect();
        assert_eq!(spans, vec![(0, 2), (2, 3), (3, 5)], "{md:?}");
    }
}

/// A `<br>` is the same one break (TDD 2.20), a cell's included, whatever follows the tag.
#[test]
fn a_break_tag_exports_as_a_line_break() {
    for fixture in [
        "a<br>b\n",
        "a<BR />b\n",
        "a<br>\nb\n",
        "- a<br>b\n",
        "> a<br>b\n",
        "| h |\n| - |\n| a<br>b |\n",
    ] {
        for md in both_endings(fixture) {
            assert_eq!(break_count(&md), 1, "{md:?}");
            assert!(plain(&md).ends_with("a b"), "{md:?}: {:?}", plain(&md));
        }
    }
    assert_eq!(break_count("a<br><br>b"), 2);
    assert_eq!(break_count("a<br>\n\nb"), 0, "one that ends its block");
    assert_eq!(break_count("`a<br>b` \\<br> <brx>"), 0);
}

/// The model's blocks in order: a disclosure as `>LABEL(body)`, an image as `*`, an anchor
/// as `#name`, and text as itself.
fn order(blocks: &[Block]) -> String {
    let inline = |i: &Inline| match i {
        Inline::Image(_) => "*".to_string(),
        Inline::Anchor(name) => format!("#{name}"),
        other => crate::export::plain_text(std::slice::from_ref(other)),
    };
    blocks
        .iter()
        .map(|block| match block {
            Block::Disclosure { summary, body, .. } => {
                format!(">{}({})", crate::export::plain_text(summary), order(body))
            }
            Block::List { items, .. } => items.iter().map(|i| order(&i.blocks)).collect(),
            Block::BlockQuote(inner) => order(inner),
            Block::Heading { inlines, .. } | Block::Paragraph(inlines) => {
                inlines.iter().map(inline).collect()
            }
            Block::Table { .. } | Block::CodeBlock { .. } | Block::Rule | Block::Comment { .. } => {
                String::new()
            }
        })
        .collect()
}

/// **An image or an anchor exports on the side of a disclosure's tags the document wrote
/// it** (TDD 2.26g, 25.1). They were all placed ahead of every tag of their event, and an
/// image inside a block left it unable to end.
#[test]
fn raw_html_sharing_an_event_with_a_disclosure_exports_in_document_order() {
    let cases = [
        (
            "<details>\n<summary>S</summary>\n\nb\n\n</details>\n<img src=\"n.png\">\n<a id=\"x\"></a>\n\nE\n",
            ">S(b)*#xE",
        ),
        (
            "<details>\n<summary>S</summary>\n<a id=\"x\"></a>\n<img src=\"n.png\">\n\nb\n\n</details>\n\nE\n",
            ">S(#x*b)E",
        ),
        (
            "<details><summary>S</summary>a<img src=\"n.png\">b</details><img src=\"n.png\">\n\nE\n",
            ">S(a*b)*E",
        ),
        (
            "<details>\n<summary>S</summary>\n\nb\n\n<img src=\"n.png\">\n\nc\n\n</details>\n\nE\n",
            ">S(b*c)E",
        ),
        (
            "<details>\n<summary>S</summary>\n\nb\n\n</details>\n<img src=\"n.png\">\n<details>\n<summary>T</summary>\n\nc\n\n</details>\n",
            ">S(b)*>T(c)",
        ),
        (
            "> <details>\n> <summary>S</summary>\n>\n> b\n>\n> </details>\n> <img src=\"n.png\">\n\nE\n",
            ">S(b)*E",
        ),
        (
            "- <details>\n  <summary>S</summary>\n\n  b\n\n  </details>\n  <img src=\"n.png\">\n\nE\n",
            ">S(b)*E",
        ),
        // What a summary holds beside its label stands above the block, as in the preview.
        // The label itself is the summary's source, tags and all.
        (
            "<details>\n<summary><img src=\"n.png\"><a id=\"x\"></a>S</summary>\n\nb\n\n</details>\n\nE\n",
            "*#x><img src=\"n.png\"><a id=\"x\"></a>S(b)E",
        ),
        // A block that is never closed groups nothing, and its label stands where it began.
        (
            "<details>\n<img src=\"n.png\">\n<summary>S</summary>\n\nb\n",
            "S*b",
        ),
        ("<img src=\"n.png\">\n\nE\n", "*E"),
    ];
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(md, want)| {
            let got = order(&doc_of(md).blocks);
            (got != *want).then(|| format!("{got} for {want} in {md:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// A `<picture>` a closing tag cuts in two is one image on each side of it, not one image
/// whose fallback the block took with it.
#[test]
fn a_picture_a_disclosure_tag_cuts_exports_on_both_sides() {
    let opts = RenderOptions {
        allow_unsafe_images: true,
        ..RenderOptions::default()
    };
    let md = "<details>\n<summary>S</summary>\n\nb\n\n<picture>\n\
              <source srcset=\"https://example.com/a.png\">\n</details>\n\
              <img src=\"https://example.com/b.png\">\n</picture>\n\nE\n";
    assert_eq!(order(&doc::build(md, &opts).blocks), ">S(b*)*E");
}

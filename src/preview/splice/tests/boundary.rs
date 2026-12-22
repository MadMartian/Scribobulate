//! The splice's lower boundary: what follows the toggled block, and the case where
//! nothing does.
//!
//! The separator below a block is written by the block AFTER it, so its length depends
//! on what that is: a paragraph takes a full gap, a list's next item one newline, and the
//! end of the document none. Every fixture in [`super`] has a heading or a paragraph
//! below its block, which all want the same length, so a splice that assumed that length
//! passed all of them.

use crate::fold::FoldState;
use gtk::prelude::*;

/// One rendered buffer, reduced to what a reader could tell apart: every character with
/// the names of the tags on it, and every anchored child's type and position.
#[derive(Debug, PartialEq)]
struct Drawn {
    chars: Vec<(char, Vec<String>)>,
    children: Vec<(i32, &'static str)>,
}

fn drawn(buf: &gtk::TextBuffer, anchored: &[(gtk::TextChildAnchor, gtk::Widget)]) -> Drawn {
    let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
    let chars = text
        .chars()
        .zip(0..)
        .map(|(c, offset)| {
            let mut names: Vec<String> = buf
                .iter_at_offset(offset)
                .tags()
                .iter()
                .map(|tag| tag.name().map(String::from).unwrap_or_default())
                .collect();
            names.sort();
            (c, names)
        })
        .collect();
    let children = anchored
        .iter()
        .map(|(anchor, widget)| {
            assert!(!anchor.is_deleted(), "a listed anchor is in the buffer");
            (
                buf.iter_at_child_anchor(anchor).offset(),
                widget.type_().name(),
            )
        })
        .collect();
    Drawn { chars, children }
}

/// The first place two renders differ, short enough to read in a failure list.
fn difference(spliced: &Drawn, fresh: &Drawn) -> Option<String> {
    if spliced == fresh {
        return None;
    }
    if spliced.chars.len() != fresh.chars.len() {
        return Some(format!(
            "{} characters against {}",
            spliced.chars.len(),
            fresh.chars.len()
        ));
    }
    let at = spliced
        .chars
        .iter()
        .zip(&fresh.chars)
        .position(|(a, b)| a != b);
    Some(match at {
        Some(at) => format!(
            "offset {at}: {:?} against {:?}",
            spliced.chars[at], fresh.chars[at]
        ),
        None => format!(
            "children {:?} against {:?}",
            spliced.children, fresh.children
        ),
    })
}

/// How many times each block is toggled. Four is two full round trips, so an error that
/// only accumulates on a second visit to the same fold state is reached.
const TOGGLES: usize = 4;

/// Toggle every disclosure of `md` in turn through the splice, [`TOGGLES`] times each on
/// ONE buffer, and compare the buffer with a full render after every toggle.
///
/// Returns each toggle that was refused or came out different, rather than stopping at
/// the first, so a failure shows which shapes are affected.
fn splice_failures(name: &str, md: &str) -> Vec<String> {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures");
    let render = |folds: &FoldState| {
        crate::preview::build::build_render_products_with_theme(
            None,
            md,
            Some(&fixtures),
            1.0,
            false,
            crate::theme::active(),
            folds,
        )
    };
    let spans = crate::renderer::disclosure::scan_document(
        md,
        crate::renderer::frontmatter::Show::AsDisclosure,
    );
    assert!(!spans.is_empty(), "{name}: the fixture holds a disclosure");

    let mut failures = Vec::new();
    for (index, span) in spans.iter().enumerate() {
        let key = span.fold_key();
        let mut folds = FoldState::default();
        let starting = render(&folds);
        let buf = starting.buf;
        let mut anchored = starting.anchored;
        let mut extents = starting.maps.disclosure_extents;
        for toggle in 1..=TOGGLES {
            folds.toggle(key);
            let prepared = crate::preview::build::Prepared::new(
                None,
                md,
                Some(&fixtures),
                1.0,
                false,
                crate::theme::active(),
                &folds,
            );
            let outcome = match crate::preview::splice::splice(
                &buf, None, &anchored, &extents, &prepared, key,
            ) {
                Ok(outcome) => outcome,
                Err(refusal) => {
                    failures.push(format!(
                        "{name}, block {index}, toggle {toggle}: {refusal:?}, {} characters \
                             in the buffer against {}",
                        buf.char_count(),
                        render(&folds).buf.char_count()
                    ));
                    break;
                }
            };
            let full = render(&folds);
            if let Some(what) = difference(
                &drawn(&buf, &outcome.merged_anchored),
                &drawn(&full.buf, &full.anchored),
            ) {
                failures.push(format!("{name}, block {index}, toggle {toggle}: {what}"));
            }
            anchored = outcome.merged_anchored;
            extents = outcome.products.maps.disclosure_extents;
        }
    }
    failures
}

pub(super) fn assert_every_toggle_splices(cases: &[(&str, &str)]) {
    let failures: Vec<String> = cases
        .iter()
        .flat_map(|(name, md)| splice_failures(name, md))
        .collect();
    assert!(
        failures.is_empty(),
        "every toggle must take the splice and leave what a full render leaves:\n{}",
        failures.join("\n")
    );
}

/// **A disclosure that ends the document splices like any other** (TDD 2.26i).
#[gtktest::test]
fn a_block_that_ends_the_document_splices_in_both_directions() {
    assert_every_toggle_splices(&[
        (
            "paragraph body",
            "intro\n\n<details>\n<summary>S</summary>\n\nbody\n\n</details>\n",
        ),
        (
            "no newline at the end of the file",
            "intro\n\n<details>\n<summary>S</summary>\n\nbody\n\n</details>",
        ),
        (
            "trailing blank lines",
            "intro\n\n<details>\n<summary>S</summary>\n\nbody\n\n</details>\n\n\n\n",
        ),
        (
            "open in the source",
            "intro\n\n<details open>\n<summary>S</summary>\n\nbody\n\n</details>\n",
        ),
        (
            "the whole document",
            "<details>\n<summary>S</summary>\n\nbody\n\n</details>\n",
        ),
        (
            "empty body",
            "intro\n\n<details>\n<summary>S</summary>\n\n</details>\n",
        ),
        (
            "nested, both ending the document",
            "intro\n\n<details open>\n<summary>Outer</summary>\n\nouter body\n\n\
             <details open>\n<summary>Inner</summary>\n\ninner body\n\n</details>\n\n\
             </details>\n",
        ),
        (
            "nested and nothing else",
            "<details open>\n<summary>Outer</summary>\n\n\
             <details>\n<summary>Inner</summary>\n\ninner body\n\n</details>\n\n\
             </details>\n",
        ),
        (
            "table",
            "intro\n\n<details>\n<summary>S</summary>\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n\
             </details>\n",
        ),
        (
            "list",
            "intro\n\n<details>\n<summary>S</summary>\n\n- one\n- two\n  - nested\n\n</details>\n",
        ),
        (
            "code block",
            "intro\n\n<details>\n<summary>S</summary>\n\n```rust\nfn f() {}\n\nlet x = 1;\n```\n\n\
             </details>\n",
        ),
        (
            "image",
            "intro\n\n<details>\n<summary>S</summary>\n\n![logo](logo.png)\n\n</details>\n",
        ),
        (
            "rule",
            "intro\n\n<details>\n<summary>S</summary>\n\nbody\n\n***\n\n</details>\n",
        ),
        (
            "heading",
            "intro\n\n<details>\n<summary>S</summary>\n\n## Hidden\n\n</details>\n",
        ),
        (
            "quoted",
            "intro\n\n> <details>\n> <summary>S</summary>\n>\n> body\n>\n> </details>\n",
        ),
        (
            "in the last list item",
            "- one\n- <details>\n  <summary>S</summary>\n\n  body\n\n  </details>\n",
        ),
        (
            "followed only by source that draws nothing",
            "intro\n\n<details>\n<summary>S</summary>\n\nbody\n\n</details>\n\n<!-- note -->\n\n\
             [ref]: https://example.invalid/\n",
        ),
        ("front matter and nothing else", "---\ntitle: T\n---\n"),
    ]);
}

/// **And so does one followed by a block that takes a shorter gap than a paragraph does**,
/// or whose own text begins with newlines.
#[gtktest::test]
fn a_block_splices_whatever_separator_the_next_block_takes() {
    assert_every_toggle_splices(&[
        (
            "next list item",
            "- <details>\n  <summary>S</summary>\n\n  body\n\n  </details>\n- two\n",
        ),
        (
            "second paragraph of its own list item",
            "- <details>\n  <summary>S</summary>\n\n  body\n\n  </details>\n\n  more\n- two\n",
        ),
        (
            "list nested in its own item",
            "- <details>\n  <summary>S</summary>\n\n  body\n\n  </details>\n\n  - nested\n",
        ),
        (
            "adjacent disclosure",
            "<details>\n<summary>A</summary>\n\nbody\n\n</details>\n\n\
             <details>\n<summary>B</summary>\n\nbody\n\n</details>\n",
        ),
        (
            "text after a nested block, inside the outer one",
            "<details open>\n<summary>Outer</summary>\n\n\
             <details>\n<summary>Inner</summary>\n\ninner body\n\n</details>\n\n\
             outer tail\n\n</details>\n",
        ),
        (
            "code block opening with blank lines",
            "<details>\n<summary>S</summary>\n\nbody\n\n</details>\n\n```rust\n\n\nfn f() {}\n```\n",
        ),
        (
            "table",
            "<details>\n<summary>S</summary>\n\nbody\n\n</details>\n\n| a |\n|---|\n| 1 |\n",
        ),
        (
            "rule",
            "<details>\n<summary>S</summary>\n\nbody\n\n</details>\n\n***\n\ntail\n",
        ),
        (
            "image",
            "<details>\n<summary>S</summary>\n\nbody\n\n</details>\n\n![logo](logo.png)\n",
        ),
        (
            "quote",
            "<details>\n<summary>S</summary>\n\nbody\n\n</details>\n\n> quoted\n",
        ),
        (
            "heading",
            "<details>\n<summary>S</summary>\n\nbody\n\n</details>\n\n## After\n",
        ),
    ]);
}

//! Raw HTML that shares its event with a disclosure's tags (TDD 2.7, 2.17b, 2.23, 2.26).
//!
//! With no blank line between them, a closing `</details>` and the raw HTML below it
//! arrive in ONE event, so an event is not hidden or shown as a whole. MEASURED before the
//! tags were replayed in order: an image or a named anchor below a CLOSED block vanished,
//! and one inside a closed block's own opening event was drawn, and fetched, above it.

use super::build::{build_render_products_with_theme, RenderProducts};
use crate::fold::FoldState;
use crate::renderer::{disclosure, frontmatter};
use gtk::prelude::*;

/// `md` rendered with every block in `toggled` (document order) in the state the
/// document did NOT ask for.
pub(super) fn render(md: &str, toggled: &[usize]) -> RenderProducts {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures");
    let spans = disclosure::scan_document(md, frontmatter::Show::AsDisclosure);
    let mut folds = FoldState::default();
    for &index in toggled {
        folds.toggle(spans[index].fold_key());
    }
    build_render_products_with_theme(
        None,
        md,
        Some(&fixtures),
        1.0,
        false,
        crate::theme::active(),
        &folds,
    )
}

/// What the page shows, in order: `>` for a disclosure's toggle, `*` for an image, and
/// every capital letter of the text but a closed block's preview, which quotes the body it
/// hides. The fixtures write a block's label and any text the order is asked about in
/// capitals and everything else in small letters.
pub(super) fn shown(products: &RenderProducts) -> String {
    let buf = &products.buf;
    let is_toggle = |offset: i32| {
        products.disclosure_toggles.iter().any(|t| {
            products.anchored.iter().any(|(anchor, widget)| {
                *widget == *t.toggle.upcast_ref::<gtk::Widget>()
                    && buf.iter_at_child_anchor(anchor).offset() == offset
            })
        })
    };
    let preview = buf
        .tag_table()
        .lookup(crate::tags::TagName::DisclosurePreview.name())
        .expect("the preview's tag exists");
    buf.slice(&buf.start_iter(), &buf.end_iter(), true)
        .chars()
        .zip(0..)
        .filter_map(|(c, offset)| match c {
            '\u{fffc}' if is_toggle(offset) => Some('>'),
            '\u{fffc}' => Some('*'),
            c => (c.is_ascii_uppercase() && !buf.iter_at_offset(offset).has_tag(&preview))
                .then_some(c),
        })
        .collect()
}

/// A document, which of its blocks to toggle, and what the page must then show.
type Case = (
    &'static str,
    &'static str,
    &'static [(&'static [usize], &'static str)],
);

fn assert_shown(cases: &[Case]) {
    let failures: Vec<String> = cases
        .iter()
        .flat_map(|(name, md, states)| {
            states.iter().filter_map(move |(toggled, want)| {
                let got = shown(&render(md, toggled));
                (got != *want).then(|| format!("{name}, toggled {toggled:?}: {got} for {want}"))
            })
        })
        .collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// **The reported defect**, in every place the shared event can sit: what follows the
/// closing tag is on the page whatever the block's state, once, and in the document's
/// order.
#[gtktest::test]
fn an_image_beside_a_closed_block_is_drawn_where_the_document_puts_it() {
    assert_shown(&[
        (
            "below",
            "<details>\n<summary>S</summary>\n\nb\n\n</details>\n<img src=\"logo.png\">\n\nE\n",
            &[(&[], ">S*E"), (&[0], ">S*E")],
        ),
        (
            "below, on the tag's own line",
            "<details>\n<summary>S</summary>\n\nb\n\n</details><img src=\"logo.png\">\n\nE\n",
            &[(&[], ">S*E"), (&[0], ">S*E")],
        ),
        (
            "several, with text between them",
            "<details>\n<summary>S</summary>\n\nb\n\n</details>\n<img src=\"logo.png\">\nT\n\
             <img src=\"wide.png\">\nU\n\nE\n",
            &[(&[], ">S*T*UE"), (&[0], ">S*T*UE")],
        ),
        (
            "above an opening tag",
            "<img src=\"logo.png\">\n<details>\n<summary>S</summary>\n\nb\n\n</details>\n\nE\n",
            &[(&[], "*>SE"), (&[0], "*>SE")],
        ),
        (
            "between two blocks",
            "<details>\n<summary>S</summary>\n\nb\n\n</details>\n<img src=\"logo.png\">\n\
             <details>\n<summary>T</summary>\n\nc\n\n</details>\n\nE\n",
            &[
                (&[], ">S*>TE"),
                (&[0], ">S*>TE"),
                (&[1], ">S*>TE"),
                (&[0, 1], ">S*>TE"),
            ],
        ),
        (
            "below a nested block",
            "<details open>\n<summary>O</summary>\n\n<details>\n<summary>I</summary>\n\nb\n\n\
             </details>\n<img src=\"logo.png\">\n\n</details>\n<img src=\"wide.png\">\n\nE\n",
            &[(&[], ">O>I**E"), (&[1], ">O>I**E"), (&[0], ">O*E")],
        ),
        (
            "block quote",
            "> <details>\n> <summary>S</summary>\n>\n> b\n>\n> </details>\n\
             > <img src=\"logo.png\">\n\nE\n",
            &[(&[], ">S*E"), (&[0], ">S*E")],
        ),
        (
            "list item",
            "- <details>\n  <summary>S</summary>\n\n  b\n\n  </details>\n  \
             <img src=\"logo.png\">\n\nE\n",
            &[(&[], ">S*E"), (&[0], ">S*E")],
        ),
        (
            "a picture group",
            "<details>\n<summary>S</summary>\n\nb\n\n</details>\n<picture>\n\
             <source srcset=\"missing.png\">\n<img src=\"logo.png\">\n</picture>\n\nE\n",
            &[(&[], ">S*E"), (&[0], ">S*E")],
        ),
        (
            "an image that cannot be shown leaves its marker",
            "<details>\n<summary>S</summary>\n\nb\n\n</details>\n<img src=\"missing.png\">\n\nE\n",
            &[(&[], ">S*E"), (&[0], ">S*E")],
        ),
    ]);
}

/// **The mirror**: an image that belongs to a block's body is hidden with it, whichever
/// event wrote it, and is below the summary line when the block is open.
#[gtktest::test]
fn an_image_inside_a_closed_block_stays_hidden_whichever_event_holds_it() {
    assert_shown(&[
        (
            "in the opening event",
            "<details>\n<summary>S</summary>\n<img src=\"logo.png\">\n\nb\n\n</details>\n\nE\n",
            &[(&[], ">SE"), (&[0], ">S*E")],
        ),
        (
            "ahead of the summary",
            "<details>\n<img src=\"logo.png\">\n<summary>S</summary>\n\nb\n\n</details>\n\nE\n",
            &[(&[], ">SE"), (&[0], ">S*E")],
        ),
        (
            "with no summary",
            "<details><img src=\"logo.png\"></details>\n\nE\n",
            &[(&[], ">DE"), (&[0], ">D*E")],
        ),
        (
            "the whole block in one event",
            "<details><summary>S</summary>b<img src=\"logo.png\"></details>\n\
             <details><summary>T</summary><img src=\"wide.png\"></details>\n\nE\n",
            &[(&[], ">S>TE"), (&[0], ">S*>TE"), (&[1], ">S>T*E")],
        ),
        (
            "on both sides of the closing tag",
            "<details>\n<summary>S</summary>\n\nb\n\n<img src=\"logo.png\">\n</details>\n\
             <img src=\"wide.png\">\n\nE\n",
            &[(&[], ">S*E"), (&[0], ">S**E")],
        ),
        (
            "a picture group the closing tag cuts",
            "<details>\n<summary>S</summary>\n\nb\n\n<picture>\n<source srcset=\"logo.png\">\n\
             </details>\n<img src=\"wide.png\">\n</picture>\n\nE\n",
            &[(&[], ">S*E"), (&[0], ">S**E")],
        ),
        (
            "in a second summary",
            "<details>\n<summary>S</summary>\n<summary><img src=\"logo.png\"></summary>\n\nb\n\n\
             </details>\n\nE\n",
            &[(&[], ">SE"), (&[0], ">S*E")],
        ),
        // A summary is shown whatever the block's state, and so is an image in it.
        (
            "in the summary",
            "<details>\n<summary><img src=\"logo.png\">S</summary>\n\nb\n\n</details>\n\nE\n",
            &[(&[], "*>SE"), (&[0], "*>SE")],
        ),
        (
            "in a nested block's summary",
            "<details>\n<summary>S</summary>\n<details>\n\
             <summary><img src=\"logo.png\">I</summary>\n\nb\n\n</details>\n\n</details>\n\nE\n",
            &[(&[], ">SE"), (&[0], ">S*>IE")],
        ),
    ]);
}

/// A hidden image is not asked for: the fold is the reader's, and a request from behind it
/// would report back. Read off what the render asked for.
#[gtktest::test]
fn an_image_in_a_closed_blocks_own_opening_event_is_never_requested() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let uri = |name: &str| format!("https://127.0.0.1:1/{stamp}-{name}.png");
    let (hidden, below) = (uri("hidden"), uri("below"));
    let md = format!(
        "<details>\n<summary>S</summary>\n<img src=\"{hidden}\">\n\nb\n\n</details>\n\
         <img src=\"{below}\">\n"
    );
    super::build::build_render_products(&md, None, 1.0, true);
    let requested = crate::imagecache::is_awaited;
    assert!(!requested(&hidden), "the hidden image was requested");
    assert!(requested(&below), "control: the image on the page was not");
}

/// Where a link to `name` lands, as the text of the page from there on, in [`shown`]'s
/// capitals; `None` when it leads nowhere.
fn lands_before(products: &RenderProducts, name: &str) -> Option<String> {
    let (_, offset) = products.maps.heading_map.resolve(name)?;
    let buf = &products.buf;
    Some(
        buf.slice(&buf.iter_at_offset(offset), &buf.end_iter(), true)
            .chars()
            .filter(char::is_ascii_uppercase)
            .collect(),
    )
}

/// **A named anchor beside a closed block is a place on the page** (TDD 2.17b), and one
/// inside it is not until the block opens.
#[gtktest::test]
fn a_named_anchor_resolves_by_where_it_sits_in_the_event() {
    /// Document, toggled blocks, and what `#x` lands on.
    type Anchor = (&'static str, &'static [usize], Option<&'static str>);
    const BELOW: &str =
        "A\n\n<details>\n<summary>S</summary>\n\nb\n\n</details>\n<a id=\"x\"></a>\n\nE\n";
    const BETWEEN: &str = "<details>\n<summary>S</summary>\n\nb\n\n</details>\n<a id=\"x\"></a>\n\
                           <details>\n<summary>T</summary>\n\nc\n\n</details>\n\nE\n";
    const ABOVE: &str =
        "A\n\n<a id=\"x\"></a>\n<details>\n<summary>S</summary>\n\nb\n\n</details>\n\nE\n";
    const OPENING: &str =
        "<details>\n<summary>S</summary>\n<a id=\"x\"></a>\n\nB\n\n</details>\n\nE\n";
    const NO_SUMMARY: &str = "<details>\n<a id=\"x\"></a>\n\nb\n\n</details>\n\nE\n";
    const CLOSING: &str =
        "<details>\n<summary>S</summary>\n\nb\n\n<a id=\"x\"></a>\n</details>\n\nE\n";
    const SUMMARY: &str =
        "A\n\n<details>\n<summary><a id=\"x\"></a>S</summary>\n\nb\n\n</details>\n\nE\n";
    const NESTED: &str = "<details open>\n<summary>O</summary>\n\n<details>\n<summary>I</summary>\
                          \n\nb\n\n</details>\n<a id=\"x\"></a>\n\nR\n\n</details>\n\nE\n";
    const QUOTED: &str = "> <details>\n> <summary>S</summary>\n>\n> b\n>\n> </details>\n\
                          > <a id=\"x\"></a>\n>\n> Q\n\nE\n";
    let cases: &[Anchor] = &[
        (BELOW, &[], Some("E")),
        (BELOW, &[0], Some("E")),
        (BETWEEN, &[], Some("TE")),
        (BETWEEN, &[0], Some("TE")),
        (ABOVE, &[], Some("SE")),
        (OPENING, &[], None),
        (OPENING, &[0], Some("BE")),
        (NO_SUMMARY, &[], None),
        (CLOSING, &[], None),
        (CLOSING, &[0], Some("E")),
        (SUMMARY, &[], Some("SE")),
        (NESTED, &[], Some("RE")),
        (NESTED, &[0], None),
        (QUOTED, &[], Some("QE")),
    ];
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|&(md, toggled, want)| {
            let got = lands_before(&render(md, toggled), "x");
            (got.as_deref() != want)
                .then(|| format!("toggled {toggled:?}: {got:?} for {want:?} in {md:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// With nothing visible between it and the next heading, an anchor names that heading; the
/// closing tag above it is not something between them.
#[gtktest::test]
fn an_anchor_between_a_closed_block_and_a_heading_names_the_heading() {
    let md = "<details>\n<summary>S</summary>\n\nb\n\n</details>\n<a id=\"x\"></a>\n\n## Head\n";
    for toggled in [&[][..], &[0]] {
        let products = render(md, toggled);
        assert_eq!(
            products.maps.heading_map.resolve("x").map(|r| r.0),
            Some("head"),
            "toggled {toggled:?}"
        );
    }
}

/// TDD 2.26s: every word of a malformed section label is on the page once the sections are
/// open, and what labels a section is there while it is closed.
#[gtktest::test]
fn every_word_of_a_malformed_section_label_is_on_the_page() {
    use crate::renderer::disclosure::malformed::{wrong, CASES};

    let mut failures = Vec::new();
    for case in CASES {
        let spans = disclosure::scan_document(case.md, frontmatter::Show::AsDisclosure);
        let all: Vec<usize> = (0..spans.len()).collect();
        for (state, toggled, words) in [
            ("open", all.as_slice(), case.words),
            ("closed", &[], case.closed),
        ] {
            let buf = render(case.md, toggled).buf;
            let preview = buf
                .tag_table()
                .lookup(crate::tags::TagName::DisclosurePreview.name())
                .expect("the preview's tag exists");
            // All but a closed section's preview, which quotes the body it hides.
            let page: String = buf
                .slice(&buf.start_iter(), &buf.end_iter(), true)
                .chars()
                .zip(0..)
                .filter(|&(_, offset)| !buf.iter_at_offset(offset).has_tag(&preview))
                .map(|(c, _)| c)
                .collect();
            let name = format!("{}, {state}", case.name);
            failures.extend(wrong(&name, &page, words));
            if state == "closed" {
                let hidden = case.words.iter().filter(|w| !words.contains(w));
                failures.extend(
                    hidden
                        .filter(|w| page.contains(**w))
                        .map(|w| format!("{name}: {w} is shown in {page:?}")),
                );
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

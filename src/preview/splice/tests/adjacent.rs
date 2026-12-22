//! Toggling a block whose raw-HTML event carries another block's tags too: the region
//! ends in the MIDDLE of an event, so a region render that processed the whole of it
//! would write its neighbour's summary line a second time.

use super::boundary::assert_every_toggle_splices;
use crate::fold::FoldState;

/// **Folding one of an adjacent pair is spliced like any other block** (TDD 2.26e, 2.26i).
#[gtktest::test]
fn a_block_that_abuts_the_next_splices_in_both_directions() {
    assert_every_toggle_splices(&[
        (
            "pair",
            "intro\n\n<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n<details>\n\
             <summary>Two</summary>\n\nbeta\n\n</details>\n\noutro\n",
        ),
        (
            "three, the last ending the document",
            "<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n<details open>\n\
             <summary>Two</summary>\n\n- beta\n\n</details>\n<details>\n<summary>Tri</summary>\
             \n\ngamma\n\n</details>\n",
        ),
        (
            "tags on one line",
            "<details>\n<summary>One</summary>\n\nalpha\n\n</details><details>\n\
             <summary>Two</summary>\n\nbeta\n\n</details>\n\noutro\n",
        ),
        (
            "text on the line below",
            "<details>\n<summary>One</summary>\n\nalpha\n\n</details>\nplain words\n\noutro\n",
        ),
        (
            "quote",
            "> <details>\n> <summary>One</summary>\n>\n> alpha\n>\n> </details>\n> <details>\n\
             > <summary>Two</summary>\n>\n> beta\n>\n> </details>\n\noutro\n",
        ),
        (
            "list item",
            "- <details>\n  <summary>One</summary>\n\n  alpha\n\n  </details>\n  <details>\n  \
             <summary>Two</summary>\n\n  beta\n\n  </details>\n\noutro\n",
        ),
    ]);
}

/// **An image or an anchor below the closing tag is outside the region**, though it is
/// inside the event the region ends in; one above the tag is inside both.
#[gtktest::test]
fn a_block_whose_closing_event_holds_an_image_splices_in_both_directions() {
    assert_every_toggle_splices(&[
        (
            "below",
            "intro\n\n<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n\
             <img src=\"logo.png\">\n\noutro\n",
        ),
        (
            "ending the document",
            "<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n\
             <img src=\"logo.png\">\n",
        ),
        (
            "above and below, with text",
            "<details>\n<summary>One</summary>\n\nalpha\n\n<img src=\"logo.png\">\nbeta\n\
             </details>\n<img src=\"wide.png\">\nplain words\n\noutro\n",
        ),
        (
            "between two blocks",
            "<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n\
             <img src=\"logo.png\">\n<details>\n<summary>Two</summary>\n\nbeta\n\n\
             </details>\n\noutro\n",
        ),
        (
            "nested",
            "<details open>\n<summary>Out</summary>\n\n<details>\n<summary>Inn</summary>\n\n\
             alpha\n\n</details>\n<img src=\"logo.png\">\n\n</details>\n\
             <img src=\"wide.png\">\n\noutro\n",
        ),
        (
            "quote",
            "> <details>\n> <summary>One</summary>\n>\n> alpha\n>\n> </details>\n\
             > <img src=\"logo.png\">\n\noutro\n",
        ),
        (
            "list item",
            "- <details>\n  <summary>One</summary>\n\n  alpha\n\n  </details>\n  \
             <img src=\"logo.png\">\n- next\n\noutro\n",
        ),
        (
            "a picture group the closing tag cuts",
            "<details>\n<summary>One</summary>\n\nalpha\n\n<picture>\n\
             <source srcset=\"logo.png\">\n</details>\n<img src=\"wide.png\">\n</picture>\n\n\
             outro\n",
        ),
        (
            "in the summary",
            "<details>\n<summary><img src=\"logo.png\">One</summary>\n\nalpha\n\n\
             </details>\n\noutro\n",
        ),
        (
            "an anchor below",
            "<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n<a id=\"x\"></a>\n\n\
             outro\n",
        ),
    ]);
}

/// An image in the event that OPENS a block is written by that event, above the region, so
/// the fold is redrawn whole.
#[gtktest::test]
fn a_block_opened_with_an_image_in_its_body_is_declined_untouched() {
    for image in [
        "<img src=\"logo.png\">",
        "<summary><img src=\"logo.png\"></summary>",
    ] {
        assert_eq!(
            answers(&format!(
                "<details>\n<summary>One</summary>\n{image}\n\nalpha\n\n</details>\n\noutro\n"
            )),
            [Some(crate::preview::splice::SpliceRefusal::Untouched)],
            "{image}"
        );
    }
}

/// A block whose own opening event also opens another inside it has part of its body
/// written by that event, which a region render seeded below it cannot reproduce. The
/// splice declines it BEFORE deleting anything; the inner block is spliced as usual.
#[gtktest::test]
fn a_block_opened_with_another_inside_it_is_declined_untouched() {
    const MD: &str = "<details open>\n<summary>Out</summary>\n<details>\n\
                      <summary>Inn</summary>\n\ninner\n\n</details>\n\nrest\n\n</details>\n\n\
                      outro\n";
    assert_eq!(
        answers(MD),
        [Some(crate::preview::splice::SpliceRefusal::Untouched), None]
    );
}

/// What the splice answers for each block of `md` in turn, toggled out of the state the
/// document asks for: `None` where it took the toggle.
fn answers(md: &str) -> Vec<Option<crate::preview::splice::SpliceRefusal>> {
    let spans = crate::renderer::disclosure::scan_document(
        md,
        crate::renderer::frontmatter::Show::AsDisclosure,
    );
    let mut answers = Vec::new();
    for span in &spans {
        let folds = FoldState::default();
        let prepared = |folds: &FoldState| {
            crate::preview::build::Prepared::new(
                None,
                md,
                None,
                1.0,
                false,
                crate::theme::active(),
                folds,
            )
        };
        let start = crate::preview::build::build_products_scratch(&prepared(&folds));
        let mut toggled = folds;
        toggled.toggle(span.fold_key());
        answers.push(
            crate::preview::splice::splice(
                &start.buf,
                None,
                &start.anchored,
                &start.maps.disclosure_extents,
                &prepared(&toggled),
                span.fold_key(),
            )
            .err(),
        );
    }
    answers
}

//! Copying disclosures that share one raw-HTML event (TDD 2.8i, 2.26e).
//!
//! With no blank line between them, one block's `</details>` and the next block's
//! `<details>` arrive in ONE event, so an event cannot be the unit a source map node is
//! minted per. Every fixture here is a shape of that; each toggle must own the Markdown of
//! its own block and nothing of its neighbour's.
//!
//! `build_render_products` also runs `sourcemap::debug_verify`, fatal in a debug test
//! build: a toggle with no node fails before the first assertion. The assertions are on
//! the copied text, so they hold a release build to the same thing.

use super::build::{build_render_products_with_theme, RenderProducts};
use crate::fold::FoldState;
use crate::renderer::{disclosure, frontmatter};
use gtk::prelude::*;

/// `md` rendered with every block in `toggled` (document order) in the state the
/// document did NOT ask for.
fn render(md: &str, toggled: &[usize]) -> RenderProducts {
    let spans = disclosure::scan_document(md, frontmatter::Show::AsDisclosure);
    let mut folds = FoldState::default();
    for &index in toggled {
        folds.toggle(spans[index].fold_key());
    }
    build_render_products_with_theme(None, md, None, 1.0, false, crate::theme::active(), &folds)
}

/// What a copy yields for the selection from the first character of `from` through the
/// last of `to`, each its first occurrence in the pane.
fn copied(md: &str, toggled: &[usize], from: &str, to: &str) -> String {
    let products = render(md, toggled);
    let buf = &products.buf;
    let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
    let offset = |needle: &str| {
        let byte = text
            .find(needle)
            .unwrap_or_else(|| panic!("{needle:?} is on the page: {text:?}"));
        text[..byte].chars().count() as i32
    };
    let end = offset(to) + to.chars().count() as i32;
    crate::sourcemap::resolve(&products.maps.sourcemap, md, offset(from), end)
}

/// One selection and the Markdown it must copy, trailing newlines aside.
struct Case {
    name: &'static str,
    md: &'static str,
    toggled: &'static [usize],
    from: &'static str,
    to: &'static str,
    want: &'static str,
}

fn assert_copies(cases: &[Case]) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let got = copied(case.md, case.toggled, case.from, case.to);
            (got.trim_end_matches('\n') != case.want).then(|| {
                format!(
                    "{} [{:?}..{:?}, toggled {:?}]\n   got {got:?}\n  want {:?}",
                    case.name, case.from, case.to, case.toggled, case.want
                )
            })
        })
        .collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

const PAIR: &str = "intro\n\n<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n\
                    <details>\n<summary>Two</summary>\n\nbeta\n\n</details>\n\noutro\n";
const ONE: &str = "<details>\n<summary>One</summary>\n\nalpha\n\n</details>";
const TWO: &str = "<details>\n<summary>Two</summary>\n\nbeta\n\n</details>";
const BOTH: &str = "<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n\
                    <details>\n<summary>Two</summary>\n\nbeta\n\n</details>";

/// **The reported shape, in all four fold states**: each block copies as itself, and a
/// selection across both loses neither.
#[gtktest::test]
fn each_of_two_adjacent_blocks_copies_as_itself() {
    let case = |name, toggled, from, to, want| Case {
        name,
        md: PAIR,
        toggled,
        from,
        to,
        want,
    };
    assert_copies(&[
        case("both closed", &[], "One", "One", ONE),
        case("both closed", &[], "Two", "Two", TWO),
        case("both closed", &[], "One", "Two", BOTH),
        case("first open", &[0], "Two", "Two", TWO),
        case("first open", &[0], "One", "Two", BOTH),
        case("first open", &[0], "alpha", "alpha", "alpha"),
        case("second open", &[1], "One", "One", ONE),
        case("second open", &[1], "beta", "beta", "beta"),
        case(
            "second open",
            &[1],
            "One",
            "beta",
            "<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n\
             <details>\n<summary>Two</summary>\n\nbeta",
        ),
        case("both open", &[0, 1], "beta", "beta", "beta"),
        case(
            "both open",
            &[0, 1],
            "alpha",
            "beta",
            "alpha\n\n</details>\n<details>\n<summary>Two</summary>\n\nbeta",
        ),
        case("below", &[], "outro", "outro", "outro"),
    ]);
}

/// Three in a row: the middle block both follows and precedes a shared event.
#[gtktest::test]
fn the_middle_of_three_adjacent_blocks_copies_as_itself() {
    const MD: &str = "<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n\
                      <details>\n<summary>Two</summary>\n\nbeta\n\n</details>\n\
                      <details>\n<summary>Tri</summary>\n\ngamma\n\n</details>\n\noutro\n";
    let case = |name, toggled, from, to, want| Case {
        name,
        md: MD,
        toggled,
        from,
        to,
        want,
    };
    const LAST: &str = "<details>\n<summary>Tri</summary>\n\ngamma\n\n</details>";
    assert_copies(&[
        case("closed", &[], "Two", "Two", TWO),
        case("closed", &[], "Tri", "Tri", LAST),
        case("closed", &[], "One", "Two", BOTH),
        case("middle open", &[1], "One", "One", ONE),
        case("middle open", &[1], "Tri", "Tri", LAST),
    ]);
}

/// The other ways one event comes to hold more than one block's tags.
#[gtktest::test]
fn blocks_sharing_one_event_in_any_shape_copy_as_themselves() {
    const TIGHT: &str = "<details>\n<summary>One</summary>\n\nalpha\n\n</details><details>\n\
                         <summary>Two</summary>\n\nbeta\n\n</details>\n\noutro\n";
    const UNSPACED: &str = "<details><summary>One</summary>alpha</details>\n\
                            <details><summary>Two</summary>beta</details>\n\noutro\n";
    const NESTED: &str = "<details open>\n<summary>Out</summary>\n<details>\n\
                          <summary>Inn</summary>\n\ninner\n\n</details>\n\nrest\n\n</details>\n\n\
                          outro\n";
    const TEXT_BELOW: &str =
        "<details>\n<summary>One</summary>\n\nalpha\n\n</details>\nplain words\n\noutro\n";
    const CLOSES_BOTH: &str = "<details open>\n<summary>Out</summary>\n\n<details>\n\
                               <summary>Inn</summary>\n\ninner\n\n</details>\n</details>\n\
                               <details>\n<summary>Two</summary>\n\nbeta\n\n</details>\n\noutro\n";
    const INNER: &str = "<details>\n<summary>Inn</summary>\n\ninner\n\n</details>";
    let case = |name, md, from, to, want| Case {
        name,
        md,
        toggled: &[],
        from,
        to,
        want,
    };
    assert_copies(&[
        case("one line", TIGHT, "One", "One", ONE),
        case("one line", TIGHT, "Two", "Two", TWO),
        case(
            "unspaced",
            UNSPACED,
            "One",
            "One",
            "<details><summary>One</summary>alpha</details>",
        ),
        case(
            "unspaced",
            UNSPACED,
            "Two",
            "Two",
            "<details><summary>Two</summary>beta</details>",
        ),
        case(
            "unspaced",
            UNSPACED,
            "One",
            "Two",
            "<details><summary>One</summary>alpha</details>\n\
             <details><summary>Two</summary>beta</details>",
        ),
        case("nested, one event", NESTED, "Inn", "Inn", INNER),
        case(
            "nested, one event",
            NESTED,
            "Out",
            "Out",
            "<details open>\n<summary>Out</summary>",
        ),
        case("text below", TEXT_BELOW, "One", "One", ONE),
        case(
            "text below",
            TEXT_BELOW,
            "plain words",
            "plain words",
            "plain words",
        ),
        case(
            "two closes and an opening",
            CLOSES_BOTH,
            "Inn",
            "Inn",
            INNER,
        ),
        case("two closes and an opening", CLOSES_BOTH, "Two", "Two", TWO),
    ]);
}

/// A container strips its marker from each line of the event, so an offset into the
/// accumulated HTML is not one into the document.
#[gtktest::test]
fn adjacent_blocks_inside_a_container_copy_as_themselves() {
    const QUOTED: &str = "> <details>\n> <summary>One</summary>\n>\n> alpha\n>\n> </details>\n\
                          > <details>\n> <summary>Two</summary>\n>\n> beta\n>\n> </details>\n\n\
                          outro\n";
    const LISTED: &str = "- <details>\n  <summary>One</summary>\n\n  alpha\n\n  </details>\n  \
                          <details>\n  <summary>Two</summary>\n\n  beta\n\n  </details>\n\n\
                          outro\n";
    let case = |name, md, toggled, from, to, want| Case {
        name,
        md,
        toggled,
        from,
        to,
        want,
    };
    assert_copies(&[
        case(
            "quote",
            QUOTED,
            &[],
            "One",
            "One",
            "<details>\n> <summary>One</summary>\n>\n> alpha\n>\n> </details>",
        ),
        case(
            "quote",
            QUOTED,
            &[],
            "Two",
            "Two",
            "<details>\n> <summary>Two</summary>\n>\n> beta\n>\n> </details>",
        ),
        case(
            "list",
            LISTED,
            &[],
            "Two",
            "Two",
            "<details>\n  <summary>Two</summary>\n\n  beta\n\n  </details>",
        ),
        // The first block's closing tag draws nothing, so within the item it lies in the
        // gap between what is drawn — and a gap there keeps only its blank lines.
        case(
            "list, first open",
            LISTED,
            &[0],
            "alpha",
            "Two",
            "alpha\n\n</details>\n<details>\n  <summary>Two</summary>\n\n  beta\n\n  </details>",
        ),
    ]);
}

/// Copying everything is the whole source, whatever the map holds (TDD 2.8c).
#[gtktest::test]
fn select_all_over_adjacent_blocks_copies_the_source() {
    for toggled in [&[][..], &[0], &[1], &[0, 1]] {
        let products = render(PAIR, toggled);
        assert_eq!(
            crate::sourcemap::resolve(&products.maps.sourcemap, PAIR, 0, products.buf.char_count()),
            PAIR
        );
    }
}

/// The panes are kept level, and a reading position is held, by the waypoint map — so a
/// block that follows a closed one with no blank line needs an entry of its own there, or
/// its line answers with the source of the block above.
#[gtktest::test]
fn a_block_after_a_closed_one_has_a_waypoint_at_its_own_source() {
    let products = render(PAIR, &[]);
    let buf = &products.buf;
    let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
    let line = text.lines().take_while(|l| !l.contains("Two")).count() as i32;
    let start = buf.iter_at_line(line).expect("the second summary's line");
    let source = PAIR
        .find("<details>\n<summary>Two")
        .expect("the second block");
    // A lookup answers with the last entry at or before the place asked about; a block's
    // own sits before the separator above its line.
    let entry = products
        .maps
        .waypoint_map
        .iter()
        .rfind(|(offset, _)| *offset <= start.offset());
    assert_eq!(entry.map(|(_, src)| *src), Some(source));
}

/// An image shares the event with the tags around it, inside a block, between two and
/// below one; each still copies as what the document wrote for it.
#[gtktest::test]
fn an_image_sharing_an_event_with_blocks_copies_as_itself_and_so_do_they() {
    const INSIDE: &str = "<details><summary>One</summary><img src=\"none.png\"></details>\n\
                          <details><summary>Two</summary>beta</details>\n\noutro\n";
    const BETWEEN: &str = "<details>\n<summary>One</summary>\n\nalpha\n\n</details>\n\
                           <img src=\"none.png\">\n<details>\n<summary>Two</summary>\n\n\
                           beta\n\n</details>\n\noutro\n";
    let case = |name, md, toggled, from, to, want| Case {
        name,
        md,
        toggled,
        from,
        to,
        want,
    };
    const COMPACT: &str = "<details><summary>One</summary><img src=\"none.png\"></details>";
    const PLAIN: &str = "<details><summary>Two</summary>beta</details>";
    assert_copies(&[
        case("inside", INSIDE, &[], "One", "One", COMPACT),
        case("inside", INSIDE, &[], "Two", "Two", PLAIN),
        case("inside", INSIDE, &[0], "One", "One", COMPACT),
        case("between", BETWEEN, &[], "One", "One", ONE),
        case("between", BETWEEN, &[], "Two", "Two", TWO),
        case("between", BETWEEN, &[0], "Two", "Two", TWO),
    ]);
    for toggled in [&[][..], &[0]] {
        let products = render(BETWEEN, toggled);
        let buf = &products.buf;
        let (image, _) = products
            .anchored
            .iter()
            .find(|(_, widget)| widget.is::<gtk::Image>())
            .expect("the unreadable image leaves its marker");
        let at = buf.iter_at_child_anchor(image).offset();
        assert_eq!(
            crate::sourcemap::resolve(&products.maps.sourcemap, BETWEEN, at, at + 1),
            "<img src=\"none.png\">",
            "toggled {toggled:?}"
        );
    }
}

/// Whatever an item begins with stands on its marker's own row, and every map still reads
/// its source from there: a copy, the position the two panes share, and the outline.
#[gtktest::test]
fn an_item_that_begins_with_a_block_keeps_every_map() {
    for lead in [
        "> q",
        "> > q",
        "> - q",
        "- q",
        "1. - q",
        "```\n  q\n  ```",
        "> ```\n  > q\n  > ```",
        "# q",
        "> ## q",
        "| q |\n  |---|\n  | r |",
        "![q](missing.png)",
        "<details open>\n  <summary>q</summary>\n\n  r\n\n  </details>",
        "***",
    ] {
        let md = format!("- before\n- {lead}\n- after\n");
        let products = render(&md, &[]);
        let buf = &products.buf;
        let text: Vec<char> = buf
            .slice(&buf.start_iter(), &buf.end_iter(), true)
            .chars()
            .collect();
        let copied = crate::sourcemap::resolve(&products.maps.sourcemap, &md, 0, buf.char_count());
        assert_eq!(copied.trim_end(), md.trim_end(), "{lead:?} copied whole");

        // The row after "before", which the item now begins.
        let row = "before\n".chars().count();
        assert_ne!(text.get(row), Some(&'\n'), "{lead:?}: {text:?}");
        let map = &products.maps.waypoint_map;
        assert!(
            map.windows(2).all(|w| w[0].0 <= w[1].0),
            "{lead:?}: {map:?}"
        );
        let item = md.find(lead).expect("the item is in the source");
        let within = item..item + lead.len();
        if let Some(&(_, source)) = map.iter().find(|(at, _)| *at >= row as i32) {
            assert!(
                within.contains(&source),
                "{lead:?}: {source} not in {within:?}"
            );
        }
        if lead.contains("# ") {
            let site = products
                .maps
                .heading_sites
                .first()
                .expect("the outline has the heading");
            assert_eq!(text.get(site.offset as usize), Some(&'q'), "{lead:?}");
        }
    }
}

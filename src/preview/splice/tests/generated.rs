//! The splice against a full render over documents put together from small pieces, so
//! that shapes nobody thought to write down are toggled too: empty and filled sections,
//! in lists and quotes, adjacent, nested, with and without blank lines, with a tag of a
//! section inside a container the other one is outside of.

use crate::fold::{FoldKey, FoldState};
use crate::preview::build::{build_render_products_with_theme, Prepared, RenderProducts};
use gtk::prelude::*;

const PIECES: [&str; 16] = [
    "<details>\n</details>",
    "<details>Q1</details>",
    "<details><summary>S</summary>\n\nbody\n\n</details>",
    "<details>",
    "</details>",
    "- <details>",
    "- <details>\n</details>",
    "  </details>",
    "> <details>",
    "> </details>",
    "1. - <details>",
    "- [ ] <details>",
    "- item",
    "> quote",
    "Q2",
    "## H",
];

fn render(md: &str, folds: &FoldState) -> RenderProducts {
    build_render_products_with_theme(None, md, None, 1.0, false, crate::theme::active(), folds)
}

/// The buffer's text, and every tag's ranges over it, by tag name.
fn page(buf: &gtk::TextBuffer) -> (String, Vec<(String, i32)>) {
    let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
    let mut tags: Vec<(String, i32)> = (0..buf.char_count())
        .flat_map(|at| {
            let here = buf.iter_at_offset(at).tags();
            here.into_iter()
                .filter_map(move |t| t.name().map(|name| (name.to_string(), at)))
        })
        .collect();
    tags.sort();
    (text.to_string(), tags)
}

/// Toggle `key` from `before` both ways. `None` where the two routes agree, or the splice
/// declines before touching the page.
fn difference(md: &str, key: FoldKey, before: &FoldState) -> Option<String> {
    let mut after = before.clone();
    after.toggle(key);
    let pane = render(md, before);
    let prepared = Prepared::new(None, md, None, 1.0, false, crate::theme::active(), &after);
    let outcome = super::super::splice(
        &pane.buf,
        None,
        &pane.anchored,
        &pane.maps.disclosure_extents,
        &prepared,
        key,
    );
    match outcome {
        Err(super::super::SpliceRefusal::Untouched) => return None,
        Err(refusal) => return Some(format!("{refusal:?}")),
        Ok(_) => {}
    }
    let (spliced, full) = (page(&pane.buf), page(&render(md, &after).buf));
    if spliced.0 != full.0 {
        Some(format!("text {:?}, a full render {:?}", spliced.0, full.0))
    } else if spliced.1 != full.1 {
        let only = |a: &[(String, i32)], b: &[(String, i32)]| -> Vec<(String, i32)> {
            a.iter().filter(|x| !b.contains(x)).cloned().collect()
        };
        Some(format!(
            "tags differ on {:?}: only spliced {:?}, only full {:?}",
            full.0,
            only(&spliced.1, &full.1),
            only(&full.1, &spliced.1)
        ))
    } else {
        None
    }
}

fn documents() -> Vec<String> {
    let mut docs = Vec::new();
    for sep in ["\n", "\n\n"] {
        for a in PIECES {
            for b in PIECES {
                for c in PIECES {
                    let md = [a, b, c].join(sep) + "\n";
                    if md.contains("<details>") {
                        docs.push(md);
                    }
                }
            }
        }
    }
    docs
}

#[gtktest::test]
fn every_generated_document_splices_as_it_renders() {
    let mut failures = Vec::new();
    let mut checked = 0usize;
    for md in documents() {
        let sections = crate::renderer::disclosure::scan_document(
            &md,
            crate::renderer::frontmatter::Show::AsDisclosure,
        );
        for section in &sections {
            let key = section.fold_key();
            let mut other = FoldState::default();
            other.toggle(key);
            for before in [&FoldState::default(), &other] {
                let drawn = render(&md, before);
                // All but the last character, so the copy is assembled from the map
                // and not answered with the whole document: it must repeat no tag.
                let end = drawn.buf.char_count() - 1;
                let copy =
                    crate::sourcemap::resolve(&drawn.maps.sourcemap, &drawn.maps.md_owned, 0, end);
                let repeats = |tag| copy.matches(tag).count() > md.matches(tag).count();
                if repeats("<details>") || repeats("</details>") {
                    failures.push(format!("{md:?}: copies as {copy:?}"));
                }
                // A block inside a closed one is not drawn, so it has no control.
                if !drawn.maps.disclosure_extents.iter().any(|e| e.key == key) {
                    continue;
                }
                checked += 1;
                let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    difference(&md, key, before)
                }));
                match found {
                    Ok(None) => {}
                    Ok(Some(why)) => failures.push(format!("{md:?}: {why}")),
                    Err(panic) => failures.push(format!(
                        "{md:?}: {}",
                        panic
                            .downcast_ref::<String>()
                            .map_or("panic", String::as_str)
                    )),
                }
            }
        }
    }
    assert!(checked > 1000, "only {checked} toggles were checked");
    assert!(
        failures.is_empty(),
        "{} of {checked} toggles differ, the first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(15)]
    );
}

/// Sections whose two tags stand in different containers, each followed by text.
const SPLIT: [&str; 4] = [
    "- <details>\n</details>\n<details>Q1</details>\n\nQ2\n",
    "- <details>\n\n  body\n\n</details>\n\ntail\n",
    "> <details>\n\nbody\n\n</details>\n\ntail\n",
    "<details>\n\n- body\n  </details>\n  more\n- next\n\ntail\n",
];

/// The last paragraph's text, the newlines ahead of it and the tags on each character.
fn ending(md: &str, folds: &FoldState) -> (String, Vec<Vec<String>>) {
    let buf = render(md, folds).buf;
    let text: Vec<char> = buf
        .slice(&buf.start_iter(), &buf.end_iter(), true)
        .chars()
        .collect();
    let mut from = text.iter().rposition(|c| *c == '\n').unwrap_or(0);
    while from > 0 && text[from - 1] == '\n' {
        from -= 1;
    }
    let tags = (from..text.len())
        .map(|at| {
            let here = buf.iter_at_offset(at as i32).tags();
            here.iter()
                .filter_map(|t| t.name().map(String::from))
                .collect()
        })
        .collect();
    (text[from..].iter().collect(), tags)
}

#[gtktest::test]
fn what_follows_a_section_that_splits_a_container_ignores_its_fold() {
    for md in SPLIT {
        let key = crate::renderer::disclosure::scan_document(
            md,
            crate::renderer::frontmatter::Show::AsDisclosure,
        )[0]
        .fold_key();
        let mut open = FoldState::default();
        open.toggle(key);
        assert_eq!(
            ending(md, &FoldState::default()),
            ending(md, &open),
            "{md:?}"
        );
    }
}

/// Sections that close inside a container opened in their own body, which a closed one
/// hides, and the text that follows.
const HEADS: [&str; 4] = [
    "<details>",
    "- <details>",
    "> <details>\n>",
    "- a\n\n  <details>",
];
const CLOSERS: [&str; 9] = [
    "</details>",
    "- </details>",
    "- - </details>",
    "- [ ] </details>",
    "1. </details>",
    "> </details>",
    "> - </details>",
    "- > </details>",
    "  - </details>",
];
const TAILS: [&str; 8] = [
    "  w1q",
    "\n  w1q",
    "\nw1q",
    "> w1q",
    "- w1q",
    "\n  - w1q",
    "  <details>w1q</details>",
    "\n  ```\n  w1q\n  ```",
];

/// The newlines ahead of the line that holds `w1q`, and the tags on the text. `None`
/// where the section keeps it off the page.
fn lead_in(md: &str, folds: &FoldState) -> Option<(usize, Vec<String>)> {
    let buf = render(md, folds).buf;
    let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
    let at = text.rfind("w1q")?;
    let ahead = &text[..text[..at].rfind('\n').map_or(0, |n| n + 1)];
    let newlines = ahead.len() - ahead.trim_end_matches('\n').len();
    let here = buf.iter_at_offset(text[..at].chars().count() as i32);
    let tags = here.tags();
    Some((
        newlines,
        tags.iter()
            .filter_map(|t| t.name().map(String::from))
            .collect(),
    ))
}

/// Text after a closed section is spaced and tagged as it is beside the open one.
#[gtktest::test]
fn text_after_a_closed_section_keeps_its_lead_in() {
    let mut failures = Vec::new();
    let mut checked = 0usize;
    for head in HEADS {
        for closer in CLOSERS {
            for tail in TAILS {
                let md = format!("{head}\n\n{closer}\n{tail}\n");
                let sections = crate::renderer::disclosure::scan_document(
                    &md,
                    crate::renderer::frontmatter::Show::AsDisclosure,
                );
                // A closer that the parser reads as something else closes nothing.
                let Some(section) = sections.first() else {
                    continue;
                };
                let mut open = FoldState::default();
                open.toggle(section.fold_key());
                let Some(closed) = lead_in(&md, &FoldState::default()) else {
                    continue;
                };
                let open = lead_in(&md, &open);
                checked += 1;
                if Some(&closed) != open.as_ref() {
                    failures.push(format!("{md:?}: closed {closed:?}, open {open:?}"));
                }
            }
        }
    }
    assert!(checked > 100, "only {checked} documents were checked");
    assert!(
        failures.is_empty(),
        "{} of {checked} differ, the first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(15)]
    );
}

//! TDD 25.30 and 25.31 on the exported pages: every comment once, and one of its own at the size and
//! weight of a comment, whatever it is beside.

use super::super::{Laid, LineKind};
use super::*;
use crate::export::walk::comments::tests::{with_notes, PLACES};
use crate::export::walk::sections::tests::{capitals, NESTINGS};
use crate::export::{doc, RenderOptions};

const PAGE_WIDTH_PT: f64 = 595.0;
const PAGE_HEIGHT_PT: f64 = 842.0;

fn laid_out(md: &str) -> Laid {
    laid_out_in(md, &crate::theme::Themes::builtin().resolve("system"))
}

fn laid_out_in(md: &str, theme: &Theme) -> Laid {
    let context = crate::testfonts::context();
    lay_out(
        &doc::build(md, &RenderOptions::default()),
        &context,
        PAGE_WIDTH_PT,
        PAGE_HEIGHT_PT,
        theme,
    )
}

/// Each layout on the pages, once, as its text and the height of its first line.
fn texts(laid: &Laid) -> Vec<(String, f64)> {
    let mut last: Option<pango::Layout> = None;
    let mut out = Vec::new();
    for line in &laid.lines {
        match &line.kind {
            LineKind::Text { layout, line, .. } => {
                if last.as_ref() != Some(layout) {
                    let height = pango_to_pt(line.extents().1.height());
                    out.push((layout.text().to_string(), height));
                }
                last = Some(layout.clone());
            }
            LineKind::TableRow { cells, .. } => {
                last = None;
                for cell in cells {
                    out.push((cell.layout.text().to_string(), 0.0));
                }
            }
            LineKind::Rule | LineKind::Image { .. } => last = None,
        }
    }
    out
}

#[test]
fn every_comment_is_on_the_pages_once_and_in_order() {
    for (md, _) in PLACES {
        let all: String = texts(&laid_out(&with_notes(md)))
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        let mut from = 0;
        for n in 0..md.matches('@').count() {
            let note = format!("[note {n};]");
            assert_eq!(all.matches(&note).count(), 1, "{md:?}: {all:?}");
            let at = all.find(&note).expect("counted");
            assert!(from <= at, "out of order: {md:?}: {all:?}");
            from = at;
        }
    }
}

/// The report this began with: a comment below a heading was printed in the heading, at its
/// size. Mutation: lay a [`Block::Comment`] out larger.
#[test]
fn a_comment_of_its_own_is_the_same_size_beside_anything() {
    let alone = texts(&laid_out(&with_notes("@\n")));
    let [(note, height)] = alone.as_slice() else {
        panic!("{alone:?}");
    };
    assert_eq!(note, "[note 0;]");
    let body = texts(&laid_out("Text.\n"))[0].1;
    assert!(*height < body, "{height} beside text of {body}");
    for md in [
        "# H\n\n@\n\n- a\n",
        "@\n\n# H\n",
        "- a\n\n@\n\nb\n",
        "- a\n\n  @\n",
        "- @\n",
        "> q\n>\n> @\n",
        "> # H\n>\n> @\n",
        "| h |\n|---|\n| c |\n\n@\n",
        "```\nc\n```\n\n@\n",
        "<details>\n<summary>S</summary>\n\n@\n\nb\n\n</details>\n",
    ] {
        let laid = texts(&laid_out(&with_notes(md)));
        assert!(
            laid.contains(&(note.clone(), *height)),
            "{md:?}: {laid:?}, expected {note:?} {height}"
        );
    }
}

/// The face, size and weight `note 0;` is drawn in, and how far off the line it stands.
fn look_of_the_note(laid: &Laid) -> (String, i32, pango::Weight, i32) {
    const NOTE: &str = "[note 0;]";
    let layouts = laid.lines.iter().flat_map(|line| match &line.kind {
        LineKind::Text { layout, .. } => vec![layout.clone()],
        LineKind::TableRow { cells, .. } => cells.iter().map(|c| c.layout.clone()).collect(),
        LineKind::Rule | LineKind::Image { .. } => Vec::new(),
    });
    let (layout, at) = layouts
        .filter_map(|layout| {
            let at = layout.text().find(NOTE)?;
            Some((layout, at))
        })
        .next()
        .expect("the note is on the page");
    let mut runs = layout.iter();
    loop {
        if let Some(run) = runs.run_readonly() {
            let item = run.item();
            let start = item.offset() as usize;
            if (start..start + item.length() as usize).contains(&at) {
                use gtk::pango::prelude::FontExt;
                let font = item.analysis().font().describe();
                let family = font.family().unwrap_or_default().to_string();
                return (
                    family,
                    font.size(),
                    font.weight(),
                    runs.baseline() - runs.run_baseline(),
                );
            }
        }
        assert!(runs.next_run(), "the note is drawn");
    }
}

/// Everywhere a comment can share a line with something set in a look of its own.
const LOOKS: &[&str] = &[
    "# Head @\n",
    "## Head @\n",
    "### @ Head\n",
    "#### He @ ad\n",
    "##### Head @\n",
    "###### Head @\n",
    "> ## Head @\n",
    "- ## Head @\n",
    "## **bold @**\n",
    "a **bold @ text** b\n",
    "a *slanted @* b\n",
    "a ***both @*** b\n",
    "a ~~struck @~~ b\n",
    "a ^up @^ b\n",
    "a ~down @~ b\n",
    "a ==marked @== b\n",
    "a [link @](https://e.example) b\n",
    "| h @ |\n|---|\n| c |\n",
    "| h |\n|---|\n| **c @** |\n",
    "<details>\n<summary>S @</summary>\n\nb\n\n</details>\n",
];

/// TDD 25.36: a comment looks like every other comment, whatever its line is set in and
/// whatever the theme sets that in.
#[test]
fn a_comment_in_a_line_looks_like_every_other_in_every_theme() {
    let mut themes = crate::theme::Themes::builtin();
    themes.merge_over_for_test("[themes.loud]\nfont_family = \"serif\"\nheading_font = \"monospace\"\nheading_weight = 900\n");
    for entry in themes.chooser_list() {
        let theme = themes.resolve(&entry.id);
        let own = look_of_the_note(&laid_out_in(&with_notes("@\n"), &theme));
        for md in LOOKS {
            let laid = laid_out_in(&with_notes(md), &theme);
            assert_eq!(look_of_the_note(&laid), own, "{}: {md:?}", entry.id);
        }
    }
}

/// One in a heading's own line stays on it.
#[test]
fn a_comment_in_a_headings_line_stays_on_it() {
    let laid = texts(&laid_out(&with_notes("# Head @\n")));
    assert_eq!(laid.len(), 1, "{laid:?}");
    assert_eq!(laid[0].0, "Head [note 0;]");
}

/// One that opens a paragraph is set apart from its first word, as one that ends it is from
/// the last.
#[test]
fn a_comment_that_opens_a_paragraph_does_not_run_into_it() {
    let laid = texts(&laid_out(&with_notes("@\nText.\n")));
    assert_eq!(laid.len(), 1, "{laid:?}");
    assert_eq!(laid[0].0.trim(), "[note 0;] Text.");
}

/// TDD 25.35 on the exported pages: every word around badly nested section tags.
#[test]
fn a_badly_nested_section_is_whole() {
    for (md, _) in NESTINGS {
        let pages: String = texts(&laid_out(md)).into_iter().map(|(t, _)| t).collect();
        assert_eq!(capitals(&pages), capitals(md), "{md:?}: {pages:?}");
    }
}

//! Find Next keeps its place when a disclosure is toggled in front of it (TDD 11.12).
//!
//! Its own module, like `bartests` and `splittests`: these drive the preview's fold
//! control through the window, and `window/find.rs` is already the largest file in the
//! tree.

use super::super::testkit::test_app;
use super::testkit::{readout, search};
use super::SearchDir;
use crate::winstate::state;
use gtk::prelude::*;
use gtk::ApplicationWindow;

/// Two matches above a collapsed disclosure that holds two more, then three below it.
/// The summary line carries no match, so the count is the same collapsed or open.
const MD: &str = "note before the fold\n\nnote again before it\n\n<details>\n<summary>Hidden section</summary>\n\nnote hidden one\n\nnote hidden two\n\n</details>\n\nnote in the passage\n\nnote also in the passage\n\nnote at the very end\n";
const TOTAL: i32 = 7;

fn preview_view(win: &ApplicationWindow) -> crate::codeview::CodePreviewView {
    match super::find_target(win) {
        super::FindTarget::Preview(view) => view,
        _ => panic!("preview mode must resolve a preview view"),
    }
}

/// Buffer offset where `needle` starts in the preview as it stands now.
fn offset_of(view: &crate::codeview::CodePreviewView, needle: &str) -> i32 {
    view.buffer()
        .start_iter()
        .forward_search(needle, gtk::TextSearchFlags::empty(), None)
        .unwrap_or_else(|| panic!("the preview must render {needle:?}"))
        .0
        .offset()
}

/// Where the current body match starts, if there is one.
fn selected_at(view: &crate::codeview::CodePreviewView) -> Option<i32> {
    super::testkit::current_match(&view.buffer()).map(|(start, _)| start)
}

fn step(win: &ApplicationWindow, dir: SearchDir) {
    let st = state(win).expect("an active tab");
    super::find_step(win, &st.search_context, dir);
}

/// **Expanding a block above the current match keeps the reader on that match**
/// (TDD 11.12, MANUAL-TEST 11.12).
///
/// The reader steps backwards onto "6 of 7" (below the folded block, so the step never
/// opens it), then opens the block with its chevron. The splice rewrites the buffer
/// above the match and rebuilds the hit list. The readout must still name the match the
/// reader is on, and Next must go to the one after it. Before the fix the splice's find
/// refresh dropped the cursor: the readout fell to "7 matches" and Next went to "1 of 7"
/// at the top of the document.
///
/// The toggle goes through the control, not the splice, because a click whose handler
/// never reaches the splice changes nothing and looks the same from here.
///
/// Mutation checks: restoring the cursor reset in the boundary refresh
/// (`findbar::refresh_preview_find_highlight` not carrying it) fails the "6 of 7"
/// readout; carrying the cursor as a raw buffer offset instead of a source anchor fails
/// it too, because the expansion moves every offset below the block.
#[gtktest::test]
fn expanding_a_fold_above_the_current_match_keeps_find_next_in_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    let app = test_app("com.extollit.scribobulate.integrationtest.findcursorfold");
    let win = crate::window::new_window(&app, "IT-findcursorfold", MD, None);
    win.change_action_state("view-mode", &"preview".to_variant());
    crate::testpump::drain_for(
        crate::testpump::Clock::Frame,
        std::time::Duration::from_millis(200),
    );
    search(&win, "note");
    assert_eq!(
        readout(&win),
        format!("{TOTAL} matches"),
        "precondition: the hidden matches are counted"
    );

    step(&win, SearchDir::Backward);
    step(&win, SearchDir::Backward);
    let view = preview_view(&win);
    let held = offset_of(&view, "note also in the passage");
    assert_eq!(readout(&win), format!("6 of {TOTAL}"), "precondition");
    assert_eq!(
        selected_at(&view),
        Some(held),
        "precondition: the reader is on the match below the block"
    );

    let generation = view.render_generation();
    let toggle = crate::preview::scrib_render_data(&view)
        .expect("the preview carries render data")
        .borrow()
        .disclosure_lines[0]
        .1
        .clone();
    toggle.set_active(!toggle.is_active());
    crate::testpump::until(
        crate::testpump::Clock::Idle,
        "the disclosure's splice to land",
        || view.render_generation() != generation,
    );
    let view = preview_view(&win);
    assert!(
        offset_of(&view, "note hidden two") < offset_of(&view, "note also in the passage"),
        "precondition: the block is open above the held match"
    );
    assert_ne!(
        offset_of(&view, "note also in the passage"),
        held,
        "precondition: the expansion moved the held match's buffer offset"
    );

    assert_eq!(
        readout(&win),
        format!("6 of {TOTAL}"),
        "the readout must still name the match the reader is on"
    );
    assert_eq!(
        selected_at(&view),
        Some(offset_of(&view, "note also in the passage")),
        "the current match must still be marked where it now sits"
    );

    step(&win, SearchDir::Forward);
    assert_eq!(
        readout(&win),
        format!("{TOTAL} of {TOTAL}"),
        "Find Next must go to the match after the one held"
    );
    assert_eq!(
        selected_at(&view),
        Some(offset_of(&view, "note at the very end")),
        "Find Next must land on the next match in the document"
    );
}

/// Closed sections in containers, each holding the word twice in a shape of its own, with
/// the word once above and once below them.
const CONTAINED: &str = "note above\n\n\
    > <details>\n> <summary>Quoted</summary>\n>\n> Quoted **note** body.\n>\n> > its note\n>\n> </details>\n\n\
    > > <details>\n> > <summary>Deep</summary>\n> >\n> > Deep note body\n> lazy note line\n> >\n> > </details>\n\n\
    100. > <details>\n     > <summary>Listed</summary>\n     >\n     > Listed note body.\n     >\n     > ```\n     > > note code\n     > ```\n     >\n     > </details>\n\n\
    > <details><summary>Compact</summary>\n> Compact note body\n> last note line\n> </details>\n\n\
    note below\n";

/// The preview's line holding `label`.
fn line_of(view: &crate::codeview::CodePreviewView, label: &str) -> String {
    let buf = view.buffer();
    buf.slice(&buf.start_iter(), &buf.end_iter(), true)
        .lines()
        .find(|line| line.contains(label))
        .unwrap_or_else(|| panic!("the preview must render {label:?}"))
        .to_owned()
}

/// A closed section inside a quote shows a preview of its text, and find counts and
/// reaches the matches it hides (TDD 2.26, 2.26c, 11.10; MANUAL-TEST 2.26-contained).
///
/// Mutation check: reducing a contained body from its own slice of the source, as it was
/// before, leaves the first section's line with its label alone.
#[gtktest::test]
fn find_reaches_closed_sections_inside_quotes_and_lists() {
    const PREVIEWS: [(&str, &str); 4] = [
        ("Quoted", " Quoted Quoted note body. its note…"),
        ("Deep", " Deep Deep note body lazy note line…"),
        ("Listed", " Listed Listed note body. > note code…"),
        ("Compact", " Compact Compact note body last note line…"),
    ];
    const CONTAINED_TOTAL: i32 = 10;
    let _teardown = crate::window::testkit::Teardown::new();
    let app = test_app("com.extollit.scribobulate.integrationtest.findquotedfold");
    let win = crate::window::new_window(&app, "IT-findquotedfold", CONTAINED, None);
    win.change_action_state("view-mode", &"preview".to_variant());
    crate::testpump::drain_for(
        crate::testpump::Clock::Frame,
        std::time::Duration::from_millis(200),
    );
    let view = preview_view(&win);
    for (label, want) in PREVIEWS {
        let line = line_of(&view, label);
        assert!(line.ends_with(want), "{label}: {line:?}");
    }

    search(&win, "note");
    assert_eq!(readout(&win), format!("{CONTAINED_TOTAL} matches"));
    // Every match in turn, each marked on the page: the word on screen, not beside it.
    let mut last = -1;
    for nth in 1..=CONTAINED_TOTAL {
        step(&win, SearchDir::Forward);
        // A step into a closed section lands once the section has opened.
        crate::testpump::until(crate::testpump::Clock::Idle, "the step to land", || {
            super::testkit::readout_now(&win) == format!("{nth} of {CONTAINED_TOTAL}")
        });
        let view = preview_view(&win);
        let at = selected_at(&view).expect("the match is on the page");
        assert!(at > last, "match {nth} comes after the one before it");
        last = at;
        let buf = view.buffer();
        let word = buf.slice(&buf.iter_at_offset(at), &buf.iter_at_offset(at + 4), true);
        assert_eq!(word, "note", "match {nth}");
    }

    // Closed again in place, the preview comes back: the splice writes its own.
    let view = preview_view(&win);
    let generation = view.render_generation();
    let toggle = crate::preview::scrib_render_data(&view)
        .expect("the preview carries render data")
        .borrow()
        .disclosure_lines[0]
        .1
        .clone();
    toggle.set_active(false);
    crate::testpump::until(crate::testpump::Clock::Idle, "the section to close", || {
        view.render_generation() != generation
    });
    let line = line_of(&preview_view(&win), "Quoted");
    assert!(line.ends_with(PREVIEWS[0].1), "{line:?}");
}

/// Every closed section on the page, opened, until none is left.
fn open_everything(win: &ApplicationWindow) {
    loop {
        let view = preview_view(win);
        let closed = crate::preview::scrib_render_data(&view)
            .expect("the preview carries render data")
            .borrow()
            .disclosure_lines
            .iter()
            .map(|(_, toggle)| toggle.clone())
            .find(|toggle| !toggle.is_active());
        let Some(toggle) = closed else { return };
        let generation = view.render_generation();
        toggle.set_active(true);
        crate::testpump::until(crate::testpump::Clock::Idle, "the section to open", || {
            preview_view(win).render_generation() != generation
        });
    }
}

/// A closed section holding `body`, as a document.
fn section_of(body: &str) -> String {
    format!("<details>\n<summary>S</summary>\n\n{body}\n\n</details>\n")
}

/// The same for what a section draws but does not write: an image shows a picture, or a
/// placeholder whose reason is a tooltip, and in neither case its alt text (TDD 2.5).
#[gtktest::test]
fn a_closed_section_counts_nothing_an_image_does_not_show() {
    let shapes: Vec<(String, i32)> = [
        ("![note](logo.png) note", 1),
        ("![note](missing.png) note", 1),
        ("![note](https://example.invalid/a.png) note", 1),
        ("![a *note* `note` ![note](b.png)](missing.png) note", 1),
        ("[![note](missing.png)](x) note", 1),
        ("<img src=\"missing.png\" alt=\"note\"> note", 1),
        // A picture parts the text around it, so no word runs through one.
        ("no![x](missing.png)te", 0),
        ("no<img src=\"missing.png\">te", 0),
        ("no<br>te, no<b>te</b>", 1),
        ("no*te* no`te` ==no==te no\\\nte", 3),
        (
            "| a | b |\n|---|---|\n| note | ![note](missing.png) |\n| no | te |",
            1,
        ),
        ("| a |\n|---|\n| no![x](missing.png)te |", 1),
        ("- [ ] note\n\n```\nnote\n```\n\n## note", 3),
    ]
    .into_iter()
    .map(|(body, want)| (section_of(body), want))
    .collect();
    let shapes: Vec<(&str, i32)> = shapes.iter().map(|(md, n)| (md.as_str(), *n)).collect();
    assert_same_closed_as_open("images", &shapes);
}

/// Find counts as many matches with a section closed as it does with the section open,
/// however the section's text shares its raw-HTML blocks with the tags (TDD 11.10).
///
/// Each shape is `(markdown, matches)`, the number being what the open page shows.
#[gtktest::test]
fn a_closed_section_counts_what_opening_it_shows() {
    assert_same_closed_as_open("tags", &[
        // On the summary's own line, and on the line below it, with Markdown after it.
        ("<details><summary>S</summary>note here\n\nnote two\n\n</details>\n", 2),
        ("<details>\n<summary>S</summary>\nnote here\n\nnote two\n\n</details>\n", 2),
        // In the block that closes the section.
        ("<details>\n<summary>S</summary>\n\nnote one\n\n</p>note two</details>\n", 2),
        ("<details>\n<summary>S</summary>\n\nnote one\n\n<!-- c -->note two\n</details>\n", 2),
        ("<details>\n<summary>S</summary>\n\nnote one\n</details>\n", 1),
        // In a block of its own between them.
        ("<details>\n<summary>S</summary>\n\nx\n\n</p>note one\n\nnote two\n\n</details>\n", 2),
        // One block throughout: the text is literal, its `*` and line breaks included.
        ("<details><summary>S</summary>note *no*te\nnote</details>\n", 2),
        ("<details><summary>S</summary>note<br>note</details>\n", 2),
        // An inner section's label is part of the outer one's body; its own is not.
        ("<details><summary>note</summary>\n\n<details><summary>note in</summary>note</details>\n\n</details>\n", 3),
        // Two sections in one block keep to their own text.
        ("<details><summary>A</summary>note a</details><details><summary>B</summary>note b</details>\n", 2),
        // Text the page never shows is not counted.
        ("<details><summary>S</summary>x<script>note</script>\n\n<div>note</div>\n\nnote\n\n</details>\n", 1),
        // The same inside a quote and a list item.
        ("> <details><summary>S</summary>note here\n>\n> note two\n>\n> </details>\n", 2),
        ("- <details><summary>S</summary>note here\n\n  note two\n\n  </p>note</details>\n", 3),
    ]);
}

/// A search never reads the document again for its closed sections: their texts are kept
/// with the render, for as long as it is on the page.
#[gtktest::test]
fn searching_reads_no_document_again() {
    use crate::renderer::disclosure::READS;
    let _teardown = crate::window::testkit::Teardown::new();
    let app = test_app("com.extollit.scribobulate.integrationtest.foldcount.reads");
    let md = format!("{}\n{}", section_of("note one"), section_of("note two"));
    let win = crate::window::new_window(&app, "IT-foldreads", &md, None);
    win.change_action_state("view-mode", &"preview".to_variant());
    crate::testpump::drain_for(
        crate::testpump::Clock::Frame,
        std::time::Duration::from_millis(200),
    );
    let before = READS.with(std::cell::Cell::get);
    assert!(
        before > 0,
        "precondition: the closed sections were read once"
    );
    for (query, want) in [("n", "3 matches"), ("no", "2 matches"), ("two", "1 match")] {
        search(&win, query);
        super::testkit::until_readout(&win, want, "a closed section's matches");
    }
    assert_eq!(READS.with(std::cell::Cell::get), before);
}

/// Every shape reads its own number of matches of `note`, closed and then open.
fn assert_same_closed_as_open(app: &str, shapes: &[(&str, i32)]) {
    let _teardown = crate::window::testkit::Teardown::new();
    let app = test_app(&format!(
        "com.extollit.scribobulate.integrationtest.foldcount.{app}"
    ));
    let mut wrong = Vec::new();
    for (md, want) in shapes.iter().copied() {
        let win = crate::window::new_window(&app, "IT-findfoldcount", md, None);
        win.change_action_state("view-mode", &"preview".to_variant());
        crate::testpump::drain_for(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_millis(200),
        );
        search(&win, "note");
        let closed = super::testkit::readout_after_quiet(&win);
        open_everything(&win);
        let open = super::testkit::readout_after_quiet(&win);
        let total = |readout: &str| -> i32 {
            readout
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .next_back()
                .unwrap_or(0)
        };
        if total(&open) != want || total(&closed) != want {
            wrong.push(format!(
                "closed {closed:?}, open {open:?}, for {want}: {md:?}"
            ));
        }
        win.close();
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

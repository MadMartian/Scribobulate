//! While the find bar is open the selection is a tint laid over the text, and it does the
//! same to a table cell as to a paragraph: TDD 2.9b and 11.24, read off the drawn page in
//! every theme, for a selection of the page and one inside a cell.

use super::super::testkit::test_app;
use super::looktests::{body_rect, cell_rect, commonest, hex, in_every_theme, next_frame, same};
use super::testkit::{search, until_readout};
use crate::codeview::painttest::framebuffer_of;
use crate::codeview::CodePreviewView;
use crate::palette::{finding_selection, over};
use crate::testpump::{until, Clock};
use gtk::prelude::*;
use gtk::{gdk, ApplicationWindow, Label};

/// One of each kind of text with a fill or an ink of its own. The block is a glyph that is
/// all ink, as in `looktests`; the word names the kind.
const KINDS: &str = "plain█ ==marked█== {==noted█==}{>>why<<} {++added█++} {--gone█--} \
                     [link█](https://a.invalid) `code█` ~~struck█~~";
const WORDS: [&str; 8] = [
    "plain█",
    "marked█",
    "noted█",
    "added█",
    "gone█",
    "link█",
    "code█",
    "struck█",
];

/// The fill and the ink of one word.
type Look = (gdk::RGBA, gdk::RGBA);

/// The window with `KINDS` in a paragraph, a header cell and a body cell, the find bar open
/// on a word that none of them holds.
fn page(name: &str) -> (ApplicationWindow, CodePreviewView, [Label; 2]) {
    let app = test_app(&format!(
        "com.extollit.scribobulate.integrationtest.wash{name}"
    ));
    let doc = format!("{KINDS}\n\n| {KINDS} |\n| --- |\n| {KINDS} |\n\nclosing words\n");
    let win = crate::window::new_window(&app, "IT-wash", &doc, None);
    crate::window::change_action_state(&win, "view-mode", &"preview".to_variant());
    win.set_default_size(1000, 900);
    win.present();
    search(&win, "closing");
    until_readout(&win, "1 match", "the count");
    let view = crate::window::zoom::get_preview_view(&win).expect("a preview");
    until(Clock::Frame, "the page to be laid out", || {
        view.width() > 400
    });
    let cells: Vec<Label> = crate::preview::cell_search_targets(&view)
        .iter()
        .map(|(_, label)| label.clone())
        .collect();
    (win, view, cells.try_into().expect("two cells"))
}

/// Each word as it is drawn now: the paragraph's, then the header's, then the body cell's.
fn drawn(view: &CodePreviewView, cells: &[Label; 2]) -> Vec<(String, Look)> {
    next_frame(view);
    let (w, h) = (view.width(), view.height());
    let width = usize::try_from(w).expect("mapped");
    let frame = framebuffer_of(view, f64::from(w), f64::from(h));
    let look = |[letters, block]: [gdk::Rectangle; 2]| {
        let ink = commonest(&frame, width, block, None);
        (commonest(&frame, width, letters, Some(ink)), ink)
    };
    let buf = view.buffer();
    let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
    let mut out = Vec::new();
    for word in WORDS {
        let byte = text.find(word).expect("in the paragraph");
        let at = i32::try_from(text[..byte].chars().count()).expect("short");
        let end = at + i32::try_from(word.chars().count()).expect("short");
        let parts = [(at, end - 1), (end - 1, end)].map(|(a, b)| body_rect(view, a, b));
        out.push((format!("prose {word}"), look(parts)));
    }
    for (place, cell) in ["header", "cell"].iter().zip(cells) {
        let text = cell.text();
        for word in WORDS {
            let at = text.find(word).expect("in the cell");
            let (block, end) = (at + word.len() - '█'.len_utf8(), at + word.len());
            let parts = [(at, block), (block, end)].map(|(a, b)| cell_rect(view, cell, a, b));
            out.push((format!("{place} {word}"), look(parts)));
        }
    }
    out
}

fn select_cell(cell: &Label, to: i32) {
    cell.grab_focus();
    cell.select_region(0, to);
    assert!(cell.selection_bounds().is_some(), "the cell is selected");
}

/// Every word under a selection, in a paragraph, a header cell or a body cell, and under
/// either kind, is the same word with the one tint over it; and a cell follows its own
/// selection as it grows.
///
/// Mutation: let GTK draw a selected cell (`wash` unused), or ink the cells of a spanned
/// table; either leaves the cells' fills and inks untinted or gone. Keep no throwaway
/// drawing in `draw_selected_cell`, and the grown selection is never drawn.
#[gtktest::test]
fn the_tint_does_the_same_to_a_cell_as_to_a_paragraph() {
    let _teardown = crate::window::testkit::Teardown::new();
    let mut faults = Vec::new();
    in_every_theme(|theme, stated| {
        let (win, view, cells) = page(&theme.replace('-', ""));
        let tint = finding_selection(stated);
        let buf = view.buffer();
        let plain = drawn(&view, &cells);
        let mut check = |state: &str, wanted: &str, now: Vec<(String, Look)>| {
            for ((place, (fill, ink)), (_, (fill_now, ink_now))) in plain.iter().zip(now) {
                if !place.starts_with(wanted) {
                    continue;
                }
                let (fill, ink) = (over(*fill, tint), over(*ink, tint));
                let line = format!(
                    "{theme:12} {state:9} {place:15} {}/{} wanted {}/{}",
                    hex(fill_now),
                    hex(ink_now),
                    hex(fill),
                    hex(ink)
                );
                println!("{line}");
                if !same(fill_now, fill) || !same(ink_now, ink) {
                    faults.push(line);
                }
            }
        };
        buf.select_range(&buf.start_iter(), &buf.end_iter());
        check("page", "", drawn(&view, &cells));
        buf.select_range(&buf.start_iter(), &buf.start_iter());
        for (place, cell) in ["header", "cell"].iter().zip(&cells) {
            select_cell(cell, 2);
            next_frame(&view);
            select_cell(cell, -1);
            check("own", place, drawn(&view, &cells));
            cell.select_region(0, 0);
        }
        check_untinted(theme, &plain, &drawn(&view, &cells));
        crate::window::testkit::teardown([win], view);
    });
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Nothing of the tint is left once the selection is gone.
fn check_untinted(theme: &str, before: &[(String, Look)], after: &[(String, Look)]) {
    for ((place, (fill, ink)), (_, (fill_now, ink_now))) in before.iter().zip(after) {
        assert!(
            same(*fill, *fill_now) && same(*ink, *ink_now),
            "{theme} {place}: {}/{} is not {}/{} again",
            hex(*fill_now),
            hex(*ink_now),
            hex(*fill),
            hex(*ink)
        );
    }
}

fn close_bar(win: &ApplicationWindow) {
    crate::window::state(win)
        .expect("a tab")
        .chrome()
        .find_entry
        .emit_by_name::<()>("stop-search", &[]);
}

/// Every word in the table is drawn as the paragraph's plain selected word is.
fn check_solid(theme: &str, solid: &[(String, Look)]) {
    let (_, (fill, ink)) = solid[0];
    for (place, (fill_now, ink_now)) in solid {
        assert!(
            place.starts_with("prose") || (same(*fill_now, fill) && same(*ink_now, ink)),
            "{theme} {place}: {}/{} beside prose {}/{}",
            hex(*fill_now),
            hex(*ink_now),
            hex(fill),
            hex(ink)
        );
    }
}

/// Closing the bar makes the selection solid over the paragraph and the table in the same
/// frame, and opening it makes both see-through again. Mutation: do not re-read the look on
/// the bar's toggle (`refresh_selection_marks`).
#[gtktest::test]
fn the_bar_switches_the_cells_and_the_paragraph_together() {
    let _teardown = crate::window::testkit::Teardown::new();
    in_every_theme(|theme, _| {
        let (win, view, cells) = page(&format!("toggle{}", theme.replace('-', "")));
        let buf = view.buffer();
        buf.select_range(&buf.start_iter(), &buf.end_iter());
        let tinted = drawn(&view, &cells);
        close_bar(&win);
        let solid = drawn(&view, &cells);
        check_solid(theme, &solid);
        search(&win, "closing");
        until_readout(&win, "1 match", "the count");
        buf.select_range(&buf.start_iter(), &buf.end_iter());
        check_untinted(theme, &tinted, &drawn(&view, &cells));
        crate::window::testkit::teardown([win], view);
    });
}

/// A tab that was behind another when the bar closed shows the solid selection when it comes
/// to the front. Mutation: re-read only the cells' own selections as a preview is mapped.
#[gtktest::test]
fn a_tab_behind_another_follows_the_bar_when_it_is_shown() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _app = super::super::testkit::ThemeSheet::of_the_app();
    let candy = crate::theme::Themes::builtin().resolve("candy");
    let _theme = super::super::testkit::ThemeInForce::new(candy);
    let (win, view, cells) = page("behind");
    let buf = view.buffer();
    buf.select_range(&buf.start_iter(), &buf.end_iter());
    drawn(&view, &cells);
    let first = crate::window::state(&win).expect("a tab");
    crate::window::create_tab_in_window(&win, "other", None, false, false).expect("a second tab");
    until(Clock::Frame, "the first tab to be hidden", || {
        !view.is_mapped()
    });
    close_bar(&win);
    first.chrome().tabs.focus_page(&first.content_box);
    until(Clock::Frame, "the first tab to be shown", || {
        view.is_mapped()
    });
    check_solid("candy", &drawn(&view, &cells));
}

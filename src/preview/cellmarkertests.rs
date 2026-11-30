//! A table cell's comment markers sit on the cell's row, whatever kind of comment it is
//! (TDD 17.71 in a table; Document Rendering CAM row 2).
//!
//! A marker reaches its cell's row only when `cells::attach_cell_marker_widgets` pairs
//! it with the cell's label. That pairing used to test the marker's cleaned range for
//! OVERLAP with the span of the cell's content, and a comment that keeps no text — a
//! follow-up after a claim's own comment, or a point comment — has an EMPTY range at
//! the content's edge or in the cell's padding, which overlaps nothing. Its chip stayed
//! at the table's anchor line, above the table. MEASURED before the fix: the follow-up
//! in `| {~~a~>b~~}{>>note<<}{>>follow-up<<} |` sat at cleaned 48..48 against a content
//! span of 26..48; a trailing point comment one byte past the content, a leading one one
//! byte before it, and a cell holding nothing but a comment had no span at all.
//!
//! The assertion is on the chip's painted row, the outermost thing the reader sees, not
//! only on the pairing that produces it: each case cell shares a row with a peer cell
//! whose highlight always paired, and the chips must land level with the peer's.

use crate::codeview::CodePreviewView;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

/// Each case's cell, everything between its two pipes, beside a peer highlight in the
/// third body row. The comment that keeps no text is the LAST marker in each document.
const CASES: &[&str] = &[
    // The reported shape (a real plan's keymap table): a suggested replacement, its
    // comment, and a follow-up comment after it.
    " {~~Ctrl+8~>Ctrl+Shift+Alt+8~~}{>>Claude: this won't fire.<<}{>>What about `*` instead of `8` then?<<} ",
    // A follow-up to a plain highlight's comment.
    " {==claim==}{>>first<<}{>>follow-up<<} ",
    // Point comments: after the text, before it, and alone in the cell.
    " word {>>trailing point<<} ",
    " {>>leading point<<} word ",
    " {>>alone<<} ",
    // Written flush against a pipe, so the comment sits exactly ON the cell's edge: the
    // end, then the start. The padding in the cases above would let a test of the
    // cell's strict interior pass them; these two need the edges counted as the cell's.
    " word{>>flush end<<}",
    "{>>flush start<<}word ",
];

/// A table whose third body row holds the peer highlight and `case`. Prose above it so
/// the table's anchor line is not the top of the view, and two rows above the case so
/// its row is not the table's top either: a marker left on the anchor line is then
/// visibly higher than the peer's.
fn document(case: &str) -> String {
    format!(
        "Intro paragraph.\n\nAnother paragraph.\n\n\
         | Peer | Case |\n|---|---|\n\
         | {{==top==}}{{>>top note<<}} | one |\n\
         | two | three |\n\
         | {{==peer==}}{{>>peer note<<}} |{case}|\n"
    )
}

/// The `CodePreviewView` inside the pane `render` builds.
fn view_of(pane: &gtk::Widget) -> CodePreviewView {
    crate::preview::view_of(pane).expect("the preview tree render() built")
}

/// Present `pane` in a window and wait for every marker of the document to paint.
fn present(pane: &gtk::Widget, view: &CodePreviewView) -> gtk::Window {
    let win = gtk::Window::new();
    win.set_default_size(800, 600);
    win.set_child(Some(pane));
    win.present();
    let want = view.imp().markers.borrow().len();
    crate::testpump::until(crate::testpump::Clock::Frame, "every chip to paint", || {
        painted(view) == want
    });
    win
}

/// How many markers the last paint gave a chip. Markers sharing a row share one chip
/// (a count), so this sums the markers each chip stands for.
fn painted(view: &CodePreviewView) -> usize {
    view.imp()
        .marker_hitboxes
        .borrow()
        .iter()
        .map(|(_, indices)| indices.len())
        .sum()
}

/// The painted chip top of marker `index`.
fn chip_y(view: &CodePreviewView, index: usize) -> i32 {
    view.marker_chip_rect(index)
        .unwrap_or_else(|| panic!("marker {index} has a chip"))
        .y()
}

/// Every marker after the peer's must be paired with a cell and drawn level with the
/// peer, below the first row's chip.
fn assert_on_the_peers_row(view: &CodePreviewView, case: &str) {
    let markers = view.imp().markers.borrow();
    // Markers are in document order: top note, peer note, then the case's.
    assert!(markers.len() >= 3, "{case:?}: {} markers", markers.len());
    for (i, m) in markers.iter().enumerate() {
        assert!(
            m.cell_widget.is_some(),
            "{case:?}: marker {i} (cleaned {:?}) is paired with its cell",
            m.source.cleaned_content
        );
    }
    let count = markers.len();
    drop(markers);
    let (top, peer) = (chip_y(view, 0), chip_y(view, 1));
    assert!(
        peer > top,
        "{case:?}: the fixture's rows differ ({top} vs {peer})"
    );
    for i in 2..count {
        assert_eq!(
            chip_y(view, i),
            peer,
            "{case:?}: marker {i} sits level with its row's peer"
        );
    }
}

/// A fresh render: every comment in a cell, the ones that keep no text included, draws
/// its chip on the cell's row.
#[gtktest::test]
fn every_comment_in_a_table_cell_marks_the_cells_row() {
    for case in CASES {
        let pane = crate::preview::render(
            None,
            &document(case),
            None,
            1.0,
            false,
            &crate::fold::FoldState::default(),
        );
        let view = view_of(&pane);
        let win = present(&pane, &view);
        assert_on_the_peers_row(&view, case);
        crate::testpump::destroy_after_tooltip_delay(&win, || ());
    }
}

/// The in-place annotation refresh re-pairs markers through the same rule: adding a
/// follow-up comment to an already rendered cell (no visible text changes, so the
/// refresh stays in place) draws its chip on the cell's row too.
#[gtktest::test]
fn a_follow_up_added_in_place_marks_the_cells_row() {
    let before = document(" {==claim==}{>>first<<} ");
    let after = document(" {==claim==}{>>first<<}{>>follow-up<<} ");
    let pane = crate::preview::render(
        None,
        &before,
        None,
        1.0,
        false,
        &crate::fold::FoldState::default(),
    );
    let view = view_of(&pane);
    let win = present(&pane, &view);
    let sw = view
        .parent()
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("the view sits in its scroller");
    assert!(
        crate::preview::refresh_annotations_in_place(&sw, &after, None, 1.0, false),
        "a comment keeps no text, so the refresh stays in place"
    );
    let want = view.imp().markers.borrow().len();
    assert_eq!(want, 4, "the follow-up has a marker of its own");
    crate::testpump::until(
        crate::testpump::Clock::Frame,
        "the follow-up's chip to paint",
        || painted(&view) == want,
    );
    assert_on_the_peers_row(&view, "in place");
    crate::testpump::destroy_after_tooltip_delay(&win, || ());
}

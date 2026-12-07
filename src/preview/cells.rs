//! Table-cell helpers: collecting the selectable `GtkLabel` cells of the anchored
//! `ScribTableWidget`s, attaching each cell's per-cell source map as qdata, and
//! enumerating per-cell find targets. Cells are selection islands (ScrAP-10)
//! whose text lives in `GtkLabel` children, not the buffer.

use super::qdata::scrib_render_data;
use crate::codeview::CodePreviewView;
use crate::saferizer::qdata_key::QdataKey;
use crate::sourcemap::SourceMap;
use crate::widgets::table::ScribTableWidget;
use gtk::prelude::*;
use gtk::{Label, TextChildAnchor};
use std::rc::Rc;

/// Each table cell's own char-precise source map, stored on its cell `GtkLabel`.
/// `None` for a label that was never tagged (e.g. a link-only cell). This key
/// lives here, not in `preview/qdata.rs`, because the payload is per-cell.
const CELL_SOURCEMAP: QdataKey<Rc<SourceMap>> = QdataKey::new("scrib-cell-sourcemap");

/// Collect every selectable `GtkLabel` cell from the anchored table widgets, so the
/// copy action can track per-cell selections (tables are selection islands — ScrAP-10).
/// Cells are direct children of each `ScribTableWidget`.
pub(super) fn collect_cell_labels(anchored: &[(TextChildAnchor, gtk::Widget)]) -> Vec<Label> {
    let mut labels = Vec::new();
    for (_, widget) in anchored {
        let Ok(table) = widget.clone().downcast::<ScribTableWidget>() else {
            continue;
        };
        let mut child = table.first_child();
        while let Some(c) = child {
            let next = c.next_sibling();
            if let Ok(label) = c.downcast::<Label>() {
                labels.push(label);
            }
            child = next;
        }
    }
    labels
}

/// Attach each table cell's own source map to its cell label as qdata, so the
/// copy-clipboard handler can resolve an in-cell selection to char-precise
/// Markdown (bold/italic/code/link preserved). `cell_maps` is one tree per
/// `TableCell` in document (row-major) order — the exact order the cell widgets
/// are parented, so the k-th direct child pairs with `cell_maps[k]`.
pub(super) fn attach_cell_sourcemaps(
    anchored: &[(TextChildAnchor, gtk::Widget)],
    cell_maps: &[SourceMap],
) {
    let mut k = 0usize;
    for (_, widget) in anchored {
        let Ok(table) = widget.clone().downcast::<ScribTableWidget>() else {
            continue;
        };
        let mut child = table.first_child();
        while let Some(c) = child {
            let next = c.next_sibling();
            if let Some(tree) = cell_maps.get(k) {
                if let Ok(label) = c.clone().downcast::<Label>() {
                    set_cell_sourcemap(&label, tree.clone());
                }
            }
            k += 1;
            child = next;
        }
    }
}

/// Store a cell's source map on its label under the [`CELL_SOURCEMAP`] key.
fn set_cell_sourcemap(label: &Label, tree: SourceMap) {
    CELL_SOURCEMAP.set(label, Rc::new(tree));
}

// Mapping a cell's buffer-space Y (the ZZ/N seam): to place chrome (a marker chip,
// a scroll-nudge target) at a table cell's row, do NOT translate the cell `GtkLabel`
// into the *view* and add the scroll back — before the anchor line validates,
// `gtk_text_view_allocate_children` parks every anchored child at an off-screen
// placeholder (x=-w, y=-h with a correct SIZE but wrong POSITION, gtktextview.c:4442),
// so a cell→view translate reads a poisoned origin and yields a wrong-but-nonzero Y
// (bug C). Instead translate the cell INTO its `ScribTableWidget` ancestor (a local
// subtree transform, immune to the placeholder and to scroll) and add the table-top
// buffer-Y from the cache-free `line_yrange(table_anchor)` — never `get_iter_location`,
// which validates mid-snapshot (GTK4Rs/AP-22). This is the shared `codeview.rs::cell_row_y_h`
// helper, used by BOTH `CodePreviewView::snapshot_layer` (marker chips) and
// `scroll_to_cell_offset` (find's cell scroll-to-hit).

/// Give the LIVE cell `live` the source map a fresh render built for its counterpart
/// `fresh`, or none when `fresh` has none — the in-place annotation refresh keeps the
/// live labels, so their maps are the ones that must change. A suggestion in a cell
/// changes the cell's text (the old side struck, the new side added) while the body
/// buffer stays identical, so a live cell left with the previous render's map resolves
/// every later selection in it, and in each cell after it, against offsets the edit
/// moved.
pub(super) fn adopt_cell_sourcemap(live: &Label, fresh: &Label) {
    match CELL_SOURCEMAP.get(fresh) {
        Some(tree) => CELL_SOURCEMAP.set(live, tree),
        None => {
            CELL_SOURCEMAP.steal(live);
        }
    }
}

/// Whether a marker whose cleaned range is `claim` belongs to the table cell whose
/// cleaned extent (everything between its pipes) is `cell`.
///
/// A claim — a highlight, a suggested edit's visible text — keeps text, and belongs to
/// the cell it overlaps. A comment that keeps no text (a point comment, or a follow-up
/// written after a claim's own comment) has an EMPTY range, which overlaps nothing; it
/// belongs to the cell it sits in, ends included: a comment written straight against
/// the next pipe sits exactly at the cell's end, and one written first in a pipe-less
/// row's cell exactly at its start. Neighbouring extents never touch — a pipe lies
/// between them — so an inclusive end cannot claim the next cell's marker.
///
/// GEP-109: an empty range overlaps nothing, and a fixture with the comment inside the
/// cell's padding cannot tell overlap from containment — the tests put it on each edge.
pub(super) fn marker_in_cell(
    claim: &std::ops::Range<usize>,
    cell: &std::ops::Range<usize>,
) -> bool {
    if claim.is_empty() {
        cell.start <= claim.start && claim.start <= cell.end
    } else {
        claim.start < cell.end && cell.start < claim.end
    }
}

/// Pair each marker that lives in a table cell with a weak ref to that
/// cell's `GtkLabel` (cell-marker pairing; table cells). `cell_src_spans` is
/// row-major per table-child (same order as [`attach_cell_sourcemaps`]); a marker
/// matches by [`marker_in_cell`]. Call AFTER the table
/// widgets are parented (post `install_products_into_view`); the Y refine itself
/// is a cell→table transform done at draw time in `snapshot_layer`.
pub(super) fn attach_cell_marker_widgets(
    markers: &mut [crate::codeview::MarkerData],
    anchored: &[(TextChildAnchor, gtk::Widget)],
    cell_src_spans: &[std::ops::Range<usize>],
) {
    if markers.is_empty() || cell_src_spans.is_empty() {
        return;
    }
    let mut k = 0usize;
    for (anchor, widget) in anchored {
        let Ok(table) = widget.clone().downcast::<ScribTableWidget>() else {
            continue;
        };
        let mut child = table.first_child();
        while let Some(c) = child {
            let next = c.next_sibling();
            if let Some(span) = cell_src_spans.get(k) {
                if let Ok(label) = c.clone().downcast::<Label>() {
                    for m in markers.iter_mut() {
                        if marker_in_cell(&m.source.cleaned_content, span) {
                            m.cell_widget = Some(label.downgrade());
                            // Record THIS table's anchor: snapshot_layer uses its
                            // line_yrange as the table-top base for the cell→table
                            // refine (bug C — `m.anchor` alone is a proxy that lands
                            // above the table).
                            m.cell_table_anchor = Some(anchor.clone());
                        }
                    }
                }
            }
            k += 1;
            child = next;
        }
    }
}

/// The per-cell source map stored on a cell `label` by [`attach_cell_sourcemaps`], if
/// any. `None` for an untagged label.
pub(crate) fn cell_sourcemap(label: &Label) -> Option<Rc<SourceMap>> {
    CELL_SOURCEMAP.get(label)
}

/// Pair each rendered table widget with its `GtkTextChildAnchor` (a subset of
/// `anchored` — only the `ScribTableWidget`s). Document order is preserved (the
/// renderer pushes tables in source order). Used to drive find-in-preview's
/// cell-text search (cell text lives in `GtkLabel` children, NOT the buffer, so
/// `forward_search` cannot reach it — ScrAP-36).
pub(super) fn collect_table_anchors(
    anchored: &[(TextChildAnchor, gtk::Widget)],
) -> Vec<(TextChildAnchor, ScribTableWidget)> {
    anchored
        .iter()
        .filter_map(|(anchor, widget)| {
            widget
                .clone()
                .downcast::<ScribTableWidget>()
                .ok()
                .map(|table| (anchor.clone(), table))
        })
        .collect()
}

/// Per-cell find targets for the preview: `(table's buffer char offset, cell
/// label)` for every cell that carries on-screen text, in document order. Resolves
/// each table's anchor offset live (the read-only preview buffer never shifts offsets
/// after a render).
///
/// Every cell IS a `GtkLabel` child of the table — a cell that is nothing but a link
/// included — so the direct children are the whole enumeration. (A link-only cell was
/// once a `GtkLinkButton` holding its caption one level down, and a walk over direct
/// children was blind to it: text plainly on the page, reported as "No matches",
/// ScrAP-250.) The highlight is a Pango attribute overlay on the label, and the scroll
/// resolves the row by transforming the label into its `ScribTableWidget` ancestor
/// (GTK4Rs/AP-91).
pub(crate) fn cell_search_targets(view: &CodePreviewView) -> Vec<(i32, Label)> {
    let Some(rd) = scrib_render_data(view) else {
        return Vec::new();
    };
    let buf = view.buffer();
    let mut out = Vec::new();
    for (anchor, table) in &rd.borrow().table_anchors {
        let off = buf.iter_at_child_anchor(anchor).offset();
        let mut child = table.first_child();
        while let Some(c) = child {
            let next = c.next_sibling();
            if let Ok(label) = c.clone().downcast::<Label>() {
                out.push((off, label));
            }
            child = next;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::marker_in_cell;

    /// A cell's extent is `10..20`: the bytes between its pipes, which sit at 9 and 20.
    const CELL: std::ops::Range<usize> = 10..20;

    #[test]
    fn a_comment_that_keeps_no_text_belongs_to_the_cell_it_sits_in_edges_included() {
        for at in [10, 15, 20] {
            assert!(marker_in_cell(&(at..at), &CELL), "{at}");
        }
        for at in [9, 21] {
            assert!(!marker_in_cell(&(at..at), &CELL), "{at}");
        }
    }

    #[test]
    fn a_claim_belongs_to_the_cell_it_overlaps() {
        assert!(marker_in_cell(&(12..15), &CELL));
        assert!(marker_in_cell(&(19..25), &CELL));
        assert!(
            !marker_in_cell(&(20..25), &CELL),
            "a claim starting at the pipe"
        );
        assert!(
            !marker_in_cell(&(3..10), &CELL),
            "a claim ending where the cell starts"
        );
    }
}

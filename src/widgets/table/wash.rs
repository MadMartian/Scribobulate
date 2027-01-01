//! **The see-through selection over a table, while the find bar is open.**
//!
//! A text view draws its selection over the text, once, so a selected paragraph is its own
//! picture with the tint laid on it, whatever inks and fills it holds. A cell is a
//! `GtkLabel` and gets neither half of that. Its own selection is drawn between two
//! drawings of the text, so the second covers the tint with every highlight and link; and a
//! selection of the page lies beneath the whole table. An opaque selection hides the
//! difference ([`super::linkink`]); a tint does not. So the table does the tinting, and no
//! colour in a cell has to be known or restated (TDD 2.9b, 11.24).

use gtk::prelude::*;
use gtk::{gdk, graphene, Label, Snapshot, Widget};

/// Recolour what is drawn until the matching `pop`, which lies on a page already given
/// `tint`, so that it ends up as it would with `tint` laid over both.
///
/// With content `C` of coverage `a` on a page `P`, a paragraph shows
/// `t·T + (1-t)(a·C + (1-a)P)`. Here the page is already `t·T + (1-t)P`, so content of
/// `t·T + (1-t)C` at the same coverage gives it: one colour matrix, for letters, fills,
/// borders and pictures alike.
pub(super) fn push_washed_page(snapshot: &Snapshot, tint: gdk::RGBA) {
    let (t, kept) = (tint.alpha(), 1.0 - tint.alpha());
    let scale = graphene::Matrix::from_float([
        kept, 0.0, 0.0, 0.0, //
        0.0, kept, 0.0, 0.0, //
        0.0, 0.0, kept, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ]);
    let add = graphene::Vec4::new(t * tint.red(), t * tint.green(), t * tint.blue(), 0.0);
    snapshot.push_color_matrix(&scale, &add);
}

/// Draw `cell`, a child of `table` with a selection of its own, as a text view draws
/// selected text: itself once, and `tint` over the selected part. `None` lays no tint, for
/// a cell inside a washed page.
pub(super) fn draw_selected_cell(
    snapshot: &Snapshot,
    table: &Widget,
    cell: &Label,
    tint: Option<gdk::RGBA>,
) {
    // The label is drawn here and not by GTK, which would lay its text over the tint. It is
    // still asked for a drawing, thrown away: a widget nobody draws keeps its "needs
    // drawing" mark, and then its next change is not passed up to this table.
    table.snapshot_child(cell, &Snapshot::new());

    let (Some(place), Some((x, y))) = (
        cell.compute_bounds(table),
        cell.translate_coordinates(table, 0.0, 0.0),
    ) else {
        return;
    };
    let style = cell.style_context();
    let [left, top, width, height] =
        [place.x(), place.y(), place.width(), place.height()].map(f64::from);
    snapshot.render_background(&style, left, top, width, height);
    snapshot.render_frame(&style, left, top, width, height);
    let layout = cell.layout();
    let (dx, dy) = cell.layout_offsets();
    let (x, y) = (x + f64::from(dx), y + f64::from(dy));
    snapshot.render_layout(&style, x, y, &layout);

    let (Some(tint), Some(bytes)) = (tint, super::linkink::own_selection_bytes(cell)) else {
        return;
    };
    let (Ok(from), Ok(to)) = (i32::try_from(bytes.start), i32::try_from(bytes.end)) else {
        return;
    };
    // The region GTK paints a label's selection in. Two ranges for one, because the binding
    // halves the length of a slice whose elements are already pairs; the spare is empty.
    let ranges = [gdk::GRange(from, to), gdk::GRange(0, 0)];
    let selected = gdk::pango_layout_get_clip_region(&layout, 0, 0, &ranges);
    for n in 0..selected.num_rectangles() {
        let part = selected.rectangle(n);
        let part = graphene::Rect::new(
            x as f32 + part.x() as f32,
            y as f32 + part.y() as f32,
            part.width() as f32,
            part.height() as f32,
        );
        snapshot.append_color(&tint, &part);
    }
}

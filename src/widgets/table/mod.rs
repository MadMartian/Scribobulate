//! `ScribTableWidget` — a custom, churn-free `GtkWidget` that lays out a Markdown
//! table's cells, anchored in the preview `GtkTextView` at a `GtkTextChildAnchor`.
//!
//! Why not a `GtkGrid`? An anchored *height-for-width* widget (a grid of wrapping
//! cells) re-arms the "snapshot … without a current allocation" blank: `GtkTextView`
//! validates the anchor line lazily and measures the child **at the child's own
//! minimum width, never the viewport** (`gtk_widget_get_preferred_size` →
//! `measure(V, min_width)`); any size delta from a re-measure `queue_resize`s →
//! propagates `alloc_needed` up → snapshot bails → blank. A width-clamp can never fix
//! it (the viewport width never enters that measure). See GTK4Rs/AP-23.
//!
//! This widget satisfies the only invariant that works (researcher-verified against
//! gtk-4-6 source): **report a size independent of GTK's `for_size`, and never
//! `queue_resize` at a steady bound width.** It does so by:
//!   - `request_mode = ConstantSize` and a `measure()` that returns a **cached**
//!     total (min == nat) for any `for_size`, **without measuring the cells**;
//!   - `size_allocate()` that reuses **cached cell rectangles** (an unchanged
//!     allocation is skipped by GTK, so the wrapping cell labels never re-wrap →
//!     never `queue_resize`);
//!   - a layout that is recomputed **once per real bound-width change**, driven by
//!     `set_bound_width()` (called from the view as the viewport column changes),
//!     not by GTK's validation `for_size`.
//!
//! The layout arithmetic itself (column fit + cell placement) lives in the pure,
//! GTK-free [`layout`] submodule so it can be unit-tested without a display; this
//! file owns only the GObject glue and the `measure()` calls that feed it.
//!
//! Cells stay real, selectable `GtkLabel`s with working `<a href>` links — so
//! selection (per-cell; tables are anchored islands) and links are kept,
//! unlike the rejected `GdkPaintable` route.

// `pub(crate)` for one reason worth stating: `export::pdftable` shares this module's
// column-fitting RULE (Document Rendering CAM row 17 — an export shows what the preview
// showed), and its test cross-checks the two implementations against each other. The
// widget half of this directory stays private.
pub(crate) mod cellattrs;
mod cellselect;
pub(crate) mod layout;
mod linkcell;
mod linkink;
mod wash;
pub(crate) use cellselect::make_cell_selectable;
pub(crate) use linkink::{
    body_selection_look, refresh_cell_selection_ink, restyle_cell_selection, SelectionLook,
};

pub(crate) use linkcell::{cell_markup_label, label_link_at, link_markup_open, LINK_MARKUP_CLOSE};

use gtk::prelude::*;
use gtk::{gdk, glib};

mod imp {
    use super::*;
    use gtk::subclass::prelude::*;
    use std::cell::RefCell;

    /// One cell and its grid position.
    pub(crate) struct Cell {
        pub(crate) widget: gtk::Widget,
        pub(crate) row: usize,
        pub(crate) col: usize,
    }

    /// The whole layout result, recomputed once per real bound-width change.
    #[derive(Default)]
    pub(crate) struct Layout {
        /// The content-column width this layout was computed for; the idempotent
        /// guard that makes a re-`set_bound_width` at the same width a no-op.
        pub(crate) bound_w: i32,
        /// The widget's total (width, height) — returned verbatim by `measure`.
        pub(crate) total: (i32, i32),
        /// Per-cell allocation rectangle, parallel to `cells`.
        pub(crate) rects: Vec<gdk::Rectangle>,
    }

    #[derive(Default)]
    pub(crate) struct ScribTableWidget {
        pub(crate) cells: RefCell<Vec<Cell>>,
        pub(crate) ncols: std::cell::Cell<usize>,
        pub(crate) nrows: std::cell::Cell<usize>,
        pub(crate) layout: RefCell<Layout>,
        /// How the body's selection looks while a body selection spans this table — the
        /// last answer [`super::ScribTableWidget::set_in_body_selection`] was given, so
        /// the cells are touched only when it changes.
        pub(crate) body_selection: std::cell::Cell<Option<super::SelectionLook>>,
        /// Left inset (px) this table inherits from an enclosing list item and/or
        /// blockquote — the view bounds every anchored child to `content − 1` as if it
        /// started at the content edge, but a table nested in a list/quote actually
        /// starts `inset` px further right, so `set_bound_width` subtracts this or the
        /// table overflows the viewport by `inset` px → spurious Automatic h-scrollbar →
        /// GTK4Rs/AP-22/23 churn/blank (GTK4Rs/AP-23a). Set once by the renderer at build time.
        pub(crate) inset: std::cell::Cell<i32>,
        /// The header band's own playback table, so an animated tile or scene plays
        /// (TDD 27.9) with each frame's repaint queued on this widget and each pass
        /// bracketed inside its own `snapshot`.
        pub(crate) sprites: crate::animation::sprites::SpriteTable,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ScribTableWidget {
        const NAME: &'static str = "ScribTableWidget";
        type Type = super::ScribTableWidget;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            // A css name so the cell-border stylesheet can target this subtree.
            klass.set_css_name("scribtable");
        }
    }

    impl ScribTableWidget {
        /// The cells, in the order they were parented. One whose own selection is
        /// see-through is drawn by [`wash`]; with none, this is GTK's own drawing.
        fn draw_cells(&self, snapshot: &gtk::Snapshot, page_washed: bool) {
            let cells = self.cells.borrow();
            let washed = |cell: &Cell| {
                let label = cell.widget.downcast_ref::<gtk::Label>()?;
                Some((label.clone(), linkink::own_wash(label)?))
            };
            if cells.iter().all(|cell| washed(cell).is_none()) {
                self.parent_snapshot(snapshot);
                return;
            }
            let table = self.obj();
            for cell in cells.iter() {
                match washed(cell) {
                    Some((label, tint)) => wash::draw_selected_cell(
                        snapshot,
                        table.upcast_ref(),
                        &label,
                        (!page_washed).then_some(tint),
                    ),
                    None => table.snapshot_child(&cell.widget, snapshot),
                }
            }
        }

        /// Each HEADER cell's cached rectangle, in column order — the extents the
        /// header's band is painted into.
        ///
        /// **Per cell, not per row** (operator's call, 2026-09-09): each column heading
        /// is its own plate, so a scene appears once per heading rather than once at the
        /// end of the table, and the gaps between columns stay page-coloured as they
        /// were before this band existed. It also puts the preview, the HTML sink and
        /// the PDF sink on one extent for free — a `<th>` IS the cell, so a row-wide
        /// band was the one shape the artefact could not reproduce.
        ///
        /// Row 0 is the header by construction: `renderer::end` builds the widget from
        /// the GFM header row first and marks its cells `cell-head` on the same pass.
        pub(crate) fn head_cell_rects(&self) -> Vec<gtk::graphene::Rect> {
            let cells = self.cells.borrow();
            let layout = self.layout.borrow();
            cells
                .iter()
                .zip(layout.rects.iter())
                .filter(|(cell, _)| cell.row == 0)
                .filter(|(_, r)| r.width() > 0 && r.height() > 0)
                .map(|(_, r)| {
                    gtk::graphene::Rect::new(
                        r.x() as f32,
                        r.y() as f32,
                        r.width() as f32,
                        r.height() as f32,
                    )
                })
                .collect()
        }
    }

    impl ObjectImpl for ScribTableWidget {
        fn dispose(&self) {
            // Children are parented directly (no layout manager owns them).
            crate::widgets::unparent_all_children(&*self.obj());
            // Tear down every live sprite animation NOW rather than at this struct's
            // eventual Rust `Drop`, which `dispose` is guaranteed to run before
            // (GTK4Rs/AP-161). Each `SpriteAnim` removes its own tick callback and
            // policy watch on drop, and the table's visibility watch disconnects the
            // map/unmap, scroll and minimize subscriptions it installed.
            //
            // This was the ONE `SpriteTable` host that did not do it. The other three
            // — the preview view, the sprite icon and the themed rule — always have.
            // It matters more here than anywhere: those handlers sit on the scrolled
            // window's adjustments and on the toplevel, which outlive this widget, and
            // a table widget is rebuilt on EVERY live-preview re-render.
            self.sprites.release();
        }
    }

    impl WidgetImpl for ScribTableWidget {
        // (1) Size is independent of `for_size` — that is the whole point.
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::ConstantSize
        }

        // (4) Return the cached total; NEVER measure cells here (a cell re-measure at
        // validation `for_size` is exactly what re-arms the blank — GTK4Rs/AP-23).
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let (w, h) = self.layout.borrow().total;
            let v = if orientation == gtk::Orientation::Horizontal {
                w
            } else {
                h
            };
            (v, v, -1, -1) // min == nat ⇒ the TextView allocates exactly this
        }

        // The header cells' BAND (TDD 18.57), painted behind them.
        //
        // Why the widget and not the stylesheet, when `.cell-head` already carries a
        // `background-color`: a built-in theme's sprite is compiled into the binary and
        // has no path any CSS `url()` could name (ScrAP-324), so a header whose fill may
        // be a tile or a scene cannot be carried by mechanism C at all. `theme::decor`
        // owns the seam — `table_head_is_painted()` decides, and `preview/css.rs` reads
        // the SAME predicate to drop the cells' fill when it is this widget's job.
        // Neither side may re-derive that condition: a widget that paints while the CSS
        // still fills is invisible (the fill covers the paint), and the reverse is a
        // header with no fill at all.
        //
        // ONE BAND PER HEADER CELL, which is what keeps the three renderings on one
        // extent: the HTML sink's unit is the `<th>` and cannot express a row-wide band
        // at all, so painting the row here would have made the screen and the artefact
        // disagree by construction rather than by mistake. It also keeps the column gaps
        // page-coloured, exactly as they were before this band existed.
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let selection = self.body_selection.get();
            let page_tint = selection.and_then(super::SelectionLook::wash);
            if let Some(tint) = page_tint {
                wash::push_washed_page(snapshot, tint);
            }
            let theme = crate::theme::active();
            // One pass over this widget's sprite table, bracketing the band whether or
            // not the theme paints one — so a theme that stops painting it releases
            // what the last pass was playing.
            self.sprites.begin_pass();
            // Not under a solid body selection, whose fill lies beneath the band and must show.
            let covered = selection.is_some() && page_tint.is_none();
            if theme.table_head_is_painted() && !covered {
                let decor = theme.table_head_decor();
                let obj = self.obj();
                let frames = self.sprites.frames(obj.upcast_ref());
                for rect in self.head_cell_rects() {
                    // The cells' own corners are rounded by generated CSS, which is
                    // applied at its DESIGN-TIME value and does not follow zoom
                    // (THEMING § Pixel metrics and zoom — the theme's provider is
                    // app-wide, zoom's is per-window). So the band behind them takes
                    // the same unscaled radius, at zoom 1.0: a band rounded by the zoom
                    // factor would part company with the very cell it sits under at
                    // every step away from 100%. This is the one place in the tree
                    // where passing 1.0 to `band_corner_radius` is correct rather than
                    // a forgotten scale, hence this note.
                    let radius = crate::decorplan::band_corner_radius(
                        theme.metrics.table_cell_radius,
                        1.0,
                        rect.width(),
                        rect.height(),
                    );
                    // Zoom 1.0, for the reason the radius above takes it: a header
                    // cell's own metrics are carried by generated CSS at their
                    // design-time values (THEMING § Pixel metrics and zoom), so a
                    // corner-anchored scene drawn to the page's zoom would part company
                    // with the cell it is pinned inside at every step away from 100%.
                    // The edge-anchored scene is unaffected either way — it is fitted to
                    // the cell's height, which grows with the text.
                    crate::widgets::paint_band_into(
                        snapshot,
                        &rect,
                        &decor,
                        radius,
                        1.0,
                        obj.scale_factor(),
                        frames,
                    );
                }
            }
            self.sprites.end_pass();
            // Then the cells themselves, on top of it.
            self.draw_cells(snapshot, selection.is_some());
            if page_tint.is_some() {
                snapshot.pop();
            }
        }

        // (5) Reuse cached rects. At a steady bound width every validation pass lands
        // here with the cached size; allocating each cell its identical rect is a
        // no-op in GTK (skipped), so the wrapping labels never re-wrap → never
        // `queue_resize` → `alloc_needed` stays FALSE → the blank cannot re-arm.
        //
        // Except that a cell may owe a measure: the repaint a find match or a selection
        // ink forces (`cellattrs::force_cell_repaint`) resets the label's markup, which
        // queues its resize, and GTK warns when a widget is allocated in that state. The
        // answer is not used, since the text is the same and the cached rects stand; asking
        // is what settles the debt. Unconstrained, so it cannot ask for less than the
        // cell's minimum, and answered from GTK's cache for a cell that owes nothing.
        // Measuring queues no resize, so it does not re-arm the blank either.
        fn size_allocate(&self, _width: i32, _height: i32, baseline: i32) {
            let cells = self.cells.borrow();
            let layout = self.layout.borrow();
            for (cell, rect) in cells.iter().zip(layout.rects.iter()) {
                let _ = cell.widget.measure(gtk::Orientation::Horizontal, -1);
                cell.widget.size_allocate(rect, baseline);
            }
        }
    }
}

/// On a header cell while a body selection spans its table; `preview::css` gives it no fill.
pub(crate) const HEAD_IN_SELECTION: &str = "in-selection";

/// On a table whose body cells show a blockquote's panel through them.
pub(crate) const ON_QUOTE_PANEL: &str = "on-quote-panel";

glib::wrapper! {
    pub(crate) struct ScribTableWidget(ObjectSubclass<imp::ScribTableWidget>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ScribTableWidget {
    /// Build a table widget from `rows` (row-major; each inner `Vec` is one row's
    /// cell widgets). The cells are parented immediately; the layout stays empty
    /// (size 0×0) until the first `set_bound_width`, after which the view's
    /// `size_allocate` gives it the viewport column width.
    pub(crate) fn new(rows: Vec<Vec<gtk::Widget>>) -> Self {
        use gtk::subclass::prelude::*;
        let obj: Self = glib::Object::new();
        let imp = obj.imp();
        let nrows = rows.len();
        let mut ncols = 0usize;
        let mut cells = Vec::new();
        for (r, row) in rows.into_iter().enumerate() {
            ncols = ncols.max(row.len());
            for (c, widget) in row.into_iter().enumerate() {
                widget.set_parent(&obj);
                cells.push(imp::Cell {
                    widget,
                    row: r,
                    col: c,
                });
            }
        }
        imp.ncols.set(ncols);
        imp.nrows.set(nrows);
        *imp.cells.borrow_mut() = cells;
        obj
    }

    /// `(top, height)` of row `row` (the header is row 0) in the table's own coordinates.
    /// `None` before the table has been laid out, and for a row without cells.
    ///
    /// A binary search, because the scroll sync asks on every tick: [`Self::new`] pushes
    /// the cells row by row, so their rows never go down, nor do the tops of their rects.
    pub(crate) fn row_band(&self, row: usize) -> Option<(i32, i32)> {
        use gtk::subclass::prelude::*;
        let imp = self.imp();
        let cells = imp.cells.borrow();
        let layout = imp.layout.borrow();
        let first = cells.partition_point(|cell| {
            htmlmark::work::charge(1);
            cell.row < row
        });
        cells.get(first).filter(|cell| cell.row == row)?;
        let rect = layout.rects.get(first).filter(|r| r.height() > 0)?;
        Some((rect.y(), rect.height()))
    }

    /// The row at `y` in the table's own coordinates: the last one starting at or above
    /// it, and the header before the table has been laid out.
    pub(crate) fn row_at(&self, y: i32) -> usize {
        use gtk::subclass::prelude::*;
        let imp = self.imp();
        let layout = imp.layout.borrow();
        let after = layout.rects.partition_point(|rect| {
            htmlmark::work::charge(1);
            rect.y() <= y
        });
        let cells = imp.cells.borrow();
        after.checked_sub(1).map_or(0, |last| cells[last].row)
    }

    /// The last row, the header when there is no other.
    pub(crate) fn last_row(&self) -> usize {
        use gtk::subclass::prelude::*;
        self.imp().nrows.get().saturating_sub(1)
    }

    /// Tell the table whether the preview's selection spans it — `Some` carrying how the
    /// body's selection looks ([`body_selection_look`], read once per selection change by
    /// the caller rather than once per cell) — so its cells ink their text as
    /// selected body text is inked (`linkink`, case 2). Where it is see-through the cells
    /// and the header keep their colours and the table is tinted whole ([`wash`]). Else the
    /// header gives up its own fill, which would cover the selection's: a flat one by
    /// [`HEAD_IN_SELECTION`], a painted one by not being painted. Called on every selection
    /// change; touches the cells only when the answer changes.
    pub(crate) fn set_in_body_selection(&self, look: Option<SelectionLook>) {
        use gtk::subclass::prelude::*;
        let imp = self.imp();
        if imp.body_selection.replace(look) == look {
            return;
        }
        let ink = look.and_then(SelectionLook::ink);
        for cell in imp.cells.borrow().iter() {
            if cell.widget.has_css_class("cell-head") {
                if ink.is_some() {
                    cell.widget.add_css_class(HEAD_IN_SELECTION);
                } else {
                    cell.widget.remove_css_class(HEAD_IN_SELECTION);
                }
            }
            if let Some(label) = cell.widget.downcast_ref::<gtk::Label>() {
                linkink::set_body_selection_ink(label, ink);
            }
        }
        self.queue_draw();
    }

    /// Set the content-column width the table must fit into (from the view's live
    /// viewport). Idempotent: a no-op when unchanged (so it is safe to call on every
    /// `size_allocate`); on a real change it recomputes the column/row layout **once**
    /// and `queue_resize`s **once**. This is the ONLY place cells are measured.
    pub(crate) fn set_bound_width(&self, px: i32) {
        use gtk::subclass::prelude::*;
        let imp = self.imp();
        // Subtract the list/blockquote inset (GTK4Rs/AP-23a): the caller passes the
        // content-column width as if the table started at the content edge, but a table
        // nested in a list item / blockquote actually starts `inset` px further right, so
        // fitting it into the full column leaves it `inset` px over-wide → spurious
        // Automatic h-scrollbar → GTK4Rs/AP-22/23 churn/blank. `inset` is 0 for a top-level
        // table, so this is a no-op there.
        let effective = (px - imp.inset.get()).max(1);
        if px <= 0 || imp.layout.borrow().bound_w == effective {
            return; // unchanged ⇒ no queue_resize ⇒ no churn
        }
        let layout = self.recompute(effective);
        *imp.layout.borrow_mut() = layout;
        self.queue_resize(); // exactly once, for the real width change
    }

    /// Record the left inset (px) this table inherits from an enclosing list item and/or
    /// blockquote, so [`set_bound_width`](Self::set_bound_width) fits it into
    /// `content − inset` rather than the full column. Set once by the renderer at build
    /// time, before the first `set_bound_width` (GTK4Rs/AP-23a). Idempotent; clamped ≥ 0.
    pub(crate) fn set_bound_inset(&self, px: i32) {
        use gtk::subclass::prelude::*;
        self.imp().inset.set(px.max(0));
    }

    /// Compute column widths, cell heights (height-for-width, measured ONCE here),
    /// per-cell rectangles, and the total size — for the given content width. The
    /// GTK `measure()` calls live here; the fit and placement arithmetic they feed
    /// is delegated to the pure [`layout`] module.
    fn recompute(&self, bound_w: i32) -> imp::Layout {
        use gtk::subclass::prelude::*;
        let imp = self.imp();
        let cells = imp.cells.borrow();
        let ncols = imp.ncols.get();
        let nrows = imp.nrows.get();
        if ncols == 0 || nrows == 0 {
            return imp::Layout {
                bound_w,
                total: (0, 0),
                rects: Vec::new(),
            };
        }

        // 1. Each column's MINIMUM and NATURAL width — the max over its cells. Both
        //    include the cell's own CSS padding + border (measure accounts for them).
        //    The minimum is load-bearing: a column allocated less than a cell's minimum
        //    makes that cell OVERFLOW its column, so the table ends up a few pixels
        //    wider than the bound → the view goes over-wide → the outer Automatic h-bar
        //    appears and churns → blank (GTK4Rs/AP-23). `fit_columns` never allocates below it.
        //    Measured as PAIRS rather than two parallel vectors, so nothing downstream
        //    can transpose them — see `layout::ColumnWant`.
        let mut wants = vec![
            layout::ColumnWant {
                natural: 0,
                minimum: 0,
            };
            ncols
        ];
        for cell in cells.iter() {
            let (min_w, nat_w, _, _) = cell.widget.measure(gtk::Orientation::Horizontal, -1);
            let want = &mut wants[cell.col];
            want.minimum = want.minimum.max(min_w).max(layout::MIN_COL_WIDTH);
            want.natural = want.natural.max(nat_w);
        }

        // 2. Fit the columns into `bound_w` (the three-case water-fill — pure).
        let col_w = layout::fit_columns(&wants, bound_w);

        // 3. Each row's height — the max cell height measured AT that cell's assigned
        //    column width (height-for-width, but done once, here, not at validation).
        let mut row_h = vec![0i32; nrows];
        for cell in cells.iter() {
            let cw = col_w[cell.col];
            let (_, nat_h, _, _) = cell.widget.measure(gtk::Orientation::Vertical, cw);
            row_h[cell.row] = row_h[cell.row].max(nat_h);
        }

        // 4. Prefix sums, per-cell rects, and total size (pure).
        let positions: Vec<layout::CellPos> = cells
            .iter()
            .map(|cell| layout::CellPos {
                row: cell.row,
                col: cell.col,
            })
            .collect();
        let placement = layout::place_cells(&col_w, &row_h, &positions);

        imp::Layout {
            bound_w,
            total: placement.total,
            rects: placement
                .rects
                .iter()
                .map(|r| gdk::Rectangle::new(r.x, r.y, r.w, r.h))
                .collect(),
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use gtk::subclass::prelude::*;

    /// A display-wide CSS provider, removed again when this value drops. A provider on
    /// the display is PROCESS-global state and libtest runs the whole suite in one
    /// process, so it must come off even on a panic (POLICY § Unit tests).
    struct DisplayCss(gtk::CssProvider);

    impl DisplayCss {
        /// Installed at a stated priority — for a test whose subject is the CASCADE:
        /// the app's own theme sheet goes on at `APPLICATION + 1` (`app::setup`) and a
        /// desktop GTK theme at `THEME`, so a test that models both needs to say where
        /// each of its providers sits rather than taking one fixed rung.
        fn install_at(css: &str, priority: u32) -> Self {
            let display = gdk::Display::default().expect("this test needs a display");
            let provider = gtk::CssProvider::new();
            provider.load_from_data(css);
            gtk::style_context_add_provider_for_display(&display, &provider, priority);
            Self(provider)
        }
    }

    impl Drop for DisplayCss {
        fn drop(&mut self) {
            if let Some(display) = gdk::Display::default() {
                gtk::style_context_remove_provider_for_display(&display, &self.0);
            }
        }
    }

    /// **A cell keeps the theme's ink when the window goes to the back.** The
    /// regression the operator reported: on a themed page every table cell changed
    /// colour the moment the window lost focus, while the prose around it did not.
    ///
    /// The cause is a cascade fact rather than a GTK one, and it is why no assertion on
    /// the generated sheet's TEXT can see it: a cell is a `GtkLabel`, desktop themes
    /// style that node in the backdrop state (Breeze ships
    /// `label:backdrop { color: @theme_unfocused_text_color }`), and an INHERITED value
    /// — which is all the page's `textview` rule gave a cell — loses to any declaration
    /// that MATCHES the node, from any provider. Provider priority arbitrates rules that
    /// match; it cannot rescue one that does not (GTK4Rs/AP-101, GTK4Rs/AP-101).
    ///
    /// So the hostile rule here sits *below* this test's own sheet and still wins until
    /// the cell's ink is stated. The control cell is the discriminator: it proves the
    /// backdrop rule really reaches a cell of this shape, so the assertion after it is
    /// about the fix rather than about a rule that never applied.
    ///
    /// **Both priorities are stated relative to the app's own provider rather than at
    /// `PRIORITY_THEME`, where a real desktop theme sits.** `app::setup`'s theme provider
    /// is installed on the display once per PROCESS and never removed, so in a full-suite
    /// run any earlier test that reloaded it leaves a themed sheet — including a
    /// `scribtable .cell` ink of its own — live at `APPLICATION + 1`. A hostile rule
    /// underneath that is simply outranked, and the control then reads the leftover
    /// theme's ink and fails on its own precondition (MEASURED: `#5b4636`, Sepia's, in a
    /// suite run that passed in isolation). Priority is not what this test is about;
    /// stacking both rules above the ambient provider keeps the subject — inheritance
    /// versus a matching rule — the only thing the outcome can turn on.
    ///
    /// **The control is a SECOND cell, not a second reading of the first**, and that is
    /// not tidiness: an UNROOTED widget's computed style is cached at the first read and
    /// a provider added afterwards does not invalidate it (no frame clock to service the
    /// invalidation), so a read/install/read on one label reports the hostile colour
    /// twice and reads as a broken fix. Each reading gets a freshly built cell.
    ///
    /// Mutation: dropping `cell_ink` from `preview::css`'s `.cell` rule fails this.
    /// TDD 18.52.
    #[gtktest::test]
    fn a_cell_keeps_the_themes_ink_in_the_backdrop_state() {
        use crate::palette::Palette;

        // A desktop theme's backdrop ink, in a colour nothing else here can produce.
        const HOSTILE: &str = "label:backdrop { color: #ff0000; }";

        let mut themes = crate::theme::Themes::builtin();
        themes.merge_over_for_test("[themes.probe]\nforeground = \"#33ddaa\"\n");
        let theme = themes.resolve("probe");
        let palette = Palette::for_paper(&theme);
        let want = theme
            .foreground
            .expect("the probe theme states a foreground");

        // A plain cell in an unfocused table, built as `renderer::end` builds one.
        // BACKDROP is an inherited state flag, so setting it on the table reaches the
        // cell — which is what a window losing focus does to every widget it holds.
        let backdrop_cell = || {
            let cell = gtk::Label::new(Some("Core GTK4"));
            cell.add_css_class("cell");
            let table = ScribTableWidget::new(vec![vec![cell.clone().upcast()]]);
            table.set_state_flags(gtk::StateFlags::BACKDROP, false);
            (table, cell)
        };

        // +2 and +3: above the app's own provider (+1, see above), hostile below ours.
        let _hostile =
            DisplayCss::install_at(HOSTILE, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2);
        let (_control_table, control) = backdrop_cell();
        let hijacked = control.style_context().color();
        assert_eq!(
            (hijacked.red(), hijacked.green(), hijacked.blue()),
            (1.0, 0.0, 0.0),
            "fixture no longer discriminates: a desktop theme's `label:backdrop` rule \
             must actually reach this cell, or the assertion below proves nothing"
        );

        let _theme_css = DisplayCss::install_at(
            &crate::preview::theme_css(&theme, &palette),
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 3,
        );
        let (_table, cell) = backdrop_cell();
        let inked = cell.style_context().color();
        assert_eq!(
            (inked.red(), inked.green(), inked.blue()),
            (want.red(), want.green(), want.blue()),
            "an unfocused window's table cell fell back to the desktop theme's backdrop \
             ink — the page's own `color` only INHERITS to a cell, and inheritance loses \
             to a rule that matches the label node"
        );
    }

    /// **The header band is painted per HEADER CELL, and reaches no other row**
    /// (TDD 18.57).
    ///
    /// Two halves, and the second is the one worth a test: that every header cell has
    /// its own extent (so a scene appears once per column heading and a tile starts
    /// from each cell's own origin), and that NO body cell has one. A union taken over
    /// every cell rather than over row 0 would band the entire table — a decoration
    /// swallowing the document's own content, and it would look deliberate.
    ///
    /// A flat fill cannot see either half, which is why the oracle is the rect list
    /// rather than a pixel: filling per cell and filling the row look identical until
    /// the fill is a tile or a scene.
    #[gtktest::test]
    fn the_header_band_is_painted_once_per_header_cell() {
        let cell =
            |text: &str| -> gtk::Widget { gtk::Label::builder().label(text).build().upcast() };
        let table = ScribTableWidget::new(vec![
            vec![cell("Head A"), cell("Head B"), cell("Head C")],
            vec![cell("a"), cell("b"), cell("c")],
            vec![cell("d"), cell("e"), cell("f")],
        ]);
        table.set_bound_width(600);

        let bands = table.imp().head_cell_rects();
        assert_eq!(
            bands.len(),
            3,
            "one band per header cell, not one for the row"
        );

        let rects = table.imp().layout.borrow().rects.clone();
        let cells = table.imp().cells.borrow();
        let head: Vec<_> = cells
            .iter()
            .zip(rects.iter())
            .filter(|(c, _)| c.row == 0)
            .map(|(_, r)| *r)
            .collect();
        for (band, cell_rect) in bands.iter().zip(head.iter()) {
            assert_eq!(
                (band.x(), band.y(), band.width(), band.height()),
                (
                    cell_rect.x() as f32,
                    cell_rect.y() as f32,
                    cell_rect.width() as f32,
                    cell_rect.height() as f32
                ),
                "a header band must be exactly its cell's box"
            );
        }
        // Nothing below the header row is banded: every band's bottom stops at or above
        // the first body row's top.
        let body_top: i32 = cells
            .iter()
            .zip(rects.iter())
            .filter(|(c, _)| c.row > 0)
            .map(|(_, r)| r.y())
            .min()
            .expect("a body row");
        for band in &bands {
            assert!(
                band.y() + band.height() <= body_top as f32,
                "a header band runs into the body rows: {band:?} past {body_top}"
            );
        }

        // A table with no rows at all asks for no band rather than a degenerate one.
        let empty = ScribTableWidget::new(Vec::new());
        empty.set_bound_width(600);
        assert!(empty.imp().head_cell_rects().is_empty());
    }

    /// TDD 27.9 — an animated header SCENE plays, driven by the table's own sprite
    /// table. Asserted on the driver's frame rather than the painted pixels: a header
    /// cell is short, and the rows the fixture's frames change in need not fall inside it.
    #[gtktest::test]
    fn an_animated_header_scene_plays() {
        let _enable = crate::animation::policy::EnableAnimationsGuard::set(true);
        use crate::animation::sprites::testkit;
        crate::sprite::clear_cache();
        let (_dir, r) = testkit::animated_fixture();
        let mut themes = crate::theme::themes();
        themes.merge_over_for_test(
            "[themes.animhead]\nbackground = \"#ffffff\"\nforeground = \"#000000\"\n",
        );
        let mut theme = themes.resolve("animhead");
        theme.sprites.table_head_scene = Some(r.clone());
        let _theme = crate::theme::activate_for_test(theme);

        let cell =
            |text: &str| -> gtk::Widget { gtk::Label::builder().label(text).build().upcast() };
        let table = ScribTableWidget::new(vec![
            vec![cell("Head A"), cell("Head B")],
            vec![cell("a"), cell("b")],
        ]);
        table.set_bound_width(480);
        let app = crate::window::testkit::test_app_suffixed("table.animhead");
        let win = gtk::ApplicationWindow::new(&app);
        win.set_child(Some(&table));
        win.present();
        crate::testpump::until(
            crate::testpump::Clock::Idle,
            "the table to be allocated",
            || table.width() > 0,
        );

        let frame = || {
            let _ =
                testkit::rendered(|s| gtk::subclass::prelude::WidgetImpl::snapshot(table.imp(), s));
            testkit::current_frame(&table.imp().sprites, &r)
        };
        let first = frame().expect("the header is painted, so its scene must be played");
        assert!(
            table
                .imp()
                .sprites
                .with_anim(&r, |anim| anim.is_ticking())
                .unwrap_or(false),
            "a mapped header with an animated scene must be ticking"
        );
        let changed = crate::testpump::until_or_for(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_secs(10),
            || frame().is_some_and(|now| now != first),
        );
        win.destroy();
        assert!(
            changed,
            "the header scene's frame never advanced across 10s"
        );
        crate::sprite::clear_cache();
    }

    /// **Marking a match in a cell does not make GTK warn about its next allocation.** The
    /// table allocates its cells from cached rectangles, and the repaint a match forces
    /// leaves the label owing a measure: before the fix, every search of a document with a
    /// table logged "Allocating size to GtkLabel ... without calling gtk_widget_measure()"
    /// once per marked cell.
    ///
    /// The control allocates a label that owes a measure and expects the warning, because
    /// only a GTK built with its debug checks makes it; without them there is nothing to
    /// assert. Mutation: dropping the measure from `size_allocate` fails this.
    #[gtktest::test]
    fn a_match_in_a_cell_leaves_no_unmeasured_allocation() {
        use crate::gtk_log_harness::{checks_for_unmeasured_allocation, watch, UNMEASURED};
        if !checks_for_unmeasured_allocation() {
            println!("SKIPPED [unmeasured cell]: this GTK does not check for a missing measure");
            return;
        }
        let cell = |text: &str| gtk::Label::new(Some(text));
        let (first, second) = (cell("a lamp"), cell("a chair"));
        let table = ScribTableWidget::new(vec![vec![
            first.clone().upcast::<gtk::Widget>(),
            second.upcast(),
        ]]);
        table.set_bound_width(400);
        let win = gtk::Window::new();
        win.set_child(Some(&table));
        win.present();
        crate::testpump::until(
            crate::testpump::Clock::Frame,
            "the cells to lay out",
            || first.width() > 0,
        );

        let log = watch();
        let rect = table.imp().layout.borrow().rects[0];
        cellattrs::set_matches(
            &first,
            Some(vec![cellattrs::Match {
                bytes: 2..6,
                look: crate::palette::MatchLook {
                    fill: gdk::RGBA::new(1.0, 1.0, 0.0, 1.0),
                    ink: gdk::RGBA::BLACK,
                },
            }]),
        );
        // Straight to the vfunc: a resize of the window's own would do this a frame later.
        gtk::subclass::prelude::WidgetImpl::size_allocate(
            table.imp(),
            table.width(),
            table.height(),
            -1,
        );
        let warned = log.saw(UNMEASURED);
        drop(log);
        assert_eq!(
            (first.width(), first.height()),
            (rect.width(), rect.height()),
            "the marked cell keeps its place in the table"
        );
        win.destroy();
        assert!(
            !warned,
            "the marked cell was allocated without being measured"
        );
    }

    /// `set_bound_inset` narrows the fit target: after `set_bound_width(px)` the table's
    /// measured width is `≤ px − inset`, so an indented table fits inside the column its
    /// enclosing list/blockquote leaves it (GTK4Rs/AP-23a). Wide cells force the fit to
    /// fill the column, so the inset is what keeps it in-bounds. Mutation: dropping the
    /// `− inset` in `set_bound_width` makes the width equal `px` and fails this.
    #[gtktest::test]
    fn set_bound_inset_shrinks_the_fit_target() {
        // Wrapping cells (like the real ones) so their MINIMUM width is small and
        // fit_columns fills the column rather than overflowing on minimums (case 2).
        let long = "A fairly long cell whose natural width exceeds a narrow column bound";
        let cell = || -> gtk::Widget {
            gtk::Label::builder()
                .label(long)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::Char)
                .build()
                .upcast()
        };
        let rows = || vec![vec![cell(), cell()], vec![cell(), cell()]];

        // No inset: the table fills the whole bound.
        let table = ScribTableWidget::new(rows());
        table.set_bound_width(400);
        let (w0, _) = table.imp().layout.borrow().total;
        // `w0 <= 400` alone cannot fail: `fit_columns` returns widths summing to at
        // most the bound by construction in both cases this setup can reach (the
        // minimums-overflow case, which CAN exceed the bound, needs minimums summing
        // past 400 — these wrapping cells sit at MIN_COL_WIDTH). So the load-bearing
        // half is the LOWER bound: the no-inset table must actually consume more than
        // the inset case's target, or the `w1 <= 350` assertion below is satisfied by
        // a table that was never wide enough to be constrained, and the pair proves
        // nothing about the inset.
        assert!(
            (351..=400).contains(&w0),
            "with no inset the table must fill its bound and exceed the inset target, \
             else the inset assertion below is vacuous (got {w0})"
        );

        // With an inset the SAME bound yields a narrower table: it must fit `400 − 50`.
        let table2 = ScribTableWidget::new(rows());
        table2.set_bound_inset(50);
        table2.set_bound_width(400);
        let (w1, _) = table2.imp().layout.borrow().total;
        assert!(
            w1 <= 350,
            "an inset of 50 must fit the table into bound−inset = 350, got {w1}"
        );
        // And it must be a genuine REDUCTION against the same bound, not merely a
        // number under 350: an implementation that ignored the bound argument and
        // always fitted to some small constant would satisfy the assertion above.
        assert!(
            w1 < w0,
            "the inset must narrow the fit target: same bound of 400, inset 50 gave \
             w1 {w1} against w0 {w0} with no inset"
        );
    }

    /// The scroll sync asks for a row on every tick, so a lookup must not walk the table.
    #[gtktest::test]
    fn a_row_is_found_without_walking_the_table() {
        const ROWS: usize = 2000;
        let cell = || gtk::Label::new(Some("x")).upcast::<gtk::Widget>();
        // Ragged: a short row, and one with no cell at all.
        let rows = (0..ROWS)
            .map(|r| match r {
                7 => vec![cell()],
                9 => Vec::new(),
                _ => vec![cell(), cell()],
            })
            .collect();
        let table = ScribTableWidget::new(rows);
        assert_eq!(table.row_band(1), None, "not laid out");
        assert_eq!(table.row_at(i32::MAX), 0, "not laid out");
        assert_eq!(table.last_row(), ROWS - 1);

        table.set_bound_width(400);
        // Two searches of 4 000 cells, halving: well under 40 looks.
        for row in [0, 7, 8, 10, ROWS / 2, ROWS - 1] {
            let (band, _) = htmlmark::work::within(40, || table.row_band(row));
            let (top, height) = band.expect("a laid-out row");
            for y in [top, top + height - 1] {
                let (at, _) = htmlmark::work::within(40, || table.row_at(y));
                assert_eq!(at, row, "y {y}");
            }
        }
        assert_eq!(table.row_band(9), None, "no cell, no band");
        assert_eq!(table.row_at(-1), 0);
        assert_eq!(table.row_at(i32::MAX), ROWS - 1);
        let empty = ScribTableWidget::new(Vec::new());
        assert_eq!((empty.row_at(5), empty.last_row()), (0, 0));
    }
}

//! The PDF sink: [`ExportDoc`] → measured fragments → drawn pages.
//!
//! **The GTK-touching corner of the export module, and deliberately a thin adapter with
//! no logic of its own.** What page a line lands on is [`super::paginate`]'s; what a
//! construct *is* was decided upstream of both sinks; what it looks like comes from
//! the theme. What is left here is measurement and ink — the two things that genuinely
//! need Pango and cairo.
//!
//! # The split, and why it is shaped this way
//!
//! | Module | Owns | Needs a toolkit? |
//! |---|---|---|
//! | [`geometry`] | Page arithmetic: where an indented block starts, how wide it really is, points ↔ Pango units | **No** |
//! | [`decide`] | What a construct becomes: list markers, heading scale index, column count, where a paragraph splits around an image | **No** |
//! | [`measure`] | Asking Pango how tall each construct is at the width the page offers | Yes — Pango |
//! | [`measure::table`] | The one construct measured **twice** — unconstrained, then at the fitted grid | Yes — Pango |
//! | [`boxface`] | The face a task's `☐` and `☑` are written in | Yes — cairo |
//! | [`ink`] | Marks on a cairo surface | Yes — cairo |
//! | this file | The types the halves share, and the print-operation outcome | — |
//!
//! The line between the first two rows and the rest is the point. This was **one 1917-line
//! file**, and the cost was not its length: it was that a decision with no toolkit in it —
//! *what marker does an ordered task item get*, *what happens to a block indented past the
//! page* — could only be reached by building a document, building a Pango context, and
//! running the whole measurement pass to inspect what came out. Those answers are now
//! asked directly, by unit tests that need no display, which is the extraction POLICY
//! § Build pipeline describes.
//!
//! The old doc said "if this file grows a decision, logic has leaked into it". It had
//! grown several. They live in [`decide`] and [`geometry`] now, and the same warning
//! applies to [`measure`] and [`ink`]: a decision appearing there is a decision that
//! wants moving, not testing through Pango.
//!
//! # Drawing
//!
//! Every glyph but a task's box ([`boxface`]) reaches the page through
//! `pango_cairo_show_layout_line`. **Never** a
//! per-run `show_glyph_string` loop: that hands cairo positioned glyphs with no UTF-8
//! and no clusters, which silently destroys the text layer — the page still looks
//! right and nothing in it can be searched, selected or copied (TDD 25.18). Stated here
//! and again at [`ink`], because that is where someone would write the loop.
//!
//! The same loss has a second door: a `pango::LayoutLine` whose layout has been dropped.
//! Pango NULLs the line's back-pointer when the layout is finalized, so the line still
//! draws, as glyphs with no text. Hold the LAYOUT and a line index, and fetch the line
//! when drawing, as [`LineKind::Text`] and [`TableCell`] do; never store a bare line.
//!
//! # Colour
//!
//! Resolved through the theme engine like every other surface, against the System
//! theme's **light** resolution by default: paper has no dark mode (TDD 25.9). That is
//! a resolution request, not a licence for a literal — there is no hex value here.

mod boxface;
mod decide;
mod geometry;
mod ink;
mod measure;

use ink::draw_page;
pub(crate) use measure::lay_out;

use super::paginate::{Fragment, PageMetrics};
use super::pdftable;
use crate::palette::Palette;
use crate::theme::Theme;
use gtk::cairo;
use gtk::pango;
use gtk::PrintOperationResult;

/// Base body size in points, matching the HTML sink's. Structural, not themed — a
/// theme owns the heading SCALE and never the base size (THEMING.md).
pub(super) const BASE_PT: f64 = 11.0;

/// Space between blocks, in points.
const BLOCK_GAP_PT: f64 = 6.0;

/// Pango's numeric weight for normal text, named because a bare `400` in a font
/// descriptor reads as a magic number.
pub(super) const PANGO_WEIGHT_NORMAL: i32 = 400;

/// One drawable line: a Pango layout line plus where it sits horizontally.
pub(crate) struct Line {
    kind: LineKind,
    /// Left inset in points, for list and quote indentation.
    indent: f64,
    /// Height in points.
    height: f64,
    /// The blockquote this line sits in, when it sits in one — its identity and the
    /// indent its own content starts at. Both halves are load-bearing and neither is a
    /// depth count, which is all this used to carry (TDD 18.29's fix):
    ///
    /// * the INDENT is the quote's, not the line's, so a nested list inside the quote
    ///   does not walk the bar and the panel to the right of the paragraph above it;
    /// * the IDENTITY is what lets [`ink::draw_page`] tell "the next block of the same
    ///   quote" from "a second quote directly below the first" — the first must swallow
    ///   the block gap between them so the panel reads as one, the second must not.
    quote: Option<QuoteRef>,
    /// A rect painted behind this line, spanning the printable column — a banded
    /// heading's band, or a code block's card. Per LINE rather than per paragraph
    /// because that is the unit this sink paginates in: consecutive lines produce
    /// abutting rects, which is one continuous fill for a block that wrapped.
    fill: Option<BlockFill>,
    /// The list markers drawn beside this line rather than in its text: a themed SPRITE,
    /// which is a picture and cannot ride in Pango markup (TDD 18.24), and the glyph or
    /// numeral of an item that begins with something other than prose — a quote, a table, a
    /// list of its own (TDD 2.4f). Several where a list is what another list's item begins
    /// with. An item that begins with prose carries its glyph or numeral in the text.
    markers: Vec<GutterMarker>,
    /// The level's themed marker, drawn immediately AFTER this line's text (TDD 18.55).
    /// Attached to a heading's LAST line only, which is where the preview puts it: Pango
    /// places the shape past the final glyph run, so a wrapped heading carries it on the
    /// row its text actually ends on.
    end_marker: Option<EndMarker>,
}

/// A decoded end-of-heading marker, already sized for the page.
///
/// Deliberately NOT [`MarkerImage`], which it otherwise resembles: the two differ in the
/// one property that matters at draw time. A list marker is drawn SQUARE in the gutter;
/// a heading marker keeps its source aspect, because the art for it is not square (a
/// squat creature, a wide banner) and stretching it into a square box is exactly the
/// distortion the preview avoids by taking only the height from the theme. Sharing one
/// struct would mean one of the two draw sites quietly ignoring a field.
struct EndMarker {
    surface: cairo::ImageSurface,
    /// Natural size in device pixels, for the draw-time scale factor.
    natural: (f64, f64),
    /// The HEIGHT it is drawn at, in points. The width follows `natural`'s aspect.
    height: f64,
}

/// Which blockquote a line belongs to, and where that quote's own column starts.
///
/// One value per `Block::Quote` in document order. A line reports its INNERMOST quote,
/// and `depth` plus `root` are what let the painter reconstruct the rest of the ancestry
/// without the line carrying a list of them.
#[derive(Clone, Copy)]
struct QuoteRef {
    /// Where each level's own content starts, outermost first, in points from the page
    /// margin — already bounded to the page by `indent_on_page`, exactly as a line's own
    /// indent is. The first `depth` are this quote's levels and the rest are unused.
    ///
    /// Every level is stated, not stepped back to from the innermost, because a list may
    /// stand between two of them (TDD 2.11c). It is how one bar per level is drawn on every
    /// line inside them (TDD 2.11b) from a single ref, rather than the innermost bar alone
    /// and the outer ones breaking wherever a nested quote interrupts them.
    columns: [f64; crate::tags::MAX_QUOTE_DEPTH as usize],
    /// 1-based nesting depth of THIS quote, up to `tags::MAX_QUOTE_DEPTH`.
    depth: u8,
    /// Identity of the OUTERMOST quote this one belongs to: a fresh id at depth 1,
    /// inherited unchanged by every level inside it. **This is the whole identity a
    /// painter needs**, which is why the per-quote `id` it replaced is gone rather than
    /// kept beside it.
    ///
    /// The block-gap correction compares this: two adjacent lines at different depths of
    /// one quote tree are still the same quote to a reader, so comparing a per-LEVEL id
    /// there would open a seam in the outer bar and the panel at every nesting boundary.
    /// Two genuinely separate quotes one blank line apart still differ here, which is
    /// the case that comparison exists for. Compared, never counted.
    root: u32,
}

impl QuoteRef {
    /// The levels' content columns, outermost first.
    fn levels(&self) -> &[f64] {
        self.columns
            .get(..usize::from(self.depth))
            .unwrap_or(&self.columns)
    }
}

/// A fill painted behind one line: a sprite tiled across it, or the flat/gradient
/// appearance the engine resolved.
///
/// Named for the shape rather than for the heading band, because the band is not the
/// only thing with it — a code block's card is the same rect at the same column, and
/// `code_block_bg` reached the preview and the HTML sink and nothing here.
///
/// **No radius.** This sink lays out and draws line by line, so a wrapped heading is
/// several rects that abut; rounding each of them individually would pinch the band at
/// every interior join, and there is no whole-paragraph box here to round instead
/// (pagination can put the halves on different pages). A stated scope limit, not a gap:
/// colour, gradient and sprite all reach the page, the corners do not.
#[derive(Clone)]
struct BlockFill {
    /// The band's internal padding in points: the LINE was laid out this far inside the
    /// band on each side, so the band draws back OUT by it to keep the printable column
    /// both other renderings match against (TDD 18.25's padding fix).
    padding: f64,
    /// The SETTLED appearance — sprite, else gradient, else flat, else nothing.
    ///
    /// A `Wash` rather than the two `Option`s it replaced (`sprite` plus a `flat`
    /// carrying the engine's `without_sprite` answer), because the precedence between
    /// them is a DECISION and it was being re-made at the draw site: `ink` matched on
    /// the sprite and then on the flat, which is `decide::band_wash` written out in
    /// cairo, unreachable from a test without a page (F-INKSEAM-001). Settled here, at
    /// measure time, where the sprite is loaded anyway.
    wash: decide::Wash<cairo::ImageSurface>,
}

/// A decoded list-marker sprite, already sized for the page.
struct MarkerImage {
    surface: cairo::ImageSurface,
    /// Natural size in device pixels, for the draw-time scale factor.
    natural: (f64, f64),
    /// The square side it is drawn at, in points.
    size: f64,
}

/// A list marker drawn beside its item's first line.
struct GutterMarker {
    ink: MarkerInk,
    /// Its left edge, in points from the page margin.
    x: f64,
    /// Whether the ITEM is in a quote, whose ink its marker then takes. The line may be in a
    /// quote where the item is not: the one the item begins with.
    quoted: bool,
}

/// What a [`GutterMarker`] is drawn from.
enum MarkerInk {
    Image(MarkerImage),
    /// One line, drawn on the baseline of the text it stands beside.
    Text(pango::Layout),
    /// A task's box, on that baseline too, in a face of this sink's own.
    TaskBox(TaskBoxInk),
}

/// A task's box as it is written on the page.
struct TaskBoxInk {
    /// [`boxface`]'s face, one for the whole export.
    face: cairo::FontFace,
    /// `☐` or `☑`.
    character: char,
    /// The theme's colour for it, or the ink of the text around it.
    ink: Option<gtk::gdk::RGBA>,
    /// How far below its line's top it stands where that line has no text of its own.
    ascent: f64,
}

/// What a drawable line actually is.
///
/// An enum rather than a sentinel on the text case: this used to be `index: -1` meaning
/// "a rule", which had room for exactly one non-text kind and said so nowhere. Adding
/// images made that a choice between a second magic number and a type — POLICY has an
/// opinion about which (§ Code style, "no magic numbers").
enum LineKind {
    /// One line of a Pango layout, beside the layout it needs alive to be drawn with its
    /// text ([`TableCell::layout`]). The line and not its number: fetching one by number
    /// walks the layout's list from the start, which is most of the time a paragraph of
    /// tens of thousands of lines takes.
    Text {
        #[allow(dead_code, reason = "held to keep the lines' text alive")]
        layout: pango::Layout,
        line: pango::LayoutLine,
        /// Where the line starts from the left edge of its column, in points: a line that
        /// reads from the right stands at the right, and `show_layout_line` does not
        /// apply that itself.
        x: f64,
    },
    /// A horizontal rule.
    Rule,
    /// A decoded raster, already scaled to the size it will occupy on the page.
    Image {
        surface: cairo::ImageSurface,
        /// Natural size in device pixels, for the draw-time scale factor.
        natural: (f64, f64),
        /// Drawn size in points.
        drawn: (f64, f64),
    },
    /// One row of a table, on the column grid its whole table shares.
    ///
    /// A row that fits a page is a single line — and therefore a single [`Fragment`] —
    /// so a page break falls between rows and never through one. A row TALLER than a
    /// page is one line per piece [`pdftable::split_row`] cut it into, each cut at a
    /// line boundary of every cell, so its text is never halved and never dropped
    /// (TDD 25.16, 25.17).
    TableRow {
        cells: Vec<TableCell>,
        /// The whole table's column geometry, in unscaled points.
        columns: Vec<pdftable::Column>,
        chrome: pdftable::Chrome,
        /// Uniform scale for the table, `1.0` unless it could not be made to fit.
        scale: f64,
        /// The row's height in unscaled points, padding included.
        box_height: f64,
        is_head: bool,
        /// Whether this is the first / last piece of its row. Both `true` for a row that
        /// fits a page; a piece of a cut row draws no border where it joins a sibling on
        /// the same page, so the row still reads as one box.
        opens: bool,
        closes: bool,
    },
}

/// What a Pango layout for this sink needs beyond its markup.
///
/// A struct rather than four positional arguments: two of them are `f64`/`i32` and
/// adjacent, which is the transposition hazard `pdftable::ColumnWant` exists for one
/// module over.
struct LayoutSpec {
    /// `None` means unconstrained — Pango's "do not wrap".
    width_pt: Option<f64>,
    size_pt: f64,
    weight: i32,
    /// The run's font family, where the caller has one to state. `None` ⇒ the theme's
    /// body face, which is what every run took before `heading_font` could reach this
    /// sink at all — it was the ONLY font descriptor this sink built.
    ///
    /// The theme's own type, not a `String`: this is the CSS spelling until
    /// [`CssSafeFontStack::pango_family`] converts it, and carrying it as plain text was
    /// how the quoted spelling reached `set_family` verbatim.
    family: Option<crate::theme::CssSafeFontStack>,
    align: pango::Alignment,
}

/// One cell of a laid-out table row — or of the PIECE of one a page draws, when the row
/// was too tall for a page and [`pdftable::split_row`] cut it.
struct TableCell {
    /// The whole cell's layout, which each of [`TableCell::lines`] needs alive when it is
    /// drawn.
    ///
    /// **Load-bearing for the text layer, not a convenience.** A `pango::LayoutLine` held
    /// on its own does not keep its layout alive, and Pango NULLs `line->layout` when
    /// the layout is finalized. `pango_renderer_draw_layout_line` then has no text to
    /// hand cairo and draws bare glyphs: the page looks right, Linux still extracts
    /// (cairo's FreeType backend reverse-maps glyphs through the cmap, except ligatures),
    /// and on macOS every cell character extracted as U+FFFD (TDD 25.18). So a
    /// line is only ever held beside its layout, here as in [`LineKind::Text`].
    #[allow(dead_code, reason = "held to keep the lines' text alive")]
    layout: pango::Layout,
    /// Which column of the row's grid this cell occupies.
    column: usize,
    /// The lines of `layout` this row (or piece) draws, each already positioned in the
    /// piece's own text coordinates. Drawn line by line rather than with
    /// `show_layout`, because a piece draws only some of the cell's lines — and a
    /// whole layout drawn under a clip would still put every word into the text layer,
    /// once per page it was drawn on.
    lines: Vec<CellInkLine>,
}

/// One line of a cell, ready for `show_layout_line`.
struct CellInkLine {
    /// A line of its cell's [`TableCell::layout`].
    line: pango::LayoutLine,
    /// Left edge of the line within the cell's text box, in points — non-zero for a
    /// centred or right-aligned column, which `show_layout_line` does not apply itself.
    x: f64,
    /// Baseline from the top of the piece's BOX, in points — the row's top padding
    /// already included where this piece carries it (only a row's first piece does).
    baseline: f64,
}

impl TableCell {
    /// The cell's laid-out text. Read by the tests that assert on what a cell's RUNS
    /// carry — a table row is one line holding its cells' layouts, so a sweep over the
    /// page's text lines never reaches inside one.
    #[cfg(test)]
    pub(crate) fn layout(&self) -> &pango::Layout {
        &self.layout
    }
}

/// What one cell's content wants, in points — the two measurements CSS calls
/// max-content and min-content, and the two [`pdftable::fit`] shares a page between.
struct CellWidths {
    /// Unwrapped: everything on one line.
    max: f64,
    /// The widest word, which is as narrow as the cell can ever legibly go.
    min: f64,
}

impl Line {
    /// The plain text of this line's layout — test-only, for asserting that content
    /// reached the page rather than that a function was called.
    #[cfg(test)]
    fn layout_text_for_test(&self) -> Option<String> {
        match &self.kind {
            LineKind::Text { layout, .. } => Some(layout.text().to_string()),
            _ => None,
        }
    }

    /// Whether this line is a drawn image — test-only (TDD 25.12).
    #[cfg(test)]
    fn is_image_for_test(&self) -> bool {
        matches!(self.kind, LineKind::Image { .. })
    }

    /// This line's laid-out width in points — test-only. The observable for a key
    /// that changes a run's FACE, which has no colour to scan for.
    #[cfg(test)]
    fn layout_width_for_test(&self) -> Option<f64> {
        match &self.kind {
            LineKind::Text { line, .. } => Some(geometry::pango_to_pt(line.extents().1.width())),
            _ => None,
        }
    }

    /// The **face Pango actually resolved** for this line's first run — test-only, and
    /// the only oracle that can see a font stack this sink handed over in a spelling
    /// Pango could not parse.
    ///
    /// Not the requested family and not the layout's width: a stack Pango fails to parse
    /// falls through to its generic terminator, so a `"DejaVu Serif", serif` request
    /// silently lays out in plain `serif` — a different width from the default sans, and
    /// a plausible-looking one, so both "the width changed" and "it is not the default
    /// font" pass on a sink that dropped the named face entirely. The resolved family
    /// answers the question those two only approximate.
    #[cfg(test)]
    fn resolved_family_for_test(&self) -> Option<String> {
        use gtk::pango::prelude::FontExt;
        match &self.kind {
            LineKind::Text { layout, .. } => layout
                .iter()
                .run_readonly()
                .and_then(|run| run.item().analysis().font().describe().family())
                .map(|f| f.to_string()),
            _ => None,
        }
    }

    /// Every run of this line as `(its text, the face Pango resolved for it, how many of
    /// its glyphs are Pango's unknown-glyph box)` — test-only. The box is the tofu a
    /// reader sees: a run that resolved to a face lacking its script still extracts
    /// correctly from the text layer, so only this count says it was drawn as boxes
    /// (TDD 25.18a: an extraction result is never evidence about appearance).
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    pub(crate) fn runs_for_test(&self) -> Vec<(String, String, usize)> {
        use gtk::pango::prelude::FontExt;
        let LineKind::Text { layout, line, .. } = &self.kind else {
            return Vec::new();
        };
        let text = layout.text();
        line.runs()
            .iter()
            .map(|run| {
                let item = run.item();
                let start = usize::try_from(item.offset()).unwrap_or(0);
                let end = start + usize::try_from(item.length()).unwrap_or(0);
                let face = item
                    .analysis()
                    .font()
                    .describe()
                    .family()
                    .map(|f| f.to_string())
                    .unwrap_or_default();
                let boxes = run
                    .glyph_string()
                    .glyph_info()
                    .iter()
                    .filter(|g| g.glyph() & pango::GLYPH_UNKNOWN_FLAG != 0)
                    .count();
                (text.get(start..end).unwrap_or("").to_string(), face, boxes)
            })
            .collect()
    }

    /// The indent of the quote this line belongs to — test-only.
    #[cfg(test)]
    fn quote_indent_for_test(&self) -> Option<f64> {
        self.quote.and_then(|q| q.levels().last().copied())
    }

    /// Whether this line carries a background fill — a banded heading's, a code
    /// block's card, or a disclosure summary's band (TDD 18.51).
    ///
    /// A named oracle rather than a widened field: the answer a guard wants is
    /// "does the page band this at all", and [`Self::digest_for_test`] answers it
    /// only by string-matching a wash spelling that is free to change. A plain
    /// `#[cfg(test)]` rather than the digest's feature gate, because it has callers
    /// on BOTH sides — this sink's own display-free layout tests and the theme
    /// engine's cross-surface sweep.
    #[cfg(test)]
    pub(crate) fn is_filled_for_test(&self) -> bool {
        self.fill.is_some()
    }

    /// Everything this line carries that a theme key can move — test-only, for the
    /// registry sweep that asks whether a key reaches this sink at all.
    ///
    /// Carries the sweep's own cfg, not a bare `#[cfg(test)]`: its only caller is
    /// feature-gated, so under a plain `cargo test` this would be dead code reported
    /// by step 4 and invisible to step 2 (`sdd/POLICY.md` § GTK-object integration
    /// tests).
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    pub(crate) fn digest_for_test(&self) -> String {
        /// A `Wash`'s IDENTITY for the digest — its variant plus its colours, never the
        /// surface, whose `Debug` is a pointer and would differ between two resolutions
        /// of the same theme (which is the sweep's assertion passing for the wrong
        /// reason, in both directions).
        fn wash_digest(w: &decide::Wash<cairo::ImageSurface>) -> String {
            match w {
                decide::Wash::Tile(_) => "tile".to_string(),
                decide::Wash::Flat(c) => format!("flat:{c:?}"),
                decide::Wash::Gradient { from, to } => format!("grad:{from:?}->{to:?}"),
                decide::Wash::None => "none".to_string(),
            }
        }

        let kind = match &self.kind {
            LineKind::Text { layout, line, .. } => format!(
                "T:{:?}:{}:{:?}",
                layout.text(),
                line.start_index(),
                layout.font_description().map(|d| d.to_str().to_string())
            ),
            LineKind::Rule => "R".to_string(),
            LineKind::Image { natural, drawn, .. } => format!("I:{natural:?}:{drawn:?}"),
            LineKind::TableRow { cells, .. } => format!(
                "TR:{:?}",
                cells.iter().map(|c| c.layout.text()).collect::<Vec<_>>()
            ),
        };
        format!(
            "{kind}|{:.3}|{:.3}|{:?}|{}|{}",
            self.indent,
            self.height,
            // Every field of the ref, enumerated: this digest is a guard, and a field
            // it cannot see is a field a change can move without the guard going red
            // (GEP-10). The levels decide how many bars get drawn, where, and where
            // the panel starts.
            self.quote.map(|q| (q.root, q.levels().to_vec())),
            self.fill
                .as_ref()
                .map(|f| format!("{}/{:.3}", wash_digest(&f.wash), f.padding))
                .unwrap_or_default(),
            self.markers.len()
        )
    }

    /// Whether this line carries a themed list-marker sprite — test-only.
    ///
    /// A `Line::marker` is the only evidence that a sprite marker was produced at all,
    /// and nothing could see it: the field is private and no accessor existed, so
    /// "the marker image is built" and "the marker image is drawn" were both
    /// unassertable.
    #[cfg(test)]
    fn has_picture_marker_for_test(&self) -> bool {
        self.markers
            .iter()
            .any(|marker| matches!(marker.ink, MarkerInk::Image(_)))
    }
}

/// A whole document laid out into indivisible lines, ready to paginate and draw.
pub(crate) struct Laid {
    pub(crate) lines: Vec<Line>,
    pub(crate) fragments: Vec<Fragment>,
    /// The printable width the document was laid out against, in points. Carried so the
    /// drawing pass can span a horizontal rule across the column it sits in rather than
    /// guessing at a fixed length.
    pub(crate) printable_width_pt: f64,
    /// Whether a line of text came out wider than Pango can measure
    /// (`renderer::itemsplit`), so that part of it lies off the page.
    pub(crate) text_overflows: bool,
}

/// Proof that one page reached the surface.
///
/// Its field is private to this module, so `draw_page` is the only thing that can make
/// one — which is what makes [`PageTally`] countable only by drawing. The tally used to
/// be a bare `Cell<usize>` incremented by hand at the top of the `draw-page` handler,
/// **before** two early returns that leave without drawing anything; a run in which
/// `begin-print` never populated the layout therefore reported `drawn == expected` and
/// promoted a BLANK PDF over the reader's existing file. That is precisely the outcome
/// the staging apparatus exists to prevent, reached through the gate rather than around
/// it, and a comment saying "count it afterwards" would be the same class of defence
/// that failed here (POLICY § Typed GTK seams: a mechanism, not a thing to remember).
#[must_use = "a drawn page that is never tallied is a page the promote gate cannot see"]
pub(crate) struct PageDrawn(());

/// The application's own count of pages it actually drew.
///
/// Increments only on presentation of a [`PageDrawn`], so there is no way to spell a
/// tally that outruns the drawing.
#[derive(Default)]
pub(crate) struct PageTally(std::cell::Cell<usize>);

impl PageTally {
    /// Record one drawn page. Takes the proof by value, so it cannot be replayed.
    pub(crate) fn record(&self, _proof: PageDrawn) {
        self.0.set(self.0.get() + 1);
    }

    /// How many pages were drawn.
    pub(crate) fn count(&self) -> usize {
        self.0.get()
    }
}

/// Decode image bytes into a cairo surface, with its natural pixel size.
///
/// Goes through [`crate::imagedecode::decode`], the application's one decode choke
/// point, so an image the preview can show is an image the PDF sink can export and the
/// two cannot disagree about what is decodable — content-sniffed, so an embedded WebP
/// routes to `richimg` here exactly as it does in the preview, and takes its FIRST
/// frame only (PDF export never animates). `gdk_texture_download` writes
/// `CAIRO_FORMAT_ARGB32` exactly, so the download lands in the surface with no
/// conversion and no format assumption of ours, whichever route produced the texture.
fn decode(bytes: &[u8]) -> Option<(cairo::ImageSurface, f64, f64)> {
    use gtk::gdk::prelude::{TextureExt, TextureExtManual};
    let texture = crate::imagedecode::decode(bytes, "PDF export image").map(|d| d.texture)?;
    let (w, h) = (texture.width(), texture.height());
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    let stride = surface.stride() as usize;
    {
        let mut data = surface.data().ok()?;
        texture.download(&mut data, stride);
    }
    Some((surface, f64::from(w), f64::from(h)))
}

/// A document laid out for ONE page geometry, with its pages already computed.
///
/// **The stage order made structural.** `lay_out` → `paginate` → `draw_page` had to be
/// applied in that order, with a consistent theme, printable height and margin, and
/// nothing in the types said so — each stage took its arguments independently, so a
/// caller could paginate against one height and draw against another and get a page
/// whose reserved space and drawn space disagree. Worse, the tests re-created the
/// caller's wiring themselves, which means they could pass against a sequence the
/// production caller does not use (F-PAGINATE-001).
///
/// [`prepare`](Self::prepare) is the only constructor and it performs both of the first
/// two stages, so the order is unrepresentable; [`draw`](Self::draw) is the only route to
/// `draw_page`, which is now module-private. Same move `PageDrawn`/`PageTally` already
/// made for the page COUNT, applied to the stage order.
pub(crate) struct Paged {
    laid: Laid,
    pages: Vec<std::ops::Range<usize>>,
    theme: std::rc::Rc<Theme>,
    margin_pt: f64,
}

impl Paged {
    /// Lay `doc` out for this page geometry and paginate it.
    ///
    /// `width_pt`/`height_pt` are the PRINTABLE area — the media box less the margins —
    /// and `margin_pt` is the margin they were derived from, taken here so that the
    /// drawing pass cannot be handed a different one.
    pub(crate) fn prepare(
        doc: &crate::export::ExportDoc,
        ctx: &pango::Context,
        width_pt: f64,
        height_pt: f64,
        theme: std::rc::Rc<Theme>,
        margin_pt: f64,
    ) -> Paged {
        let laid = lay_out(doc, ctx, width_pt, height_pt, &theme);
        let pages = crate::export::paginate::paginate(&laid.fragments, &metrics_for(height_pt));
        // At least one page: an empty document still produces a file, rather than a
        // zero-page PDF that no reader will open. Expressed as a real empty PAGE rather
        // than as `n_pages().max(1)`, which is what it used to be at the caller: that
        // form told GTK to draw a page the `pages` vector had no entry for, so the draw
        // handler took its "no range for this index" early return and drew nothing, and
        // it also meant `expected` could never be zero — closing off `finish`'s
        // zero-page branch, which has a test of its own, in production only.
        //
        // `paginate` is left alone: "no fragments, no pages" is the honest answer for a
        // paginator, and "a document always gets at least one page" is this boundary's
        // policy — which is why it lives HERE now rather than in `window/export_pdf.rs`,
        // where the coverage gate could not see it.
        let pages = if pages.is_empty() {
            // Named rather than written inline as `vec![0..0]`, which trips
            // `clippy::single_range_in_vec_init` — that lint reads a bare range literal
            // in a vec as a likely typo for a collected range, and here it genuinely is
            // one empty page.
            let blank_page: std::ops::Range<usize> = 0..0;
            vec![blank_page]
        } else {
            pages
        };
        Paged {
            laid,
            pages,
            theme,
            margin_pt,
        }
    }

    /// Whether every line fits the page. `false` where a line is past the width Pango can
    /// measure: text of it then lies off the page, and the file must not be delivered.
    pub(crate) fn holds_all_text(&self) -> bool {
        !self.laid.text_overflows
    }

    /// How many pages this document occupies. Always at least one.
    pub(crate) fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Draw page `index`, returning the proof a [`PageTally`] counts.
    ///
    /// `None` for an index this document has no page for — which a caller driven by
    /// GTK's own page number can be handed, and which must not be tallied.
    pub(crate) fn draw(
        &self,
        cr: &cairo::Context,
        index: usize,
        palette: &Palette,
    ) -> Option<PageDrawn> {
        let range = self.pages.get(index)?.clone();
        Some(draw_page(
            cr,
            &self.laid,
            range,
            palette,
            &self.theme,
            self.margin_pt,
        ))
    }

    /// The laid-out lines, for the measurement tests that assert on geometry rather than
    /// on ink. Reading is safe at any time; it is the stage ORDER this type protects.
    #[cfg(test)]
    pub(crate) fn laid(&self) -> &Laid {
        &self.laid
    }
}

/// The page metrics a printable area of `height_pt` points offers.
pub(crate) fn metrics_for(height_pt: f64) -> PageMetrics {
    PageMetrics {
        content_height: height_pt,
    }
}

/// What to do with the staged temp once the operation has returned.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Promote,
    /// `failure` is what to tell the reader, and `None` where they cancelled.
    Discard {
        failure: Option<Failure>,
    },
}

/// Why an export that was not cancelled is not delivered.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// GTK refused the run, in its own words.
    Refused(String),
    Incomplete,
    /// Said only of a run that did everything else: a long line found in the layout is
    /// no reason for a run that failed some other way.
    LineTooLong,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Refused(why) => write!(f, "the export failed: {why}"),
            Failure::Incomplete => f.write_str("the export did not complete"),
            Failure::LineTooLong => {
                f.write_str("a line of the document is too long to fit on a page")
            }
        }
    }
}

/// The promote gate, as a pure function so it is settled by unit test rather than by
/// a human opening a viewer (TDD 25.20).
///
/// `Ok(Apply)` alone is **not** enough: on the preview route an application that stops
/// its own render loop without cancelling gets `Ok(Apply)` for a run that drew two of
/// five pages. So the page count is checked too, from the application's own tally —
/// and a cancel is a *clean* outcome that discards without reporting a failure, since
/// the reader asked for it. A run that drew every page of a layout whose text runs off
/// them ([`Paged::holds_all_text`]) is incomplete in the same way, and as invisibly.
pub(crate) fn finish(
    result: Result<PrintOperationResult, gtk::glib::Error>,
    drawn: usize,
    expected: usize,
    holds_all_text: bool,
) -> Outcome {
    let failure = match result {
        Ok(PrintOperationResult::Apply) if drawn == expected && expected > 0 => {
            if holds_all_text {
                return Outcome::Promote;
            }
            Some(Failure::LineTooLong)
        }
        Ok(PrintOperationResult::Cancel) => None,
        Err(e) => Some(Failure::Refused(e.message().to_owned())),
        // Applied but short: a silently-incomplete run, discarded and reported because a
        // partial PDF is structurally valid and a reader cannot tell.
        Ok(_) => Some(Failure::Incomplete),
    };
    Outcome::Discard { failure }
}

#[cfg(test)]
mod promote_gate_tests {
    use super::{finish, Failure, Outcome};
    use gtk::PrintOperationResult;

    fn discarded(failure: Failure) -> Outcome {
        Outcome::Discard {
            failure: Some(failure),
        }
    }

    #[test]
    fn a_complete_run_promotes() {
        assert_eq!(
            finish(Ok(PrintOperationResult::Apply), 5, 5, true),
            Outcome::Promote
        );
    }

    #[test]
    fn an_applied_but_short_run_is_discarded_and_reported() {
        // The case `Ok(Apply)` alone would wave through: a run that drew two of five
        // pages and reported success. The partial it leaves is a structurally valid,
        // cleanly-extracting PDF, so nothing downstream could tell.
        assert_eq!(
            finish(Ok(PrintOperationResult::Apply), 2, 5, true),
            discarded(Failure::Incomplete)
        );
    }

    /// TDD 25.27: every page drawn, and text off the edge of one of them.
    #[test]
    fn a_layout_with_text_off_the_page_is_discarded_and_reported() {
        assert_eq!(
            finish(Ok(PrintOperationResult::Apply), 5, 5, false),
            discarded(Failure::LineTooLong)
        );
    }

    #[test]
    fn a_cancel_discards_without_reporting_a_failure() {
        // The reader asked for it, so it is not an error — but the destination is
        // still left byte-identical, which is the point of staging (TDD 25.21).
        assert_eq!(
            finish(Ok(PrintOperationResult::Cancel), 2, 5, true),
            Outcome::Discard { failure: None }
        );
    }

    #[test]
    fn an_error_return_never_promotes() {
        let err = gtk::glib::Error::new(gtk::glib::FileError::Io, "no");
        assert_eq!(
            finish(Err(err), 5, 5, true),
            discarded(Failure::Refused("no".into()))
        );
    }

    /// A long line in the layout explains only a run that otherwise finished; one GTK
    /// refused, or that stopped short, keeps its own reason.
    #[test]
    fn a_run_that_failed_another_way_is_not_blamed_on_a_long_line() {
        let err = gtk::glib::Error::new(gtk::glib::FileError::Nospc, "No space left");
        let failure = discarded(Failure::Refused("No space left".into()));
        assert_eq!(finish(Err(err), 0, 5, false), failure);
        assert_eq!(
            finish(Ok(PrintOperationResult::Apply), 2, 5, false),
            discarded(Failure::Incomplete)
        );
        assert_eq!(
            Failure::Refused("No space left".into()).to_string(),
            "the export failed: No space left"
        );
    }

    #[test]
    fn a_zero_page_run_never_promotes_however_it_reported() {
        // Zero drawn and zero expected must not satisfy `drawn == expected`; an empty
        // file is not a successful export.
        assert_eq!(
            finish(Ok(PrintOperationResult::Apply), 0, 0, true),
            discarded(Failure::Incomplete)
        );
    }
}

#[cfg(test)]
mod paper_resolution_tests {
    use crate::palette::{luminance, Palette};
    use crate::theme::{Themes, SYSTEM_ID};

    #[test]
    fn an_export_resolves_onto_a_light_page_however_dark_the_desktop_is() {
        // TDD 25.9: paper has no dark mode. Link 3 of the resolution order is the
        // desktop probe, and on a dark desktop it answers with a dark page — right for
        // a screen, and on a white sheet it prints as a washed-out ghost. `for_paper`
        // is the request that skips the probe.
        //
        // This caught a real defect: the sink first resolved the ACTIVE reading theme
        // through the ordinary probe, and a Synthwave session exported a page of pale
        // purple-on-white. The rendered page is the evidence, not the extraction.
        let theme = Themes::builtin().resolve(SYSTEM_ID);
        let paper = Palette::for_paper(&theme);
        assert!(
            luminance(paper.page_bg) > 0.5,
            "an exported page must be light; got {:?}",
            crate::palette::to_hex_rgba(paper.page_bg)
        );
        assert!(
            luminance(paper.body_fg) < 0.5,
            "ink on a light page must be dark; got {:?}",
            crate::palette::to_hex_rgba(paper.body_fg)
        );
        // Legible, not merely light-on-dark by accident.
        assert!(
            crate::palette::contrast(paper.body_fg, paper.page_bg) >= crate::palette::WCAG_AA_TEXT,
            "body text must clear WCAG AA against the page"
        );
    }

    /// TDD 18.19/18.24/18.25/18.28 — a **compiled-in** sprite decodes for this sink.
    ///
    /// Both PDF sprite sites (`ink`'s blockquote bar and heading band, `measure`'s list
    /// marker) are `crate::sprite::bytes` followed by this `decode`, so pinning the
    /// pair pins the precondition every one of them rests on. Worth its own case
    /// because those sites used to be `std::fs::read` on the resolved path, and a
    /// built-in theme's path was a bare theme-relative string — read against whatever
    /// directory the export happened to run from.
    #[test]
    fn a_compiled_in_sprite_decodes_for_the_pdf_sink() {
        let bar = Themes::builtin()
            .resolve("pixelquest")
            .sprites
            .blockquote_bar
            .expect("Pixel Quest states a bar sprite");
        let bytes = crate::sprite::bytes(&bar).expect("compiled-in bytes");
        let (_, w, h) = super::decode(&bytes).expect("the sink must be able to decode it");
        assert!(w > 0.0 && h > 0.0);
    }

    /// An embedded WebP image routes through
    /// `crate::imagedecode` here too, and takes its FIRST frame (PDF export never
    /// animates) — asserted at the seam by the surface's own natural size.
    #[test]
    fn an_embedded_webp_decodes_to_its_first_frame_for_the_pdf_sink() {
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/anim.webp"
        ));
        let (_, w, h) = super::decode(bytes).expect("richimg decodes the embedded WebP");
        assert_eq!((w, h), (480.0, 270.0));
    }

    /// TDD 2.23l: the PDF sink takes a BMP the way it takes any still picture.
    #[test]
    fn an_embedded_bmp_decodes_for_the_pdf_sink() {
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/richimg/tests/fixtures/bmp/dotnet-24bit.bmp"
        ));
        let (_, w, h) = super::decode(bytes).expect("richimg decodes the embedded BMP");
        assert_eq!((w, h), (13.0, 7.0));
    }

    #[test]
    fn a_theme_that_states_its_own_light_page_keeps_it() {
        // Sepia's warm page is already a paper colour; forcing white would discard a
        // choice the reader made. Only the FALL-THROUGH is forced light.
        let sepia = Themes::builtin().resolve("sepia");
        // `.expect`, never `if let`: every assertion here used to sit INSIDE the
        // `if let`, so the day Sepia stopped stating a background this test would have
        // passed vacuously and reported nothing — a guard whose subject had left.
        let stated = sepia
            .background
            .expect("Sepia states its own page; that premise is the test's subject");
        let paper = Palette::for_paper(&sepia);
        assert_eq!(
            crate::palette::to_hex_rgba(paper.page_bg),
            crate::palette::to_hex_rgba(stated),
            "a theme's own stated page must survive an export"
        );
    }
}

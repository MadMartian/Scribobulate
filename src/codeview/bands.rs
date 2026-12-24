//! **The band drawn behind a heading** (TDD 18.25).
//!
//! Lifted out of `snapshot_layer` whole. Its place in the compositing order — after
//! the quote panel a heading can sit inside, before the accent bar and the gutter
//! markers that run over it — is stated once in `decorplan::PAINT_ORDER`.
//!
//! This module owns the heading-specific half only: which spans are banded, and the
//! per-level resolution of decoration and radius. The band itself is painted by
//! [`super::bandpaint::paint_band`], shared with [`super::disclosurebands`].

use super::bandpaint::paint_band;
use super::paint::PaintCtx;
use super::quotes::banded_column;
use crate::decorplan::band_slot;
use crate::theme::HEADING_LEVELS;

/// Paint every visible heading's band.
pub(super) fn draw(snapshot: &gtk::Snapshot, ctx: &PaintCtx) {
    let heading_spans = ctx.imp.heading_spans.borrow();
    // Absent unless the active theme states a fill for the level, which is
    // why the fill is read at PAINT time and no colour travels with the
    // spans: selecting a theme repaints, it does not re-render.
    let band = crate::theme::active();
    if band.bands_nothing() {
        return;
    }
    // Every band property is stated per level (TDD 18.32), so all three are read at
    // the level a heading is — not once for the document. The SPRITE is decoded once
    // per reference for the whole document by `sprite::texture`'s cache, and is
    // resolved inside `paint_band` only once the band is known to be on screen (TDD
    // 27.9).
    for h in heading_spans.iter() {
        let level = band_slot(h.level_index, HEADING_LEVELS);
        // The engine decides which of the band's three appearances applies
        // (`theme::Band`), so this paint site renders an answer rather than
        // re-deriving the precedence — which is what let all three renderers agree
        // with each other and disagree with SCHEMA about a sprite needing a fill.
        let decor = band.heading_band_decor(level);
        if !decor.is_present() {
            continue;
        }
        paint_band(
            snapshot,
            ctx,
            h.span,
            &decor,
            band.metrics.heading_band_radius[level],
        );
    }
}

/// The text colour of the band behind the line at `at`, where a heading's or a section's
/// band is drawn there and reaches the marker that ends at column `x`.
///
/// The band's colour is chosen against its own text, not against the markers' colour, so a
/// marker on a band is drawn as that text is: in `page_ink` where the theme states no
/// colour for it.
pub(super) fn ink_behind_marker(
    ctx: &PaintCtx,
    at: i32,
    x: f32,
    page_ink: gtk::gdk::RGBA,
) -> Option<gtk::gdk::RGBA> {
    let theme = crate::theme::active();
    let holds = |span: crate::span::BufferSpan| span.start <= at && at < span.end;
    let heading = ctx
        .imp
        .heading_spans
        .borrow()
        .iter()
        .find(|h| holds(h.span))
        .map(|h| (h.span, band_slot(h.level_index, HEADING_LEVELS)))
        .filter(|&(_, level)| theme.heading_band_decor(level).is_present())
        .map(|(span, level)| (span, theme.heading_colors[level]));
    let section = || {
        let bands = ctx.imp.disclosure_bands.borrow();
        let span = bands.iter().copied().find(|&span| holds(span))?;
        let present = theme.disclosure_band_decor().is_present();
        present.then_some((span, theme.disclosure_fg))
    };
    let (span, ink) = heading.or_else(section)?;
    // The band of a heading in a listed quote begins at that quote's bar.
    (banded_column(ctx, span).0 < x).then_some(ink.unwrap_or(page_ink))
}

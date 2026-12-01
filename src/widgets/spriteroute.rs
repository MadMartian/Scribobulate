//! Which of two spellings paints a theme sprite more cheaply on GTK 4.6.9's Cairo
//! renderer — tiled ([`tile_route`]) or drawn once ([`single_route`]) — and the pure
//! geometry of the cached spelling's single draw ([`single_plan`]). Display-free (only
//! `graphene` value types), so all of it is unit-tested without a display.
//!
//! # The two spellings, and what each costs per frame
//!
//! - **Repeat node** (`widgets::tile_texture_via_gsk`): `push_repeat` over `append_texture`.
//!   Each draw converts the TILE's pixels inside GTK (`gdk_texture_download_surface`,
//!   straight RGBA to premultiplied BGRA) into a fresh tile-sized surface, then composites
//!   one REPEAT pattern over the rect (`gsk_repeat_node_draw`, `gskrendernodeimpl.c`).
//!   Cost: a term in the tile's area, plus one composite of the rect.
//! - **Cached surface** (the cairo-node route in `widgets::tile_texture`): the tile is
//!   converted once into `widgets::surfacecache`, and a cairo node paints a REPEAT pattern
//!   over it. Nothing is converted per frame, but the node is a cairo recording, and
//!   replaying it costs about two composites of the rect (MEASURED below: 1000×800 with a
//!   64² tile is 268 µs against the repeat node's 135 µs, whose own conversion of a
//!   4096-pixel tile is a few µs of that). Cost: a term in the RECT's area only.
//!
//! So the cached surface wins exactly when the tile is large next to the rect, and loses
//! when a small tile repeats across a large rect. Neither spelling is the cheaper one
//! everywhere, which is why this is a decision and not a replacement.
//!
//! # The rule, and where its numbers come from
//!
//! The cached surface is chosen when `tile_area × K ≥ rect_area`, logical pixels, with:
//!
//! | device scale | `K` | crossover, `tile_area / rect_area` |
//! |---|---|---|
//! | 1 | [`RECT_PER_TILE_AT_1X`] | 1 / `K` |
//! | 2 and up | [`RECT_PER_TILE_HIDPI`] | 1 / `K` |
//!
//! MEASURED with `RenderNode::draw` onto an ARGB32 image surface, median of 41 draws, GTK
//! 4.6.9 / cairo 1.16 / pixman, this machine, both routes built by the real helpers.
//! Tiles 8² to 512², rects 6×100 to 1000×800 (128 pairs at each scale). Representative
//! rows, µs per draw, repeat node → cached surface:
//!
//! | scale | tile | rect | ratio | repeat | cached |
//! |---|---|---|---|---|---|
//! | 1 | 8² | 1000×800 | 0.0001 | 293 | 530 |
//! | 1 | 64² | 1000×800 | 0.005 | 135 | 268 |
//! | 1 | 64² | 1000×30 | 0.137 | 11.0 | 8.9 |
//! | 1 | 64² | 1000×40 | 0.102 | 12.6 | 11.6 |
//! | 1 | 128² | 300×300 | 0.18 | 35 | 25 |
//! | 1 | 320² | 1000×800 | 0.128 | 466 | 410 |
//! | 1 | 512² | 1000×40 | 6.6 | 731 | 19 |
//! | 2 | 64² | 1000×800 | 0.005 | 819 | 6945 |
//! | 2 | 64² | 1000×30 | 0.137 | 65 | 201 |
//! | 2 | 64² | 6×100 | 6.8 | 38 | 8.3 |
//! | 2 | 128² | 24×800 | 0.85 | 99 | 92 |
//! | 2 | 320² | 300×300 | 1.14 | 548 | 369 |
//! | 2 | 512² | 1000×800 | 0.33 | 1738 | 3661 |
//!
//! Over all 128 pairs at scale 1 the rule picks the dearer route 11 times, the worst by
//! 19% (128² over 1000×200: 58.7 against 49.2 µs), and the excess summed over all 128 is
//! 16 µs (`K` = 12 ties it; 8 leaves 20 µs and 16 leaves 26). At scale 2 the cached surface is
//! far dearer per rect pixel (the replay resamples the recording), so the crossover moves
//! up to a tile as large as the rect: 5 misses of 128, the worst by 17%, 24 µs summed.
//! Scale 3 and up were not measured and take the scale-2 rule, the conservative side.
//!
//! What this does NOT weigh: GSK's diffing. Neither spelling is diffable (a repeat node
//! and a cairo node both report the whole bounds as damage on every re-snapshot), so the
//! choice between them never changes what a frame repaints, only what the repaint costs.

use gtk::graphene;

/// Which of the two spellings paints a sprite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// A cairo node over the sprite's once-converted surface (`widgets::surfacecache`).
    CachedSurface,
    /// GSK's own node: a texture node for a single draw, a repeat node over one for a
    /// tile. Converts the pixels inside GTK on every draw it is not diffed away from.
    Gsk,
}

/// Whether device `scale` is the one the measurements call 1×. Scale 3 and up were not
/// measured and take the HiDPI side, so this is the one place that boundary lives.
fn measured_at_1x(scale: i32) -> bool {
    scale <= 1
}

/// Which spelling draws a sprite ONCE (a marker, a chip, a scene) at device `scale`.
///
/// MEASURED as for tiles (`RenderNode::draw`, median of 41, µs per draw, texture node →
/// cached surface), the sprite drawn at its own size inside a larger clip:
///
/// | sprite | scale 1 | scale 2 |
/// |---|---|---|
/// | 16² | 2.2 → 2.2 | 2.2 → 3.3 |
/// | 32² | 4.2 → 2.8 | 6.2 → 7.4 |
/// | 64² | 12.0 → 4.8 | 21.7 → 21.8 |
/// | 128² | 46.0 → 12.7 | 82.4 → 78.1 |
/// | 375×50 | 51.6 → 12.7 | 94.0 → 85.5 |
/// | 260×140 | 97.3 → 21.2 | 182.6 → 158.6 |
///
/// Unlike a tile, a texture node CAN be diffed: GSK skips it when it and its bounds are
/// unchanged and nothing damaged them, while a cairo node reports its whole bounds as
/// damage on every re-snapshot. So the cairo node has to win per draw by enough to pay for
/// being redrawn when the texture node would not have been. At scale 1 it costs a quarter
/// to two thirds; at scale 2 it is a tie (the small markers and chips lose), so there the
/// texture node keeps its diffing for free.
///
/// **In the running app** (the record of that measurement; nothing else restates it):
/// release builds under Xvfb through `scripts/gtk-run.sh`, 150 keystrokes into the editor
/// in split mode under Pixel Quest, the process's CPU time per keystroke, median of 8
/// runs: master (texture and repeat nodes everywhere) 4.8 ms, this routing 4.3 ms; with
/// single draws forced onto the texture node, 4.6 ms (5 runs). Runs spread about ±15% and
/// pixman drew about 1% of the samples, so no route moved a keystroke beyond noise, and
/// the per-draw saving decides. The master and routed windows were pixel-identical.
pub(crate) fn single_route(scale: i32) -> Route {
    if measured_at_1x(scale) {
        Route::CachedSurface
    } else {
        Route::Gsk
    }
}

/// Rect pixels one tile pixel may cover before the repeat node is cheaper, at device
/// scale 1. See the module docs for the measurement.
pub(crate) const RECT_PER_TILE_AT_1X: f64 = 10.0;

/// The same, at device scale 2 and above.
pub(crate) const RECT_PER_TILE_HIDPI: f64 = 1.0;

/// Which spelling paints a `tile_w`×`tile_h` texture tiled over a `rect_w`×`rect_h`
/// rect (logical pixels) more cheaply at device `scale`.
pub(crate) fn tile_route(tile_w: i32, tile_h: i32, rect_w: f32, rect_h: f32, scale: i32) -> Route {
    let tile_area = f64::from(tile_w.max(0)) * f64::from(tile_h.max(0));
    let rect_area = f64::from(rect_w.max(0.0)) * f64::from(rect_h.max(0.0));
    let k = if measured_at_1x(scale) {
        RECT_PER_TILE_AT_1X
    } else {
        RECT_PER_TILE_HIDPI
    };
    if tile_area * k >= rect_area {
        Route::CachedSurface
    } else {
        Route::Gsk
    }
}

/// `rect` grown outward to whole pixels.
fn pixel_bounds(rect: &graphene::Rect) -> graphene::Rect {
    let (x0, y0) = (rect.x().floor(), rect.y().floor());
    let (x1, y1) = (
        (rect.x() + rect.width()).ceil(),
        (rect.y() + rect.height()).ceil(),
    );
    graphene::Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// How the cached spelling paints a `tex_w`×`tex_h` texture stretched to `dst` and clipped
/// to `clip`: see `widgets::paint_texture`, which only carries it out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SinglePlan {
    /// The cairo node's bounds: the visible part, grown to whole pixels, so the node
    /// reports no more damage than the sprite.
    pub(crate) node: graphene::Rect,
    /// An explicit clip, only when `dst` overflows `clip`. A fractional clip that `dst`
    /// already sits inside would anti-alias a fractional edge a second time on top of
    /// the fill's own edge and thin it (measured: alpha 144 where GSK's texture node
    /// drew 192).
    pub(crate) clip: Option<graphene::Rect>,
    /// The pattern's scale from user space to texture pixels.
    pub(crate) scale: (f64, f64),
    /// The user-space point the texture's origin is painted at (`dst`'s origin).
    pub(crate) origin: (f64, f64),
}

/// The plan for one cached single draw, or `None` when nothing would paint (`dst` and
/// `clip` do not meet, or a dimension is not positive).
pub(crate) fn single_plan(
    dst: &graphene::Rect,
    clip: &graphene::Rect,
    tex_w: i32,
    tex_h: i32,
) -> Option<SinglePlan> {
    if tex_w <= 0 || tex_h <= 0 || dst.width() <= 0.0 || dst.height() <= 0.0 {
        return None;
    }
    let visible = dst.intersection(clip)?;
    Some(SinglePlan {
        node: pixel_bounds(&visible),
        clip: (!clip.contains_rect(dst)).then_some(*clip),
        scale: (
            f64::from(tex_w) / f64::from(dst.width()),
            f64::from(tex_h) / f64::from(dst.height()),
        ),
        origin: (f64::from(dst.x()), f64::from(dst.y())),
    })
}

#[cfg(test)]
mod tests {
    use super::{single_plan, single_route, tile_route, Route::*};
    use gtk::graphene::Rect;

    /// **A sprite drawn once takes the cached surface at scale 1 and GSK's node from
    /// scale 2.** Mutation check (killed): a constant answer fails one of the two halves.
    #[test]
    fn a_single_draw_is_cached_only_at_scale_one() {
        assert_eq!(single_route(1), CachedSurface);
        assert_eq!(single_route(2), Gsk);
        assert_eq!(single_route(3), Gsk);
    }

    /// **At scale 1 a tile at least a tenth of the rect takes the cached surface, and a
    /// smaller one keeps the repeat node** — checked against the measured pairs in the
    /// module docs' table from both sides of the crossover, not only against the formula.
    ///
    /// Mutation check (killed): dropping the scale branch (one `K` for every scale) fails
    /// the scale-2 assertions in the next test; flipping `>=` to `<` fails every row here;
    /// a `K` of 1 at scale 1 sends the 64² tile over 1000×30 to the repeat node and fails.
    #[test]
    fn scale_one_crosses_over_at_a_tenth() {
        assert_eq!(tile_route(8, 8, 1000.0, 800.0, 1), Gsk);
        assert_eq!(tile_route(48, 24, 1000.0, 24.0, 1), Gsk); // a rule: 1152/24000
        assert_eq!(tile_route(64, 64, 1000.0, 800.0, 1), Gsk);
        assert_eq!(tile_route(64, 64, 1000.0, 30.0, 1), CachedSurface);
        assert_eq!(tile_route(64, 64, 1000.0, 40.0, 1), CachedSurface);
        assert_eq!(tile_route(128, 128, 300.0, 300.0, 1), CachedSurface);
        assert_eq!(tile_route(320, 320, 1000.0, 800.0, 1), CachedSurface);
        assert_eq!(tile_route(512, 512, 1000.0, 40.0, 1), CachedSurface);
        // The boundary itself: exactly a tenth is cached, a sliver more rect is not.
        assert_eq!(tile_route(10, 10, 100.0, 10.0, 1), CachedSurface);
        assert_eq!(tile_route(10, 10, 100.0, 10.01, 1), Gsk);
    }

    /// **From scale 2 the tile must be as large as the rect.** The cached surface's replay
    /// resamples at HiDPI and costs several times the repeat node per rect pixel, so a
    /// pair that takes it at scale 1 must not take it at scale 2.
    ///
    /// Mutation check (killed): using the scale-1 `K` everywhere routes the 64² tile over
    /// 1000×30 to the cached surface and fails.
    #[test]
    fn hidpi_needs_a_tile_as_large_as_the_rect() {
        assert_eq!(tile_route(64, 64, 1000.0, 30.0, 2), Gsk);
        assert_eq!(tile_route(512, 512, 1000.0, 800.0, 2), Gsk);
        assert_eq!(tile_route(320, 320, 300.0, 300.0, 2), CachedSurface);
        assert_eq!(tile_route(64, 64, 6.0, 100.0, 2), CachedSurface);
        assert_eq!(tile_route(10, 10, 10.0, 10.0, 2), CachedSurface);
        assert_eq!(tile_route(10, 10, 10.0, 10.01, 2), Gsk);
        // Unmeasured scales take the scale-2 rule.
        assert_eq!(tile_route(64, 64, 1000.0, 30.0, 3), Gsk);
    }

    /// **A degenerate size never panics and never prefers the cache for nothing.** The
    /// caller guards these, but the function is total.
    #[test]
    fn degenerate_sizes_are_total() {
        assert_eq!(tile_route(0, 8, 100.0, 100.0, 1), Gsk);
        assert_eq!(tile_route(-4, 8, 100.0, 100.0, 1), Gsk);
        assert_eq!(tile_route(8, 8, 0.0, 0.0, 1), CachedSurface);
    }

    /// **The single-draw plan: the node is the visible part grown to whole pixels, the
    /// clip is explicit only on overflow, and the pattern maps `dst` onto the texture.**
    ///
    /// Mutation check (killed): sizing the node to `clip` fails the corner case; to `dst`
    /// unclipped fails the overflow case; dropping `pixel_bounds` fails the fractional
    /// case; an unconditional clip fails the contained case; dropping the empty-
    /// intersection `None` fails the disjoint case; swapping the scale axes fails the
    /// non-square case.
    #[test]
    fn a_single_draw_plans_its_node_clip_and_pattern() {
        // A corner sprite inside a big panel: the node is the sprite, no clip.
        let panel = Rect::new(20.0, 10.0, 400.0, 300.0);
        let p = single_plan(&Rect::new(396.0, 286.0, 24.0, 24.0), &panel, 24, 24).unwrap();
        assert_eq!(p.node, Rect::new(396.0, 286.0, 24.0, 24.0));
        assert_eq!(p.clip, None);
        assert_eq!((p.scale, p.origin), ((1.0, 1.0), (396.0, 286.0)));
        // Overflowing to the left: the node is the overlap, and the clip is explicit.
        let band = Rect::new(20.5, 10.0, 29.5, 60.0);
        let p = single_plan(&Rect::new(-10.0, 10.0, 60.0, 60.0), &band, 30, 15).unwrap();
        assert_eq!(p.node, Rect::new(20.0, 10.0, 30.0, 60.0));
        assert_eq!(p.clip, Some(band));
        assert_eq!(p.scale, (0.5, 0.25));
        // Fractional and contained: grown to whole pixels, still no clip.
        let p = single_plan(
            &Rect::new(10.5, 12.25, 16.0, 15.5),
            &Rect::new(0.0, 0.0, 100.0, 100.0),
            16,
            16,
        )
        .unwrap();
        assert_eq!(p.node, Rect::new(10.0, 12.0, 17.0, 16.0));
        assert_eq!(p.clip, None);
        // Disjoint, or degenerate: nothing.
        let far = Rect::new(100.0, 100.0, 8.0, 8.0);
        assert_eq!(
            single_plan(&far, &Rect::new(0.0, 0.0, 50.0, 50.0), 8, 8),
            None
        );
        assert_eq!(single_plan(&far, &far, 0, 8), None);
    }
}

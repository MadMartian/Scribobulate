//! Gated on the integration feature: `gtk::Snapshot::new()` needs a live GTK, so these
//! bodies cannot run under a plain `cargo test`. `#[gtktest::test]`, never `#[gtk::test]`
//! — the latter is rejected by `cargo xtask lint-references` check 5 and would leave the
//! bodies absent from the portable main-thread run (`sdd/POLICY.md`).
//!
//! **These assert on PIXELS, not node structure.** The helpers used to emit a
//! `RepeatNode` over a `TextureNode`, and the tests read those nodes' bounds. They now
//! emit one cairo node (GTK converted the texture's pixels again on every draw; see
//! [`super::surfacecache`]), so the nodes say nothing about phase or placement. Each test
//! draws the node with `RenderNode::draw` — what the app's Cairo renderer runs for each
//! frame — through the one helper [`render_at`], and compares against the GSK
//! spelling the helpers used before (`tile_texture_via_gsk`, `gsk_paint`), which is kept
//! in the tree as the fallback and doubles as the pixel oracle.
//!
//! **The exact-equality oracles are measured on GTK 4.6.9 only.** Several assert two
//! renders byte-equal (`assert_eq!` on the buffers). On GTK 4.22 the GSK side of each
//! comparison is a different renderer version (its Cairo repeat node, for one, fills its
//! strips to the parent clip, GTK4Rs/AP-380), so an exact comparison there may differ by
//! resampling or coverage rounding on edge pixels without either route being wrong. A
//! failure on the macOS or Windows leg of one of those is a question for that seat's check, and is answered by looking at which pixels differ.

use super::{paint_band_into, tile_texture, tile_texture_via_gsk};
use gtk::graphene;
use gtk::prelude::SnapshotExt;

/// A `w`×`h` opaque texture whose every pixel is distinct: red counts columns, green
/// rows. A phase or placement error of one pixel on either axis changes the result.
fn texture(w: i32, h: i32) -> gtk::gdk::Texture {
    use gtk::glib::object::Cast;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&[(x * 30 + 10) as u8, (y * 40 + 10) as u8, 100, 255]);
        }
    }
    let bytes = gtk::glib::Bytes::from_owned(px);
    gtk::gdk::MemoryTexture::new(
        w,
        h,
        gtk::gdk::MemoryFormat::R8g8b8a8,
        &bytes,
        w as usize * 4,
    )
    .upcast::<gtk::gdk::Texture>()
}

/// [`render_at`] at device scale 1.
fn render(w: i32, h: i32, paint: impl FnOnce(&gtk::Snapshot)) -> Vec<u8> {
    render_at(w, h, 1, paint)
}

/// The `(red, green, alpha)` of the pixel at `(x, y)` in a [`render`].
fn px(buf: &[u8], w: i32, x: i32, y: i32) -> (u8, u8, u8) {
    let i = ((y * w + x) * 4) as usize;
    // Premultiplied BGRA on a little-endian host, ARGB on a big-endian one.
    if cfg!(target_endian = "little") {
        (buf[i + 2], buf[i + 1], buf[i + 3])
    } else {
        (buf[i + 1], buf[i + 2], buf[i])
    }
}

/// The pre-cache spelling of "draw `tex` at `dst`, clipped to `clip`" — GSK's texture
/// node, which the Cairo renderer converts on every draw.
fn gsk_paint(
    snapshot: &gtk::Snapshot,
    tex: &gtk::gdk::Texture,
    dst: &graphene::Rect,
    clip: &graphene::Rect,
) {
    snapshot.push_clip(clip);
    snapshot.append_texture(tex, dst);
    snapshot.pop();
}

/// The document-grid line at or above `y`, for a tile `th` tall.
fn grid_y(y: f32, th: i32) -> f32 {
    (y / th as f32).floor() * th as f32
}

/// Precondition for a test of the cached-surface route: `tile_route` sends this tile and
/// rect there at scale 1. Without it a change to the routing would quietly move the test
/// onto the repeat node, where "equal to the GSK spelling" holds by construction.
fn assert_cached_route(tw: i32, th: i32, rect: &graphene::Rect) {
    assert_eq!(
        super::spriteroute::tile_route(tw, th, rect.width(), rect.height(), 1),
        super::spriteroute::Route::CachedSurface,
        "precondition: {tw}x{th} over {rect:?} must take the cached-surface route"
    );
}

/// `paint` drawn by `RenderNode::draw` onto a `w`×`h` LOGICAL surface at device `scale`
/// — how the Cairo renderer paints a HiDPI window — as premultiplied BGRA rows,
/// `w·scale` pixels wide.
fn render_at(w: i32, h: i32, scale: i32, paint: impl FnOnce(&gtk::Snapshot)) -> Vec<u8> {
    let snapshot = gtk::Snapshot::new();
    paint(&snapshot);
    let (dw, dh) = (w * scale, h * scale);
    let mut surface = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, dw, dh)
        .expect("a test surface");
    surface.set_device_scale(f64::from(scale), f64::from(scale));
    if let Some(node) = snapshot.to_node() {
        let cr = gtk::cairo::Context::new(&surface).expect("a context");
        node.draw(&cr);
    }
    surface.flush();
    let stride = surface.stride() as usize;
    let data = surface.data().expect("the context is dropped");
    let mut out = Vec::with_capacity((dw * dh * 4) as usize);
    for row in 0..dh as usize {
        out.extend_from_slice(&data[row * stride..row * stride + dw as usize * 4]);
    }
    out
}

/// The largest per-channel difference between two renders.
fn worst_diff(a: &[u8], b: &[u8]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

/// **A degenerate rect or texture paints NOTHING.**
///
/// Two of the three call sites this seam replaced had no such guard, so folding it
/// in here is the whole point of there being a seam. Asserted on the produced render
/// node: an empty snapshot yields `None`.
///
/// Mutation check (killed): deleting the guard in `tile_texture` makes the zero-width
/// rect emit a cairo node, failing `is_none`.
#[gtktest::test]
fn a_zero_dimension_produces_no_node_at_all() {
    let t = texture(2, 2);
    // Zero only: `graphene::Rect::new` NORMALISES a negative extent, so a negative
    // width cannot reach the guard through this constructor. The guard still tests
    // `<= 0.0`, because a rect built some other way is not this constructor's promise.
    for rect in [
        graphene::Rect::new(0.0, 0.0, 0.0, 10.0),
        graphene::Rect::new(0.0, 0.0, 10.0, 0.0),
    ] {
        let snapshot = gtk::Snapshot::new();
        tile_texture(&snapshot, &rect, &t, 1);
        assert!(
            snapshot.to_node().is_none(),
            "a {rect:?} tile must paint nothing"
        );
    }
    // The control: a real rect DOES produce a node.
    let snapshot = gtk::Snapshot::new();
    tile_texture(&snapshot, &graphene::Rect::new(0.0, 0.0, 10.0, 10.0), &t, 1);
    assert!(snapshot.to_node().is_some());
}

/// **The tile grid is anchored at `(rect.x(), a document grid line)`, and the cairo
/// route paints the SAME pixels as the GSK route it replaced.**
///
/// Two independent witnesses, because "equal to the old code" alone would bless an
/// error both share:
///
/// - the absolute phase: the pixel at document row `d` and column `x` is the tile's
///   row `d % tile_h` and column `(x - rect.x) % tile_w`. That is the anchor the
///   `tile_texture` docs derive — x from the rect, y on the document grid — and it is
///   what keeps a pattern travelling with the text instead of nailed to the viewport;
/// - equality with `tile_texture_via_gsk`, the old spelling.
///
/// The rect sits 40 000 px down the document and is drawn under a
/// `translate(0, -40000)`, exactly the transform `snapshot_layer` leaves in force, so
/// the offsets cairo composes are the ones the app produces.
///
/// **Mutation check (all killed, singly):** anchoring y at `rect.y()` instead of the
/// grid line shifts every row (absolute-phase and equality fail); anchoring x at 0
/// slices the sprite at its left edge (both fail, `rect.x` is 3 against a tile 8
/// wide); dropping the pattern matrix paints the tile at the origin (both fail).
#[gtktest::test]
fn the_cairo_tiles_have_the_phase_the_gsk_tiles_had() {
    let t = texture(8, 6);
    let (tw, th) = (8, 6);
    let (yoff, rect) = (40000.0f32, graphene::Rect::new(3.0, 40007.0, 20.0, 10.0));
    assert_cached_route(tw, th, &rect);
    let (w, h) = (32, 24);
    let scene = |snapshot: &gtk::Snapshot, new: bool| {
        snapshot.translate(&graphene::Point::new(0.0, -yoff));
        if new {
            tile_texture(snapshot, &rect, &t, 1);
        } else {
            tile_texture_via_gsk(snapshot, &rect, &t, grid_y(rect.y(), th));
        }
    };
    let new = render(w, h, |s| scene(s, true));
    let old = render(w, h, |s| scene(s, false));
    assert_eq!(new, old, "the cairo tiles differ from the GSK tiles");

    let mut painted = 0;
    for dy in 0..h {
        for dx in 0..w {
            let (rx, ry) = (dx as f32, dy as f32 + yoff);
            let inside = rx >= rect.x()
                && rx < rect.x() + rect.width()
                && ry >= rect.y()
                && ry < rect.y() + rect.height();
            let (r, g, a) = px(&new, w, dx, dy);
            if inside {
                let col = (dx - 3).rem_euclid(tw);
                let row = (dy + yoff as i32).rem_euclid(th);
                assert_eq!(
                    (r, g, a),
                    ((col * 30 + 10) as u8, (row * 40 + 10) as u8, 255),
                    "phase wrong at device ({dx}, {dy})"
                );
                painted += 1;
            } else {
                assert_eq!(a, 0, "painted outside the rect at ({dx}, {dy})");
            }
        }
    }
    assert_eq!(painted, 200, "the whole rect is covered");
}

/// **A tile over a FRACTIONAL rect matches GSK to rounding.** Layout rects are not
/// always whole pixels (a zoomed theme metric, a half-pixel margin), and a fractional
/// edge is where an anti-aliased clip applied twice would thin the edge pixels.
///
/// Mutation check (killed): a one-pixel phase error (anchor x floored) fails the exact
/// interior; this test does not guard the explicit clip, which the node's own bounds
/// make redundant for tiles (measured: removing it changes no pixel).
#[gtktest::test]
fn a_fractional_tile_rect_matches_gsk_to_rounding() {
    let t = texture(8, 6);
    let rect = graphene::Rect::new(3.5, 40007.25, 20.5, 10.5);
    assert_cached_route(8, 6, &rect);
    let (w, h) = (32, 24);
    let paint = |s: &gtk::Snapshot, new: bool| {
        s.translate(&graphene::Point::new(0.0, -40000.0));
        if new {
            tile_texture(s, &rect, &t, 1);
        } else {
            tile_texture_via_gsk(s, &rect, &t, grid_y(rect.y(), 6));
        }
    };
    let new = render(w, h, |s| paint(s, true));
    let old = render(w, h, |s| paint(s, false));
    // Fully covered pixels (x 4..24, y 8..17 on screen) are exact; only the
    // partially covered border may be a few levels apart, since the old route
    // anti-aliased through an intermediate surface.
    let mut worst_edge = 0;
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let diff = (0..4)
                .map(|c| new[i + c].abs_diff(old[i + c]))
                .max()
                .unwrap_or(0);
            if (4..24).contains(&x) && (8..17).contains(&y) {
                assert_eq!(diff, 0, "interior pixel ({x}, {y}) differs");
            } else {
                worst_edge = worst_edge.max(diff);
            }
        }
    }
    assert!(worst_edge <= 6, "edge pixels differ by {worst_edge} of 255");
}

/// **A decoration deep in a long document still tiles** — the pixman ceiling guard
/// (`tile_texture`'s docs, "Why the anchor is the nearest grid line"), now for the
/// cairo route.
///
/// The old GSK route drew the repeat node as NOTHING once its child bounds were
/// 32 768 px from its bounds. The cairo route has the same exposure in a new place:
/// the pattern matrix's translation is `-anchor`, and if that were composed against a
/// device a document-depth away the 16.16 conversion would reject the draw. This
/// renders rects at 32 000, 100 000 and 3 000 000 px of depth under
/// `translate(0, -depth)` and asserts the exact absolute phase at each.
///
/// **Mutation check (killed):** replacing the anchor with the literal `0.0` passes at
/// 32 000 px and fails at 100 000 px on the first pixel of the rect. The assertion compares
/// the whole `(red, green, alpha)` triple, so whether that pixel was blank or misphased
/// was not separated.
#[gtktest::test]
fn a_tile_far_down_the_document_still_paints_with_the_right_phase() {
    let t = texture(8, 6);
    let (w, h) = (24, 16);
    for depth in [32_000.0f32, 100_000.0, 3_000_000.0] {
        let rect = graphene::Rect::new(2.0, depth + 5.0, 18.0, 8.0);
        assert_cached_route(8, 6, &rect);
        let buf = render(w, h, |s| {
            s.translate(&graphene::Point::new(0.0, -depth));
            tile_texture(s, &rect, &t, 1);
        });
        for dy in 5..13 {
            for dx in 2..20 {
                let (r, g, a) = px(&buf, w, dx, dy);
                let row = (dy + depth as i32).rem_euclid(6);
                assert_eq!(
                    (r, g, a),
                    (
                        ((dx - 2).rem_euclid(8) * 30 + 10) as u8,
                        (row * 40 + 10) as u8,
                        255
                    ),
                    "depth {depth}: wrong or missing pixel at ({dx}, {dy})"
                );
            }
        }
    }
}

/// The pixels a `w`×`h` [`render`] paints outside the whole-pixel `rect` (`x0..x1`,
/// `y0..y1`), after asserting every pixel inside it is opaque.
fn painted_outside(buf: &[u8], w: i32, h: i32, (x0, x1, y0, y1): (i32, i32, i32, i32)) -> usize {
    let mut outside = 0;
    for y in 0..h {
        for x in 0..w {
            let alpha = px(buf, w, x, y).2;
            if (x0..x1).contains(&x) && (y0..y1).contains(&y) {
                assert_eq!(alpha, 0xff, "the rect is painted at ({x}, {y})");
            } else if alpha != 0 {
                outside += 1;
            }
        }
    }
    outside
}

/// **The tiles paint the rect and nothing outside it** (`tile_texture`'s docs, "The
/// repeat covers more than the rect") — on the cached route.
///
/// Drawn onto a surface much taller than the rect, so the clip in force around the node
/// is the surface: the condition under which GTK 4.22's Cairo repeat stretched each strip
/// to the bottom of the view. The rect crosses a grid line, which is what made the second
/// strip. A cairo node has no repeat to stretch, but the guarantee is the visible one and
/// stays asserted; the repeat-node route has its own twin below.
///
/// Mutation check (killed): widening the cairo node's bounds past the rect lets the
/// unbounded pattern paint the whole surface, failing the outside-the-rect assertion
/// (and every other tile test).
#[gtktest::test]
fn the_tiles_paint_the_rect_and_nothing_outside_it() {
    let t = texture(8, 8);
    // Rows 5..11 cross the grid line at 8.
    let rect = graphene::Rect::new(4.0, 5.0, 20.0, 6.0);
    assert_cached_route(8, 8, &rect);
    let buf = render(32, 48, |s| tile_texture(s, &rect, &t, 1));
    assert_eq!(painted_outside(&buf, 32, 48, (4, 24, 5, 11)), 0);
}

/// **On the repeat-node route the tiles also paint the rect and nothing outside it, and
/// the repeat is grown past the rect so the clip cannot be dropped** (GTK4Rs/AP-380).
///
/// GTK 4.22's Cairo repeat fills its strips to the parent clip, and `gtk_snapshot` drops a
/// clip that contains its child; so the repeat must reach the first grid line strictly
/// below the rect, and the clip must survive around it. 4.6.9 fills exactly the repeat's
/// bounds, so on this machine only the node structure can see a repeat that is not grown:
/// the test asserts both the structure and the pixels.
///
/// Mutation check (killed): ending the repeat at the rect's bottom (no `below` growth)
/// fails the repeat-bounds assertion.
#[gtktest::test]
fn on_the_repeat_node_route_the_tiles_still_paint_only_the_rect() {
    use gtk::gsk::RenderNodeType;
    let t = texture(8, 8);
    // 64 tile pixels over 4400 rect pixels: the repeat-node side; rows 5..27 cross the
    // grid lines at 8, 16 and 24.
    let rect = graphene::Rect::new(4.0, 5.0, 200.0, 22.0);
    assert_eq!(
        super::spriteroute::tile_route(8, 8, rect.width(), rect.height(), 1),
        super::spriteroute::Route::Gsk,
        "precondition: this pair takes the repeat node"
    );
    let snapshot = gtk::Snapshot::new();
    tile_texture(&snapshot, &rect, &t, 1);
    let node = snapshot.to_node().expect("paints");
    assert_eq!(
        node.node_type(),
        RenderNodeType::ClipNode,
        "the clip survives"
    );
    let repeat = node
        .downcast_ref::<gtk::gsk::ClipNode>()
        .expect("a clip node")
        .child();
    assert_eq!(repeat.node_type(), RenderNodeType::RepeatNode);
    let b = repeat.bounds();
    assert_eq!(
        (b.y(), b.y() + b.height()),
        (0.0, 32.0),
        "the repeat runs from the grid line above the rect to the one strictly below it"
    );
    let buf = render(220, 64, |s| tile_texture(s, &rect, &t, 1));
    assert_eq!(painted_outside(&buf, 220, 64, (4, 204, 5, 27)), 0);
}

/// **The device scale reaches the routing.** 64² over 1000×30 is cached at scale 1 and on
/// the repeat node at scale 2 (`spriteroute`'s table), so `tile_texture` at scale 2 must
/// emit the repeat node and convert nothing; and a scene at scale 2 keeps GSK's texture
/// node.
///
/// Mutation check (killed): `tile_texture` forwarding a literal 1 instead of `scale`
/// emits a cairo node and counts a conversion; `draw_scene_into` doing the same emits a
/// cairo node.
#[gtktest::test]
fn at_scale_two_the_routes_take_gsk_nodes() {
    use super::spriteroute::{tile_route, Route};
    use crate::animation::sprites::Frames;
    use gtk::gsk::RenderNodeType;
    let t = texture(64, 64);
    let rect = graphene::Rect::new(0.0, 0.0, 1000.0, 30.0);
    assert_eq!(tile_route(64, 64, 1000.0, 30.0, 1), Route::CachedSurface);
    assert_eq!(tile_route(64, 64, 1000.0, 30.0, 2), Route::Gsk);
    let before = super::surfacecache::conversions();
    let s = gtk::Snapshot::new();
    tile_texture(&s, &rect, &t, 2);
    let node = s.to_node().expect("paints");
    assert_eq!(node.node_type(), RenderNodeType::ClipNode);
    assert_eq!(
        super::surfacecache::conversions(),
        before,
        "no conversion at scale 2"
    );
    let sprite = crate::sprite::SpriteRef::Compiled("sprites/copper-plate.png");
    let band = graphene::Rect::new(20.0, 10.0, 300.0, 40.0);
    let s = gtk::Snapshot::new();
    assert!(super::draw_scene_into(
        &s,
        &band,
        &sprite,
        2,
        Frames::still()
    ));
    assert_eq!(
        s.to_node().expect("paints").node_type(),
        RenderNodeType::TextureNode,
        "draw_scene_into at scale 2"
    );
}

/// **Single draws put the sprite where GSK's texture node did, and clip where it
/// did.** `draw_sprite_into` (stretched to a whole-pixel box and to a fractional one,
/// the case where the sampling filter decides the pixels) and `draw_scene_into`
/// (right-anchored, overflowing off the left) against the `append_texture` spelling.
///
/// Mutation check (killed): dropping the `scale` in `paint_texture` fails the
/// fractional box; dropping the clip lets the overflowing scene paint left of its
/// rect; swapping `dst.x`/`dst.y` fails the offset ones.
#[gtktest::test]
fn single_draws_match_the_gsk_texture_node() {
    use crate::animation::sprites::Frames;
    let sprite = crate::sprite::SpriteRef::Compiled("sprites/copper-plate.png");
    let (w, h) = (96, 80);
    // draw_sprite_into: whole-pixel and fractional boxes. The resample is the
    // helper's own, so the oracle takes the same texture from the same cache.
    for rect in [
        graphene::Rect::new(10.0, 12.0, 16.0, 16.0),
        graphene::Rect::new(10.0, 12.0, 24.0, 24.0),
        graphene::Rect::new(10.5, 12.25, 16.4, 15.6),
    ] {
        let (rw, rh) = (rect.width().round() as i32, rect.height().round() as i32);
        let tex = Frames::still().scaled(&sprite, rw, rh).expect("resamples");
        let new = render(w, h, |s| {
            assert!(super::draw_sprite_into(
                s,
                &rect,
                &sprite,
                1,
                Frames::still()
            ));
        });
        let old = render(w, h, |s| gsk_paint(s, &tex, &rect, &rect));
        // A fractional box leaves partially covered edge pixels, and the two routes
        // round the premultiplied coverage a few levels apart (3 of 255 at most);
        // every whole-pixel box is exact.
        let slack = if rect.x().fract() == 0.0
            && rect.y().fract() == 0.0
            && rect.width().fract() == 0.0
            && rect.height().fract() == 0.0
        {
            0
        } else {
            3
        };
        let worst = new
            .iter()
            .zip(&old)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert!(
            worst <= slack,
            "draw_sprite_into differs by {worst} at {rect:?}"
        );
    }
    // draw_scene_into: fitted by height, right anchored, overflowing to the left.
    let rect = graphene::Rect::new(20.0, 10.0, 30.0, 60.0);
    let natural = crate::sprite::texture(&sprite).expect("decodes");
    let side = {
        use gtk::gdk::prelude::TextureExt;
        ((f64::from(natural.width()) * 60.0 / f64::from(natural.height())).round() as i32).max(1)
    };
    assert!(
        side as f32 > rect.width(),
        "precondition: the scene overflows"
    );
    let tex = Frames::still()
        .scaled(&sprite, side, 60)
        .expect("resamples");
    let dst = graphene::Rect::new(
        rect.x() + rect.width() - side as f32,
        rect.y(),
        side as f32,
        60.0,
    );
    let new = render(w, h, |s| {
        assert!(super::draw_scene_into(
            s,
            &rect,
            &sprite,
            1,
            Frames::still()
        ));
    });
    let old = render(w, h, |s| gsk_paint(s, &tex, &dst, &rect));
    assert_eq!(new, old, "draw_scene_into differs");
    assert!(
        (0..h).all(|y| (0..rect.x() as i32).all(|x| px(&new, w, x, y).2 == 0)),
        "the scene painted left of its clip"
    );
    // A FRACTIONAL clip the scene overflows: the edge pixel is partly covered.
    let rect = graphene::Rect::new(20.5, 10.0, 29.5, 60.0);
    let dst = graphene::Rect::new(
        rect.x() + rect.width() - side as f32,
        rect.y(),
        side as f32,
        60.0,
    );
    let new = render(w, h, |s| {
        assert!(super::draw_scene_into(
            s,
            &rect,
            &sprite,
            1,
            Frames::still()
        ));
    });
    let old = render(w, h, |s| gsk_paint(s, &tex, &dst, &rect));
    let worst = new
        .iter()
        .zip(&old)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(worst <= 3, "a fractional clip differs by {worst} of 255");
}

/// **A corner-anchored scene lands in the corner the theme named, at its own size.**
///
/// Driven through `paint_band_into` rather than `draw_scene_corner` directly, because
/// the thing worth pinning is the DISPATCH: a band whose theme states an anchor must
/// take the corner path, and one that states none must keep the fitted path. Asserted
/// on pixels, against the sprite drawn by GSK at the position the anchor names (the
/// arithmetic itself is unit-tested display-free in `theme::value`).
///
/// ⚠️ The unanchored control is the load-bearing half: without it, a painter that
/// pinned EVERY scene to a corner would satisfy all four corner assertions and break
/// every theme shipped before this key (TDD 18.2).
///
/// Mutation check (killed): swapping two anchors' offsets, or routing an unanchored
/// band through the corner path, changes the rendered pixels and fails here.
#[gtktest::test]
fn a_scene_takes_the_corner_its_anchor_names_and_none_without_one() {
    use crate::animation::sprites::Frames;
    use crate::theme::SceneAnchor;

    // A COMPILED-IN sprite, so the pixels come from this binary rather than from a
    // file an admission check would have to let through first.
    let sprite = crate::sprite::SpriteRef::Compiled("sprites/copper-plate.png");
    let (sw, sh) = (24.0, 24.0); // copper-plate's own size; drawn at zoom 1.0
    let rect = graphene::Rect::new(20.0, 10.0, 80.0, 40.0);
    let (w, h) = (120, 64);
    let band = |anchor: Option<SceneAnchor>| {
        render(w, h, |s| {
            let decor = crate::theme::Band {
                sprite: None,
                scene: Some(&sprite),
                scene_anchor: anchor,
                gradient: None,
                flat: None,
            };
            paint_band_into(s, &rect, &decor, 0.0, 1.0, 1, Frames::still());
        })
    };
    let natural = Frames::still().scaled(&sprite, 24, 24).expect("resamples");
    let expect = |dst: graphene::Rect| render(w, h, |s| gsk_paint(s, &natural, &dst, &rect));
    for (anchor, at) in [
        (SceneAnchor::TopLeft, (rect.x(), rect.y())),
        (
            SceneAnchor::TopRight,
            (rect.x() + rect.width() - sw, rect.y()),
        ),
        (
            SceneAnchor::BottomLeft,
            (rect.x(), rect.y() + rect.height() - sh),
        ),
        (
            SceneAnchor::BottomRight,
            (rect.x() + rect.width() - sw, rect.y() + rect.height() - sh),
        ),
    ] {
        assert_eq!(
            band(Some(anchor)),
            expect(graphene::Rect::new(at.0, at.1, sw, sh)),
            "{anchor:?} did not land at {at:?}"
        );
    }
    // Unanchored: FITTED to the band's height (40), right-anchored — a different
    // rendering, not a different position.
    let fitted = {
        let side = 40;
        let tex = Frames::still()
            .scaled(&sprite, side, 40)
            .expect("resamples");
        let dst = graphene::Rect::new(
            rect.x() + rect.width() - side as f32,
            rect.y(),
            side as f32,
            40.0,
        );
        render(w, h, |s| gsk_paint(s, &tex, &dst, &rect))
    };
    assert_eq!(
        band(None),
        fitted,
        "an unanchored scene is fitted to the band's height"
    );
    assert_ne!(band(None), band(Some(SceneAnchor::TopLeft)));
}

/// **Painting the same sprite twice converts its pixels once.** The point of the
/// whole change, asserted where it matters: through the real helpers and a real band,
/// not through the cache alone. Each helper, painted twice, adds no conversion the
/// second time; and the snapshot's node is a cairo node, so no texture node — whose
/// draw converts inside GTK on every frame — reaches the renderer.
///
/// Mutation check (killed): routing `tile_texture` through `tile_texture_via_gsk`
/// leaves no conversion counted at all (the GSK path converts inside GTK, unseen),
/// failing the "converted exactly once" assertion and the cairo-node assertion.
#[gtktest::test]
fn painting_a_sprite_twice_converts_it_once() {
    use super::surfacecache::conversions;
    let t = texture(8, 6);
    let before = conversions();
    let rect = graphene::Rect::new(0.0, 0.0, 20.0, 12.0);
    assert_cached_route(8, 6, &rect);
    for _ in 0..2 {
        let snapshot = gtk::Snapshot::new();
        tile_texture(&snapshot, &rect, &t, 1);
        let node = snapshot.to_node().expect("paints");
        assert_eq!(
            node.node_type(),
            gtk::gsk::RenderNodeType::CairoNode,
            "a texture node would be converted by GTK on every draw"
        );
    }
    assert_eq!(
        conversions() - before,
        1,
        "converted exactly once across two paints"
    );
    // A different helper over the same texture shares that one surface.
    let snapshot = gtk::Snapshot::new();
    super::paint_texture(&snapshot, &t, &rect, &rect, 1);
    assert_eq!(
        conversions() - before,
        1,
        "paint_texture reused the surface"
    );
}

/// **A small tile over a large rect keeps the repeat node, and converts nothing into the
/// cache** — the half of the routing (`spriteroute`) the cached-route tests above cannot
/// see. An 8² tile over a 400×200 panel is the measured case where the cached surface
/// costs nearly twice the repeat node.
///
/// Asserted on the node (no cairo node anywhere in it, a repeat node inside), on the cache
/// (no conversion), and on pixels (identical to `tile_texture_via_gsk`).
///
/// Mutation check (killed): routing every tile to the cached surface puts a cairo node
/// at the root and counts a conversion, failing the first two assertions.
#[gtktest::test]
fn a_small_tile_over_a_large_rect_keeps_the_repeat_node() {
    use gtk::gsk::RenderNodeType;
    let t = texture(8, 8);
    let rect = graphene::Rect::new(4.0, 40003.0, 400.0, 200.0);
    assert_eq!(
        super::spriteroute::tile_route(8, 8, rect.width(), rect.height(), 1),
        super::spriteroute::Route::Gsk,
        "precondition: this pair is on the repeat-node side of the crossover"
    );
    let before = super::surfacecache::conversions();
    let snapshot = gtk::Snapshot::new();
    tile_texture(&snapshot, &rect, &t, 1);
    let node = snapshot.to_node().expect("paints");
    assert_eq!(node.node_type(), RenderNodeType::ClipNode);
    let child = node
        .downcast_ref::<gtk::gsk::ClipNode>()
        .expect("a clip node")
        .child();
    assert_eq!(child.node_type(), RenderNodeType::RepeatNode);
    assert_eq!(
        super::surfacecache::conversions(),
        before,
        "the repeat-node route must not populate the cache"
    );
    let paint = |s: &gtk::Snapshot, new: bool| {
        s.translate(&graphene::Point::new(0.0, -40000.0));
        if new {
            tile_texture(s, &rect, &t, 1);
        } else {
            tile_texture_via_gsk(s, &rect, &t, grid_y(rect.y(), 8));
        }
    };
    assert_eq!(
        render(420, 210, |s| paint(s, true)),
        render(420, 210, |s| paint(s, false))
    );
}

/// **At device scale 2 a tile matches the repeat node everywhere but the tile seams.**
/// The stated contract (`tile_texture`'s docs): the cached surface's REPEAT pattern
/// resamples across a seam into the next tile, while the repeat node upsamples each tile
/// alone with padded edges, so only the device pixels beside a seam may differ.
/// Everything else must agree to within the resampler's rounding.
///
/// `tile_texture` is called with scale 1 on purpose, which forces the cached spelling
/// (`spriteroute` would send this pair to the repeat node at 2) onto a device-scale-2
/// surface: the spelling's contract is what is pinned, whatever the route.
///
/// **The oracle is checked before it is trusted.** On GTK 4.22.5 (MEASURED, GNOME 50
/// runtime; the CI legs run 4.22 too) the repeat node drawn onto a device-scale-2 target
/// tiles at TWICE the period and leaves every other tile transparent: here it painted
/// only the tiles at x 3..19 and y 0..16 and 32..48. 4.6.9 and 4.14.5 tile correctly.
/// The likely cause, from the 4.22.4 source and not traced further, is
/// `gdk_cairo_create_similar_surface` (`gdkcairoprivate.h:315-352`) multiplying the tile
/// size by the target's device scale and then calling `cairo_surface_create_similar`,
/// which scales by it again. Where the repeat node fails its own coverage check the GSK
/// comparison is skipped and says so; the cached route's own coverage is asserted on
/// every version.
///
/// Mutation check (killed, on 4.6.9): dropping the pattern matrix's anchor moves every
/// tile by (3, 5) logical pixels and fails the interior; a one-pixel anchor error does the
/// same. Shrinking the cached node's bounds fails the coverage assertion everywhere.
#[gtktest::test]
fn at_scale_two_a_tile_differs_from_the_repeat_node_only_at_its_seams() {
    let (tw, th) = (16, 16);
    let t = texture(tw, th);
    let rect = graphene::Rect::new(3.0, 5.0, 32.0, 32.0);
    assert_cached_route(tw, th, &rect);
    let (w, h) = (40, 40);
    let cached = render_at(w, h, 2, |s| tile_texture(s, &rect, &t, 1));
    let gsk = render_at(w, h, 2, |s| tile_texture_via_gsk(s, &rect, &t, 0.0));
    // Device rect: x 6..70, y 10..74. Coverage first, which needs no oracle.
    let covers =
        |buf: &[u8]| (10..74).all(|y| (6..70).all(|x| buf[((y * 80 + x) * 4 + 3) as usize] == 255));
    assert!(
        covers(&cached),
        "the cached route must paint the whole rect at scale 2"
    );
    if !covers(&gsk) {
        println!(
            "SKIPPED [tile seam contract vs GSK]: this GTK's repeat node leaves tiles \
             unpainted at device scale 2, so it is no oracle here (GTK {}.{}.{})",
            gtk::major_version(),
            gtk::minor_version(),
            gtk::micro_version()
        );
        return;
    }
    // Device-pixel seams: x at 2·(3 + 16k), y at 2·16k; the rect's own edges too.
    let near = |d: i32, first: i32, edge_lo: i32, edge_hi: i32| {
        (d - first)
            .rem_euclid(32)
            .min(32 - (d - first).rem_euclid(32))
            <= 1
            || (d - edge_lo).abs() <= 1
            || (d - edge_hi).abs() <= 1
    };
    let (dw, dh) = (w * 2, h * 2);
    let (mut worst_interior, mut compared) = (0, 0);
    for y in 0..dh {
        for x in 0..dw {
            if near(x, 6, 6, 70) || near(y, 0, 10, 74) {
                continue;
            }
            let i = ((y * dw + x) * 4) as usize;
            let diff = (0..4)
                .map(|c| cached[i + c].abs_diff(gsk[i + c]))
                .max()
                .unwrap();
            worst_interior = worst_interior.max(diff);
            compared += 1;
        }
    }
    assert!(
        compared > 4000,
        "the comparison covered the tiles, {compared} pixels"
    );
    assert!(
        worst_interior <= 1,
        "away from the seams the two routes must agree, worst {worst_interior}"
    );
}

/// **A single draw at device scale 2 matches GSK's texture node, edges included** — the
/// HiDPI half of `single_draws_match_the_gsk_texture_node`. The resampler reads half a
/// source pixel past the sprite's edge at scale 2; GSK pads there, and so must
/// `paint_texture`, or every sprite gains a translucent one-device-pixel fringe.
///
/// `paint_texture` is called with scale 1 on purpose: that forces the cached-surface
/// spelling, which is the one under test, onto a device-scale-2 surface. A HiDPI widget
/// routes single draws to the texture node today; this pins the spelling's own contract
/// for the day the route changes.
///
/// Mutation check (killed): `Extend::None` in `paint_texture` blends transparency into the
/// outermost device pixels and fails the edge assertion; dropping the `scale` fails
/// everything.
#[gtktest::test]
fn at_scale_two_a_single_draw_matches_the_texture_node_to_its_edges() {
    let t = texture(8, 6);
    for (dst, clip) in [
        (
            graphene::Rect::new(4.0, 5.0, 16.0, 12.0),
            graphene::Rect::new(0.0, 0.0, 40.0, 30.0),
        ),
        (
            graphene::Rect::new(4.5, 5.25, 13.0, 9.5),
            graphene::Rect::new(0.0, 0.0, 40.0, 30.0),
        ),
        (
            graphene::Rect::new(4.0, 5.0, 16.0, 12.0),
            graphene::Rect::new(10.0, 0.0, 30.0, 30.0),
        ),
    ] {
        let new = render_at(40, 30, 2, |s| super::paint_texture(s, &t, &dst, &clip, 1));
        let old = render_at(40, 30, 2, |s| gsk_paint(s, &t, &dst, &clip));
        let worst = worst_diff(&new, &old);
        assert!(worst <= 3, "{dst:?} clipped to {clip:?} differs by {worst}");
        // The device pixel just inside dst's left edge, mid-height: opaque, as GSK draws it.
        let (x, y) = (
            (dst.x().max(clip.x()) * 2.0).ceil() as usize,
            ((dst.y() + 4.0) * 2.0) as usize,
        );
        assert_eq!(
            new[(y * 80 + x) * 4 + 3],
            255,
            "{dst:?}: a fringe at the edge"
        );
    }
}

/// **At scale 1 each single-draw helper paints through ONE cairo node, sized to what it
/// can paint; at scale 2 it keeps GSK's texture node** (`spriteroute::single_route`).
///
/// The node type is the whole point of the route (a texture node converts inside GTK on
/// every draw), and without this test forcing `paint_texture` onto its `append_texture`
/// fallback left every other test green, since that fallback paints the same pixels. The
/// bounds pin the damage a cairo node reports on every re-snapshot (it cannot be diffed):
/// a corner scene inside a whole panel reports its own rect, not the panel's, and a
/// sprite wholly outside its clip produces no node at all.
///
/// Mutation check (killed): forcing the `append_texture` fallback fails all three scale-1
/// node types; a route that ignores the scale fails the scale-2 one; sizing the node to `clip` fails the corner scene's bounds; dropping the empty
/// intersection's early return emits a node for the clipped-away sprite.
#[gtktest::test]
fn single_draws_emit_one_cairo_node_sized_to_the_sprite() {
    use crate::animation::sprites::Frames;
    use gtk::gsk::RenderNodeType;
    let sprite = crate::sprite::SpriteRef::Compiled("sprites/copper-plate.png");
    let node_of = |paint: &dyn Fn(&gtk::Snapshot) -> bool| {
        let s = gtk::Snapshot::new();
        assert!(paint(&s), "the helper painted");
        s.to_node().expect("a node")
    };
    let box_rect = graphene::Rect::new(10.0, 12.0, 16.0, 16.0);
    let n = node_of(&|s| super::draw_sprite_into(s, &box_rect, &sprite, 1, Frames::still()));
    assert_eq!(n.node_type(), RenderNodeType::CairoNode, "draw_sprite_into");
    let band = graphene::Rect::new(20.0, 10.0, 300.0, 40.0);
    let n = node_of(&|s| super::draw_scene_into(s, &band, &sprite, 1, Frames::still()));
    assert_eq!(n.node_type(), RenderNodeType::CairoNode, "draw_scene_into");
    let panel = graphene::Rect::new(20.0, 10.0, 400.0, 300.0);
    let n = node_of(&|s| {
        super::draw_scene_corner(
            s,
            &panel,
            &sprite,
            crate::theme::SceneAnchor::BottomRight,
            1.0,
            1,
            Frames::still(),
        )
    });
    assert_eq!(
        n.node_type(),
        RenderNodeType::CairoNode,
        "draw_scene_corner"
    );
    // copper-plate is 24×24, in the panel's bottom-right corner.
    let b = n.bounds();
    assert_eq!(
        (b.x(), b.y(), b.width(), b.height()),
        (396.0, 286.0, 24.0, 24.0),
        "the node is the sprite's rect, not the panel's"
    );
    // Wholly outside its clip: nothing at all.
    let tex = Frames::still().scaled(&sprite, 8, 8).expect("resamples");
    let s = gtk::Snapshot::new();
    super::paint_texture(
        &s,
        &tex,
        &graphene::Rect::new(100.0, 100.0, 8.0, 8.0),
        &graphene::Rect::new(0.0, 0.0, 50.0, 50.0),
        1,
    );
    assert!(
        s.to_node().is_none(),
        "a sprite outside its clip emits no node"
    );
    // At HiDPI the same helper keeps GSK's diffable texture node (`single_route`).
    let n = node_of(&|s| super::draw_sprite_into(s, &box_rect, &sprite, 2, Frames::still()));
    assert_eq!(
        n.node_type(),
        RenderNodeType::TextureNode,
        "draw_sprite_into at scale 2"
    );
}

/// **Under a snapshot scale with a translation — a CSS `transform: scale()` — the cached
/// route paints where GSK's nodes do** (`tile_texture`'s docs, "Under a snapshot
/// transform"). GTK's `append_cairo` would otherwise draw at `S·(p + d)` while the node
/// sits at `S·p + d`.
///
/// Compared away from the tile seams and the rect's edges, where the two spellings
/// resample differently at scale 2 (the contract `at_scale_two_a_tile_differs…` pins).
///
/// Mutation check (killed): `append_sprite_cairo` returning GTK's context unchanged
/// shifts both helpers' paint by `d` and fails both comparisons.
#[gtktest::test]
fn under_a_snapshot_scale_the_cached_route_paints_where_gsk_does() {
    let t = texture(8, 8);
    let rect = graphene::Rect::new(0.0, 0.0, 16.0, 16.0);
    assert_cached_route(8, 8, &rect);
    let under = |paint: &dyn Fn(&gtk::Snapshot)| {
        render(48, 48, |s| {
            s.translate(&graphene::Point::new(5.0, 7.0));
            s.scale(2.0, 2.0);
            paint(s);
        })
    };
    // Device seams and edges: x at 5 + 16k, y at 7 + 16k.
    let near = |d: i32, o: i32| (d - o).rem_euclid(16).min(16 - (d - o).rem_euclid(16)) <= 1;
    let worst = |a: &[u8], b: &[u8]| {
        let mut worst = 0;
        for y in 0..48 {
            for x in 0..48 {
                if near(x, 5) || near(y, 7) {
                    continue;
                }
                let i = ((y * 48 + x) * 4) as usize;
                worst = (0..4)
                    .map(|c| a[i + c].abs_diff(b[i + c]))
                    .fold(worst, u8::max);
            }
        }
        worst
    };
    let tile = under(&|s| tile_texture(s, &rect, &t, 1));
    let tile_gsk = under(&|s| tile_texture_via_gsk(s, &rect, &t, 0.0));
    assert!(
        px(&tile, 48, 15, 15).2 == 255,
        "the tile painted inside its rect"
    );
    assert!(
        worst(&tile, &tile_gsk) <= 1,
        "tile misplaced under the transform"
    );
    let single = under(&|s| super::paint_texture(s, &t, &rect, &rect, 1));
    let single_gsk = under(&|s| gsk_paint(s, &t, &rect, &rect));
    assert!(
        worst(&single, &single_gsk) <= 3,
        "single draw misplaced under the transform"
    );
}

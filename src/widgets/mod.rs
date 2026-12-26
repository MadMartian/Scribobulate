//! Custom GTK4 widgets built for Scribobulate.
//!
//! This is the home for every hand-written `GtkWidget` subclass (and the plain
//! Rust façades that pair with them). Each widget lives in its own submodule
//! directory so its GObject glue, its pure decision/layout arithmetic (a
//! GTK-free, unit-tested `layout` module — see POLICY §coverage gate), and any
//! façade split across focused files rather than one monolith:
//!
//! - [`table`] — `ScribTableWidget`, the churn-free anchored Markdown-table
//!   widget (a `ConstantSize` widget with cached cell rects; see GTK4Rs/AP-23).
//! - [`tab`] — the `GtkNotebook`-free tab strip (`TabBar` + the `TabView`
//!   façade); kills the GTK4Rs/AP-60 crash class and adds per-tab close/context-menu.
//! - [`comment_entry`] — `CommentEntry`, the single annotation comment
//!   entry + Save pair shared by all three annotation surfaces, wiring every
//!   commit route once.
//! - [`floating_card`] — `FloatingCard`, the in-window card every transient
//!   anchored card (Annotate action, formatting bar, annotation comment) floats as,
//!   in place of a `GtkPopover` the window manager can leave behind.
//! - [`rule`] — `SpriteRule`, the horizontal rule when a theme tiles a sprite across
//!   it (TDD 18.31). Built only where the theme states one; the flat rule stays the
//!   stock `GtkSeparator` it has always been.
//! - [`motionpref`] — whether the desktop lets anything animate; a leaf, so a
//!   standalone test target can read it against a real `GtkSettings`.
//! - [`spotlight`] — `Spotlight`, the one-shot golden glow Focus Here plays over the
//!   span it moved to (TDD 9.41) and Go To Line over the whole line (TDD 9.20), floated over a
//!   pane's overlay.
//! - [`sprite_icon`] — `SpriteIcon`, a theme sprite drawn at a fixed square size (the
//!   disclosure indicator's sprite shape), so an animated one plays (TDD 27.9).
//! - [`spriteroute`] — which of two spellings paints a tiled sprite more cheaply, decided
//!   by measured cost (GTK-free).
//! - [`surfacecache`] — a texture's pixels as a cairo surface, converted once, so the
//!   theme-sprite helpers below can paint without GTK re-converting them every frame.
//! - [`textfield`] — the constructors every `GtkEntry`/`GtkSearchEntry` in the
//!   application comes from, so the two silent follow-ups a hand-built field owes
//!   (accessible name; macOS word navigation) cannot be forgotten one surface at a
//!   time.
//! - [`wrapbox`] — `ToolbarWrapBox`, a left-packed wrapping row: children keep
//!   their natural size and overflow onto a new row instead of being clipped or
//!   squeezed, with no shared column grid to misalign a later row against an
//!   earlier one's sizes (the toolbar's own use, `window::toolbar`).

use gtk::prelude::*;

pub(crate) mod comment_entry;
pub(crate) mod disclosure;
pub(crate) mod floating_card;
pub(crate) mod menuveil;
pub(crate) mod motionpref;
pub(crate) mod rule;
pub(crate) mod spotlight;
pub(crate) mod sprite_icon;
pub(crate) mod spriteroute;
pub(crate) mod surfacecache;
pub(crate) mod tab;
pub(crate) mod table;
pub(crate) mod textfield;
pub(crate) mod wrapbox;

/// How long after a popover closes before its surface may be released (unrealized or
/// unparented). It is measured against GTK's tooltip hover delay (`HOVER_TIMEOUT`, 500 ms
/// in gtktooltip.c at 4.6.9), plus slack, so a tooltip timeout armed by an enter into the
/// popover has fired while the surface still exists (GTK4Rs/AP-117). Waited by
/// `popoverrelease`, the toolbar menu's release (`window::toolbarmenu`), and the suite's
/// teardown (`testpump::destroy_after_tooltip_delay`).
pub(crate) const TOOLTIP_HOVER_DRAIN: std::time::Duration = std::time::Duration::from_millis(600);

/// Tile `tex` across `rect` at the texture's NATURAL size, with the grid anchored so the
/// pattern travels with the document.
///
/// **One spelling of one operation.** The `push_repeat` / `append_texture` / `pop`
/// sequence was copy-pasted three times (the heading band, the blockquote bar, the rule
/// widget) with two undeclared variations between them: the two `codeview` sites anchored
/// the tile grid at the rect while the rule widget anchored at the origin, and only the
/// rule widget guarded against a zero or negative dimension. `sdd/THEMING.md` already
/// described the rule widget as using "the same `push_repeat`/`append_texture` pair every
/// other sprite in this vocabulary is painted with" — a claim about a shared seam that
/// did not exist until now.
///
/// # The route: chosen per draw by measured cost
///
/// The app forces `GSK_RENDERER=cairo`, and that renderer's texture node converts the
/// texture's pixels (straight RGBA to premultiplied BGRA) on EVERY draw, with no cache,
/// while a repeat node re-renders its child into a fresh tile-sized surface each frame
/// (see [`surfacecache`] for the sourcing). There are two spellings, and neither is the
/// cheaper one everywhere ([`spriteroute`] carries the measurement):
///
/// - the **cached surface**: the texture's pixels are converted once into a
///   `cairo::ImageSurface` ([`surfacecache::cached_surface`]) and tiled by a
///   `SurfacePattern` with `Extend::Repeat` inside ONE cairo node, the pattern matrix
///   placing the tile origin at the anchor below. Nothing is converted per frame, but the
///   node replays a cairo recording, which costs about two composites of the rect;
/// - the **repeat node** (`tile_texture_via_gsk`, the spelling this function had before
///   the cache): one conversion of the tile per frame plus one composite of the rect.
///
/// So a large tile over a small rect (a 64² tile over a 1000×30 rule) takes the cached
/// surface, and a small tile repeated over a large rect (an 8² texture over a quote
/// panel) keeps the repeat node; [`spriteroute::tile_route`] draws the line, by device
/// `scale`, which is why the callers pass it. The repeat node is also the fallback when
/// the cache declines the texture (cairo out of memory, or a surface too large to keep).
///
/// The two are pixel-identical for whole-pixel rects at scale 1 (`spritetests` renders
/// both and compares), and equal in the interior and within a few levels on a fractional
/// rect's partially covered border. At device scale 2 they differ only on the device
/// pixel either side of each tile SEAM: the cached surface's REPEAT pattern resamples
/// across the seam into the neighbouring tile, which is continuous for a tile drawn to
/// repeat, while the repeat node upsamples each tile on its own with padded edges.
/// `spritetests` pins that as the contract. On GTK 4.22.5 (a GNOME 50 runtime, measured)
/// the repeat node itself, drawn onto a device-scale-2 cairo target, tiles at twice the
/// period and leaves every other tile transparent, so it cannot serve as that oracle
/// there; whether the app's own HiDPI frames hit the same path, where small tiles take
/// the repeat node, was not measured. Those claims are measured on GTK 4.6.9 only;
/// the 4.22 Cairo renderer was not re-run against either route (the macOS and Windows
/// seats check that), and an exact-equality oracle there could differ by resampling.
///
/// Everything below that talks about `push_repeat`, `child_bounds` and clips describes
/// the repeat-node spelling; the anchor it derived is what the pattern matrix reproduces.
///
/// # Under a snapshot transform (GTK 4.6.9 and 4.22.4)
///
/// `gtk_snapshot_append_cairo` (`gtksnapshot.c:1910-1911` at 4.6.9, `:2699-2700` at
/// 4.22.4) applies `cairo_scale(S)` and then `cairo_translate(d)` with `d` already in
/// scaled units, so under a snapshot scale with a translation — a CSS `transform:
/// scale()` on the widget, for one — its context draws at `S·(p + d)` while its node's
/// bounds are at `S·p + d`. [`append_sprite_cairo`] rebuilds the context's matrix from
/// the node's own bounds, so the cached route paints where GSK's nodes would under any
/// scale and translation, whichever order a GTK version applies them in.
///
/// # The anchor, and why it is not a parameter
///
/// The tile grid is anchored at `(rect.x(), N * tile_h)` — x from the rect, y at the
/// DOCUMENT-origin grid line at or above the rect — and every tiling site in the tree
/// wants that pair, so it is baked in rather than chosen per call. It replaced a
/// `TileOrigin` enum whose two answers were "the rect's own top-left" and `(0, 0)`; both
/// were wrong, in different ways, and the enum's own documentation asserted the opposite
/// of what each did.
///
/// **What the anchor actually means** (researcher-verified against GTK 4.6.9):
/// `gtk_snapshot_push_repeat` (`gtksnapshot.c:787-807`) `ensure_affine`-bakes the current
/// 2-D affine into *both* `bounds` and `child_bounds`, and the cairo repeat node
/// (`gskrendernodeimpl.c:3399-3432`) sets its source-surface matrix from
/// `-child_bounds.origin`. So `child_bounds` is simultaneously the sample window and the
/// phase anchor, absolute in that baked space: the phase at a point `P` is
/// `(P - child_origin) mod tile`. "Anchored relative to the decoration" is not a mode the
/// API offers — it is only what you get by choosing `child_origin == bounds.origin`.
///
/// **Why y must be the document's grid, not the rect's top.** Inside a `GtkTextView`'s
/// `snapshot_layer` the current transform is already `translate(-xoffset, -yoffset)`
/// (`gtktextview.c:5871-5873`), and a pure translate bakes into the rects rather than
/// wrapping a transform node — so a `y` congruent to `0` modulo `tile_h` bakes to
/// `-yoffset` modulo `tile_h`, putting plate row `yoffset % tile_h` at the top of the
/// viewport, a phase that travels with the text.
/// Anchoring at the rect cannot do this, because `codeview::geometry::span_card_y_extent`
/// returns `top = vtop` whenever a span begins above the visible range — the normal case
/// for anything taller than the pane. The anchor then *is* the viewport, and the pattern
/// is nailed to the screen while the text scrolls under it. MEASURED on the blockquote
/// bar before the fix: the bar column was pixel-identical (AE=0) across a 176px scroll —
/// 7.3 tile periods — while the text column at the same rows differed by over 22,000
/// pixels, absolute tile phase reading 6.34 in every frame. After: 6.34 / 19.34 / 8.34 /
/// 22.34 at scroll offsets 576 / 635 / 694 / 752, matching `(6.34 - Δscroll) mod 24`
/// exactly at all three steps.
///
/// **Why x must come from the rect.** The `(0, 0)` spelling samples the tile at
/// `rect.x() % tile_w`, slicing the sprite horizontally wherever a decoration does not
/// begin on a tile boundary — which a bar at the view's left margin generally does not.
/// The two halves are independent: fixing the scroll phase with `(0, 0)` trades a
/// vertical bug for a visible vertical seam down the bar's left edge. The rule widget's
/// rect is `(0, 0, w, h)`, so both spellings coincide there and its pixels are unchanged.
///
/// Grid alignment to each decoration's own top is deliberately NOT offered: it needs
/// `decoration_top % tile_h`, and for a viewport-clamped span that remainder is exactly
/// the off-screen unvalidated-iter read GTK4Rs/AP-22 bans. A grid line is a coordinate, not
/// an iter, so this anchor needs no such read.
///
/// **Why the anchor is the nearest grid line and not the literal `0`.** The phase half of
/// this anchor is GTK4Rs/AP-315, whose prescribed `child_origin = (rect.x(), 0.0)` is what
/// this tree shipped and what the ceiling below breaks; that entry does not yet carry the
/// ceiling, so nothing here cites it for one. Same grid — a
/// multiple of `tile_h` is congruent to `0`, so the phase is bit-identical — but the
/// literal `0` puts `child_bounds` an unbounded distance from `bounds`, and past
/// **32768 px of separation the Cairo renderer draws the repeat node as NOTHING**. The
/// decoration does not degrade to its flat sibling and emits no warning; it simply is
/// not there, on every tiled decoration at once, from one scroll position onward.
/// MEASURED (GTK 4.6.9, `GSK_RENDERER=cairo`, this tree): a bar at buffer y 32670 tiles,
/// the same bar at 32724 does not; `append_color`, `append_texture` and
/// `append_linear_gradient` at the same coordinates are all unaffected, so this is
/// specific to the repeat node. 32768 is `2^15` — the ceiling of pixman's 16.16
/// `pixman_fixed_t`, which the repeating source pattern's offset is converted to.
/// A rendered `sdd/TDD.md` is ~107,000 px tall at a 1000 px pane, so roughly two thirds
/// of it lost every sprite; the reported symptom was a blockquote plate that "stops
/// partway down the file", and the boundary moves with pane width and preview zoom
/// because those are what decide the buffer y of any given line.
///
/// The cairo route is exposed to the same ceiling in its own terms: the pattern matrix
/// carries `-anchor`, and a literal-`0` anchor under the `translate(0, -yoffset)` that
/// `snapshot_layer` leaves in force does not paint the right pixels at depth (MEASURED for
/// this route: `a_tile_far_down_the_document_still_paints_with_the_right_phase` passes
/// at 32 000 px and fails at 100 000 with the anchor at `0`, and passes at all of 32 000,
/// 100 000 and 3 000 000 px with the nearest grid line; that test's mutation note records
/// what the failure looked like). The nearest grid line keeps the composed offset a tile
/// or two wide.
///
/// `floor` and not `round`: the anchor must be at or ABOVE the rect, so the tile row the
/// rect's top samples is the one the grid actually places there.
///
/// Natural size, not stretched: 1:1 pixels need no filter (a whole-pixel pattern offset
/// samples exactly), and GSK 4.6's `append_texture` filters linearly with no choice (the
/// variant that takes one is 4.10, GTK4Rs/AP-114). Tiling also means one cached texture
/// per reference instead of one per decoration width, which a window resize would
/// otherwise mint by the hundred.
///
/// **The repeat covers more than the rect, and a clip cuts it back** (GTK4Rs/AP-380) — a
/// property of the GSK spelling, which grows the repeat to the next grid line below the
/// rect and clips to the rect (a clip alone is dropped when it contains the node's
/// bounds, so the repeat must be strictly larger). The cairo route has no repeat node to
/// stretch: its pattern is unbounded but the node paints only inside the bounds it was
/// made with, and `the_tiles_paint_the_rect_and_nothing_outside_it` asserts that on
/// pixels. That reasoning, and the test, cover 4.6.9; the 4.22 renderer's strip-fill was
/// not re-run against this route.
///
/// A zero or negative dimension — on either the rect or the texture — paints NOTHING
/// rather than asking GSK for a degenerate repeat node. Two of the three call sites had
/// no such guard; folding it in here is what makes the omission unrepresentable.
pub(crate) fn tile_texture(
    snapshot: &gtk::Snapshot,
    rect: &gtk::graphene::Rect,
    tex: &gtk::gdk::Texture,
    scale: i32,
) {
    use gtk::gdk::prelude::TextureExt;
    let (tw, th) = (tex.width(), tex.height());
    if rect.width() <= 0.0 || rect.height() <= 0.0 || tw <= 0 || th <= 0 {
        return;
    }
    // The DOCUMENT-origin grid line at or above the rect: congruent to 0 modulo the
    // tile height, so the phase is the document's, but never more than one tile from
    // `rect`. See "Why the anchor is the nearest grid line" above — the literal 0
    // silently paints nothing once the two are 32768 px apart.
    let anchor_y = (rect.y() / th as f32).floor() * th as f32;
    let route = spriteroute::tile_route(tw, th, rect.width(), rect.height(), scale);
    let Some(surface) = routed_surface(route, tex) else {
        tile_texture_via_gsk(snapshot, rect, tex, anchor_y);
        return;
    };
    // One cairo node over the rect: a SOURCE pattern repeated over the rect, its
    // matrix the translation that puts the tile origin at `(rect.x(), anchor_y)`. The
    // anchor is within one tile of the rect, so the pattern-to-device offset the pixman
    // 16.16 ceiling is about stays small whatever the document depth. No grown repeat
    // and no clip-containment dance: a cairo node paints only inside its bounds.
    let pattern = gtk::cairo::SurfacePattern::create(&surface);
    pattern.set_extend(gtk::cairo::Extend::Repeat);
    pattern.set_matrix(gtk::cairo::Matrix::new(
        1.0,
        0.0,
        0.0,
        1.0,
        -f64::from(rect.x()),
        -f64::from(anchor_y),
    ));
    // No explicit clip: the node paints only inside the bounds it was made with, so the
    // unbounded pattern cannot reach past the rect (measured, and tested).
    let cr = append_sprite_cairo(snapshot, rect);
    if cr.set_source(&pattern).is_ok() {
        // cairo latches a failure on the context, and a failed paint leaves the node
        // empty: there is nothing to recover and nothing else to draw instead.
        let _ = cr.paint();
    }
}

/// The texture's cached surface when `route` takes the cached spelling and the cache
/// admits it; `None` sends the caller to GSK's node, the one fallback for every reason.
fn routed_surface(
    route: spriteroute::Route,
    tex: &gtk::gdk::Texture,
) -> Option<gtk::cairo::ImageSurface> {
    match route {
        spriteroute::Route::CachedSurface => surfacecache::cached_surface(tex),
        spriteroute::Route::Gsk => None,
    }
}

/// `snapshot.append_cairo(bounds)`, with the context's matrix rebuilt so user space maps
/// onto the node exactly as the snapshot's transform maps `bounds` (see
/// [`tile_texture`]'s "Under a snapshot transform").
///
/// The node's real bounds are the recording surface's extents, `S·bounds.origin + d`,
/// and GTK leaves the scale `S` on the matrix; so `d` is recovered as the extents'
/// origin less `S·bounds.origin`, and the matrix set to `p → S·p + d` directly. A
/// non-affine transform reaches here as a unit scale (GTK wraps the node in a transform
/// node instead), and then this changes nothing.
fn append_sprite_cairo(
    snapshot: &gtk::Snapshot,
    bounds: &gtk::graphene::Rect,
) -> gtk::cairo::Context {
    let cr = snapshot.append_cairo(bounds);
    let m = cr.matrix();
    let extents = gtk::cairo::RecordingSurface::try_from(cr.target())
        .ok()
        .and_then(|r| r.extents());
    if let Some(e) = extents {
        cr.set_matrix(gtk::cairo::Matrix::new(
            m.xx(),
            0.0,
            0.0,
            m.yy(),
            e.x() - m.xx() * f64::from(bounds.x()),
            e.y() - m.yy() * f64::from(bounds.y()),
        ));
    }
    cr
}

/// The repeat-node spelling: `tile_texture`'s route for a tile small next to its rect
/// (`spriteroute`), its fallback when the cache declines a texture (too large to keep, or
/// cairo out of memory), and the pixel oracle the tests compare the cached route to.
fn tile_texture_via_gsk(
    snapshot: &gtk::Snapshot,
    rect: &gtk::graphene::Rect,
    tex: &gtk::gdk::Texture,
    anchor_y: f32,
) {
    use gtk::gdk::prelude::TextureExt;
    let (tw, th) = (tex.width() as f32, tex.height() as f32);
    let tile = gtk::graphene::Rect::new(rect.x(), anchor_y, tw, th);
    // Grown to the first grid line strictly below the rect's bottom, so the clip below
    // never contains it (GTK4Rs/AP-380).
    let below = ((rect.y() + rect.height()) / th).floor() * th + th;
    let repeat = gtk::graphene::Rect::new(rect.x(), anchor_y, rect.width(), below - anchor_y);
    snapshot.push_clip(rect);
    snapshot.push_repeat(&repeat, Some(&tile));
    snapshot.append_texture(tex, &tile);
    snapshot.pop();
    snapshot.pop();
}

/// Paint `tex` once, stretched to `dst` and clipped to `clip`.
///
/// Two spellings, chosen by device `scale` ([`spriteroute::single_route`], which carries
/// the measurement): GSK's texture node, which converts the texture inside GTK on every
/// draw but diffs as unchanged when neither it nor its bounds change, so an untouched
/// sprite outside a frame's damage is not redrawn at all; or a cairo node over the
/// texture's [`surfacecache`] surface, which converts nothing but cannot be diffed, so it
/// is redrawn on every re-snapshot of its widget. The cairo node draws a sprite two to four
/// times more cheaply at scale 1 and gains nothing at scale 2, so scale 1 takes it.
///
/// The cairo spelling mirrors
/// `gsk_texture_node_draw` (4.6.9): a pattern with `Extend::Pad`, scaled from the
/// texture's size to `dst`, filling exactly `dst`. PAD matters off the 1:1 case: at a
/// fractional `dst` or a device scale of 2 the resampler reads half a source pixel past
/// the edge, and PAD repeats the edge pixel there where `Extend::None` would blend in
/// transparency and fringe every sprite.
///
/// The node is sized to what can actually paint — `dst ∩ clip`, grown to whole pixels —
/// so it reports no more damage than the sprite (a scene corner inside a whole quote
/// panel used to report the panel), and an empty intersection paints nothing at all.
/// The geometry is [`spriteroute::single_plan`]'s; this only carries it out.
fn paint_texture(
    snapshot: &gtk::Snapshot,
    tex: &gtk::gdk::Texture,
    dst: &gtk::graphene::Rect,
    clip: &gtk::graphene::Rect,
    scale: i32,
) {
    use gtk::gdk::prelude::TextureExt;
    let Some(plan) = spriteroute::single_plan(dst, clip, tex.width(), tex.height()) else {
        return;
    };
    let Some(surface) = routed_surface(spriteroute::single_route(scale), tex) else {
        snapshot.push_clip(clip);
        snapshot.append_texture(tex, dst);
        snapshot.pop();
        return;
    };
    let cr = append_sprite_cairo(snapshot, &plan.node);
    if let Some(c) = plan.clip {
        cr.rectangle(
            f64::from(c.x()),
            f64::from(c.y()),
            f64::from(c.width()),
            f64::from(c.height()),
        );
        cr.clip();
    }
    let pattern = gtk::cairo::SurfacePattern::create(&surface);
    pattern.set_extend(gtk::cairo::Extend::Pad);
    let mut matrix = gtk::cairo::Matrix::identity();
    matrix.scale(plan.scale.0, plan.scale.1);
    matrix.translate(-plan.origin.0, -plan.origin.1);
    pattern.set_matrix(matrix);
    if cr.set_source(&pattern).is_ok() {
        cr.rectangle(
            f64::from(dst.x()),
            f64::from(dst.y()),
            f64::from(dst.width()),
            f64::from(dst.height()),
        );
        // As in `tile_texture`: a latched failure leaves the node empty, nothing to redo.
        let _ = cr.fill();
    }
}

/// Draw `sprite` ONCE into `rect`, fitted by HEIGHT and anchored to the right edge.
///
/// The third member of this vocabulary, beside [`tile_texture`] (a texture the
/// decoration is made OF) and [`draw_sprite_into`] (a picture resampled to fill a box
/// the layout chose). A **scene** is neither: it keeps its own aspect ratio, is drawn
/// once rather than repeated, and composites OVER whatever the band already painted.
///
/// **Right-anchored, and that is the whole design.** A heading band's width tracks the
/// content column and changes with the window; its height tracks the heading and does
/// not. So the right edge is the only part of the band whose position is stable
/// relative to its content, and the left is where the heading text sits. Anchoring left
/// would slide scenery under the text at every width; stretching to the width would
/// distort the scene as the window resized. Overflow therefore runs off the LEFT, where
/// a scene is expected to fade into the fill, and is clipped away.
///
/// Scaled by height with the width derived from the source's aspect, so the scene never
/// distorts, and resampled through `sprite::scaled` (cached per size, nearest-neighbour)
/// rather than handed to GSK at the wrong size — GSK 4.6's `append_texture` takes no
/// filter (GTK4Rs/AP-114), and letting it scale would also make the result depend on the
/// active renderer, which is the environment-dependence forcing `GSK_RENDERER=cairo`
/// exists to remove.
///
/// The clip is unconditional and costs nothing when it is unnecessary: `gtk_snapshot`
/// emits no clip node at all when the clip fully contains the child.
///
/// ⚠️ Sizes here are LOGICAL px, like every other sprite call site in this tree. On a
/// HiDPI surface `append_texture` bakes the scale factor into the node, so the
/// nearest-resampled texture is scaled a second time by GSK. That gap is not specific
/// to scenes — it applies to every `sprite::scaled` and `tile_texture` caller — and
/// fixing it belongs to one sweep of them all, not to this function.
///
/// `frames` supplies the pixels — an animated scene's current frame (TDD 27.9).
///
/// Painted by `paint_texture`: at device scale 1 through a cairo node over the
/// texture's cached surface, so a repaint converts no pixels ([`surfacecache`]); at
/// HiDPI through GSK's texture node ([`spriteroute::single_route`] has the measurement).
///
/// Returns `false` — painting nothing — when the rect is degenerate or the sprite will
/// not decode, this vocabulary's inert-by-default failure.
pub(crate) fn draw_scene_into(
    snapshot: &gtk::Snapshot,
    rect: &gtk::graphene::Rect,
    sprite: &crate::sprite::SpriteRef,
    scale: i32,
    frames: crate::animation::sprites::Frames<'_>,
) -> bool {
    let h = rect.height().round() as i32;
    if h <= 0 || rect.width() <= 0.0 {
        return false;
    }
    draw_scene(
        snapshot,
        rect,
        sprite,
        scale,
        frames,
        |nw, nh| {
            (
                ((f64::from(nw) * f64::from(h) / f64::from(nh)).round() as i32).max(1),
                h,
            )
        },
        |w, h| {
            gtk::graphene::Rect::new(
                rect.x() + rect.width() - w as f32,
                rect.y(),
                w as f32,
                h as f32,
            )
        },
    )
}

/// Draw `sprite` ONCE in one of `rect`'s CORNERS, at its natural size scaled by
/// `zoom`, clipped to `rect`.
///
/// The corner-anchored member of this vocabulary, beside [`draw_scene_into`] (fitted to
/// an edge) and [`tile_texture`] (repeated). Which corner is the caller's — a quote
/// panel's scene sits on its floor, a heading band's sparkles wherever the theme hangs
/// them — and the four are one arithmetic over [`SceneAnchor::fractions`] rather than
/// four functions, because the only thing that varies between them is a multiplier.
/// The distinction from the other two is not decoration: a
/// heading band's height is fixed by its heading, so a scene can be fitted to it, while
/// a quote panel's height is however long the quote is. Fitting to that would balloon
/// the scene on a long quotation. Drawn at a fixed size on the panel's floor instead, so
/// the panel reveals MORE of the scene as it grows rather than magnifying it — a short
/// quote shows the seabed, a long one brings what swims above it into view.
///
/// Scaled by `zoom` and not by the rect, because at a fixed size it is a themed pixel
/// metric like any other and must track the page's zoom or it shrinks to nothing as the
/// reader zooms in. Resampled through `sprite::scaled` (cached, nearest-neighbour) for
/// the reason every sprite here is: GSK 4.6's `append_texture` takes no filter
/// (GTK4Rs/AP-114), and letting it scale would make the result depend on the active
/// renderer — the environment-dependence `GSK_RENDERER=cairo` exists to remove.
///
/// ⚠️ The caller owns the decision that whichever edges its anchor hangs on are REAL.
/// Paint-path extents
/// in this project are viewport-clamped (GTK4Rs/AP-22 — never measure an off-screen,
/// unvalidated iter), so a rect whose bottom was clamped would anchor this to the
/// viewport and slide it as the reader scrolls, which is GTK4Rs/AP-315's shape. See
/// `codeview::quotes::draw_panel_scene`.
///
/// `frames` supplies the pixels — an animated scene's current frame (TDD 27.9).
///
/// Painted by `paint_texture`: at device scale 1 through a cairo node over the
/// texture's cached surface, so a repaint converts no pixels ([`surfacecache`]); at
/// HiDPI through GSK's texture node ([`spriteroute::single_route`] has the measurement).
///
/// Returns `false` — painting nothing — when the rect is degenerate or the sprite will
/// not resample.
pub(crate) fn draw_scene_corner(
    snapshot: &gtk::Snapshot,
    rect: &gtk::graphene::Rect,
    sprite: &crate::sprite::SpriteRef,
    anchor: crate::theme::SceneAnchor,
    zoom: f64,
    scale: i32,
    frames: crate::animation::sprites::Frames<'_>,
) -> bool {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return false;
    }
    draw_scene(
        snapshot,
        rect,
        sprite,
        scale,
        frames,
        |nw, nh| {
            (
                ((f64::from(nw) * zoom).round() as i32).max(1),
                ((f64::from(nh) * zoom).round() as i32).max(1),
            )
        },
        |w, h| {
            // Placement is `SceneAnchor::offset`'s, shared with the PDF sink so the two
            // cannot put one theme's scene in different corners.
            let (dx, dy) = anchor.offset(
                f64::from(rect.width() - w as f32),
                f64::from(rect.height() - h as f32),
            );
            gtk::graphene::Rect::new(
                rect.x() + dx as f32,
                rect.y() + dy as f32,
                w as f32,
                h as f32,
            )
        },
    )
}

/// The shared body of the two scene draws: `sprite`'s natural size → `size` (the draw
/// size from it) → the resampled frame at that size → `place` (where it lands) → painted
/// clipped to `rect`. `false`, painting nothing, when the sprite will not decode or
/// resample.
fn draw_scene(
    snapshot: &gtk::Snapshot,
    rect: &gtk::graphene::Rect,
    sprite: &crate::sprite::SpriteRef,
    scale: i32,
    frames: crate::animation::sprites::Frames<'_>,
    size: impl FnOnce(i32, i32) -> (i32, i32),
    place: impl FnOnce(i32, i32) -> gtk::graphene::Rect,
) -> bool {
    use gtk::gdk::prelude::TextureExt;
    let Some(natural) = crate::sprite::texture(sprite) else {
        return false;
    };
    let (nw, nh) = (natural.width(), natural.height());
    if nw <= 0 || nh <= 0 {
        return false;
    }
    let (w, h) = size(nw, nh);
    let Some(tex) = frames.scaled(sprite, w, h) else {
        return false;
    };
    paint_texture(snapshot, &tex, &place(w, h), rect, scale);
    true
}

/// Draw `sprite` filling `rect` exactly, resampled to that size with nearest-neighbour.
///
/// The twin of [`tile_texture`], and the other half of what "paint a themed sprite"
/// means in this project: a decoration whose size is decided by the LAYOUT (a marker
/// box, an annotation chip) resamples to fit, where one whose size is its own (a band,
/// a bar, a rule) tiles at natural size. Both sequences were open-coded per site, and
/// which of the two a decoration takes is a real decision that now has two named answers
/// instead of two idioms.
///
/// Resampled through `sprite::scaled` rather than handed to GSK at the wrong size: GSK
/// 4.6's `append_texture` filters linearly with no filter choice (the variant that takes
/// one is 4.10, above this project's floor and a link/runtime failure if reached —
/// GTK4Rs/AP-114), so pre-resampling with nearest-neighbour is the only way pixel art
/// stays crisp at any zoom. `sprite::scaled` caches per size and diagnoses its own
/// refusals.
///
/// `frames` supplies the pixels — an animated sprite's current frame (TDD 27.9).
///
/// Painted by `paint_texture`: at device scale 1 through a cairo node over the
/// texture's cached surface, so a repaint converts no pixels ([`surfacecache`]); at
/// HiDPI through GSK's texture node ([`spriteroute::single_route`] has the measurement).
///
/// Returns `false` — painting nothing — when the rect is degenerate or the sprite will
/// not resample, which is this vocabulary's inert-by-default failure: the caller then
/// draws whatever the decoration would have been without a sprite.
pub(crate) fn draw_sprite_into(
    snapshot: &gtk::Snapshot,
    rect: &gtk::graphene::Rect,
    sprite: &crate::sprite::SpriteRef,
    scale: i32,
    frames: crate::animation::sprites::Frames<'_>,
) -> bool {
    let w = rect.width().round() as i32;
    let h = rect.height().round() as i32;
    if w <= 0 || h <= 0 {
        return false;
    }
    let Some(tex) = frames.scaled(sprite, w, h) else {
        return false;
    };
    paint_texture(snapshot, &tex, rect, rect, scale);
    true
}

/// **Paint one band into `rect`** — the sprite → gradient → flat precedence, the
/// rounded clip, and the scene that composites over whichever of those painted.
///
/// The rect-level core of the band, sited here beside [`tile_texture`] and
/// [`draw_scene_into`] rather than in `codeview` because it now has a caller that is
/// not a text-view pass at all: a table's header row is a band drawn by an anchored
/// WIDGET (`widgets::table`), while a heading's and a disclosure summary's are drawn
/// by `snapshot_layer`. Everything above this line differs between those callers (what
/// is iterated, how the extent is measured, how the decoration is resolved); everything
/// below it is identical, and was already once maintained in two copies that diverged
/// (`codeview::bandpaint`'s own header records what that cost).
///
/// `scale` is the painting widget's device scale factor, which decides how a tiled
/// sprite is painted ([`tile_texture`]).
///
/// `radius` is a FINAL pixel radius — already scaled by zoom and clamped to the rect by
/// `decorplan::band_corner_radius`. It is taken rather than derived so this function
/// stays display-free arithmetic over a rect, and so a caller whose radius comes from a
/// different key (a table cell's, not a band's) is not forced through a heading's.
///
/// `frames` supplies the tile's and the scene's pixels — the current frame of an animated
/// one (TDD 27.9). A still sprite resolves through `sprite::texture`'s cache, so a caller
/// with many bands still decodes one texture for the whole document.
pub(crate) fn paint_band_into(
    snapshot: &gtk::Snapshot,
    rect: &gtk::graphene::Rect,
    decor: &crate::theme::Band<'_>,
    radius: f32,
    zoom: f64,
    scale: i32,
    frames: crate::animation::sprites::Frames<'_>,
) {
    use gtk::gsk;
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    if radius > 0.0 {
        snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(*rect, radius));
    }
    // The sprite first, then whatever the band would have been without it. A sprite
    // that will not decode therefore falls through to the gradient, then to the flat
    // fill — degrading rather than erasing the band, the same rule every other
    // decoration in this vocabulary follows. An explicit branch rather than painting
    // the fill under the tile: an opaque tile hides the difference and a transparent
    // one lets the colour bleed through (SCHEMA § Key naming).
    let tiled = decor.sprite.and_then(|r| frames.natural(r));
    match tiled {
        Some(tex) => tile_texture(snapshot, rect, &tex, scale),
        None => match decor.without_sprite() {
            Some(crate::theme::BandPaint::Gradient { from, to }) => snapshot
                .append_linear_gradient(
                    rect,
                    &gtk::graphene::Point::new(rect.x(), rect.y()),
                    &gtk::graphene::Point::new(rect.x(), rect.y() + rect.height()),
                    &[gsk::ColorStop::new(0.0, from), gsk::ColorStop::new(1.0, to)],
                ),
            Some(crate::theme::BandPaint::Flat(fill)) => snapshot.append_color(&fill, rect),
            None => {}
        },
    }
    // The SCENE rides on top of whichever of those painted, because it composites
    // rather than replaces (`theme::Band::scene`). Deliberately outside the match: a
    // theme may state a scene with a flat fill, with a gradient, with a tiled sprite, or
    // with nothing at all — "a scene alone is a band" for the same reason a sprite alone
    // is (`Band::is_present`), and each of those four combinations must paint it exactly
    // once.
    //
    // Inside the rounded clip pushed above, so a scene cannot square off the band's
    // corners — the failure a caller drawing it after the `pop` would ship.
    //
    // WHERE it hangs is the theme's (`SceneAnchor`), and the anchor decides the size
    // rule with it: an edge anchor fits the scene to the band's height, a corner anchor
    // draws it at its own size so a cluster keeps the spread the theme drew it with
    // instead of being rescaled by whatever height the heading happens to have.
    if let Some(scene) = decor.scene {
        match decor.scene_anchor {
            Some(corner) => draw_scene_corner(snapshot, rect, scene, corner, zoom, scale, frames),
            None => draw_scene_into(snapshot, rect, scene, scale, frames),
        };
    }
    if radius > 0.0 {
        snapshot.pop();
    }
}

/// Unparent every child of a custom `GtkWidget` subclass.
///
/// **Contract:** a custom widget that parents its children with `set_parent`
/// (rather than delegating to a layout manager / container that owns them) must
/// unparent every child in its `dispose`. GTK does **not** do this automatically
/// for custom widget subclasses; skipping it leaks the children and emits
/// finalize-time warnings. Call this once from `dispose`.
pub(crate) fn unparent_all_children(widget: &impl IsA<gtk::Widget>) {
    while let Some(child) = widget.first_child() {
        child.unparent();
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod spritetests;

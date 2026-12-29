//! The fold splice: changing one disclosure's rendered region in place, instead of
//! rebuilding the whole buffer.
//!
//! **Why this module exists.** Re-rendering a document in place discards every line's
//! height validation, which collapses the vadjustment's `upper` and clamps `value` to
//! zero; GTK then re-validates top-down over many idle passes before the reading
//! position can be restored. The reader sees the document drop to its top and glide
//! back. The landing position is exact — it is the journey that is visible — and the
//! same trajectory follows every in-place re-render, a zoom step included. A targeted
//! edit does not pay that cost: an insert mid-document on a validated view moves
//! `upper` and `value` by the edit's own height, with no collapse.
//!
//! **The shape, and the one claim it rests on.** A toggle re-walks the document into a
//! scratch buffer to rebuild every offset map, and splices only the toggled block's
//! region into the live buffer. That is correct precisely because a fold changes
//! exactly one contiguous region of the rendered text: everything before the block
//! renders identically under either fold state, and everything after it is identical
//! but shifted. [`tests`] proves that rather than assuming it — the assumption is the
//! route's only real risk, and a one-character divergence at a region boundary would
//! silently offset every map below the splice while every individual map still looked
//! well-formed.
//!
//! # The splice itself: [`splice`]
//!
//! Three moves, run in this order:
//!
//! 1. **PASS A** — a full walk into a SCRATCH buffer under the NEW fold state
//!    ([`super::build::build_render_products_with_theme`], unmodified). Its buffer is
//!    thrown away; every one of its maps is not — the scratch and live coordinate
//!    spaces agree everywhere once the splice below has run, so `PASS A`'s offsets are
//!    valid against the live buffer wholesale, with no translation.
//! 2. **The live delete** — [`crate::renderer::DisclosureExtent::volatile`] names the
//!    region a toggle changes; the caller's PRE-splice extent for `key` is deleted
//!    from the LIVE buffer. The newlines after it are the next block's separator, and
//!    their number can differ between the two fold states, so the difference (and only
//!    the difference) is removed here or written by the pass below: see
//!    [`SeparatorChange`].
//! 3. **PASS SEED+LIVE** ([`render_region`]) — a second renderer, writing at the
//!    deletion point in the LIVE buffer, seeded from a throwaway walk's state at the
//!    exact moment it reaches `key`'s region (`crate::renderer::RegionSeed`). No
//!    offset in the seed needs translating, for the same reason PASS A's maps do not:
//!    the two coordinate spaces coincide up to the region.
//!
//! The anchored children this produces are then merged with whatever survived the
//! delete (`TextChildAnchor::is_deleted()` — GTK's own delete unparents anything
//! inside the deleted range and touches nothing outside it, so this is exact, not a
//! guess), sorted by live position so a caller that pairs them positionally against
//! another PASS-A list (table cells against `cell_src_spans`) sees document order.
//!
//! # Wiring: [`install`]
//!
//! [`splice`] is the mechanism; [`install::splice_disclosure`] is the feature. It
//! captures the reader's place, runs the splice, installs the merged products into the
//! live view and its `RenderData`, and puts the reader back once GTK has stopped
//! moving the viewport. `preview::render`'s disclosure toggle calls it and falls back
//! to a full re-render whenever it answers `false`.

/// The half that turns [`splice`]'s outcome into what a reader sees: installing the
/// merged products, re-wiring the region's own controls, and holding the reading
/// position across the transition. Its own file because this one owns *producing* a
/// correct region write and that one owns *adopting* it, and because the two together
/// are past the file-size soft limit.
pub(super) mod install;
mod regionwriter;

use super::build::{Prepared, RenderProducts};
use crate::fold::FoldKey;
use crate::renderer::{frontmatter, DisclosureToggle};
use crate::span::BufferSpan;
use gtk::prelude::*;
use gtk::TextBuffer;
use regionwriter::{RegionWriter, Writing};

/// Everything a fold toggle produced, ready for a caller to install: PASS A's
/// wholesale maps (`products`, `.buf`/`.anchored`/… are the throwaway scratch
/// buffer's own — a caller wants `merged_anchored`/`region`, not those), the merged
/// anchor list (survivors + the region's fresh ones, in document order), and the
/// region's own widget outputs on their own (a caller that must NOT re-parent an
/// already-live survivor — see [`super::build::attach_anchored`] — hands it only
/// [`Self::region`], never [`Self::merged_anchored`]).
pub(super) struct SpliceOutcome {
    /// PASS A's output, already reduced to the half that is valid against the LIVE
    /// buffer — see [`ScratchProducts`]. Installed wholesale, the way `re_render`
    /// installs a full render's.
    pub(super) products: ScratchProducts,
    /// Every anchor now live in the buffer this splice was run against, in document
    /// order: the ones that survived the delete, plus [`Self::region`]'s.
    pub(super) merged_anchored: Vec<(gtk::TextChildAnchor, gtk::Widget)>,
    /// The region render's own outputs — ONLY the widgets a region render actually
    /// created, never a survivor. This is what a caller must hand to
    /// [`super::build::attach_anchored`] (which unconditionally parents every entry
    /// it is given) and what it must fold `DisclosureToggle`s from into the live
    /// `RenderData.disclosure_lines` alongside the surviving toggles.
    pub(super) region: RegionWidgets,
}

/// PASS A's output, reduced to the half that is valid against a DIFFERENT buffer.
///
/// A whole-document [`RenderProducts`] measures its maps against the buffer it filled
/// and OWNS every widget it created for it. PASS A's buffer is a scratch one that is
/// dropped the moment this value is built: the maps and the buffer-space decor
/// transfer to the live pane (the splice proves the two buffers hold the same
/// characters before installing them), and the widgets do not — they are children of
/// nothing, and installing one would put an unparented widget into a live view's
/// record.
///
/// **Why a separate type and not a comment.** The install used to destructure
/// `RenderProducts` and drop six fields by naming each `_`, so the only thing
/// separating the two halves was a reviewer noticing a missing underscore — and
/// adding a field produced a compile error whose obvious fix was another `_`. That is
/// the GEP-40 shape. The conversion below is the ONE place the split is decided,
/// and it is an exhaustive destructure, so a field added to `RenderProducts` must be
/// assigned a side there rather than silently inheriting one.
pub(super) struct ScratchProducts {
    /// Every buffer-keyed map, valid against any buffer whose text matches.
    pub(super) maps: crate::preview::build::RenderMaps,
    /// The buffer-space decorations, likewise. The widget half of
    /// [`crate::preview::build::ViewInstall`] is deliberately absent.
    pub(super) decor: crate::preview::build::InstallDecor,
    pub(super) markers: Vec<crate::codeview::MarkerData>,
    pub(super) cell_src_spans: Vec<std::ops::Range<usize>>,
}

impl From<RenderProducts> for ScratchProducts {
    fn from(products: RenderProducts) -> Self {
        let RenderProducts {
            // ── the scratch buffer's own, and everything parented in it ──
            buf: _,
            // PASS A's toggles belong to the scratch buffer; the region render's are
            // the live ones.
            disclosure_toggles: _,
            anchored: _,
            image_tints: _,
            // Outside the region the tags are already on the live buffer; inside it
            // `splice` re-applies them itself (`retag_region_highlights`) before this
            // conversion runs, so nothing downstream needs them.
            highlight_ranges: _,
            // ── valid against any buffer whose text matches ──
            maps,
            install,
            markers,
            cell_src_spans,
        } = products;
        Self {
            maps,
            decor: install.decor,
            markers,
            cell_src_spans,
        }
    }
}

/// The widget-bearing outputs of one region render ([`render_region`]) — a subset of
/// what a full [`Renderer`] produces, because a region render's non-widget maps
/// (offsets, spans) are never read: [`SpliceOutcome::products`] already carries the
/// whole document's, from PASS A, and those are what a caller installs.
#[derive(Default)]
pub(crate) struct RegionWidgets {
    pub(crate) anchored: Vec<(gtk::TextChildAnchor, gtk::Widget)>,
    pub(crate) image_tints: Vec<(gtk::TextChildAnchor, gtk::Widget)>,
    pub(crate) width_bounded: Vec<(gtk::Widget, i32)>,
    pub(crate) image_bounded: Vec<(gtk::Widget, i32, i32)>,
    pub(crate) tables: Vec<crate::widgets::table::ScribTableWidget>,
    pub(crate) disclosure_toggles: Vec<DisclosureToggle>,
}

/// The length of the run of newlines starting at `from`. `char_at` answers `None` past
/// the end of the text.
///
/// Display-free, so the boundary's edges are tested without rendering a document.
fn newline_run(from: i32, char_at: impl Fn(i32) -> Option<char>) -> i32 {
    let mut end = from;
    while char_at(end) == Some('\n') {
        end += 1;
    }
    end - from
}

/// The character of `buf` at `offset`, or `None` at its end.
fn char_at(buf: &TextBuffer, offset: i32) -> Option<char> {
    let iter = buf.iter_at_offset(offset);
    (!iter.is_end()).then(|| iter.char())
}

/// What a toggle does to the newlines BELOW its region.
///
/// They are the separator the next block writes before itself, so neither the toggled
/// block nor its region render can say how many there are. The number depends on what the
/// region ends with (a collapsed summary line already ends in one newline, a paragraph in
/// none) and on what comes next: a paragraph wants a full gap, a list's next item a single
/// newline, and the end of the document nothing, because no block is there to write one.
/// PASS A has rendered the whole document in the new fold state, so the number is READ
/// from its buffer and never worked out a second time here.
///
/// **Only the difference is touched, and it is taken from the region's side.** The run can
/// hold more than a separator: a code block that opens with blank lines starts with
/// newlines of its own, which carry its tags. Those are the last ones in the run and are
/// the same in both fold states, so changing the near end leaves them alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SeparatorChange {
    /// Newlines after the old region that go with it.
    remove: i32,
    /// Newlines to write after the new region.
    add: i32,
}

impl SeparatorChange {
    /// The change from a run of `old` newlines, in the live buffer, to one of `new`, in
    /// PASS A's.
    fn between(old: i32, new: i32) -> Self {
        Self {
            remove: (old - new).max(0),
            add: (new - old).max(0),
        }
    }
}

/// Why a [`splice`] produced no outcome — and, critically, whether the live buffer
/// was already mutated when it gave up.
///
/// The distinction is the whole point of this type. A caller's remedy for both is a
/// full re-render, but only one of them is OPTIONAL: after [`Self::Untouched`] the
/// pane still holds exactly what it held before, and after [`Self::RegionLost`] it is
/// missing the toggled block's whole rendered region while every map the view holds
/// still describes the longer buffer. A `bool` cannot say that, and this module's
/// contract used to assert the opposite in prose while the code returned success.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SpliceRefusal {
    /// Refused BEFORE the buffer was touched. The pane is untouched and internally
    /// consistent; a fallback re-render is the caller's choice, not an obligation.
    Untouched,
    /// The live delete ran and the region write did not, so the buffer is now short
    /// by the region's length while the installed maps are not. The caller MUST
    /// re-render the whole pane; leaving this state on screen desynchronises every
    /// offset below the splice (copy, find, outline, annotation placement).
    RegionLost,
}

/// Splice `key`'s fold toggle into the live `buf`, in place.
///
/// `old_anchored` and `old_extents` are the PRE-splice render's own — the live
/// widgets and the region `key` currently occupies, both read BEFORE this function
/// touches the buffer. `folds` already reflects the NEW state (the caller toggles it
/// before calling this).
///
/// [`SpliceRefusal::Untouched`] when `key` has no recorded extent in `old_extents`
/// (nothing was drawn for it last render — an ancestor was collapsed, or it was never
/// emitted), when its opening event wrote part of its body or its body leaves a
/// container open ([`crate::renderer::DisclosureExtent::spliceable`]), when the recorded extent is
/// not a range inside `buf`, or when PASS A's own walk does not draw it either — every
/// one of those decided BEFORE the delete at [`SpliceRefusal::Untouched`]'s promise.
///
/// [`SpliceRefusal::RegionLost`] when the region-seed walk fails AFTER that delete.
/// This is the one refusal that arrives with the buffer already mutated, and it is a
/// distinct variant rather than the same `None` precisely because the caller's
/// obligation differs: a full re-render is optional after the first and mandatory
/// after the second.
pub(super) fn splice(
    buf: &TextBuffer,
    view: Option<&crate::codeview::CodePreviewView>,
    old_anchored: &[(gtk::TextChildAnchor, gtk::Widget)],
    old_extents: &[crate::renderer::DisclosureExtent],
    prepared: &Prepared<'_>,
    key: FoldKey,
) -> Result<SpliceOutcome, SpliceRefusal> {
    let Some(old_extent) = old_extents.iter().find(|e| e.key == key) else {
        log::debug!(
            "preview::splice: refusing key {key:?} — the previous render recorded no extent \
             for it (an ancestor was collapsed, or it was never drawn); falling back to a \
             full re-render"
        );
        return Err(SpliceRefusal::Untouched);
    };
    // An UNSPACED disclosure's body is literal text inside its own opening raw-HTML
    // event, and an image or a nested block can stand there too. A region walk seeded
    // BELOW that event can never write any of them — so the splice would delete the body
    // and put less back. Refused here, before the buffer is touched, and the caller's
    // full re-render renders it correctly.
    if !old_extent.spliceable {
        log::debug!(
            "preview::splice: refusing key {key:?} — a region render cannot reproduce its \
             body (written by its opening raw-HTML block, or leaving a quote, list or item \
             open); falling back to a full re-render"
        );
        return Err(SpliceRefusal::Untouched);
    }
    let old_volatile = old_extent.volatile;
    // The deletion range comes from a PREVIOUS render's extents, and `iter_at_offset`
    // clamps silently — so an offset past the buffer's end would delete to the end of
    // the document and report success. Refused here, before the buffer is touched.
    if old_volatile.start > old_volatile.end || old_volatile.end > buf.char_count() {
        log::error!(
            "preview::splice: refusing key {key:?} — its recorded extent {}..{} is not a \
             range inside a buffer of {} characters; falling back to a full re-render",
            old_volatile.start,
            old_volatile.end,
            buf.char_count()
        );
        return Err(SpliceRefusal::Untouched);
    }

    // PASS A — see module docs. Driven from the SAME `Prepared` as the region walk
    // below, so the "scratch text equals the spliced live text" premise this whole
    // route rests on cannot be broken by the two passes preparing the document
    // differently.
    let products = crate::preview::build::build_products_scratch(prepared);
    let Some(new_extent) = products
        .maps
        .disclosure_extents
        .iter()
        .find(|e| e.key == key)
    else {
        // The doc comment has always promised this one is logged, and it was not.
        // `error` rather than `debug`: PASS A parses the same string with the same
        // options as the walk that produced `old_extents`, so the two disagreeing is a
        // defect somewhere, not a condition the document can produce.
        log::error!(
            "preview::splice: refusing key {key:?} — PASS A's own walk drew no extent for \
             it, though it parsed the same source with the same options as the walk that \
             did; falling back to a full re-render"
        );
        return Err(SpliceRefusal::Untouched);
    };
    let target_collapsed = new_extent.body.is_empty();

    // The live delete, and whatever part of the separator below it the new fold state
    // does not have. The boundary is `SeparatorChange`'s arithmetic, and its being wrong
    // is silent: one character out leaves the buffer longer or shorter than PASS A's map
    // describes, and every offset below the splice inherits that.
    let separator = SeparatorChange::between(
        newline_run(old_volatile.end, |offset| char_at(buf, offset)),
        newline_run(new_extent.volatile.end, |offset| {
            char_at(&products.buf, offset)
        }),
    );
    let mut del_start = buf.iter_at_offset(old_volatile.start);
    let mut del_end = buf.iter_at_offset(old_volatile.end + separator.remove);
    buf.delete(&mut del_start, &mut del_end);
    let after_delete = buf.char_count();

    // PASS SEED+LIVE. The FIRST refusal that can arrive after the buffer has been
    // mutated — see `SpliceRefusal::RegionLost`.
    let Some(region) = render_region(
        buf,
        view,
        prepared,
        key,
        old_volatile.start,
        target_collapsed,
        separator.add,
    ) else {
        return Err(SpliceRefusal::RegionLost);
    };

    // The region's characters were just inserted, and a region render is a walk with
    // nothing after it — the full render tags annotation highlights AFTER its walk
    // (`build::apply_highlight_tags`), so the region arrives untagged. PASS A's ranges
    // are valid against this buffer (module docs), so the region takes its share of
    // them here. Scoped to the region: everything outside it is unchanged text under
    // unchanged annotations and already carries the right tags.
    let region_written = BufferSpan::new(
        old_volatile.start,
        old_volatile.start + (buf.char_count() - after_delete),
    );
    // Exactly PASS A's runs inside the region, whatever the insertion point carried.
    super::build::retag_claims(buf, &products.highlight_ranges, region_written);

    // Merge: survivors (GTK's own delete already unparented anything strictly
    // inside the deleted range and touched nothing outside it, so this is exact)
    // plus the region's fresh anchors, ordered by live position.
    let mut merged: Vec<(gtk::TextChildAnchor, gtk::Widget)> = old_anchored
        .iter()
        .filter(|(anchor, _)| !anchor.is_deleted())
        .cloned()
        .collect();
    merged.extend(region.anchored.iter().cloned());
    merged.sort_by_key(|(anchor, _)| buf.iter_at_child_anchor(anchor).offset());

    // Build-time drift guard (debug only), the same shape and the same near-total
    // oracle `build_products` runs on every full render (`preview::build`): assert
    // PASS A's source map — a map built for the SCRATCH buffer — still matches the
    // buffer this splice just mutated. A one-character error anywhere in the
    // splice (a wrong deletion boundary, a mis-seeded region render) leaves every
    // individual map internally well-formed and only THIS check catches it.
    #[cfg(debug_assertions)]
    {
        let slice = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
        let chars: Vec<char> = slice.chars().collect();
        crate::sourcemap::debug_verify(
            &products.maps.sourcemap,
            &products.maps.md_owned,
            &chars,
            Some(buf),
        );
    }

    // ...and the release-safe half of the same question, because the check above is the
    // splice's ONLY correctness oracle and `debug_assertions` compiles it out of exactly
    // the builds users run. PASS A rendered the whole document under the new fold state,
    // so its char count is what this buffer must now hold; a disagreement means the
    // delete boundary or the region write was wrong by that many characters, and the maps
    // about to be installed describe a buffer that does not exist.
    //
    // O(1) against `debug_verify`'s whole-document walk — which is the entire reason a
    // release build can carry it. It is a strictly weaker oracle (it cannot see a
    // same-length error) and is not a replacement for the walk above; it catches the
    // class that actually arises here, which is a length error.
    //
    // Reported as `RegionLost`: the buffer HAS been mutated and is now inconsistent, so
    // the caller's obligation is the same as a failed region write — re-render whole.
    let expected = products.maps.sourcemap.char_count();
    if buf.char_count() != expected {
        log::error!(
            "preview::splice: after splicing key {key:?} the buffer holds {} characters \
             but PASS A's map describes {expected}; the maps would be installed against a \
             buffer that does not exist, so the pane must be re-rendered whole",
            buf.char_count()
        );
        return Err(SpliceRefusal::RegionLost);
    }

    Ok(SpliceOutcome {
        products: products.into(),
        merged_anchored: merged,
        region,
    })
}

/// The non-empty intersections of `ranges` with `region`, in order.
pub(super) fn clip_to_region(
    ranges: &[BufferSpan],
    region: BufferSpan,
) -> impl Iterator<Item = BufferSpan> + '_ {
    ranges.iter().filter_map(move |span| {
        let clipped = BufferSpan::new(span.start.max(region.start), span.end.min(region.end));
        (clipped.start < clipped.end).then_some(clipped)
    })
}

/// PASS SEED+LIVE: capture the inter-block state a full render under `folds` would
/// have at `key`'s region, then write that region into `buf` at `at_offset`, followed by
/// `separator_newlines` newlines ([`SeparatorChange::add`]).
///
/// Reparses `md` from the top rather than reusing PASS A's own walk, which costs a
/// second walk up to the region — accepted CPU, not a correctness risk (module
/// docs: "Its cost is CPU, not correctness"). The seed-capturing renderer writes
/// into its OWN throwaway scratch buffer and is discarded once it has yielded a
/// [`crate::renderer::RegionSeed`]; only the LIVE renderer this constructs from that
/// seed ever touches `buf`.
fn render_region(
    buf: &TextBuffer,
    view: Option<&crate::codeview::CodePreviewView>,
    prepared: &Prepared<'_>,
    key: FoldKey,
    at_offset: i32,
    target_collapsed: bool,
    separator_newlines: i32,
) -> Option<RegionWidgets> {
    let cleaned = prepared.cleaned();

    // The seed-capture walk (see this function's doc comment). Its buffer gets the
    // same tag table any fresh render would — a body event applies tags as it writes,
    // and an untagged buffer answers every `apply_tag_by_name` with a `Gtk-WARNING`
    // rather than a state difference, but there is no reason to pay the noise.
    let seed_buf = TextBuffer::new(None::<&gtk::TextTagTable>);
    prepared.setup_tags(&seed_buf);
    let mut seed_r = prepared.renderer(seed_buf);

    // The finished region, set by whichever of the two terminations the walk reaches.
    // A `RegionWriter` is consumed by `finish()`, so this cannot hold a region that was
    // never closed — and the `None` below is the one case where PASS A and this walk
    // disagreed, which the caller must treat as a lost region.
    let mut finished: Option<RegionWidgets> = None;
    let mut live: Option<RegionWriter<Writing>> = None;
    // The same seam and the same mode as `preview::build`'s full render: a region
    // render that saw a different document than PASS A would write the wrong bytes
    // back, and front matter's own disclosure is one a reader can toggle.
    for (ev, src) in frontmatter::events(cleaned, frontmatter::Show::AsDisclosure) {
        match live.take() {
            None => {
                // `event_src` must be set before EVERY `process` call — a
                // disclosure's own identity (`DisclosureFrame::key`, minted from
                // `event_src.start` when its opening `<details>` is scanned) is
                // read from it, and `build_products`' own loop sets it the same
                // way for the same reason.
                seed_r.event_src = src.clone();
                seed_r.process(ev);
                if let Some(seed) = seed_r.capture_region_seed(key) {
                    // The whole ordering constraint — the view and the seed before the
                    // offset, the offset before any content, `finish_region` exactly
                    // once at the end — is held by `RegionWriter`'s two states rather
                    // than by the order of the lines below.
                    let r = RegionWriter::begin(prepared, buf, view, seed)
                        .write_at(at_offset)
                        .summary_tail(target_collapsed);
                    if target_collapsed {
                        // A collapsed target has no body events to process at all
                        // — `Renderer::process`'s own suppression would swallow
                        // them if it did.
                        finished = Some(r.finish(separator_newlines));
                        break;
                    }
                    live = Some(r);
                }
            }
            Some(mut r) => {
                r.process(ev, src);
                if !r.is_open(key) {
                    // The event just processed closed `key`'s own frame — the
                    // region ends here. Everything after this belongs to content
                    // already sitting in the live buffer, untouched; a region
                    // render must never reach past its own block.
                    finished = Some(r.finish(separator_newlines));
                    break;
                }
                live = Some(r);
            }
        }
    }
    let Some(region) = finished else {
        // NOT a silent substitution. The caller has ALREADY deleted the region from
        // the live buffer, so writing nothing here would leave the reader's page short
        // by a whole block while every installed map still described the longer
        // buffer. Refuse, and let `splice` report `SpliceRefusal::RegionLost`.
        //
        // Two shapes reach here and both are the same disagreement: the walk never
        // reached `key`'s region at all, or it reached it and the block never closed.
        // A spliceable block is a CLOSED one by construction (`splice` refuses the
        // others before touching the buffer), so neither is reachable while the two
        // walks parse the same string with the same options.
        log::error!(
            "preview::splice: PASS A drew a disclosure_extent for source byte {} but the \
             region-seed walk never produced a finished region for it — the two walks parsed \
             the same string with the same options, so this should be unreachable; the region \
             is LOST and the pane must be re-rendered whole",
            key.source_offset()
        );
        return None;
    };
    Some(region)
}

/// Display-free tests for the delete boundary. Plain `#[cfg(test)]`, not the
/// `gtk-integration-tests` gate the sibling modules carry — that is the point of having
/// extracted it, and it is what puts the rule inside the coverage gate.
#[cfg(test)]
mod boundary_tests {
    use super::{newline_run, SeparatorChange};

    /// The reader: a buffer's characters, answering `None` past the end exactly as
    /// `TextIter::is_end` does.
    fn chars_of(text: &str) -> impl Fn(i32) -> Option<char> + '_ {
        let chars: Vec<char> = text.chars().collect();
        move |offset: i32| {
            usize::try_from(offset)
                .ok()
                .and_then(|i| chars.get(i))
                .copied()
        }
    }

    #[test]
    fn highlights_are_clipped_to_the_region_and_empty_overlaps_dropped() {
        use super::{clip_to_region, BufferSpan};
        let ranges = [
            BufferSpan::new(0, 5),   // wholly before
            BufferSpan::new(8, 12),  // straddles the start
            BufferSpan::new(14, 16), // wholly inside
            BufferSpan::new(18, 25), // straddles the end
            BufferSpan::new(20, 20), // touches the end, empty
            BufferSpan::new(30, 40), // wholly after
        ];
        let clipped: Vec<_> = clip_to_region(&ranges, BufferSpan::new(10, 20)).collect();
        assert_eq!(
            clipped,
            vec![
                BufferSpan::new(10, 12),
                BufferSpan::new(14, 16),
                BufferSpan::new(18, 20),
            ]
        );
    }

    #[test]
    fn a_newline_run_is_counted_whole_and_only_where_it_starts() {
        for (text, from, run) in [
            ("abc\ndef", 3, 1),
            ("abc\n\n\ndef", 3, 3),
            ("abcdef", 3, 0),
            // A run, and no run, that reach the end of the buffer.
            ("abc\n\n", 3, 2),
            ("abc", 3, 0),
            // A newline further on belongs to whatever follows.
            ("abcx\n", 3, 0),
        ] {
            assert_eq!(newline_run(from, chars_of(text)), run, "{text:?}");
        }
    }

    #[test]
    fn only_the_difference_between_two_separators_is_touched() {
        for (old, new, remove, add) in [
            // Expanding above a paragraph, and collapsing again.
            (1, 2, 0, 1),
            (2, 1, 1, 0),
            // Nothing follows: neither state has a separator.
            (0, 0, 0, 0),
            // A code block's own two leading newlines stay where they are.
            (3, 4, 0, 1),
            (4, 3, 1, 0),
        ] {
            assert_eq!(
                SeparatorChange::between(old, new),
                SeparatorChange { remove, add },
                "{old} newlines becoming {new}"
            );
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod tests;

/// The MEASUREMENT of what this module buys — a presented pane, a reader parked well
/// down a tall document, and the vadjustment sampled across a toggle by both routes.
/// Separate from [`tests`] because it is a different shape (a live window and the
/// excursion's trough, not buffer text) and because that file was already at the
/// file-size soft limit.
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod excursion;

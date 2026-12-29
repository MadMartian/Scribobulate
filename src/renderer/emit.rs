//! Buffer-emission helpers and trivial accessors on [`Renderer`]: the low-level
//! `insert`/`newline`/`block_sep` primitives, the per-line blockquote tagging, and
//! the syntect-highlighted code-block emitter. Called by the event handlers in
//! [`super::events`] / [`super::start`] / [`super::end`].

use super::blockquote::logical_line_ranges;
use super::{syntect, Renderer};
use crate::tags::TagName;
use gtk::prelude::*;
use gtk::TextTag;
use syntect::easy::HighlightLines;

/// The buffer tag each heading slot renders with, indexed by
/// [`crate::theme::heading_slot`].
///
/// A table rather than a `match`, so the fold is not restated here: a `match` over
/// `HeadingLevel` has to name the h5/h6 collapse itself, which is how this became one
/// of five hand-rolled copies of one rule.
const HEADING_TAGS: [TagName; crate::theme::HEADING_LEVELS] = [
    TagName::H1,
    TagName::H2,
    TagName::H3,
    TagName::H4,
    TagName::H5,
];

/// The tag a heading of `level` renders with — [`HEADING_TAGS`] at the level's slot.
pub(super) fn heading_tag(level: pulldown_cmark::HeadingLevel) -> TagName {
    // Indexed by `theme::heading_slot`, the one definition of the h6→h5 fold, rather
    // than re-deriving it here (TDD 2.1a).
    HEADING_TAGS[crate::theme::heading_slot(level as u8)]
}

/// Whether `iter`'s line has already been given a list-item content margin — i.e. it
/// carries any tag from the `li-*` family. Used to keep the "exactly one `li-*` tag per
/// line" invariant that the ACCUMULATIVE margins depend on (see
/// [`Renderer::apply_list_item_per_line`]). Membership is resolved through
/// [`TagName::is_list_item`], the single owner of the `li-*` family.
fn is_list_tagged(iter: &gtk::TextIter) -> bool {
    iter.tags()
        .iter()
        .any(|t| t.name().is_some_and(|n| TagName::is_list_item(&n)))
}

/// The tag a cluster's cover face rides ([`Renderer::cover_marks`]).
///
/// Outside [`TagName`], like the `fg-*` syntect tags, and for a reason of its own: it is
/// created only on a platform that names a cover face, and only once a cluster needs
/// one, so the tag vocabulary TDD 18.2 holds byte-identical gains nothing on any other
/// platform or in any document without such a cluster.
pub(crate) const MARK_COVER_TAG: &str = "mark-cover";

/// The family the highest-priority tag at `iter` names, other than the cover's own —
/// the face a run is set in there, where a tag decides it (`tags.rs`'s code and heading
/// tags). Tags come back in ascending priority.
fn run_family(iter: &gtk::TextIter) -> Option<String> {
    iter.tags()
        .iter()
        .rev()
        .filter(|t| t.name().as_deref() != Some(MARK_COVER_TAG))
        .find(|t| t.is_family_set())
        .and_then(|t| t.family())
        .map(|family| family.to_string())
}

#[cfg(test)]
thread_local! {
    /// Test-only: how many lines [`Renderer::apply_tag_per_line`] has tagged.
    pub(crate) static TAGGED_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Test-only: how many times [`Renderer::cover_marks`] read the buffer. Each read
    /// walks a long line from its start, so a paragraph must not take one per piece.
    pub(crate) static COVER_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
impl Renderer {
    /// The SINGLE sink through which every **fixed** [`TagName`] is applied to the
    /// buffer (harvest N6). The name is resolved from the enum, never a string
    /// literal, so it can neither drift from nor typo against what `tags.rs`
    /// registered. The dynamic `fg-{rrggbb}` syntect colour tags are not fixed and
    /// keep their own `apply_tag_by_name` path in [`Self::insert_code_block`].
    pub(super) fn apply(&self, tag: TagName, si: &gtk::TextIter, ei: &gtk::TextIter) {
        // The ONE sanctioned fixed-tag `apply_tag_by_name` (clippy.toml bans the rest,
        // N6): the name is `TagName`-derived, so it cannot typo or drift from `tags.rs`.
        #[expect(clippy::disallowed_methods)]
        self.buf().apply_tag_by_name(tag.name(), si, ei);
    }

    pub(super) fn in_table_cell(&self) -> bool {
        self.table.as_ref().is_some_and(|t| t.in_cell)
    }

    /// The family a table cell's prose is drawn in: a header cell takes the theme's
    /// heading face where it states one (the header rule in `preview::css`), every other
    /// cell the page's.
    pub(super) fn cell_family(&self) -> Option<String> {
        let in_head = self.table.as_ref().is_some_and(|t| t.in_head);
        // A theme's stack carries the script fallback after it, as the page's does in the
        // preview's CSS (TDD 25.18a); the desktop's own face needs none.
        match (&self.theme.heading_font, &self.theme.font_family) {
            (Some(stack), _) if in_head => Some(stack.with_script_fallback().pango_family()),
            (_, Some(stack)) => Some(stack.with_script_fallback().pango_family()),
            _ => crate::pangospan::page_family(&self.theme),
        }
    }

    /// What is drawn behind a run of text here.
    pub(super) fn run_surface(&self) -> crate::palette::CodeRunSurface {
        crate::palette::surface_at(
            &self.theme,
            self.heading.map(|l| crate::theme::heading_slot(l as u8)),
            self.inter.blockquote_depth,
        )
    }

    /// The innermost quote the walk is inside, clamped exactly as the tag families are.
    pub(super) fn quote_place(&self) -> crate::span::QuotePlace {
        let clamped = |n: usize, max: u8| n.min(usize::from(max)) as u8;
        let lists = self.inter.blockquote_starts.last().map_or(0, |q| q.lists);
        crate::span::QuotePlace {
            depth: clamped(self.inter.blockquote_depth, crate::tags::MAX_QUOTE_DEPTH),
            lists: clamped(lists, crate::tags::MAX_LIST_DEPTH),
        }
    }

    /// The left inset (px, at this render's zoom) an anchored block child inherits from
    /// its enclosing list items and/or blockquote — the SAME left-margin the `li-{depth}`
    /// and `blockquote` tags apply in `tags.rs`, expressed relative to the view's content
    /// edge. The preview view bounds every anchored child (table/rule) to `content − 1`
    /// as if it started at that edge; a child nested in a list/quote actually starts this
    /// far right, so the bound must subtract it or the child overflows the viewport by
    /// exactly this many px → spurious Automatic h-scrollbar → GTK4Rs/AP-22/23 churn/blank
    /// (GTK4Rs/AP-23a). It is the TOTAL horizontal margin the block steals from the
    /// column, because the bound is `content − inset` against the FULL column width:
    /// - a **list** adds only a `left_margin` (`tags.rs` `li-{depth}` sets no right
    ///   margin), accumulating per level → `depth * list_step`;
    /// - a **blockquote** sets BOTH a left AND a right margin (`view_lm + depth*(bar+gap)`
    ///   and `view_rm + depth*(bar+gap)`, `tags.rs`), so it narrows the usable column on
    ///   BOTH sides → `2 * depth * (bar+gap)`. **It IS multiplied by depth**, and was not
    ///   until nested quotes gained their own indent (TDD 2.11b): this clause used to read
    ///   "it applies ONE tag regardless of nesting depth", which was true while every level
    ///   shared one margin and became silently wrong the moment they stopped. A stale inset
    ///   here does not fail loudly — it under-reserves, so an anchored child inside a
    ///   nested quote overflows by exactly the levels this forgot (GTK4Rs/AP-23a).
    ///
    /// Zero at top level, so callers can apply it unconditionally.
    pub(super) fn block_inset(&self) -> i32 {
        let theme = crate::theme::active();
        let m = &theme.metrics;
        // BOTH terms come from `tags::spec`, which is the single supplier of how far a
        // block's tag pushes its text — including WHERE each term rounds. That is the
        // whole fix: this used to sum the raw metrics and scale the total once, which is
        // a different number from what the tags apply (`px` rounds, so `px(a + b)` is not
        // `px(a) + px(b)` and `n * px(a)` is not `px(n * a)`), leaving the inset up to a
        // pixel short per level. One pixel is enough — the Automatic h-scrollbar appears
        // on `upper > page_size`, at any magnitude — so the child overflowed the viewport
        // and re-armed the GTK4Rs/AP-22/23 churn (GTK4Rs/AP-139, through the rounding rather
        // than through the indent).
        //
        // A list adds only a LEFT margin; a blockquote sets BOTH, so it costs twice.
        let list = crate::tags::list_indent_px(self.inter.lists.len() as i32, self.zoom, m);
        // Clamped exactly as the tag family is, so the inset can never claim more
        // margin than `bq-{depth}` actually applies on a pathologically nested document.
        let quote_depth = self
            .inter
            .blockquote_depth
            .min(usize::from(crate::tags::MAX_QUOTE_DEPTH)) as i32;
        list + 2 * crate::tags::quote_indent_px(quote_depth, self.zoom, m)
    }

    /// The buffer char offset this render will write at next — [`Renderer::tip`]'s
    /// offset, and therefore the region's cursor rather than the buffer's end once
    /// [`Renderer::write_at`] has pointed the render somewhere.
    ///
    /// `pub(crate)` rather than `pub(super)` because `preview::build` must record each
    /// event's buffer range from the same definition the renderer writes by. It read
    /// `buf.char_count()` — the whole buffer's length — which is the same number only
    /// while every render appends. A region render would have recorded every map entry
    /// at the document's end instead of at the splice.
    ///
    /// A run [`Renderer::insert`] is still gathering counts as written: the answer is
    /// where the run ends, which is what the buffer will say once it is (the renderer's
    /// `pending` module).
    pub(crate) fn end_offset(&self) -> i32 {
        match self.pending_end() {
            Some(end) => end,
            None => self.tip().offset(),
        }
    }

    /// Set each cluster in `[from, to)` whose combining marks its run's face lacks in the
    /// face that keeps them on its letter, and lift that face from any cluster whose run's
    /// face now has them (`pangospan::mark_cover`, the decision every surface shares).
    ///
    /// The run's face at a cluster is the family of the highest-priority tag there that
    /// names one — a code tag, a heading's face — else the page's. Re-run wherever a tag
    /// naming a family lands on text already inserted (inline code, a code block), so the
    /// decision is always taken against the face the cluster is finally drawn in.
    ///
    /// Inert off Windows: the platform names no face, so this returns before reading the
    /// buffer and no tag is ever created.
    pub(crate) fn cover_marks(&self, from: i32, to: i32) {
        if crate::platform::mark_fallback_family().is_none() || to <= from {
            return;
        }
        #[cfg(test)]
        COVER_READS.with(|reads| reads.set(reads.get() + 1));
        let (si, ei) = (
            self.buf().iter_at_offset(from),
            self.buf().iter_at_offset(to),
        );
        // `slice`, which keeps a U+FFFC per anchored child, so a char count into it is a
        // buffer offset (ScrAP-74).
        let text = self.buf().slice(&si, &ei, true).to_string();
        if !crate::pangospan::has_combining_mark(&text) {
            return;
        }
        let table = self.buf().tag_table();
        let existing = table.lookup(MARK_COVER_TAG);
        if let Some(tag) = &existing {
            self.buf().remove_tag(tag, &si, &ei);
        }
        let ctx = crate::pangospan::widget_font_context();
        let page = crate::pangospan::page_family(&self.theme);
        let offset_of = |byte: usize| from + text[..byte].chars().count() as i32;
        // One probe per family named in the span, not per cluster.
        let mut faces: Vec<(String, Option<gtk::pango::Font>)> = Vec::new();
        let lead_at = |byte: usize| {
            let family =
                run_family(&self.buf().iter_at_offset(offset_of(byte))).or_else(|| page.clone())?;
            if let Some((_, face)) = faces.iter().find(|(named, _)| *named == family) {
                return face.clone();
            }
            let face = crate::pangospan::lead_face(&ctx, &family);
            faces.push((family, face.clone()));
            face
        };
        let Some(cover) = crate::pangospan::mark_cover(&ctx, &text, lead_at) else {
            return;
        };
        let tag = existing.unwrap_or_else(|| {
            let tag = TextTag::new(Some(MARK_COVER_TAG));
            tag.set_family(Some(cover.family));
            // Added last, so it outranks every family the vocabulary registered.
            table.add(&tag);
            tag
        });
        for range in &cover.clusters {
            self.buf().apply_tag(
                &tag,
                &self.buf().iter_at_offset(offset_of(range.start)),
                &self.buf().iter_at_offset(offset_of(range.end)),
            );
        }
    }

    /// Draw the level's themed marker immediately after the heading's text (TDD 18.55).
    ///
    /// **A Pango shape, not a computed x.** The marker goes into the buffer as a
    /// paintable, so Pango places it just past the final glyph run — which means a
    /// soft-wrapped heading carries it onto its LAST display row for free. Computing
    /// that position instead would need an end-of-text x, and at GTK 4.6–4.12 the only
    /// source of one is a `GtkTextLineDisplay`: the non-caching accessor for it
    /// (`gtk_text_layout_get_line_display`, `size_only=TRUE`) is not merely private but
    /// absent from `libgtk-4.so.1`'s dynamic symbol table, so no binding or shim reaches
    /// it, and every public path that yields an x inserts into the display cache —
    /// GTK4Rs/AP-89's use-after-free. Researcher-verified against 4.6.9 source and
    /// reproduced here with `nm -D`.
    ///
    /// **Inserted BEFORE the caller records the heading's span**, so the band covers the
    /// marker. The `U+FFFC` this leaves is claimed by NO source map node: it stands for no
    /// source, so copy omits it and a marked-up heading round-trips byte-identically
    /// (measured), and `sourcemap`'s unclaimed-character check reads it as decoration
    /// rather than as a lost construct (ScrAP-346).
    ///
    /// Sized by HEIGHT from `heading_marker_size` — a themed design-px metric scaled by
    /// this render's zoom, exactly as every other decoration metric is. Zoom re-renders
    /// the buffer (`window::zoom::apply_zoom`), so a size baked in here cannot go stale.
    /// The width follows the sprite's own aspect so a non-square marker is not stretched.
    ///
    /// Inert unless the level states a marker, and inert again if it will not resample —
    /// the same degrade-to-nothing every decoration in this vocabulary takes.
    ///
    /// **An ANIMATED marker is an anchored `SpriteIcon` instead** (TDD 27.9), at the same
    /// size and in the same place — an anchored child is placed by the same Pango shape.
    /// A buffer paintable cannot animate without re-wrapping its line every frame; see
    /// `widgets::sprite_icon`. Its anchor is marked as decoration
    /// (`sourcemap::mark_decoration_anchor`), because an unclaimed character that carries
    /// an anchor otherwise reads as a table or image whose source copy would lose.
    pub(super) fn insert_heading_marker(&mut self, slot: usize) {
        let theme = crate::theme::active();
        let Some(sprite) = theme.sprites.heading_marker[slot].as_ref() else {
            return;
        };
        let h = crate::theme::px(theme.metrics.heading_marker_size[slot], self.zoom);
        if h <= 0 {
            return;
        }
        // Width from the source's aspect, height from the theme — a squat marker stays
        // squat. `texture` is the natural-size decode both branches share, so the aspect
        // and the resample never disagree about the source.
        let Some(natural) = crate::sprite::texture(sprite) else {
            return;
        };
        let (nw, nh) = {
            use gtk::gdk::prelude::TextureExt;
            (natural.width(), natural.height())
        };
        if nw <= 0 || nh <= 0 {
            return;
        }
        let w = ((f64::from(nw) * f64::from(h) / f64::from(nh)).round() as i32).max(1);
        let Some(tex) = crate::sprite::scaled(sprite, w, h) else {
            return;
        };
        // A space first, so the marker never touches the final glyph. It is ordinary
        // text and takes the heading's own tags, so it scales with the level.
        self.insert(" ");
        let mut iter = self.tip();
        if crate::sprite::animated_bytes(sprite).is_some() {
            let anchor = self.buf().create_child_anchor(&mut iter);
            crate::sourcemap::mark_decoration_anchor(&anchor);
            let icon = crate::widgets::sprite_icon::SpriteIcon::sized(
                sprite.clone(),
                w,
                h,
                gtk::AccessibleRole::Presentation,
            );
            self.push_anchored(anchor, icon.upcast());
        } else {
            self.buf().insert_paintable(&mut iter, &tex);
        }
    }

    pub(super) fn newline(&mut self) {
        let mut iter = self.tip();
        self.buf().insert(&mut iter, "\n");
        self.inter.trailing_newlines += 1;
        self.inter.at_start = false;
    }

    /// Apply a margin tag (`blockquote`, or a `li-{depth}` list hanging-indent) to each
    /// logical line within `[start, end)`, EXCLUDING the terminating `\n` of every line.
    /// This deliberately leaves the newlines untagged so the btree does not coalesce the
    /// per-line applies into one continuous run: each line then carries its own tag
    /// on/off toggle, which forces GtkTextView to rebuild that line's style (and its
    /// left-margin/indent) instead of reusing the previous line's cached style — the fix
    /// for the dropped-margin artifact on toggle-free middle lines (GTK4Rs/AP-72).
    /// A continuous apply instead lets a wrapped/multi-line list item's continuation
    /// lines lose their left-margin and outdent left of the marker.
    pub(super) fn apply_tag_per_line(&self, tag: TagName, start: i32, end: i32) {
        let full = self.buf().slice(
            &self.buf().iter_at_offset(start),
            &self.buf().iter_at_offset(end),
            true,
        );
        for (si, ei) in logical_line_ranges(&full, start, end) {
            #[cfg(test)]
            TAGGED_LINES.with(|lines| lines.set(lines.get() + 1));
            let s = self.buf().iter_at_offset(si);
            let e = self.buf().iter_at_offset(ei);
            self.apply(tag, &s, &e);
        }
    }

    /// Apply a list item's uniform per-level content-margin tags over `[start, end)`,
    /// PER logical line with the terminating `\n`s left untagged (GTK4Rs/AP-72).
    /// The item's FIRST logical line gets `li-{depth}` (carries the small inter-item
    /// `pixels_above_lines` gap); every LATER logical line gets `li-{depth}-cont` (no
    /// gap). Both variants carry the SAME `left_margin` and `indent = 0` — the marker is
    /// drawn in the gutter (Phase 2) and is not in the flow, so there is no hanging indent
    /// to keep reliable. They differ only in the inter-item gap, which makes the split
    /// GTK4Rs/AP-72-safe (a per-line style-cache mix-up can't change a margin that is identical in
    /// both variants).
    ///
    /// **Exactly ONE `li-*` tag per line.** `[start, end)` is the item's WHOLE span, which
    /// ENCLOSES any nested list it contains — so a naive pass would stack the outer item's
    /// `li-1` onto the nested item's `li-2`. That is why lines already carrying an `li-*`
    /// tag are skipped: an inner `TagEnd::Item` fires before its outer one, so a nested
    /// line is always tagged at its own (deeper) depth first, and the outer pass must leave
    /// it alone. The `li-{depth}` margins are ACCUMULATIVE (they add onto the container's,
    /// which is what nests a quoted list inside its blockquote — `tags.rs`, GTK4Rs/AP-96), so two stacked `li-*` tags would literally SUM: a depth-2 item would land at
    /// `28 + 56` instead of `56`, stranding its drawn marker far left of its own text. The
    /// old non-accumulative margins masked this — the deeper tag is added to the tag table
    /// later, so it simply won on priority and nesting worked by accident.
    ///
    /// With the flow-to-spaces workaround reverted, a
    /// multi-line item now has SEVERAL logical lines — each hard-broken source line, plus
    /// any loose continuation paragraph — and every one of them sits at the same content
    /// margin. Depth is clamped to `1..=MAX_LIST_DEPTH`, read from `tags.rs` rather
    /// than restated, so the clamp and the tag family cannot fall out of step.
    pub(super) fn apply_list_item_per_line(&self, depth: usize, start: i32, end: i32) {
        self.apply_list_item_lines(depth, start, end, false);
    }

    /// As [`Self::apply_list_item_per_line`], but with the choice of whether the FIRST
    /// logical line carries the inter-item gap (`li-{depth}`) or the continuation
    /// margin (`li-{depth}-cont`).
    ///
    /// A region render needs the second: its first line is a continuation of an item
    /// that began above the region, so giving it the gap would insert an inter-item
    /// space in the middle of one item.
    pub(super) fn apply_list_item_lines(
        &self,
        depth: usize,
        start: i32,
        end: i32,
        first_line_cont: bool,
    ) {
        // Derived from the tag family's own bound, NOT a literal 6 (QA round 3,
        // P-4). The two were textually decoupled: this line said `6` while the
        // comment above said `MAX_LIST_DEPTH`, so lowering the constant compiled
        // clean and armed an out-of-bounds index in `TagName::name`.
        let depth = depth.clamp(1, crate::tags::MAX_LIST_DEPTH as usize);
        let full = self.buf().slice(
            &self.buf().iter_at_offset(start),
            &self.buf().iter_at_offset(end),
            true,
        );
        for (idx, (si, ei)) in logical_line_ranges(&full, start, end)
            .into_iter()
            .enumerate()
        {
            let s = self.buf().iter_at_offset(si);
            // A nested list's lines already carry their own, deeper `li-*` — leave them.
            if is_list_tagged(&s) {
                continue;
            }
            // The first logical line carries the inter-item gap (`li-{depth}`); later
            // lines share the same margin without it (`li-{depth}-cont`). `depth` is
            // clamped 1..=MAX_LIST_DEPTH above, so the variant is always registered.
            let tag = TagName::ListItem {
                depth: depth as u8,
                cont: first_line_cont || idx != 0,
            };
            let e = self.buf().iter_at_offset(ei);
            self.apply(tag, &s, &e);
        }
    }

    /// Is the writer where the innermost open list item begins, nothing of it written yet?
    ///
    /// Read off the buffer rather than kept as a flag: whatever an item begins with stands on
    /// its marker's row (TDD 2.4f), a quote or a table as much as a paragraph, and a flag has
    /// to be cleared by each of them.
    pub(super) fn at_item_start(&self) -> bool {
        self.inter.item_starts.last() == Some(&self.end_offset())
    }

    /// Insert a blank line between top-level blocks (skipped at document start, and where a
    /// list item begins: its first block stands on its marker's row).
    pub(super) fn block_sep(&mut self) {
        if self.inter.at_start || self.at_item_start() {
            return;
        }
        for _ in self.inter.trailing_newlines..2 {
            self.newline();
        }
    }

    pub(super) fn insert_code_block(&mut self, lang: &str, text: &str) {
        let text = text.trim_end_matches('\n');
        let (ss, ts) = syntect();
        let syntax = if lang.is_empty() {
            ss.find_syntax_plain_text()
        } else {
            ss.find_syntax_by_token(lang)
                .unwrap_or_else(|| ss.find_syntax_plain_text())
        };
        // Falls back to the first bundled theme if `self.syntect_theme` doesn't match
        // one by name. The inner `expect` relies on a non-local invariant: `ts` comes
        // from `ThemeSet::load_defaults()` (see `syntect()` above), which always
        // bundles a fixed, non-empty set of default themes — syntect's own contract,
        // not something this crate can violate.
        let theme = ts
            .themes
            .get(self.syntect_theme.as_str())
            .unwrap_or_else(|| {
                ts.themes
                    .values()
                    .next()
                    .expect("syntect::ThemeSet::load_defaults() always bundles >= 1 theme")
            });
        let mut hl = HighlightLines::new(syntax, theme);

        let block_start = self.end_offset();

        for line in text.split('\n') {
            // The block background is self-drawn by the preview view across the
            // whole block (GTK4Rs/AP-21), so empty lines need no filler space.
            let line_with_nl = format!("{line}\n");
            let ranges = hl.highlight_line(&line_with_nl, ss).unwrap_or_default();
            for (style, s) in ranges {
                let tok_start = self.end_offset();
                let mut iter = self.tip();
                self.buf().insert(&mut iter, s);
                let tok_end = self.end_offset();

                // NOTE: `code-block` is NOT applied per-token here. Each syntect token
                // string is `line_with_nl` (it INCLUDES the trailing '\n'), so a per-token
                // apply tags the newlines and coalesces the whole block into one continuous
                // `code-block` run — which is exactly the toggle-free-middle-line state that
                // drops the left margin (GTK4Rs/AP-72). The tag is instead applied ONCE below, per
                // logical line with the '\n's left untagged (`apply_tag_per_line`). Only the
                // per-token `fg-*` colour tags are applied in this loop.
                let r = style.foreground.r;
                let g = style.foreground.g;
                let b = style.foreground.b;
                let fg_name = format!("fg-{r:02x}{g:02x}{b:02x}");
                if self.buf().tag_table().lookup(&fg_name).is_none() {
                    let tag = TextTag::new(Some(&fg_name));
                    tag.set_foreground(Some(&format!("#{r:02x}{g:02x}{b:02x}")));
                    self.buf().tag_table().add(&tag);
                }
                let si = self.buf().iter_at_offset(tok_start);
                let ei = self.buf().iter_at_offset(tok_end);
                // Dynamic per-syntect-colour tag: NOT a fixed, enumerable name, so it
                // stays outside `TagName`/the typed sink and keeps its own apply (N6).
                #[expect(clippy::disallowed_methods)]
                self.buf().apply_tag_by_name(&fg_name, &si, &ei);
            }
        }

        // Apply the code-block tag (monospace family + text inset margins) PER LOGICAL
        // LINE — the terminating '\n's left untagged — NOT as one continuous run over
        // the whole block. `code-block` carries a left/right margin (`tags.rs`
        // set_left_margin/set_right_margin), and a paragraph-attribute margin tag applied
        // as one multi-paragraph range drops on the toggle-free MIDDLE lines: GTK's
        // one-line style cache (gtktextlayout.c get_style) reuses the previous line's
        // style and loses the left margin (GTK4Rs/AP-72 — same fix blockquote/list
        // use). A per-token `fg-{rrggbb}` toggle used to rescue it incidentally, but a
        // uniformly-highlighted block (unlanguaged fence, or a theme mapping every token
        // to one colour) has no such toggle. Range boundaries are unchanged:
        // [block_start, end_iter). The block's *background* is self-drawn by the preview
        // view — record the block's char extent for it (GTK4Rs/AP-21).
        let ei = self.tip();
        let quote = self.quote_place();
        let quote_depth = quote.depth;
        self.apply_tag_per_line(TagName::CodeBlock { quote_depth }, block_start, ei.offset());
        // The block's text went in without `insert`, and its face is the tag just applied.
        self.cover_marks(block_start, ei.offset());
        // The depth travels WITH the span: the card is self-drawn, so nothing downstream
        // can ask the tags how far this block's text was pushed in (`CodeBlockSpan`).
        self.code_blocks.push(crate::span::CodeBlockSpan {
            span: crate::span::BufferSpan::new(block_start, ei.offset()),
            quote,
        });

        // 12 px top padding on the first line; 12 px bottom padding on the last.
        // pixels_above/below_lines expand the paragraph height, and paragraph_background
        // covers the expanded area, so the padding is filled with the block colour.
        let mut first_end = self.buf().iter_at_offset(block_start);
        first_end.forward_line();
        let top = if self.inter.item_starts.last() == Some(&block_start) {
            TagName::CodeBlockItemTop
        } else {
            TagName::CodeBlockTop
        };
        self.apply(top, &self.buf().iter_at_offset(block_start), &first_end);
        let mut last_start = self.tip();
        last_start.backward_line();
        self.apply(TagName::CodeBlockBottom, &last_start, &self.tip());

        // Each line was inserted with a trailing \n, so the block ends with one newline.
        self.inter.trailing_newlines = 1;
        self.inter.at_start = false;
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod code_block_per_line_tests {
    use super::Renderer;
    use gtk::prelude::*;

    /// GTK4Rs/AP-72 regression guard. The `code-block` margin tag must be applied PER LOGICAL
    /// LINE (each `\n` left untagged), so every line of the block carries its own tag
    /// toggle — otherwise GTK's one-line style cache drops the left margin on the
    /// toggle-free middle lines.
    ///
    /// The fence has NO language, so syntect uses plain-text highlighting and every line
    /// gets the SAME `fg-*` colour — there is no incidental per-token colour toggle to
    /// rescue the middle line. That isolates the assertion to the per-line `code-block`
    /// application under test. Three lines guarantees a genuine MIDDLE line.
    ///
    /// Mutation-test (GTK4Rs/AP-78): reverting `insert_code_block` to the single continuous
    /// `apply_tag_by_name("code-block", block_start..end)` makes this fail — only line 0
    /// would then start the tag, so `toggles` becomes `[true, false, false]`.
    #[gtktest::test]
    fn code_block_tag_toggles_on_at_each_line_start() {
        let buf = gtk::TextBuffer::new(None);
        // Register the tags `insert_code_block` applies. `code-block` carries a
        // left/right margin (as `tags.rs` sets it) so the per-line apply is realistic.
        let cb = gtk::TextTag::new(Some("code-block"));
        cb.set_left_margin(24);
        cb.set_right_margin(24);
        buf.tag_table().add(&cb);
        buf.tag_table()
            .add(&gtk::TextTag::new(Some("code-block-top")));
        buf.tag_table()
            .add(&gtk::TextTag::new(Some("code-block-bottom")));

        let theme = crate::theme::active();
        let mut r = Renderer::new(
            None,
            buf.clone(),
            theme.clone(),
            crate::palette::Palette::for_theme(&theme).code_chips,
            crate::palette::Palette::for_theme(&theme).suggestion_inks,
            "InspiredGitHub".to_string(),
            None,
            false,
            String::new(),
            Vec::new(),
            1.0,
            crate::fold::FoldState::default(),
        );
        r.insert_code_block("", "alpha\nbeta\ngamma");

        let cb = buf.tag_table().lookup("code-block").unwrap();
        // Each block line's content start must TOGGLE `code-block` ON. Under one
        // continuous apply only line 0 toggles; the middle/last starts sit inside an
        // uninterrupted run and do NOT start the tag (the dropped-margin bug).
        let mut toggles = Vec::new();
        for line in 0..buf.line_count() {
            let it = buf.iter_at_line(line).unwrap();
            // Skip the trailing empty line (its start already ends the line — no content).
            if it.ends_line() {
                continue;
            }
            toggles.push(it.starts_tag(Some(&cb)));
        }
        assert_eq!(
            toggles,
            vec![true, true, true],
            "code-block must toggle ON at the start of EACH of the 3 block lines \
             (per-line application, GTK4Rs/AP-72), not once across the whole range"
        );
    }
}

//! Measurement: [`ExportDoc`] → laid-out lines and the fragments a paginator can break.
//!
//! This is the Pango half of the sink. It asks the toolkit how tall each construct is at
//! the width the page offers, and records one [`Line`] plus one [`Fragment`] per drawable
//! thing. It decides as little as it can get away with: the page arithmetic is
//! [`super::geometry`]'s, what a construct becomes is [`super::decide`]'s, where a page
//! breaks is [`super::super::paginate`]'s, and what it looks like is the theme's.
//!
//! # Why this is a separate module
//!
//! Measurement needs a live `pango::Context`, and for as long as it shared a file with
//! the decisions above, so did testing any of them — the only way to ask "what marker
//! does an ordered task item get" was to build a document and run this pass. Splitting
//! the decisions out is what made them answerable directly; splitting this out is what
//! keeps them from drifting back in.

use super::super::markup::{escape_pango, heading_markup, inline_markup};
use super::super::paginate::Fragment;
use super::super::{Block, ExportDoc, ImageRef, ImageSource, Inline, ListItem};
use super::decide::{
    heading_scale_index, list_marker_ink, list_marker_markup, list_marker_sprite, needs_pieces,
    split_on_images, task_box, text_pieces, Seg, RTL_LEAD_IN,
};
use super::geometry::{
    indent_on_page, pango_to_pt, printable_width, pt_to_pango, px_to_pt, MIN_PRINTABLE_PT,
    PT_PER_PX,
};
use super::{
    decode, BlockFill, GutterMarker, Laid, LayoutSpec, Line, LineKind, MarkerImage, MarkerInk,
    QuoteRef, TaskBoxInk, BASE_PT, BLOCK_GAP_PT, PANGO_WEIGHT_NORMAL,
};
use crate::pangospan::{family_with_fallback, MONOSPACE};
use crate::renderer::itemsplit::{line_overflows, split_layout_items};
use crate::theme::{CssSafeFontStack, Theme};
use gtk::pango;

/// Lay `doc` out for a page `width_pt` points wide.
///
/// `ctx` is a Pango context — from `PrintContext::create_pango_context` in production,
/// or a font-map context in a test. Measurement is Pango's; nothing here decides a
/// page boundary.
pub(crate) fn lay_out(
    doc: &ExportDoc,
    ctx: &pango::Context,
    width_pt: f64,
    height_pt: f64,
    theme: &Theme,
) -> Laid {
    // Derived from the theme here rather than passed alongside it, for the reason
    // `preview::build::Prepared` derives its palette the same way: the two cannot then
    // describe different themes. This sink's palette is always the PAPER one (TDD
    // 25.9), and the drawing pass is handed the same resolution of the same theme.
    let paper = crate::palette::Palette::for_paper(theme);
    let script_fallback = crate::platform::script_fallback_family();
    let mut b = Layouter {
        ctx,
        theme,
        task_boxes: TaskBoxRasters::for_theme(theme, paper.body_fg),
        box_face: super::boxface::new(),
        chips: paper.code_chips,
        link_inks: paper.link_inks,
        suggestion_inks: paper.suggestion_inks,
        width_pt,
        max_height_pt: height_pt,
        lines: Vec::new(),
        fragments: Vec::new(),
        quote_seq: 0,
        text_overflows: false,
        page_face: inks::page_face(ctx, theme, script_fallback.as_deref()),
        script_fallback,
    };
    for block in &doc.blocks {
        b.block(block, doc, 0.0, None, 0);
    }
    Laid {
        lines: b.lines,
        fragments: b.fragments,
        printable_width_pt: width_pt,
        text_overflows: b.text_overflows,
    }
}

/// Everything [`Layouter::paragraph`] needs about a block other than its markup,
/// gathered so the function takes a subject rather than six positional arguments — the
/// shape `LayoutSpec` and `TableRowInk` already use in this sink, and what makes a
/// seventh (`right_inset`) an added field rather than an arity problem.
///
/// `indent` positions the block and, on its own, would also fix its width; `right_inset`
/// is what lets the two differ, which a banded heading needs and nothing else does.
struct ParagraphSpec {
    size_pt: f64,
    weight: i32,
    indent: f64,
    quote: Option<QuoteRef>,
    keep_with_next: bool,
    /// Taken off the wrap width only. `0.0` everywhere but a banded heading.
    right_inset: f64,
    /// The block's own font family, where the theme states one for it. `None` ⇒ the
    /// body face. Only a heading uses it today (`heading_font`, per level), and it is
    /// a field rather than an argument for the reason the bundle exists: a new
    /// per-block property must not change the call arity.
    family: Option<CssSafeFontStack>,
    /// The gap above the block's FIRST line and below its LAST — themed where a key
    /// says so, `BLOCK_GAP_PT` / `0.0` otherwise, which is what this sink emitted
    /// before either key could reach it.
    space_above: f64,
    space_below: f64,
}

/// The two task boxes this sink draws itself once a theme states a tick (TDD 18.63),
/// rasterised once per export rather than once per item. Both `None` for a theme stating
/// no tick, whose boxes are text ([`super::boxface`]).
#[derive(Default)]
struct TaskBoxRasters {
    empty: Option<crate::sprite::Raster>,
    ticked: Option<crate::sprite::Raster>,
}

impl TaskBoxRasters {
    /// Inked as the text marker would have been: the task colour where the theme states
    /// one (`marker_ink`), else the page's body ink — which is what an uncoloured `☐`
    /// inherited.
    fn for_theme(theme: &Theme, body_fg: gtk::gdk::RGBA) -> Self {
        let Some(tick) = theme.list_glyphs.task_tick.as_ref() else {
            return Self::default();
        };
        let ink = theme
            .marker_ink(crate::theme::MarkerKind::TaskChecked, 1)
            .unwrap_or(body_fg);
        Self {
            empty: crate::taskbox::raster(None, &ink),
            ticked: crate::taskbox::raster(Some(tick.as_plain()), &ink),
        }
    }

    /// The raster for a task item whose box this sink draws, per
    /// `theme::drawn_task_box`; `None` for every other item.
    fn for_item(
        &self,
        task: Option<bool>,
        start: Option<u64>,
        theme: &Theme,
    ) -> Option<crate::sprite::Raster> {
        let kind = crate::theme::MarkerKind::from_task_and_start(task, start);
        match crate::theme::drawn_task_box(kind, &theme.list_glyphs)? {
            crate::theme::TaskBox::Empty => self.empty.clone(),
            crate::theme::TaskBox::Ticked(_) => self.ticked.clone(),
        }
    }
}

struct Layouter<'a> {
    ctx: &'a pango::Context,
    theme: &'a Theme,
    task_boxes: TaskBoxRasters,
    /// The face a task's box is written in where nothing pictures it.
    box_face: gtk::cairo::FontFace,
    /// The inline-code chip's fill per surface, resolved from the PAPER palette this
    /// export was prepared with — the same one the drawing pass inks from, handed in
    /// rather than re-derived so the two stages cannot answer differently.
    chips: crate::palette::CodeChips,
    link_inks: crate::palette::LinkInks,
    suggestion_inks: crate::palette::SuggestionInks,
    width_pt: f64,
    /// The printable height of one page — an image is contained to it, so a tall one
    /// is scaled to fit rather than running off the bottom.
    max_height_pt: f64,
    lines: Vec<Line>,
    fragments: Vec<Fragment>,
    /// Hands out one [`QuoteRef::id`] per blockquote met, in document order.
    quote_seq: u32,
    /// See [`Laid::text_overflows`].
    text_overflows: bool,
    /// The face a run falls back to for a character its own faces cannot draw, where
    /// the platform's font map needs telling (`platform::script_fallback_family`). Read
    /// once per export: it is the desktop's face, which does not change mid-layout.
    script_fallback: Option<String>,
    /// The face the page's own text is set in, for a comment in a block set in another.
    page_face: Option<String>,
}

impl Layouter<'_> {
    /// Build a Pango layout for this sink, from the four things that actually vary.
    ///
    /// **One constructor, because there were two and they had already drifted.** The
    /// paragraph path set a font weight and took its size from the caller; the table-cell
    /// path set no weight and hardcoded the base size, so a themed heading weight reached
    /// prose and never reached a cell. Neither difference was intended — they are what two
    /// copies of six lines become.
    fn layout_of(&self, markup: &str, spec: LayoutSpec) -> pango::Layout {
        self.layout_with(spec, |layout| {
            layout.set_markup(markup);
            // A table cell is one layout whatever it holds, and U+2029 is the one paragraph
            // separator it can hold. As a line separator, of the same length in bytes, it
            // breaks the line without starting a paragraph.
            let text = layout.text();
            if needs_pieces(&text) {
                layout.set_text(&text.replace('\u{2029}', "\u{2028}"));
            }
        })
    }

    /// [`Self::layout_of`], with the text and its attributes set by `fill`.
    fn layout_with(&self, spec: LayoutSpec, fill: impl FnOnce(&pango::Layout)) -> pango::Layout {
        let layout = pango::Layout::new(self.ctx);
        match spec.width_pt {
            // A negative width is Pango's "do not wrap", which is what an unconstrained
            // measuring pass wants and what a laid-out block must never get.
            None => layout.set_width(-1),
            Some(width) => {
                layout.set_width(pt_to_pango(width));
                layout.set_wrap(pango::WrapMode::WordChar);
            }
        }
        layout.set_alignment(spec.align);
        let mut desc = pango::FontDescription::new();
        // The block's OWN face where it states one (a heading's `heading_font`, per
        // level), else the theme's body face. This used to read `font_family` and
        // nothing else — it is the only font descriptor this sink builds, which is
        // why `heading_font` reached two surfaces of three.
        //
        // Through `pango_family`, ALWAYS: what the theme holds is the CSS spelling, in
        // which a multi-word name is quoted, and Pango's own list parser does not accept
        // quotes — a quoted stack falls through to its generic terminator, so
        // `font_family = "DejaVu Serif"` produced no DejaVu face in the artefact at all
        // and landed on plain `serif`, which reads like the theme's serif choice being
        // honoured. The seam existed and this sink did not call it; a bare generic
        // (`monospace`) is unquoted by the sanitiser and so came through, which is why
        // the one test aimed here passed.
        //
        // Then the platform's script fallback after it, where there is one (TDD 25.18):
        // on Windows a generic family falls back to no Korean face, and Hangul drew as
        // tofu while the preview drew it. Elsewhere there is none, and the request is
        // handed over as it always was — an unthemed run still names no family at all.
        let requested = spec
            .family
            .as_ref()
            .or(self.theme.font_family.as_ref())
            .map(CssSafeFontStack::pango_family);
        let default = self.ctx.font_description().and_then(|d| d.family());
        if let Some(family) = family_with_fallback(
            requested,
            default.as_deref(),
            self.script_fallback.as_deref(),
        ) {
            desc.set_family(&family);
        }
        desc.set_size(pt_to_pango(spec.size_pt));
        desc.set_weight(pango::Weight::__Unknown(spec.weight));
        layout.set_font_description(Some(&desc));
        fill(&layout);
        // A letter whose combining marks the face Pango put it in lacks is set in a face
        // that keeps them on it, cluster by cluster: on Windows `serif` leads with
        // Georgia, which lacks U+0303, and `n` + U+0303 printed a detached tilde. The
        // text is not touched, so it still extracts byte-exact (TDD 25.18). Nothing
        // happens off Windows or in a layout without a mark (`pangospan::mark_cover`).
        crate::pangospan::cover_marks_in_layout(&layout);
        // A paragraph, a cell or a code line past Pango's limit on one run would come
        // back as a single unwrapped line running off the page.
        split_layout_items(&layout);
        layout
    }

    /// The band ink for a heading at `level_index`, or `None` where the theme bands no
    /// such level — resolved from the same per-level fills the preview reads, so the
    /// artefact bands exactly the levels the screen does (TDD 25.3).
    ///
    /// The sprite is decoded here, once per heading, rather than per line: the surface is
    /// cheap to clone (cairo refcounts it) and decoding per line would re-read the file
    /// for every row of a wrapped heading.
    fn heading_band_ink(&self, level_index: usize) -> Option<BlockFill> {
        // The engine decides which of the band's three appearances applies
        // (`theme::Band`), so this sink resolves an answer rather than re-deriving the
        // precedence. A level banded ONLY by a sprite is a banded level here too,
        // which it was not before — all three renderers used to require a stated fill,
        // against SCHEMA.
        let decor = self.theme.heading_band_decor(level_index);
        if !decor.is_present() {
            return None;
        }
        let padding = px_to_pt(self.theme.metrics.heading_band_padding[level_index]);
        // The whole precedence — sprite, else gradient, else flat — settled ONCE, by
        // `decide`, with the sprite load as its injection point. A sprite that will not
        // decode degrades to the gradient rather than erasing the band, the same
        // degradation the preview and the HTML sink perform.
        Some(BlockFill {
            padding,
            wash: super::decide::band_wash(&decor, |r| {
                crate::sprite::surface(r).map(|(surface, _, _)| surface)
            }),
        })
    }

    /// The band behind a disclosure's summary line (TDD 18.51), or `None` where the
    /// theme bands no summary — resolved from the same key the preview reads, so the
    /// artefact bands exactly what the screen does (TDD 25.3).
    ///
    /// No padding: unlike a heading band this decoration insets no text, so the label
    /// keeps the column it would have had and the band keeps the printable one.
    fn disclosure_band_ink(&self) -> Option<BlockFill> {
        let decor = self.theme.disclosure_band_decor();
        if !decor.is_present() {
            return None;
        }
        // The whole precedence — sprite, else gradient, else flat — settled ONCE, by
        // `decide`, with the sprite load as its injection point. A sprite that will
        // not decode degrades to the gradient rather than erasing the band, the same
        // degradation the preview and the HTML sink perform.
        Some(BlockFill {
            padding: 0.0,
            wash: super::decide::band_wash(&decor, |r| {
                crate::sprite::surface(r).map(|(surface, _, _)| surface)
            }),
        })
    }

    /// The points a blockquote's content is stepped in from its container: the bar,
    /// plus the themed gap between the bar and the quoted text.
    ///
    /// The same two keys the preview's `blockquote` tag adds to its own left margin, so
    /// a quote is inset by one geometry on both surfaces (TDD 25.3).
    fn quote_step_pt(&self) -> f64 {
        px_to_pt(self.theme.metrics.blockquote_bar_width)
            + px_to_pt(self.theme.metrics.blockquote_text_gap)
    }

    /// A fresh blockquote identity, unique within this layout.
    fn next_quote_id(&mut self) -> u32 {
        self.quote_seq += 1;
        self.quote_seq
    }

    /// Where a block indented `indent` points actually starts on the page.
    ///
    /// Bounded by the page, because `indent` is not: it grows `INDENT_PT` per nesting
    /// level and 26 nested quotes on a 468pt page already exceed it, at which point the
    /// block draws entirely past the right margin — invisible, not merely cramped.
    fn indent_on_page(&self, indent: f64) -> f64 {
        indent_on_page(self.width_pt, indent)
    }

    /// The width a block indented `indent` points actually has to draw in.
    ///
    /// Never zero or negative, whatever the nesting depth — see `MIN_PRINTABLE_PT`.
    fn printable_width(&self, indent: f64) -> f64 {
        printable_width(self.width_pt, indent)
    }

    /// Record one drawable line, with its indent bounded to the page.
    ///
    /// **The only way a `Line` is created, and the only way a `Fragment` is.** The bound
    /// belongs to the line rather than to each caller's arithmetic, so a new line kind
    /// cannot be added that forgets it — and the two vectors are pushed TOGETHER, so
    /// `lines[i]` and `fragments[i]` describe the same thing by construction.
    ///
    /// That pairing used to be a convention held by four call sites each remembering to
    /// push both, and the drawing pass relied on it: it guarded `lines.get(idx)` and then
    /// indexed `fragments[idx]` three lines later, so a guard that returned `None` was
    /// followed by a panic on the same index. One push site, one invariant, no guard to
    /// defeat.
    fn push_line(
        &mut self,
        kind: LineKind,
        fragment: Fragment,
        indent: f64,
        height: f64,
        quote: Option<QuoteRef>,
    ) {
        self.fragments.push(fragment);
        self.lines.push(Line {
            kind,
            indent: self.indent_on_page(indent),
            height,
            quote,
            // Both attached afterwards by the one caller that can have them — see
            // `list` and the `Heading` arm. Not `push_line` arguments: every other call
            // site would pass `None`, and positional arguments reading `None` at five of
            // six sites is how the pairing invariant this function exists to hold gets
            // diluted.
            markers: Vec::new(),
            end_marker: None,
            fill: None,
        });
    }

    /// Lay one block out at `indent` points, inside blockquote `quote` (if any) and
    /// `list_depth` enclosing lists.
    ///
    /// `list_depth` is threaded exactly as `quote` already is, and for the same
    /// reason: a bullet's decoration varies by nesting depth (TDD 18.26), and this walk
    /// is the only place that knows how deep it currently is. It counts the LIST it is
    /// inside, so the outermost list's items are depth 1.
    fn block(
        &mut self,
        block: &Block,
        doc: &ExportDoc,
        indent: f64,
        quote: Option<QuoteRef>,
        list_depth: u32,
    ) {
        match block {
            Block::Heading { level, inlines, .. } => {
                let level_index = heading_scale_index(*level);
                let scale = self.theme.typography.heading_scale[level_index];
                let band = self.heading_band_ink(level_index);
                // The theme's heading rule (TDD 18.22/25.3) wraps the whole run, so the
                // artefact carries the same overline/underline the preview's heading tag
                // does. Empty unless the theme states one.
                let markup = heading_markup(
                    inlines,
                    doc,
                    self.theme,
                    level_index,
                    self.inks(Some(level_index), quote.as_ref()),
                );
                // A heading keeps its first body line company where it can — the
                // paginator honours it only when the pair actually fits.
                let first = self.lines.len();
                // A banded heading's text is inset from its band on BOTH sides (TDD
                // 18.25's padding fix): the left through the block's own indent, the
                // right through the wrap width, so the band keeps the printable column
                // that both other renderings match against and only the text moves in.
                // Zero where the level carries no band, which is every level of a theme
                // that bands nothing.
                let pad = band
                    .as_ref()
                    .map(|_| px_to_pt(self.theme.metrics.heading_band_padding[level_index]))
                    .unwrap_or(0.0);
                self.paragraph(
                    &markup,
                    ParagraphSpec {
                        // The level's own face where the theme states one, falling back
                        // to the body face — `heading_font` reached the preview and the
                        // HTML sink and stopped here, because `layout_of` built the ONLY
                        // font descriptor in this sink and read `font_family` alone.
                        family: self.theme.heading_fonts[level_index].clone(),
                        // The level's own rhythm. Both keys are per level, both reach
                        // the preview and the HTML sink, and both used to hit the flat
                        // `BLOCK_GAP_PT` here — TDD 18.32 says "on all three surfaces"
                        // in its own predicate.
                        space_above: px_to_pt(self.theme.metrics.heading_space_above[level_index])
                            .max(BLOCK_GAP_PT),
                        space_below: px_to_pt(self.theme.metrics.heading_space_below[level_index]),
                        size_pt: BASE_PT * scale,
                        weight: self.theme.typography.heading_weight[level_index],
                        indent: indent + pad,
                        quote,
                        keep_with_next: true,
                        right_inset: pad,
                    },
                );
                // The level's end-of-heading marker (TDD 18.55), on the LAST line of the
                // heading — a wrapped heading carries it after its final word, matching
                // where Pango places the shape in the preview. Decoded once per heading
                // rather than per line, the same economy `heading_band_ink` states.
                if let Some((surface, nw, nh)) = self.theme.sprites.heading_marker[level_index]
                    .as_ref()
                    .and_then(crate::sprite::surface)
                {
                    let height = px_to_pt(self.theme.metrics.heading_marker_size[level_index]);
                    if height > 0.0 && nw > 0.0 && nh > 0.0 {
                        if let Some(line) = self.lines.last_mut() {
                            line.end_marker = Some(super::EndMarker {
                                surface,
                                natural: (nw, nh),
                                height,
                            });
                        }
                    }
                }
                // EVERY line of the heading, not just the first: a heading that wrapped
                // is several abutting rects, which is one continuous band (TDD 18.25).
                if let Some(band) = band {
                    for line in &mut self.lines[first..] {
                        line.fill = Some(band.clone());
                    }
                }
            }
            Block::Paragraph(inlines) => {
                // A paragraph may hold images, and an image is not text: it becomes its
                // own indivisible fragment with the prose around it split either side,
                // rather than the italic `[image: …]` note this used to emit.
                for seg in split_on_images(inlines) {
                    match seg {
                        Seg::Text(run) => {
                            let markup = inline_markup(
                                &run,
                                doc,
                                self.theme,
                                self.inks(None, quote.as_ref()),
                            );
                            if !markup.trim().is_empty() {
                                self.paragraph(
                                    &markup,
                                    ParagraphSpec {
                                        family: None,
                                        space_above: BLOCK_GAP_PT,
                                        space_below: 0.0,
                                        size_pt: BASE_PT,
                                        weight: PANGO_WEIGHT_NORMAL,
                                        indent,
                                        quote,
                                        keep_with_next: false,
                                        right_inset: 0.0,
                                    },
                                );
                            }
                        }
                        Seg::Image(img) => self.image(&img, doc, indent, quote),
                    }
                }
            }
            Block::CodeBlock { text, .. } => {
                // Monospace, and never marked up: a code block's content is literal. The
                // span replaces the layout's family outright, so it takes the script
                // fallback itself — `monospace` falls back to no Korean face on Windows.
                let family = family_with_fallback(
                    Some(MONOSPACE.to_string()),
                    None,
                    self.script_fallback.as_deref(),
                )
                .unwrap_or_else(|| MONOSPACE.to_string());
                // The block's CARD (TDD 18.7): the same rect at the same column a
                // banded heading gets, which is why they share `BlockFill`. This sink
                // drew none at all, so `code_block_bg` reached the preview and the
                // HTML sink and printed nothing.
                let card = self.theme.code_block_bg.map(|bg| BlockFill {
                    padding: 0.0,
                    wash: super::decide::Wash::Flat(bg),
                });
                let first = self.lines.len();
                let markup = format!(
                    "<span font_family=\"{}\">{}</span>",
                    escape_pango(&family),
                    escape_pango(text.trim_end_matches('\n'))
                );
                self.paragraph(
                    &markup,
                    ParagraphSpec {
                        family: None,
                        space_above: BLOCK_GAP_PT,
                        space_below: 0.0,
                        size_pt: BASE_PT,
                        weight: PANGO_WEIGHT_NORMAL,
                        indent,
                        quote,
                        keep_with_next: false,
                        right_inset: 0.0,
                    },
                );
                // EVERY line of the block, so a multi-line listing is one continuous
                // card rather than a stripe per row — the same reason a wrapped
                // heading's band is applied per line.
                if let Some(card) = card {
                    for line in &mut self.lines[first..] {
                        line.fill = Some(card.clone());
                    }
                }
            }
            Block::BlockQuote(inner) => {
                // ONE identity for the whole quote, and ONE indent — the quote's own
                // content column, bounded to the page exactly as `push_line` bounds a
                // line's. Every line inside reports this, whatever its own indent, so
                // the bar and the panel `ink` draws span the quote as one object instead
                // of stepping right at each nested list and breaking at each block gap
                // (TDD 18.29). A nested quote takes a fresh id below, so it draws as
                // itself — which is what has always happened for those lines.
                // The quote's step is its BAR plus the gap the theme puts between the
                // bar and the quoted text — the same two keys the preview's
                // `blockquote` tag adds to its left margin. It was a flat `INDENT_PT`,
                // so `blockquote_text_gap` reached the preview and the HTML sink and
                // expressed nothing here; the gap on the page was whatever the bar's
                // own width happened to be.
                let step = self.quote_step_pt();
                let id = self.next_quote_id();
                // The outer levels and the root come from the ENCLOSING quote when there is
                // one, so a nested level knows every bar to its left and which
                // outermost quote it belongs to. Clamped exactly as the preview's tag
                // family is (`tags::MAX_QUOTE_DEPTH`): a level deeper than that draws no bar
                // of its own.
                let mut within = quote.unwrap_or(QuoteRef {
                    columns: Default::default(),
                    depth: 0,
                    root: id,
                });
                if let Some(column) = within.columns.get_mut(usize::from(within.depth)) {
                    *column = self.indent_on_page(indent + step);
                    within.depth += 1;
                }
                let quote = Some(within);
                for b in inner {
                    self.block(b, doc, indent + step, quote, list_depth);
                }
            }
            // **A PDF has no disclosure to offer**, so the body is laid out
            // unconditionally, `open` attribute or not: a page the reader cannot
            // expand must not be the one place the document's content is missing
            // (TDD 2.26g). The summary becomes a bold label line and the body is
            // measured at the same indent — nested rather than indented, because the
            // block is a grouping and not a quotation, and an indent would read as
            // one.
            Block::Disclosure { summary, body, .. } => {
                // The summary line's BAND (TDD 18.51): the same rect at the same
                // column a banded heading and a code card get, which is why all three
                // share `BlockFill`. Resolved before the label is laid out so the
                // sprite is decoded once per disclosure rather than once per line.
                let band = self.disclosure_band_ink();
                // …and its INK, as a span AROUND the run rather than a pen on the
                // line, so a link inside the label keeps its own colour — the
                // artefact's spelling of `TagName::DisclosureInk`'s low priority.
                let (span_open, span_close) = super::super::markup::disclosure_span(self.theme);
                let markup = format!(
                    "{span_open}<b>{}</b>{span_close}",
                    inline_markup(summary, doc, self.theme, self.inks(None, quote.as_ref()))
                );
                let first = self.lines.len();
                self.paragraph(
                    &markup,
                    ParagraphSpec {
                        family: None,
                        space_above: BLOCK_GAP_PT,
                        space_below: 0.0,
                        size_pt: BASE_PT,
                        weight: PANGO_WEIGHT_NORMAL,
                        indent,
                        quote,
                        // The label and the body it names belong together: a page
                        // break between them would leave a heading-shaped orphan.
                        keep_with_next: true,
                        right_inset: 0.0,
                    },
                );
                // EVERY line of the label, so a summary that wrapped is one continuous
                // band rather than a stripe per row — the same reason a wrapped
                // heading's band is applied per line. Applied BEFORE the body is laid
                // out, so `first..` names the label's own lines and nothing else.
                if let Some(band) = band {
                    for line in &mut self.lines[first..] {
                        line.fill = Some(band.clone());
                    }
                }
                for b in body {
                    self.block(b, doc, indent, quote, list_depth);
                }
            }
            Block::List { start, items } => {
                self.list(*start, items, doc, indent, quote, list_depth + 1)
            }
            Block::Table { aligns, head, rows } => {
                self.table(aligns, head, rows, doc, indent, quote)
            }
            // Text of the page's own size, whatever it stands beside (TDD 25.36).
            Block::Comment { idx } => {
                if let Some(markup) =
                    super::super::markup::comment_markup(*idx, doc, self.theme, None)
                {
                    self.paragraph(
                        &markup,
                        ParagraphSpec {
                            family: None,
                            space_above: BLOCK_GAP_PT,
                            space_below: 0.0,
                            size_pt: BASE_PT,
                            weight: PANGO_WEIGHT_NORMAL,
                            indent,
                            quote,
                            keep_with_next: false,
                            right_inset: 0.0,
                        },
                    );
                }
            }
            Block::Rule => {
                // A rule is one indivisible fragment of its own, so a page break can
                // fall either side of it but never through it.
                //
                // A themed rule SPRITE (TDD 18.31) needs room for one whole tile, or the
                // page would show a slice of it — the flat rule's `rule_space` is a gap
                // around a hairline and says nothing about a picture. Only the tile's
                // DIMENSIONS are read here; `ink::draw_page` decodes the surface once for
                // the whole page rather than once per rule.
                use gtk::prelude::TextureExt;
                let tile_h = self
                    .theme
                    .sprites
                    .rule
                    .as_ref()
                    .and_then(crate::sprite::texture)
                    // POINTS, not pixels. A texture's height is pixels and
                    // `rule_space` arrives here already converted, so an unconverted
                    // tile height would be maxed against a value in another unit and
                    // the larger of two incommensurable numbers would win — reserving
                    // 4/3 of the room the tile actually needs, or too little, with
                    // nothing to indicate which.
                    .map(|t| px_to_pt(t.height()))
                    .unwrap_or(0.0);
                let height = px_to_pt(self.theme.metrics.rule_space).max(tile_h);
                self.push_line(
                    LineKind::Rule,
                    Fragment {
                        space_after: 0.0,
                        height,
                        space_before: BLOCK_GAP_PT,
                        keep_with_next: false,
                    },
                    indent,
                    height,
                    quote,
                );
            }
        }
    }

    /// Lay an image out as its own indivisible fragment.
    ///
    /// **Decoded, not described.** The bytes the containment gate admitted are turned
    /// into a real raster and drawn onto the page, so an exported PDF carries its
    /// images the way the exported HTML carries its data URIs (TDD 25.12). Where the
    /// bytes cannot be decoded — an SVG on a host with no librsvg pixbuf loader, a
    /// corrupt file — it falls back to the same visible note a refused or missing image
    /// gets, because a silent gap is the one outcome worth avoiding.
    fn image(&mut self, img: &ImageRef, doc: &ExportDoc, indent: f64, quote: Option<QuoteRef>) {
        let available = self.printable_width(indent);
        let decoded = match &img.source {
            ImageSource::Embedded { bytes, .. } => decode(bytes),
            // A PDF cannot follow a URL the way HTML can, and fetching here would be a
            // second network path (POLICY routes them all through `fetch`).
            ImageSource::Remote(_) | ImageSource::Missing(_) => None,
        };
        let Some((surface, nat_w, nat_h)) = decoded else {
            self.image_note(img, doc, indent, quote);
            return;
        };
        // Natural size in points, then contained: never wider than the column, never
        // taller than a page, and never upscaled — the preview's `max-width: 100%` rule
        // in the units a page counts in.
        let limit_h = self.max_height_pt.max(1.0);
        let (w, h) = drawn_size_pt(nat_w, nat_h, img.declared, available, limit_h);
        self.push_line(
            LineKind::Image {
                surface,
                natural: (nat_w, nat_h),
                drawn: (w, h),
            },
            Fragment {
                space_after: 0.0,
                height: h,
                space_before: BLOCK_GAP_PT,
                keep_with_next: false,
            },
            indent,
            h,
            quote,
        );
    }

    /// The visible note an image that cannot be drawn falls back to.
    fn image_note(
        &mut self,
        img: &ImageRef,
        doc: &ExportDoc,
        indent: f64,
        quote: Option<QuoteRef>,
    ) {
        let markup = inline_markup(
            std::slice::from_ref(&Inline::Image(img.clone())),
            doc,
            self.theme,
            self.inks(None, quote.as_ref()),
        );
        self.paragraph(
            &markup,
            ParagraphSpec {
                family: None,
                space_above: BLOCK_GAP_PT,
                space_below: 0.0,
                size_pt: BASE_PT,
                weight: PANGO_WEIGHT_NORMAL,
                indent,
                quote,
                keep_with_next: false,
                right_inset: 0.0,
            },
        );
    }

    /// Lay a marked-up run out and split it into per-line fragments — which is what makes
    /// "a page break never splits a line" structural rather than a rule someone has to
    /// remember (TDD 25.16).
    ///
    /// One layout, unless the run holds more paragraphs than one may (see `text_pieces`):
    /// then one per piece, with nothing to show where it was cut.
    fn paragraph(&mut self, markup: &str, spec: ParagraphSpec) {
        let ParagraphSpec {
            size_pt,
            weight,
            indent,
            quote,
            keep_with_next,
            right_inset,
            family,
            space_above,
            space_below,
        } = spec;
        let layout_spec = || LayoutSpec {
            // `right_inset` is taken off the WRAP width without moving the block's
            // left edge, which is the only way to inset a banded heading's text from
            // both sides of its band: a position and a width derived from one
            // `indent` are locked to each other, so the right side is unreachable
            // without decoupling them. Floored, because a hostile theme's padding
            // must not be able to drive a column negative.
            width_pt: Some((self.printable_width(indent) - right_inset).max(MIN_PRINTABLE_PT)),
            size_pt,
            weight,
            family: family.clone(),
            align: pango::Alignment::Left,
        };

        // Each layout, and how many of its first lines are not on the page.
        let parsed = needs_pieces(markup)
            .then(|| pango::parse_markup(markup, '\0').ok())
            .flatten();
        let layouts: Vec<(pango::Layout, usize)> = match parsed {
            None => vec![(self.layout_of(markup, layout_spec()), 0)],
            Some((attributes, text, _)) => {
                let attributes = attributes.attributes();
                text_pieces(&text)
                    .map(|piece| {
                        let lead_in = if piece.follows_rtl { RTL_LEAD_IN } else { "" };
                        let layout = self.layout_with(layout_spec(), |layout| {
                            layout.set_text(&format!("{lead_in}{}", piece.text));
                            layout.set_attributes(Some(&attributes_of(
                                &attributes,
                                piece.start..piece.start + piece.text.len(),
                                lead_in.len(),
                            )));
                        });
                        (layout, lead_in.lines().count())
                    })
                    .collect()
            }
        };

        let pieces = layouts.len();
        for (piece, (layout, hidden)) in layouts.into_iter().enumerate() {
            let lines = layout.lines_readonly();
            let count = lines.len();
            // Walked beside the lines: only the iterator knows where the alignment put
            // each one.
            let mut at = layout.iter();
            for (index, line) in lines.into_iter().enumerate() {
                let x = pango_to_pt(at.line_extents().1.x());
                at.next_line();
                if index < hidden {
                    continue;
                }
                self.text_overflows |= line_overflows(&line);
                let (_ink, logical) = line.extents();
                let height = pango_to_pt(logical.height());
                let first = piece == 0 && index == hidden;
                let last = piece == pieces - 1 && index == count - 1;
                self.push_line(
                    LineKind::Text {
                        layout: layout.clone(),
                        line,
                        x,
                    },
                    Fragment {
                        height,
                        // Only the first line of a block carries the inter-block gap, and
                        // only its last line carries the gap below it.
                        space_before: if first { space_above } else { 0.0 },
                        space_after: if last { space_below } else { 0.0 },
                        // A keep-with-next block keeps only its LAST line with what follows.
                        keep_with_next: keep_with_next && last,
                    },
                    indent,
                    height,
                    quote,
                );
            }
        }
    }

    fn list(
        &mut self,
        start: Option<u64>,
        items: &[ListItem],
        doc: &ExportDoc,
        indent: f64,
        quote: Option<QuoteRef>,
        list_depth: u32,
    ) {
        let numeral = self.marker_layout("0");
        let row_height = pango_to_pt(numeral.extents().1.height());
        let ascent = pango_to_pt(numeral.baseline());
        // Measured by itself: beside a character an emoji face draws, that face draws the
        // space as well, and wider.
        let space = pango_to_pt(self.marker_layout("\u{a0}").extents().1.width());
        // A sprite marker is a PICTURE, drawn beside the item's first line. A glyph, a
        // numeral or a box character is text, and stands there too.
        //
        // `crate::sprite::surface` MEMOISES on the reference, so a 500-item list with
        // one themed bullet decodes once and hands out refcounted clones; the decode
        // is deliberately not hoisted into a local here, because the cache is the
        // shared one every sink reads and a second cache beside it is the drift this
        // project keeps paying for.
        let markers: Vec<ItemMarker> = items
            .iter()
            .enumerate()
            .map(|(n, item)| {
                list_marker_sprite(item.task, start, list_depth, &self.theme.sprites)
                    .and_then(crate::sprite::surface)
                    // A themed TICK makes the task box a picture too: a box with a glyph
                    // inside it cannot be one text run either (TDD 18.63).
                    .or_else(|| self.task_boxes.for_item(item.task, start, self.theme))
                    .map_or_else(
                        || {
                            let ink = list_marker_ink(item.task, start, list_depth, self.theme);
                            if let Some(character) =
                                task_box(item.task, list_depth, &self.theme.list_glyphs)
                            {
                                return ItemMarker::TaskBox {
                                    ink: TaskBoxInk {
                                        face: self.box_face.clone(),
                                        character,
                                        ink,
                                        ascent,
                                    },
                                    width: super::boxface::WIDTH_PT + space,
                                };
                            }
                            let markup = list_marker_markup(
                                item.task,
                                start,
                                n,
                                list_depth,
                                &self.theme.list_glyphs,
                                ink,
                            );
                            let layout = self.marker_layout(markup.trim_end());
                            let width = pango_to_pt(layout.extents().1.width()) + space;
                            ItemMarker::Text { layout, width }
                        },
                        ItemMarker::Picture,
                    )
            })
            .collect();
        // The items' text is one column, with room to its left for the widest marker: a long
        // number would otherwise stand in the page's margin, or on a quote's bar.
        let item_indent = indent
            + markers
                .iter()
                .map(|marker| marker.room(row_height))
                .fold(px_to_pt(self.theme.metrics.list_step), f64::max);
        for (item, marker) in items.iter().zip(markers) {
            // Where this item's first line will land, recorded BEFORE any block is laid
            // out. The sprite used to be attached inside the "first block is a paragraph
            // or a heading" branch, so an item beginning with a fenced code block or a
            // nested list — ordinary Markdown, reachable and untested — decoded its
            // sprite, discarded it, and rendered with NO marker at all, glyph or picture.
            let first_line = self.lines.len();
            // The marker is no part of the item's text: all of the item, a wrapped line and
            // a second paragraph too, begins where its first line does (TDD 25.3c).
            let mut blocks = item.blocks.as_slice();
            match blocks.split_first() {
                Some((Block::Paragraph(inlines), rest))
                    if !inlines.iter().any(super::decide::contains_image) =>
                {
                    self.item_paragraph(inlines, doc, item_indent, quote);
                    blocks = rest;
                }
                _ => {}
            }
            for block in blocks {
                self.block(block, doc, item_indent, quote, list_depth);
            }
            if self.lines.len() == first_line {
                // Nothing of the item reached the page, so its marker is all there is of it.
                self.item_paragraph(&[], doc, item_indent, quote);
            }
            let text_x = self.indent_on_page(item_indent);
            let Some(line) = self.lines.get_mut(first_line) else {
                continue;
            };
            let (ink, x) = match marker {
                ItemMarker::Text { layout, width } => (MarkerInk::Text(layout), text_x - width),
                ItemMarker::TaskBox { ink, width } => (MarkerInk::TaskBox(ink), text_x - width),
                ItemMarker::Picture((surface, nw, nh)) => {
                    // A square at the row's own height, so the marker tracks the text size
                    // with no metric of its own — the same relationship the drawn gutter's
                    // marker box has to its row. The row is one of prose at most: a table's
                    // or a picture's height is no size for a marker.
                    let size = line.height.clamp(1.0, row_height);
                    // Half the marker's own side as the gap to the text: derived from the
                    // thing being drawn rather than stated, so it tracks the row height at
                    // any page size and adds no literal to a file POLICY forbids them in.
                    let gap = size * PICTURE_GAP;
                    let image = MarkerImage {
                        surface,
                        natural: (nw, nh),
                        size,
                    };
                    (MarkerInk::Image(image), text_x - size - gap)
                }
            };
            // Before those of the items inside this one, as they are read.
            line.markers.insert(
                0,
                GutterMarker {
                    ink,
                    x,
                    quoted: quote.is_some(),
                },
            );
            // A horizontal rule is thinner than the marker beside it.
            line.height = line.height.max(row_height);
            let height = line.height;
            // The theme's own space between list items (TDD 18.26), whatever the item
            // begins with; a heading asks for more.
            if let Some(fragment) = self.fragments.get_mut(first_line) {
                fragment.height = height;
                fragment.space_before = fragment
                    .space_before
                    .max(px_to_pt(self.theme.metrics.list_item_gap));
            }
        }
    }

    /// A list marker as one line of its own.
    fn marker_layout(&self, marker: &str) -> pango::Layout {
        self.layout_of(
            marker,
            LayoutSpec {
                width_pt: None,
                size_pt: BASE_PT,
                weight: PANGO_WEIGHT_NORMAL,
                family: None,
                align: pango::Alignment::Left,
            },
        )
    }

    /// The prose a list item begins with.
    fn item_paragraph(
        &mut self,
        inlines: &[Inline],
        doc: &ExportDoc,
        indent: f64,
        quote: Option<QuoteRef>,
    ) {
        let inks = self.inks(None, quote.as_ref());
        let text = inline_markup(inlines, doc, self.theme, inks);
        self.paragraph(
            &text,
            ParagraphSpec {
                family: None,
                // The theme's own space between list items (TDD 18.26), converted from
                // design-time pixels. It was the flat `BLOCK_GAP_PT`, so `list_item_gap`
                // reached the preview and the HTML sink and expressed nothing here — a
                // literal styling value in a sink, which TDD 25.9 calls a defect outright.
                space_above: px_to_pt(self.theme.metrics.list_item_gap),
                space_below: 0.0,
                size_pt: BASE_PT,
                weight: PANGO_WEIGHT_NORMAL,
                indent,
                quote,
                keep_with_next: false,
                right_inset: 0.0,
            },
        );
    }
}

/// Those of `attributes` that reach into `bytes` of their text, placed for a text that
/// begins with `lead` bytes of its own and then holds those.
fn attributes_of(
    attributes: &[pango::Attribute],
    bytes: std::ops::Range<usize>,
    lead: usize,
) -> pango::AttrList {
    let list = pango::AttrList::new();
    for attribute in attributes {
        let start = (attribute.start_index() as usize).max(bytes.start);
        let end = (attribute.end_index() as usize).min(bytes.end);
        if start < end {
            let mut attribute = attribute.clone();
            attribute.set_start_index((start - bytes.start + lead) as u32);
            attribute.set_end_index((end - bytes.start + lead) as u32);
            list.insert(attribute);
        }
    }
    list
}

/// The gap between a pictured marker and its item's text, in sides of the marker.
const PICTURE_GAP: f64 = 0.5;

/// What stands beside a list item's first line.
enum ItemMarker {
    /// A picture, and its natural size.
    Picture((gtk::cairo::ImageSurface, f64, f64)),
    /// A glyph or a numeral, `width` points wide with the space after it.
    Text { layout: pango::Layout, width: f64 },
    /// A task's box, `width` points wide with the space after it.
    TaskBox { ink: TaskBoxInk, width: f64 },
}

impl ItemMarker {
    /// The room it takes beside its item's text, on a row `row_height` points tall.
    fn room(&self, row_height: f64) -> f64 {
        match self {
            Self::Picture(_) => row_height * (1.0 + PICTURE_GAP),
            Self::Text { width, .. } | Self::TaskBox { width, .. } => *width,
        }
    }
}

/// The size, in points, an image is laid out at: the intrinsic pixels, or an `<img>`'s
/// declared size by the preview's own rule at zoom 1 ([`declared_extent`], TDD 2.21b),
/// then contained — never wider than the column, never taller than a page.
fn drawn_size_pt(
    nat_w: f64,
    nat_h: f64,
    declared: Option<crate::renderer::DeclaredSize>,
    available: f64,
    limit_h: f64,
) -> (f64, f64) {
    let (mut w, mut h) = match declared {
        Some(_) => {
            let e = crate::renderer::image::declared_extent(
                nat_w.round() as i32,
                nat_h.round() as i32,
                declared,
                1.0,
            );
            (f64::from(e.w) * PT_PER_PX, f64::from(e.h) * PT_PER_PX)
        }
        None => (nat_w * PT_PER_PX, nat_h * PT_PER_PX),
    };
    let scale = (available / w).min(limit_h / h).min(1.0);
    w *= scale;
    h *= scale;
    (w, h)
}

mod inks;
mod table;

#[cfg(test)]
mod drawn_size_tests {
    use super::drawn_size_pt;
    use crate::renderer::DeclaredSize as D;

    /// TDD 2.21b — a declared width sizes the PDF image (aspect kept), the page clamp
    /// still applies, and an undeclared image is unchanged.
    #[test]
    fn a_declared_width_sizes_the_image_and_the_page_still_clamps_it() {
        let d = |width, height| Some(D { width, height });
        // 400x200 px natural: 100 px wide -> 75 pt x 37.5 pt.
        assert_eq!(
            drawn_size_pt(400.0, 200.0, d(Some(100), None), 500.0, 700.0),
            (75.0, 37.5)
        );
        assert_eq!(
            drawn_size_pt(400.0, 200.0, d(None, Some(100)), 500.0, 700.0),
            (150.0, 75.0)
        );
        // Wider than the column: clamped, aspect kept.
        assert_eq!(
            drawn_size_pt(400.0, 200.0, d(Some(5000), None), 300.0, 700.0),
            (300.0, 150.0)
        );
        assert_eq!(
            drawn_size_pt(400.0, 200.0, None, 500.0, 700.0),
            (300.0, 150.0)
        );
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod comment_tests;

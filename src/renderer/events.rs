//! `Renderer::process` — the top-level pulldown-cmark `Event` dispatcher. Start/End
//! tags route to [`super::start`] / [`super::end`]; text/code/breaks/rules are
//! handled inline here.

use super::scan::{script_tag, Script};
use super::Renderer;
use gtk::prelude::*;
use pulldown_cmark::{Event, Tag, TagEnd};

/// Is this an event carrying raw HTML, or the block wrapper around one?
///
/// The predicate is stated once, here, because it is the boundary of the collapse
/// suppression above: get it wrong in the narrow direction and a disclosure never
/// closes; wrong in the wide direction and collapsed content renders anyway.
fn is_raw_html(ev: &Event) -> bool {
    matches!(
        ev,
        Event::Html(_)
            | Event::InlineHtml(_)
            | Event::Start(Tag::HtmlBlock)
            | Event::End(TagEnd::HtmlBlock)
    )
}

/// Is this the opening or closing of a container: a quote, a list or an item?
///
/// These are the only constructs that can hold one of a disclosure's two tags and not
/// the other, so a collapsed body may hide one end of them and show the other. **The walk
/// therefore keeps them whether or not their content is hidden**; a hidden one writes
/// nothing. Skipping one end with the body left the renderer inside a list or quote the
/// document had closed, or closing one it had never opened.
pub(crate) fn is_container(ev: &Event) -> bool {
    matches!(
        ev,
        Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::Item)
            | Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item)
    )
}

impl Renderer {
    /// **Does this event reach the buffer at all, or is it part of an image's alt
    /// text?**
    ///
    /// An image's alt subtree contributes NOTHING to the render: the picture — or
    /// the broken-image placeholder standing in for it — is what the reader sees in
    /// its place, so every event from `Start(Image)` to its matching `TagEnd::Image`
    /// is dropped. Suppressing the whole subtree rather than its `Text` events alone
    /// is the point: an alt is inline Markdown, so it also arrives as `Code` (a
    /// backtick span, which used to render into the document beside the picture), as
    /// `SoftBreak`, as `InlineHtml` (an `<img>` in an alt was resolved, anchored, and
    /// with "Show Unsafe Images" on FETCHED — the same hazard as ScrAP-147's
    /// collapsed-body one), and as a nested `Start(Image)`.
    ///
    /// The image's own two tags are exempt because they are what maintains
    /// [`Self::image_alt_depth`] — `start_tag` opens the region and renders the
    /// picture, `end_tag` closes it. Stated once, here, because the build loop's
    /// per-cell copy capture must skip exactly the events this drops or a cell map
    /// counts characters no cell label holds (Document Rendering CAM rows 2 and 5).
    pub(crate) fn alt_suppressed(&self, ev: &Event) -> bool {
        self.image_alt_depth > 0
            && !matches!(
                ev,
                Event::Start(Tag::Image { .. }) | Event::End(TagEnd::Image)
            )
    }

    pub(crate) fn process(&mut self, ev: Event) {
        // Inside an image's alt text nothing but the image's own tags is acted on.
        // See `alt_suppressed` for why the whole subtree goes, not just its `Text`.
        if self.alt_suppressed(&ev) {
            return;
        }
        if is_container(&ev) {
            if matches!(ev, Event::Start(_)) {
                self.inter.containers.push(self.event_src.start);
            } else {
                self.inter.containers.pop();
            }
        }
        // A COLLAPSED disclosure's body is not rendered at all — this is the whole of
        // the collapse mechanism. Nothing is hidden, tagged invisible or parked
        // off-canvas; the events simply do not reach the buffer, so none of the
        // hazards that come with invisible text can exist (see `crate::fold`).
        //
        // Two exceptions must still be processed. Raw-HTML events: the `</details>`
        // that ends the suppression arrives as one, and a suppression that swallowed
        // its own terminator would eat the rest of the document. Containers: see
        // `is_container`.
        if self.inside_collapsed_body() && !is_raw_html(&ev) && !is_container(&ev) {
            return;
        }
        match ev {
            Event::Start(tag) => self.start_tag(tag),
            Event::End(end) => self.end_tag(end),

            Event::Text(t) => {
                if let Some((_, ref mut acc)) = self.code {
                    acc.push_str(&t);
                } else if self.in_table_cell() {
                    // Segmented before the cell borrow: the table is scanned per
                    // BLOCK, so the answer comes from `self`, not from `t` alone.
                    let segs = self.scripts.segments(self.event_src.start, &t);
                    let src = self.event_src.clone();
                    // Asked only where the platform names a cover face at all.
                    let face =
                        crate::platform::mark_fallback_family().and_then(|_| self.cell_family());
                    if let Some(ts) = &mut self.table {
                        let before = ts.cell_off;
                        for seg in &segs {
                            // A delimiter is source, never a glyph: it contributes
                            // no markup, no plain text and no cell offset.
                            if seg.marker {
                                continue;
                            }
                            let run = seg.text(&t);
                            // A letter whose marks the cell's face lacks is set in a face
                            // that keeps them on it, as the body's `cover_marks` sets it.
                            let esc = crate::pangospan::escape_covering_marks(run, face.as_deref());
                            // Highlight's open tag is theme-generated (`mark_open`,
                            // the cell twin of the `TagName::Mark` body tag, Document
                            // Rendering CAM row 12), so `open` is a `Cow`; the rest
                            // are static Pango tags.
                            // Superscript/highlight are theme-generated (TDD 18.18,
                            // 18.6) — `open` is a `Cow` for exactly those two branches.
                            let (open, close): (std::borrow::Cow<str>, &str) = match seg.script {
                                Script::Superscript => (
                                    super::superscript_open(&self.theme).into(),
                                    super::SUPERSCRIPT_CLOSE,
                                ),
                                Script::Subscript => (
                                    super::subscript_open(&self.theme).into(),
                                    super::SUBSCRIPT_CLOSE,
                                ),
                                Script::Strikethrough => {
                                    let (open, close) = super::strike_tags(&self.theme);
                                    (open.into(), close)
                                }
                                Script::Highlight => {
                                    (super::mark_open(&self.theme).into(), super::MARK_CLOSE)
                                }
                                Script::None => ("".into(), ""),
                            };
                            ts.cell_markup.push_str(&open);
                            ts.cell_markup.push_str(&esc);
                            ts.cell_markup.push_str(close);
                            ts.cell_plain.push_str(run);
                            ts.cell_off += run.chars().count() as i32;
                        }
                        let after = ts.cell_off;
                        if after > before {
                            // Table-cell annotation: content event for map_cleaned_highlight_to_local.
                            ts.cell_content_evs
                                .push((src.start, src.end, before, after));
                        }
                    }
                } else {
                    let segs = self.scripts.segments(self.event_src.start, &t);
                    if self.heading.is_some() {
                        // The slug mirrors the rendered text with markers dropped.
                        for seg in segs.iter().filter(|s| !s.marker) {
                            self.heading_text.push_str(seg.text(&t));
                        }
                    }
                    for seg in &segs {
                        if seg.marker {
                            continue;
                        }
                        let tag = script_tag(seg.script);
                        if let Some(name) = tag {
                            self.inter.inline_tags.push(name);
                        }
                        self.insert(seg.text(&t));
                        if tag.is_some() {
                            self.inter.inline_tags.pop();
                        }
                    }
                }
            }

            Event::Code(t) => {
                if self.in_table_cell() {
                    // The cell twin of the body tag below, from the ONE span builder
                    // both read (`pangospan::code`): a header cell's chip is tinted
                    // from the header's own fill, a body cell's from the page. It was
                    // a bare `<tt>` — monospace and no chip at all — so inline code in
                    // a table looked nothing like inline code in prose (Document
                    // Rendering CAM row 12).
                    // A body cell is transparent, so what is behind its run is
                    // whatever is behind the table: the quote panel inside a filled
                    // quote, else the page (`palette::surface_at`, the same answer
                    // the PDF and HTML sinks give).
                    let surface = if self.table.as_ref().is_some_and(|ts| ts.in_head) {
                        crate::palette::CodeSurface::TableHead
                    } else {
                        crate::palette::surface_at(&self.theme, None, self.inter.blockquote_depth)
                            .fill()
                    };
                    let span = crate::pangospan::code(self.code_chips.on(surface));
                    let face = crate::pangospan::with_script_fallback(crate::pangospan::MONOSPACE);
                    if let Some(ts) = &mut self.table {
                        let before = ts.cell_off;
                        ts.cell_markup.push_str(&span.open);
                        ts.cell_markup
                            .push_str(&crate::pangospan::escape_covering_marks(&t, Some(&face)));
                        ts.cell_markup.push_str(span.close);
                        ts.cell_plain.push_str(&t);
                        ts.cell_off += t.chars().count() as i32;
                        let after = ts.cell_off;
                        let src = self.event_src.clone();
                        ts.cell_content_evs
                            .push((src.start, src.end, before, after));
                    }
                } else {
                    if self.heading.is_some() {
                        self.heading_text.push_str(&t);
                    }
                    let start = self.end_offset();
                    self.insert(&t);
                    let si = self.buf().iter_at_offset(start);
                    let ei = self.tip();
                    // WHICH chip — decided by what is drawn behind this run, from the
                    // one precedence function every sink reads. A run inside a banded
                    // heading takes that level's chip even inside a quote; the band is
                    // the nearer surface (`palette::surface_at`).
                    let on = self.run_surface();
                    self.apply(crate::tags::TagName::CodeInline { on }, &si, &ei);
                    // Again, now the code face is on the run: `insert` decided against
                    // the page's face.
                    self.cover_marks(start, ei.offset());
                }
            }

            Event::TaskListMarker(checked) => {
                // Upgrade this item's gutter marker to a task checkbox.
                // `event_src` is the `[ ]`/`[x]` source span the future preview toggle
                // flips. The item's marker is the last one pushed (TaskListMarker is the
                // item's first inline child, so no deeper item can precede it).
                //
                // NO anchored `GtkCheckButton` is inserted: the
                // checkbox is drawn in the left gutter in Phase 2 and occupies ZERO buffer
                // chars, exactly like the bullet/number. This also drops the old anchored,
                // inert (`set_sensitive(false)`) checkbox that sat in the text flow — an
                // anchored child parked off-screen until its line validates (GTK4Rs/AP-91) and
                // part of the selection. The item's text now follows immediately.
                if let Some(m) = self.list_markers.last_mut() {
                    m.kind = crate::renderer::ListMarkerKind::Task {
                        checked,
                        src: self.event_src.clone(),
                    };
                }
            }

            // CommonMark line breaks (TDD 2.20). A single source newline inside a
            // paragraph (a SOFT break) renders as a space, so lines flow and wrap to
            // the pane; a HARD break (two trailing spaces, or a backslash) is a real
            // line break. Both stay ONE buffer char, which is what keeps the source map,
            // the waypoint map and every other buffer-offset map aligned with the
            // events they were built from.
            //
            // The space goes through `insert`, so it carries the run's inline tags
            // (a soft break inside `**bold**` or a link stays inside it). Inside a
            // heading both breaks read as a space in the slug text, the reduction the
            // outline and the export make, so `#foo-bar` lands on a setext heading
            // written across two lines.
            Event::SoftBreak => {
                if self.heading.is_some() {
                    self.heading_text.push(' ');
                }
                self.insert(" ");
            }
            Event::HardBreak if self.in_table_cell() => {
                if let Some(ts) = &mut self.table {
                    let before = ts.cell_off;
                    ts.cell_markup.push('\n');
                    ts.cell_plain.push('\n');
                    ts.cell_off += 1;
                    ts.cell_content_evs.push((
                        self.event_src.start,
                        self.event_src.end,
                        before,
                        ts.cell_off,
                    ));
                }
            }
            Event::HardBreak => {
                if self.heading.is_some() {
                    self.heading_text.push(' ');
                }
                self.newline();
            }

            // Raw block HTML arrives line-by-line between `Tag::HtmlBlock` start/end
            // (start.rs / end.rs); accumulate each line so the whole block is parsed
            // once, at its close, as a `<picture>`/`<img>` image or dropped. Guard on
            // `in_html_block` so a stray `Html` event outside a block can't leak.
            // TOTAL, not guarded: an arm whose guard fails falls through to the
            // catch-all, so while a `_ => {}` existed a block-HTML event arriving
            // with `in_html_block` false was dropped in complete silence. There is
            // no catch-all now, and there is no guard either.
            Event::Html(t) => {
                if self.in_html_block {
                    self.html_lines
                        .push(self.html_acc.len(), self.event_src.clone());
                    self.html_acc.push_str(&t);
                } else {
                    // Block HTML outside a block: pulldown always brackets these
                    // with `Tag::HtmlBlock`, so this is a parser-shape surprise
                    // rather than a document one.
                    self.dropped_construct("a block-HTML event outside an HTML block");
                }
            }
            // Inline raw HTML (mid-paragraph, e.g. a bare `<img …>`, or the separate
            // tags of a single-line `<picture>`): feed each tag through the IMAGE
            // scanner alone, which honours the `<picture>` grouping carried across
            // events. Everything else — a `<details>` a paragraph merely mentions
            // included — is dropped (sanitize by omission), and `feed_inline_html`
            // carries why declining the disclosure scanner here is a contract with
            // `disclosure::scan_document` rather than a shortcut. ScrAP-147 / TDD 2.23.
            Event::InlineHtml(t) => self.feed_inline_html(&t),

            Event::Rule => {
                self.block_sep();
                // A theme may tile a sprite across the rule instead of colouring it
                // (TDD 18.31), and unlike every other sprite-vs-flat pair in this
                // vocabulary the two cannot be one widget: the flat rule is a stock
                // `GtkSeparator` filled by generated CSS, and a GTK CSS `url()` cannot
                // reach a sprite compiled into the binary (ScrAP-324). The `else` arm
                // below is therefore byte-for-byte the code that was here before this
                // key existed — "unstated ⇒ unchanged" by construction, not by care.
                let theme = crate::theme::active();
                // The engine decides which of the rule's two appearances applies
                // (`theme::Fill`); this site renders the answer. A sprite that will
                // not decode falls through to the stock separator, which the theme's
                // own `rule_color` styles through generated CSS — degrading, not
                // erasing.
                let rule_sprite = theme.rule_decor().sprite;
                let rule_tile = rule_sprite.and_then(crate::sprite::texture);
                let sep: gtk::Widget = match rule_tile {
                    // The reference rides along so an animated tile plays (TDD 27.9).
                    Some(tex) => {
                        crate::widgets::rule::SpriteRule::new(tex, rule_sprite.cloned()).upcast()
                    }
                    None => gtk::Separator::new(gtk::Orientation::Horizontal).upcast(),
                };
                // NO initial width_request: it must NOT start over-wide, or an
                // Automatic preview scroller churns from frame 1 and the view never
                // gets a clean allocation (GTK4Rs/AP-23). `CodePreviewView::size_allocate`
                // grows it to the live content column before the first paint.
                //
                // Unfilled, a rule is a STOCK GtkSeparator — the only anchored widget the
                // app doesn't build itself, and therefore the surface most likely to stay
                // system-coloured on a reading page. It carries a class so the generated
                // theme CSS can recolour it (it has no tag and no snapshot of ours to
                // theme through). The class goes on either widget so the two answer the
                // same selector; the sprite one paints itself and takes nothing from that
                // rule. Their margins are a themed decoration metric scaled by the live
                // zoom like every other.
                sep.add_css_class("scrib-rule");
                let space = crate::theme::px(theme.metrics.rule_space, self.zoom);
                sep.set_margin_top(space);
                sep.set_margin_bottom(space);
                let mut iter = self.tip();
                let anchor = self.buf().create_child_anchor(&mut iter);
                // Inset a rule nested in a list/blockquote by its enclosing content margin
                // so it fills `content − inset`, not the whole column — an indented rule
                // sized to the full column overflows by the indent → spurious Automatic
                // h-scrollbar → GTK4Rs/AP-22/23 churn (GTK4Rs/AP-23a). 0 at top level.
                self.width_bounded.push((sep.clone(), self.block_inset()));
                self.push_anchored(anchor, sep.upcast());
                self.inter.trailing_newlines = 0;
                self.inter.at_start = false;
                self.newline();
            }

            // Inert BY OPTION, spelled out rather than swept into a `_`.
            // `normalize::md_options` enables neither MATH nor FOOTNOTES, so
            // pulldown never emits these and the source text arrives as literal
            // `Text` — which is the visible degradation ScrAP-78 is about. Listing
            // them keeps the match exhaustive, so adding an option without adding a
            // handler stops compiling instead of silently rendering nothing.
            Event::InlineMath(_) => self.dropped_construct("inline math"),
            Event::DisplayMath(_) => self.dropped_construct("display math"),
            Event::FootnoteReference(_) => self.dropped_construct("a footnote reference"),
        }
    }
}

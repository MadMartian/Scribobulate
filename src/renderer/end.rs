//! `Renderer::end_tag` — the block/inline CLOSE handler: heading slug + newline,
//! blockquote range/per-line tag, list count + hanging-indent, code-block flush,
//! the table-cell label build and table anchoring, and the
//! inline-tag pops.

use super::Renderer;
use crate::widgets::table::{
    cell_markup_label, make_cell_selectable, ScribTableWidget, LINK_MARKUP_CLOSE,
};
use gtk::prelude::*;
use pulldown_cmark::TagEnd;

impl Renderer {
    pub(super) fn end_tag(&mut self, end: TagEnd) {
        match end {
            TagEnd::Heading(level) => {
                // Compute this heading's anchor slugs (GitHub's, and the emoji-free
                // alias) and record its position so `#slug` links can scroll here.
                let slugs = self.inter.slugger.next(&self.heading_text);
                self.headings.push((slugs, self.inter.heading_start));
                self.insert_heading_marker(crate::theme::heading_slot(level as u8));
                // …and its EXTENT, for the drawn band (TDD 18.25). Recorded BEFORE the
                // terminating newline, so the span covers the heading's content only —
                // the same content-not-separator discipline the blockquote range below
                // follows, and what keeps a band from reaching into the blank line after
                // the heading.
                self.heading_spans.push(crate::renderer::HeadingSpan {
                    span: crate::span::BufferSpan::new(self.inter.heading_start, self.end_offset()),
                    // h5 and h6 share the deepest slot, the same fold `emit.rs`
                    // applies when it picks the heading's tag — the same call, so
                    // they cannot disagree about it.
                    level_index: crate::theme::heading_slot(level as u8),
                });
                self.newline();
                self.heading = None;
            }
            // Close any inline `<picture>` left open within this paragraph (its tags
            // arrive as separate InlineHtml events; a malformed/unclosed one is
            // flushed here so it can't swallow later content). No-op otherwise.
            TagEnd::Paragraph => self.flush_open_picture(),
            TagEnd::BlockQuote(_) => {
                // This level itself, BEFORE it is closed.
                let quote = self.quote_place();
                self.inter.blockquote_depth = self.inter.blockquote_depth.saturating_sub(1);
                if let Some(super::OpenQuote { start, .. }) = self.inter.blockquote_starts.pop() {
                    // Close THIS level: apply its depth's margin tag and record its range
                    // so the preview view draws that level's accent bar over it in
                    // snapshot_layer (the proven, never-flickers code-block pattern — no
                    // anchored widget). The text is already in the buffer with its inline
                    // tags, so it is selectable and its links work.
                    //
                    // Every level tags its OWN range, and an inner line therefore ends up
                    // carrying every enclosing level's tag. That is deliberate and needs
                    // no per-line depth arithmetic: `bq-{depth}` is registered
                    // deepest-last, so the deepest tag on a line is the highest-priority
                    // one and GTK resolves the margin to that level's indent (tags.rs).
                    //
                    // Apply the tag to each logical line's CONTENT ONLY, EXCLUDING the
                    // terminating '\n's — NOT one continuous apply over the whole range.
                    // A continuous multi-paragraph tag leaves the MIDDLE lines with no tag
                    // toggle inside them, and GtkTextView's `one_style_cache`
                    // (gtktextlayout.c get_style) then reuses the previous line's style and
                    // DROPS the left-margin on those lines — a width-dependent layout
                    // artifact (researcher-sourced, GTK 4.6.9; GTK4Rs/AP-72). Leaving each
                    // '\n' untagged breaks the btree's same-tag run so every line's margin
                    // is rebuilt. (The `\n`s carry no visible glyph, so excluding them
                    // costs nothing.)
                    let end = self.end_offset();
                    // Step the start PAST the separator newlines that stand between the
                    // parent's last line and this level's first one.
                    //
                    // Only an OUTERMOST quote gets a `block_sep()` at `Tag::BlockQuote`
                    // (`start.rs`), so only its recorded start already sits at a line
                    // start. A nested level records the offset it is opened at — which is
                    // the END of whatever the parent last wrote — and the newlines that
                    // move it onto its own line are inserted afterwards, by the first
                    // block INSIDE it (a paragraph's own `block_sep`). The span therefore
                    // opened one line too high, and since the bar is drawn from
                    // `span_card_y_extent`'s line yrange, the inner bar visibly overlapped
                    // the parent's last line and the blank line under it — in every theme,
                    // sprite or flat.
                    //
                    // Normalising HERE rather than emitting a separator at
                    // `Tag::BlockQuote` is deliberate: it inserts no text, so it cannot
                    // change the rendered layout, and it is indifferent to WHICH block
                    // opens the nested level (a paragraph `block_sep`s, a nested list
                    // inside a list emits a single `newline`). Only `block_sep`/`newline`
                    // can sit in that gap, so skipping '\n' skips exactly the separator
                    // and stops at the first real character.
                    //
                    // '\n' alone is enough on EVERY platform, and that is not an
                    // assumption about the host's line endings: the separator is
                    // `newline()`'s own hardcoded "\n", never a byte copied out of the
                    // document. A CRLF document renders to the byte-identical buffer
                    // because pulldown-cmark does not carry a line terminator into a
                    // text event, which is also why `lineendings.rs` states its rule at
                    // the two doors documents arrive by and never at a parse site.
                    // Guarded, not assumed — `preview::build`'s nested-quote test
                    // renders the LF and CRLF twins and compares both.
                    let start = (start..end)
                        .find(|&off| self.buf().iter_at_offset(off).char() != '\n')
                        .unwrap_or(end);
                    if end > start {
                        self.apply_tag_per_line(
                            crate::tags::TagName::Blockquote { depth: quote.depth },
                            start,
                            end,
                        );
                        self.blockquote_ranges.push(crate::span::QuoteSpan {
                            span: crate::span::BufferSpan::new(start, end),
                            quote,
                        });
                        // The quote's own ink (TDD 18.29) is a property of the QUOTE, not of
                        // a level, so it rides one pass over the OUTERMOST range on its own
                        // LOWEST-priority tag — a link, heading or `==mark==` inside the
                        // quote keeps its colour (`tags::TagName::BlockquoteInk`). Applying
                        // it per level instead would re-ink nested text once per enclosing
                        // level for no visible difference. The tag carries no foreground
                        // unless the theme states one.
                        //
                        // Only ever over the range this close recorded: a quote that wrote
                        // nothing has none, and re-inking an earlier quote's range once per
                        // such quote costs the square of the document's size.
                        if quote.depth == 1 {
                            self.apply_tag_per_line(
                                crate::tags::TagName::BlockquoteInk,
                                start,
                                end,
                            );
                        }
                    }
                }
            }
            TagEnd::List(_) => {
                self.inter.lists.pop();
            }
            TagEnd::Item => {
                if let Some(Some(n)) = self.inter.lists.last_mut() {
                    *n += 1;
                }
                // Apply the uniform per-level content-margin tags over the complete item
                // span, PER LINE (the '\n's left untagged, GTK4Rs/AP-72/GTK4Rs/AP-72). The first logical
                // line gets the inter-item gap; every later logical line (each hard-broken
                // source line — breaks are real newlines again — and any loose continuation
                // paragraph) shares the same absolute left-margin with indent=0. Depth is
                // self.inter.lists.len() at this point (inner list already popped if this item
                // contained a nested list).
                if let Some(start) = self.inter.item_starts.pop() {
                    let end = self.end_offset();
                    // An item that produced NO content — a bullet / number / checkbox with
                    // nothing after it (`- `, `1. `, `- [ ]`) — draws no gutter marker: the
                    // marker renders only when the item has text/content, exactly as an empty
                    // bullet or number shows nothing. Drop the marker this item pushed at
                    // Tag::Item. It is guaranteed to be `list_markers.last()`: an empty item
                    // (end == start) inserted no buffer text, so it can hold no surviving
                    // nested item's marker after its own (a non-empty descendant would have
                    // advanced the offset; an empty descendant already dropped its own marker).
                    // The `first_line` guard keeps the pop honest against that invariant.
                    if end == start {
                        if self
                            .list_markers
                            .last()
                            .is_some_and(|m| m.first_line == start)
                        {
                            self.list_markers.pop();
                        }
                    } else {
                        self.apply_list_item_per_line(self.inter.lists.len(), start, end);
                    }
                }
            }
            TagEnd::CodeBlock => {
                if let Some((lang, text)) = self.code.take() {
                    self.insert_code_block(&lang, &text);
                }
            }
            TagEnd::TableCell => {
                if let Some(ts) = &mut self.table {
                    ts.in_cell = false;
                    // What the delimiter row said about THIS cell's column.
                    let align = htmlmark::table::column_align(&ts.aligns, ts.col);
                    // Table-cell annotation: paint CriticMarkup claim highlights into the cell label.
                    if !self.ann_highlights.is_empty() {
                        // A header cell has a fill of its own; a body cell is judged
                        // against the page.
                        let suggestions = self.suggestion_inks.on(if ts.in_head {
                            crate::palette::CodeSurface::TableHead
                        } else {
                            crate::palette::CodeSurface::Page
                        });
                        ts.cell_markup = Self::finalize_cell_markup(
                            &ts.cell_markup,
                            &ts.cell_plain,
                            &ts.cell_content_evs,
                            &self.cleaned,
                            &self.scripts,
                            &self.ann_highlights,
                            &|style| super::claim_open(style, &self.theme, suggestions),
                        );
                    }
                    // Every cell is a selectable GtkLabel with Pango markup for
                    // bold/italic/links — a cell that is nothing but a link included.
                    // A link is then only its caption: the rest of the cell is text,
                    // and the caption itself can be swiped and copied without
                    // following it (TDD 2.9a). Built through the cell seam, which
                    // owns the `activate-link` containment gate — a cell's `<a href>`
                    // is a real link (GTK4Rs/AP-239) and its default handler would
                    // otherwise `gtk_show_uri` the raw href.
                    // Cells WRAP (WordChar breaks even a long token) and top-align;
                    // the custom ScribTableWidget measures and lays them out (it never
                    // re-measures at validation, so they never re-arm the GTK4Rs/AP-23
                    // blank).
                    let label = cell_markup_label(&ts.cell_markup);
                    label.set_xalign(align.xalign());
                    // Fill (not Start) so the cell's CSS border spans the FULL row
                    // height even when a sibling cell wraps taller; yalign 0 keeps this
                    // cell's text aligned to the top.
                    label.set_valign(gtk::Align::Fill);
                    label.set_yalign(0.0);
                    // Selectable through the seam that makes a drag select rather than
                    // drag the text out of the cell.
                    make_cell_selectable(&label);
                    // Selectable means copyable, and GTK's own Copy publishes a
                    // pasteboard promise on macOS (livelock-prone on GTK 4.22).
                    crate::clipboard::wire_eager_copy_for_label(&label);
                    label.set_wrap(true);
                    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
                    label.add_css_class("cell");
                    if ts.in_head {
                        label.add_css_class("cell-head");
                    }
                    let cell_widget: gtk::Widget = label.upcast();
                    if let Some(row) = ts.rows.last_mut() {
                        row.push(cell_widget);
                    }
                    ts.cell_markup.clear();
                    ts.cell_plain.clear();
                    ts.cell_content_evs.clear();
                    ts.cell_off = 0;
                    ts.col += 1;
                }
            }
            TagEnd::TableHead => {}
            TagEnd::TableRow => {}
            TagEnd::Table => {
                if let Some(ts) = self.table.take() {
                    // Build the custom churn-free table widget from the collected rows
                    // and anchor it. It holds the real selectable label/link cells but,
                    // unlike a GtkGrid, reports a CACHED size independent of GTK's
                    // validation `for_size` and never re-measures its cells at a steady
                    // width — so the line-validator's re-measure on a far scroll can
                    // never re-arm the "snapshot without a current allocation" blank
                    // (GTK4Rs/AP-23, researcher-verified contract). Its bound width is set to
                    // the live viewport column by CodePreviewView (registered in
                    // `tables`); until then it is 0×0 and grows on the first allocation.
                    let table = ScribTableWidget::new(ts.rows);
                    if self.run_surface() == crate::palette::CodeRunSurface::Quote {
                        table.add_css_class(crate::widgets::table::ON_QUOTE_PANEL);
                    }
                    // A table nested in a list item / blockquote starts at the enclosing
                    // block's indented content margin, not the view's content edge; record
                    // that inset so the view fits it into `content − inset` and it never
                    // goes over-wide → no spurious Automatic h-scrollbar (GTK4Rs/AP-23a).
                    // Zero for a top-level table.
                    table.set_bound_inset(self.block_inset());
                    let mut iter = self.tip();
                    let anchor = self.buf().create_child_anchor(&mut iter);
                    self.tables.push(table.clone());
                    self.push_anchored(anchor, table.upcast());
                    // Anchor char is not a newline; reset so block_sep inserts \n\n after.
                    self.inter.trailing_newlines = 0;
                    self.inter.at_start = false;
                }
            }
            TagEnd::Strong => {
                if self.in_table_cell() {
                    if let Some(ts) = &mut self.table {
                        ts.cell_markup.push_str(super::BOLD_CLOSE);
                    }
                } else {
                    self.inter
                        .inline_tags
                        .retain(|&t| t != crate::tags::TagName::Bold);
                }
            }
            TagEnd::Emphasis => {
                if self.in_table_cell() {
                    if let Some(ts) = &mut self.table {
                        ts.cell_markup.push_str("</i>");
                    }
                } else {
                    self.inter
                        .inline_tags
                        .retain(|&t| t != crate::tags::TagName::Italic);
                }
            }
            TagEnd::Strikethrough => {
                if self.in_table_cell() {
                    let (_open, close) = super::strike_tags(&self.theme);
                    if let Some(ts) = &mut self.table {
                        ts.cell_markup.push_str(close);
                    }
                } else {
                    self.inter
                        .inline_tags
                        .retain(|&t| t != crate::tags::TagName::Strike);
                }
            }
            TagEnd::Superscript => {
                if self.in_table_cell() {
                    if let Some(ts) = &mut self.table {
                        ts.cell_markup.push_str(super::SUPERSCRIPT_CLOSE);
                    }
                } else {
                    self.inter
                        .inline_tags
                        .retain(|&t| t != crate::tags::TagName::Superscript);
                }
            }
            TagEnd::Subscript => {
                if self.in_table_cell() {
                    if let Some(ts) = &mut self.table {
                        ts.cell_markup.push_str(super::SUBSCRIPT_CLOSE);
                    }
                } else {
                    self.inter
                        .inline_tags
                        .retain(|&t| t != crate::tags::TagName::Subscript);
                }
            }
            TagEnd::Link => {
                if self.in_table_cell() {
                    if let Some(ts) = &mut self.table {
                        ts.cell_markup.push_str(LINK_MARKUP_CLOSE);
                    }
                } else {
                    if let Some((start_off, url)) = self.inter.link_start.take() {
                        self.links.push((start_off, self.end_offset(), url));
                    }
                    self.inter
                        .inline_tags
                        .retain(|t| !matches!(t, crate::tags::TagName::Link { .. }));
                }
            }
            TagEnd::Image => {
                // End of an image: its alt subtree is done. A NESTED image's end closes
                // only its own level — the outer image's alt runs on past it, which is
                // what a plain flag got wrong (it spilled the outer alt's tail into the
                // document).
                self.image_alt_depth = self.image_alt_depth.saturating_sub(1);
            }
            // The raw HTML block is complete: feed its accumulated body (block HTML
            // arrives line-by-line in `html_acc`, events.rs) through the scanner,
            // rendering any `<picture>`/`<img>` images, else dropped (sanitize by
            // omission), and flushing a `<picture>` a malformed block left open.
            // See ScrAP-147 / TDD 2.23.
            // TOTAL, not guarded, for the reason `events.rs`'s twin gives — and here
            // a failed guard was worse than a dropped event: it left `in_html_block`
            // true and `html_acc` holding stale bytes, which the next block would
            // then inherit.
            TagEnd::HtmlBlock => {
                if self.in_html_block {
                    self.in_html_block = false;
                    let html = std::mem::take(&mut self.html_acc);
                    self.feed_html_block(&html);
                } else {
                    self.dropped_construct("an HTML-block close with no open block");
                }
            }

            // Inert BY OPTION, matching `start.rs`'s arms one for one — the two
            // halves of one construct's absence, so neither can be added without the
            // other.
            TagEnd::FootnoteDefinition => self.dropped_construct("a footnote definition"),
            TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition => self.dropped_construct("a definition list"),
            TagEnd::MetadataBlock(_) => self.dropped_construct("a metadata block"),
        }
    }
}

/// The one hop in the link-containment gate that static review could not settle.
///
/// Every table cell is a `GtkLabel` built through [`cell_markup_label`] from a **raw
/// document href** (`end_tag`, `TagEnd::TableCell`). Its `activate-link` handler
/// routes through the preview's link activation, which refuses anything outside
/// `http`/`https`/`mailto` — so `file:///etc/passwd` in a table cell is refused
/// *there*. But `GtkLabel`'s own **default handler** calls `gtk_show_uri` with the
/// raw URI, gate and all bypassed. Whether that default handler runs is decided
/// entirely by our handler returning [`glib::Propagation::Stop`].
///
/// A code reviewer cannot settle that from this repository: it is a claim about
/// GObject emission order and GTK's signal flags, not about our code. The tests
/// below settle it by measurement, each guard paired with a control that proves its
/// oracle discriminates.
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use gtk::glib;
    use gtk::prelude::*;

    /// A string that is deliberately **not a valid URI**, so that when the default
    /// handler DOES run it is refused inside GTK and no launch ever reaches the
    /// platform. The control test below lets the default handler run on purpose,
    /// and must not have side effects off this process.
    ///
    /// The refusal is an explicit early return, not a hope about what an unhandled
    /// scheme does. The label's default handler declines first outside a window (see
    /// the control below); were it ever to launch, GTK 4.10+ hands the URI to
    /// `gtk_uri_launcher_launch`, whose second statement is
    ///
    /// ```text
    /// if (!g_uri_is_valid (self->uri, G_URI_FLAGS_NONE, &error))
    ///   { g_task_return_new_error (...); g_object_unref (task); return; }
    /// ```
    ///
    /// (MEASURED, gtk-4.22.4 `gtk/gtkurilauncher.c:333`) — it returns before
    /// `gtk_show_uri_full`, so nothing is handed to the desktop, the shell or
    /// LaunchServices. This string has
    /// no `:` at all, hence no scheme, which is the first thing `g_uri_is_valid`
    /// rejects.
    ///
    /// # Why not "a scheme nobody has registered"
    ///
    /// That was the previous constant, and its safety claim was **false on
    /// Windows**. The shell answers an *unregistered* scheme by presenting a modal
    /// "You'll need a new app to open this" chooser, hosted by a different process,
    /// so it outlived the test binary, held foreground focus (silently swallowing
    /// keystrokes aimed at any later driven UI run), ignored `WM_CLOSE` and Escape,
    /// and offered OK beside an already-ticked "Always use this app" — one stray
    /// click from writing a scheme handler into `HKCU`. It was invisible from Linux
    /// because the failure mode there is a `g_warning` and nothing else.
    ///
    /// The lesson generalises past this constant: "no handler is registered for X"
    /// is a claim about every machine the tests will ever run on, and no test can
    /// hold it. "GTK refuses to launch X" is a claim about GTK, which is in the
    /// repository's own dependency set — and [`the_probe_uri_is_one_gtk_refuses_to_launch`]
    /// asserts it on every platform, every run, so the property cannot rot back into
    /// a comment.
    const INERT_URI: &str = "scribobulate-probe/deliberately-not-a-uri";

    /// The safety property [`INERT_URI`] rests on, asserted rather than asserted-in-prose.
    ///
    /// `gtk_uri_launcher_launch` refuses an invalid URI before it reaches any
    /// platform launcher, so an invalid probe cannot open anything on the machine
    /// running the tests. This is the enforcement mechanism for that claim (POLICY
    /// § Typed GTK seams — "no promotion without its enforcement mechanism"): if a
    /// later edit makes the constant a *real* URI, this fails here instead of on
    /// somebody's desktop.
    #[gtktest::test]
    fn the_probe_uri_is_one_gtk_refuses_to_launch() {
        assert!(
            glib::Uri::is_valid(INERT_URI, glib::UriFlags::NONE).is_err(),
            "INERT_URI must be a URI that `g_uri_is_valid` REJECTS — that refusal, \
             inside gtk_uri_launcher_launch, is the only thing stopping the control \
             test below from handing {INERT_URI} to the desktop/shell of whatever \
             machine is running these tests"
        );
    }

    /// CONTROL — the oracle discriminates.
    ///
    /// A cell is a `GtkLabel`, whose `activate-link` default handler is bypassable and
    /// has no `:visited` property to watch. The oracle instead is the
    /// **emission's own return value**, which works because `gtk_label_activate_link`
    /// declines outright when the label is not inside a `GtkWindow`
    /// (`gtklabel.c:2087-2088`, an early `return FALSE`) — as it is not here.
    ///
    /// So on a bare label with no handler of ours, emission reaches that default and
    /// returns FALSE. That is what makes the TRUE in the guard below evidence of
    /// anything: the accumulator is `_gtk_boolean_handled_accumulator`
    /// (`gtklabel.c:2274`), which halts emission at the first TRUE, so a TRUE can only
    /// have come from a handler that ran *before* the default and stopped it.
    #[gtktest::test]
    fn a_bare_labels_default_activate_link_handler_declines_outside_a_window() {
        let label = gtk::Label::new(None);
        let handled: bool = label.emit_by_name("activate-link", &[&INERT_URI]);
        assert!(
            !handled,
            "CONTROL FAILED: an unparented GtkLabel's default activate-link handler \
             reported the link as handled, so a `true` from the guard below would say \
             nothing about whose handler produced it. Do not trust that test until \
             this one passes."
        );
    }

    /// GUARD — a cell's `<a href>` cannot reach `gtk_show_uri`.
    ///
    /// Without the cell seam's handler, `[x](file:///etc/passwd)` in a table cell
    /// would bypass the scheme gate every other link in the document is stopped by
    /// (GTK4Rs/AP-239).
    #[gtktest::test]
    fn a_cell_labels_link_never_reaches_gtks_own_show_uri() {
        let label = crate::widgets::table::cell_markup_label("cell");
        let handled: bool = label.emit_by_name("activate-link", &[&INERT_URI]);
        assert!(
            handled,
            "the cell seam's handler did not halt emission, so GtkLabel's default \
             handler got the RAW href — inside a window that is gtk_show_uri, and \
             the containment gate is bypassed"
        );
    }
}

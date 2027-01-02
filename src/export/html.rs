//! Display-free: [`ExportDoc`] → one self-contained HTML file.
//!
//! # Why this is hand-written rather than `pulldown_cmark::html::push_html`
//!
//! That function is a **different renderer**, not a shortcut to the same output. It
//! walks a fresh parse, so it is blind to the four constructs a second tokeniser owns
//! (`^sup^`, `~sub~`, `~~strike~~`, `==highlight==` — ScrAP-66/ScrAP-195) and to
//! CriticMarkup entirely; it never consults the scheme allowlist or the image
//! containment gate; and it **emits raw HTML verbatim**, so a `<script>` in an
//! agent-written document would land executable in a file the reader is about to
//! send. Emitting from [`ExportDoc`] instead means every such decision was already
//! made once, upstream, for the preview and the export alike.
//!
//! # Three stages
//!
//! * [`structure`] walks the model and writes the elements. It is the only walk and the
//!   only HTML vocabulary in this application.
//! * A [`structure::Presentation`] is called by that walk at fixed points and adds what a
//!   *look* needs. [`themed::Themed`] is the export file's; [`structure::Plain`] adds
//!   nothing and is the clipboard's.
//! * [`render`] wraps the result in the document shell and its stylesheet. A clipboard
//!   [`fragment`] has neither.
//!
//! # Styling
//!
//! Every value comes from the resolved [`Palette`] and [`Theme`] — POLICY's "no
//! hard-coded styling" rule applies to an export sink as a **third** application path
//! for every theme key, beside the body buffer and the table cell (TDD 25.9). The
//! only literals here are structural CSS: layout, box model, and the relationships
//! between elements, none of which a theme states.

use super::ExportDoc;
use crate::palette::{to_hex_rgba, Palette};
use crate::theme::{MarkerKind, Theme};
use std::fmt::Write as _;

#[cfg(test)]
mod comment_tests;
mod structure;
mod themed;

pub(crate) use structure::escape;

/// Base body size in points at zoom 1.0. Structural, not themed: a theme owns the
/// heading *scale* and never the base size, exactly as it does on screen — the theme
/// and zoom providers write disjoint properties and the theme owns SCALE, never SIZE
/// (THEMING.md).
const BASE_PT: f64 = 11.0;

/// A comment's size, as a part of the page's.
const COMMENT_SCALE: f64 = 0.9;

/// Serialise `doc` to a complete HTML document.
pub(crate) fn render(doc: &ExportDoc, palette: &Palette, theme: &Theme) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str("<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    let title = doc.title.clone().unwrap_or_else(|| "Document".to_string());
    let _ = writeln!(out, "<title>{}</title>", escape(&title));
    let uris = SpriteUris::default();
    let _ = writeln!(
        out,
        "<style>\n{}</style>",
        stylesheet(palette, theme, &uris)
    );
    out.push_str("</head>\n<body>\n<main>\n");
    let look = themed::Themed {
        doc,
        theme,
        uris: &uris,
    };
    structure::blocks(&doc.blocks, &look, &mut out);
    out.push_str("</main>\n");
    if doc.has_unembedded_remote_images {
        // Stated rather than left to be discovered (TDD 25.12): these images are a
        // live network reference, not part of the artefact, so the file behaves
        // differently offline than it did on screen.
        out.push_str(
            "<p class=\"export-note\">Some images in this document are referenced by URL \
             and were not embedded. They load only when this file is opened with network \
             access.</p>\n",
        );
    }
    if !doc.annotations.is_empty() {
        out.push_str("<section class=\"annotations\">\n<h2>Annotations</h2>\n<ol>\n");
        for ann in &doc.annotations {
            // A bare highlight has no comment: its row is the claim alone (TDD 17.67).
            let comment = if ann.comment.is_empty() {
                String::new()
            } else {
                format!("<p>{}</p>", escape(&ann.comment))
            };
            // A comment with no claim (a point comment) is the mirror case: the preview's
            // card shows the comment alone, so the row is the comment alone, never an
            // empty quote.
            let quote = if ann.claim.is_empty() {
                String::new()
            } else {
                format!(
                    "<blockquote class=\"claim\">{}</blockquote>",
                    escape(&ann.claim)
                )
            };
            let _ = writeln!(out, "<li>{quote}{comment}</li>");
        }
        out.push_str("</ol>\n</section>\n");
    }
    out.push_str("</body>\n</html>\n");
    out
}

/// Serialise `doc` as a bare fragment: the structure alone, with no shell, stylesheet,
/// class or id. What another application is handed on the clipboard.
pub(crate) fn fragment(doc: &ExportDoc) -> String {
    let mut out = String::new();
    structure::blocks(&doc.blocks, &structure::Plain, &mut out);
    out
}

/// Standard base64, no line breaks — about twenty lines rather than a new crate.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let idx = [(n >> 18) & 63, (n >> 12) & 63, (n >> 6) & 63, n & 63];
        out.push(ALPHABET[idx[0] as usize] as char);
        out.push(ALPHABET[idx[1] as usize] as char);
        // Pad to a whole quantum: two source bytes yield three characters, one yields
        // two, and the remainder is `=`.
        out.push(if chunk.len() > 1 {
            ALPHABET[idx[2] as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[idx[3] as usize] as char
        } else {
            '='
        });
    }
    out
}

/// The generated stylesheet: every colour, typeface and metric resolved through the
/// theme engine, never a literal (TDD 25.9).
fn stylesheet(p: &Palette, t: &Theme, uris: &SpriteUris) -> String {
    let mut css = String::with_capacity(2048);
    css.push_str(&page_rules(p, t));
    css.push_str(&block_rules(p, t, uris));
    css.push_str(&disclosure_summary_css(t, uris));
    css.push_str(&list_rules(p, t, uris));
    css.push_str(&inline_rules(p, t));
    css.push_str(&chrome_rules(p, t));
    css.push_str(&heading_rules(p, t, uris));
    css
}

/// The body font stack, defaulted once so every rule that needs a face reads the same
/// answer. Not a `Theme` accessor: the fallback is this SINK's (a browser's
/// `system-ui`), where the preview's is the widget's own CSS.
fn body_font(t: &Theme) -> String {
    t.font_family
        .as_ref()
        .map(|f| f.as_str().to_string())
        .unwrap_or_else(|| "system-ui, sans-serif".to_string())
}

/// The page itself: the surface, the body text, the column, and links.
fn page_rules(p: &Palette, t: &Theme) -> String {
    let mut css = String::new();
    let _ = write!(
        css,
        "html {{ background: {page}; }}
body {{ background: {page}; color: {fg}; font-family: {body_font};
  font-size: {base}pt; line-height: 1.5; margin: 0; padding: 2rem 1rem; }}
main {{ max-width: 46rem; margin: 0 auto; }}
a {{ color: {link};{link_line} }}
",
        page = to_hex_rgba(p.page_bg),
        fg = to_hex_rgba(p.body_fg),
        body_font = body_font(t),
        base = BASE_PT,
        link = to_hex_rgba(p.link_fg),
        link_line = link_underline_css(t),
    );
    css
}

/// The inline-code chip on every surface that is **not** the page.
///
/// The preview needs one `GtkTextTag` per surface because a tag carries one background
/// and cannot ask what is drawn behind it; here the same fact is one descendant
/// selector per surface, which is the cheaper half of the same rule (THEMING.md's
/// "the export already does this" caveat, in the direction that favours the export).
///
/// **A surface that paints but has no chip** — a band or panel that is a tile with no
/// colour under it — writes `background: none`, so the bare `code` rule's page chip is
/// taken OFF it: absent, not guessed, exactly as the preview's tag and the PDF do
/// (`palette::CodeChips`). Writing nothing there let the page rule match `h2 code` and
/// draw the page chip over the tile.
///
/// **Order is precedence.** Every rule here has the same specificity, so the later one
/// wins where two match. The quote rule comes first and the heading rules after it,
/// because a band the heading carries outranks the quote panel it sits in
/// (`palette::surface_at`); the header-cell rule comes last. A body cell inside a quote
/// matches the quote rule, which is the chip the preview and PDF give it too.
fn code_surface_css(p: &Palette, t: &Theme) -> String {
    use crate::palette::CodeSurface;
    let mut css = String::new();
    let rule = |css: &mut String, selector: &str, chip: Option<String>, paints: bool| match chip {
        Some(hex) => {
            let _ = writeln!(css, "{selector} {{ background: {hex}; }}");
        }
        None if paints => {
            let _ = writeln!(css, "{selector} {{ background: none; }}");
        }
        None => {}
    };
    rule(
        &mut css,
        "blockquote code",
        p.code_chips.hex_on(CodeSurface::Quote),
        t.blockquote_panel_decor().is_present(),
    );
    for level in 0..crate::theme::HEADING_LEVELS {
        // `h6` rides h5's slot, the same h6→h5 fold every other surface takes.
        let selector = if level == crate::theme::HEADING_LEVELS - 1 {
            format!("h{} code, h6 code", level + 1)
        } else {
            format!("h{} code", level + 1)
        };
        rule(
            &mut css,
            &selector,
            p.code_chips.hex_on(CodeSurface::Heading(level)),
            t.heading_band_decor(level).paints_a_surface(),
        );
    }
    rule(
        &mut css,
        "th code",
        p.code_chips.hex_on(CodeSurface::TableHead),
        false,
    );
    css
}

/// A link's ink on every surface the page's cannot be read on, in the order
/// [`code_surface_css`] gives and for the same reason. Once any surface changes it, each
/// one that paints says its own, or a banded heading in a quote would take the quote's.
fn link_surface_css(p: &Palette, t: &Theme) -> String {
    use crate::palette::CodeSurface;
    use crate::theme::HEADING_LEVELS;
    let mut surfaces = Vec::new();
    if t.blockquote_panel_decor().is_present() {
        surfaces.push(("blockquote a".to_string(), CodeSurface::Quote));
    }
    for level in 0..HEADING_LEVELS {
        if t.heading_band_decor(level).paints_a_surface() {
            // `h6` rides h5's slot.
            let h6 = if level == HEADING_LEVELS - 1 {
                ", h6 a"
            } else {
                ""
            };
            let selector = format!("h{} a{h6}", level + 1);
            surfaces.push((selector, CodeSurface::Heading(level)));
        }
    }
    surfaces.push(("th a".to_string(), CodeSurface::TableHead));
    let inks = |on: &CodeSurface| p.link_inks.instead_on(*on);
    if !surfaces.iter().any(|(_, on)| inks(on).is_some()) {
        return String::new();
    }
    surfaces
        .iter()
        .map(|(selector, on)| {
            let ink = to_hex_rgba(inks(on).unwrap_or(p.link_fg));
            format!("{selector} {{ color: {ink}; }}\n")
        })
        .collect()
}

/// Block-level constructs: code, quotes, the rule, and tables.
fn block_rules(p: &Palette, t: &Theme, uris: &SpriteUris) -> String {
    let m = &t.metrics;
    let mut css = String::new();
    let _ = write!(
        css,
        "code {{ background: {code_inline}; border-radius: 3px; padding: 0.1em 0.3em; }}
{code_surfaces}{link_surfaces}pre {{ background: {code_block}; padding: 0.6em 0.8em; overflow-x: auto; }}
pre code {{ background: none; padding: 0; }}
blockquote {{ border-left: {bar_w}px solid {bar}; margin-left: 0;
  padding-left: {bar_gap}px; }}
{bar_sprite_css}{quote_panel_css}hr {{ border: 0; border-top: {rule_thickness}px solid {rule}; margin: {rule_space}px 0; }}
{rule_sprite_css}table {{ border-collapse: collapse; }}
th, td {{ border: {tbw}px solid {tb}; padding: {cell_pv}px {cell_ph}px;
  border-radius: {radius}px; }}
th {{{thead}{thead_fg}{thead_face} font-weight: {thead_weight}; }}
td.a-l, th.a-l {{ text-align: left; }}
td.a-c, th.a-c {{ text-align: center; }}
td.a-r, th.a-r {{ text-align: right; }}
",
        code_inline = to_hex_rgba(p.code_chips.page()),
        // The chip on every surface that is NOT the page — a banded heading level, a
        // quote panel, a header cell. Emitted BEFORE `pre code { background: none }`
        // so a fenced block inside a quote still loses its chip: these are
        // equal-specificity selectors, and equal specificity is decided by source
        // order (`code_surface_css`; ScrAP-356).
        code_surfaces = code_surface_css(p, t),
        link_surfaces = link_surface_css(p, t),
        code_block = to_hex_rgba(p.code_block_bg),
        bar = to_hex_rgba(p.blockquote_bar),
        bar_w = m.blockquote_bar_width,
        bar_sprite_css = blockquote_bar_sprite_css(t),
        quote_panel_css = blockquote_panel_css(t, &to_hex_rgba(p.body_fg), uris),
        bar_gap = m.blockquote_text_gap,
        rule = to_hex_rgba(p.rule),
        rule_space = m.rule_space,
        rule_thickness = m.rule_thickness.max(0),
        rule_sprite_css = rule_sprite_css(t),
        tb = to_hex_rgba(p.table_border),
        tbw = m.table_border_width,
        // The header row's FILL, through the SAME `band_css` the heading band and the
        // summary band emit (TDD 18.57) — so a tile, a gradient and a scene reach the
        // artefact in one declaration with the layering already decided, rather than in
        // a third hand-written copy of the precedence. Radius `0`: the shared `th, td`
        // rule above already rounds the cell, and rounding it twice would clip the fill
        // inside its own border.
        //
        // `p.table_head_bg` rather than `t.table_head_bg` is what the flat rung must
        // stay: the palette's value is the DERIVED one a theme that states no header
        // fill still gets (a blend off the page), and dropping to the theme's `Option`
        // here would silently un-fill every such theme's header.
        thead = table_head_css(t, p, uris),
        // The header row's own ink (TDD 18.30), already folded with `heading_color` by
        // `Theme::resolve` — the same value `preview/css.rs` puts on `.cell-head`, so the
        // artefact and the screen cannot answer different keys.
        thead_fg = crate::cssfrag::decl("color", t.table_head_fg.map(to_hex_rgba)),
        // …and its FACE, by the same rule. `heading_font` reached the preview's table
        // header and not this one, so a theme with a display heading face had a header
        // in the body face here and in the heading face on screen (F-CSS-001).
        thead_face = t
            .heading_font
            .as_ref()
            .map(|f| format!(" font-family: {};", f.as_str()))
            .unwrap_or_default(),
        // …and its WEIGHT. `<th>` is bold in every browser's default sheet, so a theme
        // stating `bold_weight` was honoured for `**bold**` on all three surfaces and
        // for the table header on none (F-BOLD-001). `Typography::bold_attr` is the
        // Pango spelling of the same number; this is the CSS one.
        thead_weight = t.typography.bold_weight,
        cell_pv = m.table_cell_padding_v,
        cell_ph = m.table_cell_padding_h,
        // ONE key, ONE meaning. `table_cell_radius` rounded this sink's CODE BLOCKS
        // and left its table cells square, while the preview rounded the cells and no
        // code block — the two renderings exactly INVERTED for one key, produced by
        // reaching for whatever format argument was already in scope. The `pre` rule's
        // padding came from `table_cell_padding_v/h` by the same route and is now its
        // own em-relative value, because there is no code-block padding key and
        // borrowing the table's is how this started.
        radius = m.table_cell_radius,
    );
    css
}

/// Lists: the indent ladder, the inter-item gap, and every marker's ink or picture.
fn list_rules(p: &Palette, t: &Theme, uris: &SpriteUris) -> String {
    let m = &t.metrics;
    let list_marker = t
        .list_marker_color
        .map(to_hex_rgba)
        .unwrap_or_else(|| to_hex_rgba(p.body_fg));
    let mut css = String::new();
    let _ = write!(
        css,
        "ul, ol {{ padding-left: {step}px; }}
li {{ margin-bottom: {li_gap}px; }}
li::marker {{ color: {marker}; }}
{marker_depths}li.task-list-item {{ list-style: none; }}
{task_gutter_css}{task_marker_css}{list_marker_css}",
        step = m.list_step,
        li_gap = m.list_item_gap,
        marker = list_marker,
        marker_depths = list_marker_depth_css(t, &list_marker),
        task_gutter_css = task_gutter_css(t, uris),
        task_marker_css = task_marker_css(t, uris),
        list_marker_css = list_marker_css(t),
    );
    css
}

/// Inline runs: the highlight wash, super/subscript, bold and strikethrough.
fn inline_rules(_p: &Palette, t: &Theme) -> String {
    let ty = &t.typography;
    let mut css = String::new();
    let _ = write!(
        css,
        "mark {{ background: {mark_bg};{mark_fg} }}
sup {{ font-size: {sup}%; vertical-align: baseline; position: relative; bottom: {sup_rise}px; }}
sub {{ font-size: {sup}%; vertical-align: baseline; position: relative; bottom: {sub_rise}px; }}
strong {{ font-weight: {bold}; }}
del {{ {strike} }}
",
        mark_bg = t.mark_bg.css_hex(),
        mark_fg = crate::cssfrag::decl("color", t.mark_fg.map(to_hex_rgba)),
        sup = (ty.supsub_scale * 100.0).round() as i32,
        // The theme's own RISE, which this sink expressed nowhere: `vertical-align:
        // super`/`sub` is the browser's offset, not the theme's, so `superscript_rise`
        // and `subscript_rise` reached the preview and the page and had no expression
        // here at all. `position: relative` + `bottom` is the only CSS that takes a
        // length in the direction Pango's `rise` means (positive = up), and
        // `vertical-align: baseline` is what stops the browser adding its own offset
        // on top of it.
        sup_rise = ty.superscript_rise,
        sub_rise = ty.subscript_rise,
        bold = ty.bold_weight,
        strike = t
            .strikethrough_color
            .map(|c| format!("text-decoration-color: {};", to_hex_rgba(c)))
            .unwrap_or_default(),
    );
    css
}

/// This sink's own furniture: annotation claims and comments, the export note, the
/// appendix, images, and the annotation chip.
fn chrome_rules(p: &Palette, t: &Theme) -> String {
    let m = &t.metrics;
    let mut css = String::new();
    let _ = write!(
        css,
        ".claim {{ background: {claim}; }}
{suggestion_css}.claim code, .claim-addition code, .claim-deletion code {{ background: none; }}
.comment {{ display: block; border-left: {bar_w}px solid {bar}; margin: 0.4em 0 0.4em 1rem;
  padding-left: {bar_gap}px; opacity: 0.85;
  font-family: {body_font}; font-size: {comment_size:.2}pt; font-weight: normal; }}
.comment + br {{ display: none; }}
.missing-image {{ border: 1px dashed {rule}; padding: 0.2em 0.4em; opacity: 0.75; }}
.export-note {{ max-width: 46rem; margin: 1.5rem auto; font-size: 0.9em; opacity: 0.8; }}
.annotations {{ max-width: 46rem; margin: 2rem auto 0; border-top: 1px solid {rule};
  padding-top: 1rem; }}
.annotations blockquote.claim {{ background: {claim}; border-left: 0; padding: 0.2em 0.4em; }}
img {{ max-width: 100%; height: auto; }}
{chip_css}",
        claim = t.annotation_hl_color.css_hex(),
        bar = to_hex_rgba(p.blockquote_bar),
        bar_w = m.blockquote_bar_width,
        bar_gap = m.blockquote_text_gap,
        // Stated outright, for a comment in a heading or a header cell would take theirs, and
        // comments look alike wherever they stand (TDD 25.36).
        body_font = body_font(t),
        comment_size = BASE_PT * COMMENT_SCALE,
        rule = to_hex_rgba(p.rule),
        chip_css = annotation_chip_css(t),
        suggestion_css = suggestion_css(p),
    );
    css
}

/// Keep a heading's rule off a comment in it. A line over or under text is drawn through
/// every block inside the text's own, whatever that block says, and through no inline one: so
/// the comment is one, as wide as the block it would have been. Empty where the theme rules no
/// heading.
fn ruled_heading_comment_css(t: &Theme) -> &'static str {
    if (0..crate::theme::HEADING_LEVELS).all(|level| t.heading_rule.is_absent_at(level)) {
        return "";
    }
    ":is(h1, h2, h3, h4, h5, h6) .comment { display: inline-block; box-sizing: border-box; \
     width: calc(100% - 1rem); }\n"
}

/// The class a run of annotated text takes: the claim highlight, or one side of a
/// suggested edit (TDD 17.71).
fn claim_class(style: crate::annotate::ClaimStyle) -> &'static str {
    use crate::annotate::ClaimStyle;
    match style {
        ClaimStyle::Highlight => "claim",
        ClaimStyle::Addition => "claim-addition",
        ClaimStyle::Deletion => "claim-deletion",
    }
}

/// A suggested edit's two sides, from the palette's resolved inks — the values the
/// preview reads: an ink, a fill only where the theme states one, and the removed side
/// struck through in the strike colour where one is set. A table's header gets its own
/// rules where the page's inks cannot be read on it.
fn suggestion_css(p: &Palette) -> String {
    use crate::palette::{CodeSurface, SuggestionStyle};
    let colour = |s: SuggestionStyle| format!("color: {};", to_hex_rgba(s.fg));
    let side = |s: SuggestionStyle| {
        let bg =
            s.bg.map(|bg| format!(" background: {};", to_hex_rgba(bg)))
                .unwrap_or_default();
        format!("{}{bg}", colour(s))
    };
    let line = |c: gtk::gdk::RGBA| format!(" text-decoration-color: {};", to_hex_rgba(c));
    let page = p.suggestion_inks.on(CodeSurface::Page);
    let head = p.suggestion_inks.on(CodeSurface::TableHead);
    let mut css = format!(
        ".claim-addition {{ {add} }}\n.claim-deletion {{ {del} text-decoration: line-through;{strike} }}\n",
        add = side(page.addition),
        del = side(page.deletion),
        strike = page.deletion.strike.map(line).unwrap_or_default(),
    );
    if head.addition != page.addition {
        let _ = writeln!(css, "th .claim-addition {{ {} }}", colour(head.addition));
    }
    if head.deletion != page.deletion {
        let strike = match head.deletion.strike {
            Some(c) => line(c),
            None => " text-decoration-color: currentColor;".to_string(),
        };
        let _ = writeln!(
            css,
            "th .claim-deletion {{ {}{strike} }}",
            colour(head.deletion)
        );
    }
    css
}

/// Headings: the theme's scale ladder, applied to the base size. Five entries, not
/// six — `emit.rs` maps h6-and-deeper onto the h5 tag before a tag is chosen, so no
/// theme can differentiate them and this export must not invent a difference.
fn heading_rules(p: &Palette, t: &Theme, uris: &SpriteUris) -> String {
    let m = &t.metrics;
    let ty = &t.typography;
    let body = body_font(t);
    // `Theme::resolve` already folded each slot down to the theme's singular
    // `heading_font`/`heading_color`, so a level the theme left unset arrives here
    // carrying that fallback and this sink neither repeats the fold nor can disagree
    // with the preview about it.
    let heading_font = |level: usize| {
        t.heading_fonts[level]
            .as_ref()
            .map(|f| f.as_str().to_string())
            .unwrap_or_else(|| body.clone())
    };
    let heading_fg = |level: usize| {
        t.heading_colors[level]
            .map(to_hex_rgba)
            .unwrap_or_else(|| to_hex_rgba(p.body_fg))
    };
    let mut css = String::new();
    // ONE rule per SLOT, with every level that folds onto it in the selector — rather
    // than one rule per LEVEL, which emitted h5 and h6 twice with byte-identical bodies.
    // For a band that is not merely noise: a sprite band's payload is a base64 data URI,
    // so the duplicate rule shipped a second copy of the whole image.
    for slot in 0..crate::theme::HEADING_LEVELS {
        let selector = (1..=6u8)
            .filter(|level| crate::theme::heading_slot(*level) == slot)
            .map(|level| format!("h{level}"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            css,
            "{selector} {{ font-family: {face}; color: {fg}; \
             font-size: {size:.2}pt; font-weight: {weight}; \
             margin: {top} 0 {space}px;{rule}{band} }}",
            face = heading_font(slot),
            fg = heading_fg(slot),
            size = BASE_PT * ty.heading_scale[slot],
            weight = ty.heading_weight[slot],
            top = heading_margin_top(m.heading_space_above[slot]),
            space = m.heading_space_below[slot],
            rule = heading_rule_css(t, slot),
            band = heading_band_css(t, slot, uris),
        );
    }
    css.push_str(ruled_heading_comment_css(t));
    css
}

/// The heading band's declarations for one level (TDD 18.25). Empty unless the theme
/// bands that level, so an untouched theme's heading rules are byte-identical.
///
/// **This is the cheap side of the decoration, and the plan says so.** On screen the band
/// costs a span vector, an install choke point, a gate entry and a paint loop; here it is
/// a `background` on a real `<h1>`. The asymmetry is a trap in both directions — it
/// invites designing a decoration that is free in the artefact and unaffordable on
/// screen, and "the export already does this" is never evidence the preview can.
///
/// The band spans the heading's own box, which is the content column in both media —
/// that is why the preview draws it at the content column rather than edge-to-edge.
/// The `background:` (and `border-radius:`) declarations for ONE band — a heading's
/// (TDD 18.25) or a disclosure summary's (TDD 18.48).
///
/// **One emitter, for the same reason `codeview::bandpaint` is one painter and
/// `pdf::decide::band_wash` is one resolver**: the sprite → gradient → flat precedence
/// and the radius gate are properties of the SHAPE, not of the decoration. The two
/// callers below were this function with the noun changed — twenty-odd lines each,
/// identical but for which `decor` they read — which is how a precedence fix reaches
/// one band and not the other (F-DRY-101).
///
/// Empty for a band that is not present, so a theme stating none emits the exact bytes
/// it emitted before these keys existed (TDD 18.2).
fn band_css(decor: &crate::theme::Band<'_>, radius_design_px: i32, uris: &SpriteUris) -> String {
    if !decor.is_present() {
        return String::new();
    }
    let mut out = String::new();
    // The band's own surface, as a background VALUE rather than a whole declaration,
    // because a scene may have to be layered in front of it below.
    //
    // A sprite outranks the fill and the gradient, the same precedence the drawn gutter
    // applies to a marker — and it TILES at natural size here too, so the artefact and
    // the screen show the same picture rather than the same file scaled differently.
    // A sprite that cannot be embedded degrades to whatever the band would have been
    // without it, exactly as the preview does.
    let base: Option<String> = match decor.sprite.and_then(|r| uris.get(r)) {
        Some((uri, _, _)) => Some(format!("url({uri}) repeat")),
        None => match decor.without_sprite() {
            Some(crate::theme::BandPaint::Gradient { from, to }) => Some(format!(
                "linear-gradient({}, {})",
                to_hex_rgba(from),
                to_hex_rgba(to)
            )),
            Some(crate::theme::BandPaint::Flat(fill)) => Some(to_hex_rgba(fill)),
            None => None,
        },
    };
    // The SCENE is a second LAYER in front of that, not a fourth appearance — the same
    // compositing the preview performs by drawing it after the fill
    // (`codeview::bandpaint`). CSS lists layers front-to-back, so the scene is written
    // first and the band's own surface last; a bare colour is only legal as the final
    // item of the shorthand, which that ordering also satisfies.
    //
    // Two spellings, one per size rule, matching the two the preview paints:
    //
    //   unstated — `right center / auto 100%` is the declaration of the fit
    //     `widgets::draw_scene_into` computes: fit to the band's HEIGHT, keep the
    //     source aspect (`auto` width), hang it on the right edge, draw once.
    //   a corner — the anchor's own `background-position` keywords and NO size at all,
    //     so the browser draws the image at its intrinsic size, which is what
    //     `widgets::draw_scene_corner` does with `sprite::scaled` (`SceneAnchor`).
    //     ⚠️ The size is omitted rather than written `auto auto`: a `/` size in this
    //     shorthand REQUIRES a position before it, so the two halves cannot be varied
    //     independently here even if the vocabulary wanted them to be.
    //
    // `no-repeat` is on both and is what makes this a scene rather than a texture — the
    // single token that would silently turn this into a second tiling path if dropped.
    let scene = decor
        .scene
        .and_then(|r| uris.get(r))
        .map(|(uri, _, _)| match decor.scene_anchor {
            Some(corner) => format!("url({uri}) {} no-repeat", corner.css_position()),
            None => format!("url({uri}) right center / auto 100% no-repeat"),
        });
    match (scene, base) {
        (Some(scene), Some(base)) => {
            let _ = write!(out, " background: {scene}, {base};");
        }
        (Some(scene), None) => {
            let _ = write!(out, " background: {scene};");
        }
        (None, Some(base)) => {
            let _ = write!(out, " background: {base};");
        }
        (None, None) => {}
    }
    // Consulted only for a band that exists, the same gate the preview applies.
    if radius_design_px > 0 {
        let _ = write!(out, " border-radius: {radius_design_px}px;");
    }
    out
}

/// The table HEADER ROW's fill (TDD 18.57) — `band_css` with the header's own
/// decoration, or the derived flat fill when the theme states nothing beyond it.
///
/// The one wrinkle over its two siblings is the fallback: a heading band and a summary
/// band are ABSENT unless a theme asks for them, so their emitters return an empty
/// string. A table header is not — every theme has one, derived off the page where it
/// is unstated — so this always emits a `background`, and the `Band`'s flat rung is
/// filled in from the palette rather than from the theme's `Option`.
fn table_head_css(t: &Theme, p: &Palette, uris: &SpriteUris) -> String {
    let mut decor = t.table_head_decor();
    if decor.flat.is_none() {
        decor.flat = Some(p.table_head_bg);
    }
    band_css(&decor, 0, uris)
}

fn heading_band_css(t: &Theme, level_index: usize, uris: &SpriteUris) -> String {
    // The engine decides which of the band's three appearances applies
    // (`theme::Band`), so this sink emits an answer rather than re-deriving the
    // precedence — which is what let all three renderers agree with each other and
    // disagree with SCHEMA about a sprite needing a fill.
    let decor = t.heading_band_decor(level_index);
    if !decor.is_present() {
        return String::new();
    }
    let mut out = band_css(&decor, t.metrics.heading_band_radius[level_index], uris);
    // The band's internal padding, and `box-sizing` is half the fix rather than a tidy-up:
    // CSS padding grows the box OUTWARDS by default, so a bare `padding` would widen the
    // band past the content column and leave the text exactly where it was — the opposite
    // of the intent. `border-box` makes the padding eat into the column instead, which is
    // the preview's behaviour (band at the content column, text inset from it) and what
    // keeps all three renderings agreeing on the band's extent (TDD 25.3).
    let pad = t.metrics.heading_band_padding[level_index];
    if pad > 0 {
        let _ = write!(out, " box-sizing: border-box; padding: 0 {pad}px;");
    }
    out
}

/// The HTML for a task item's marker when the theme stands something in for the drawn
/// checkbox — a glyph (HTML-escaped) or a sprite (embedded, so the artefact stays one
/// self-contained file). `None` means the theme states neither and the sink's own
/// `<input type="checkbox">` stands, byte-identical to before this key existed.
///
/// The task marker is inline content here rather than a `::marker`, because that is
/// what it replaces: this sink has always drawn the checkbox INSIDE the `<li>`. The
/// bullet and ordered markers are the opposite case and go through CSS `::marker` —
/// same key, different mechanism, because the two markers are different things in HTML
/// even though the preview's gutter draws both the same way.
fn task_marker_html(t: &Theme, checked: bool, uris: &SpriteUris) -> Option<String> {
    let kind = if checked {
        MarkerKind::TaskChecked
    } else {
        MarkerKind::Task
    };
    // Depth 1: a task box is a task box at every nesting depth (TDD 18.26 — only the
    // bullet varies), and that fact is the engine's, not this sink's.
    let choice = t.marker_decor(kind, 1);
    if let Some(sprite) = choice.sprite {
        // **The payload goes in the SHEET, once; the item carries a class.** This used
        // to emit the whole base64 data URI per `<li>`: with `SPRITE_EMBED_CAP` at
        // 512 KiB and base64's 4/3 inflation, a 500-item task list produced roughly
        // 340 MB of HTML from one PNG. Every OTHER marker sprite in this sink already
        // reaches the artefact as one rule holding one copy; the task marker was the
        // exception and nothing marked it as one.
        //
        // `uris.get` rather than a bare embed check: the class is only correct if the
        // sheet actually emitted a rule for it, and both sides ask the same question of
        // the same cache.
        if uris.get(sprite).is_some() {
            return Some(format!(
                "<span class=\"task-marker sprite {}\"></span>",
                task_marker_state_class(checked)
            ));
        }
    }
    // A themed TICK makes this sink draw the box itself, for BOTH states (TDD 18.63): a
    // glyph cannot be put inside an `<input>`, and a drawn ticked box beside a native
    // empty one would be two different boxes in one list. Its shape is `task_box_css`.
    if let Some(drawn) = crate::theme::drawn_task_box(kind, &t.list_glyphs) {
        let tick = match drawn {
            crate::theme::TaskBox::Empty => String::new(),
            crate::theme::TaskBox::Ticked(g) if crate::taskbox::tick_has_ink(g.as_plain()) => {
                format!("<span class=\"tick\">{}</span>", g.escaped_for_html())
            }
            // An ink-less glyph would leave the checked box empty (TDD 18.63): draw
            // the default checkmark the preview and the PDF draw, as an inline SVG on
            // the same three points.
            crate::theme::TaskBox::Ticked(_) => default_checkmark_svg(),
        };
        return Some(format!(
            "<span class=\"task-marker boxed {}\">{tick}</span>",
            task_marker_state_class(checked)
        ));
    }
    // ONE key, THREE grammars: this projection is the HTML one, and it is a different
    // escape from the Pango-markup one the PDF sink takes — a single `markup_escape_text`
    // is not sufficient once both sinks are involved, and what leaves this application is
    // opened by software this project does not control.
    // Classed rather than inline-styled, so its colour lives in the sheet with every
    // other themed value (TDD 25.9) — see `task_marker_css`.
    choice.glyph.map(|g| {
        format!(
            "<span class=\"task-marker\">{}</span>",
            g.escaped_for_html()
        )
    })
}

/// The blockquote bar's sprite (TDD 18.28), tiled at its natural size. Empty unless the
/// theme names one, so a theme without it emits the flat `border-left` rule alone,
/// byte-identical to before this key existed.
///
/// Drawn on a `::before` rather than as a background on the blockquote itself, because
/// only a positioned box can be clipped to exactly `blockquote_bar_width`: a background
/// with `repeat-y` would make the strip the SPRITE's natural width instead of the bar's,
/// so a theme whose tile is wider than its bar would silently get a wider bar in the
/// artefact than on screen. The border stays for the indent it reserves and goes
/// transparent, which is this sink's explicit statement that the sprite outranks the
/// flat colour — the same branch the drawn bar and the PDF each make for themselves.
fn blockquote_bar_sprite_css(t: &Theme) -> String {
    let Some((uri, _, _)) = t.blockquote_bar_decor().sprite.and_then(sprite_data_uri) else {
        return String::new();
    };
    let bar_w = t.metrics.blockquote_bar_width;
    format!(
        "blockquote {{ position: relative; border-left-color: transparent; }}\n\
         blockquote::before {{ content: \"\"; position: absolute; left: -{bar_w}px; top: 0; \
         bottom: 0; width: {bar_w}px; background: url({uri}) repeat; }}\n"
    )
}

/// The horizontal rule's sprite (TDD 18.31), tiled at its natural size. Empty unless
/// the theme states one, so a theme that states none emits the sheet it always did.
///
/// This sink may legitimately use `background-image` where the preview cannot: an
/// exported artefact embeds its sprites as `data:` URIs, so there is no path to resolve
/// and none of ScrAP-324's hazard. The preview's constraint is that a GTK CSS `url()`
/// needs a real resource path and a built-in theme's sprite has none — a property of
/// GTK's cascade, not of this decoration.
///
/// The flat `border-top` above is REPLACED rather than layered under: the same explicit
/// branch every sprite-vs-flat pair in this vocabulary takes, because a transparent tile
/// would otherwise let the colour show through, and only for the tiles nobody tested.
/// The `height` is the tile's own, which is what makes it tile once vertically rather
/// than showing a 1px slice of itself.
fn rule_sprite_css(t: &Theme) -> String {
    let Some((uri, _, h)) = t.rule_decor().sprite.and_then(sprite_data_uri) else {
        return String::new();
    };
    format!("hr {{ border: 0; height: {h}px; background: url({uri}) repeat-x; }}\n")
}

/// The disclosure summary's band and ink (TDD 18.51). Empty unless the theme states
/// at least one, so a theme that states neither emits the exact bytes it emitted
/// before these keys existed (TDD 18.2).
///
/// **This is the cheap side of the decoration, and it is worth saying so.** Here the
/// band is one `background` on a real `<summary>`; on screen it is a span vector, an
/// install choke point, a `PAINT_ORDER` entry, a draw pass and — the one that fails
/// silently — an entry in `snapshot_layer`'s early-return gate. "The export already
/// does this" is evidence about the artefact and none about the preview
/// (`sdd/THEMING.md`).
///
/// The band spans the `<summary>`'s own box, which is the content column in both
/// media — that is why the preview draws it at the content column rather than at the
/// widget edge.
fn disclosure_summary_css(t: &Theme, uris: &SpriteUris) -> String {
    // The engine decides which of the band's three appearances applies
    // (`theme::Band`), so this sink emits an answer rather than re-deriving the
    // precedence — the same reason `heading_band_css` beside it does, through the same
    // emitter.
    let mut out = band_css(
        &t.disclosure_band_decor(),
        t.metrics.disclosure_band_radius,
        uris,
    );
    // The INK is independent of the fill in both directions: a theme may re-ink a
    // summary without banding it, and vice versa. It sits on the `summary` element,
    // which is the artefact's spelling of the priority the preview gets from
    // `TagName::DisclosureInk`: it overrides the `blockquote` rule's inherited colour
    // for a quoted summary (a more specific element match beats an inherited value),
    // and anything the label may later hold that matches a rule of its own — an `a`,
    // a `code` — still wins over it, because a direct match always beats inheritance.
    if let Some(c) = t.disclosure_fg {
        let _ = write!(out, " color: {};", to_hex_rgba(c));
    }
    if out.is_empty() {
        return String::new();
    }
    format!("summary {{{out} }}\n")
}

/// The quote panel (TDD 18.29): a background behind quoted text, an ink on it, or
/// both. Empty unless the theme states at least one, so a theme that states neither
/// emits the exact bytes it emitted before these keys existed (TDD 18.2).
///
/// A separate rule rather than two more properties on the `blockquote` rule above,
/// because of what the panel must NOT reach: an annotation claim is also a
/// `<blockquote>`, carrying its own highlight fill, and a white quote ink on a pale
/// claim wash is unreadable. `.annotations blockquote.claim` already overrides the
/// bar; this restores the body ink there for the same reason, and only when there is
/// an ink to restore from.
fn blockquote_panel_css(t: &Theme, body_fg: &str, uris: &SpriteUris) -> String {
    // The panel's own fill, and the SCENE layered in front of it in its bottom-right
    // corner — one `background` declaration carrying both, scene first, exactly as
    // `band_css` layers a heading band's. `right bottom / auto no-repeat` is the
    // declaration of what `widgets::draw_scene_corner` computes: natural size, anchored
    // to the corner, drawn once. A bare colour is legal only as the shorthand's last
    // item, which that ordering also satisfies.
    let scene = t
        .sprites
        .blockquote_scene
        .as_ref()
        .and_then(|r| uris.get(r))
        .map(|(uri, _, _)| {
            // The panel's corner is fixed (TDD 18.56) and is spelled through the same
            // vocabulary an anchorable scene uses, so the one place a corner becomes
            // CSS keywords is `SceneAnchor` — a literal here would be a second
            // spelling of a decision this project now states once.
            let corner = crate::theme::SceneAnchor::BottomRight.css_position();
            format!("url({uri}) {corner} no-repeat")
        });
    // The panel's fill itself, as ONE layer: the theme's tile where it states one and
    // that tile can be embedded, else its flat colour, else nothing. The precedence is
    // `theme::decor`'s — a tile REPLACES the colour rather than sitting on it, so the
    // two arms below are exclusive and the flat rung is never emitted behind a tile
    // (a transparent tile would let it bleed through, the bug only an untested tile
    // shows). `repeat` states what `widgets::tile_texture` computes: natural size,
    // tiled, no scaling.
    let decor = t.blockquote_panel_decor();
    let fill = match decor.sprite.and_then(|r| uris.get(r)) {
        Some((uri, _, _)) => Some(format!("url({uri}) repeat")),
        None => decor.flat.map(to_hex_rgba),
    };
    let bg = match (&scene, &fill) {
        (Some(scene), Some(fill)) => format!(" background: {scene}, {fill};"),
        (Some(scene), None) => format!(" background: {scene};"),
        (None, Some(fill)) => format!(" background: {fill};"),
        (None, None) => String::new(),
    };
    let fg = t
        .blockquote_fg
        .map(|c| format!(" color: {};", to_hex_rgba(c)))
        .unwrap_or_default();
    if bg.is_empty() && fg.is_empty() {
        return String::new();
    }
    let claim = if fg.is_empty() {
        String::new()
    } else {
        format!(".annotations blockquote.claim {{ color: {body_fg}; }}\n")
    };
    // The BACKGROUND does not nest (TDD 2.11b, operator 2026-08-28): a nested level
    // inherits its parent's fill, so depth is carried by the bars alone. Without this
    // second rule the element selector would paint a panel per level, and a translucent
    // `blockquote_bg` — two of the shipped themes state one — would composite with itself
    // and read progressively darker the deeper a quote nests, which no theme key asked
    // for. `transparent`, not the page colour: the parent's fill is what must show
    // through, and it is not always the page's.
    //
    // The INK deliberately still cascades: `blockquote_fg` re-inks quoted prose at every
    // depth, which is what a reader expects of quoted text and what the preview does.
    let nested_bg = if bg.is_empty() {
        String::new()
    } else {
        "blockquote blockquote { background: transparent; }\n".to_string()
    };
    format!("blockquote {{{bg}{fg} }}\n{nested_bg}{claim}")
}

/// Stands a task's box to the left of the item's text, where a bullet stands, so that the
/// whole item begins at one edge: its first line, a wrapped one and a second paragraph alike
/// (TDD 25.3c).
///
/// As wide as the list's own indent, which is the room there is, or as the box where that is
/// wider: it then goes into the space left of the list and never over the text.
///
/// Ahead of a block, a collapsible section say, there is no line of text for it to stand on:
/// floated, it stands beside the block's first line, and takes up no width there either.
fn task_gutter_css(t: &Theme, uris: &SpriteUris) -> String {
    let widths = [MarkerKind::Task, MarkerKind::TaskChecked].map(|kind| {
        let choice = t.marker_decor(kind, 1);
        match (choice.sprite.and_then(|s| uris.get(s)), choice.glyph) {
            (Some((_, w, _)), _) => format!("{w}px"),
            // A character of a glyph may be a wide one, an emoji say.
            (None, Some(g)) => format!("{}ch", 2 * g.as_plain().chars().count()),
            (None, None) => format!("{NATIVE_CHECKBOX_PX}px"),
        }
    });
    let [open, done] = widths;
    let step = t.metrics.list_step;
    let gap = MARKER_TEXT_GAP_PX;
    format!(
        ".task-gutter {{ display: inline-block; box-sizing: border-box; \
         width: max({step}px, {open} + {gap}px, {done} + {gap}px); \
         margin-left: min(-{step}px, -{open} - {gap}px, -{done} - {gap}px); \
         padding-right: {gap}px; \
         text-align: right; white-space: nowrap; }}\n\
         .task-gutter.ahead {{ float: left; }}\n"
    )
}

/// The width a browser gives a checkbox, its margins with it.
const NATIVE_CHECKBOX_PX: i32 = 20;

/// The task marker's own colour (TDD 18.27), for both the themed glyph and the
/// `<input type="checkbox">` this sink falls back to. Empty unless the theme resolves one.
///
/// Two rules because the marker is two different things here depending on the theme, and
/// a colour that reached one of them would be the drift the parity rule exists to stop.
/// `accent-color` is how a checkbox is themed at all — `color` does not reach it.
///
/// This also closes a quiet gap: the sheet's shared `li::marker` rule cannot reach a task
/// item, because that item suppresses its marker box (`list-style: none`) to draw its own
/// checkbox. So before this key, a theme's `list_marker` coloured the preview's drawn
/// checkbox and left the artefact's on the reader's default — visible only side by side.
fn task_marker_css(t: &Theme, uris: &SpriteUris) -> String {
    let mut css = task_box_css(t);
    if let Some(c) = t.list_task_color {
        let hex = to_hex_rgba(c);
        let _ = write!(
            css,
            ".task-marker {{ color: {hex}; }}\n\
             li.task-list-item input[type=\"checkbox\"] {{ accent-color: {hex}; }}\n"
        );
    }
    // The task-marker SPRITE's payload, in the sheet — see `task_marker_html` for why
    // it is not on the item. Emitted once per DISTINCT sprite as a custom property, and
    // referenced by each state's rule: the two states usually name the SAME image, and a
    // rule per state carrying its own copy would put the payload in the file twice for
    // one picture. Two copies only where a theme genuinely states two images, which is
    // two pictures and cannot be helped.
    let mut payloads: Vec<(crate::sprite::SpriteRef, String)> = Vec::new();
    let mut rules = String::new();
    for checked in [false, true] {
        let kind = if checked {
            MarkerKind::TaskChecked
        } else {
            MarkerKind::Task
        };
        let Some(sprite) = t.marker_decor(kind, 1).sprite else {
            continue;
        };
        let Some((uri, w, h)) = uris.get(sprite) else {
            continue;
        };
        let index = match payloads.iter().position(|(r, _)| r == sprite) {
            Some(seen) => seen,
            None => {
                payloads.push((sprite.clone(), uri));
                payloads.len() - 1
            }
        };
        let _ = writeln!(
            rules,
            ".task-marker.sprite.{state} {{ display: inline-block; width: {w}px; \
             height: {h}px; vertical-align: text-bottom; \
             background: var(--task-sprite-{index}) no-repeat center / {w}px {h}px; \
             image-rendering: pixelated; }}",
            state = task_marker_state_class(checked)
        );
    }
    if !payloads.is_empty() {
        css.push_str(":root {");
        for (index, (_, uri)) in payloads.iter().enumerate() {
            let _ = write!(css, " --task-sprite-{index}: url({uri});");
        }
        css.push_str(" }\n");
    }
    css.push_str(&rules);
    css
}

/// The drawn task box this sink emits once a theme states a tick (TDD 18.63). Empty
/// otherwise, so a theme without the key keeps its `<input>` and a byte-identical sheet.
///
/// Its proportions are the preview's, from `taskbox`'s design constants, stated in `em`
/// so the box tracks the item's text size as the preview's tracks zoom. The ink is
/// `currentColor`, which `.task-marker`'s colour rule above sets where the theme states
/// one — the same fallback to body ink the preview's box has.
///
/// The tick is laid over the box and is no part of its flow. A box with content stands on
/// that content's baseline and an empty one on its own lower edge, so a tick in the flow
/// stood a ticked box lower than an empty one, by as much as the theme's glyph decides.
fn task_box_css(t: &Theme) -> String {
    use crate::taskbox::{DESIGN_RADIUS, DESIGN_SIDE, DESIGN_STROKE, TICK_FILL};
    if t.list_glyphs.task_tick.is_none() {
        return String::new();
    }
    // The box's side in `em`: 13 px beside a 15 px body line in the preview.
    const SIDE_EM: f64 = 0.85;
    let stroke = SIDE_EM * DESIGN_STROKE / DESIGN_SIDE;
    let radius = SIDE_EM * DESIGN_RADIUS / DESIGN_SIDE;
    let tick = SIDE_EM * TICK_FILL;
    format!(
        ".task-marker.boxed {{ display: inline-block; position: relative; \
         box-sizing: border-box; width: {SIDE_EM}em; \
         height: {SIDE_EM}em; border: {stroke:.3}em solid currentColor; \
         border-radius: {radius:.3}em; vertical-align: -0.1em; }}\n\
         .task-marker.boxed .tick {{ position: absolute; top: 0; right: 0; bottom: 0; \
         left: 0; display: flex; align-items: center; justify-content: center; \
         font-size: {tick:.3}em; line-height: 1; }}\n\
         .task-marker.boxed svg.tick {{ width: 100%; height: 100%; }}\n"
    )
}

/// The default checkmark as inline SVG in a unit box, from `taskbox::CHECKMARK`, so it
/// is the shape the preview and the PDF draw. Stroked in `currentColor`, like the box.
fn default_checkmark_svg() -> String {
    use crate::taskbox::{CHECKMARK, CHECKMARK_STROKE, DESIGN_SIDE};
    let [(ax, ay), (bx, by), (cx, cy)] = CHECKMARK;
    let width = CHECKMARK_STROKE / DESIGN_SIDE;
    format!(
        "<svg class=\"tick\" viewBox=\"0 0 1 1\" aria-hidden=\"true\"><path d=\"M{ax} {ay} \
         L{bx} {by} L{cx} {cy}\" fill=\"none\" stroke=\"currentColor\" \
         stroke-width=\"{width:.3}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>"
    )
}

/// The class distinguishing a done task marker from an outstanding one.
///
/// A named function rather than a literal at three sites: the emitter, the sheet and any
/// future reader all have to agree on the spelling, and a mismatch is a marker that
/// silently renders as an empty inline box.
fn task_marker_state_class(checked: bool) -> &'static str {
    if checked {
        "done"
    } else {
        "todo"
    }
}

/// `::marker` rules for the bullet and ordered list markers when the theme stands a
/// glyph or a sprite in for them (TDD 18.24). Empty unless it does, so an untouched
/// theme leaves this sheet's list rules exactly as they were.
///
/// A `content` string is a CSS string literal, which is a THIRD grammar for the same
/// key — `"` and `\` are its metacharacters, not `<` and `&`. The glyph's own
/// validation already refuses control characters, and the CSS escape below closes the
/// rest; a quote that reached this rule unescaped would end the string and put the
/// remainder of the glyph into the stylesheet as declarations.
fn list_marker_css(t: &Theme) -> String {
    let mut css = String::new();
    // The bullet, once per nesting-depth tier (TDD 18.26). The selectors are plain
    // descendant combinators — a bullet item is `ul > li`, and one nested inside another
    // item has an `li` ancestor — so CSS specificity does the depth arithmetic for free:
    // the three-compound selector outranks the two-compound one, and both outrank the
    // bare `ul li`, with no `!important` and no depth counting in the emitter.
    //
    // ⚠️ Bullet-SCOPED on purpose (`ul > li`, never a bare `li li`): only the bullet is
    // depth-varying, so a nested ORDERED item must keep the shared colour it has at
    // every depth. A bare `li li::marker` would catch it.
    //
    // Emitting what the shared `marker_substitute` picks PER TIER — rather than letting
    // three independent property cascades interleave — is what keeps this sink agreeing
    // with the drawn gutter about which key wins at each depth. It is safe because the
    // fold makes the answer monotonic down the tiers: a tier inherits the shallower
    // tier's sprite, so a sprite at depth 1 cannot be undercut by a glyph at depth 2.
    for (tier, item) in BULLET_TIER_SELECTORS.iter().enumerate() {
        // Depth is 1-based; the tier fold is the engine's (`depth_tier`), so this sink
        // asks for the depth and never indexes the tier arrays itself.
        emit_marker_rule(&mut css, item, t.marker_decor(MarkerKind::Bullet, tier + 1));
    }
    // The ordered marker, through the SAME function — it used to be a `for` loop over
    // a ONE-ELEMENT array literal reimplementing `emit_marker_rule` verbatim, a few
    // dozen lines below the definition, over the same data. Any correction to the
    // sprite/glyph emission had to be applied twice or the ordered marker silently
    // diverged from every other marker in the sheet.
    emit_marker_rule(&mut css, "ol li", t.marker_decor(MarkerKind::Ordered, 1));
    if !css.is_empty() {
        css.push_str(TASK_ITEM_UNMARKED);
    }
    css
}

/// The most digits a list's own indent holds, with the full stop and space after them.
const DIGITS_IN_INDENT: u32 = 2;

/// The room for a number's full stop and space, in digit widths: about half a digit each, but
/// in a fixed-width face, where what is over goes into the space left of the list.
const NUMBER_TAIL_CH: u32 = 1;

/// The `style` attribute that indents a numbered list by the width of `widest`, its last
/// number; empty where the list's own indent holds it, or where the theme's own marker
/// stands in for the numbers.
///
/// On the list itself rather than in the sheet: only this list's numbers need it. A `ch` is
/// the width of a digit in the list's own face and size.
fn number_room_attr(t: &Theme, widest: u64) -> String {
    let digits = widest.checked_ilog10().map_or(1, |tens| tens + 1);
    let own = t.marker_decor(MarkerKind::Ordered, 1);
    if digits <= DIGITS_IN_INDENT || own.sprite.is_some() || own.glyph.is_some() {
        return String::new();
    }
    format!(
        " style=\"padding-left: max({}px, {}ch)\"",
        t.metrics.list_step,
        digits + NUMBER_TAIL_CH
    )
}

/// The item selector for each of the bullet's nesting-depth tiers (TDD 18.26).
///
/// Plain descendant combinators, so CSS specificity does the depth arithmetic for free:
/// the three-compound selector outranks the two-compound one, and both outrank the bare
/// `li::marker`, with no `!important` and no depth counting in the emitter.
///
/// ⚠️ Bullet-SCOPED on purpose (`ul > li`, never a bare `li li`): only the bullet is
/// depth-varying, so a nested ORDERED item must keep the shared colour it has at every
/// depth, and a bare `li li` would catch it. The final step is a child combinator for
/// the same reason — an `ol > li` sitting inside a `ul` is a numeral, not a bullet.
const BULLET_TIER_SELECTORS: [&str; crate::theme::BULLET_TIERS] =
    ["ul > li", "li ul > li", "li li ul > li"];

/// Takes a themed list marker away from a task item, whose own box is its sole marker (TDD
/// 2.4). The sheet's `list-style: none` does not: a `::marker` with a `content` is drawn all
/// the same, and a sprite is the item's background. The padding that makes room for the sprite
/// stays: a task's text stands in line with that of the items around it. The class outranks
/// [`BULLET_TIER_SELECTORS`] at every depth.
const TASK_ITEM_UNMARKED: &str = "li.task-list-item { background: none; }
li.task-list-item::marker { content: none; }
";

/// The gap, in px, between the item's text and the right edge of a sprite marker or a task's
/// box.
///
/// The preview derives its equivalent from the marker's own size (half a side); this
/// sink cannot, because the browser lays the item out and only a fixed `padding-left`
/// is expressible against a `background` at `left center`. A small constant reads the
/// same at every plausible tile size in the vocabulary (8-64 px).
const MARKER_TEXT_GAP_PX: i32 = 6;

/// The gap between a marker's glyph and the item's text, as a CSS string: an en space, half
/// the text's size wide.
///
/// A browser ends its own bullet or number with a gap and adds none to a `content` it is
/// given; a `::marker` takes no margin or padding, so the gap has to be text. The preview
/// centres the glyph in the column beside the text, which leaves about as much.
const MARKER_GLYPH_GAP: &str = "\"\\2002\"";

/// One list-item rule: the sprite background if the theme states one for this marker,
/// else the glyph's `::marker` content, else nothing. `item` is the ITEM selector (the
/// `::marker` suffix is added where it belongs), so the same call emits both shapes —
/// a sprite has to style the item and a glyph has to style its marker box.
fn emit_marker_rule(css: &mut String, item: &str, choice: crate::theme::MarkerChoice<'_>) {
    // A `::marker` cannot carry an image, so a sprite marker becomes a background on the
    // item with the marker suppressed — the same picture, by the only route CSS offers.
    // `list-style: none` is on the same rule so the two can never be applied apart.
    //
    // A sprite that cannot be embedded falls through to the glyph, and then to the
    // browser's own marker — this sink's version of the preview's candidate walk.
    if let Some((uri, w, h)) = choice.sprite.and_then(sprite_data_uri) {
        let _ = writeln!(
            css,
            "{item} {{ list-style: none; background: url({uri}) no-repeat left \
             center / {w}px {h}px; padding-left: {pad}px; }}",
            pad = w + MARKER_TEXT_GAP_PX
        );
        return;
    }
    if let Some(g) = choice.glyph {
        let _ = writeln!(
            css,
            "{item}::marker {{ content: \"{}\" {MARKER_GLYPH_GAP}; }}",
            g.escaped_for_css_string()
        );
    }
}

/// The `li::marker` colour rules: the shared `list_marker` for every marker, then the
/// BULLET's depth-2 and depth-3 overrides where a theme states them (TDD 18.26).
///
/// Emitted only where a tier differs from the tier above it — a tier that merely
/// inherited its colour would emit a rule that restates what the cascade already says,
/// which is noise in a file a human reads.
fn list_marker_depth_css(t: &Theme, shared: &str) -> String {
    let mut css = String::new();
    let mut previous = t.list_bullet_colors[0]
        .map(to_hex_rgba)
        .unwrap_or_else(|| shared.to_string());
    for (item, colour) in BULLET_TIER_SELECTORS
        .iter()
        .zip(&t.list_bullet_colors)
        .skip(1)
    {
        let Some(here) = colour.map(to_hex_rgba) else {
            continue;
        };
        if here != previous {
            let _ = writeln!(css, "{item}::marker {{ color: {here}; }}");
        }
        previous = here;
    }
    css
}

/// Escape a string for a CSS **string literal** — the grammar a `content:` value is in.
/// Only `\` and `"` can end or re-open it; everything else is inert, and the glyph's own
/// validation has already refused the control characters that would need `\A` forms.
pub(crate) fn css_string_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The `a` rule's underline declarations (TDD 18.23). Empty at the floor — a solid
/// single line with no stated colour, which is both what the preview draws and what a
/// browser does for a bare `<a>`, so an untouched theme leaves this sink's `a` rule
/// byte-identical to before either key existed.
fn link_underline_css(t: &Theme) -> String {
    // Through `cssfrag`, because the preview's sheet decides the same thing and the two
    // had each spelled it out. This sink states the LINE only when it is `none` — a
    // browser already underlines `<a>` — while the preview always states it; that
    // difference is a property of the two cascades and stays here, at the caller.
    let mut out = String::new();
    if t.link_underline.is_none() {
        let _ = write!(
            out,
            " text-decoration-line: {};",
            crate::cssfrag::link_underline_line(t.link_underline)
        );
    }
    out.push_str(&crate::cssfrag::link_underline_style_decl(t.link_underline));
    out.push_str(&crate::cssfrag::decl(
        "text-decoration-color",
        t.link_underline_color.map(to_hex_rgba),
    ));
    out
}

/// This sink's own block rhythm above a heading, in `em` so it tracks the heading's
/// size the way a document's flow spacing should. It is NOT what `heading_space_above`
/// replaces: that key is the theme's *additional* space, exactly as the preview's
/// `pixels_above_lines` adds to whatever the preceding block already left.
const HEADING_FLOW_MARGIN: &str = "1.2em";

/// The `margin-top` for a heading, given the theme's design-time `heading_space_above`.
///
/// Zero — which is every theme that does not state the key — yields the bare flow margin
/// this sink has always emitted, so an unset key leaves the artefact byte-identical
/// (TDD 18.2 at the export path).
fn heading_margin_top(space_above: i32) -> String {
    if space_above == 0 {
        HEADING_FLOW_MARGIN.to_string()
    } else {
        format!("calc({HEADING_FLOW_MARGIN} + {space_above}px)")
    }
}

/// The heading rule's CSS declarations (TDD 18.22), empty unless the theme draws one —
/// so a theme that states no rule emits exactly the heading rules it always did.
///
/// **Stated scope limit.** CSS carries ONE `text-decoration-style` and ONE
/// `text-decoration-color` for the whole element, while the theme states the style per
/// side and colours only the underline (`theme::HeadingRule` says why the overline has
/// no colour). So a theme that turns BOTH sides on and colours the underline gets that
/// colour on the overline too here, where the preview draws the overline in the
/// heading's ink. Named rather than left for a reader to discover in a browser; the
/// single-sided case — every shipped example — is exact.
fn heading_rule_css(t: &Theme, level_index: usize) -> String {
    let rule = &t.heading_rule;
    if rule.is_absent_at(level_index) {
        return String::new();
    }
    let (overline, underline) = (rule.overline[level_index], rule.underline[level_index]);
    let mut lines: Vec<&str> = Vec::new();
    if !overline.is_none() {
        lines.push("overline");
    }
    if !underline.is_none() {
        lines.push("underline");
    }
    // Whichever side is on, preferring the underline where both are.
    let (style, colour) = if underline.is_none() {
        (overline.css_style(), None)
    } else {
        (underline.css_style(), rule.underline_color[level_index])
    };
    let mut out = format!(" text-decoration-line: {};", lines.join(" "));
    if let Some(style) = style {
        let _ = write!(out, " text-decoration-style: {style};");
    }
    if let Some(colour) = colour {
        let _ = write!(out, " text-decoration-color: {};", to_hex_rgba(colour));
    }
    out
}

/// CSS for the annotation-review affordance (TDD 25.13, 18.19). Empty unless the
/// theme sets at least one chip key — so a theme that sets none of them leaves this
/// sink's output BYTE-IDENTICAL to before the chip could be themed at all.
///
/// The chip's HTML equivalent is `.comment a` — the numbered link back to its claim
/// (`Inline::Claim`'s emission, above) is the closest thing this sink has to the
/// preview's gutter badge, since the artefact has no separate drawn marker.
fn annotation_chip_css(t: &Theme) -> String {
    let decor = t.annotation_chip_decor();
    if decor.sprite.is_none() && decor.flat.is_none() && t.annotation_chip_fg.is_none() {
        return String::new();
    }
    let mut decl = String::from(
        "display: inline-block; min-width: 1.1em; padding: 0 0.3em;          border-radius: 0.9em; text-align: center; text-decoration: none;",
    );
    if let Some(bg) = decor.flat {
        let _ = write!(decl, " background: {};", to_hex_rgba(bg));
    }
    if let Some(fg) = t.annotation_chip_fg {
        let _ = write!(decl, " color: {};", to_hex_rgba(fg));
    }
    // A sprite REPLACES the flat fill (same rule the preview's gutter chip follows) —
    // sized to its own aspect so a non-square chip does not distort, embedded as a
    // data URI so the artefact stays one self-contained file (TDD §25).
    if let Some(sprite) = decor.sprite {
        if let Some((uri, w, h)) = sprite_data_uri(sprite) {
            let aspect = if h > 0 { w as f64 / h as f64 } else { 1.0 };
            let _ = write!(
                decl,
                " background: url({uri}) no-repeat center / contain;                  background-color: transparent; width: {aspect:.3}em; height: 1em;                  image-rendering: pixelated;"
            );
        }
    }
    format!(
        ".comment a {{ {decl} }}
"
    )
}

/// The largest sprite this sink will embed. Mirrors `crate::sprite`'s own cap — this
/// is a SECOND check, not a substitute for it: `crate::sprite::resolve` already
/// refused anything over its cap before this path ever sees the value, but base64
/// inflates by roughly a third on top, so the sink caps independently rather than
/// trusting a bound set for a different budget.
const SPRITE_EMBED_CAP: usize = 512 * 1024;

/// A sprite as `(data URI, natural width, natural height)`. Display-free, and source-
/// agnostic: the bytes come from `crate::sprite::bytes`, so a theme's own file and a
/// compiled-in sprite reach the artefact by the same route and embed identically.
/// Every sprite this document has already been asked to embed, base64 and all.
///
/// **One decode and one encode per REFERENCE, not per use.** `sprite_data_uri` re-reads
/// the bytes and re-runs base64 on every call, and the callers are loops: the task
/// marker was called once per list item, and `heading_band_css` six times from the
/// heading loop (levels 1-6 over five slots, so twice for the same slot). With
/// `SPRITE_EMBED_CAP` at 512 KiB that is 500 re-encodes of the same PNG for a 500-item
/// task list. The cache is per RENDER rather than process-wide because it holds decoded
/// payloads whose only purpose is this one artefact.
/// A resolved embed: the `data:` URI plus the sprite's natural pixel size.
type Embedded = (String, i32, i32);

#[derive(Default)]
struct SpriteUris(
    std::cell::RefCell<std::collections::HashMap<crate::sprite::SpriteRef, Option<Embedded>>>,
);

impl SpriteUris {
    fn get(&self, sprite: &crate::sprite::SpriteRef) -> Option<Embedded> {
        if let Some(hit) = self.0.borrow().get(sprite) {
            return hit.clone();
        }
        let made = sprite_data_uri(sprite);
        self.0.borrow_mut().insert(sprite.clone(), made.clone());
        made
    }
}

fn sprite_data_uri(sprite: &crate::sprite::SpriteRef) -> Option<Embedded> {
    use gtk::prelude::TextureExt;
    let bytes = crate::sprite::bytes(sprite)?;
    if bytes.is_empty() || bytes.len() > SPRITE_EMBED_CAP {
        log::warn!(
            "export: sprite {sprite} is {} bytes (cap {SPRITE_EMBED_CAP}) — not embedded",
            bytes.len()
        );
        return None;
    }
    // Dimensions via the SAME decode+cache `crate::sprite::texture` uses everywhere
    // else, rather than a second image-loading path — `GdkTexture` decodes with no
    // live display (the PDF sink's own `decode` already proves this), so it is safe
    // in an export sink that must run display-free.
    let tex = crate::sprite::texture(sprite)?;
    let (w, h) = (tex.width(), tex.height());
    let mime = match sprite.extension().as_deref() {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        other => {
            // `resolve` allowlists the extension, so reaching here means the name
            // carried none at all — a non-UTF-8 path. Logged rather than dropped
            // silently: the sprite is otherwise absent from the artefact with
            // nothing said (`SpriteRef::name`).
            log::error!(
                "export: sprite {sprite} has no usable extension ({other:?}) — \
                 omitted from the HTML artefact"
            );
            return None;
        }
    };
    Some((format!("data:{mime};base64,{}", base64(&bytes)), w, h))
}

#[cfg(test)]
mod html_sink_tests {
    use super::{base64, escape, render};

    /// The stylesheet rule that styles `<hN>`.
    ///
    /// A grouping-aware lookup rather than `starts_with("hN ")`: the sheet emits ONE
    /// rule per heading SLOT with every level that folds onto it in the selector, so
    /// h5 and h6 share a `h5, h6 { … }` rule. A prefix match would find h5 and miss h6
    /// — and reporting "no h6 rule" for a sheet that styles h6 correctly is the shape
    /// of assertion that sends a reader hunting in the emitter.
    fn heading_rule(css: &str, level: u8) -> &str {
        let want = format!("h{level}");
        css.lines()
            .find(|line| {
                let Some((selector, _)) = line.split_once('{') else {
                    return false;
                };
                selector.split(',').any(|s| s.trim() == want)
            })
            .unwrap_or_else(|| panic!("no rule styles h{level}:\n{css}"))
    }
    use crate::export::doc;
    use crate::export::RenderOptions;
    use crate::palette::Palette;
    use crate::theme::Theme;

    /// A theme and palette built without touching a display, so the sink's own tests
    /// stay inside the coverage gate.
    fn style() -> (Palette, Theme) {
        let theme = crate::theme::Themes::builtin().resolve("system");
        let palette = Palette::from_base(
            gtk::gdk::RGBA::WHITE,
            gtk::gdk::RGBA::BLACK,
            gtk::gdk::RGBA::BLACK,
            gtk::gdk::RGBA::new(0.2, 0.5, 0.9, 1.0),
            &theme,
        );
        (palette, theme)
    }

    /// The page states a numbered list's first number and lets the browser count (TDD 2.4c).
    #[test]
    fn a_numbered_list_states_the_number_it_starts_at() {
        for (md, want) in [
            ("100. a\n101. b\n", "<ol start=\"100\""),
            ("> 0. a\n", "<ol start=\"0\""),
            ("1. a\n", "<ol>"),
        ] {
            let html = html_of(md);
            assert!(html.contains(want), "{md:?}: {html}");
        }
    }

    /// **A translucent theme key keeps its alpha in the exported sheet.**
    ///
    /// `mark_bg` and `annotation_hl_color` are washes — both shipped defaults are
    /// deliberately translucent (`#fff59d_88`, `#FFD133_61`) — and both used to reach
    /// this sink through `ThemeColor::hex`, which drops alpha. `#ff000044` exported as
    /// `background: #ff0000`, so the highlight COVERED the text it was meant to tint,
    /// on every export of any document containing a `==mark==` or an annotation. The
    /// preview and the PDF keep the alpha, so one document's two exports disagreed.
    ///
    /// The assertion is on the emitted declaration rather than on the projection
    /// function, because the defect was a call site choosing the wrong one of two
    /// correct functions — a test of `to_hex_rgba` passes either way.
    #[test]
    fn a_translucent_theme_key_keeps_its_alpha_in_the_exported_sheet() {
        let (palette, mut theme) = style();
        // Alphas distinct from each other and from any default, so a rule cannot pass
        // by accident or by reading its neighbour's colour.
        theme.mark_bg = crate::theme::ThemeColor(gtk::gdk::RGBA::new(1.0, 0.0, 0.0, 0.25));
        theme.annotation_hl_color =
            crate::theme::ThemeColor(gtk::gdk::RGBA::new(0.0, 1.0, 0.0, 0.5));
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());

        let decl = |selector: &str| -> String {
            css.lines()
                .find(|l| {
                    l.split_once('{')
                        .is_some_and(|(sel, _)| sel.split(',').any(|s| s.trim() == selector))
                })
                .unwrap_or_else(|| panic!("no rule styles {selector}:\n{css}"))
                .to_string()
        };

        let mark = decl("mark");
        assert!(
            mark.contains("#ff000040"),
            "mark's wash lost its alpha — exported `{mark}`, wanted an 8-digit \
             #ff000040. A flat wash hides the text it was meant to tint"
        );
        let claim = decl(".claim");
        assert!(
            claim.contains("#00ff0080"),
            "the annotation claim's wash lost its alpha — exported `{claim}`"
        );
    }

    /// TDD 25.13: inline code inside a claim shows the claim's highlight. The claim's
    /// span does wrap the `<code>`, but a `<code>`'s chip is opaque and paints over its
    /// parent's wash, so the sheet must clear the chip inside a claim — and with a rule
    /// that outranks every surface's chip rule (`h1 code`, `blockquote code`: element
    /// selectors), which a class selector does regardless of source order.
    #[test]
    fn inline_code_inside_a_claim_drops_its_chip_in_the_exported_sheet() {
        let (palette, theme) = style();
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        // Every claim class — the highlight and both suggested-edit styles — since the
        // cell and PDF paths drop the chip for each of them alike.
        const CLEAR: &str =
            ".claim code, .claim-addition code, .claim-deletion code { background: none; }";
        assert!(
            css.lines().any(|l| l.trim() == CLEAR),
            "no rule clears the code chip inside a claim — the chip hides the highlight:\n{css}"
        );
        assert!(
            !css.lines()
                .any(|l| l.split_once('{').is_some_and(|(sel, _)| sel
                    .split(',')
                    .any(|s| s.contains(".claim") && s.contains("code"))
                    && l.trim() != CLEAR)),
            "another rule targets code in a claim and may contradict the clearing rule"
        );
    }

    /// The paired direction, and the reason this pins alpha rather than a colour: an
    /// OPAQUE key must still export as six digits, so a theme stating no alpha keeps
    /// producing byte-identical sheets (TDD 18.2). Without this, "always emit eight
    /// digits" would satisfy the test above and silently rewrite every existing sheet.
    #[test]
    fn an_opaque_theme_key_still_exports_as_six_digit_hex() {
        let (palette, mut theme) = style();
        theme.mark_bg = crate::theme::ThemeColor(gtk::gdk::RGBA::new(1.0, 0.0, 0.0, 1.0));
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let mark = css
            .lines()
            .find(|l| {
                l.split_once('{')
                    .is_some_and(|(sel, _)| sel.trim() == "mark")
            })
            .expect("a mark rule");
        assert!(
            mark.contains("#ff0000") && !mark.contains("#ff0000ff"),
            "an opaque key must stay six digits — exported `{mark}`"
        );
    }

    /// **`table_cell_radius` rounds TABLE CELLS, on both surfaces.**
    ///
    /// It rounded this sink's code blocks and left its table cells square while the
    /// preview rounded the cells and no code block — the two renderings exactly
    /// INVERTED for one key, produced by reaching for whatever format argument was
    /// already in scope. That is not a naming quibble: it is one key with two meanings
    /// depending on which sink a theme author asks.
    #[test]
    fn the_table_cell_radius_rounds_table_cells_and_not_code_blocks() {
        let (palette, mut theme) = style();
        theme.metrics.table_cell_radius = 9;
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let rule_for = |selector: &str| {
            css.lines()
                .find(|l| l.trim_start().starts_with(selector))
                .unwrap_or_else(|| panic!("no {selector} rule in the sheet: {css}"))
                .to_string()
        };
        let cells = css
            .split("th, td {")
            .nth(1)
            .expect("a th, td rule")
            .split("}}")
            .next()
            .unwrap_or_default()
            .to_string();
        assert!(
            cells.contains("border-radius: 9px"),
            "the table cells must carry the radius the key is named for: {cells}"
        );
        assert!(
            !rule_for("pre {").contains("border-radius"),
            "a code block must not wear the TABLE cell's radius: {}",
            rule_for("pre {")
        );
        // …and the preview agrees, from the same key.
        let preview = crate::preview::theme_css(&theme, &palette);
        assert!(
            preview.contains("border-radius: 9px"),
            "the preview's table cells must carry the same radius: {preview}"
        );
    }

    /// **A translucent theme colour reaches the sheet as 8-digit hex, not as an opaque
    /// six.**
    ///
    /// Every colour key parses `#RRGGBBAA` (SCHEMA § Key naming), two shipped defaults
    /// are translucent, and `blockquote_bg` — "a panel behind quoted text" — is the key
    /// an author would most naturally make a wash. `to_hex` dropped the alpha at 33
    /// call sites in this file, so a wash on screen printed as a solid block in the
    /// artefact with nothing warning.
    #[test]
    fn a_translucent_theme_colour_keeps_its_alpha_in_the_stylesheet() {
        let (palette, mut theme) = style();
        theme.blockquote_bg = Some(gtk::gdk::RGBA::new(
            0x0a as f32 / 255.0,
            0x18 as f32 / 255.0,
            0x30 as f32 / 255.0,
            0x80 as f32 / 255.0,
        ));
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(
            css.contains("#0a183080"),
            "the panel's alpha is gone from the sheet — a theme's wash prints as a \
             solid block and the reader sees a different document from the one on \
             screen. Sheet: {css}"
        );
        assert!(
            !css.contains("background: #0a1830;"),
            "the opaque spelling is in the sheet beside the translucent one"
        );

        // An OPAQUE colour keeps the six-digit spelling, which is what makes a theme
        // that states no alpha byte-identical to before this existed (TDD 18.2).
        theme.blockquote_bg = Some(gtk::gdk::RGBA::new(
            0x0a as f32 / 255.0,
            0x18 as f32 / 255.0,
            0x30 as f32 / 255.0,
            1.0,
        ));
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(css.contains("#0a1830"), "sheet: {css}");
        assert!(!css.contains("#0a1830ff"), "sheet: {css}");
    }

    /// TDD 18.19: unset (System, and every shipped theme) ⇒ NO `.comment a` rule at
    /// all — the sink is byte-identical to before the chip could be themed.
    #[test]
    fn annotation_chip_css_is_empty_when_no_chip_key_is_set() {
        let (_, theme) = style();
        assert!(super::annotation_chip_css(&theme).is_empty());
    }

    /// A minimal valid 1×1 PNG — the same fixture shape `sprite.rs`'s own tests use,
    /// named once here because more than one sprite test needs a file that really
    /// decodes rather than a blob that merely passes the size/extension gate.
    const ONE_PIXEL_PNG: [u8; 69] = [
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
        0xFF, 0xFF, 0x3F, 0x00, 0x05, 0xFE, 0x02, 0xFE, 0xDC, 0xCC, 0x59, 0xE7, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn annotation_chip_css_embeds_a_sprite_as_a_data_uri() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chip.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        let (_, mut theme) = style();
        theme.sprites.annotation_chip = Some(crate::sprite::SpriteRef::File(path));
        let css = super::annotation_chip_css(&theme);
        assert!(css.contains("url(data:image/png;base64,"), "{css}");
        assert!(css.contains("image-rendering: pixelated"), "{css}");
    }

    #[test]
    fn annotation_chip_css_carries_the_themed_colours() {
        let (_, mut theme) = style();
        theme.annotation_chip_bg = Some(gtk::gdk::RGBA::new(0.1, 0.2, 0.3, 1.0));
        theme.annotation_chip_fg = Some(gtk::gdk::RGBA::WHITE);
        let css = super::annotation_chip_css(&theme);
        assert!(css.contains(".comment a"), "{css}");
        assert!(css.contains("background: #1a334d"), "{css}");
        assert!(css.contains("color: #ffffff"), "{css}");
    }

    fn html_of(md: &str) -> String {
        let (palette, theme) = style();
        let d = doc::build(md, &RenderOptions::default());
        render(&d, &palette, &theme)
    }

    /// A task item shows its box and no bullet or number beside it (TDD 2.4), whatever a
    /// theme states for the list's own markers.
    #[test]
    fn a_task_item_is_kept_clear_of_a_themes_own_list_markers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dot.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        let mut themes = crate::theme::Themes::builtin();
        themes.merge_over_for_test("[themes.numbered]\nlist_ordered_glyph = \"$\"\n");
        let mut looks: Vec<Theme> = themes
            .chooser_list()
            .iter()
            .map(|entry| themes.resolve(&entry.id))
            .collect();
        let mut sprited = themes.resolve("system");
        sprited.sprites.list_bullet[0] = Some(crate::sprite::SpriteRef::File(path));
        looks.push(sprited);
        let mut marked = 0;
        for theme in looks {
            let css = super::stylesheet(&style().0, &theme, &super::SpriteUris::default());
            if css.contains("li::marker { content:") || css.contains("> li { list-style: none;") {
                marked += 1;
                assert!(
                    css.contains("li.task-list-item::marker { content: none; }"),
                    "{css}"
                );
                assert!(
                    css.contains("li.task-list-item { background: none; }"),
                    "{css}"
                );
            }
        }
        // Three bundled themes, the numbered one and the sprited one.
        assert!(marked >= 5, "only {marked} themes state a marker");
    }

    /// A theme's own glyph stands clear of the item's text at every depth and for a number
    /// too, as a browser's own bullet does (TDD 25.3e).
    #[test]
    fn a_themes_own_list_glyph_ends_with_a_gap() {
        let mut themes = crate::theme::Themes::builtin();
        themes.merge_over_for_test(
            "[themes.all]\nlist_bullet_glyph = \"a\"\nlist_bullet_glyph_2 = \"b\"\n\
             list_bullet_glyph_3 = \"c\"\nlist_ordered_glyph = \"d\"\n",
        );
        for (id, want) in [
            ("all", vec!["a", "b", "c", "d"]),
            ("terminal", vec!["▸", "▸", "▸", "$"]),
            ("pixelquest", vec!["◆", "◆", "◆"]),
            ("candy", vec!["🍬", "🍭", "🍥"]),
        ] {
            let uris = super::SpriteUris::default();
            let css = super::stylesheet(&style().0, &themes.resolve(id), &uris);
            let drawn: Vec<&str> = css
                .lines()
                .filter_map(|line| {
                    line.split_once("::marker { content: \"")?
                        .1
                        .split('"')
                        .next()
                })
                .collect();
            assert_eq!(drawn, want, "{id}: {css}");
            let gaps = css.matches("\" \"\\2002\"; }").count();
            assert_eq!(gaps, want.len(), "{id}: {css}");
        }
    }

    /// A task's box and its text share a line, whatever else the item holds (TDD 2.4f).
    #[test]
    fn a_tasks_text_stands_beside_its_box_whatever_follows_it() {
        let boxed = "<span class=\"task-gutter\"><input type=\"checkbox\" disabled> </span>";
        for (md, want) in [
            ("- [ ] a\n", format!("{boxed}a</li>")),
            ("- [ ] a\n  - b\n", format!("<p>{boxed}a</p>\n<ul>\n<li>b")),
            (
                "- [ ] a\n\n  b\n",
                format!("<p>{boxed}a</p>\n<p>b</p>\n</li>"),
            ),
            (
                "1. [ ] a\n   ```\n   b\n   ```\n",
                format!("<p>{boxed}a</p>\n<pre>"),
            ),
        ] {
            let out = html_of(md);
            assert!(out.contains(&want), "{md:?} gives no {want:?}:\n{out}");
            // What the box takes up is taken back, so the text begins at the item's edge.
            assert!(
                out.contains(
                    "width: max(28px, 20px + 6px, 20px + 6px); \
                     margin-left: min(-28px, -20px - 6px, -20px - 6px);"
                ),
                "{out}"
            );
        }
    }

    /// A section begins a line of its own, so its task's box is taken out of the flow; an
    /// item that holds nothing but its box keeps the line the box stands on.
    #[test]
    fn a_section_that_begins_a_task_stands_beside_its_box() {
        let input = "<input type=\"checkbox\" disabled> </span>";
        let ahead = format!("<span class=\"task-gutter ahead\">{input}\n");
        for (md, want) in [
            (
                "- [ ] <details><summary>T</summary>\n\n  b\n\n  </details>\n",
                format!("{ahead}<details>\n<summary>T</summary>\n<p>b</p>\n</details>\n</li>"),
            ),
            (
                "> 1. [ ] <details open>\n>    <summary>T</summary>\n>\n>    b\n>\n>    </details>\n",
                format!("{ahead}<details open>\n<summary>T</summary>"),
            ),
        ] {
            let out = html_of(md);
            assert!(out.contains(&want), "{md:?} gives no {want:?}:\n{out}");
            assert!(out.contains(".task-gutter.ahead { float: left; }"), "{out}");
        }
    }

    /// A list whose numbers are too wide for the indent is indented by their width; any
    /// other list stands where it did, and so does one whose theme draws no numbers.
    #[test]
    fn a_list_makes_room_for_its_widest_number() {
        for (md, want) in [
            ("1. a\n", "<ol>"),
            ("98. a\n99. b\n", "<ol start=\"98\">"),
            (
                "99. a\n100. b\n",
                "<ol start=\"99\" style=\"padding-left: max(28px, 4ch)\">",
            ),
            (
                "> 2024. a\n",
                "<ol start=\"2024\" style=\"padding-left: max(28px, 5ch)\">",
            ),
            (
                "123456789. a\n",
                "<ol start=\"123456789\" style=\"padding-left: max(28px, 10ch)\">",
            ),
            // A task shows its box and no number.
            (
                "99. a\n100. [ ] b\n",
                "<ol start=\"99\" class=\"task-list\">",
            ),
        ] {
            let out = html_of(md);
            assert!(out.contains(want), "{md:?} gives no {want:?}:\n{out}");
        }
        let mut themes = crate::theme::Themes::builtin();
        themes.merge_over_for_test("[themes.numbered]\nlist_ordered_glyph = \"$\"\n");
        let d = doc::build("2024. a\n", &RenderOptions::default());
        let out = render(&d, &style().0, &themes.resolve("numbered"));
        assert!(out.contains("<ol start=\"2024\">"), "{out}");
    }

    /// **A plain item inside a task list keeps its marker** (TDD 25.3 parity).
    ///
    /// The defect this pins had NO on-screen symptom: the preview draws markers per
    /// item in the gutter, so it was always right, and only an exported file showed
    /// the plain item with no bullet. Nothing asserted it, which is why it stood.
    ///
    /// The oracle is the pair of classes plus the rule that acts on them, because the
    /// failure was a rule reaching further than the thing it was meant to style:
    /// suppression on the LIST hits every item; on the ITEM it hits only the ones that
    /// draw a checkbox. Mutation: moving `list-style: none` back onto `ul.task-list`
    /// fails this.
    #[test]
    fn a_plain_item_beside_a_task_keeps_its_marker_in_the_artefact() {
        let out = html_of("- A plain item\n- [ ] A task\n- [x] A done task\n");

        // The item that draws a checkbox is the only one whose marker is suppressed.
        assert_eq!(
            out.matches("<li class=\"task-list-item\">").count(),
            2,
            "exactly the two checkbox items carry the class:\n{out}"
        );
        assert!(
            out.contains("<li>A plain item"),
            "the plain item must stay unclassed, or the sheet strips its bullet:\n{out}"
        );

        // And the rule that hides a marker is scoped to the ITEM, never the list.
        assert!(
            out.contains("li.task-list-item { list-style: none;"),
            "the suppression must be per item:\n{out}"
        );
        assert!(
            !out.contains("ul.task-list { list-style"),
            "a list-level suppression strips EVERY item's marker — the defect:\n{out}"
        );

        // The list itself still declares that it contains tasks (GitHub's shape), and
        // the checkboxes still render disabled.
        assert!(out.contains("<ul class=\"task-list\">"), "{out}");
        assert!(out.contains("<input type=\"checkbox\" disabled>"), "{out}");
        assert!(
            out.contains("<input type=\"checkbox\" checked disabled>"),
            "{out}"
        );
    }

    /// A list with NO tasks carries none of this markup. Asserted against the emitted
    /// ELEMENTS, not the whole artefact: the stylesheet states `li.task-list-item`
    /// unconditionally, so a bare `contains("task-list")` matches the sheet and fails
    /// on correct output — which is exactly what it did when first written.
    #[test]
    fn an_ordinary_list_carries_no_task_markup() {
        let out = html_of("- one\n- two\n");
        assert!(!out.contains("<ul class=\"task-list\">"), "{out}");
        assert!(!out.contains("<li class=\"task-list-item\">"), "{out}");
        assert!(!out.contains("<input type=\"checkbox\""), "{out}");
        assert!(out.contains("<li>one"), "{out}");
    }

    #[test]
    fn the_artefact_is_one_self_contained_document() {
        let out = html_of("# Title\n\nBody.\n");
        assert!(out.starts_with("<!DOCTYPE html>"));
        assert!(out.contains("<title>Title</title>"));
        assert!(out.trim_end().ends_with("</html>"));
        // Self-contained: the stylesheet is inline, never a link to something that
        // would have to travel with the file.
        assert!(out.contains("<style>"));
        assert!(!out.contains("<link"), "no external stylesheet");
        assert!(!out.contains("<script"), "no script of our own either");
    }

    #[test]
    fn a_script_in_the_source_reaches_the_artefact_neither_executable_nor_as_text() {
        // TDD 25.4 at the sink: the artefact is opened by software this project
        // neither controls nor sandboxes, so this is the boundary that matters most.
        let out = html_of("Hello\n\n<script>alert('x')</script>\n\nBye\n");
        assert!(out.contains("Hello") && out.contains("Bye"));
        assert!(!out.contains("<script>alert"), "executable script emitted");
        assert!(
            !out.contains("alert"),
            "script text emitted as visible text"
        );
    }

    #[test]
    fn text_from_the_document_is_escaped_wherever_it_lands() {
        let out = html_of("A < B & C > D and a \"quote\"\n");
        assert!(out.contains("A &lt; B &amp; C &gt; D"), "{out}");
        // The `<p>` structure is ours; the angle brackets in the content are not.
        assert!(!out.contains("A < B"), "{out}");
    }

    #[test]
    fn a_link_title_and_href_are_escaped_in_attribute_position() {
        let out = html_of("[t](https://e.example/?a=1&b=2 \"a \\\"title\\\"\")\n");
        assert!(out.contains("a=1&amp;b=2"), "{out}");
        assert!(
            !out.contains("\"a \"title\"\""),
            "attribute not escaped: {out}"
        );
    }

    /// TDD 25.4a, asserted on **the artefact's bytes** rather than on the model.
    ///
    /// The model-level test in `export::doc` proves the gate decides correctly; this
    /// proves nothing downstream re-admits what it refused. They are not redundant:
    /// the escaper sits between them and rewrites only `& < > " '`, so a payload made
    /// of anything else travels from model to file unchanged and unremarked. Reading
    /// the emitted `href=` is the only place that is visible.
    #[test]
    fn a_hostile_scheme_never_reaches_an_href_in_the_artefact() {
        let out = html_of(concat!(
            "[a](javascript:alert(document.domain)//#x)\n\n",
            "[b](javascript:alert(1)#x)\n\n",
            "[c](data:text/html,alert#x)\n\n",
            "[d](file:///etc/passwd#x)\n\n",
            "[e](https://example.com#frag)\n\n",
            "[f](TECH.md#module-map)\n\n",
            "[g](#section)\n\n",
            // leading whitespace inside an angle-bracket destination, which
            // both reviewers agreed is exploitable, driven through the real sink.
            "[h](<\tjavascript:alert(1)//#x>)\n\n",
            "[i](< javascript:alert(1)//#x>)\n\n",
            // protocol-relative, a filesystem fetch from a file:// artefact.
            "[j](//evil.example/#x)\n",
        ));
        for refused in [
            "javascript:",
            "data:text/html",
            "file:///etc/passwd",
            "//evil.example",
        ] {
            assert!(
                !out.contains(&format!("href=\"{refused}")),
                "a refused scheme reached an href ({refused}): {out}"
            );
        }
        // The reader still gets every link's words, refused or not.
        for text in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"] {
            assert!(
                out.contains(&format!(">{text}<")),
                "text lost for {text}: {out}"
            );
        }
        // Positive control: the permitted destinations are genuinely present, so the
        // assertions above cannot pass by the emitter having dropped every href.
        //
        // (the whitespace-and-NUL variants are asserted at the gate in
        // `links`, over all ten forms; the Markdown layer resolves entities and
        // angle-bracket destinations differently per form, so pinning them here would
        // be testing the parser rather than the gate.)
        for kept in [
            "href=\"https://example.com#frag\"",
            "href=\"TECH.md#module-map\"",
            "href=\"#section\"",
        ] {
            assert!(
                out.contains(kept),
                "an allowed destination was dropped: {out}"
            );
        }
    }

    #[test]
    fn every_construct_reaches_the_artefact() {
        // TDD 25.3, across the contexts Document Rendering CAM row 2 names.
        let out = html_of(
            "# H\n\n\
             Para with **bold**, *em*, `code`, ~~gone~~, ==mark==, H~2~O, x^2^.\n\n\
             > quoted\n\n\
             - one\n- two\n\n\
             1. first\n\n\
             - [x] done\n\n\
             | a | b |\n|---|---|\n| 1 | 2 |\n\n\
             ```rust\nfn f() {}\n```\n\n\
             ---\n",
        );
        for expected in [
            "<h1",
            "<strong>",
            "<em>",
            "<code>",
            "<del>",
            "<mark>",
            "<sub>",
            "<sup>",
            "<blockquote>",
            "<ul>",
            "<ol>",
            "<table>",
            "<thead>",
            "<tbody>",
            "<th",
            "<td",
            "<pre><code class=\"language-rust\">",
            "<hr>",
            "type=\"checkbox\" checked disabled",
        ] {
            assert!(out.contains(expected), "missing {expected:?} in output");
        }
    }

    #[test]
    fn an_unaligned_column_header_is_classed_flush_left() {
        let out = html_of("| a | b |\n|---|:-:|\n| 1 | 2 |\n");
        assert!(out.contains("<th class=\"a-l\">a</th>"), "{out}");
        assert!(out.contains("<td class=\"a-l\">1</td>"), "{out}");
        assert!(out.contains("<th class=\"a-c\">b</th>"), "{out}");
    }

    #[test]
    fn a_task_item_with_a_nested_list_exports_its_checkbox() {
        let out = html_of("- [x] outer\n  - inner\n");
        assert!(
            out.contains(
                "<li class=\"task-list-item\">\n<p><span class=\"task-gutter\">\
                 <input type=\"checkbox\" checked disabled> </span>outer"
            ),
            "{out}"
        );
    }

    #[test]
    fn a_heading_anchor_is_emitted_so_an_in_document_link_still_works() {
        let out = html_of("# My Section\n\n[go](#my-section)\n");
        assert!(out.contains("id=\"my-section\""), "{out}");
        assert!(out.contains("href=\"#my-section\""), "{out}");
    }

    /// TDD 2.17b — a named anchor is a target in the artefact, in every container, and
    /// takes no paragraph's margin of its own.
    #[test]
    fn a_named_anchor_reaches_the_artefact_in_every_container() {
        let out = html_of(concat!(
            "<a id=\"above\"></a>\n## Title\n\n",
            "## <a name=\"inside\"></a>Second\n\n",
            "Prose <a id=\"prose\"></a>here\n\n",
            "- <a id=\"item\"></a>item\n\n",
            "> <a id=\"quote\"></a>quote\n\n",
            "| h |\n|---|\n| <a id=\"cell\"></a>c |\n\n",
            "<div><a id=\"block\"></a></div>\n\n",
        ));
        for name in ["above", "inside", "prose", "item", "quote", "cell", "block"] {
            let target = format!("<span id=\"{name}\"></span>");
            assert_eq!(out.matches(&target).count(), 1, "{name}: {out}");
        }
        assert!(
            !out.contains("<p><span id=\"above\"></span></p>"),
            "an anchor-only paragraph has nothing to draw: {out}"
        );
        assert!(
            !out.contains("<a id"),
            "the source's own tag never passes through"
        );
    }

    /// TDD 2.26g — an image or an anchor beside a disclosure's tags is on the side of them
    /// the document wrote it, so a reader who opens nothing still sees what is outside.
    #[test]
    fn what_touches_a_disclosures_tags_stays_on_its_own_side_in_the_artefact() {
        let out = html_of(concat!(
            "<details>\n<summary>S</summary>\n<a id=\"in\"></a>\n\n",
            "BODY\n\n</details>\n<a id=\"out\"></a>\n<img src=\"none.png\">\n\nend\n",
        ));
        let at = |needle: &str| {
            assert_eq!(out.matches(needle).count(), 1, "{needle}: {out}");
            out.find(needle)
        };
        let order = [
            at("<details>"),
            at("id=\"in\""),
            at("BODY"),
            at("</details>"),
            at("id=\"out\""),
            at("title=\"Image not found"),
            at("end</p>"),
        ];
        assert!(order.is_sorted(), "{order:?}: {out}");
    }

    /// TDD 2.17b — the artefact's ids answer as the preview's resolver does. A shadowed
    /// `id` left in would come first and capture the fragment.
    #[test]
    fn a_shadowed_named_anchor_is_not_an_id_in_the_artefact() {
        let heading_wins = html_of("Prose <a id=\"setup\"></a>.\n\n# Setup\n");
        assert_eq!(
            heading_wins.matches("id=\"setup\"").count(),
            1,
            "{heading_wins}"
        );
        assert!(heading_wins.contains("<h1 id=\"setup\">"), "{heading_wins}");

        let first_wins = html_of("Top <a id=\"x\"></a>.\n\nNext <a id=\"x\"></a>.\n");
        assert_eq!(first_wins.matches("id=\"x\"").count(), 1, "{first_wins}");

        let beats_alias = html_of("# 🚨 Escalations\n\nText <a id=\"escalations\"></a>.\n");
        assert_eq!(
            beats_alias.matches("id=\"escalations\"").count(),
            1,
            "{beats_alias}"
        );
        assert!(
            !beats_alias.contains("<h1 id=\"-escalations\"><span"),
            "{beats_alias}"
        );
    }

    /// TDD 2.17b — only `id` and `name` are read: an untrusted document's other
    /// attributes stay out.
    #[test]
    fn a_named_anchor_cannot_smuggle_markup_or_attributes_into_the_artefact() {
        let out = html_of("<a id='x\"><script>alert(1)</script>' onclick=\"evil()\" href=\"javascript:x\"></a>\n\ntext\n");
        assert!(!out.contains("<script>alert"), "{out}");
        assert!(!out.contains("onclick"), "{out}");
        assert!(!out.contains("javascript:"), "{out}");
    }

    /// TDD 2.17b — text that only looks like an anchor names nothing.
    #[test]
    fn an_anchor_in_image_alt_text_or_code_is_not_a_target() {
        let out = html_of("![<a id=\"alt\"></a>](x.png)\n\n`<a id=\"code\"></a>`\n");
        assert!(!out.contains("id=\"alt\""), "{out}");
        assert!(!out.contains("id=\"code\""), "{out}");
    }

    /// TDD 2.17 / 25.1 — an emoji heading's emoji-free alias is an anchor in the
    /// artefact too, beside its GitHub id; and an alias some heading's GitHub id
    /// shadows is NOT written, or it would come first and capture the fragment from
    /// the heading the preview resolves it to.
    #[test]
    fn an_emoji_headings_alias_is_an_anchor_unless_a_github_id_shadows_it() {
        let out = html_of("## 🚨 Escalations\n\n[go](#escalations)\n");
        assert!(out.contains("id=\"-escalations\""), "{out}");
        assert!(out.contains("<span id=\"escalations\"></span>"), "{out}");

        let out = html_of("## 🚨 Escalations\n\n> ## Escalations\n");
        assert!(out.contains("id=\"-escalations\""), "{out}");
        assert_eq!(out.matches("id=\"escalations\"").count(), 1, "{out}");
        assert!(!out.contains("<span id=\"escalations\">"), "{out}");
    }

    #[test]
    fn an_annotation_travels_with_its_claim_and_is_listed() {
        // TDD 25.13.
        let out = html_of("The {==claim==}{>>my comment<<} here.\n");
        assert!(out.contains("class=\"claim\""), "{out}");
        assert!(out.contains("my comment"), "{out}");
        assert!(out.contains("<section class=\"annotations\">"), "{out}");
    }

    #[test]
    fn a_bare_highlight_exports_as_a_claim_with_no_aside_and_no_empty_paragraph() {
        // TDD 17.67: highlighted in the page, listed in the summary by its claim alone.
        let out = html_of("The {==claim==} here.\n");
        assert!(out.contains("class=\"claim\""), "{out}");
        assert!(
            !out.contains("class=\"comment\""),
            "no comment, no aside: {out}"
        );
        assert!(out.contains("<section class=\"annotations\">"), "{out}");
        assert!(
            out.contains("<blockquote class=\"claim\">claim</blockquote></li>"),
            "{out}"
        );
        assert!(!out.contains("<p></p>"), "{out}");
    }

    /// TDD 25.13 (the highlight covers exactly the annotated characters): inline code
    /// inside a claim is highlighted with the words around it.
    #[test]
    fn inline_code_inside_a_claim_is_highlighted() {
        let out = html_of("{==see `code` here==}{>>c<<}\n");
        assert!(
            out.contains("claim\"><code>code</code>")
                || out.contains("claim-1\"><code>code</code>"),
            "`code` sits outside every claim span: {out}"
        );
    }

    /// TDD 25.13: the comment follows its whole claim, including a closing code span.
    #[test]
    fn a_claim_ending_in_inline_code_puts_its_aside_after_the_code() {
        let out = html_of("{==ends in `code`==}{>>c<<}\n");
        let code = out.find("<code>code</code>").expect(&out);
        let aside = out.find("class=\"comment\"").expect(&out);
        assert!(code < aside, "aside precedes the code: {out}");
        assert_eq!(out.matches("class=\"comment\"").count(), 1, "{out}");
        assert_eq!(out.matches("id=\"claim-1\"").count(), 1, "{out}");
    }

    /// TDD 25.13 / 17.67: a comment with no claim is in the body as an aside and in the
    /// summary as its comment alone (the preview shows a marker and a card with the
    /// comment and no claim) -- never as a row with an empty quote.
    #[test]
    fn a_claimless_comment_is_in_the_body_and_the_summary_without_an_empty_quote() {
        let out = html_of("First words. {>>a note<<}\n\nSecond.\n");
        let body = &out[..out.find("<section class=\"annotations\">").expect(&out)];
        assert!(body.contains("class=\"comment\""), "{out}");
        let (first, second) = (
            body.find("First words.").unwrap(),
            body.find("Second.").unwrap(),
        );
        let aside = body.find("class=\"comment\"").unwrap();
        assert!(first < aside && aside < second, "aside misplaced: {out}");
        assert!(out.contains("<li><p>a note</p></li>"), "{out}");
        assert!(
            !out.contains("<blockquote class=\"claim\"></blockquote>"),
            "{out}"
        );
        assert_eq!(out.matches("id=\"claim-1\"").count(), 1, "{out}");
    }

    /// 17.68: a comment on a line of its own above a paragraph is placed with that paragraph.
    #[test]
    fn a_claimless_comment_above_a_paragraph_is_exported_with_that_paragraph() {
        let out = html_of("First.\n\n{>>about next<<}\nSecond.\n");
        let body = &out[..out.find("<section class=\"annotations\">").expect(&out)];
        let aside = body.find("about next").expect(&out);
        assert!(body.find("First.").unwrap() < aside, "{out}");
        assert_eq!(body.matches("class=\"comment\"").count(), 1, "{out}");
    }

    /// TDD 18.21 / 25.3 — the artefact shows the per-level heading colour and face the
    /// preview does. Both halves matter: a level the theme states takes its own value,
    /// and a level it leaves empty takes the singular `heading_color`/`heading_font`, so
    /// the sink cannot disagree with the tag about the fallback (the fold is done once,
    /// in `Theme::resolve`, and this only indexes it).
    #[test]
    fn heading_rules_carry_the_per_level_colour_and_face() {
        let (palette, mut theme) = style();
        theme.heading_color = Some(gtk::gdk::RGBA::new(0.0, 0.0, 1.0, 1.0));
        theme.heading_colors = [
            Some(gtk::gdk::RGBA::new(1.0, 0.0, 0.0, 1.0)),
            theme.heading_color,
            theme.heading_color,
            theme.heading_color,
            theme.heading_color,
        ];
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(css.contains("h1 { font-family:"), "{css}");
        let h1 = heading_rule(&css, 1);
        let h2 = heading_rule(&css, 2);
        assert!(h1.contains("color: #ff0000"), "{h1}");
        assert!(h2.contains("color: #0000ff"), "{h2}");
        // h6 folds onto the h5 slot, exactly as the preview's tag does.
        let h6 = heading_rule(&css, 6);
        assert!(h6.contains("color: #0000ff"), "{h6}");
    }

    /// TDD 18.22 / 18.2 — no heading rule and no space above ⇒ the heading rules are
    /// exactly what this sink emitted before either key existed.
    #[test]
    fn heading_rules_are_unchanged_when_the_theme_states_no_rule() {
        let (palette, theme) = style();
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(!css.contains("text-decoration-line"), "{css}");
        assert!(!css.contains("calc("), "{css}");
        assert!(
            css.lines()
                .any(|l| l.starts_with("h1 ") && l.contains("margin: 1.2em 0 4px;")),
            "{css}"
        );
    }

    /// TDD 18.22 / 25.3 — a stated rule and a stated space above reach the artefact.
    #[test]
    fn a_heading_rule_and_its_space_above_reach_the_stylesheet() {
        let (palette, mut theme) = style();
        // Stated for h1 alone, which is also what makes the h2 assertions below a
        // real check that a narrowed key stays narrowed (TDD 18.32).
        theme.heading_rule.overline[0] = crate::theme::LineStyle::Single;
        theme.heading_rule.underline[0] = crate::theme::LineStyle::Wavy;
        theme.heading_rule.underline_color[0] = Some(gtk::gdk::RGBA::new(0.0, 0.0, 1.0, 1.0));
        theme.metrics.heading_space_above = [24, 0, 0, 0, 0];
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let h1 = heading_rule(&css, 1);
        let h2 = heading_rule(&css, 2);
        assert!(
            h1.contains("text-decoration-line: overline underline;"),
            "{h1}"
        );
        // The documented scope limit: CSS carries ONE style and ONE colour for the
        // element, so both sides take the UNDERLINE's. Asserted rather than left to be
        // discovered in a browser.
        assert!(h1.contains("text-decoration-style: wavy;"), "{h1}");
        assert!(h1.contains("text-decoration-color: #0000ff;"), "{h1}");
        assert!(h1.contains("margin: calc(1.2em + 24px) 0"), "{h1}");
        // A level whose space-above is zero keeps the bare flow margin, and a level the
        // theme did not rule carries no decoration at all.
        assert!(h2.contains("margin: 1.2em 0"), "{h2}");
        assert!(!h2.contains("text-decoration-line"), "{h2}");
    }

    /// TDD 18.23 / 18.2 / 25.3 — at the floor the `a` rule is exactly what it always
    /// was (a bare colour; the browser's own solid underline), and `del` carries no
    /// colour rule at all. Stated, both reach the artefact.
    #[test]
    fn the_link_underline_and_strike_colour_reach_the_stylesheet() {
        let (palette, mut theme) = style();
        let plain = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(
            plain
                .lines()
                .any(|l| l.starts_with("a { color: ") && l.ends_with("; }")),
            "{plain}"
        );
        assert!(plain.contains("del {  }"), "{plain}");

        theme.link_underline = crate::theme::LineStyle::Wavy;
        theme.link_underline_color = Some(gtk::gdk::RGBA::new(0.0, 1.0, 0.0, 1.0));
        theme.strikethrough_color = Some(gtk::gdk::RGBA::new(1.0, 0.0, 0.0, 1.0));
        let themed = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let a = themed
            .lines()
            .find(|l| l.starts_with("a "))
            .expect("a rule");
        assert!(a.contains("text-decoration-style: wavy;"), "{a}");
        assert!(a.contains("text-decoration-color: #00ff00;"), "{a}");
        assert!(
            themed.contains("del { text-decoration-color: #ff0000; }"),
            "{themed}"
        );

        // `none` is STATED, not omitted — an omitted line hands the decision back to the
        // reader's browser, which is the drift the whole sheet exists to prevent.
        theme.link_underline = crate::theme::LineStyle::None;
        let off = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let a = off.lines().find(|l| l.starts_with("a ")).expect("a rule");
        assert!(a.contains("text-decoration-line: none;"), "{a}");
    }

    /// TDD 18.24 / 18.2 — no marker key ⇒ the sink emits exactly what it always did:
    /// an `<input type=checkbox>` per task item, and no `::marker` rules at all.
    #[test]
    fn list_markers_are_unchanged_when_the_theme_states_none() {
        let (palette, theme) = style();
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(!css.contains("::marker { content"), "{css}");
        assert!(super::task_marker_html(&theme, true, &super::SpriteUris::default()).is_none());
        assert!(super::task_marker_html(&theme, false, &super::SpriteUris::default()).is_none());
    }

    /// TDD 18.63 — a themed tick makes this sink draw BOTH task boxes itself, the done
    /// one carrying the escaped tick, and states the box's shape in the sheet. Without the
    /// key neither the spans nor the rule exist (the `<input>` control stands).
    /// TDD 18.63 in the HTML: a themed tick with no ink would leave the checked box
    /// empty, so the default checkmark is drawn instead.
    ///
    /// Mutation: drop the `tick_has_ink` guard and the done box holds an empty glyph.
    #[test]
    fn an_inkless_themed_tick_falls_back_to_the_default_checkmark() {
        let (_, mut theme) = style();
        let mut themes = crate::theme::Themes::builtin();
        themes.merge_over_for_test("[themes.tick]\nlist_task_tick_glyph = \"\u{200B}\"\n");
        theme.list_glyphs = themes.resolve("tick").list_glyphs;
        assert!(
            theme.list_glyphs.task_tick.is_some(),
            "precondition: the glyph parses"
        );
        let done = super::task_marker_html(&theme, true, &super::SpriteUris::default())
            .expect("a drawn box");
        assert!(
            done.contains("<svg class=\"tick\"") && done.contains("<path d=\"M0.24 0.52"),
            "the checked box must carry the default checkmark: {done}"
        );
    }

    #[test]
    fn a_themed_tick_draws_both_task_boxes_with_the_tick_in_the_done_one() {
        let (palette, mut theme) = style();
        let bare = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(!bare.contains(".task-marker.boxed"), "{bare}");

        let mut themes = crate::theme::Themes::builtin();
        themes.merge_over_for_test("[themes.tick]\nlist_task_tick_glyph = \"<🍒>\"\n");
        theme.list_glyphs = themes.resolve("tick").list_glyphs;
        let uris = super::SpriteUris::default();
        assert_eq!(
            super::task_marker_html(&theme, true, &uris).as_deref(),
            Some("<span class=\"task-marker boxed done\"><span class=\"tick\">&lt;🍒&gt;</span></span>")
        );
        assert_eq!(
            super::task_marker_html(&theme, false, &uris).as_deref(),
            Some("<span class=\"task-marker boxed todo\"></span>")
        );
        let css = super::stylesheet(&palette, &theme, &uris);
        assert!(css.contains(".task-marker.boxed {"), "{css}");
        assert!(
            css.contains("border:") && css.contains("solid currentColor"),
            "{css}"
        );
        // The box is the same box with a tick or without: nothing in its flow to stand on.
        assert!(
            css.contains(".task-marker.boxed .tick { position: absolute;"),
            "{css}"
        );
        assert!(!css.contains("inline-flex"), "{css}");
    }

    /// TDD 18.24 / 25.3 — a themed glyph reaches the artefact, HTML-ESCAPED, in both of
    /// the two mechanisms HTML has for the two kinds of marker: a `::marker` rule for a
    /// bullet or an ordinal, and inline content for a task's checkbox.
    ///
    /// The escaping is the point. This is the same key the PDF sink escapes for Pango
    /// markup and the gutter takes as plain text, and a single escape is not sufficient
    /// for all three — what leaves this application is opened by software this project
    /// neither controls nor sandboxes.
    #[test]
    fn a_themed_marker_glyph_reaches_the_artefact_html_escaped() {
        let (palette, mut theme) = style();
        let mut themes = crate::theme::Themes::builtin();
        themes.merge_over_for_test(
            "[themes.marks]\nlist_bullet_glyph = \"<b>\"\nlist_ordered_glyph = \"&o\"\n\
             list_task_glyph = \"\\\"t\\\"\"\nlist_task_checked_glyph = \"✔\"\n",
        );
        theme.list_glyphs = themes.resolve("marks").list_glyphs;

        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(
            css.contains("ul > li::marker { content: \"&lt;b&gt;\" \"\\2002\"; }"),
            "{css}"
        );
        assert!(
            css.contains("ol li::marker { content: \"&amp;o\" \"\\2002\"; }"),
            "{css}"
        );
        // Never the raw glyph — an un-escaped `<` here is an injection into a file a
        // browser opens, and an un-escaped `"` ends the CSS string it sits in.
        assert!(!css.contains("content: \"<b>\""), "{css}");

        let checked = super::task_marker_html(&theme, true, &super::SpriteUris::default())
            .expect("a checked glyph");
        // Classed so the sheet can colour it (TDD 18.27) rather than inline-styled.
        assert_eq!(checked, "<span class=\"task-marker\">✔</span>");
        let unchecked = super::task_marker_html(&theme, false, &super::SpriteUris::default())
            .expect("an unchecked glyph");
        // Assert on the glyph INSIDE the wrapper — the wrapper's own `class="…"` carries
        // quotes of its own, so a bare "contains no quote" check would now be measuring
        // this sink's markup rather than the theme's glyph.
        let inner = unchecked
            .trim_start_matches("<span class=\"task-marker\">")
            .trim_end_matches("</span>");
        assert!(!inner.contains('"'), "{inner}");
        assert_eq!(inner, "&quot;t&quot;");
    }

    /// TDD 18.26 — the bullet's depth tiers reach the artefact as depth-SCOPED selectors,
    /// and the cascade does the depth arithmetic.
    ///
    /// Two properties, and the second is the one a reader would not think to check: the
    /// selectors must grow in specificity with depth (so the deeper rule wins without an
    /// `!important`), and they must be BULLET-scoped (`ul > li`, never a bare `li li`) so
    /// a nested ORDERED item keeps the shared colour it has at every depth.
    #[test]
    fn a_bullets_depth_tiers_reach_the_artefact_as_scoped_selectors() {
        let (palette, mut theme) = style();
        let mut themes = crate::theme::Themes::builtin();
        themes.merge_over_for_test(
            "[themes.tiered]\nlist_marker_color = \"#111111\"\nlist_marker_color_2 = \"#222222\"\n\
             list_marker_color_3 = \"#333333\"\nlist_bullet_glyph = \"1\"\n\
             list_bullet_glyph_2 = \"2\"\n",
        );
        let t = themes.resolve("tiered");
        theme.list_marker_color = t.list_marker_color;
        theme.list_bullet_colors = t.list_bullet_colors;
        theme.list_glyphs = t.list_glyphs;
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());

        // The shared rule stays kind-blind, so a numeral at any depth reads it.
        assert!(css.contains("li::marker { color: #111111; }"), "{css}");
        // …and each deeper tier adds one more compound, which is what makes it win.
        assert!(
            css.contains("li ul > li::marker { color: #222222; }"),
            "{css}"
        );
        assert!(
            css.contains("li li ul > li::marker { color: #333333; }"),
            "{css}"
        );
        // Never a bare `li li::marker`: that would catch a nested numbered item too.
        assert!(!css.contains("\nli li::marker"), "{css}");

        // The glyph tiers use the same selectors. Depth 3 inherited depth 2's glyph, so
        // no third rule is emitted — a rule restating what the cascade already says is
        // noise in a file a human reads.
        assert!(
            css.contains("ul > li::marker { content: \"1\" \"\\2002\"; }"),
            "{css}"
        );
        assert!(
            css.contains("li ul > li::marker { content: \"2\" \"\\2002\"; }"),
            "{css}"
        );
    }

    /// TDD 18.26 / 18.2 — a theme that states no depth key emits no depth rule at all,
    /// so the sheet is byte-identical to before the tiers existed. An inherited tier is
    /// exactly the case that must NOT produce a rule.
    #[test]
    fn no_depth_rule_is_emitted_when_every_tier_inherits() {
        let (palette, mut theme) = style();
        theme.list_marker_color = Some(gtk::gdk::RGBA::new(1.0, 0.0, 0.0, 1.0));
        theme.list_bullet_colors = [theme.list_marker_color; crate::theme::BULLET_TIERS];
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(css.contains("li::marker { color: #ff0000; }"), "{css}");
        assert!(!css.contains("li ul > li::marker { color"), "{css}");
        assert!(!css.contains("li li ul > li::marker { color"), "{css}");
    }

    /// TDD 18.27 — the task marker's colour reaches the artefact for BOTH shapes it
    /// takes here: a themed glyph, and the `<input type="checkbox">` this sink falls back
    /// to. `accent-color` is how a checkbox is themed at all — `color` does not reach it,
    /// so styling only the glyph would leave every un-glyphed theme's checkbox on the
    /// reader's default.
    #[test]
    fn the_task_markers_colour_reaches_both_shapes_it_takes() {
        let (palette, mut theme) = style();
        assert!(
            super::task_marker_css(&theme, &super::SpriteUris::default()).is_empty(),
            "no colour stated must emit nothing"
        );
        theme.list_task_color = Some(gtk::gdk::RGBA::new(1.0, 0.0, 1.0, 1.0));
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(css.contains(".task-marker { color: #ff00ff; }"), "{css}");
        assert!(
            css.contains("li.task-list-item input[type=\"checkbox\"] { accent-color: #ff00ff; }"),
            "{css}"
        );
        // The shared marker rule is untouched — a bullet and a numeral keep their colour.
        assert!(css.contains("li::marker { color: "), "{css}");
    }

    /// TDD 18.31 / 18.2 — the rule's sprite reaches the artefact, embedded, tiled, and
    /// REPLACING the flat line rather than sitting over it.
    ///
    /// `background-image` is legitimate HERE and not in the preview, and the asymmetry
    /// is worth pinning: this sink embeds the bytes as a `data:` URI, so there is no
    /// path to resolve; a GTK CSS `url()` needs one, and a built-in theme's sprite has
    /// none (ScrAP-324).
    #[test]
    fn a_rule_sprite_is_embedded_and_replaces_the_flat_line() {
        let (palette, mut theme) = style();
        assert!(
            super::rule_sprite_css(&theme).is_empty(),
            "no sprite stated must emit nothing"
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rule.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        theme.sprites.rule = Some(crate::sprite::SpriteRef::File(path));

        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(css.contains("data:image/png;base64,"), "{css}");
        assert!(css.contains(") repeat-x;"), "tiled, not stretched:\n{css}");
        // The tile's own height, so the artefact shows a whole tile rather than the
        // slice a 1px-high `hr` would clip it to.
        assert!(css.contains("height: 1px;"), "{css}");
        // The flat rule is still emitted above — it is what the artefact falls back to
        // if the sprite is ever refused — and the sprite rule zeroes the border rather
        // than painting over it.
        assert!(css.contains("border-top: 1px solid"), "{css}");
        let sprite_rule = css
            .lines()
            .find(|l| l.contains("background: url("))
            .expect("the sprite rule is emitted");
        assert!(sprite_rule.contains("border: 0;"), "{sprite_rule}");
    }

    /// TDD 18.30 / 18.2 / 25.9 — the table header's ink reaches the artefact from its
    /// own key, and from `heading_color` when the theme states no key of its own.
    #[test]
    fn the_table_header_ink_reaches_the_artefact_from_its_own_key() {
        let (palette, mut theme) = style();
        let th = |css: &str| {
            css.lines()
                .find(|l| l.starts_with("th {"))
                .expect("the header rule is always emitted")
                .to_string()
        };

        theme.table_head_fg = None;
        assert!(
            !th(&super::stylesheet(
                &palette,
                &theme,
                &super::SpriteUris::default()
            ))
            .contains(" color:"),
            "neither key stated must leave the header on the body ink"
        );

        // `Theme::resolve` folds `heading_color` into this slot, so the sink sees one
        // value either way — which is the point: it cannot fold differently from the
        // preview, because it does not fold at all.
        theme.table_head_fg = crate::theme::parse_color("#ffd400");
        let rule = th(&super::stylesheet(
            &palette,
            &theme,
            &super::SpriteUris::default(),
        ));
        assert!(rule.contains(" color: #ffd400;"), "{rule}");
    }

    /// TDD 18.29 / 18.2 — the quote panel reaches the artefact, and an annotation claim
    /// is spared it.
    ///
    /// The claim is why this is its own rule rather than two more properties on the
    /// `blockquote` declaration: a claim is a `<blockquote>` too, wearing its own
    /// highlight wash, and a white quote ink over a pale wash is unreadable. Nothing
    /// else in the sheet could have told you that — the preview has no equivalent,
    /// because a claim there is a tagged run, not a quote.
    #[test]
    fn a_quote_panel_reaches_the_artefact_and_spares_an_annotation_claim() {
        let (palette, mut theme) = style();
        let body_fg = crate::palette::to_hex_rgba(palette.body_fg);
        assert!(
            super::blockquote_panel_css(&theme, &body_fg, &super::SpriteUris::default()).is_empty(),
            "neither key stated must emit nothing"
        );

        theme.blockquote_bg = crate::theme::parse_color("#0a1830");
        theme.blockquote_fg = crate::theme::parse_color("#ffffff");
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(
            css.contains("blockquote { background: #0a1830; color: #ffffff; }"),
            "{css}"
        );
        assert!(
            css.contains(&format!(
                ".annotations blockquote.claim {{ color: {body_fg}; }}"
            )),
            "{css}"
        );

        // Either half alone, and only the half that was stated: a `color:` emitted for
        // a theme that stated only a background would silently re-ink every quote.
        let mut bg_only = theme.clone();
        bg_only.blockquote_fg = None;
        let css = super::blockquote_panel_css(&bg_only, &body_fg, &super::SpriteUris::default());
        assert_eq!(
            css,
            "blockquote { background: #0a1830; }\nblockquote blockquote { background: transparent; }\n",
            "{css}"
        );

        // TDD 2.11b — the panel does NOT nest: an inner level inherits its parent's
        // fill, so depth is carried by the bars alone. Asserted on its own rather than
        // left to the equality above, because the equality would also pass if the
        // suppressing rule were emitted with the wrong VALUE (the page colour, say,
        // which is not always what sits behind a quote) and because this is the clause a
        // future edit is most likely to drop while keeping the rest.
        assert!(
            css.contains("blockquote blockquote { background: transparent; }"),
            "a nested quote must inherit its parent's fill, not paint a second panel \
             over it — with the translucent `blockquote_bg` two shipped themes state, \
             a per-level panel composites with itself and reads darker the deeper it \
             nests: {css}"
        );

        // The INK, by contrast, deliberately DOES cascade to every depth: quoted prose
        // is quoted prose however deep it sits. A suppressing rule for `color` would be
        // a bug, so its absence is asserted rather than assumed.
        let mut fg_only = theme.clone();
        fg_only.blockquote_bg = None;
        let css = super::blockquote_panel_css(&fg_only, &body_fg, &super::SpriteUris::default());
        assert!(
            !css.contains("blockquote blockquote"),
            "the quote INK must reach every nesting depth; only the background is \
             suppressed on nested levels: {css}"
        );
    }

    /// TDD 18.59 — the quote PANEL's sprite reaches the artefact, embedded and tiled,
    /// replacing `blockquote_bg` rather than layering over it, and making a panel on
    /// its own.
    ///
    /// The replacement is asserted as the ABSENCE of the flat colour in the rule: a
    /// shorthand carrying both would put the fill under a tile whose transparent pixels
    /// let it through — visible only for the first theme that ships such a tile.
    #[test]
    fn a_blockquote_panel_sprite_is_embedded_tiled_and_replaces_the_flat_fill() {
        let (_palette, mut theme) = style();
        let body_fg = "#000000".to_string();
        theme.blockquote_bg = crate::theme::parse_color("#00ff00");
        let flat = super::blockquote_panel_css(&theme, &body_fg, &super::SpriteUris::default());
        assert!(
            flat.contains("#00ff00"),
            "the control must put the flat panel in the sheet: {flat}"
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("panel.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        theme.sprites.blockquote_bg = Some(crate::sprite::SpriteRef::File(path.clone()));
        let css = super::blockquote_panel_css(&theme, &body_fg, &super::SpriteUris::default());
        assert!(css.contains("data:image/png;base64,"), "{css}");
        assert!(
            css.contains(") repeat;"),
            "tiled, not stretched or drawn once: {css}"
        );
        assert!(
            !css.contains("#00ff00"),
            "`blockquote_bg` is still in the shorthand behind the tile — the sprite must \
             REPLACE the fill: {css}"
        );
        // The panel still does not nest, tile or no tile (TDD 2.11b).
        assert!(css.contains("blockquote blockquote"), "{css}");

        // And the tile ALONE is a panel: the fill is not a precondition for it.
        theme.blockquote_bg = None;
        let tile_only =
            super::blockquote_panel_css(&theme, &body_fg, &super::SpriteUris::default());
        assert!(
            tile_only.contains("data:image/png;base64,") && tile_only.contains(") repeat;"),
            "a theme stating the panel sprite and no `blockquote_bg` emitted no panel: \
             {tile_only}"
        );
    }

    /// TDD 18.28 — the blockquote bar's sprite reaches the artefact, embedded, tiled,
    /// and REPLACING the flat colour rather than sitting over it.
    ///
    /// The transparent border is that replacement, stated: leaving the border coloured
    /// would put the flat fill under a tile whose transparent pixels let it through, and
    /// it would only ever show for a theme whose tile has some.
    #[test]
    fn a_blockquote_bar_sprite_is_embedded_and_replaces_the_flat_border() {
        let (palette, mut theme) = style();
        assert!(
            super::blockquote_bar_sprite_css(&theme).is_empty(),
            "no sprite stated must emit nothing"
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bar.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        theme.sprites.blockquote_bar = Some(crate::sprite::SpriteRef::File(path));
        theme.metrics.blockquote_bar_width = 24;

        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(css.contains("blockquote::before"), "{css}");
        assert!(css.contains("data:image/png;base64,"), "{css}");
        // Tiled, matching the preview, not stretched to the strip.
        assert!(css.contains(") repeat;"), "{css}");
        // Clipped to the BAR's width, not the sprite's: a background with `repeat-y`
        // would make the strip as wide as the tile, so a theme whose tile is wider than
        // its bar would get a wider bar here than on screen.
        assert!(css.contains("width: 24px;"), "{css}");
        assert!(css.contains("border-left-color: transparent;"), "{css}");
        // The flat rule is still emitted — it reserves the indent, and it is what the
        // artefact falls back to if the file is ever missing or refused.
        assert!(
            css.contains("blockquote { border-left: 24px solid"),
            "{css}"
        );
    }

    /// TDD 18.19/18.24/18.25/18.28 — a **compiled-in** sprite embeds too.
    ///
    /// This sink used to reach the bytes with `std::fs::read` on the resolved path,
    /// which for a built-in theme was a bare theme-relative string: it resolved
    /// against the process's working directory, so an export ran from a different
    /// directory silently dropped the decoration and one run from the source tree
    /// would have "proved" it worked. The sink now reads through
    /// `crate::sprite::bytes`, which answers for either source, so the assertion is
    /// that the artefact carries the picture with no file anywhere.
    #[test]
    fn a_compiled_in_sprite_is_embedded_by_the_html_sink() {
        let (palette, mut theme) = style();
        theme.sprites.blockquote_bar = crate::theme::Themes::builtin()
            .resolve("pixelquest")
            .sprites
            .blockquote_bar;
        theme.metrics.blockquote_bar_width = 24;
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(css.contains("blockquote::before"), "{css}");
        assert!(css.contains("url(data:image/png;base64,"), "{css}");
    }

    /// TDD 18.24 — a marker SPRITE is embedded, so the artefact stays one self-contained
    /// file (the same rule and the same technique 18.19's chip sprite established).
    #[test]
    fn a_marker_sprite_is_embedded_rather_than_referenced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dot.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        let (palette, mut theme) = style();
        let sprite = crate::sprite::SpriteRef::File(path);
        theme.sprites.list_bullet = [
            Some(sprite.clone()),
            Some(sprite.clone()),
            Some(sprite.clone()),
        ];
        theme.sprites.list_task = Some(sprite);
        // A sprite OUTRANKS a glyph for the same marker — the precedence the drawn
        // gutter applies, asserted here so the two sinks cannot drift from it.
        let mut themes = crate::theme::Themes::builtin();
        themes.merge_over_for_test("[themes.marks]\nlist_bullet_glyph = \"x\"\n");
        theme.list_glyphs = themes.resolve("marks").list_glyphs;

        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(css.contains("data:image/png;base64,"), "{css}");
        assert!(css.contains("list-style: none"), "{css}");
        assert!(
            !css.contains("content: \"x\""),
            "sprite must outrank glyph:\n{css}"
        );
        // The task marker's PAYLOAD is in the sheet, once per state; the item carries
        // a class. It used to be a full base64 data URI per `<li>` — see
        // `task_marker_html`. Both sides are asserted, because a class with no rule
        // behind it renders as an empty inline box and reads exactly like a missing
        // marker.
        let uris = super::SpriteUris::default();
        let sheet = super::task_marker_css(&theme, &uris);
        assert!(
            sheet.contains(".task-marker.sprite.todo {")
                && sheet.contains("data:image/png;base64,"),
            "{sheet}"
        );
        let task = super::task_marker_html(&theme, false, &uris).expect("a task sprite");
        assert_eq!(task, "<span class=\"task-marker sprite todo\"></span>");
        assert!(
            !task.contains("data:"),
            "the item must reference the sheet's copy, never carry its own: {task}"
        );
    }

    /// **A sprite's payload appears ONCE in the artefact, however many times it is
    /// used.**
    ///
    /// Every other marker sprite reached the file as one CSS rule holding one copy; the
    /// task marker was the exception and nothing marked it as one. With
    /// `SPRITE_EMBED_CAP` at 512 KiB and base64's ~4/3 inflation, a 500-item task list
    /// produced roughly **340 MB of HTML** from a single PNG, with 500 re-reads and
    /// re-encodes.
    ///
    /// 200 items, because the failure is linear in the item count and one item cannot
    /// see it: the broken build and the fixed one produce identical output for a
    /// one-item list.
    #[test]
    fn a_task_sprites_payload_appears_once_however_many_items_use_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("box.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        let (palette, mut theme) = style();
        let sprite = crate::sprite::SpriteRef::File(path);
        theme.sprites.list_task = Some(sprite.clone());
        theme.sprites.list_task_checked = Some(sprite);

        let md: String = (0..200)
            .map(|n| format!("- [{}] item {n}\n", if n % 2 == 0 { ' ' } else { 'x' }))
            .collect();
        let d = doc::build(&md, &crate::export::RenderOptions::default());
        let out = render(&d, &palette, &theme);

        // The fixture must actually be 200 marked items, or the count below is a
        // property of an empty list.
        assert_eq!(
            out.matches("task-marker").count(),
            200 + 2,
            "{}",
            &out[..400]
        );
        assert_eq!(
            out.matches("data:image/png;base64,").count(),
            1,
            "the sprite's payload is embedded once per USE instead of once per file"
        );
    }

    /// The stylesheet rule that styles `<summary>`, or `""` when the sheet emits none.
    fn summary_rule(css: &str) -> String {
        css.lines()
            .find(|line| line.starts_with("summary {"))
            .unwrap_or("")
            .to_string()
    }

    /// **TDD 18.51 / 18.2 — the disclosure summary's band and ink reach the artefact,
    /// and a theme stating neither emits no `summary` rule at all.**
    ///
    /// Both directions in one body: the absence half alone is satisfied by a sink that
    /// ignores the keys entirely, and the presence half alone says nothing about what
    /// an untouched theme renders. All three fills are covered because they are three
    /// code paths and the sprite has to outrank the other two — the same precedence the
    /// drawn preview and the PDF sink apply.
    #[test]
    fn the_disclosure_summary_rule_is_opt_in_and_carries_the_band_and_the_ink() {
        let (palette, mut theme) = style();
        let bare = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(
            !bare.contains("summary {"),
            "a theme that bands and inks nothing must emit no summary rule at all"
        );

        // The ink alone: a colour with no band beside it, which is the split
        // `disclosure_fg` exists for.
        theme.disclosure_fg = crate::theme::parse_color("#ffe9a8");
        let inked = summary_rule(&super::stylesheet(
            &palette,
            &theme,
            &super::SpriteUris::default(),
        ));
        assert!(inked.contains("color: #ffe9a8"), "{inked}");
        assert!(!inked.contains("background"), "{inked}");

        // …and the band beside it, flat first.
        theme.disclosure_band_color = crate::theme::parse_color("#339966");
        theme.metrics.disclosure_band_radius = 8;
        let flat = summary_rule(&super::stylesheet(
            &palette,
            &theme,
            &super::SpriteUris::default(),
        ));
        assert!(flat.contains("background: #339966;"), "{flat}");
        assert!(flat.contains("border-radius: 8px;"), "{flat}");
        assert!(flat.contains("color: #ffe9a8"), "{flat}");

        // A gradient replaces the flat fill, and needs that fill to start from — the
        // same precondition `heading_band_gradient_to_color` carries.
        theme.disclosure_band_gradient_to = crate::theme::parse_color("#000000");
        let grad = summary_rule(&super::stylesheet(
            &palette,
            &theme,
            &super::SpriteUris::default(),
        ));
        assert!(
            grad.contains("background: linear-gradient(#339966, #000000);"),
            "{grad}"
        );

        // …and a sprite outranks both, tiled at its natural size.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("band.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        theme.sprites.disclosure_band = Some(crate::sprite::SpriteRef::File(path));
        crate::sprite::clear_cache();
        let tiled = summary_rule(&super::stylesheet(
            &palette,
            &theme,
            &super::SpriteUris::default(),
        ));
        assert!(tiled.contains("url(data:image/png;base64,"), "{tiled}");
        assert!(tiled.contains("repeat;"), "{tiled}");
        assert!(
            !tiled.contains("linear-gradient") && !tiled.contains("background: #339966"),
            "a sprite REPLACES the fill and the gradient rather than layering over \
             them — a transparent tile would otherwise let the colour bleed through: \
             {tiled}"
        );
        crate::sprite::clear_cache();
    }

    /// TDD 18.25 / 18.2 — no banded level ⇒ no `background` on any heading rule, so an
    /// untouched theme's headings are byte-identical to before the decoration existed.
    #[test]
    fn heading_rules_carry_no_band_when_the_theme_bands_nothing() {
        let (palette, theme) = style();
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        for level in 1..=6 {
            let rule = heading_rule(&css, level);
            assert!(!rule.contains("background"), "{rule}");
            assert!(!rule.contains("border-radius"), "{rule}");
        }
    }

    /// TDD 18.25 / 25.3 — a banded level reaches the artefact, and ONLY the levels the
    /// theme bands. All three fills are covered because they are three code paths and
    /// the sprite has to outrank the other two, which is the same precedence the drawn
    /// preview applies.
    #[test]
    fn a_banded_heading_level_reaches_the_stylesheet() {
        let (palette, mut theme) = style();
        theme.heading_band.fills[0] = Some(gtk::gdk::RGBA::new(0.2, 0.4, 0.6, 1.0));
        theme.metrics.heading_band_radius[0] = 8;
        let flat = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let h1 = heading_rule(&flat, 1);
        let h2 = heading_rule(&flat, 2);
        assert!(h1.contains("background: #336699;"), "{h1}");
        assert!(h1.contains("border-radius: 8px;"), "{h1}");
        // The band's internal padding, and the `box-sizing` that makes it inset the TEXT
        // rather than widen the band past the content column — without it the rule reads
        // right and renders as the bug it was meant to fix.
        assert!(h1.contains("box-sizing: border-box;"), "{h1}");
        assert!(h1.contains("padding: 0 12px;"), "{h1}");
        // An unbanded level gets neither — a padded box with no fill in it.
        assert!(!h2.contains("padding"), "{h2}");
        assert!(!h2.contains("box-sizing"), "{h2}");
        // A level the theme did not band carries nothing — including no radius, which
        // would otherwise round a box with no fill in it.
        assert!(!h2.contains("background"), "{h2}");
        assert!(!h2.contains("border-radius"), "{h2}");

        theme.heading_band.gradient_to[0] = Some(gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 1.0));
        let grad = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let h1 = heading_rule(&grad, 1);
        assert!(
            h1.contains("background: linear-gradient(#336699, #000000);"),
            "{h1}"
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("band.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        theme.sprites.heading_band[0] = Some(crate::sprite::SpriteRef::File(path));
        let sprite = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let h1 = heading_rule(&sprite, 1);
        assert!(h1.contains("url(data:image/png;base64,"), "{h1}");
        // Tiled, matching the preview's `widgets::tile_texture` — not stretched to the box.
        assert!(h1.contains(") repeat;"), "{h1}");
        // …and it outranks the gradient that is still stated.
        assert!(!h1.contains("linear-gradient"), "{h1}");
    }

    /// A band SCENE composites over the band's own surface rather than replacing it,
    /// and is drawn once — the artefact's half of `widgets::draw_scene_into`.
    ///
    /// This is the property that separates a scene from `heading_band_sprite` beside it,
    /// and every assertion here is one a naive "emit another background" implementation
    /// gets wrong: the scene must be the FRONT layer, the fill must survive underneath
    /// it, and it must not repeat. The last of those is one token (`no-repeat`) whose
    /// loss would silently turn this into a second tiling path.
    /// The quote panel's scene layers over its fill in the BOTTOM-RIGHT corner and is
    /// drawn once — the artefact's half of `widgets::draw_scene_corner`.
    ///
    /// `bottom` is the assertion that separates this from the heading band's scene: a
    /// band anchors to an edge and fits its height, a quote panel anchors to a corner
    /// because its height is however long the quote is. A copy-paste of the band rule
    /// would emit `center` and pass every other assertion here.
    #[test]
    fn a_quote_panel_scene_sits_bottom_right_over_the_fill() {
        let (_palette, mut theme) = style();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reef.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        theme.blockquote_bg = Some(gtk::gdk::RGBA::new(0.2, 0.4, 0.6, 1.0));
        theme.sprites.blockquote_scene = Some(crate::sprite::SpriteRef::File(path));
        let css = super::blockquote_panel_css(&theme, "#000000", &super::SpriteUris::default());

        assert!(css.contains("url(data:image/png;base64,"), "{css}");
        assert!(css.contains("right bottom no-repeat"), "{css}");
        // The fill SURVIVES under it — a scene that replaced it would drop quoted text
        // onto the page instead of onto the panel.
        assert!(css.contains("#336699"), "the fill must remain: {css}");
        // One declaration carrying both, scene first; two would overwrite, not layer.
        // Scoped to the `blockquote` rule: the nested-quote reset below is a second,
        // legitimate `background:` and counting the whole sheet would fold them together.
        let first = css.lines().next().unwrap_or_default();
        assert_eq!(
            first.matches("background:").count(),
            1,
            "scene and fill must be layers of ONE background: {first}"
        );
        // …and the scene does NOT nest, for the same reason the fill does not: a nested
        // level shows its parent's panel, so a second scene drawn over it would stack two
        // seabeds on one quote. The preview gets this from painting depth 1 only.
        assert!(
            css.contains("blockquote blockquote { background: transparent; }"),
            "a nested quote must reset the whole background, scene included: {css}"
        );
    }

    /// TDD 18.54 — a scene PINNED to a corner is a different declaration, not a moved
    /// one: the corner's own `background-position` keywords and **no size**, so the
    /// browser draws the image at its intrinsic size exactly as the preview draws it at
    /// its natural size.
    ///
    /// ⚠️ The `/ auto 100%` fit must be ABSENT, and that is the half worth asserting:
    /// a corner keyword with the fit still attached would place the scene correctly and
    /// silently rescale it to the band's height, which is precisely the rendering the
    /// anchor exists to escape — and it looks right in any screenshot of a band whose
    /// height happens to match the art.
    #[test]
    fn a_corner_anchored_scene_is_pinned_at_its_own_size_in_that_corner() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();

        for (anchor, keywords) in [
            (crate::theme::SceneAnchor::TopLeft, "left top"),
            (crate::theme::SceneAnchor::TopRight, "right top"),
            (crate::theme::SceneAnchor::BottomLeft, "left bottom"),
            (crate::theme::SceneAnchor::BottomRight, "right bottom"),
        ] {
            let (palette, mut theme) = style();
            theme.heading_band.fills[0] = Some(gtk::gdk::RGBA::new(0.2, 0.4, 0.6, 1.0));
            theme.sprites.heading_band_scene[0] =
                Some(crate::sprite::SpriteRef::File(path.clone()));
            theme.heading_band.scene_anchor[0] = Some(anchor);
            let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
            let h1 = heading_rule(&css, 1);

            assert!(
                h1.contains(&format!("{keywords} no-repeat")),
                "{anchor:?} must hang in its own corner: {h1}"
            );
            assert!(
                !h1.contains("auto 100%"),
                "{anchor:?} must NOT carry the fit — a pinned scene keeps its own size: {h1}"
            );
            assert!(
                h1.contains("#336699"),
                "the fill still survives under a pinned scene: {h1}"
            );
        }
    }

    #[test]
    fn a_band_scene_layers_over_the_fill_and_does_not_repeat() {
        let (palette, mut theme) = style();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();

        theme.heading_band.fills[0] = Some(gtk::gdk::RGBA::new(0.2, 0.4, 0.6, 1.0));
        theme.sprites.heading_band_scene[0] = Some(crate::sprite::SpriteRef::File(path));
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let h1 = heading_rule(&css, 1);

        assert!(h1.contains("url(data:image/png;base64,"), "{h1}");
        // Fitted to the band's HEIGHT with the width left to the source's aspect, and
        // anchored to the RIGHT edge — the declaration of the fit the preview computes.
        assert!(h1.contains("right center / auto 100% no-repeat"), "{h1}");
        // The flat fill SURVIVES under it. A scene that replaced the fill would leave
        // the heading ink on the page instead of on the band, which is the whole reason
        // this decoration composites.
        assert!(
            h1.contains("#336699"),
            "the fill must remain under the scene: {h1}"
        );
        // One `background:` declaration carrying both, scene first — a second
        // declaration would overwrite the first rather than layer over it.
        assert_eq!(
            h1.matches("background:").count(),
            1,
            "scene and fill must be layers of ONE background, not two declarations: {h1}"
        );
    }

    /// A scene ALONE is a band, exactly as a sprite alone is — the artefact's half of
    /// `theme::Band::is_present`. A level stating only a scene used to be no band at
    /// all on every renderer (ScrAP-324's class), so this pins the emptier half.
    #[test]
    fn a_scene_alone_is_a_band() {
        let (palette, mut theme) = style();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.png");
        std::fs::write(&path, ONE_PIXEL_PNG).unwrap();
        theme.sprites.heading_band_scene[0] = Some(crate::sprite::SpriteRef::File(path));
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let h1 = heading_rule(&css, 1);
        assert!(
            h1.contains("no-repeat"),
            "a scene with no fill must still paint: {h1}"
        );
    }

    /// TDD 18.64: the sheet gives a header's suggestions their own inks where the page's
    /// cannot be read there, and no rule where they can.
    #[test]
    fn a_headers_suggestion_inks_reach_the_artefact() {
        use crate::palette::CodeSurface;
        let themes = crate::theme::Themes::builtin();
        let sheet = |id: &str| {
            let theme = themes.resolve(id);
            let palette = Palette::for_paper(&theme);
            let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
            (css, palette.suggestion_inks.on(CodeSurface::TableHead))
        };
        let (css, head) = sheet("pixelquest");
        for (class, ink) in [
            ("claim-addition", head.addition.fg),
            ("claim-deletion", head.deletion.fg),
        ] {
            let rule = format!("th .{class} {{ color: {};", super::to_hex_rgba(ink));
            assert!(css.contains(&rule), "no `{rule}` in:\n{css}");
        }
        assert!(
            css.lines().any(|l| l.starts_with("th .claim-deletion")
                && l.contains("text-decoration-color: currentColor")),
            "the header's strike line must follow its ink:\n{css}"
        );
        let (css, _) = sheet("terminal");
        assert!(!css.contains("th .claim-addition"), "{css}");
    }

    /// The chip reaches the artefact per SURFACE (TDD 18.61 / 25.9): one descendant
    /// selector per banded level, one for the quote panel, one for a header cell — and
    /// a level the theme does not band contributes nothing, so the page's `code` rule
    /// is all that reaches it.
    ///
    /// **And the order is load-bearing**: `pre code { background: none }` must still
    /// win inside a quote or a heading, and it does so only because these are
    /// equal-specificity selectors emitted BEFORE it.
    #[test]
    fn the_chip_reaches_the_artefact_on_every_surface_it_sits_on() {
        let mut themes = crate::theme::Themes::builtin();
        themes.merge_over_for_test(
            "[themes.chips]\nbackground = \"#ffffff\"\nforeground = \"#111111\"\n\
             heading_band_color_h2 = \"#5b2e1c\"\nheading_color_h2 = \"#fff3c4\"\n\
             blockquote_bg = \"#2b8ff0\"\nblockquote_fg = \"#17263b\"\n\
             table_head_bg = \"#22603a\"\ntable_head_fg = \"#ffd400\"\n",
        );
        let theme = themes.resolve("chips");
        let palette = Palette::from_base(
            theme.background.unwrap(),
            theme.foreground.unwrap(),
            theme.foreground.unwrap(),
            gtk::gdk::RGBA::new(0.2, 0.5, 0.9, 1.0),
            &theme,
        );
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        let chips = palette.code_chips;
        use crate::palette::CodeSurface;

        for (selector, surface) in [
            ("h2 code", CodeSurface::Heading(1)),
            ("blockquote code", CodeSurface::Quote),
            ("th code", CodeSurface::TableHead),
        ] {
            let hex = chips.hex_on(surface).expect("this surface carries a chip");
            assert!(
                css.contains(&format!("{selector} {{ background: {hex}; }}")),
                "{selector} must carry its own chip: {css}"
            );
        }
        assert!(
            !css.contains("h3 code"),
            "an unbanded level states no chip of its own: {css}"
        );
        let quote = css
            .find("blockquote code")
            .expect("the quote rule is emitted");
        let surfaces = css.find("h2 code").expect("the surface rules are emitted");
        assert!(
            quote < surfaces,
            "the quote rule must come BEFORE the heading rules, so a banded heading \
             inside a quote takes its band's chip as the preview and PDF do: {css}"
        );
        let pre_code = css.find("pre code").expect("the pre rule is emitted");
        assert!(
            surfaces < pre_code,
            "`pre code {{ background: none }}` must come LAST or a fenced block inside \
             a quote takes the quote's chip — equal specificity is decided by order"
        );
    }

    /// A band that is a tile with no colour under it has no chip, and the HTML must take
    /// the page's chip OFF it, as the preview and PDF draw none there. Writing nothing
    /// let the bare `code` rule match `h1 code` and draw the page chip over the tile.
    ///
    /// Mutation: drop the `None if paints` arm in `code_surface_css` and this fails.
    #[test]
    fn a_tile_only_band_takes_the_page_chip_off_its_code() {
        let mut theme = crate::theme::Themes::builtin().resolve("default");
        theme.sprites.heading_band[0] =
            Some(crate::sprite::SpriteRef::Compiled("nothing-in-particular"));
        let palette = Palette::from_base(
            gtk::gdk::RGBA::new(1.0, 1.0, 1.0, 1.0),
            gtk::gdk::RGBA::new(0.1, 0.1, 0.1, 1.0),
            gtk::gdk::RGBA::new(0.1, 0.1, 0.1, 1.0),
            gtk::gdk::RGBA::new(0.2, 0.5, 0.9, 1.0),
            &theme,
        );
        assert!(palette
            .code_chips
            .hex_on(crate::palette::CodeSurface::Heading(0))
            .is_none());
        let css = super::stylesheet(&palette, &theme, &super::SpriteUris::default());
        assert!(
            css.contains("h1 code { background: none; }"),
            "a tile-only band must take the page chip off its runs: {css}"
        );
    }

    #[test]
    fn every_styling_value_comes_from_the_theme_rather_than_a_literal() {
        // TDD 25.9. Two themes with different pages must produce different CSS; a
        // literal would make them identical, which is the defect this catches.
        let d = doc::build("# T\n\nbody\n", &RenderOptions::default());
        let theme = crate::theme::Themes::builtin().resolve("system");
        let light = Palette::from_base(
            gtk::gdk::RGBA::WHITE,
            gtk::gdk::RGBA::BLACK,
            gtk::gdk::RGBA::BLACK,
            gtk::gdk::RGBA::new(0.2, 0.5, 0.9, 1.0),
            &theme,
        );
        let dark = Palette::from_base(
            gtk::gdk::RGBA::new(0.1, 0.1, 0.1, 1.0),
            gtk::gdk::RGBA::WHITE,
            gtk::gdk::RGBA::WHITE,
            gtk::gdk::RGBA::new(0.2, 0.5, 0.9, 1.0),
            &theme,
        );
        let a = render(&d, &light, &theme);
        let b = render(&d, &dark, &theme);
        assert_ne!(a, b, "the two palettes produced identical CSS — a literal?");
        assert!(a.contains(&crate::palette::to_hex_rgba(light.page_bg)));
        assert!(b.contains(&crate::palette::to_hex_rgba(dark.page_bg)));
    }

    #[test]
    fn base64_matches_the_standard_for_every_padding_case() {
        // The three quantum remainders, which is where a hand-rolled encoder goes
        // wrong. Vectors are RFC 4648's own.
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn base64_round_trips_every_byte_value() {
        // A hand-rolled encoder must be right for the whole byte range, not just for
        // text — an image is arbitrary bytes.
        let bytes: Vec<u8> = (0u8..=255).collect();
        let encoded = base64(&bytes);
        assert_eq!(encoded.len(), 344, "256 bytes → 344 base64 chars");
        assert!(
            encoded
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '='),
            "non-base64 character emitted"
        );
        // Decode it back, at every padding length (0, 2 and 1 `=`), so a mangled byte
        // or a wrong tail fails rather than merely producing valid-looking characters.
        for len in [256, 255, 254, 0] {
            assert_eq!(
                decode_base64(&base64(&bytes[..len])),
                &bytes[..len],
                "{len} bytes"
            );
        }
    }

    /// An independent standard-base64 decoder for the round trip above — written from
    /// the alphabet, sharing nothing with the encoder under test.
    fn decode_base64(text: &str) -> Vec<u8> {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        assert_eq!(text.len() % 4, 0, "base64 comes in four-character groups");
        let mut out = Vec::new();
        for group in text.as_bytes().chunks(4) {
            let sextets: Vec<u32> = group
                .iter()
                .take_while(|&&c| c != b'=')
                .map(|c| {
                    let i = ALPHABET.iter().position(|a| a == c).expect("base64 char");
                    u32::try_from(i).expect("index fits")
                })
                .collect();
            let word = sextets
                .iter()
                .chain(std::iter::repeat(&0))
                .take(4)
                .fold(0u32, |acc, s| (acc << 6) | s);
            let [_, b0, b1, b2] = word.to_be_bytes();
            out.extend_from_slice(&[b0, b1, b2][..sextets.len() - 1]);
        }
        out
    }

    #[test]
    fn a_local_image_is_embedded_as_a_data_uri_so_the_file_can_be_moved() {
        // TDD 25.12. A one-pixel PNG beside the document, admitted by the containment
        // gate, must arrive in the artefact as bytes rather than as a path.
        let dir = tempfile::tempdir().expect("temp dir");
        let png: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        let mut bytes = png.to_vec();
        bytes.extend_from_slice(b"not really a png body, but the magic is what we sniff");
        std::fs::write(dir.path().join("pic.png"), &bytes).expect("write");
        let d = doc::build(
            "![alt](pic.png)\n",
            &RenderOptions {
                doc_dir: Some(dir.path().to_path_buf()),
                allow_unsafe_images: false,
            },
        );
        let (palette, theme) = style();
        let out = render(&d, &palette, &theme);
        assert!(out.contains("src=\"data:image/png;base64,"), "{out}");
        assert!(!out.contains("src=\"pic.png\""), "a path survived: {out}");
    }

    #[test]
    fn an_image_outside_the_document_folder_is_a_named_placeholder_not_a_silent_gap() {
        let dir = tempfile::tempdir().expect("temp dir");
        let outside = dir.path().parent().map(|p| p.join("escaped.png"));
        let _ = outside;
        let d = doc::build(
            "![alt](../escaped.png)\n",
            &RenderOptions {
                doc_dir: Some(dir.path().join("sub")),
                allow_unsafe_images: false,
            },
        );
        let (palette, theme) = style();
        let out = render(&d, &palette, &theme);
        assert!(out.contains("missing-image"), "{out}");
        assert!(!out.contains("base64"), "nothing was embedded: {out}");
    }

    #[test]
    fn a_referenced_remote_image_makes_the_artefact_say_so() {
        let d = doc::build(
            "![a](https://example.com/x.png)\n",
            &RenderOptions {
                doc_dir: None,
                allow_unsafe_images: true,
            },
        );
        let (palette, theme) = style();
        let out = render(&d, &palette, &theme);
        assert!(out.contains("export-note"), "{out}");
        assert!(out.contains("src=\"https://example.com/x.png\""), "{out}");
    }

    #[test]
    fn escape_covers_both_text_and_attribute_positions() {
        assert_eq!(escape("<&>\"'"), "&lt;&amp;&gt;&quot;&#39;");
    }
    /// **Rubric 2.26g, at the sink.** The artefact carries a real `<details>`, so the
    /// reader of an exported file gets the construct the document wrote — the summary,
    /// the whole body, and the affordance itself — rather than a flattened impression
    /// of it.
    ///
    /// MEASURED before this: the body was exported (it is ordinary Markdown events)
    /// and the summary label appeared nowhere at all.
    #[test]
    fn a_disclosure_exports_as_a_real_details_element() {
        let out = html_of("<details>\n<summary>Show me</summary>\n\nbody **text**\n\n</details>\n");
        assert!(out.contains("<details>"), "{out}");
        assert!(out.contains("<summary>Show me</summary>"), "{out}");
        assert!(
            out.contains("<strong>text</strong>"),
            "the body is Markdown: {out}"
        );
        assert!(out.contains("</details>"), "{out}");
    }

    /// The `open` attribute follows the DOCUMENT. An export is the document, not the
    /// viewport, so what the reader had expanded when they exported changes nothing.
    #[test]
    fn the_open_attribute_follows_the_source() {
        assert!(
            html_of("<details open>\n<summary>S</summary>\n\nb\n\n</details>\n")
                .contains("<details open>")
        );
        assert!(
            !html_of("<details>\n<summary>S</summary>\n\nb\n\n</details>\n")
                .contains("<details open>")
        );
    }

    /// A summary is escaped like any other text — it comes from an untrusted document
    /// (TDD 2.7), and it is the one string in this construct that reaches the artefact
    /// from inside raw HTML.
    #[test]
    fn a_summary_label_is_escaped() {
        let out = html_of("<details>\n<summary>a &lt; b &amp; c</summary>\n\nx\n\n</details>\n");
        assert!(
            !out.contains("<summary>a < b"),
            "the label must not reach the artefact as live markup: {out}"
        );
    }
}

//! Pango markup for an [`ExportDoc`]'s inline runs.
//!
//! Spelling, not rendering: every construct was already identified upstream, so
//! nothing here decides what anything *is* — it chooses how each one is written for
//! Pango. Separate from [`super::pdf`] because measuring and drawing is a different
//! job from serialising, and the two grew past one file.
//!
//! **Everything from the document is escaped.** Switching a run to markup makes every
//! interpolated string an injection and breakage surface, and a Pango parse failure
//! renders the whole run **empty** — silently, with no crash and no warning
//! (ScrAP-163). So an un-escaped string here is not a cosmetic defect; it is a blank
//! page.

use super::pdf::{BASE_PT, PANGO_WEIGHT_NORMAL};
use super::{ExportDoc, ImageSource, Inline};
use crate::pangospan::Span;
use crate::theme::Theme;
use std::fmt::Write as _;

/// How much smaller a comment is than the page's own text: a step of Pango's size scale, its
/// `small`. In points it is the same one wherever the comment stands, where `small` is one
/// step from whatever the text around it is set in.
const NOTE_SCALE: f64 = 1.0 / 1.2;

/// What an inline run takes from the surface it sits on, which only the caller knows.
#[derive(Clone, Copy, Default)]
pub(super) struct RunInks<'a> {
    /// The inline-code chip's fill (`palette::CodeChips`).
    pub(super) chip: Option<gtk::gdk::RGBA>,
    /// A link's ink where the theme's own cannot be read (`palette::LinkInks`).
    pub(super) link: Option<gtk::gdk::RGBA>,
    /// A suggested edit's colours there (`palette::SuggestionInks`).
    pub(super) suggestions: crate::palette::SuggestionPair,
    /// The page's own face, where the run is in a block that is set in another: what a
    /// comment in it is set in.
    pub(super) page_face: Option<&'a str>,
}

/// Pango markup for an inline run, every string escaped.
///
/// Markup, not a second renderer: the constructs were already identified upstream, so
/// this only chooses how each one is *spelled* for Pango.
pub(super) fn inline_markup(
    inlines: &[Inline],
    doc: &ExportDoc,
    theme: &Theme,
    surface: RunInks,
) -> String {
    markup_within(None, inlines, doc, theme, surface)
}

/// [`inline_markup`] in a span `of` its own, if there is one.
fn markup_within(
    of: Option<Span>,
    inlines: &[Inline],
    doc: &ExportDoc,
    theme: &Theme,
    surface: RunInks,
) -> String {
    let mut run = Run {
        doc,
        theme,
        page_face: surface.page_face,
        out: String::new(),
        around: Vec::new(),
    };
    match of {
        Some(span) => run.within(span, inlines, surface),
        None => run.emit(inlines, surface),
    }
    run.out
}

/// A comment as its margin note, in the one look it has wherever in the page it stands
/// (TDD 25.36): its size, weight and face are stated, for a heading, a header cell or a
/// section's label would lend it theirs. `None` for a bare highlight, which has no comment (TDD 17.67).
///
/// `page_face` is [`RunInks::page_face`].
pub(super) fn comment_markup(
    idx: usize,
    doc: &ExportDoc,
    theme: &Theme,
    page_face: Option<&str>,
) -> Option<String> {
    let comment = &doc.annotations.get(idx)?.comment;
    if comment.is_empty() {
        return None;
    }
    // TDD 18.19: the chip's colour keys, applied to the note's background/ink. A sprite has
    // no expression here (Pango markup carries no inline image), which is a scope limit
    // stated once here rather than silently absent.
    let mut attrs = format!(
        " size=\"{}\" weight=\"{PANGO_WEIGHT_NORMAL}\" style=\"italic\"",
        (BASE_PT * NOTE_SCALE * f64::from(gtk::pango::SCALE)) as i32,
    );
    if let Some(face) = page_face {
        let _ = write!(attrs, " font_family=\"{}\"", escape_pango(face));
    }
    if let Some(bg) = theme.annotation_chip_bg {
        let _ = write!(attrs, " background=\"{}\"", crate::palette::to_hex_rgba(bg));
    }
    if let Some(fg) = theme.annotation_chip_fg {
        let _ = write!(attrs, " foreground=\"{}\"", crate::palette::to_hex_rgba(fg));
    }
    Some(format!("<span{attrs}>[{}]</span>", escape_pango(comment)))
}

/// One inline run being written.
struct Run<'a> {
    doc: &'a ExportDoc,
    theme: &'a Theme,
    page_face: Option<&'a str>,
    out: String,
    /// The spans open around the point reached, outermost first.
    around: Vec<Span>,
}

impl Run<'_> {
    fn emit(&mut self, inlines: &[Inline], surface: RunInks) {
        for inline in inlines {
            match inline {
                Inline::Text { text, .. } => self.out.push_str(&escape_pango(text)),
                Inline::Code { text: c, .. } => {
                    // The chip, from the ONE builder the preview's table cell also reads.
                    // `surface` is the caller's, because the fill is a function of the SURFACE
                    // this run sits on — a banded heading, a quote panel, a header cell —
                    // and only the caller knows which (`palette::CodeChips`; ScrAP-356).
                    let span = crate::pangospan::code(surface.chip);
                    self.out.push_str(&span.open);
                    self.out.push_str(&escape_pango(c));
                    self.out.push_str(span.close);
                }
                Inline::Emphasis(v) => self.within(Span::plain("<i>", "</i>"), v, surface),
                // Themed: `bold_weight` / `supsub_scale` + rise — the SAME `Typography`
                // methods the table cell uses (`renderer::bold_open` etc.), called
                // directly here because this sink resolves against an EXPLICIT `Theme`
                // (System-light for the PDF, TDD 25.9), never `crate::theme::active()`
                // (TDD 18.18 / plan constraint 1 — now a three-way parity, not two).
                Inline::Strong(v) => self.within(crate::pangospan::bold(self.theme), v, surface),
                // Themed: the strike colour — the same key the body tag and the table cell
                // read (TDD 18.23). Unset ⇒ the bare `<s>` this sink always emitted, which
                // is why the pair comes from one call (ScrAP-163).
                Inline::Strikethrough(v) => {
                    self.within(crate::pangospan::strike(self.theme), v, surface)
                }
                Inline::Superscript(v) => {
                    self.within(crate::pangospan::superscript(self.theme), v, surface)
                }
                Inline::Subscript(v) => {
                    self.within(crate::pangospan::subscript(self.theme), v, surface)
                }
                // The SAME span the preview's table cell emits, from the one builder — it
                // was a second copy, byte-identical except for `mark_fg`, and that single
                // difference is the whole mechanism behind `mark_fg` never reaching the
                // page (POLICY "One theme key, every application path").
                Inline::Highlight(v) => self.within(crate::pangospan::mark(self.theme), v, surface),
                Inline::Claim {
                    idx,
                    style,
                    tail,
                    inner: v,
                } => {
                    let opens_the_run = self.is_at_the_start();
                    // The claim highlight, or a suggested edit's colours on paper — the ONE
                    // builder the preview's table cell also reads.
                    // No chip inside a claim: Pango paints a nested span's background over
                    // its parent's, so an opaque chip would hide the claim's wash on the
                    // code it holds. Without one the code shows the claim's highlight, as
                    // the preview draws it (TDD 25.13).
                    self.within(
                        crate::pangospan::claim(*style, self.theme, surface.suggestions),
                        v,
                        RunInks {
                            chip: None,
                            ..surface
                        },
                    );
                    // The comment as a margin note beside its claim — the in-file review
                    // loop is the product thesis, and an export that drops the review is
                    // the wrong document (TDD 25.13).
                    //
                    // **Once per claim, on the TAIL fragment.** A claim spanning inline
                    // markup is several fragments and this emitted the note in each of
                    // them, so `{==a **bold** word==}` printed its comment three times
                    // (F-AP-B-204).
                    if !*tail {
                        continue;
                    }
                    self.note(*idx, opens_the_run && v.is_empty());
                }
                Inline::Link { href, inner, .. } => {
                    // Underlined in the theme's link colour, and the destination shown
                    // where it differs from the text — a printed page cannot be clicked,
                    // so a bare link label loses the only thing it carried.
                    // The ink, the underline STYLE and its own optional colour, from the
                    // one builder (TDD 18.23).
                    self.within(
                        crate::pangospan::link(self.theme, surface.link),
                        inner,
                        surface,
                    );
                    let label = super::plain_text(inner);
                    if !href.is_empty() && *href != label {
                        self.out.push_str(&escape_pango(&format!(" ({href})")));
                    }
                }
                Inline::Image(img) => {
                    // A PDF cannot reference a URL the way HTML can, so a remote image is
                    // named rather than silently absent (TDD 25.12).
                    let note = match &img.source {
                        ImageSource::Remote(url) => format!("[image: {url}]"),
                        ImageSource::Missing(reason) => format!("[{reason}]"),
                        ImageSource::Embedded { .. } if img.alt.is_empty() => "[image]".to_string(),
                        ImageSource::Embedded { .. } => format!("[image: {}]", img.alt),
                    };
                    self.out.push_str("<span style=\"italic\">");
                    self.out.push_str(&escape_pango(&note));
                    self.out.push_str("</span>");
                }
                Inline::Break => self.out.push('\n'),
                // A PDF sink carries no in-document fragments, so a named position has
                // nothing to become.
                Inline::Anchor(_) => {}
            }
        }
    }

    /// Whether nothing is written yet but the spans around the point reached.
    fn is_at_the_start(&self) -> bool {
        self.out.len()
            == self
                .around
                .iter()
                .map(|span| span.open.len())
                .sum::<usize>()
    }

    /// Emit `v` wrapped in a themed [`Span`].
    ///
    /// The pair comes from ONE value, so the open and the close cannot be chosen
    /// independently — which they could when each arm formatted its own tag name, and a
    /// mismatched pair renders the whole run EMPTY with no warning (ScrAP-163).
    fn within(&mut self, span: Span, v: &[Inline], surface: RunInks) {
        self.out.push_str(&span.open);
        self.around.push(span);
        self.emit(v, surface);
        if let Some(span) = self.around.pop() {
            self.out.push_str(span.close);
        }
    }

    /// Write a comment, outside every span it stands within: it is a note in the margin that
    /// has no margin, and bold text or a link it is written in is not about it. The colour
    /// behind a highlight could not be taken off it any other way.
    fn note(&mut self, idx: usize, opens_the_run: bool) {
        let Some(note) = comment_markup(idx, self.doc, self.theme, self.page_face) else {
            return;
        };
        for span in self.around.iter().rev() {
            self.out.push_str(span.close);
        }
        // A space between the comment and the text it is beside.
        if opens_the_run {
            let _ = write!(self.out, "{note} ");
        } else {
            let _ = write!(self.out, " {note}");
        }
        for span in &self.around {
            self.out.push_str(&span.open);
        }
    }
}

/// Pango markup for a heading's run, in the level's own ink and with its rule.
pub(super) fn heading_markup(
    inlines: &[Inline],
    doc: &ExportDoc,
    theme: &Theme,
    level_index: usize,
    surface: RunInks,
) -> String {
    let rule = heading_rule(theme, level_index);
    let text = markup_within(rule, inlines, doc, theme, surface);
    match heading_ink(theme, level_index) {
        Some(ink) => format!("{}{text}{}", ink.open, ink.close),
        None => text,
    }
}

/// **A heading's own INK.** This sink carried four of the five heading
/// decorations — scale, weight, band, rule — and not the colour, so a Synthwave
/// export printed banded, ruled, correctly-scaled headings in body black. It is
/// also what makes SCHEMA's `blockquote_fg` row true here: a heading inside a quote
/// keeps its own colour only if it carries a foreground span, and without one it
/// took the quote's cairo pen while a LINK in the same quote kept its colour.
///
/// Per level and already folded (`Theme::resolve`), so an unstated level carries
/// the bare `heading_color` and this indexes rather than re-deriving.
fn heading_ink(theme: &Theme, level_index: usize) -> Option<Span> {
    let ink = crate::palette::to_hex_rgba(theme.heading_colors[level_index]?);
    Some(Span::attrs(&format!(" foreground=\"{ink}\"")))
}

/// The Pango span that carries a theme's heading rule (TDD 18.22). `None` when the theme
/// draws no rule, so the heading run a PDF measures and inks is byte-identical to before the
/// key existed (TDD 18.2).
///
/// Wrapping is the whole mechanism: the rule is a text decoration over the heading's
/// glyph run, so it is spelled as attributes on a span around that run and never as a
/// separate drawn line. `overline` reached Pango markup in 1.46; this project's GTK 4.6
/// floor requires 1.50, so the attribute is always understood — which matters more than it
/// looks, because an attribute Pango does not recognise fails the whole
/// `pango_parse_markup` and renders the run EMPTY, silently (ScrAP-163).
///
/// **Never `overline="none"`**, which parses and then aborts the process as the text is laid
/// out (MEASURED, Pango 1.50.6). So the rule cannot be taken off a part of the heading by a
/// span inside this one, and a comment in the heading is written outside it.
fn heading_rule(theme: &Theme, level_index: usize) -> Option<Span> {
    let rule = &theme.heading_rule;
    let (overline, underline) = (rule.overline[level_index], rule.underline[level_index]);
    let mut attrs = String::new();
    // Pango's overline vocabulary is none/single, which `LineStyle::overline` clamps to:
    // what it resolved to, not what the theme typed. No `overline_color`: the overline
    // takes the run's own ink on every path, because the preview cannot colour it (see
    // `theme::HeadingRule`) and an artefact that coloured it would be showing something
    // the reader's preview does not (TDD 25.3).
    if overline.overline() == gtk::pango::Overline::Single {
        attrs.push_str(" overline=\"single\"");
    }
    if !underline.is_none() {
        let _ = write!(attrs, " underline=\"{}\"", underline.pango_markup());
        if let Some(c) = rule.underline_color[level_index] {
            let _ = write!(
                attrs,
                " underline_color=\"{}\"",
                crate::palette::to_hex_rgba(c)
            );
        }
    }
    (!attrs.is_empty()).then(|| Span::attrs(&attrs))
}

/// The Pango span carrying a theme's `disclosure_fg` (TDD 18.51), as an
/// `(open, close)` pair. `("", "")` where the theme states none, so the summary label
/// a PDF measures and inks is byte-identical to before the key existed (TDD 18.2).
///
/// **A span around the run, never a cairo pen on the line — and that is what makes a
/// QUOTED summary come out right.** `ink::draw_page` sets `blockquote_fg` as the cairo
/// source for every line inside a quote, so a summary label in one would print in the
/// quote's ink; a Pango `foreground` attribute overrides that source for the run it
/// covers, which is the same answer the preview gets from `disclosure-ink` being
/// registered after `blockquote-ink`. Markup also nests, so an inner
/// `<span foreground=…>` still wins over this outer one — which matters not for the
/// label as it renders today (one plain run, `Block::Disclosure::summary`) but for
/// whatever inline markup it may later carry.
pub(super) fn disclosure_span(theme: &Theme) -> (String, &'static str) {
    let mut attrs = String::new();
    if let Some(c) = theme.disclosure_fg {
        let _ = write!(attrs, " foreground=\"{}\"", crate::palette::to_hex_rgba(c));
    }
    if attrs.is_empty() {
        (String::new(), "")
    } else {
        (format!("<span{attrs}>"), "</span>")
    }
}

/// Escape for Pango markup.
///
/// Switching a run to markup makes **every** interpolated string an injection and
/// breakage surface — an un-escaped metacharacter renders the whole run EMPTY, with no
/// crash and no warning (ScrAP-163). So nothing reaches a markup string un-escaped.
pub(crate) fn escape_pango(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\'' => out.push_str("&apos;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod markup_tests {
    use super::RunInks;
    use super::{escape_pango, inline_markup};
    use crate::export::{doc, Block, RenderOptions};

    fn themed_fixture() -> (crate::export::ExportDoc, crate::theme::Theme) {
        let mut theme = crate::theme::Themes::builtin().resolve("system");
        theme.typography.bold_weight = 650;
        theme.typography.supsub_scale = 0.75;
        theme.typography.superscript_rise = 4;
        theme.typography.subscript_rise = -2;
        let d = doc::build(
            "A **bold** word, H~2~O, and x^2^.\n",
            &RenderOptions::default(),
        );
        (d, theme)
    }

    /// TDD 18.19 / 25.13: an annotated claim's `[comment]` note carries the chip's
    /// colour keys when set. Sprites have no expression here — Pango markup carries
    /// no inline image — so this covers only the colour half by design.
    #[test]
    fn a_claims_comment_note_carries_the_themed_chip_colours() {
        let mut theme = crate::theme::Themes::builtin().resolve("system");
        theme.annotation_chip_bg = Some(gtk::gdk::RGBA::new(0.1, 0.2, 0.3, 1.0));
        theme.annotation_chip_fg = Some(gtk::gdk::RGBA::WHITE);
        let d = doc::build("{==claim==}{>>my note<<}\n", &RenderOptions::default());
        let Some(Block::Paragraph(inlines)) = d.blocks.first() else {
            panic!("expected one paragraph: {:?}", d.blocks);
        };
        let out = inline_markup(inlines, &d, &theme, RunInks::default());
        assert!(out.contains("background=\"#1a334d\""), "{out}");
        assert!(out.contains("foreground=\"#ffffff\""), "{out}");
        assert!(out.contains("[my note]"), "{out}");
    }

    /// TDD 17.67: a bare highlight is drawn as a claim and carries no `[]` note.
    #[test]
    fn a_bare_highlights_claim_carries_no_margin_note() {
        let theme = crate::theme::Themes::builtin().resolve("system");
        let d = doc::build("{==claim==}\n", &RenderOptions::default());
        let Some(Block::Paragraph(inlines)) = d.blocks.first() else {
            panic!("expected one paragraph: {:?}", d.blocks);
        };
        let out = inline_markup(inlines, &d, &theme, RunInks::default());
        assert!(out.contains("claim"), "{out}");
        assert!(
            !out.contains('['),
            "no note for a comment-less claim: {out}"
        );
    }

    fn claim_markup(md: &str) -> String {
        claim_markup_on(md, None)
    }

    fn claim_markup_on(md: &str, chip: Option<gtk::gdk::RGBA>) -> String {
        let theme = crate::theme::Themes::builtin().resolve("system");
        let d = doc::build(md, &RenderOptions::default());
        let Some(Block::Paragraph(inlines)) = d.blocks.first() else {
            panic!("expected one paragraph: {:?}", d.blocks);
        };
        inline_markup(
            inlines,
            &d,
            &theme,
            RunInks {
                chip,
                ..RunInks::default()
            },
        )
    }

    /// TDD 25.13: inline code inside a claim is drawn inside the claim's highlight,
    /// and its chip does not paint over that highlight. The surface passes a REAL
    /// chip: with `None` the code span carries no background whatever the claim
    /// does, which is how this test once passed while the export hid the highlight.
    #[test]
    fn inline_code_inside_a_claim_is_inside_its_highlight_in_pdf_markup() {
        let theme = crate::theme::Themes::builtin().resolve("system");
        let chip = gtk::gdk::RGBA::new(0.92, 0.92, 0.92, 1.0);
        let claim = crate::pangospan::annotation_claim(&theme).open;
        let bare = crate::pangospan::code(None).open;
        let chipped = crate::pangospan::code(Some(chip)).open;
        let out = claim_markup_on("{==see `code` here==}{>>c<<} and `out`\n", Some(chip));
        assert!(
            out.contains(&format!("{claim}{bare}code")),
            "`code` inside the claim must carry no chip of its own: {out}"
        );
        assert!(
            out.contains(&format!("{chipped}out")),
            "`out`, outside any claim, keeps its chip: {out}"
        );
    }

    /// TDD 25.13: the margin note follows a claim that ends in inline code.
    #[test]
    fn a_claim_ending_in_inline_code_has_its_margin_note_after_the_code() {
        let out = claim_markup("{==ends in `code`==}{>>c<<}\n");
        let note = out.find("[c]").expect(&out);
        let code = out.rfind("code").unwrap();
        assert!(code < note, "note precedes the code: {out}");
        assert_eq!(out.matches("[c]").count(), 1, "{out}");
    }

    /// TDD 25.13: a comment with no claim reaches the PDF as a margin note.
    #[test]
    fn a_claimless_comment_has_a_margin_note_in_pdf_markup() {
        let out = claim_markup("First words. {>>a note<<}\n");
        assert!(out.contains("[a note]"), "{out}");
        assert!(
            out.find("First words.").unwrap() < out.find("[a note]").unwrap(),
            "{out}"
        );
    }

    /// TDD 18.18: the PDF/HTML export markup sink is the THIRD representation of
    /// `bold_weight`/`supsub_scale` (body tag, table cell, this one) — resolved
    /// against the sink's own EXPLICIT `Theme`, never `crate::theme::active()`.
    #[test]
    fn bold_and_supsub_carry_the_themed_attributes_into_export_markup() {
        let (d, theme) = themed_fixture();
        let Some(Block::Paragraph(inlines)) = d.blocks.first() else {
            panic!("expected one paragraph: {:?}", d.blocks);
        };
        let out = inline_markup(inlines, &d, &theme, RunInks::default());
        assert!(out.contains("weight=\"650\""), "{out}");
        assert!(out.contains("size=\"75%\""), "{out}");
        // Rise, in Pango units — same `value * pango::SCALE` the body tag and the
        // table cell both use, so the number here is comparable across all three.
        assert!(
            out.contains(&format!("rise=\"{}\"", 4 * gtk::pango::SCALE)),
            "superscript rise: {out}"
        );
        assert!(
            out.contains(&format!("rise=\"{}\"", -2 * gtk::pango::SCALE)),
            "subscript rise: {out}"
        );
    }

    /// TDD 18.22 / 25.3 — the heading rule reaches the PDF's Pango markup, and the
    /// markup it produces actually PARSES.
    ///
    /// The parse half is the load-bearing one. Pango rejects an attribute it does not
    /// know by failing `pango_parse_markup` outright, and this sink's answer to a failed
    /// parse is a run rendered EMPTY, silently (ScrAP-163) — so a spelling test that only
    /// compares strings would pass on markup that blanks every heading in the document.
    #[test]
    fn the_heading_rule_reaches_export_markup_and_the_markup_parses() {
        let mut theme = crate::theme::Themes::builtin().resolve("system");
        // Absent by default: a theme with no rule wraps nothing at all.
        assert_eq!(super::heading_rule(&theme, 0), None);

        theme.heading_rule.overline[0] = crate::theme::LineStyle::Single;
        theme.heading_rule.underline[0] = crate::theme::LineStyle::Wavy;
        theme.heading_rule.underline_color[0] = Some(gtk::gdk::RGBA::new(0.0, 0.0, 1.0, 1.0));
        let super::Span { open, close } = super::heading_rule(&theme, 0).expect("a rule");
        assert!(open.contains("overline=\"single\""), "{open}");
        // …and NEVER an `overline_color`: see `theme::HeadingRule`.
        assert!(!open.contains("overline_color"), "{open}");
        // `wavy` is Pango's ERROR underline — the theme's word, Pango's spelling.
        assert!(open.contains("underline=\"error\""), "{open}");
        assert!(open.contains("underline_color=\"#0000ff\""), "{open}");
        gtk::pango::parse_markup(&format!("{open}Heading{close}"), '\0')
            .expect("the heading-rule span must parse as Pango markup");
    }

    /// TDD 25.36: a comment is written outside every span around it, so that none of them
    /// shows on it: a rule, a highlight's fill, a link's colour, a strike.
    #[test]
    fn a_comment_is_outside_every_span_it_stands_within() {
        let mut theme = crate::theme::Themes::builtin().resolve("system");
        theme.heading_rule.overline[0] = crate::theme::LineStyle::Single;
        theme.heading_rule.underline[0] = crate::theme::LineStyle::Double;
        for md in [
            "# a {>>n<<} b\n",
            "# {>>n<<}b\n",
            "# **{==a==}{>>n<<}** b\n",
            "# ~~a {>>n<<}~~ ==b==\n",
            "# ==a {>>n<<}==\n",
            "# a^b {>>n<<}^ c\n",
            "# ***a* {>>n<<} [b](https://e.example)**\n",
            "# [a *b {>>n<<}*](https://e.example)\n",
        ] {
            let d = doc::build(md, &RenderOptions::default());
            let Some(Block::Heading { inlines, .. }) = d.blocks.first() else {
                panic!("expected a heading: {:?}", d.blocks);
            };
            let out = super::heading_markup(inlines, &d, &theme, 0, RunInks::default());
            let before = out.split_once("[n]").expect(&out).0;
            let open = before.matches('<').count() - 2 * before.matches("</").count();
            assert_eq!(open, 1, "only the comment's own span: {out}");
            gtk::pango::parse_markup(&out, '\0').expect(&out);
        }
    }

    /// Every spelling in the vocabulary parses, not just the one a shipped theme uses —
    /// a value only reachable from a user file is exactly the one nobody renders before
    /// shipping, and its penalty here is a blank heading rather than an error.
    #[test]
    fn every_heading_rule_spelling_parses_as_pango_markup() {
        use crate::theme::LineStyle::{Double, None as NoLine, Single, Wavy};
        let mut theme = crate::theme::Themes::builtin().resolve("system");
        for over in [NoLine, Single, Double, Wavy] {
            for under in [NoLine, Single, Double, Wavy] {
                theme.heading_rule.overline[0] = over;
                theme.heading_rule.underline[0] = under;
                theme.heading_rule.underline_color[0] =
                    Some(gtk::gdk::RGBA::new(0.4, 0.5, 0.6, 1.0));
                let d = doc::build("# H\n", &RenderOptions::default());
                let Some(Block::Heading { inlines, .. }) = d.blocks.first() else {
                    panic!("expected a heading: {:?}", d.blocks);
                };
                let out = super::heading_markup(inlines, &d, &theme, 0, RunInks::default());
                gtk::pango::parse_markup(&out, '\0')
                    .unwrap_or_else(|e| panic!("{over:?}/{under:?} → {out:?} failed: {e}"));
            }
        }
    }

    /// TDD 18.23 / 25.3 — the strike colour and the link underline reach the PDF's
    /// markup, and the markup PARSES (an attribute Pango does not know renders the whole
    /// run EMPTY — ScrAP-163 — so spelling alone is not evidence).
    #[test]
    fn the_strike_and_link_underline_reach_export_markup_and_parse() {
        let mut theme = crate::theme::Themes::builtin().resolve("system");
        let d = doc::build(
            "~~gone~~ and [a link](https://example.com/x)\n",
            &RenderOptions::default(),
        );
        let Some(Block::Paragraph(inlines)) = d.blocks.first() else {
            panic!("expected one paragraph: {:?}", d.blocks);
        };

        // Unset ⇒ byte-identical to what this sink always emitted.
        let plain = inline_markup(inlines, &d, &theme, RunInks::default());
        assert!(plain.contains("<s>gone</s>"), "{plain}");
        assert!(plain.contains("underline=\"single\""), "{plain}");
        assert!(!plain.contains("strikethrough_color"), "{plain}");
        assert!(!plain.contains("underline_color"), "{plain}");

        theme.strikethrough_color = Some(gtk::gdk::RGBA::new(1.0, 0.0, 0.0, 1.0));
        theme.link_underline = crate::theme::LineStyle::Wavy;
        theme.link_underline_color = Some(gtk::gdk::RGBA::new(0.0, 1.0, 0.0, 1.0));
        let themed = inline_markup(inlines, &d, &theme, RunInks::default());
        assert!(
            themed.contains("strikethrough=\"true\" strikethrough_color=\"#ff0000\""),
            "{themed}"
        );
        assert!(themed.contains("underline=\"error\""), "{themed}");
        assert!(themed.contains("underline_color=\"#00ff00\""), "{themed}");
        gtk::pango::parse_markup(&themed, '\0').expect("themed inline markup must parse");
        gtk::pango::parse_markup(&plain, '\0').expect("plain inline markup must parse");
    }

    #[test]
    fn every_pango_metacharacter_is_escaped() {
        // ScrAP-163: an un-escaped metacharacter renders the whole run EMPTY, with no
        // crash and no warning, so this is the difference between a page and a blank.
        assert_eq!(
            escape_pango("a & b < c > d ' e \" f"),
            "a &amp; b &lt; c &gt; d &apos; e &quot; f"
        );
    }

    #[test]
    fn markup_from_an_untrusted_document_cannot_open_a_span() {
        let hostile = "<span foreground=\"red\">not markup</span>";
        let escaped = escape_pango(hostile);
        assert!(!escaped.contains('<'), "{escaped}");
        assert!(!escaped.contains('>'), "{escaped}");
    }
}

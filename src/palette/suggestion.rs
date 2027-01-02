//! A suggested edit's colours, resolved against the surface it sits on: what it would
//! add and what it would remove, each an ink, an optional fill and, for a removal, the
//! strike line's colour (TDD 18.64).
//!
//! The inks come from the theme (`addition_fg`, `deletion_fg`), which floors them at a
//! conventional green and crimson. A floor is a literal and a surface is not: the system
//! theme's page is the desktop's, light or dark, and a table's header row has a fill of
//! its own. So an ink is walked to the legibility floor against what it is drawn on —
//! its fill over the surface, or the surface. An ink that already clears the floor is
//! untouched. A fill a theme does not state is absent. Resolved once for the buffer's
//! tags, the cells' markup, the HTML sheet and the PDF, as [`super::linkinks`] is.

use super::codechips::over;
use super::linkinks::colours;
use super::{contrast, mix_rgba, walk_to_contrast, CodeSurface, WCAG_AA_TEXT};
use crate::theme::Theme;
use gtk::gdk;

/// The least contrast the theme's strike colour keeps its place at on a header's fill:
/// WCAG's floor for a graphical mark. Below it the line takes the struck text's ink, or
/// a removal reads as ordinary text.
const STRIKE_IS_SEEN: f64 = 3.0;

/// One kind of change's ink, fill and strike line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SuggestionStyle {
    pub(crate) fg: gdk::RGBA,
    pub(crate) bg: Option<gdk::RGBA>,
    /// A removal's strike colour; `None` follows the ink.
    pub(crate) strike: Option<gdk::RGBA>,
}

/// Black and unfilled: what a run with no surface resolved starts from.
impl Default for SuggestionStyle {
    fn default() -> Self {
        Self {
            fg: gdk::RGBA::BLACK,
            bg: None,
            strike: None,
        }
    }
}

/// Both kinds of change on one surface.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct SuggestionPair {
    /// What a suggested edit would add.
    pub(crate) addition: SuggestionStyle,
    /// What a suggested edit would remove; drawn struck through.
    pub(crate) deletion: SuggestionStyle,
}

/// The pair on every surface that has its own. `Copy` and colour-only, like
/// [`super::CodeChips`]: a renderer handed one cannot reach back for a second opinion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SuggestionInks {
    page: SuggestionPair,
    table_head: SuggestionPair,
}

impl SuggestionInks {
    pub(crate) fn resolve(theme: &Theme, page_bg: gdk::RGBA, table_head_bg: gdk::RGBA) -> Self {
        let on_page = |fg: gdk::RGBA, bg: Option<gdk::RGBA>| SuggestionStyle {
            fg: walk_to_contrast(fg, bg.map_or(page_bg, |b| over(page_bg, b))),
            bg,
            strike: None,
        };
        let page = SuggestionPair {
            addition: on_page(theme.addition_fg, theme.addition_bg),
            deletion: SuggestionStyle {
                strike: theme.strikethrough_color,
                ..on_page(theme.deletion_fg, theme.deletion_bg)
            },
        };

        let mut head = colours(&theme.table_head_decor());
        // Filled even where the theme states nothing; see `CodeChips::resolve`.
        if head.is_empty() {
            head.push(table_head_bg);
        }
        // What is behind the text: the fill over each colour of the header's.
        let behind = |fill: Option<gdk::RGBA>| -> Vec<gdk::RGBA> {
            head.iter()
                .map(|c| over(page_bg, *c))
                .map(|c| fill.map_or(c, |f| over(c, f)))
                .collect()
        };
        // Walked from the THEME's ink, not the page's answer: one walked for a light page
        // has already moved the wrong way for a dark header.
        let on_head = |fg: gdk::RGBA, style: SuggestionStyle| SuggestionStyle {
            fg: legible_on(fg, &behind(style.bg)),
            strike: style
                .strike
                .filter(|s| least(*s, &behind(style.bg)) >= STRIKE_IS_SEEN),
            ..style
        };
        let table_head = SuggestionPair {
            addition: on_head(theme.addition_fg, page.addition),
            deletion: on_head(theme.deletion_fg, page.deletion),
        };
        Self { page, table_head }
    }

    /// The pair a suggestion takes on `surface`. A heading and a quote panel take the
    /// page's.
    pub(crate) fn on(&self, surface: CodeSurface) -> SuggestionPair {
        match surface {
            CodeSurface::Page | CodeSurface::Heading(_) | CodeSurface::Quote => self.page,
            CodeSurface::TableHead => self.table_head,
        }
    }
}

/// `ink`'s contrast at its worst place: a gradient is read along its whole run.
fn least(ink: gdk::RGBA, fills: &[gdk::RGBA]) -> f64 {
    fills
        .iter()
        .map(|f| contrast(ink, *f))
        .fold(f64::INFINITY, f64::min)
}

/// [`walk_to_contrast`] against every colour of a surface at once, toward whichever of
/// white and black reads better there. A mix keeps the ink's hue, so a green stays green.
fn legible_on(ink: gdk::RGBA, fills: &[gdk::RGBA]) -> gdk::RGBA {
    let target = if least(gdk::RGBA::WHITE, fills) >= least(gdk::RGBA::BLACK, fills) {
        gdk::RGBA::WHITE
    } else {
        gdk::RGBA::BLACK
    };
    // Each mix is taken from the ink itself, so the last step is the pole.
    (0..=10)
        .map(|step| mix_rgba(ink, target, f64::from(step) / 10.0))
        .find(|c| least(*c, fills) >= WCAG_AA_TEXT)
        .unwrap_or(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Palette;

    fn rgba(hex: &str) -> gdk::RGBA {
        crate::theme::parse_color(hex).expect("a test colour")
    }

    /// The floors are legible on a light page and on a dark one, and an unset fill is
    /// absent — no wash borrowed from elsewhere.
    #[test]
    fn the_default_inks_are_legible_on_any_page_and_an_unset_fill_is_absent() {
        let theme = crate::theme::Themes::builtin().resolve("system");
        for page in ["#ffffff", "#fbf0d9", "#1e1e1e", "#000000"] {
            let page = rgba(page);
            let inks = SuggestionInks::resolve(&theme, page, page).on(CodeSurface::Page);
            for style in [inks.addition, inks.deletion] {
                assert!(
                    contrast(style.fg, page) >= WCAG_AA_TEXT,
                    "{page:?} {style:?}"
                );
                assert_eq!(style.bg, None);
            }
        }
    }

    /// Every built-in theme's palette on paper, and the System theme's on a dark desktop.
    fn built_in_palettes() -> Vec<(String, Theme, Palette)> {
        let themes = crate::theme::Themes::builtin();
        let mut all = Vec::new();
        for crate::theme::ChooserEntry { id, .. } in themes.chooser_list() {
            let theme = themes.resolve(&id);
            if theme.background.is_none() {
                let (page, ink) = (rgba("#1e1e1e"), rgba("#eeeeec"));
                let dark = Palette::from_base(page, ink, ink, rgba("#3584e4"), &theme);
                all.push((format!("{id} (dark)"), theme.clone(), dark));
            }
            let paper = Palette::for_paper(&theme);
            all.push((id.clone(), theme.clone(), paper));
        }
        all
    }

    /// TDD 18.64: both inks are legible on the page and on a table's header, in every
    /// built-in theme, over the theme's own fill where it states one.
    #[test]
    fn every_built_in_theme_keeps_both_inks_legible_on_the_page_and_a_table_header() {
        let mut faults = Vec::new();
        for (id, theme, p) in built_in_palettes() {
            let mut head = colours(&theme.table_head_decor());
            if head.is_empty() {
                head.push(p.table_head_bg);
            }
            for (on, fills) in [
                (CodeSurface::Page, vec![p.page_bg]),
                (CodeSurface::TableHead, head),
            ] {
                let pair = p.suggestion_inks.on(on);
                for (name, style) in [("addition", pair.addition), ("deletion", pair.deletion)] {
                    for fill in &fills {
                        let under = over(p.page_bg, *fill);
                        let under = style.bg.map_or(under, |b| over(under, b));
                        let c = contrast(style.fg, under);
                        if c < WCAG_AA_TEXT {
                            faults.push(format!("{id} {on:?} {name}: {c:.2}"));
                        }
                        let line = style.strike.map_or(c, |s| contrast(s, under));
                        if on == CodeSurface::TableHead && line < STRIKE_IS_SEEN {
                            faults.push(format!("{id} {on:?} {name} strike: {line:.2}"));
                        }
                    }
                }
            }
        }
        assert!(faults.is_empty(), "{faults:#?}");
    }

    /// An ink that clears the floor on the header is the page's, unchanged; one that does
    /// not is changed and keeps its hue.
    #[test]
    fn a_header_changes_only_an_ink_it_cannot_carry_and_keeps_its_hue() {
        let themes = crate::theme::Themes::builtin();
        let of = |id: &str| Palette::for_paper(&themes.resolve(id)).suggestion_inks;
        let sepia = themes.resolve("sepia");
        assert_eq!(
            of("sepia").on(CodeSurface::Page).deletion.strike,
            sepia.strikethrough_color
        );
        let terminal = of("terminal");
        assert_eq!(
            terminal.on(CodeSurface::TableHead).addition,
            terminal.on(CodeSurface::Page).addition
        );
        let head = of("pixelquest").on(CodeSurface::TableHead);
        let (a, d) = (head.addition.fg, head.deletion.fg);
        assert!(a.green() > a.red() && a.green() > a.blue(), "{a:?}");
        assert!(d.red() > d.green() && d.red() > d.blue(), "{d:?}");
        assert_eq!(
            head.deletion.strike, None,
            "the theme's strike line is unseen there"
        );
    }

    /// A stated fill is kept, and the ink is judged against it over the page.
    #[test]
    fn a_stated_fill_is_kept_and_the_ink_is_judged_against_it() {
        let mut theme = crate::theme::Themes::builtin().resolve("system");
        theme.addition_bg = Some(rgba("#003300"));
        theme.addition_fg = rgba("#004400");
        let white = rgba("#ffffff");
        let inks = SuggestionInks::resolve(&theme, white, white).on(CodeSurface::Page);
        assert_eq!(inks.addition.bg, Some(rgba("#003300")));
        assert!(contrast(inks.addition.fg, rgba("#003300")) >= WCAG_AA_TEXT);
    }
}

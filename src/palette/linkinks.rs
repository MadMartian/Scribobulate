//! **A link's ink, resolved against the SURFACE the link sits on.**
//!
//! `link_color` is chosen against the page, and a link is also read on a heading's band,
//! a quote's panel and a table's header row. Where it cannot be read there it takes the
//! ink the text around it has, which was chosen for that surface; the underline still
//! says it is a link. Resolved once for the buffer's tags, the cells' CSS, the HTML sheet
//! and the PDF, as [`super::codechips`] is, and from the same surfaces.

use super::codechips::over;
use super::{contrast, CodeSurface};
use crate::theme::{Band, BandPaint, Theme, HEADING_LEVELS};
use gtk::gdk;

/// The least contrast a theme's own link colour keeps its place at: WCAG's floor for
/// large text. Lower than the floor for a colour chosen for its surface, because a link
/// that reads a little less well beside its heading is still the theme's look, and one
/// below this is not seen.
const KEEPS_ITS_COLOUR: f64 = 3.0;

/// The ink a link takes in place of the page's on each surface: `None` where the theme's
/// link colour stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LinkInks {
    heading: [Option<gdk::RGBA>; HEADING_LEVELS],
    quote: Option<gdk::RGBA>,
    table_head: Option<gdk::RGBA>,
}

impl LinkInks {
    pub(crate) fn resolve(
        theme: &Theme,
        link: gdk::RGBA,
        page_bg: gdk::RGBA,
        body_fg: gdk::RGBA,
        table_head_bg: gdk::RGBA,
    ) -> Self {
        let instead = |surfaces: &[gdk::RGBA], ink: Option<gdk::RGBA>| {
            let ink = ink.unwrap_or(body_fg);
            // Its worst place on the surface: a gradient is read along its whole run.
            let least = |c| {
                surfaces
                    .iter()
                    .map(|s| contrast(c, over(page_bg, *s)))
                    .fold(f64::INFINITY, f64::min)
            };
            (least(link) < KEEPS_ITS_COLOUR && least(ink) > least(link)).then_some(ink)
        };
        let head = colours(&theme.table_head_decor());
        Self {
            heading: std::array::from_fn(|level| {
                instead(
                    &colours(&theme.heading_band_decor(level)),
                    theme.heading_colors[level],
                )
            }),
            quote: instead(
                &Vec::from_iter(theme.blockquote_panel_decor().flat),
                theme.blockquote_fg,
            ),
            table_head: instead(
                // Filled even where the theme states nothing; see `CodeChips::resolve`.
                if head.is_empty() {
                    std::slice::from_ref(&table_head_bg)
                } else {
                    &head
                },
                theme.table_head_fg,
            ),
        }
    }

    /// The ink a link takes on `surface` in place of the page's link colour.
    pub(crate) fn instead_on(&self, surface: CodeSurface) -> Option<gdk::RGBA> {
        match surface {
            CodeSurface::Page => None,
            CodeSurface::Heading(level) => self.heading[level.min(HEADING_LEVELS - 1)],
            CodeSurface::Quote => self.quote,
            CodeSurface::TableHead => self.table_head,
        }
    }
}

/// The colours a band runs through; none where it is a tile alone, or absent.
pub(super) fn colours(band: &Band<'_>) -> Vec<gdk::RGBA> {
    match band.without_sprite() {
        Some(BandPaint::Gradient { from, to }) => vec![from, to],
        Some(BandPaint::Flat(c)) => vec![c],
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{Palette, WCAG_AA_TEXT};
    use crate::theme::Themes;

    fn palette_of(t: &Theme) -> Option<Palette> {
        let (bg, fg) = (t.background?, t.foreground?);
        Some(Palette::from_base(bg, fg, fg, t.accent_color?, t))
    }

    fn surfaces() -> Vec<CodeSurface> {
        let levels = (0..HEADING_LEVELS).map(CodeSurface::Heading);
        levels
            .chain([CodeSurface::Quote, CodeSurface::TableHead])
            .collect()
    }

    /// TDD 18.4, on every surface a link can sit on, in every theme that states its page.
    #[test]
    fn a_link_reads_on_every_surface_of_every_theme() {
        let themes = Themes::builtin();
        let mut faults = Vec::new();
        for entry in themes.chooser_list() {
            let t = themes.resolve(&entry.id);
            let Some(p) = palette_of(&t) else { continue };
            for on in surfaces() {
                let behind = match on {
                    CodeSurface::Heading(level) => colours(&t.heading_band_decor(level)),
                    CodeSurface::Quote => Vec::from_iter(t.blockquote_panel_decor().flat),
                    _ => vec![p.table_head_bg],
                };
                let ink = p.link_inks.instead_on(on).unwrap_or(p.link_fg);
                for fill in behind {
                    let c = contrast(ink, over(p.page_bg, fill));
                    if c < KEEPS_ITS_COLOUR {
                        faults.push(format!("{} {on:?}: {c:.2}", entry.id));
                    }
                }
            }
        }
        assert!(faults.is_empty(), "{faults:#?}");
    }

    /// Pixel Quest's dark blue link on its dark heading bands takes the heading's ink; a
    /// theme whose link reads there keeps it, as does an unbanded level.
    #[test]
    fn only_a_link_that_cannot_be_read_changes() {
        let themes = Themes::builtin();
        let pixel = themes.resolve("pixelquest");
        let inks = palette_of(&pixel).expect("states its page").link_inks;
        for level in 0..3 {
            let ink = inks.instead_on(CodeSurface::Heading(level));
            assert_eq!(ink, pixel.heading_colors[level]);
        }
        assert_eq!(inks.instead_on(CodeSurface::Heading(3)), None);
        assert_eq!(inks.instead_on(CodeSurface::Quote), pixel.blockquote_fg);
        assert_eq!(inks.instead_on(CodeSurface::Page), None);
        let ink = pixel.blockquote_fg.expect("stated");
        let panel = pixel.blockquote_bg.expect("stated");
        assert!(contrast(ink, panel) >= WCAG_AA_TEXT);
        for id in ["candy", "synthwave", "sepia", "terminal", "bedtime"] {
            let inks = palette_of(&themes.resolve(id)).expect(id).link_inks;
            for on in surfaces() {
                assert_eq!(inks.instead_on(on), None, "{id} {on:?}");
            }
        }
    }
}

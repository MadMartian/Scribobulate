//! What a run of text takes from where it stands on the page: its chip and link inks, and the
//! face a comment in it goes back to.

use super::super::super::markup::RunInks;
use super::super::QuoteRef;
use super::Layouter;
use crate::pangospan::family_with_fallback;
use crate::theme::{CssSafeFontStack, Theme};
use gtk::pango;

/// The face the page's own text is set in, by name.
pub(super) fn page_face(
    ctx: &pango::Context,
    theme: &Theme,
    script_fallback: Option<&str>,
) -> Option<String> {
    let requested = theme
        .font_family
        .as_ref()
        .map(CssSafeFontStack::pango_family);
    let default = ctx.font_description().and_then(|d| d.family());
    family_with_fallback(requested, default.as_deref(), script_fallback)
        .or_else(|| default.map(|face| face.to_string()))
}

impl Layouter<'_> {
    /// The inline-code chip for a run at this position — the SAME precedence the
    /// preview's tag choice takes (`palette::surface_at`): a banded heading level wins
    /// over a quote it sits inside, and everything else is the page.
    pub(super) fn inks(
        &self,
        heading_level: Option<usize>,
        quote: Option<&QuoteRef>,
    ) -> RunInks<'_> {
        let on =
            crate::palette::surface_at(self.theme, heading_level, usize::from(quote.is_some()));
        RunInks {
            page_face: heading_level
                .and_then(|level| self.theme.heading_fonts.get(level))
                .and_then(|face| face.as_ref().and(self.page_face.as_deref())),
            ..self.inks_on(on.fill())
        }
    }

    pub(super) fn inks_on(&self, on: crate::palette::CodeSurface) -> RunInks<'_> {
        RunInks {
            chip: self.chips.on(on),
            link: self.link_inks.instead_on(on),
            page_face: None,
            suggestions: self.suggestion_inks.on(on),
        }
    }
}

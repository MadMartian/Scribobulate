//! What a find match is painted in: its fill and the ink on it, wherever it is drawn.
//!
//! Prose is a text view's and a table cell is a label, and GTK draws a selection over a
//! tag's background in the one and under an attribute's in the other. So a match in a
//! selected cell is given the colours the selection's tint leaves on one in prose
//! ([`MatchLook::over_selection`], [`MatchLook::in_own_selection`]). Pure.

use super::codechips::over;
use super::{contrast, ink_on, mix_rgba, Palette, WCAG_AA_TEXT};
use crate::theme::Theme;
use gtk::gdk;

/// How solid the selection's fill is while the find bar is open. The static sheet
/// (`preview::css`) states the same number.
pub(crate) const FINDING_SELECTION_ALPHA: f32 = 0.25;

/// The selection's fill while the find bar is open, as `preview::css` states it: see-through.
pub(crate) fn finding_selection(theme: &Theme) -> gdk::RGBA {
    match (theme.background, theme.selection_bg.or(theme.accent_color)) {
        (Some(_), Some(stated)) => with_alpha(stated, FINDING_SELECTION_ALPHA),
        _ => {
            let desktops = super::desktop_accent();
            with_alpha(desktops, desktops.alpha() * FINDING_SELECTION_ALPHA)
        }
    }
}

/// A match's fill, which may be see-through, and its ink.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MatchLook {
    pub(crate) fill: gdk::RGBA,
    pub(crate) ink: gdk::RGBA,
}

impl MatchLook {
    /// Every match but the current one: `find_hl_all_color`, and the page's ink where that
    /// reads on it, else black or white. Always stated: a link's, a heading's or a header
    /// cell's own ink was chosen for another surface.
    pub(crate) fn ordinary(theme: &Theme) -> Self {
        let (page, ink) = Palette::page_and_ink(theme);
        let surfaces = [page, theme.table_head_bg.unwrap_or(page)];
        Self::on(theme.find_hl_all_color.rgba(), &surfaces, ink)
    }

    /// The current match: `find_hl_current_color`, in black or white.
    pub(crate) fn current(theme: &Theme) -> Self {
        let fill = theme.find_hl_current_color.rgba();
        let ink = ink_on(fill);
        Self { fill, ink }
    }

    /// `fill` on any of `surfaces`, the page first: `ink` where it reads on it over every
    /// one, else black or white. One ink for them all, so a match looks the same everywhere.
    fn on(fill: gdk::RGBA, surfaces: &[gdk::RGBA], ink: gdk::RGBA) -> Self {
        let reads = |surface: &gdk::RGBA| contrast(ink, over(*surface, fill)) >= WCAG_AA_TEXT;
        let ink = if surfaces.iter().all(reads) {
            ink
        } else {
            ink_on(over(surfaces[0], fill))
        };
        Self { fill, ink }
    }

    /// In a cell the text view has already laid `tint` beneath, the colours that leave what
    /// `tint` laid over the match would.
    ///
    /// With a fill `F` of alpha `a` on a page `P`, prose shows `t·T + (1-t)(a·F + (1-a)P)`.
    /// Here the page is already `t·T + (1-t)P`, so a fill of `t·T + (1-t)F` at the same
    /// alpha gives it, whatever the page is.
    pub(crate) fn over_selection(self, tint: gdk::RGBA) -> Self {
        let tinted = |c: gdk::RGBA| with_alpha(over(c, tint), c.alpha());
        Self {
            fill: tinted(self.fill),
            ink: tinted(self.ink),
        }
    }

    /// In the part of a cell the cell's own selection covers, the same. A label draws its
    /// text and backgrounds, the tint over them, then both again, so a see-through fill is
    /// laid twice, once beneath the tint: each is given the alpha `b` that two coats of make
    /// `a`, and the colour that solves the sum.
    pub(crate) fn in_own_selection(self, tint: gdk::RGBA) -> Self {
        let t = f64::from(tint.alpha());
        let b = 1.0 - (1.0 - f64::from(self.fill.alpha())).sqrt();
        // Of `(t·T + (1-t)(2-b)·F) / (1 + (1-b)(1-t))`, how much is `T`.
        let share = t / (1.0 + (1.0 - b) * (1.0 - t));
        Self {
            fill: with_alpha(mix_rgba(self.fill, tint, share), b as f32),
            ink: self.over_selection(tint).ink,
        }
    }
}

fn with_alpha(mut c: gdk::RGBA, alpha: f32) -> gdk::RGBA {
    c.set_alpha(alpha);
    c
}

/// The least a match's fill may differ from what is around it, on its most different
/// channel: a difference of lightness alone, or of hue alone, both count. The nearest any
/// theme comes is Bedtime's inline code inside a selection, 41.
#[cfg(test)]
pub(crate) const MATCH_FILL_FLOOR: f32 = 40.0 / 255.0;

/// How far apart two colours are on their most different channel, from 0 to 1.
#[cfg(test)]
pub(crate) fn difference(a: gdk::RGBA, b: gdk::RGBA) -> f32 {
    let channels = [
        (a.red(), b.red()),
        (a.green(), b.green()),
        (a.blue(), b.blue()),
    ];
    channels
        .iter()
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ChooserEntry, Themes};

    fn rgb(hex: &str) -> gdk::RGBA {
        gdk::RGBA::parse(hex).expect("a colour")
    }

    fn close(a: gdk::RGBA, b: gdk::RGBA) -> bool {
        let near = |x: f32, y: f32| (x - y).abs() < 0.002;
        near(a.red(), b.red()) && near(a.green(), b.green()) && near(a.blue(), b.blue())
    }

    /// TDD 18.6: a selected cell's match composites to what prose shows, for an opaque and
    /// a see-through fill. Mutation: give either the plain look.
    #[test]
    fn a_selected_cell_composites_to_what_prose_shows() {
        let tint = with_alpha(rgb("#ff3caf"), FINDING_SELECTION_ALPHA);
        let page = rgb("#1a1033");
        for alpha in [1.0, 0.4, 0.0] {
            let look = MatchLook {
                fill: with_alpha(rgb("#5555ff"), alpha),
                ink: rgb("#e6d9ff"),
            };
            let prose = over(over(page, look.fill), tint);
            let beneath = look.over_selection(tint);
            assert!(close(over(over(page, tint), beneath.fill), prose));
            assert!(close(beneath.ink, over(look.ink, tint)));
            let own = look.in_own_selection(tint);
            let drawn = over(over(over(page, own.fill), tint), own.fill);
            assert!(close(drawn, prose), "alpha {alpha}: {drawn} {prose}");
            assert_eq!(own.ink, beneath.ink);
        }
    }

    /// TDD 18.5: an ordinary match stands off every row of every band a theme draws behind
    /// text, with and without a selection over it. A gradient runs down the band, so one
    /// row of it is not evidence about the next; the drawn half, and the bands that are a
    /// picture, are `window::find::looktests`'. Mutation: give Candy's match a colour near
    /// either end of a heading's band.
    #[test]
    fn a_match_stands_off_the_whole_of_every_band() {
        const STEPS: u32 = 64;
        let themes = Themes::builtin();
        let (mut faults, mut bands) = (Vec::new(), 0);
        for ChooserEntry { id, .. } in themes.chooser_list() {
            let theme = themes.resolve(&id);
            let Some(page) = theme.background else {
                continue; // The desktop's own colours.
            };
            let fill = MatchLook::ordinary(&theme).fill;
            let tint = finding_selection(&theme);
            let headings = (0..crate::theme::HEADING_LEVELS)
                .map(|n| (format!("heading {}", n + 1), theme.heading_band_decor(n)));
            let others = [
                ("table header".to_string(), theme.table_head_decor()),
                ("summary".to_string(), theme.disclosure_band_decor()),
            ];
            for (place, band) in headings.chain(others) {
                let Some((from, to)) = band.gradient.or(band.flat.map(|c| (c, c))) else {
                    continue;
                };
                if band.sprite.is_some() {
                    continue;
                }
                bands += 1;
                let nearest = (0..=STEPS)
                    .map(|n| over(page, mix_rgba(from, to, f64::from(n) / f64::from(STEPS))))
                    .map(|row| (row, over(row, fill)))
                    .map(|(row, seen)| {
                        let selected = difference(over(seen, tint), over(row, tint));
                        (difference(seen, row), selected)
                    })
                    .fold((1.0, 1.0), |a: (f32, f32), b| (a.0.min(b.0), a.1.min(b.1)));
                let (plain, selected) = nearest;
                let line = format!(
                    "{id:12} {place:12} {:3.0} selected {:3.0}",
                    plain * 255.0,
                    selected * 255.0
                );
                println!("{line}");
                if plain.min(selected) < MATCH_FILL_FLOOR {
                    faults.push(line);
                }
            }
        }
        assert!(bands > 0, "no theme states a band");
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }

    /// TDD 18.5: the page's ink where it reads on the fill, else one that does. Mutation:
    /// keep the page's ink always.
    #[test]
    fn an_ordinary_match_takes_the_pages_ink_only_where_it_reads() {
        let yellow = rgb("#f6d32d");
        let light = MatchLook::on(yellow, &[rgb("#ffffff")], rgb("#2a2a2a"));
        assert_eq!(light.ink, rgb("#2a2a2a"));
        let dark = MatchLook::on(yellow, &[rgb("#2d2d2d")], gdk::RGBA::WHITE);
        assert_eq!(dark.ink, gdk::RGBA::BLACK);
        // A see-through fill is judged as it is seen on the page, not as it is written.
        let wash = with_alpha(yellow, 0.1);
        let faint = MatchLook::on(wash, &[rgb("#2d2d2d")], gdk::RGBA::WHITE);
        assert_eq!(faint.ink, gdk::RGBA::WHITE);
        // Terminal: its grey reads on the page and not on the blue of a table's header.
        let wash = with_alpha(rgb("#5555ff"), 0.35);
        let surfaces = [gdk::RGBA::BLACK, rgb("#0000aa")];
        let header = MatchLook::on(wash, &surfaces, rgb("#aaaaaa"));
        assert_eq!(header.ink, gdk::RGBA::WHITE);
    }
}

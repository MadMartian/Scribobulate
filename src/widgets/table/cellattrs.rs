//! **The one writer of a table cell's Pango attribute overlay.**
//!
//! A `GtkLabel` has ONE attribute list (`set_attributes`), laid over its markup's own,
//! and two features draw on a cell through it: find's matches (a background and an ink,
//! `window::find`) and the selected text (its ink, and no background of its own,
//! [`super::linkink`]). Each writing the list directly would erase the other's — a match
//! vanishing the moment a cell's selection is inked, and the ink vanishing when find
//! clears — so each states its own part here, and the label is given their composition.
//! Where both cover the same text the match wins, in the colours a selection leaves on one
//! in prose (TDD 18.6): a label lays an attribute's background OVER its selection, where a
//! text view lays its selection over a tag's. `clippy.toml` bans the raw setter everywhere
//! else.
//!
//! Every write ends in [`force_cell_repaint`], because a cell sits inside an anchored
//! widget and `GtkTextView` does not repaint an anchored child when a descendant's
//! attributes only shrink or go away (GTK4Rs/AP-45): without it a cleared match, or a
//! cleared ink, stays on screen.

use crate::palette::MatchLook;
use crate::saferizer::qdata_key::QdataKey;
use gtk::{gdk, pango, Label};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

/// One find match in a cell, in bytes of its text, painted as it is outside a selection.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Match {
    pub(crate) bytes: Range<u32>,
    pub(crate) look: MatchLook,
}

/// Every match in one cell, and the see-through fill of a selection while the find bar is
/// open, which is the only time there are any.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Matches {
    pub(crate) found: Vec<Match>,
    pub(crate) selection: gdk::RGBA,
}

/// Which selection covers a cell's text, because GTK draws the two in different places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectedBy {
    /// The cell's own: the label draws its fill, between two drawings of the text.
    Cell,
    /// The page's, across the whole table: the text view draws its fill beneath the cell.
    Page,
}

/// The selected text in one cell, in bytes, and the ink it takes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Selected {
    pub(crate) bytes: Range<u32>,
    pub(crate) ink: gdk::RGBA,
    pub(crate) by: SelectedBy,
}

/// The nearest Pango has to a transparent background: it reads an alpha of 0 as unset,
/// which is opaque.
pub(super) const CLEAR: u16 = 1;

#[derive(Default)]
struct Overlay {
    matches: Option<Matches>,
    selected: Option<Selected>,
}

impl Overlay {
    /// The composed list, or `None` when there is nothing to draw.
    fn composed(&self) -> Option<pango::AttrList> {
        if self.matches.is_none() && self.selected.is_none() {
            return None;
        }
        let out = pango::AttrList::new();
        let selected = self.selected.as_ref();
        let covered: Vec<_> = selected.map(|s| s.bytes.clone()).into_iter().collect();
        for (found, selection) in self
            .matches
            .iter()
            .flat_map(|m| m.found.iter().map(|found| (found, m.selection)))
        {
            for part in outside(found.bytes.clone(), &covered) {
                paint_match(&out, part, found.look);
            }
            if let Some(selected) = selected {
                let look = match selected.by {
                    SelectedBy::Cell => found.look.in_own_selection(selection),
                    SelectedBy::Page => found.look.over_selection(selection),
                };
                let from = found.bytes.start.max(selected.bytes.start);
                let to = found.bytes.end.min(selected.bytes.end);
                if from < to {
                    paint_match(&out, from..to, look);
                }
            }
        }
        if let Some(selected) = selected {
            let found: Vec<_> = self
                .matches
                .iter()
                .flat_map(|m| m.found.iter().map(|found| found.bytes.clone()))
                .collect();
            for part in outside(selected.bytes.clone(), &found) {
                paint_ink(&out, part.clone(), selected.ink);
                // A label draws a run's background over the selection's fill, so an
                // inline-code chip, a highlight or an annotation in a cell hid the
                // selection; the body draws the selection over them.
                put(
                    &out,
                    pango::AttrInt::new_background_alpha(CLEAR).into(),
                    part,
                );
            }
        }
        Some(out)
    }
}

fn paint_match(out: &pango::AttrList, bytes: Range<u32>, look: MatchLook) {
    let (r, g, b) = channels(look.fill);
    put(
        out,
        pango::AttrColor::new_background(r, g, b).into(),
        bytes.clone(),
    );
    // Always stated, or the fill takes the alpha of whatever markup it covers.
    let alpha = pango::AttrInt::new_background_alpha(alpha_of(look.fill));
    put(out, alpha.into(), bytes.clone());
    paint_ink(out, bytes, look.ink);
}

fn paint_ink(out: &pango::AttrList, bytes: Range<u32>, ink: gdk::RGBA) {
    let (r, g, b) = channels(ink);
    put(
        out,
        pango::AttrColor::new_foreground(r, g, b).into(),
        bytes.clone(),
    );
    let alpha = pango::AttrInt::new_foreground_alpha(alpha_of(ink));
    put(out, alpha.into(), bytes);
}

fn put(out: &pango::AttrList, mut attr: pango::Attribute, bytes: Range<u32>) {
    attr.set_start_index(bytes.start);
    attr.set_end_index(bytes.end);
    out.insert(attr);
}

fn to_u16(c: f32) -> u16 {
    (c.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16
}

fn channels(c: gdk::RGBA) -> (u16, u16, u16) {
    (to_u16(c.red()), to_u16(c.green()), to_u16(c.blue()))
}

fn alpha_of(c: gdk::RGBA) -> u16 {
    to_u16(c.alpha()).max(CLEAR)
}

/// The parts of `range` that none of `taken` covers, in order.
fn outside(range: Range<u32>, taken: &[Range<u32>]) -> Vec<Range<u32>> {
    let mut taken = taken.to_vec();
    taken.sort_by_key(|t| t.start);
    let mut left = Vec::new();
    let mut at = range.start;
    for t in taken {
        if t.start > at {
            left.push(at..t.start.min(range.end));
        }
        at = at.max(t.end);
        if at >= range.end {
            return left;
        }
    }
    left.push(at..range.end);
    left
}

const OVERLAY: QdataKey<Rc<RefCell<Overlay>>> = QdataKey::new("scrib-cell-overlay");

/// Whether `label` currently shows any match.
pub(crate) fn has_matches(label: &Label) -> bool {
    OVERLAY
        .get(label)
        .is_some_and(|overlay| overlay.borrow().matches.is_some())
}

/// Show `matches` on `label` in place of the ones there (`None` takes them away).
pub(crate) fn set_matches(label: &Label, matches: Option<Matches>) {
    change(label, |overlay| overlay.matches = matches);
}

/// Draw `selected` as selected text on `label` (`None` returns it to its own ink).
pub(crate) fn set_selected(label: &Label, selected: Option<Selected>) {
    change(label, |overlay| overlay.selected = selected);
}

/// Give the label the composition of both parts, and force the repaint a removal needs.
fn change(label: &Label, edit: impl FnOnce(&mut Overlay)) {
    let overlay = OVERLAY.get(label).unwrap_or_else(|| {
        let fresh = Rc::new(RefCell::new(Overlay::default()));
        OVERLAY.set(label, fresh.clone());
        fresh
    });
    edit(&mut overlay.borrow_mut());
    let composed = overlay.borrow().composed();
    #[expect(clippy::disallowed_methods)] // The one sanctioned writer — see the module header.
    label.set_attributes(composed.as_ref());
    force_cell_repaint(label);
}

/// Force a `GtkTextView`-anchored cell `GtkLabel` to re-snapshot after its overlay was
/// added, recoloured, or removed. A `set_attributes` change that shrinks or removes ink
/// does NOT repaint an anchored child on its own (GTK4Rs/AP-45), and a same-string
/// `set_markup` is a no-op (GTK4Rs/AP-92). Toggle a transient no-attr `<span>` wrapper: a
/// markup string that differs (so the child re-snapshots) but renders pixel-identically
/// — no glyphs, no size change, so no reflow and no scroll shift — then revert to the
/// clean markup so no wrapper accumulates. `set_markup` does not clear a
/// `set_attributes` overlay (ScrAP-36), so the overlay just applied survives the toggle,
/// and it keeps the label's own selection (measured), so an ink applied mid-drag does
/// not end the drag's selection.
fn force_cell_repaint(label: &Label) {
    let markup = label.label();
    label.set_markup(&format!("<span>{markup}</span>"));
    label.set_markup(markup.as_str());
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::pango::AttrType;

    const TINT: gdk::RGBA = gdk::RGBA::new(0.0, 0.0, 1.0, 0.25);

    fn look() -> MatchLook {
        MatchLook {
            fill: gdk::RGBA::new(1.0, 1.0, 0.0, 0.5),
            ink: gdk::RGBA::BLACK,
        }
    }

    fn matches(bytes: Range<u32>) -> Option<Matches> {
        let look = look();
        Some(Matches {
            found: vec![Match { bytes, look }],
            selection: TINT,
        })
    }

    fn selected(bytes: Range<u32>, by: SelectedBy) -> Option<Selected> {
        let ink = gdk::RGBA::WHITE;
        Some(Selected { bytes, ink, by })
    }

    /// One attribute: where it starts and ends, and its colour if it has one.
    type Span = (u32, u32, Option<(u16, u16, u16)>);

    fn spans(overlay: &Overlay, kind: AttrType) -> Vec<Span> {
        let list = overlay.composed().expect("something to draw");
        let mut out: Vec<_> = list
            .attributes()
            .iter()
            .filter(|a| a.type_() == kind)
            .map(|a| {
                let colour = a.downcast_ref::<pango::AttrColor>().map(|c| c.color());
                let colour = colour.map(|c| (c.red(), c.green(), c.blue()));
                (a.start_index(), a.end_index(), colour)
            })
            .collect();
        out.sort_unstable();
        out
    }

    #[test]
    fn the_parts_outside_a_set_of_ranges_are_the_rest_in_order() {
        assert_eq!(outside(0..10, &[]), vec![0..10]);
        assert_eq!(outside(0..10, &[6..8, 2..4]), vec![0..2, 4..6, 8..10]);
        assert_eq!(outside(3..6, std::slice::from_ref(&(0..4))), vec![4..6]);
        assert_eq!(outside(3..6, std::slice::from_ref(&(0..9))), vec![]);
        assert_eq!(outside(3..6, std::slice::from_ref(&(8..9))), vec![3..6]);
    }

    /// A match half in the selection takes the selected look on that half alone, and the
    /// selection inks the rest of itself. Mutation: paint the match's whole range plain, or
    /// take one selection's look for the other's.
    #[test]
    fn a_match_takes_the_selections_colours_only_where_it_is_selected() {
        let selected_look = |by| match by {
            SelectedBy::Cell => look().in_own_selection(TINT),
            SelectedBy::Page => look().over_selection(TINT),
        };
        for by in [SelectedBy::Cell, SelectedBy::Page] {
            let overlay = Overlay {
                matches: matches(0..5),
                selected: selected(2..9, by),
            };
            let (plain, inside) = (look(), selected_look(by));
            assert_eq!(
                spans(&overlay, AttrType::Background),
                vec![
                    (0, 2, Some(channels(plain.fill))),
                    (2, 5, Some(channels(inside.fill)))
                ]
            );
            assert_eq!(
                spans(&overlay, AttrType::Foreground),
                vec![
                    (0, 2, Some(channels(plain.ink))),
                    (2, 5, Some(channels(inside.ink))),
                    (5, 9, Some(channels(gdk::RGBA::WHITE)))
                ]
            );
            assert_eq!(
                spans(&overlay, AttrType::BackgroundAlpha),
                vec![(0, 2, None), (2, 5, None), (5, 9, None)]
            );
        }
    }

    #[test]
    fn each_part_is_drawn_alone_and_nothing_when_there_is_neither() {
        assert!(Overlay::default().composed().is_none());
        let only_found = Overlay {
            matches: matches(1..4),
            selected: None,
        };
        assert_eq!(spans(&only_found, AttrType::Background).len(), 1);
        let only_selected = Overlay {
            matches: None,
            selected: selected(1..4, SelectedBy::Cell),
        };
        assert!(spans(&only_selected, AttrType::Background).is_empty());
        let white = Some(channels(gdk::RGBA::WHITE));
        assert_eq!(
            spans(&only_selected, AttrType::Foreground),
            vec![(1, 4, white)]
        );
    }

    /// The see-through alphas reach Pango as numbers, and nothing reaches it as 0, which it
    /// reads as opaque.
    #[test]
    fn alphas_are_stated_and_never_zero() {
        let mut selected = selected(4..9, SelectedBy::Cell);
        if let Some(selected) = &mut selected {
            selected.ink.set_alpha(0.0);
        }
        let list = Overlay {
            matches: matches(0..3),
            selected,
        }
        .composed()
        .expect("something to draw");
        let alphas = |kind| -> Vec<i32> {
            list.attributes()
                .iter()
                .filter(|a| a.type_() == kind)
                .filter_map(|a| a.downcast_ref::<pango::AttrInt>().map(|a| a.value()))
                .collect()
        };
        let clear = i32::from(CLEAR);
        assert_eq!(alphas(AttrType::BackgroundAlpha), vec![32768, clear]);
        assert_eq!(alphas(AttrType::ForegroundAlpha), vec![65535, clear]);
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    fn kinds(label: &Label) -> Vec<pango::AttrType> {
        label
            .attributes()
            .map(|l| l.attributes().iter().map(|a| a.type_()).collect())
            .unwrap_or_default()
    }

    /// Find's match and the selection ink share one cell without erasing each other, and
    /// clearing one leaves the other. Mutation: writing one part's list straight to the
    /// label (last writer wins) fails the first assertion.
    #[gtktest::test]
    fn a_match_and_a_selection_ink_compose_on_one_cell() {
        let label = Label::new(Some("alpha beta"));
        let look = MatchLook {
            fill: gdk::RGBA::BLUE,
            ink: gdk::RGBA::WHITE,
        };
        set_matches(
            &label,
            Some(Matches {
                found: vec![Match { bytes: 0..5, look }],
                selection: gdk::RGBA::RED,
            }),
        );
        set_selected(
            &label,
            Some(Selected {
                bytes: 6..10,
                ink: gdk::RGBA::RED,
                by: SelectedBy::Cell,
            }),
        );
        let count = |kind| kinds(&label).iter().filter(|k| **k == kind).count();
        assert_eq!(count(pango::AttrType::Background), 1);
        assert_eq!(count(pango::AttrType::Foreground), 2);
        set_selected(&label, None);
        assert_eq!(count(pango::AttrType::Background), 1);
        assert_eq!(count(pango::AttrType::Foreground), 1);
        assert!(has_matches(&label));
        set_matches(&label, None);
        assert!(!has_matches(&label));
        assert!(label.attributes().is_none());
    }
}

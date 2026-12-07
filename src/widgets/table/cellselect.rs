//! **Mouse selection in a table cell** — a drag always selects, it never drags text.
//!
//! A cell is a selectable `GtkLabel`, and a selectable label has a built-in text
//! drag-and-drop: a press that lands **inside the label's current selection** arms it
//! (`gtk_label_drag_gesture_begin` sets `in_drag`, GTK 4.6.9 `gtklabel.c:4491-4497`),
//! and the first motion past the drag threshold hands the selected text to
//! `gdk_drag_begin` instead of moving the selection (`:4524-4546`). Nothing in this
//! application consumes that drop, so to a reader it is a swipe that does nothing: they
//! cannot re-select part of a cell they have already selected. It also swallows the
//! follow-through of a double- or triple-click, because the word or cell those presses
//! select always contains the pointer, so a hand that moves while the last press is
//! still down starts a drag. GTK offers no switch for it.
//!
//! Two gestures of our own on the label repair it. They take a press over from the
//! label exactly when the label would have armed its drag-and-drop: a single press
//! **inside** the current selection, or any double or triple press (whose word or cell
//! always contains the pointer). Once the pointer passes the drag threshold — the one
//! GTK arms its own drag with — the label's drag gesture is DENIED, before its own
//! handler sees that motion, and the selection is redrawn from the press point:
//! characters for a single press, whole words for a double (GTK's label never extended
//! a double press by words at all — its word branch sits behind the drag-and-drop one,
//! `:4524`, `:4556`), the whole cell for a triple.
//!
//! Every other press is left to GTK, and so is every press that never reaches the
//! threshold: a click inside a selection collapses it on release (`:4394-4398`) and does
//! NOT follow a link it lands on, because the label found no active link under a
//! selection (`gtk_label_update_active_link`) — which is also why its cursor is an
//! I-beam there. An earlier version cleared the selection at the press instead; that
//! made a click on a selected link follow it under an I-beam cursor.
//!
//! Both are in the label's BUBBLE phase beside its own gestures, and run before them
//! because a widget's controllers run newest first (`gtk_widget_add_controller`
//! prepends — GTK4Rs/AP-302). They are grouped with the label's own click gesture: the
//! label CLAIMS every primary press, and a claim DENIES every other gesture on the widget
//! outside the claimant's group (`_gtk_widget_set_sequence_state_internal`,
//! `gtkwidget.c:2244-2252`), so ungrouped they would hear the press and nothing after it.
//! Nothing here claims or consumes an event, so the label's own gestures still see every
//! one. A Shift-press is left to GTK: it extends the selection and never arms the drag.

use gtk::prelude::*;
use gtk::{gdk, glib, pango, EventSequenceState, GestureClick, GestureDrag, Label};
use std::cell::Cell;
use std::rc::Rc;

/// Make `label` a selectable table cell whose mouse drags select rather than drag.
///
/// The one way a cell label becomes selectable: a cell made selectable any other way
/// would carry GTK's drag-and-drop back with it.
pub(crate) fn make_cell_selectable(label: &Label) {
    label.set_selectable(true);

    // The label's own gestures, which `set_selectable` has just created. Found by type
    // because GTK exposes them no other way; a label that ever stops carrying them has
    // no drag-and-drop to suppress either, so the cell degrades to GTK's behaviour.
    let (Some(own_click), Some(own_drag)) = (
        own_gesture::<GestureClick>(label),
        own_gesture::<GestureDrag>(label),
    ) else {
        log::error!(
            "table cell: GtkLabel carries no click/drag gesture of its own, so its text \
             drag-and-drop cannot be suppressed"
        );
        return;
    };

    // Press count of the press in progress, read by the drag handler.
    let presses = Rc::new(Cell::new(1));
    // The word a double press selects, decided by our press handler (primary button
    // only, Shift excluded) and applied after the label's own, which got it wrong.
    let double_word: Rc<Cell<Option<(i32, i32)>>> = Rc::new(Cell::new(None));
    // Whether this press is one the label would drag out (so ours to take over), and
    // whether its drag has been taken yet.
    let armed = Rc::new(Cell::new(false));
    let taken = Rc::new(Cell::new(false));

    let click = GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    click.connect_pressed(glib::clone!(
        #[weak]
        label,
        #[strong]
        presses,
        #[strong]
        armed,
        #[strong]
        taken,
        #[strong]
        double_word,
        move |gesture, n_press, x, y| {
            let shift = gesture
                .current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK);
            let layout = label.layout();
            let (ox, oy) = label.layout_offsets();
            let at = char_at(&layout, ox, oy, x, y);
            let inside = press_inside_selection(label.selection_bounds(), at);
            presses.set(n_press);
            armed.set(takes_over(n_press, shift, inside));
            taken.set(false);
            double_word.set(
                (n_press == 2 && !shift)
                    .then(|| double_press_word(&word_edges(&layout.text()), at)),
            );
        }
    ));
    label.add_controller(click.clone());

    // The label's own double press selects the word under the pointer AND its neighbour
    // whenever the pointer is on a word's edge or the space beside it: GTK's
    // `gtk_label_select_word` steps one character off the press position before looking
    // for a word boundary (`gtk_label_move_forward_word` / `_backward_word`, GTK 4.6.9
    // `gtklabel.c:4226-4294`, unchanged at 4.22.4), so a press at a word's end finds the
    // NEXT word's end. Body text is a `GtkTextView` and does not do this. Connected after
    // GTK's own handler on the same gesture (handlers run in connection order), so this
    // replaces its selection in the same press, before anything paints or reads PRIMARY.
    own_click.connect_pressed(glib::clone!(
        #[weak]
        label,
        #[strong]
        double_word,
        move |_, _, _, _| {
            if let Some((lo, hi)) = double_word.take() {
                label.select_region(lo, hi);
            }
        }
    ));

    let drag = GestureDrag::new();
    drag.set_button(gdk::BUTTON_PRIMARY);
    drag.connect_drag_update(glib::clone!(
        #[weak]
        label,
        #[weak]
        own_drag,
        #[weak]
        own_click,
        #[strong]
        presses,
        #[strong]
        armed,
        #[strong]
        taken,
        move |gesture, dx, dy| {
            let Some((sx, sy)) = gesture.start_point() else {
                return;
            };
            let (px, py) = (sx + dx, sy + dy);
            let effects = drag_step(
                armed.get(),
                taken.get(),
                label.drag_check_threshold(sx as i32, sy as i32, px as i32, py as i32),
                point_in(px, py, f64::from(label.width()), f64::from(label.height())),
            )
            .effects();
            // A pure applier: every decision, including which gesture to deny or reset,
            // is `DragStep::effects`'s, and the table test pins it. See there for why
            // each effect exists.
            if effects.deny_label_drag {
                own_drag.set_state(EventSequenceState::Denied);
            }
            if effects.reset_label_click {
                own_click.reset();
            }
            if effects.latch_taken {
                taken.set(true);
            }
            if !effects.extend {
                return;
            }
            let layout = label.layout();
            let (ox, oy) = label.layout_offsets();
            let start = char_at(&layout, ox, oy, sx, sy);
            let current = char_at(&layout, ox, oy, sx + dx, sy + dy);
            let words = word_edges(&layout.text());
            let (anchor, end) = drag_selection(presses.get(), start, current, &words);
            label.select_region(anchor, end);
        }
    ));
    label.add_controller(drag.clone());

    click.group_with(&own_click);
    drag.group_with(&own_click);
}

/// Whether a press at character `at` falls inside the label's current selection
/// `bounds` (either order), inclusive at both ends.
fn press_inside_selection(bounds: Option<(i32, i32)>, at: usize) -> bool {
    bounds.is_some_and(|(a, b)| {
        let (lo, hi) = (a.min(b), a.max(b));
        usize::try_from(lo).is_ok_and(|lo| lo <= at) && usize::try_from(hi).is_ok_and(|hi| at <= hi)
    })
}

/// What one `drag-update` on an armed press does to GTK's gestures and the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragStep {
    /// The press was not one this module takes over; GTK's label handles it.
    Ignore,
    /// Short of the drag threshold, or outside the label: deny the label's own drag and
    /// nothing else. From GTK 4.8 such an update would otherwise CLAIM and zero the
    /// click group's press count, so a quick triple read as a single.
    DenyOnly,
    /// The first update past the threshold inside the label: deny its drag, reset its
    /// click gesture (whose release would collapse the selection), and take over.
    TakeOver,
    /// Already taken over: extend the selection to the pointer.
    Extend,
}

/// What a [`DragStep`] does to GTK's gestures and to the selection — the closure applies
/// these and decides nothing itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DragEffects {
    /// Deny the label's own drag gesture. From GTK 4.8 a double/triple press does not
    /// set the label's `in_drag`, and any update whose index differs from its
    /// `selection_anchor` CLAIMS (4.22.4 `gtklabel.c:4822`), cancelling the click group
    /// and zeroing its press count; GTK delivers such an update with no pointer motion
    /// (the release itself, `gtkgesture.c:675-687`, or a synthesized motion on a
    /// frame-clock flush). Without the deny a 120 ms triple read its third press as a
    /// single (macOS seat, 4.22.4/Quartz).
    deny_label_drag: bool,
    /// Reset the label's click gesture, so its release handler never runs: on a single
    /// press it would collapse the selection to the release point (`:4394`), undoing the
    /// one drawn here. GTK resets the same gesture itself after a triple press
    /// (`:4368-4369`). Never for a point outside the label (a parked anchor).
    reset_label_click: bool,
    /// Remember that this drag is now ours.
    latch_taken: bool,
    /// Extend the selection to the pointer.
    extend: bool,
}

impl DragStep {
    /// The effects of this step, one row per variant.
    fn effects(self) -> DragEffects {
        let (deny_label_drag, reset_label_click, latch_taken, extend) = match self {
            DragStep::Ignore => (false, false, false, false),
            DragStep::DenyOnly => (true, false, false, false),
            DragStep::TakeOver => (true, true, true, true),
            DragStep::Extend => (false, false, false, true),
        };
        DragEffects {
            deny_label_drag,
            reset_label_click,
            latch_taken,
            extend,
        }
    }
}

/// Whether `(px, py)` lies inside a `w` × `h` widget: the left and top edges in, the
/// right and bottom edges out.
fn point_in(px: f64, py: f64, w: f64, h: f64) -> bool {
    px >= 0.0 && py >= 0.0 && px < w && py < h
}

/// The decision [`DragStep`] names, from the four facts the update handler reads./// The decision [`DragStep`] names, from the four facts the update handler reads.
fn drag_step(armed: bool, taken: bool, past_threshold: bool, inside: bool) -> DragStep {
    match (armed, taken, past_threshold && inside) {
        (false, _, _) => DragStep::Ignore,
        (true, true, _) => DragStep::Extend,
        (true, false, false) => DragStep::DenyOnly,
        (true, false, true) => DragStep::TakeOver,
    }
}

/// Whether a press is one this module takes over from the label once it moves past the
/// drag threshold: exactly the presses on which GTK's label arms its text drag-and-drop.
/// A single press arms it only inside the current selection; a double or triple press
/// always does, because the word or cell it selects contains the pointer. A Shift-press
/// extends the selection and never arms it.
pub(crate) fn takes_over(presses: i32, shift: bool, inside_selection: bool) -> bool {
    !shift && (presses >= 2 || inside_selection)
}

/// The first controller of type `T` on `label` — called before any of ours is added,
/// so it is the label's own.
fn own_gesture<T: IsA<glib::Object>>(label: &Label) -> Option<T> {
    let controllers = label.observe_controllers();
    (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .find_map(|c| c.downcast::<T>().ok())
}

/// The character offset under a widget-space point, as GTK's own label hit-test
/// computes it (`get_layout_index`: the layout index plus its trailing characters).
/// A point outside the text answers the nearest position, which is what a drag that
/// leaves the cell should extend to.
fn char_at(layout: &pango::Layout, ox: i32, oy: i32, x: f64, y: f64) -> usize {
    let scale = f64::from(pango::SCALE);
    let (_, index, trailing) = layout.xy_to_index(
        ((x - f64::from(ox)) * scale) as i32,
        ((y - f64::from(oy)) * scale) as i32,
    );
    let text = layout.text();
    let index = usize::try_from(index).unwrap_or(0).min(text.len());
    let before = text.get(..index).map_or(0, |s| s.chars().count());
    before + usize::try_from(trailing).unwrap_or(0)
}

pub(crate) use crate::words::WordEdge;

/// What a drag selects, as `(anchor, end)` character offsets for
/// `gtk_label_select_region`, given the press count, the character under the press,
/// the character under the pointer now, and the text's word edges (one per position,
/// the text's length plus one).
///
/// * 1 press — characters from the press point to the pointer.
/// * 2 presses — whole words: the word under the press, grown to the word under the
///   pointer in whichever direction it lies.
/// * 3 or more — the whole cell, however the pointer moves.
pub(crate) fn drag_selection(
    presses: i32,
    start: usize,
    current: usize,
    words: &[WordEdge],
) -> (i32, i32) {
    let off = |i: usize| i32::try_from(i).unwrap_or(i32::MAX);
    match presses {
        p if p >= 3 => (0, -1),
        2 => {
            let (start_lo, start_hi) = word_around(words, start);
            let (cur_lo, cur_hi) = word_around(words, current);
            if current < start {
                (off(start_hi), off(cur_lo))
            } else {
                (off(start_lo), off(cur_hi))
            }
        }
        _ => (off(start), off(current)),
    }
}

pub(crate) use crate::words::word_edges;

/// What a double press at character position `at` selects, as `(anchor, end)` for
/// `gtk_label_select_region`: the word containing it, or the gap between words it sits
/// in, never a neighbour as well (TDD 2.9a). The same word a double-press drag starts
/// from ([`drag_selection`]), so pressing and then dragging never jumps.
pub(crate) fn double_press_word(words: &[WordEdge], at: usize) -> (i32, i32) {
    drag_selection(2, at, at, words)
}

/// The word containing position `at`: back to the nearest word start at or before it,
/// forward to the nearest word end at or after it. A position between words answers
/// the gap it sits in, as GTK's label does.
fn word_around(words: &[WordEdge], at: usize) -> (usize, usize) {
    let last = words.len().saturating_sub(1);
    let at = at.min(last);
    // In a gap when the nearest edge at or before `at` is a word END (and `at` is not
    // itself a word end, which still belongs to the word before it): the gap runs from
    // that end to the next word start.
    let nearest_back = (0..=at).rev().find(|&i| words[i].start || words[i].end);
    if let Some(gap_start) = nearest_back.filter(|&i| words[i].end && i < at) {
        let hi = (at..=last).find(|&i| words[i].start).unwrap_or(last);
        return (gap_start, hi);
    }
    let lo = (0..=at).rev().find(|&i| words[i].start).unwrap_or(0);
    let hi = (at..=last).find(|&i| words[i].end).unwrap_or(last);
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use super::{
        drag_selection, drag_step, point_in, press_inside_selection, takes_over,
        word_edges as edges, DragEffects, DragStep,
    };

    /// TDD 2.9a: a double press on a word's edge, or on the single space beside it,
    /// selects that one word — never its neighbour as well, which is what GTK's own label
    /// selects there (MEASURED, Linux 4.6.9: the right half of `brown`'s `n` in
    /// `quick brown fox jumps` selected `brown fox`).
    #[test]
    fn a_double_press_on_a_words_edge_selects_only_that_word() {
        let words = edges("quick brown fox jumps");
        for (at, want, what) in [
            (8, (6, 11), "inside `brown`"),
            (
                11,
                (6, 11),
                "`brown`'s end (right half of `n`, left half of the space)",
            ),
            (6, (6, 11), "`brown`'s start (left half of `b`)"),
            (12, (12, 15), "the right half of the space: `fox`"),
            (21, (16, 21), "the cell's last word's end"),
            (0, (0, 5), "the cell's start"),
        ] {
            assert_eq!(super::double_press_word(&words, at), want, "{what}");
        }
        let words = edges("lazy dog, sleeps");
        assert_eq!(
            super::double_press_word(&words, 8),
            (5, 8),
            "`dog`'s end, before the comma"
        );
    }

    /// A double-press in the gap between two words selects the gap, as GTK's label does,
    /// not both neighbouring words.
    #[test]
    fn a_double_press_in_a_gap_selects_the_gap() {
        let words = edges("foo, bar");
        assert_eq!(super::word_around(&words, 4), (3, 5), "the gap `, `");
        assert_eq!(
            super::word_around(&words, 1),
            (0, 3),
            "inside a word, the word"
        );
        assert_eq!(super::word_around(&words, 6), (5, 8), "the second word");
    }

    /// Every combination of the four facts, so deleting any arm of the takeover (the
    /// below-threshold deny, the outside-the-label deny, the takeover itself, or the
    /// extend once taken) changes a row here.
    #[test]
    fn a_drag_update_denies_takes_over_or_extends_by_the_table() {
        use DragStep::*;
        for (armed, taken, past, inside, want) in [
            (false, false, true, true, Ignore),
            (false, true, true, true, Ignore),
            (true, false, false, true, DenyOnly),
            (true, false, true, false, DenyOnly),
            (true, false, false, false, DenyOnly),
            (true, false, true, true, TakeOver),
            (true, true, false, false, Extend),
            (true, true, true, true, Extend),
        ] {
            assert_eq!(
                drag_step(armed, taken, past, inside),
                want,
                "armed={armed} taken={taken} past_threshold={past} inside={inside}"
            );
        }
    }

    /// What each step does to GTK's gestures, row by row: deleting the deny, the reset or
    /// the latch from a row now fails here, where the closure used to hide it.
    #[test]
    fn each_drag_step_has_exactly_its_effects() {
        let row = |deny, reset, latch, extend| DragEffects {
            deny_label_drag: deny,
            reset_label_click: reset,
            latch_taken: latch,
            extend,
        };
        assert_eq!(DragStep::Ignore.effects(), row(false, false, false, false));
        assert_eq!(DragStep::DenyOnly.effects(), row(true, false, false, false));
        assert_eq!(DragStep::TakeOver.effects(), row(true, true, true, true));
        assert_eq!(DragStep::Extend.effects(), row(false, false, false, true));
    }

    /// The label's own bounds: left and top edges in, right and bottom edges out.
    #[test]
    fn a_point_is_in_the_label_up_to_but_not_on_its_far_edges() {
        assert!(point_in(0.0, 0.0, 10.0, 5.0));
        assert!(point_in(9.9, 4.9, 10.0, 5.0));
        assert!(!point_in(10.0, 2.0, 10.0, 5.0));
        assert!(!point_in(2.0, 5.0, 10.0, 5.0));
        assert!(!point_in(-0.1, 2.0, 10.0, 5.0));
        assert!(!point_in(2.0, -0.1, 10.0, 5.0));
    }

    /// A press is inside the selection at either end and in either order, and never
    /// with no selection.
    #[test]
    fn a_press_inside_the_selection_includes_both_ends() {
        assert!(press_inside_selection(Some((2, 5)), 2));
        assert!(press_inside_selection(Some((2, 5)), 5));
        assert!(press_inside_selection(Some((5, 2)), 3));
        assert!(!press_inside_selection(Some((2, 5)), 6));
        assert!(!press_inside_selection(Some((2, 5)), 1));
        assert!(!press_inside_selection(None, 0));
    }

    /// Exactly the presses GTK's label would turn into a text drag-and-drop are taken
    /// over; a single press outside the selection is the label's own ordinary drag-select,
    /// and a Shift-press is GTK's extension.
    #[test]
    fn only_a_press_the_label_would_drag_out_is_taken_over() {
        assert!(
            takes_over(1, false, true),
            "single press inside the selection"
        );
        assert!(!takes_over(1, false, false), "single press outside it");
        assert!(takes_over(2, false, false), "double press");
        assert!(takes_over(3, false, false), "triple press");
        assert!(!takes_over(1, true, true), "shift-press");
        assert!(!takes_over(2, true, false), "shift double press");
    }

    #[test]
    fn a_single_press_drag_selects_characters_from_the_press_point() {
        let w = edges("alpha beta gamma");
        assert_eq!(drag_selection(1, 2, 9, &w), (2, 9));
        // Dragging leftwards keeps the press point as the anchor.
        assert_eq!(drag_selection(1, 9, 2, &w), (9, 2));
    }

    #[test]
    fn a_double_press_drag_extends_by_whole_words_in_either_direction() {
        let w = edges("alpha beta gamma");
        // Pressed in "beta" (7), dragged into "gamma" (13): "beta gamma".
        assert_eq!(drag_selection(2, 7, 13, &w), (6, 16));
        // Pressed in "beta", dragged into "alpha": anchored at beta's end.
        assert_eq!(drag_selection(2, 7, 1, &w), (10, 0));
        // Pointer still inside the pressed word: just that word.
        assert_eq!(drag_selection(2, 7, 8, &w), (6, 10));
    }

    #[test]
    fn a_triple_press_keeps_the_whole_cell_however_the_pointer_moves() {
        let w = edges("alpha beta gamma");
        assert_eq!(drag_selection(3, 7, 1, &w), (0, -1));
        assert_eq!(drag_selection(4, 0, 16, &w), (0, -1));
    }

    #[test]
    fn positions_past_the_text_are_clamped_not_indexed() {
        let w = edges("ab");
        assert_eq!(drag_selection(2, 0, 99, &w), (0, 2));
    }

    #[test]
    fn an_apostrophe_or_hyphen_between_letters_stays_inside_the_word() {
        let w = edges("don't well-known x-");
        // Double-press in "don't" (1) and hold: the whole contraction.
        assert_eq!(drag_selection(2, 1, 2, &w), (0, 5));
        // In "well-known" (8): one word, both halves.
        assert_eq!(drag_selection(2, 8, 9, &w), (6, 16));
        // A trailing hyphen is not inside a word.
        assert_eq!(drag_selection(2, 17, 17, &w), (17, 18));
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::make_cell_selectable;
    use gtk::prelude::*;
    use gtk::{GestureClick, GestureDrag, Label};

    /// Every controller of type `T` on `label`, in dispatch order (newest first).
    fn gestures<T: IsA<gtk::glib::Object>>(label: &Label) -> Vec<T> {
        let list = label.observe_controllers();
        (0..list.n_items())
            .filter_map(|i| list.item(i))
            .filter_map(|c| c.downcast::<T>().ok())
            .collect()
    }

    /// A cell's own gestures sit in the label's click-gesture group, and run ahead of
    /// the label's.
    ///
    /// Ungrouped, the label's claim on every primary press denies them the moment the
    /// press lands, so they hear the press and nothing after it: the drag handler never
    /// runs and a double- or triple-press drag goes back to dragging the text out
    /// (MEASURED on a driven cell before the grouping existed). Mutation: dropping either
    /// `group_with` fails the matching assertion.
    #[gtktest::test]
    fn a_cells_gestures_join_the_labels_own_click_group() {
        let label = Label::new(Some("alpha beta gamma"));
        make_cell_selectable(&label);
        assert!(label.is_selectable());

        let clicks = gestures::<GestureClick>(&label);
        let drags = gestures::<GestureDrag>(&label);
        assert_eq!(
            (clicks.len(), drags.len()),
            (2, 2),
            "the label's own click and drag gesture, and one of each of ours"
        );
        // Newest first: ours lead, the label's own trail.
        let (ours_click, own_click) = (&clicks[0], &clicks[1]);
        let ours_drag = &drags[0];
        let group = own_click.group();
        assert!(
            group
                .iter()
                .any(|g| g == ours_click.upcast_ref::<gtk::Gesture>()),
            "our click gesture is outside the label's group, so the label's claim denies it"
        );
        assert!(
            group
                .iter()
                .any(|g| g == ours_drag.upcast_ref::<gtk::Gesture>()),
            "our drag gesture is outside the label's group, so the label's claim denies it \
             and a double/triple-press drag drags the text out again"
        );
    }

    /// A press never clears the cell's selection itself. Clearing it at the press is what
    /// made a click on a SELECTED link follow the link under an I-beam cursor (MEASURED on
    /// macOS 4.22.4 and read off 4.6.9's `gtk_label_update_active_link`): the label then
    /// saw no selection, found the link active, and activated it on release. A click in a
    /// selection is the label's to collapse on release, without following anything.
    ///
    /// Mutation: reinstating `select_region(0, 0)` on a single press fails this.
    #[gtktest::test]
    fn a_press_leaves_the_cells_selection_to_the_label() {
        let label = Label::new(Some("alpha beta gamma"));
        make_cell_selectable(&label);
        let ours = gestures::<GestureClick>(&label)
            .into_iter()
            .next()
            .expect("our click gesture");
        label.select_region(0, 5);
        for n in 1..=3 {
            ours.emit_by_name::<()>("pressed", &[&n, &1.0f64, &1.0f64]);
            assert_eq!(
                label.selection_bounds(),
                Some((0, 5)),
                "press {n} changed the selection before the label saw it"
            );
        }
        // Release PRIMARY before the label dies: a selection claims the display's
        // PRIMARY clipboard, and an UNREALIZED label keeps owning it past its death (GTK
        // releases it only in `unrealize`, which a never-realized label never runs — so
        // the app's own realized cells are safe). A label finalized still owning it is called back
        // by the NEXT claim — a later test focusing a label — as a dead widget
        // (`gtk_widget_queue_draw: assertion 'GTK_IS_WIDGET (widget)' failed`, fatal
        // under the suite's criticals; measured, intermittent on CI).
        label.select_region(0, 0);
    }

    /// TDD 2.9a: the cell's double press replaces the selection the label's own handler
    /// made with the one word under the press. GTK's handler on the label's click gesture
    /// is blocked here (it reads the press's real event, which an emitted signal has
    /// not got) and its two-word result is planted instead, so this checks exactly what
    /// the cell adds: a handler that runs after GTK's, on GTK's gesture, and corrects it.
    ///
    /// Mutation: drop the `own_click.connect_pressed` handler and the planted two words
    /// stay; drop the `n_press == 2` gate and the single press below changes the
    /// selection.
    #[gtktest::test]
    fn a_double_press_on_a_words_edge_leaves_only_that_word_selected() {
        let label = Label::new(Some("alpha beta gamma"));
        make_cell_selectable(&label);
        let clicks = gestures::<GestureClick>(&label);
        let (ours, own) = (&clicks[0], &clicks[1]);
        // GTK's own handlers on its gesture carry the label as their data.
        // SAFETY: valid instance and data pointers; matching on data only.
        let blocked = unsafe {
            use gtk::glib::translate::ToGlibPtr;
            gtk::glib::gobject_ffi::g_signal_handlers_block_matched(
                own.as_ptr() as *mut _,
                gtk::glib::gobject_ffi::G_SIGNAL_MATCH_DATA,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                ToGlibPtr::<*mut gtk::ffi::GtkLabel>::to_glib_none(&label).0 as *mut _,
            )
        };
        assert!(
            blocked > 0,
            "precondition: GTK's own handlers were found and blocked"
        );

        // The left half of the space after `alpha`: the press position is `alpha`'s end.
        let layout = label.layout();
        let (ox, oy) = label.layout_offsets();
        let space = layout.index_to_pos(5);
        let x = f64::from(ox) + f64::from(space.x()) / f64::from(gtk::pango::SCALE) + 0.5;
        let y = f64::from(oy)
            + f64::from(space.y() + space.height() / 2) / f64::from(gtk::pango::SCALE);
        assert_eq!(
            super::char_at(&layout, ox, oy, x, y),
            5,
            "precondition: the press is at `alpha`'s end"
        );

        let press = |n: i32| {
            for g in [ours, own] {
                g.emit_by_name::<()>("pressed", &[&n, &x, &y]);
            }
        };
        label.select_region(0, 10); // GTK's answer to a double press there: `alpha beta`
        press(1);
        assert_eq!(
            label.selection_bounds(),
            Some((0, 10)),
            "a single press is GTK's alone"
        );
        press(2);
        assert_eq!(
            label.selection_bounds(),
            Some((0, 5)),
            "a double press at a word's end must leave that word alone selected"
        );
        // Release PRIMARY before the label dies (see the test above).
        label.select_region(0, 0);
    }

    /// TDD 2.9a: a double-click in a cell selects the word body text would. Body text's
    /// double-click is GTK's own word movement, which ends `snake_case`'s first word at
    /// the underscore (MEASURED 4.6.9: offset 5), as the application's word rule does,
    /// so the two agree. Run on every platform, so a Pango whose word rule differs
    /// fails here rather than leaving cells and body text silently apart.
    #[gtktest::test]
    fn a_cell_double_click_word_agrees_with_body_text_on_underscores() {
        use gtk::prelude::*;
        let buf = gtk::TextBuffer::new(None);
        buf.set_text("snake_case word");
        let mut end = buf.start_iter();
        end.forward_word_end();
        let words = super::word_edges("snake_case word");
        let cell_end = (1..words.len()).find(|&i| words[i].end).unwrap_or(0);
        assert_eq!(
            cell_end as i32,
            end.offset(),
            "cell and body must agree on `_`"
        );
    }
}

//! Navigating a preview that is still laying out a refill.
//!
//! Find stepping onto a match inside a closed section, and the outline going to a heading
//! in one, re-render the pane whole to open the section and then scroll to the place. That
//! scroll starts while GTK is still measuring the new text. An ordinary navigation is one
//! `scroll_to_mark`, which GTK animates over about 200 ms, and each step of the measuring
//! may write the scroll position plainly, which ends the animation wherever it had got to
//! (GTK4Rs/AP-260). MEASURED on GTK 4.6.9: when the scroll was issued with the last step
//! still to come, the page stopped 4 to 37 px from where it started, on a match 2512 px
//! down, with the counter reading "1 of 1" (TDD 11.10).
//!
//! So until the refill has settled, a navigation is carried by the progressive restore
//! (`super::scroll`), the same writer that is already holding the reader's place across the
//! refill: it writes the position without animating, again after every step, and stands
//! down when the reader scrolls. It takes over from that restore rather than running beside
//! it (GTK4Rs/AP-172).

use super::lineanchor::LineAnchor;
use super::scroll::{restore_textview_scroll_to_line_progressive, Until, Within};
use crate::codeview::{CodePreviewView, OUTLINE_TARGET_MARK};
use crate::saferizer::qdata_key::QdataKey;
use gtk::prelude::*;
use gtk::{ScrolledWindow, TextView};

/// The refill a view is still laying out, `None` once it has settled. The number tells one
/// refill from the next, so an earlier one settling does not end a later one's wait.
const SETTLING: QdataKey<Option<u64>> = QdataKey::new("scrib-refill-settling");

/// The refills a view has had.
const REFILLS: QdataKey<u64> = QdataKey::new("scrib-refill-count");

/// The table cell the newest navigation here went to, with the place it was issued for, so
/// that a resize re-issuing it aims at the cell's row again and not at the table's top.
const CELL: QdataKey<Option<TargetCell>> = QdataKey::new("scrib-refill-target-cell");

#[derive(Clone)]
struct TargetCell {
    at: LineAnchor,
    table: gtk::TextChildAnchor,
    cell: gtk::glib::WeakRef<gtk::Label>,
}

/// Record that `view`'s buffer has just been emptied and refilled.
pub(super) fn refilled(view: &TextView) {
    let refill = REFILLS.get(view).unwrap_or(0).wrapping_add(1);
    REFILLS.set(view, refill);
    SETTLING.set(view, Some(refill));
    CELL.set(view, None);
    crate::farscroll::after_scroll_settles(view, move |view| {
        if SETTLING.get(view).flatten() == Some(refill) {
            SETTLING.set(view, None);
            CELL.set(view, None);
        }
    });
}

/// Whether `view` is still laying out a refill.
pub(super) fn is_settling(view: &TextView) -> bool {
    SETTLING.get(view).flatten().is_some()
}

/// What a restore re-issued for `at` puts at the top edge.
pub(super) fn within(view: &TextView, at: LineAnchor) -> Within {
    match CELL.get(view).flatten() {
        Some(target) if target.at == at => Within::CellRow {
            table: target.table,
            cell: target.cell,
        },
        _ => Within::Pixels(0),
    }
}

/// Take `view` to buffer `offset`, or to the row of `cell` in the table anchored there, if
/// it is still laying out a refill. `false`, having done nothing, if it is not.
pub(crate) fn land_while_refill_settles(
    view: &CodePreviewView,
    offset: i32,
    cell: Option<(&gtk::TextChildAnchor, &gtk::Label)>,
) -> bool {
    let pane = view.upcast_ref::<TextView>();
    if !is_settling(pane) {
        return false;
    }
    let Some(sw) = view.parent().and_downcast::<ScrolledWindow>() else {
        return false;
    };
    view.cancel_scheduled_scroll();
    crate::farscroll::stop_kinetic_glide(view);
    let buffer = view.buffer();
    let iter = buffer.iter_at_offset(offset);
    // A scroll GTK still has parked is aimed at this mark: aim it here too.
    crate::codeview::move_or_create_mark(&buffer, OUTLINE_TARGET_MARK, &iter);
    // The page's first row takes the empty space above it along, as in the view's own scroll.
    let above = match cell {
        None => view.space_above_page(&iter),
        Some(_) => None,
    };
    let at = match above {
        Some(_) => LineAnchor::line_start(0),
        None => LineAnchor::at(&iter),
    };
    CELL.set(
        pane,
        cell.map(|(table, cell)| TargetCell {
            at,
            table: table.clone(),
            cell: cell.downgrade(),
        }),
    );
    let into = match above {
        Some(above) => Within::Pixels(-above),
        None => within(pane, at),
    };
    restore_textview_scroll_to_line_progressive(&sw, pane, at, into, Until::Settled);
    true
}

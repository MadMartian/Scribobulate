//! Scroll so that the place "Focus Here" goes to is in the middle of its pane, and in
//! view in the other pane of Side by Side as well (TDD 9.41).
//!
//! The target pane leads the split sync; `focussolve` picks its scroll value against the
//! sync's own mapping (`scrollsync::follower_value_at`), so the next sync pass agrees
//! with it. When no value shows the place in both, it is centred in the target alone.
//!
//! A pane not yet laid out, or still measuring a new render, is first brought to the
//! place by its `panescroll` route. Either way the place is solved again once the line
//! heights are in, unless the reader has moved on.
//!
//! Builds line displays (`splitplace::row_y`, `iter_location`), so never call it from a
//! snapshot or a `size_allocate` (GTK4Rs/AP-22).

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{glib, ApplicationWindow};

use super::panescroll;
use super::{scrollsync, splitplace};
use crate::codeview::CodePreviewView;
use crate::farscroll::ReaderPlace;
use crate::focussolve::{self, Leader, Window};
use crate::saferizer::viewport::{has_viewport, ViewportTopIter};
use crate::winstate::{state, ScrollDriver, TabState, ViewMode};

/// Tries for a pane that is still not ready once its heights are reported in.
const RETRIES: u8 = 3;

/// The place, in one pane.
#[derive(Clone)]
pub(super) enum Spot {
    /// A character of the pane's buffer.
    Text(i32),
    /// A table cell of the preview, by the table's character and the cell's label.
    Cell {
        anchor: i32,
        label: glib::WeakRef<gtk::Label>,
    },
}

/// The pane a command goes to, the place there, and the place in the other pane.
pub(super) struct Target {
    pub(super) pane: ScrollDriver,
    pub(super) spot: Spot,
    /// Used in Side by Side only.
    pub(super) other: Spot,
}

/// What a solve still to run was asked for: it is dropped once any of this has changed.
struct Pending {
    target: Target,
    tab: crate::winstate::TabId,
    mode: ViewMode,
    text_generation: u64,
    mark: u64,
    reader: ReaderPlace,
    /// Nothing has brought the editor to the place yet: `approach` was not safe to run.
    unplaced: bool,
}

impl Pending {
    fn still_wanted(&self, window: &ApplicationWindow) -> Option<Rc<TabState>> {
        let st = state(window)?;
        let view = pane_view(&st, self.target.pane)?;
        (st.id == self.tab
            && st.view_mode.get() == self.mode
            && st.text_generation.get() == self.text_generation
            && st.scroll.focusing.get() == Some(self.mark)
            && st.scroll.driver.get() == self.target.pane
            && self.reader.still_holds(&view))
        .then_some(st)
    }
}

/// Bring the place to the middle of `target.pane`, which leads the split sync, keeping it
/// in view in the other pane where that can be done. `approach` is the pane's
/// `panescroll` route to the place, for a pane whose layout cannot be read yet.
pub(super) fn place(
    window: &ApplicationWindow,
    st: &Rc<TabState>,
    target: Target,
    approach: impl FnOnce(),
) {
    panescroll::lead(st, target.pane);
    // An editor the command has only just shown has no page yet, and a scroll issued on
    // it then can leave it with none for good: it is left for the solve below to place.
    let just_shown = target.pane == ScrollDriver::Editor
        && pane_view(st, target.pane).is_some_and(|view| !has_page(&view));
    let solved = solve(window, st, &target);
    if !solved && !just_shown {
        approach();
    }
    let Some(view) = pane_view(st, target.pane) else {
        return;
    };
    let mark = scrollsync::next_generation(st);
    st.scroll.focusing.set(Some(mark));
    let pending = Pending {
        tab: st.id,
        mode: st.view_mode.get(),
        text_generation: st.text_generation.get(),
        mark,
        reader: ReaderPlace::of(&view),
        unplaced: !solved && just_shown,
        target,
    };
    solve_when_measured(window, Rc::new(pending), view, RETRIES);
}

/// Solve again once both panes have their line heights and the leading one is at rest.
fn solve_when_measured(
    window: &ApplicationWindow,
    pending: Rc<Pending>,
    leader: gtk::TextView,
    tries: u8,
) {
    let window = window.downgrade();
    let other = match pending.target.pane {
        ScrollDriver::Editor => ScrollDriver::Preview,
        ScrollDriver::Preview => ScrollDriver::Editor,
    };
    let at_rest = move |leader: &gtk::TextView| {
        crate::farscroll::after_scroll_settles(leader, move |leader| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let Some(st) = pending.still_wanted(&window) else {
                return;
            };
            if solve(&window, &st, &pending.target) {
                return;
            }
            if tries > 0 {
                solve_when_measured(&window, pending, leader.clone(), tries - 1);
            } else if pending.unplaced && has_page(leader) {
                // The caret is at the place, and the editor can be scrolled by now.
                let caret = st.editor_buf.get_insert();
                panescroll::editor_to_mark(&st, &caret, panescroll::Placement::MIDDLE);
            }
        });
    };
    let follower = leader
        .root()
        .and_downcast::<ApplicationWindow>()
        .and_then(|window| state(&window))
        .filter(|st| st.view_mode.get() == ViewMode::Split)
        .and_then(|st| pane_view(&st, other));
    crate::farscroll::after_line_heights_validated(&leader, move |leader| match follower {
        Some(follower) => {
            let leader = leader.downgrade();
            crate::farscroll::after_line_heights_validated(&follower, move |_| {
                if let Some(leader) = leader.upgrade() {
                    at_rest(&leader);
                }
            });
        }
        None => at_rest(leader),
    });
}

fn pane_view(st: &TabState, pane: ScrollDriver) -> Option<gtk::TextView> {
    match pane {
        ScrollDriver::Editor => Some(st.editor.clone().upcast()),
        ScrollDriver::Preview => st.split.preview_scroller()?.child().and_downcast(),
    }
}

fn has_page(view: &gtk::TextView) -> bool {
    view.vadjustment().is_some_and(|adj| adj.page_size() > 0.0)
}

/// Whether `view`'s layout says where things are.
fn is_readable(view: &gtk::TextView) -> bool {
    // Both: a pane just shown has its height before its adjustment has a page.
    view.is_mapped()
        && has_viewport(view)
        && has_page(view)
        && !crate::preview::is_place_being_measured(view)
        && crate::preview::far_restore_in_flight(view).is_none()
        && !crate::preview::is_settling(view)
}

/// The buffer y and height of the row `spot` is on, `None` while GTK has not measured it.
fn row_of(view: &gtk::TextView, spot: &Spot) -> Option<(i32, i32)> {
    let buffer = view.buffer();
    match spot {
        Spot::Text(offset) => {
            let iter = buffer.iter_at_offset(*offset);
            let (line_y, height) = view.line_yrange(&iter);
            (height > 0).then(|| {
                let y = splitplace::row_y(view, &iter, line_y);
                (y, view.iter_location(&iter).height())
            })
        }
        Spot::Cell { anchor, label } => {
            let table = buffer.iter_at_offset(*anchor).child_anchor()?;
            let label = label.upgrade()?;
            let (y, height) = crate::codeview::cell_row_y_h(view, &buffer, &table, &label);
            (height > 0.0).then_some((y as i32, height as i32))
        }
    }
}

/// Scroll the leading pane to the solved place. `false`, having moved nothing, while a
/// layout it needs cannot be read.
fn solve(window: &ApplicationWindow, st: &TabState, target: &Target) -> bool {
    let Some(view) = pane_view(st, target.pane) else {
        return false;
    };
    let Some(adj) = view.vadjustment() else {
        return false;
    };
    if !is_readable(&view) {
        return false;
    }
    let Some((y, row)) = row_of(&view, &target.spot) else {
        return false;
    };
    let page = adj.page_size();
    let leader = Leader {
        view: Window {
            page,
            row: f64::from(row),
        },
        at_top: ViewportTopIter::value_for_top_y(&view, y),
        lower: adj.lower(),
        max: (adj.upper() - page).max(adj.lower()),
    };
    let value = if st.view_mode.get() == ViewMode::Split {
        let other = match target.pane {
            ScrollDriver::Editor => ScrollDriver::Preview,
            ScrollDriver::Preview => ScrollDriver::Editor,
        };
        let Some(follower) = pane_view(st, other).filter(is_readable) else {
            return false;
        };
        let (Some((other_y, other_row)), Some(other_adj)) =
            (row_of(&follower, &target.other), follower.vadjustment())
        else {
            return false;
        };
        let value_at = |v: f64| {
            let top = ViewportTopIter::top_y_for_value(&view, v);
            scrollsync::follower_value_at(window, st, top)
        };
        if value_at(leader.at_top).is_none() {
            return false;
        }
        let follower_at = |v: f64| {
            value_at(v).map_or(f64::INFINITY, |to| {
                f64::from(other_y - ViewportTopIter::top_y_for_value(&follower, to))
            })
        };
        let shape = Window {
            page: other_adj.page_size(),
            row: f64::from(other_row),
        };
        focussolve::in_both(leader, shape, follower_at).unwrap_or_else(|| leader.centred())
    } else {
        leader.centred()
    };

    crate::farscroll::stop_kinetic_glide(&view);
    if let Some(preview) = view.downcast_ref::<CodePreviewView>() {
        // A scroll still pending would take the page back to its own target.
        preview.cancel_scheduled_scroll();
        let top = ViewportTopIter::top_y_for_value(&view, value);
        preview.adopt_programmatic_target(crate::preview::lineanchor::anchor_at_y(&view, top));
    }
    crate::saferizer::scrollpos::jump(&adj, value);
    show_across(&view, &target.spot);
    scrollsync::sync_now(window);
    true
}

/// Bring a place in unwrapped text into view sideways too.
fn show_across(view: &gtk::TextView, spot: &Spot) {
    let (Spot::Text(offset), Some(adj)) = (spot, view.hadjustment()) else {
        return;
    };
    let at = view.iter_location(&view.buffer().iter_at_offset(*offset));
    let page = view.visible_rect();
    if at.x() < page.x() || at.x() + at.width() > page.x() + page.width() {
        let by = f64::from(at.x() - page.x() - page.width() / 2);
        let max = (adj.upper() - adj.page_size()).max(adj.lower());
        crate::saferizer::scrollpos::jump(&adj, (adj.value() + by).clamp(adj.lower(), max));
    }
}

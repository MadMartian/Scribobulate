//! The reader's keys, and an early wheel, while a reload puts their place back.
//!
//! GTK takes seconds to measure a long document, and until it has, only the restore keeps
//! the page on its line. GTK tries to: when a line above the page gets its height, it moves
//! the page down by it. But it clamps that to the range from before the line grew, so the
//! page falls back (MEASURED on GTK 4.6.9 and 4.22.5: one Down key in a document of 600
//! sections, and the page was 55000 px further up; `changed_handler` in `gtktextview.c`).
//! So input that moves the page must not end the restore. It moves the place the restore
//! holds, for the wheel in [`super::scroll::take_over_by_scroll`] and for the keys here.
//!
//! Input can also come before the new page has been laid out for the first time, because
//! the app was busy building it. Keys then wait until the place is on screen, for GTK works
//! out where they lead from what is there. In Preview the page is a new widget, which a
//! wheel does not reach at first; its holder hears it instead.

use super::lineanchor::LineAnchor;
use super::scroll::{self, Stage};
use crate::codeview::CodePreviewView;
use crate::saferizer::qdata_key::QdataKey;
use crate::saferizer::viewport::ViewportTopIter;
use gtk::prelude::*;
use gtk::{glib, MovementStep, ScrolledWindow, TextView};
use std::cell::Cell;
use std::rc::Rc;

/// The movement keys pressed before the restored place was first on screen, or before the
/// text they move over was measured.
const WAITING: QdataKey<Vec<(MovementStep, i32, bool)>> = QdataKey::new("scrib-keys-waiting");

/// A page that another pane put where it is, for as long as GTK measures it.
#[derive(Clone, Copy)]
struct Followed {
    /// Which refill of the page this is for.
    render: u64,
    /// The line it is being put on, until it has been.
    coming: Option<i32>,
}

const FOLLOWED: QdataKey<Followed> = QdataKey::new("scrib-followed-place");

/// `view`, just refilled, is being put on `line` by the pane it follows. Nothing holds it
/// there but that pane, so a reader who scrolls `view` itself before it is measured needs
/// the place restored from then on ([`hold_followed_place`]).
pub(crate) fn note_followed_place(view: &CodePreviewView, line: i32) {
    let render = crate::farscroll::render_generation(&view.buffer());
    let coming = Some(line);
    FOLLOWED.set(view, Followed { render, coming });
    crate::farscroll::after_line_heights_validated(view.upcast_ref(), move |view| {
        if FOLLOWED.get(view).is_some_and(|f| f.render == render) {
            FOLLOWED.steal(view);
        }
    });
}

/// The place [`note_followed_place`] named is on screen.
pub(crate) fn note_followed_place_shown(view: &TextView) {
    if let Some(followed) = FOLLOWED.get(view) {
        let coming = None;
        FOLLOWED.set(view, Followed { coming, ..followed });
    }
}

/// The reader is about to scroll `view`: if it was following another pane and is still
/// being measured, restore the place it shows from here on.
pub(crate) fn hold_followed_place(view: &TextView) {
    let Some(followed) = FOLLOWED.steal(view) else {
        return;
    };
    let scroller = view.ancestor(ScrolledWindow::static_type());
    let Some(sw) = scroller.and_downcast::<ScrolledWindow>() else {
        return;
    };
    if followed.render != crate::farscroll::render_generation(&view.buffer()) {
        return;
    }
    match followed.coming {
        Some(line) => scroll::restore_textview_scroll_to_line_progressive(
            &sw,
            view,
            LineAnchor::line_start(line),
            scroll::Within::Pixels(0),
            scroll::Until::Settled,
        ),
        None => scroll::hold_shown_place(&sw, view, view.visible_rect().y()),
    }
}

/// Keep the reader's movement keys and the restore of their place on `view` from undoing
/// each other. Wire it once, when the view is built and before any other `move-cursor`
/// handler: a key that has to wait must reach none of them.
pub(crate) fn wire_keys_during_restore(view: &impl IsA<TextView>) {
    let view = view.upcast_ref::<TextView>();
    // Where the page's top edge goes, in buffer coordinates, for the key GTK is handling.
    let aim: Rc<Cell<Option<f64>>> = Rc::default();
    let aim_before = Rc::clone(&aim);
    let caret_aim: Rc<Cell<Option<CaretAim>>> = Rc::default();
    let caret_aim_before = Rc::clone(&caret_aim);
    view.connect_move_cursor(move |view, step, count, extend| {
        aim_before.set(None);
        caret_aim_before.set(None);
        // Those go to a place of their own (`farscroll::wire_buffer_ends_scroll`).
        if step == MovementStep::BufferEnds {
            return;
        }
        hold_followed_place(view);
        hold_page_being_measured(view, step, count);
        match scroll::restore_stage(view) {
            // GTK keeps the caret's spot itself again.
            None => drop(LAST_CARET_AIM.steal(view)),
            Some(stage)
                if matches!(stage, Stage::Coming)
                    || scroll::measure_for_key(view, reach(view, step, count)) =>
            {
                let mut waiting = WAITING.steal(view).unwrap_or_default();
                waiting.push((step, count, extend));
                WAITING.set(view, waiting);
                view.stop_signal_emission_by_name("move-cursor");
            }
            Some(_) => {
                if step == MovementStep::Pages {
                    let by = distance(view, step, count);
                    caret_aim_before.set(CaretAim::of(view).map(|aim| aim.moved(by)));
                    forget_caret_height(view);
                }
                let edge = f64::from(view.visible_rect().y());
                aim_before.set(Some(edge + distance(view, step, count)));
            }
        }
    });
    view.connect_closure(
        "move-cursor",
        true,
        glib::closure_local!(
            move |view: TextView, _: MovementStep, _: i32, extend: bool| {
                if let Some(aim) = caret_aim.take() {
                    aim.put_caret(&view, extend);
                }
                if let Some(y) = aim.take() {
                    hold_page_at(&view, y);
                }
            }
        ),
    );
}

/// A page key or an arrow that scrolls a preview GTK is still measuring, with no restore
/// under way: hold the place it shows, so that the key is handled as one during a restore
/// is. Left to GTK it stops where the measured heights end, and the lines measured above
/// the page afterwards move it (TDD 7.15f).
fn hold_page_being_measured(view: &TextView, step: MovementStep, count: i32) {
    let scrolls = matches!(step, MovementStep::Pages | MovementStep::DisplayLines);
    // A shown caret moves by itself, and takes the page only as far as it must.
    if !scrolls || view.is_cursor_visible() || !view.is::<CodePreviewView>() {
        return;
    }
    if scroll::restore_stage(view).is_some()
        || !(crate::farscroll::is_rewrapping(view)
            || scroll::is_unmeasured_within(view, reach(view, step, count)))
    {
        return;
    }
    let Some(sw) = view
        .ancestor(ScrolledWindow::static_type())
        .and_downcast::<ScrolledWindow>()
    else {
        return;
    };
    scroll::hold_shown_place(&sw, view, view.visible_rect().y());
}

/// GTK starts a page key from the height in the document it left the caret at with the last
/// one. That has changed since, by every line above that has been measured, and the third
/// Page Down sent the caret 56000 px up. Setting the caret makes GTK look it up again.
fn forget_caret_height(view: &TextView) {
    let buffer = view.buffer();
    let caret = buffer.get_insert();
    buffer.move_mark(&caret, &buffer.iter_at_mark(&caret));
}

/// The spot in the text a page key takes the caret to: GTK keeps it from key to key, so
/// that rows of uneven height and short lines do not add up to another line or column.
/// [`forget_caret_height`] makes GTK forget it, so it is kept here.
#[derive(Clone, Copy)]
struct CaretAim {
    x: i32,
    y: i32,
}

/// The caret's offset after the last page key, and how far the spot was from the caret then.
const LAST_CARET_AIM: QdataKey<(i32, i32, i32)> = QdataKey::new("scrib-caret-aim");

impl CaretAim {
    /// Where the caret is, or the spot the last page key aimed at if it has not moved since.
    /// `None` in a page that shows no caret.
    fn of(view: &TextView) -> Option<Self> {
        if !view.is_cursor_visible() {
            return None;
        }
        let (offset, x, y) = caret_spot(view);
        let (dx, dy) = match LAST_CARET_AIM.get(view) {
            Some((at, dx, dy)) if at == offset => (dx, dy),
            _ => (0, 0),
        };
        Some(Self {
            x: x + dx,
            y: y + dy,
        })
    }

    /// In whole pixels at every key, as GTK counts, or the two part at the edge of a row.
    fn moved(self, by: f64) -> Self {
        Self {
            y: (f64::from(self.y) + by) as i32,
            ..self
        }
    }

    /// Put the caret here once GTK has moved it, which was from the middle of its row.
    fn put_caret(self, view: &TextView, extend: bool) {
        let buffer = view.buffer();
        let caret = buffer.iter_at_mark(&buffer.get_insert());
        // GTK went to an end of the document.
        if caret.is_start() || caret.is_end() {
            return;
        }
        let at = self.text_here(view);
        if at != caret {
            if extend {
                buffer.move_mark(&buffer.get_insert(), &at);
            } else {
                buffer.place_cursor(&at);
            }
        }
        let (offset, x, y) = caret_spot(view);
        LAST_CARET_AIM.set(view, (offset, self.x - x, self.y - y));
    }

    fn text_here(self, view: &TextView) -> gtk::TextIter {
        let y = self.y;
        let (line, _) = view.line_at_y(y);
        view.iter_at_location(self.x, y).unwrap_or_else(|| {
            // Beside the row's text: its end, or the start of an empty line.
            let left = view.iter_location(&line).x();
            let mut row = view.iter_at_location(left, y).unwrap_or(line);
            if !row.ends_line() {
                view.forward_display_line_end(&mut row);
            }
            row
        })
    }
}

/// The caret's offset, and the middle of its row at the caret, as GTK takes them.
fn caret_spot(view: &TextView) -> (i32, i32, i32) {
    let buffer = view.buffer();
    let caret = buffer.iter_at_mark(&buffer.get_insert());
    let (at, _) = view.cursor_locations(Some(&caret));
    (caret.offset(), at.x(), at.y() + at.height() / 2)
}

/// How far a key can take the page: the caret's next row may be out of view.
fn reach(view: &TextView, step: MovementStep, count: i32) -> f64 {
    let row = view.vadjustment().map_or(0.0, |adj| adj.step_increment());
    match step {
        MovementStep::DisplayLines => row * f64::from(count),
        _ => distance(view, step, count),
    }
}

/// How far a key scrolls the page by itself. Any other moves the caret, and the page only
/// as far as it takes to show that.
fn distance(view: &TextView, step: MovementStep, count: i32) -> f64 {
    let Some(adj) = view.vadjustment() else {
        return 0.0;
    };
    let one = match step {
        MovementStep::Pages => adj.page_increment(),
        MovementStep::DisplayLines if !view.is_cursor_visible() => adj.step_increment(),
        _ => 0.0,
    };
    one * f64::from(count)
}

/// Put the page with its top edge at `y`, or as near as shows the caret, and restore that
/// from here on.
fn hold_page_at(view: &TextView, y: f64) {
    let Some(sw) = view
        .ancestor(ScrolledWindow::static_type())
        .and_downcast::<ScrolledWindow>()
    else {
        return;
    };
    let adj = sw.vadjustment();
    let mut y = y;
    if view.is_cursor_visible() {
        let buffer = view.buffer();
        let caret = view.iter_location(&buffer.iter_at_mark(&buffer.get_insert()));
        y = y
            .min(f64::from(caret.y()))
            .max(f64::from(caret.y() + caret.height()) - adj.page_size());
    }
    let y = (y as i32).max(-view.top_margin());
    // Now, not at the next frame: a second key before that goes on from here.
    let max = (adj.upper() - adj.page_size()).max(0.0);
    let value = ViewportTopIter::value_for_top_y(view, y).clamp(0.0, max);
    scroll::hold_shown_place(&sw, view, y);
    crate::saferizer::scrollpos::jump(&adj, value);
}

/// Press the keys that were waiting for the place, or the text around it. After the frame that
/// shows it: a key makes GTK lay text out, which must not happen inside a layout.
pub(super) fn press_waiting_keys(view: &TextView) {
    let Some(waiting) = WAITING.steal(view) else {
        return;
    };
    let view = view.downgrade();
    let mut waiting = Some(waiting);
    glib::idle_add_local_full(glib::Priority::HIGH, move || {
        if let Some(view) = view.upgrade() {
            for (step, count, extend) in waiting.take().into_iter().flatten() {
                view.emit_by_name::<()>("move-cursor", &[&step, &count, &extend]);
            }
        }
        glib::ControlFlow::Break
    });
}

/// Hand a wheel turned over `holder` on to the page in it, which `page` finds, where GTK
/// does not.
///
/// It does not while a new page has no size, nor for the first notch after that: until GTK
/// looks again at what is under the pointer, it takes that to be the holder, which had the
/// page before (MEASURED on GTK 4.6.9: 1 to 3 of 20 notches around a reload). Those are the
/// events whose target the holder itself is.
pub(crate) fn wire_wheel_beside_page(
    holder: &gtk::Box,
    page: impl Fn() -> Option<ScrolledWindow> + 'static,
) {
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    wheel.set_propagation_phase(gtk::PropagationPhase::Target);
    let around = holder.downgrade();
    wheel.connect_scroll(move |wheel, _, dy| {
        let (Some(sw), Some(holder)) = (page(), around.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        let page_size = f64::from(holder.height());
        let asked = crate::window::wheelcoalesce::distance_asked(page_size, wheel, dy);
        let view = sw.child().and_downcast::<CodePreviewView>();
        let (Some(view), Some(asked)) = (view, asked) else {
            return glib::Propagation::Proceed;
        };
        if sw.height() == 0 {
            scroll::add_to_place(&sw, &view, asked);
        } else {
            view.note_hand_scroll(scroll::HandScroll::Wheel(Some(asked)));
            let adj = sw.vadjustment();
            let max = (adj.upper() - adj.page_size()).max(0.0);
            crate::saferizer::scrollpos::jump(&adj, (adj.value() + asked).clamp(0.0, max));
        }
        glib::Propagation::Stop
    });
    holder.add_controller(wheel);
}

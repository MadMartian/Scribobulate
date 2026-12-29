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
use std::time::{Duration, Instant};

/// The movement keys pressed before the restored place was first on screen, or before the
/// text they move over was measured.
const WAITING: QdataKey<Vec<(MovementStep, i32, bool)>> = QdataKey::new("scrib-keys-waiting");

/// Where the scroll that a key started leads, while it may still be on its way there.
#[derive(Clone)]
struct Travel {
    from: f64,
    to: f64,
    /// It was Ctrl+End, whose end is not known until the whole page is measured.
    to_the_end: bool,
    /// It was Ctrl+Home. GTK moves the page under that scroll as it measures, so where
    /// the page is says nothing about whether the scroll is over.
    to_the_start: bool,
    /// Whether GTK has measured the page since a Ctrl+Home or Ctrl+End; true for any
    /// other key.
    measured: Rc<Cell<bool>>,
    /// The frame and the moment the key was pressed.
    frame: i64,
    at: Instant,
    reader: crate::farscroll::ReaderPlace,
}

const TRAVEL: QdataKey<Travel> = QdataKey::new("scrib-key-travel");

/// Longer than GTK's scroll animation (200 ms), with room for a late frame.
const TRAVEL_TIME: Duration = Duration::from_millis(500);

impl Travel {
    /// Whether the scroll may still be running, or not have started. One asked for on a
    /// page GTK is still measuring is neither timed nor overtaken by the clock.
    fn fresh(&self, view: &TextView) -> bool {
        !self.measured.get() || frame(view) == self.frame || self.at.elapsed() < TRAVEL_TIME
    }
}

/// Keys pressed on the heels of Ctrl+Home or Ctrl+End, kept until GTK has measured the
/// page, and where the reader was.
type KeysForTheEnd = (
    crate::farscroll::ReaderPlace,
    Vec<(MovementStep, i32, bool)>,
);

const FOR_THE_END: QdataKey<KeysForTheEnd> = QdataKey::new("scrib-keys-for-the-end");

fn is_vertical(step: MovementStep) -> bool {
    matches!(
        step,
        MovementStep::Pages | MovementStep::DisplayLines | MovementStep::Paragraphs
    )
}

/// Whether a key has to wait for Ctrl+Home or Ctrl+End before it. A page measured for
/// another layout puts the end too high (a fifth too high just after a zoom), and a scroll
/// started while GTK measures is cut short where the page then stands (MEASURED on GTK
/// 4.6.9: a Page Down 100 ms after Ctrl+Home ended 7 px below the top). The key is pressed
/// again, from the end it counts from, once GTK has measured.
fn wait_for_the_end_key(view: &TextView, step: MovementStep, count: i32, extend: bool) -> bool {
    if !is_vertical(step) || view.is_cursor_visible() {
        return false;
    }
    if let Some((reader, mut keys)) = FOR_THE_END.steal(view) {
        if reader.still_holds(view) {
            keys.push((step, count, extend));
            FOR_THE_END.set(view, (reader, keys));
            return true;
        }
    }
    let Some(travel) = TRAVEL.get(view) else {
        return false;
    };
    // The top is known without measuring, so a later key needs no wait for it.
    let waits = if travel.to_the_end {
        travel.fresh(view)
    } else {
        travel.to_the_start && !travel.measured.get()
    };
    if !waits || !travel.reader.still_holds(view) {
        return false;
    }
    FOR_THE_END.set(view, (travel.reader, vec![(step, count, extend)]));
    let to_the_end = travel.to_the_end;
    crate::farscroll::after_line_heights_validated(view, move |view| {
        let Some((reader, keys)) = FOR_THE_END.steal(view) else {
            return;
        };
        let Some(adj) = view.vadjustment().filter(|_| reader.still_holds(view)) else {
            return;
        };
        TRAVEL.steal(view);
        let end = (adj.upper() - adj.page_size()).max(adj.lower());
        let to = if to_the_end { end } else { adj.lower() };
        crate::saferizer::scrollpos::jump(&adj, to);
        for (step, count, extend) in keys {
            view.emit_by_name::<()>("move-cursor", &[&step, &count, &extend]);
        }
    });
    true
}

/// Whether a scroll from `from` to `to` is still under way with the page at `value`. One
/// that no frame has been drawn for has not started, however long ago it was asked for.
fn still_travelling(from: f64, to: f64, value: f64, no_frame_since: bool, age: Duration) -> bool {
    let between = (from.min(to)..=from.max(to)).contains(&value);
    between && value != to && (no_frame_since || age < TRAVEL_TIME)
}

/// GTK scrolls a page that shows no caret from where it is at the moment of the key, and
/// gets there over several frames. So a key pressed on the way would count from somewhere
/// in between: Page Down right after Ctrl+Home ended a page below the place the reader had
/// left (TDD 7.15f). Put the page where the last key leads first.
fn arrive_before_key(view: &TextView, step: MovementStep) {
    if !is_vertical(step) || view.is_cursor_visible() {
        return;
    }
    let (Some(travel), Some(adj)) = (TRAVEL.steal(view), view.vadjustment()) else {
        return;
    };
    let no_frame_since = frame(view) == travel.frame;
    let age = travel.at.elapsed();
    let under_way = if travel.to_the_start {
        travel.fresh(view) && adj.value() != travel.to
    } else {
        still_travelling(travel.from, travel.to, adj.value(), no_frame_since, age)
    };
    if under_way && travel.reader.still_holds(view) {
        crate::saferizer::scrollpos::jump(&adj, travel.to);
    }
}

fn frame(view: &TextView) -> i64 {
    view.frame_clock().map_or(0, |clock| clock.frame_counter())
}

/// Remember where `step` is about to scroll a page that shows no caret.
fn note_travel(view: &TextView, step: MovementStep, count: i32) {
    let Some(adj) = view.vadjustment().filter(|_| !view.is_cursor_visible()) else {
        return;
    };
    let from = adj.value();
    let end = (adj.upper() - adj.page_size()).max(adj.lower());
    let to = match step {
        MovementStep::BufferEnds if count > 0 => end,
        MovementStep::BufferEnds => adj.lower(),
        _ => {
            let by = distance(view, step, count);
            if by == 0.0 {
                return;
            }
            (from + by).clamp(adj.lower(), end)
        }
    };
    let measured = Rc::new(Cell::new(step != MovementStep::BufferEnds));
    if !measured.get() {
        let measured = Rc::clone(&measured);
        crate::farscroll::after_line_heights_validated(view, move |_| measured.set(true));
    }
    let travel = Travel {
        from,
        to,
        to_the_end: step == MovementStep::BufferEnds && count > 0,
        to_the_start: step == MovementStep::BufferEnds && count < 0,
        measured,
        frame: frame(view),
        at: Instant::now(),
        reader: crate::farscroll::ReaderPlace::of(view),
    };
    TRAVEL.set(view, travel);
}

/// The reader has scrolled by hand: no key's scroll leads anywhere now.
pub(super) fn forget_key_travel(view: &TextView) {
    TRAVEL.steal(view);
    FOR_THE_END.steal(view);
}

/// Ctrl+Home or Ctrl+End on a page that shows no caret: the reader has named another
/// place, so no restore of the old one, and no key waiting on it, has a say any more. With
/// a caret its own move says so.
fn leave_the_place(view: &TextView) {
    // The same key pressed again once the page is measured is not the reader's.
    if crate::farscroll::is_reissuing_buffer_ends() {
        return;
    }
    forget_key_travel(view);
    if view.is_cursor_visible() {
        return;
    }
    FOLLOWED.steal(view);
    WAITING.steal(view);
    if scroll::restore_stage(view).is_some() {
        scroll::abandon_far_restore(view);
    }
}

/// A page that another pane put where it is, for as long as GTK measures it.
#[derive(Clone, Copy)]
struct Followed {
    /// Which refill of the page this is for.
    render: u64,
    /// The place it is being put on, until it has been.
    coming: Option<(LineAnchor, i32)>,
}

const FOLLOWED: QdataKey<Followed> = QdataKey::new("scrib-followed-place");

/// `view`, just refilled, is being put `below` pixels under the row of `at` by the pane it
/// follows. Nothing holds it
/// there but that pane, so a reader who scrolls `view` itself before it is measured needs
/// the place restored from then on ([`hold_followed_place`]).
pub(crate) fn note_followed_place(view: &CodePreviewView, at: LineAnchor, below: i32) {
    let render = crate::farscroll::render_generation(&view.buffer());
    let coming = Some((at, below));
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
        Some((at, below)) => {
            // As pixels down its line: only a restore that knows them adds the reader's
            // scroll to the place.
            // Safe right after a refill, as the buffer is the same one (GTK4Rs/AP-258;
            // `window::splitplace::row_y`).
            let start = LineAnchor::line_start(at.line());
            let row = |at: LineAnchor| view.iter_location(&at.iter_in(&view.buffer())).y();
            let into = row(at) - row(start) + below;
            scroll::restore_textview_scroll_to_line_progressive(
                &sw,
                view,
                if into == 0 { start } else { at },
                scroll::Within::Pixels(into),
                scroll::Until::Settled,
            )
        }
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
            leave_the_place(view);
            note_travel(view, step, count);
            return;
        }
        if wait_for_the_end_key(view, step, count, extend) {
            view.stop_signal_emission_by_name("move-cursor");
            return;
        }
        arrive_before_key(view, step);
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
        // A key held back above has not scrolled; it is noted when it is pressed again.
        if scroll::restore_stage(view).is_none() {
            note_travel(view, step, count);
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

#[cfg(test)]
mod travel_tests {
    use super::{still_travelling, TRAVEL_TIME};
    use std::time::Duration;

    #[test]
    fn a_scroll_is_under_way_only_between_its_two_ends() {
        let soon = Duration::from_millis(10);
        assert!(still_travelling(900.0, 0.0, 900.0, true, soon));
        assert!(still_travelling(900.0, 0.0, 400.0, false, soon));
        assert!(!still_travelling(900.0, 0.0, 0.0, false, soon));
        assert!(!still_travelling(900.0, 0.0, 901.0, false, soon));
    }

    #[test]
    fn an_old_scroll_is_over_unless_no_frame_has_been_drawn_for_it() {
        assert!(!still_travelling(900.0, 0.0, 400.0, false, TRAVEL_TIME));
        assert!(still_travelling(900.0, 0.0, 900.0, true, TRAVEL_TIME));
    }
}

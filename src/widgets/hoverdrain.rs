//! The one wait between a popover closing and its surface being released (unrealized or
//! unparented): the app's releases and the suite's drains all go through it.

use gtk::glib;
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// How long [`after_hover_drain`] waits once the display's events are handled. It is
/// measured against GTK's tooltip hover delay (`HOVER_TIMEOUT`, 500 ms in gtktooltip.c at
/// 4.6.9), plus slack.
pub(crate) const TOOLTIP_HOVER_DRAIN: Duration = Duration::from_millis(600);

/// A wait started by [`after_hover_drain`]. Dropping it leaves the wait running.
// Only the macOS popover release, and the suite, ever stop one.
#[cfg_attr(
    not(any(target_os = "macos", all(test, feature = "gtk-integration-tests"))),
    allow(dead_code)
)]
pub(crate) struct HoverDrain(pub(crate) Rc<Cell<Option<glib::SourceId>>>);

impl HoverDrain {
    /// Stop the wait, so that its work never runs. Nothing to do once it has run.
    #[cfg(any(target_os = "macos", all(test, feature = "gtk-integration-tests")))]
    pub(crate) fn cancel(&self) {
        // The slot holds only a source that has not fired: each stage replaces the id
        // of the one before it, and the last empties the slot (GTK4Rs/AP-353).
        if let Some(id) = self.0.take() {
            id.remove();
        }
    }
}

/// Run `then` once a popover closed just before this call may be released: after
/// [`TOOLTIP_HOVER_DRAIN`], counted from when the events the display sent for the close
/// have been handled. Every release of a popover's surface waits through this.
///
/// **Not counted from the close.** GTK arms the tooltip timeout when it HANDLES the
/// popover's enter, which on a busy loop is long after the display sent it, so a delay
/// counted from the close can end first. It also loses the popover's leave: GDK drops
/// what is still queued for a destroyed surface, and the leave is what disarms the
/// timeout and moves the window's pointer focus off the popover.
///
/// The first idle runs with the popover unmapped, and its round trip fetches everything
/// the display sent up to then. The second runs below the priority of GDK's event
/// source, so only when none of that is left. Nothing here nests a main loop.
pub(crate) fn after_hover_drain(
    display: &gtk::gdk::Display,
    then: impl FnOnce() + 'static,
) -> HoverDrain {
    let pending = Rc::new(Cell::new(None));
    let slot = Rc::clone(&pending);
    let display = display.clone();
    let first = glib::idle_add_local_once(move || {
        display.sync();
        let next = Rc::clone(&slot);
        let second = glib::idle_add_local_once(move || {
            let done = Rc::clone(&next);
            let last = glib::timeout_add_local_once(TOOLTIP_HOVER_DRAIN, move || {
                done.set(None);
                then();
            });
            next.set(Some(last));
        });
        slot.set(Some(second));
    });
    pending.set(Some(first));
    HoverDrain(pending)
}

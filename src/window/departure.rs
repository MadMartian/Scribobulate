//! Leaving to be updated: every question about unsaved work is asked before any window
//! closes, so that a refusal leaves everything as it was (TDD 32.15).
//!
//! An ordinary quit closes the windows with nothing unsaved at once, and a Cancel in
//! another cannot bring those back. A [`Departure`] therefore has two parts. First it asks
//! about each window in turn and closes none, holding every Discard so that all of them can
//! be taken back. Then it quits, by the one route there is (`quit_all_windows`), which finds
//! nothing left to ask, unless a document was edited in between.
//!
//! It is driven by [`Departure::poll`], because what it has to wait for, a prompt or a quit
//! that is already up, tells nobody when it ends.

use super::save::{ask_before_leaving, CloseSweep};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Asking; no window has closed.
    Asking,
    /// Every question is answered and the quit has begun.
    Leaving,
    CalledOff,
    /// The application has ended.
    Done,
}

struct Inner {
    phase: Cell<Phase>,
    /// The system began closing the application while this was under way.
    system_closing: Cell<bool>,
    /// The closes that are part of this, each with the discards it holds.
    sweeps: RefCell<Vec<Rc<CloseSweep>>>,
}

thread_local! {
    /// The one under way, for the closes it causes to find.
    static UNDERWAY: RefCell<std::rc::Weak<Inner>> = const { RefCell::new(std::rc::Weak::new()) };
}

fn underway() -> Option<Rc<Inner>> {
    UNDERWAY.with_borrow(std::rc::Weak::upgrade)
}

/// The system is ending the application, so that it does not end for an update: no
/// installer is to start on a machine shutting down. Not for a sign-out that is only
/// announced, which may be called off.
pub(super) fn system_is_closing() {
    if let Some(inner) = underway() {
        inner.system_closing.set(true);
    }
}

fn ended_by_departure(phase: Phase, system_closing: bool) -> bool {
    phase == Phase::Leaving && !system_closing
}

/// Whether a [`Departure`] is still asking, which an ordinary quit must not disturb.
pub(super) fn is_asking() -> bool {
    underway().is_some_and(|inner| inner.phase.get() == Phase::Asking)
}

/// Whether a window that closes now does so for a [`Departure`].
pub(super) fn is_leaving() -> bool {
    underway().is_some_and(|inner| inner.phase.get() == Phase::Leaving)
}

/// Make `sweep`, begun by a window closing, part of the departure whose quit closes it.
pub(super) fn join(sweep: &Rc<CloseSweep>) {
    if let Some(inner) = underway().filter(|_| is_leaving()) {
        inner.sweeps.borrow_mut().push(Rc::clone(sweep));
    }
}

/// `sweep` was called off, and with it the departure it is part of, if any.
pub(super) fn sweep_called_off(sweep: &CloseSweep) {
    let Some(inner) = underway() else { return };
    let is_part = inner
        .sweeps
        .borrow()
        .iter()
        .any(|part| std::ptr::eq(Rc::as_ptr(part), sweep));
    if is_part {
        inner.call_off();
    }
}

impl Inner {
    fn call_off(&self) {
        if !matches!(self.phase.get(), Phase::Asking | Phase::Leaving) {
            return;
        }
        if self.phase.replace(Phase::CalledOff) == Phase::Leaving {
            // The quit it began is over, also where it had asked nothing.
            crate::session::thaw();
        }
        for sweep in self.sweeps.take() {
            sweep.call_off();
        }
    }
}

/// Dropping one that has not [left](Self::has_left) calls it off: the prompt up is taken
/// down, and what the reader chose to discard is unsaved work again.
pub(crate) struct Departure(Rc<Inner>);

impl Departure {
    pub(crate) fn new() -> Self {
        let inner = Rc::new(Inner {
            phase: Cell::new(Phase::Asking),
            system_closing: Cell::new(false),
            sweeps: RefCell::default(),
        });
        UNDERWAY.set(Rc::downgrade(&inner));
        Self(inner)
    }

    /// Go on as far as possible. `false` once it is called off, for good.
    pub(crate) fn poll(&self, app: &gtk::Application) -> bool {
        match self.0.phase.get() {
            // Another close or quit is asking, or this one's own question is up.
            Phase::Asking if crate::session::is_frozen() || is_a_window_asking(app) => {}
            Phase::Asking => match next_to_ask(app) {
                Some(window) => {
                    let sweep = ask_before_leaving(&window);
                    self.0.sweeps.borrow_mut().push(sweep);
                }
                // The quit would cancel it, and close its window only once it has stopped,
                // when this may long have been called off.
                None if is_exporting(app) => {}
                None => {
                    self.0.phase.set(Phase::Leaving);
                    super::quit_all_windows(app);
                }
            },
            // The quit is over and a window is still here: one opened since, whose
            // document nobody was asked about.
            Phase::Leaving
                if !crate::session::is_frozen() && document_windows(app).next().is_some() =>
            {
                log::info!("the application was not left: a window opened meanwhile");
                self.0.call_off();
            }
            Phase::Leaving | Phase::CalledOff | Phase::Done => {}
        }
        self.0.phase.get() != Phase::CalledOff
    }

    /// Asked once the application has ended: whether it ended by this.
    pub(crate) fn has_left(self) -> bool {
        // Nothing is left to be called off.
        ended_by_departure(
            self.0.phase.replace(Phase::Done),
            self.0.system_closing.get(),
        )
    }
}

impl Drop for Departure {
    fn drop(&mut self) {
        self.0.call_off();
    }
}

fn document_windows(app: &gtk::Application) -> impl Iterator<Item = ApplicationWindow> {
    app.windows()
        .into_iter()
        .filter_map(|window| window.downcast::<ApplicationWindow>().ok())
}

fn is_a_window_asking(app: &gtk::Application) -> bool {
    document_windows(app)
        .filter_map(|window| winstate::chrome(&window))
        .any(|chrome| chrome.asking_to_close.get())
}

fn is_exporting(app: &gtk::Application) -> bool {
    document_windows(app)
        .filter_map(|window| winstate::chrome(&window))
        .any(|chrome| chrome.export_op.borrow().is_some())
}

/// A window with a document nobody was asked about, looked up anew each time: documents
/// can be edited, and windows opened, between two questions.
fn next_to_ask(app: &gtk::Application) -> Option<ApplicationWindow> {
    document_windows(app).find(|window| {
        winstate::tabs_for_window(window)
            .iter()
            .any(|tab| tab.awaits_an_answer())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 22.21, 32.15: an update restart goes on only if it, and not the system, ended
    /// the application.
    #[test]
    fn only_a_departure_the_system_did_not_interrupt_ends_the_application() {
        assert!(ended_by_departure(Phase::Leaving, false));
        assert!(!ended_by_departure(Phase::Leaving, true));
        for phase in [Phase::Asking, Phase::CalledOff, Phase::Done] {
            assert!(!ended_by_departure(phase, false), "{phase:?}");
        }
    }
}

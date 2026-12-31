//! Closing for an update: every question about unsaved work is asked before any window
//! closes, so that a refusal leaves everything as it was (TDD 32.15).
//!
//! An ordinary quit closes the windows with nothing unsaved at once, and a Cancel in
//! another cannot bring those back. A [`Departure`] therefore asks about each window in turn
//! and closes none, holding every Discard so that all of them can be taken back. Every
//! session of the reader's is asked, and none closes until all have agreed; that end is the
//! caller's, and asks nothing more (`app::updateclose`).
//!
//! It is driven by [`Departure::poll`], because what it has to wait for, a prompt or a quit
//! that is already up, tells nobody when it ends.

use super::save::{ask_before_leaving, CloseSweep};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Asking; no window has closed.
    Asking,
    CalledOff,
    /// The application has ended.
    Done,
}

/// How far a [`Departure`] has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Departed {
    Asking,
    /// Nothing is left to ask.
    Answered,
    /// For good.
    CalledOff,
}

struct Inner {
    phase: Cell<Phase>,
    answered: Cell<bool>,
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

/// Whether `window` has text given up for a departure that can still be called off. One
/// given up for the reader's own close is not: that close goes on.
pub(super) fn holds_a_discard_of(window: &ApplicationWindow) -> bool {
    let (Some(inner), Some(chrome)) = (underway(), winstate::chrome(window)) else {
        return false;
    };
    let sweeps = inner.sweeps.borrow();
    inner.phase.get() == Phase::Asking
        && sweeps
            .iter()
            .any(|sweep| sweep.holds(&chrome.discarded_in_close))
}

impl Inner {
    fn call_off(&self) {
        if self.phase.get() != Phase::Asking {
            return;
        }
        self.phase.set(Phase::CalledOff);
        for sweep in self.sweeps.take() {
            sweep.call_off();
        }
    }
}

/// Dropping one before [`done`](Self::done) calls it off: the prompt up is taken down, and
/// what the reader chose to discard is unsaved work again.
pub(crate) struct Departure(Rc<Inner>);

impl Departure {
    pub(crate) fn new() -> Self {
        let inner = Rc::new(Inner {
            phase: Cell::new(Phase::Asking),
            answered: Cell::new(false),
            sweeps: RefCell::default(),
        });
        UNDERWAY.set(Rc::downgrade(&inner));
        Self(inner)
    }

    /// Go on as far as possible.
    pub(crate) fn poll(&self, app: &gtk::Application) -> Departed {
        match self.0.phase.get() {
            // What is edited now is not asked about again.
            Phase::Asking if self.0.answered.get() => {}
            // Another close or quit is asking, or this one's own question is up.
            Phase::Asking if crate::session::is_frozen() || is_a_window_asking(app) => {}
            Phase::Asking => match next_to_ask(app) {
                Some(window) => {
                    // The reader chose the update in another session's window, which would
                    // hide the question. First, so that the prompt takes the focus.
                    crate::platform::raise_for_second_launch(&window);
                    let sweep = ask_before_leaving(&window);
                    self.0.sweeps.borrow_mut().push(sweep);
                }
                // The quit would cancel it, and close its window only once it has stopped,
                // when this may long have been called off.
                None if is_exporting(app) => {}
                None => self.0.answered.set(true),
            },
            Phase::CalledOff | Phase::Done => {}
        }
        match self.0.phase.get() {
            Phase::Asking if self.0.answered.get() => Departed::Answered,
            Phase::Asking => Departed::Asking,
            Phase::Done => Departed::Answered,
            Phase::CalledOff => Departed::CalledOff,
        }
    }

    /// The application is ending: nothing is left to be called off.
    pub(crate) fn done(&self) {
        self.0.phase.set(Phase::Done);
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

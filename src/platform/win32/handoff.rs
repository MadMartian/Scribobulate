//! Joining the running instance on Windows, and what a launch does when it cannot
//! (TDD 8.1, 8.7).
//!
//! GLib registers the application by itself, and two of its failures reach nobody
//! (GLib 2.90.1, from source; both MEASURED on the `windows` seat):
//!
//! - **No session bus.** On Windows the bus is a helper process that ends about three
//!   seconds after its last client leaves. A launch landing in the instant it ends gets
//!   no connection, and GLib then carries on as a primary that nothing can reach, with no
//!   error: every later launch starts a process of its own.
//! - **A running instance that does not answer.** Registration gives up after 25 seconds
//!   and the launch ends with exit status 1, printing to a console nobody sees. The file
//!   it was given is never opened.
//!
//! So [`register`] does the registering first, from the `handle_local_options` vfunc:
//! after GLib has parsed the switches, and before its own attempt, which then finds the
//! work done. It retries a missing bus, and turns a hand-off that cannot be completed
//! into a process of this launch's own, as `--new-instance` is.
//!
//! **The 25 seconds are GLib's, and are kept.** An instance busy starting up is not
//! distinguishable from a frozen one until it answers, and giving up on it early would
//! put two processes on one session.

use std::time::Duration;

use gtk::gio::{self, prelude::*, ApplicationFlags, Cancellable};
use gtk::glib;

/// How often a launch tries again for a bus, and how long it waits before each: half a
/// second in all, spent only by a launch that failed to get one.
const RETRIES: u32 = 5;
const RETRY_WAIT: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Done,
    Retry,
    OwnProcess,
}

/// What follows an attempt made after `retries` earlier retries.
fn next_step(attempt: &Result<(), glib::Error>, retries: u32) -> Step {
    match attempt {
        Ok(()) => Step::Done,
        // Only a timeout says that somebody holds the name. It has been waited for in
        // full, so asking again would double the wait.
        Err(error) if error.matches(gio::IOErrorEnum::TimedOut) => Step::OwnProcess,
        // No session bus, or one that ended during the attempt.
        Err(_) if retries < RETRIES => Step::Retry,
        Err(_) => Step::OwnProcess,
    }
}

fn attempt(app: &gio::Application) -> Result<(), glib::Error> {
    // Asked for here because `g_application_register` reports a missing bus as success.
    // GLib shares one connection per process, so held until registration has taken it up,
    // this one costs a normal launch nothing.
    let bus = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE)?;
    // GLib ends the process when a session-bus connection closes. Not while a closed one
    // is still something to retry.
    bus.set_exit_on_close(false);
    app.register(Cancellable::NONE)?;
    bus.set_exit_on_close(true);
    Ok(())
}

/// Let go of a connection that closed. GLib hands the same one out for as long as anything
/// holds it, and its own notice of the closing does, queued on a main loop that is not
/// running yet; without this every retry got the dead connection back.
fn drop_closed_connection() {
    let context = glib::MainContext::default();
    while context.pending() {
        context.iteration(false);
    }
}

/// Register `app`, so that GLib's own attempt has nothing left to do. When it cannot be
/// joined to a running instance, mark it `NON_UNIQUE` and leave registering to GLib, as
/// for a `--new-instance` launch.
pub(crate) fn register(app: &gio::Application) {
    if app.flags().contains(ApplicationFlags::NON_UNIQUE) || app.is_registered() {
        return;
    }
    let mut retries = 0;
    loop {
        let outcome = attempt(app);
        match next_step(&outcome, retries) {
            Step::Done => return,
            Step::Retry => {
                log::info!("no usable session bus ({outcome:?}); trying again");
                retries += 1;
                std::thread::sleep(RETRY_WAIT);
                drop_closed_connection();
            }
            Step::OwnProcess => {
                log::warn!("cannot join a running instance ({outcome:?}); continuing in a process of its own");
                app.set_flags(app.flags() | ApplicationFlags::NON_UNIQUE);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(kind: gio::IOErrorEnum) -> Result<(), glib::Error> {
        Err(glib::Error::new(kind, "test"))
    }

    /// TDD 8.7: a running instance that never answers is waited for once, and then the
    /// launch opens its document itself.
    #[test]
    fn an_instance_that_does_not_answer_is_not_asked_twice() {
        let outcome = failed(gio::IOErrorEnum::TimedOut);
        assert_eq!(next_step(&outcome, 0), Step::OwnProcess);
    }

    /// TDD 8.1: a bus that was just ending is asked for again, for a bounded time.
    #[test]
    fn a_missing_bus_is_retried_and_then_given_up() {
        for kind in [gio::IOErrorEnum::Failed, gio::IOErrorEnum::Closed] {
            let outcome = failed(kind);
            assert_eq!(next_step(&outcome, 0), Step::Retry);
            assert_eq!(next_step(&outcome, RETRIES - 1), Step::Retry);
            assert_eq!(next_step(&outcome, RETRIES), Step::OwnProcess);
        }
    }

    #[test]
    fn a_registered_application_is_done() {
        assert_eq!(next_step(&Ok(()), 0), Step::Done);
    }
}

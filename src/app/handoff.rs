//! What a launch does when it cannot hand its files to the running instance (TDD 8.7).
//!
//! GLib joins a launch to the running instance by itself, and ends the launch with exit
//! status 1 when that fails: the file it was given is never opened, and the reason goes to
//! a console few people see. So the application registers from the `handle_local_options`
//! vfunc instead: after GLib has parsed the switches, and before GLib's own attempt, which
//! then finds the work done. A hand-over that cannot be completed becomes a process of the
//! launch's own, as `--new-instance` is.
//!
//! The decision is shared by the platforms that hand over through GLib's session bus. What
//! one attempt consists of is each platform's: `platform::linux::handoff`,
//! `platform::win32::handoff`.
//!
//! **A process started because nobody answered is a guest of the instance that did not.**
//! That one may run again, still holding the saved session's windows and their unsaved
//! work. So the guest neither restores the session, recovers snapshots nor saves over it
//! (`session::leave_to_running_instance`).
//!
//! **The 25 seconds GLib waits for an answer are kept.** An instance busy starting up is
//! not distinguishable from a frozen one until it answers, and giving up on it early would
//! put two processes on one session. Nothing arrives late from the wait: the unanswered
//! question is which actions the instance has, asked before any file is sent.

use std::time::Duration;

use gtk::gio::{self, prelude::*, ApplicationFlags};
use gtk::glib;

/// How often a launch tries again, and how long it waits before each: half a second in all,
/// spent only by a launch whose attempt failed.
const RETRIES: u32 = 5;
const RETRY_WAIT: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Done,
    Retry,
    OwnProcess(Alone),
}

/// Why a launch goes on in a process of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Alone {
    /// A running instance holds the name and did not answer.
    Unanswered,
    /// Registering failed every time, for any other reason.
    Unreachable,
}

/// What follows an attempt made after `retries` earlier retries.
fn next_step(attempt: &Result<(), glib::Error>, retries: u32) -> Step {
    match attempt {
        Ok(()) => Step::Done,
        // Only a timeout says that somebody holds the name. It has been waited for in
        // full, so asking again would double the wait.
        Err(error) if error.matches(gio::IOErrorEnum::TimedOut) => {
            Step::OwnProcess(Alone::Unanswered)
        }
        // No session bus, one that ended during the attempt, or an instance that did.
        Err(_) if retries < RETRIES => Step::Retry,
        Err(_) => Step::OwnProcess(Alone::Unreachable),
    }
}

/// Register `app` by `attempt`, so that GLib's own attempt has nothing left to do;
/// `before_retry` runs ahead of each further attempt. When `app` cannot be joined to a
/// running instance, mark it `NON_UNIQUE`, leave registering to GLib, and say why.
pub(crate) fn register(
    app: &gio::Application,
    attempt: impl Fn(&gio::Application) -> Result<(), glib::Error>,
    before_retry: impl Fn(),
) -> Option<Alone> {
    if app.flags().contains(ApplicationFlags::NON_UNIQUE) || app.is_registered() {
        return None;
    }
    let mut retries = 0;
    loop {
        let outcome = attempt(app);
        match next_step(&outcome, retries) {
            Step::Done => return None,
            Step::Retry => {
                log::info!("could not register ({outcome:?}); trying again");
                retries += 1;
                std::thread::sleep(RETRY_WAIT);
                before_retry();
            }
            Step::OwnProcess(why) => {
                log::warn!("cannot join a running instance ({outcome:?}); continuing in a process of its own");
                app.set_flags(app.flags() | ApplicationFlags::NON_UNIQUE);
                if why == Alone::Unanswered {
                    crate::session::leave_to_running_instance();
                }
                return Some(why);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn failed(kind: gio::IOErrorEnum) -> Result<(), glib::Error> {
        Err(glib::Error::new(kind, "test"))
    }

    /// TDD 8.7: a running instance that never answers is waited for once, and then the
    /// launch opens its document itself.
    #[test]
    fn an_instance_that_does_not_answer_is_not_asked_twice() {
        let outcome = failed(gio::IOErrorEnum::TimedOut);
        assert_eq!(next_step(&outcome, 0), Step::OwnProcess(Alone::Unanswered));
    }

    /// TDD 8.1: a bus that was just ending is asked for again, for a bounded time.
    #[test]
    fn a_missing_bus_is_retried_and_then_given_up() {
        for kind in [gio::IOErrorEnum::Failed, gio::IOErrorEnum::Closed] {
            let outcome = failed(kind);
            assert_eq!(next_step(&outcome, 0), Step::Retry);
            assert_eq!(next_step(&outcome, RETRIES - 1), Step::Retry);
            assert_eq!(
                next_step(&outcome, RETRIES),
                Step::OwnProcess(Alone::Unreachable)
            );
        }
    }

    #[test]
    fn a_registered_application_is_done() {
        assert_eq!(next_step(&Ok(()), 0), Step::Done);
    }

    fn unregistered() -> gio::Application {
        gio::Application::new(
            Some("com.extollit.scribobulate.test.handoff"),
            ApplicationFlags::HANDLES_OPEN,
        )
    }

    /// TDD 8.7: the launch goes on alone, keeping the flag that lets it open its files.
    #[test]
    fn an_unanswered_launch_goes_on_in_a_process_of_its_own() {
        let _held = crate::session::HeldElsewhereGuard;
        let app = unregistered();
        let asked = Cell::new(0);
        let why = register(
            &app,
            |_| {
                asked.set(asked.get() + 1);
                failed(gio::IOErrorEnum::TimedOut)
            },
            || {},
        );
        assert_eq!((why, asked.get()), (Some(Alone::Unanswered), 1));
        assert!(crate::session::is_held_elsewhere());
        assert_eq!(
            app.flags(),
            ApplicationFlags::HANDLES_OPEN | ApplicationFlags::NON_UNIQUE
        );
    }

    /// TDD 8.7: an instance that ended while it was being asked leaves the name free, so
    /// the next attempt takes it and later launches still find this one.
    #[test]
    fn an_instance_that_ended_during_the_attempt_is_replaced() {
        let app = unregistered();
        let asked = Cell::new(0);
        let why = register(
            &app,
            |_| {
                asked.set(asked.get() + 1);
                match asked.get() {
                    1 => failed(gio::IOErrorEnum::DbusError),
                    _ => Ok(()),
                }
            },
            || {},
        );
        assert_eq!((why, asked.get()), (None, 2));
        assert_eq!(app.flags(), ApplicationFlags::HANDLES_OPEN);
    }
}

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
//! A separate copy (`--new-instance`) never joins, but is a guest in the same way when it
//! starts beside another copy: [`start_separate_copy`].
//!
//! **The 25 seconds GLib waits for an answer are kept.** An instance busy starting up is
//! not distinguishable from a frozen one until it answers, and giving up on it early would
//! put two processes on one session. Nothing arrives late from the wait: the unanswered
//! question is which actions the instance has, asked before any file is sent.

use std::time::Duration;

use gtk::gio::{self, prelude::*, ApplicationFlags};
use gtk::glib;
use sessions::name::Beside;
use sessions::platform::bus;

#[cfg(target_os = "linux")]
use crate::platform::linux::handoff as platform;
#[cfg(windows)]
use crate::platform::win32::handoff as platform;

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
                let id = app.application_id();
                if why == Alone::Unanswered {
                    crate::session::leave_to_running_instance();
                } else if let Some(id) = id {
                    platform::claim_or_leave(&[&id], &id, false);
                }
                return Some(why);
            }
        }
    }
}

/// The name separate copies hold.
const SEPARATE_COPY: Beside = Beside::new("separate-copy");

/// `RequestName`'s answer to a caller now waiting behind the name's owner.
const IN_QUEUE: u32 = 2;

/// Start this process as a separate copy (`--new-instance`, TDD 8.5). It owns no name later
/// launches join, so it holds one of its own for the next separate copy to find; the copies
/// queue for it, so it stays held until the last of them ends.
///
/// When any other copy is running, frozen or not, the saved session is left to it. Without
/// a session bus only one that says so by itself can be seen (Windows); with none, this
/// process goes on as if alone.
///
/// The name lasts as long as the connection returned, which the caller keeps.
pub(crate) fn start_separate_copy(app_id: &str) -> Option<gio::DBusConnection> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .inspect_err(|error| log::info!("cannot look for a running instance: {error}"))
        .ok();
    let separate = SEPARATE_COPY.of(app_id);
    #[cfg(windows)]
    if let Some(bus) = &bus {
        platform::outlive(bus, &separate);
    }
    let joinable = bus.as_ref().is_some_and(|bus| {
        bus::ask::<bool>(bus, "NameHasOwner", &(app_id,).to_variant()) == Some(true)
    });
    let answer = bus
        .as_ref()
        .and_then(|bus| bus::ask::<u32>(bus, "RequestName", &(&separate, 0u32).to_variant()));
    if joinable || answer == Some(IN_QUEUE) {
        log::info!("another instance is running: the saved session is left to it");
        crate::session::leave_to_running_instance();
    } else {
        platform::claim_or_leave(&[app_id, &separate], &separate, bus.is_some());
    }
    bus
}

/// All that a separate copy does before it runs: wait for copies that are ending, as an
/// ordinary launch does (TDD 8.7a), and borrow the session when it finds itself alone.
#[cfg(not(target_os = "macos"))]
pub(crate) fn borrow_or_stand_beside(app_id: &str) -> Option<gio::DBusConnection> {
    // Ahead of the session's lock, which one that is ending may still hold.
    #[cfg(windows)]
    platform::wait_for_ending_copies(&[app_id, &SEPARATE_COPY.of(app_id)]);
    crate::session::lent::borrow_unless_beside_another(|| start_separate_copy(app_id))
}

/// `ReleaseName`'s answer when another connection owns the name.
const NOT_OWNER: u32 = 3;

/// Let go of `app_id` before this process ends, so that a launch it makes does not join it.
/// It returns once the bus has done so, and gives up after half a second: another copy has
/// the name then, and the launch belongs with that one.
///
/// GLib gives the name up when an application has ended, but only sends word of it.
pub(super) fn let_go(app_id: &str) {
    #[cfg(windows)]
    sessions::platform::win32::withdraw();
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return; // Nobody can be joined either.
    };
    for _ in 0..RETRIES {
        let answer = bus::ask::<u32>(&bus, "ReleaseName", &(app_id,).to_variant());
        if answer != Some(NOT_OWNER) {
            return;
        }
        std::thread::sleep(RETRY_WAIT);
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

#[cfg(test)]
mod register_tests {
    use super::*;
    use std::cell::Cell;

    fn app(flags: ApplicationFlags) -> gio::Application {
        gio::Application::new(None, flags)
    }

    /// A failed registration is retried with `before_retry` ahead of each attempt, and a
    /// process that still cannot register goes on by itself.
    #[test]
    fn an_unreachable_bus_leaves_the_application_non_unique() {
        let app = app(ApplicationFlags::FLAGS_NONE);
        let (attempts, retries) = (Cell::new(0u32), Cell::new(0u32));
        let why = register(
            &app,
            |_| {
                attempts.set(attempts.get() + 1);
                Err(glib::Error::new(gio::IOErrorEnum::Failed, "no bus"))
            },
            || retries.set(retries.get() + 1),
        );
        assert!(why == Some(Alone::Unreachable));
        assert_eq!(attempts.get(), retries.get() + 1);
        assert_eq!(retries.get(), RETRIES);
        assert!(app.flags().contains(ApplicationFlags::NON_UNIQUE));
    }

    #[test]
    fn nothing_is_attempted_twice_or_for_an_application_that_wants_no_instance() {
        let app = app(ApplicationFlags::NON_UNIQUE);
        assert!(register(&app, |_| panic!("attempted"), || ()).is_none());
        let app = self::app(ApplicationFlags::FLAGS_NONE);
        assert!(register(&app, |_| Ok(()), || panic!("retried")).is_none());
        assert!(!app.flags().contains(ApplicationFlags::NON_UNIQUE));
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) mod gtk_integration_tests {
    use super::*;

    fn ask<T: glib::variant::FromVariant>(method: &str, arguments: &glib::Variant) -> Option<T> {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
            .expect("a session bus: run through scripts/gtk-run.sh");
        bus::ask(&bus, method, arguments)
    }

    pub(in crate::app) fn is_held(name: &str) -> bool {
        ask("NameHasOwner", &(name,).to_variant()).expect("the bus answers")
    }

    /// Hold `name` as a running instance does, for as long as the connection returned lives:
    /// without a reference to it the shared connection closes, and the name goes with it.
    #[must_use]
    pub(in crate::app) fn hold(name: &str) -> gio::DBusConnection {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
            .expect("a session bus: run through scripts/gtk-run.sh");
        bus::ask::<u32>(&bus, "RequestName", &(name, 0u32).to_variant());
        assert!(is_held(name), "precondition");
        bus
    }

    /// TDD 32.18: a copy started while this one ends must not join it. Mutations: leave the
    /// name, or on Windows the published pid, to go with the process.
    #[gtktest::test]
    fn a_name_let_go_can_be_taken_at_once() {
        const ID: &str = "com.extollit.scribobulate.test.letgo";
        let _bus = hold(ID);
        #[cfg(windows)]
        sessions::platform::win32::publish_primary(ID);
        let_go(ID);
        assert!(!is_held(ID));
        #[cfg(windows)]
        assert_eq!(sessions::platform::win32::primary_pid(ID), None);
        let_go(ID);
    }
}

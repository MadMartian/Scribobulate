//! Joining the running instance on macOS, where `sessions` holds its name with a lock and
//! a socket: what the application hands that handoff, and what it does with the answer.

use gtk::prelude::*;
use sessions::identity::Identity;
use sessions::platform::mac::single_instance::{self, Guard, Held, Launch, Separate, Served};
use updater::platform::update::Failure;

/// What a launch served to this process asks of the application.
const SERVED: Served = Served {
    told: crate::app::report_failed_update,
    has_window,
};

fn has_window(app: &gtk::gio::Application) -> bool {
    app.downcast_ref::<gtk::Application>()
        .is_some_and(|app| !app.windows().is_empty())
}

/// Elect this process primary, or hand `args` to the running primary: `None` when it took
/// them, and this launch is done: that copy comes to the front. The guard is kept for as
/// long as the process runs.
pub(crate) fn elect(app: &gtk::Application, args: &[String]) -> Option<Guard> {
    let told = crate::app::failed_update_to_tell().map(Failure::word);
    let reopening = super::behind::was_told();
    elected(single_instance::elect(
        app.upcast_ref(),
        args,
        told,
        reopening,
        SERVED,
    ))
}

/// What this copy answers launches through, from the guard its election gave.
pub(crate) fn identity(app: &gtk::Application, guard: Guard) -> Identity {
    Identity::new(app.upcast_ref(), guard, SERVED)
}

/// What the election's result means for this process.
fn elected(launch: Launch) -> Option<Guard> {
    match launch {
        Launch::Primary(guard) => Some(guard),
        Launch::Guest => {
            crate::session::leave_to_running_instance();
            Some(Guard::default())
        }
        Launch::Forwarded(to) => {
            if let Some(pid) = to {
                super::giveway::the_front_to(pid);
            }
            None
        }
    }
}

/// Start this process as a separate copy (`--new-instance`, TDD 8.5). When any other copy
/// is running, frozen or not, the saved session is left to it. What is returned tells the
/// next separate copy that this one runs; the caller keeps it.
pub(crate) fn start_separate_copy() -> Option<Held> {
    single_instance::start_separate_copy().and_then(started_separate)
}

/// What a separate copy found means for the saved session.
fn started_separate(separate: Separate) -> Option<Held> {
    if separate.beside_another {
        crate::session::leave_to_running_instance();
    }
    separate.held
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{is_held_elsewhere, HeldElsewhereGuard};

    /// TDD 8.7: a launch beside a copy that holds the session and takes nothing leaves the
    /// saved session alone; the one that holds it, or has handed over, does not.
    /// Mutation: no `leave_to_running_instance` for a guest.
    #[test]
    fn a_guest_of_a_running_copy_leaves_it_the_saved_session() {
        let _reset = HeldElsewhereGuard;
        assert!(elected(Launch::Primary(Guard::default())).is_some());
        assert!(elected(Launch::Forwarded(None)).is_none());
        assert!(!is_held_elsewhere());
        assert!(elected(Launch::Guest).is_some(), "it runs");
        assert!(is_held_elsewhere());
    }

    /// TDD 8.5. Mutation: no `leave_to_running_instance` beside another.
    #[test]
    fn a_separate_copy_beside_another_leaves_it_the_saved_session() {
        let _reset = HeldElsewhereGuard;
        let found = |beside_another| Separate {
            held: None,
            beside_another,
        };
        assert!(started_separate(found(false)).is_none());
        assert!(!is_held_elsewhere(), "alone");
        assert!(started_separate(found(true)).is_none());
        assert!(is_held_elsewhere());
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::SERVED;
    use crate::docio::settle;
    use gtk::prelude::*;
    use gtk::{gio, glib, Application};
    use sessions::platform::mac::single_instance::testing::{
        listen, nobody_listens, not_taken, CONFIRMED_TAG, PROTOCOL_TAG, READY, TAKEN,
    };
    use std::cell::{Cell, RefCell};
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::path::Path;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    const FLAGS: gio::ApplicationFlags =
        gio::ApplicationFlags::HANDLES_OPEN.union(gio::ApplicationFlags::NON_UNIQUE);

    fn id(suffix: &str) -> String {
        format!("com.extollit.scribobulate.integrationtest.{suffix}")
    }

    /// A launch's connection, with `said` sent and no more to come.
    fn launch(path: &Path, said: &str) -> UnixStream {
        let mut launch = UnixStream::connect(path).unwrap();
        launch.write_all(said.as_bytes()).unwrap();
        launch
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        launch
    }

    fn question(path: &Path) -> UnixStream {
        let question = launch(path, "");
        question.shutdown(std::net::Shutdown::Write).unwrap();
        question
    }

    /// What has been answered so far, without waiting; `None` while nothing has.
    fn answered(launch: &UnixStream) -> Option<Vec<u8>> {
        launch.set_nonblocking(true).unwrap();
        let mut said = vec![0; TAKEN.len()];
        let read = (&mut &*launch).read(&mut said);
        launch.set_nonblocking(false).unwrap();
        match read {
            Err(e) if e.kind() == ErrorKind::WouldBlock => None,
            read => Some(said[..read.unwrap_or(0)].to_vec()),
        }
    }

    /// **A copy whose main loop is over takes no launch, and says so** (TDD 8.7). Three
    /// launches reach it before that and are not served in time: one it has accepted and
    /// not read, one it has not accepted, one that only asked. None may be acted on, none
    /// told it was, and a later one must find nobody listening while the lock is still
    /// held. Runs the real `g_application_run`, whose last act is to run what is left on
    /// the context after unregistering; a `GApplication`, because ending a `GtkApplication`
    /// would end GTK for the cases after this one. Mutation: without the `shutdown` handler
    /// in `listen`, the launches are answered and the last assertion connects.
    #[gtktest::test]
    fn a_launch_reaching_a_copy_that_is_ending_is_not_taken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let app = gio::Application::new(Some(&id("ending")), FLAGS);
        let reception = listen(&app, &path, SERVED).unwrap();
        let line = format!("{CONFIRMED_TAG} file:///nowhere/a.md\n");

        let served = Rc::new(Cell::new(0));
        let count = Rc::clone(&served);
        app.connect_open(move |_, _, _| count.set(count.get() + 1));
        let launches = Rc::new(RefCell::new(Vec::new()));
        let (to, sock, text) = (Rc::clone(&launches), path.clone(), line.clone());
        let accepted = Rc::clone(&reception);
        app.connect_activate(move |app| {
            let hold = app.hold();
            let (to, sock, text) = (Rc::clone(&to), sock.clone(), text.clone());
            let accepted = Rc::clone(&accepted);
            glib::MainContext::default().spawn_local(async move {
                let mut early = launch(&sock, "");
                while accepted.unanswered_count() == 0 {
                    glib::timeout_future(Duration::from_millis(5)).await;
                }
                early.write_all(text.as_bytes()).unwrap();
                *to.borrow_mut() = vec![early, launch(&sock, &text), question(&sock)];
                // The loop ends with this turn, before anything sent above is read.
                drop(hold);
            });
        });
        app.run_with_args(&["scribobulate"]);

        assert_eq!(served.get(), 0, "nothing can be opened any more");
        let launches = launches.take();
        assert_eq!(launches.len(), 3);
        for (which, launch) in launches.iter().enumerate() {
            assert!(not_taken(launch), "launch {which} was not hung up on");
        }
        assert!(
            nobody_listens(&path, Instant::now() + Duration::from_secs(10)),
            "nobody listens, and the socket still says who did"
        );
    }

    /// **A copy with no window left keeps launches waiting until it is known whether it
    /// ends** (TDD 8.7, 8.2a), and one that has not opened its first window yet does not.
    /// A window that comes after all, a file having still been read, lets them in. Mutation:
    /// without `watch_windows`' `window-removed` handler the launch is answered with no
    /// window there; without its `window-added` one, never. Without `end`'s hang-up the last
    /// one is left waiting.
    #[gtktest::test]
    fn a_launch_waits_while_no_window_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let app = Application::new(Some(&id("nowindowleft")), FLAGS);
        app.register(gio::Cancellable::NONE).unwrap();
        let served = Rc::new(Cell::new(0));
        let count = Rc::clone(&served);
        app.connect_activate(move |_| count.set(count.get() + 1));
        let reception = listen(app.upcast_ref(), &path, SERVED).unwrap();

        let starting = question(&path);
        assert!(settle(|| answered(&starting).is_some_and(|a| a == READY)));

        let window = gtk::ApplicationWindow::new(&app);
        let open = launch(&path, &format!("{CONFIRMED_TAG}\n"));
        assert!(settle(|| answered(&open).is_some_and(|a| a == TAKEN)));
        assert_eq!(served.get(), 1);

        window.destroy();
        let asking = question(&path);
        let sent = launch(&path, &format!("{CONFIRMED_TAG}\n"));
        assert!(settle(|| reception.waiting_count() == 2));
        assert_eq!((answered(&asking), answered(&sent)), (None, None));
        assert_eq!(served.get(), 1);
        // An older build's launch cannot be told to come again, so it is served.
        let older = launch(&path, &format!("{PROTOCOL_TAG}\n"));
        assert!(settle(|| served.get() == 2));
        drop(older);

        let window = gtk::ApplicationWindow::new(&app);
        assert!(settle(|| answered(&asking).is_some_and(|a| a == READY)));
        assert!(settle(|| answered(&sent).is_some_and(|a| a == TAKEN)));
        assert_eq!(served.get(), 3);

        // The other way it can go: the wait ends with the copy, and at once.
        window.destroy();
        let asking = question(&path);
        assert!(settle(|| reception.waiting_count() == 1));
        reception.end();
        assert_eq!(answered(&asking), Some(Vec::new()), "told by a hang-up");
    }

    /// **A launch that gave up waiting is not served afterwards**: its file is open in a
    /// process of its own by then. Mutation: dispatching whatever `reply` returns.
    #[gtktest::test]
    fn a_launch_that_gave_up_is_not_served_late() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let app = Application::new(Some(&id("gaveup")), FLAGS);
        app.register(gio::Cancellable::NONE).unwrap();
        let served = Rc::new(Cell::new(0));
        let count = Rc::clone(&served);
        app.connect_activate(move |_| count.set(count.get() + 1));
        let reception = listen(app.upcast_ref(), &path, SERVED).unwrap();
        // Nothing turns the main loop between these two, as in a frozen process.
        drop(launch(&path, &format!("{CONFIRMED_TAG}\n")));
        let after = launch(&path, &format!("{CONFIRMED_TAG}\n"));
        assert!(settle(|| answered(&after).is_some_and(|a| a == TAKEN)));
        assert!(settle(|| reception.unanswered_count() == 0));
        assert_eq!(served.get(), 1, "only the one still waiting");
        reception.end();
    }

    /// **A launch that says why an update failed opens no window over that** (TDD 32.18), but
    /// still its files, and a window where there is none to say it in. Mutations: reading the
    /// word as a file; `activate` whether or not a window is there.
    #[gtktest::test]
    fn a_failed_update_is_told_to_the_running_copy_beside_the_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let app = Application::new(Some(&id("updatefailed")), FLAGS);
        app.register(gio::Cancellable::NONE).unwrap();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let action = gio::SimpleAction::new("update-failed", Some(glib::VariantTy::STRING));
        let to = Rc::clone(&seen);
        action.connect_activate(move |_, word| {
            let word = word.and_then(glib::Variant::str).unwrap_or("none");
            to.borrow_mut().push(format!("told {word}"));
        });
        app.add_action(&action);
        let to = Rc::clone(&seen);
        app.connect_activate(move |_| to.borrow_mut().push("bare".to_owned()));
        let to = Rc::clone(&seen);
        app.connect_open(move |_, files, _| {
            to.borrow_mut().push(format!("{} file(s)", files.len()));
        });
        let reception = listen(app.upcast_ref(), &path, SERVED).unwrap();

        let hears = |said: &str, expected: &[&str]| {
            let sent = launch(&path, &format!("{CONFIRMED_TAG}{said}\n"));
            assert!(settle(|| answered(&sent).is_some_and(|a| a == TAKEN)));
            // Served whole before the answer to a later question.
            let after = question(&path);
            assert!(settle(|| answered(&after).is_some_and(|a| a == READY)));
            assert_eq!(seen.take(), expected, "{said}");
        };
        hears(" update-failed:approval", &["told approval", "bare"]);
        let _window = gtk::ApplicationWindow::new(&app);
        hears(" update-failed:approval", &["told approval"]);
        hears(
            " update-failed:in-use file:///nowhere/a.md",
            &["told in-use", "1 file(s)"],
        );
        hears("", &["bare"]);
        reception.end();
    }
}

//! Joining the running instance on Linux, and what a launch does when it cannot (TDD 8.7).
//!
//! MEASURED (GLib 2.72.4): with the running instance stopped, a second launch waited 25
//! seconds, printed `Failed to register: Timeout was reached` and ended with exit status 1.
//! Its file was never opened, not even once the first instance ran again. So the launch
//! registers here first; `app::handoff` has the decision and what is common to Windows.
//!
//! **A copy that crashed owns its name until the system has written its core** (MEASURED,
//! Ubuntu's crash reporter: about 30 seconds). A launch made meanwhile waited its 25 seconds
//! for an answer, and restored nothing. So [`wait_for_release`] lets such a copy end first.
//!
//! A machine with no session bus is not a failure here: GLib then registers the launch as
//! an instance nobody else can reach, and this leaves that as it is.

use std::time::{Duration, Instant};

use gtk::gio::{self, prelude::*, ApplicationFlags, Cancellable};
use gtk::glib;
use sessions::platform::bus;
use support::platform::linux::process::is_ending;

use crate::app::handoff::{self, ENDING_PATIENCE};

const RELEASE_PAUSE: Duration = Duration::from_millis(20);

/// Register `app` ahead of GLib's own attempt. A service (`--gapplication-service`) has no
/// file to lose, and is left to GLib.
pub(crate) fn register(app: &gio::Application) {
    if app.flags().contains(ApplicationFlags::IS_SERVICE) {
        return;
    }
    let deadline = Instant::now() + ENDING_PATIENCE;
    handoff::register(app, |app| attempt(app, deadline, is_ending), || {});
}

/// Register `app`, once a copy that is ending has let go of its ID. One may also begin to end
/// while it is being asked, which looks like no answer: then again, once it has.
fn attempt(
    app: &gio::Application,
    deadline: Instant,
    is_ending: fn(u32) -> bool,
) -> Result<(), glib::Error> {
    let wait = || {
        let Some(id) = app.application_id() else {
            return false;
        };
        gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE)
            .is_ok_and(|bus| wait_for_release(&bus, &id, deadline, is_ending))
    };
    wait();
    let outcome = app.register(Cancellable::NONE);
    let unanswered = |error: &glib::Error| error.matches(gio::IOErrorEnum::TimedOut);
    if outcome.as_ref().is_err_and(unanswered) && wait() {
        return app.register(Cancellable::NONE);
    }
    outcome
}

/// The process that owns `id` on the bus.
fn owner_pid(bus: &gio::DBusConnection, id: &str) -> Option<u32> {
    let of_id = (id,).to_variant();
    // First, since the bus calls it an error to ask about a name nobody owns.
    bus::ask::<bool>(bus, "NameHasOwner", &of_id)
        .filter(|is_owned| *is_owned)
        .and_then(|_| bus::ask::<u32>(bus, "GetConnectionUnixProcessID", &of_id))
}

/// Wait until the bus has let go of `id`, if the copy that owns it is ending, and not past
/// `deadline`; whether one did let go. It takes nothing over: a name still owned afterwards
/// is registered for as any other. One that runs, frozen or not, is never waited for.
fn wait_for_release(
    bus: &gio::DBusConnection,
    id: &str,
    deadline: Instant,
    is_ending: impl Fn(u32) -> bool,
) -> bool {
    let started = Instant::now();
    let mut ending = None;
    while let Some(owner) = owner_pid(bus, id) {
        // Its core written, it no longer says so for the moment until it is gone.
        if ending != Some(owner) && !is_ending(owner) {
            break;
        }
        ending = Some(owner);
        if Instant::now() >= deadline {
            log::warn!("the copy that owns {id} (pid {owner}) is ending and has not ended");
            return false;
        }
        std::thread::sleep(RELEASE_PAUSE);
    }
    if let Some(pid) = ending {
        let waited = started.elapsed();
        log::info!("waited {waited:?} for the copy that owned {id} (pid {pid}) to end");
    }
    ending.is_some()
}

/// Wait until no copy that owns one of `names` is ending. A separate copy that starts right
/// after one crashed would leave the session to it, and nobody would have it.
pub(crate) fn wait_for_ending_copies(names: &[&str]) {
    let deadline = Instant::now() + ENDING_PATIENCE;
    if let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE) {
        for name in names {
            wait_for_release(&bus, name, deadline, is_ending);
        }
    }
}

/// Windows alone has copies that the bus does not know to ask for, and to be known to.
pub(crate) fn claim_or_leave(_: &[&str], _: &str, _: bool) {}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc;

    const ID: &str = "com.extollit.scribobulate.test.unanswered";
    const ACTIONS: &str = "<node><interface name='org.gtk.Actions'><method name='DescribeAll'>\
        <arg type='a{s(bgav)}' direction='out'/></method></interface></node>";

    /// A connection of its own that holds a name and fails the question a launch puts to
    /// the running instance as GLib fails it after 25 seconds without an answer. On a
    /// thread of its own, because the launch asks synchronously.
    struct Unanswering {
        main_loop: glib::MainLoop,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Unanswering {
        fn start(name: &str) -> Self {
            let context = glib::MainContext::new();
            let main_loop = glib::MainLoop::new(Some(&context), false);
            let (ready, started) = mpsc::channel();
            let running = main_loop.clone();
            let name = name.to_owned();
            let thread = std::thread::spawn(move || {
                context
                    .with_thread_default(|| {
                        let _connection = hold(&name);
                        // Sent from inside the running loop: a `quit` that arrives before
                        // `run` has started is lost (`run` marks the loop running again),
                        // and the join in `drop` then waits for ever on the thread GTK
                        // tests take turns on.
                        let announce = glib::source::idle_source_new(
                            None,
                            glib::Priority::DEFAULT,
                            move || {
                                ready.send(()).unwrap();
                                glib::ControlFlow::Break
                            },
                        );
                        announce.attach(Some(&context));
                        running.run();
                    })
                    .unwrap();
            });
            started.recv().expect("the name is held on the session bus");
            Self {
                main_loop,
                thread: Some(thread),
            }
        }
    }

    impl Drop for Unanswering {
        fn drop(&mut self) {
            self.main_loop.quit();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn hold(name: &str) -> gio::DBusConnection {
        let address =
            gio::functions::dbus_address_get_for_bus_sync(gio::BusType::Session, Cancellable::NONE)
                .expect("a session bus: run through scripts/gtk-run.sh");
        let connection = gio::DBusConnection::for_address_sync(
            &address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            Cancellable::NONE,
        )
        .unwrap();
        connection.set_exit_on_close(false);
        let node = gio::DBusNodeInfo::for_xml(ACTIONS).unwrap();
        // Where GLib looks for the application that owns `name`.
        let path = format!("/{}", name.replace('.', "/").replace('-', "_"));
        connection
            .register_object(&path, &node.lookup_interface("org.gtk.Actions").unwrap())
            .method_call(|_, _, _, _, _, _, invocation| {
                invocation.return_gerror(glib::Error::new(
                    gio::IOErrorEnum::TimedOut,
                    "Timeout was reached",
                ));
            })
            .build()
            .unwrap();
        connection
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "RequestName",
                Some(&(name, 0u32).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                -1,
                Cancellable::NONE,
            )
            .unwrap();
        connection
    }

    /// TDD 8.5: a separate copy leaves the saved session to a running instance, even a
    /// frozen one, and to another separate copy. Alone, it keeps the session.
    #[gtktest::test]
    fn a_separate_copy_leaves_the_session_to_any_other_copy() {
        let _held = crate::session::HeldElsewhereGuard;
        let beside = |name: Option<&str>, id: &str| {
            let _peer = name.map(Unanswering::start);
            let kept = handoff::start_separate_copy(id);
            assert!(
                kept.is_some(),
                "a session bus: run through scripts/gtk-run.sh"
            );
            let left = crate::session::is_held_elsewhere();
            drop(crate::session::HeldElsewhereGuard);
            left
        };
        // An ID each: this process goes on holding the name of every ID it started under.
        assert!(!beside(None, "com.extollit.scribobulate.test.alone"));
        let id = "com.extollit.scribobulate.test.joinable";
        assert!(beside(Some(id), id));
        let id = "com.extollit.scribobulate.test.separate";
        assert!(beside(Some(&format!("{id}.separate-copy")), id));
    }

    /// Register a launch for `id`, whose owner answers nobody and ends after `lasts`; whether
    /// the launch took its place.
    fn takes_the_place(
        id: &str,
        lasts: Duration,
        patience: Duration,
        is_ending: fn(u32) -> bool,
    ) -> bool {
        let _held = crate::session::HeldElsewhereGuard;
        let peer = Unanswering::start(id);
        let app = gio::Application::new(Some(id), ApplicationFlags::HANDLES_OPEN);
        let deadline = Instant::now() + patience;
        std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(lasts);
                drop(peer);
            });
            let why = handoff::register(&app, |app| attempt(app, deadline, is_ending), || {});
            why.is_none() && app.is_registered() && !app.is_remote()
        })
    }

    const A_WHILE: Duration = Duration::from_millis(300);
    const LONG: Duration = Duration::from_secs(30);

    /// TDD 8.7a. Mutation: no wait at all, which makes the launch a guest that brings nothing
    /// back.
    #[gtktest::test]
    fn a_copy_that_is_ending_is_waited_for_and_replaced() {
        let id = "com.extollit.scribobulate.test.ending";
        assert!(takes_the_place(id, A_WHILE, LONG, |_| true));
    }

    /// TDD 8.7a: it crashed while the launch was waiting for its answer. Mutations: a look
    /// before or after alone; what an owner once said of its end not remembered.
    #[gtktest::test]
    fn a_copy_that_begins_to_end_while_it_is_asked_is_replaced_too() {
        thread_local!(static ASKED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
        // It runs, then its core is written, then it is about to go.
        let in_turn = |_| {
            ASKED.set(ASKED.get() + 1);
            ASKED.get() == 2
        };
        let id = "com.extollit.scribobulate.test.ending-later";
        assert!(takes_the_place(id, A_WHILE, LONG, in_turn));
    }

    /// TDD 8.7, 8.7a: neither a frozen copy, nor one that never gets done with ending, has its
    /// place taken. Mutations: every owner waited for; the deadline not looked at.
    #[gtktest::test]
    fn a_copy_that_stays_keeps_its_place() {
        let id = "com.extollit.scribobulate.test.frozen";
        assert!(!takes_the_place(id, A_WHILE, LONG, |_| false));
        let id = "com.extollit.scribobulate.test.never-done";
        assert!(!takes_the_place(id, A_WHILE, A_WHILE / 3, |_| true));
    }

    /// TDD 8.7, through the application's own command line: the file given to a launch the
    /// running instance does not answer is opened by that launch, which leaves the saved
    /// session to the other.
    #[gtktest::test]
    fn a_launch_that_gets_no_answer_opens_its_file_itself() {
        let _peer = Unanswering::start(ID);
        let _held = crate::session::HeldElsewhereGuard;
        let app = crate::app::ScribobulateApplication::new(ID, ApplicationFlags::HANDLES_OPEN);
        let opened = Rc::new(RefCell::new(Vec::new()));
        let seen = opened.clone();
        app.connect_open(move |_, files, _| {
            seen.borrow_mut()
                .extend(files.iter().filter_map(|f| f.basename()));
        });

        let status = app.run_with_args(&["scribobulate", "/two.md"]);

        assert_eq!(status, glib::ExitCode::SUCCESS);
        assert_eq!(*opened.borrow(), [std::path::PathBuf::from("two.md")]);
        assert!(crate::session::is_held_elsewhere());
    }
}

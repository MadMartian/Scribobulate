//! Joining the running instance on Linux, and what a launch does when it cannot (TDD 8.7).
//!
//! MEASURED (GLib 2.72.4): with the running instance stopped, a second launch waited 25
//! seconds, printed `Failed to register: Timeout was reached` and ended with exit status 1.
//! Its file was never opened, not even once the first instance ran again. So the launch
//! registers here first; `app::handoff` has the decision and what is common to Windows.
//!
//! A machine with no session bus is not a failure here: GLib then registers the launch as
//! an instance nobody else can reach, and this leaves that as it is.

use gtk::gio::{self, prelude::*, ApplicationFlags, Cancellable};

use crate::app::handoff;

/// Register `app` ahead of GLib's own attempt. A service (`--gapplication-service`) has no
/// file to lose, and is left to GLib.
pub(crate) fn register(app: &gio::Application) {
    if app.flags().contains(ApplicationFlags::IS_SERVICE) {
        return;
    }
    handoff::register(app, |app| app.register(Cancellable::NONE), || {});
}

/// Windows alone has copies that the bus does not know to ask for, and to be known to.
pub(crate) fn claim_or_leave(_: &[&str], _: &str, _: bool) {}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use gtk::glib;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc;

    const ID: &str = "com.extollit.scribobulate.test.unanswered";
    const PATH: &str = "/com/extollit/scribobulate/test/unanswered";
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
        connection
            .register_object(PATH, &node.lookup_interface("org.gtk.Actions").unwrap())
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

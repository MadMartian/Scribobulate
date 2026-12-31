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
//! So [`register`] does the registering first, and retries a missing bus. `app::handoff` has
//! the decision, shared with Linux, and why GLib's 25 seconds are kept.
//!
//! **A copy that was killed, or crashed, can take long to end, and owns its name until it
//! has** (MEASURED, GTK 4.24.1, Windows 10: mostly 9 to 15 seconds for one killed soon after
//! its start, or 0.03; up to 57 at a quit, which gives the name back first). A thread
//! that began in `shcore.dll` is still inside the system then, and the process keeps its
//! connection to the bus, and the pid it published, until that returns. A launch made
//! meanwhile waited 25 seconds for its answer, and restored nothing. So [`wait_for_release`]
//! lets such a copy end first: it has an exit code already.

use std::time::{Duration, Instant};

use gtk::gio::{self, prelude::*, Cancellable};
use gtk::glib;
use sessions::platform::bus;
use sessions::platform::win32::{
    mark_off_the_bus, off_the_bus_pid, owner_pid, primary_pid, publish_guest, publish_primary,
    withdraw,
};

use super::process::{is_another_copy, is_ending, runs_our_program};

/// How long a copy that is ending may take over it. It cannot be joined any more and will
/// end, so this only bounds the wait: after a kill, the longest MEASURED is 34 seconds.
const ENDING_PATIENCE: Duration = Duration::from_secs(60);
/// How long to wait for a name whose owner does not say which process it is.
const UNKNOWN_PATIENCE: Duration = Duration::from_secs(2);
const RELEASE_PAUSE: Duration = Duration::from_millis(20);

/// How long a launch waits for an owned name to be let go, by the pid published for it
/// (`owner_pid`). `None` for a copy that runs: it is there to be joined. One that has ended
/// owns nothing any more, so its pid says nothing about who does; any program of the user can
/// leave one there.
fn patience(owner: Option<u32>) -> Option<Duration> {
    match owner {
        Some(pid) if !is_ending(pid) => None,
        Some(pid) if runs_our_program(pid) => Some(ENDING_PATIENCE),
        _ => Some(UNKNOWN_PATIENCE),
    }
}

/// Wait until the bus has let go of `app_id`, if the copy that owns it is ending. It takes
/// nothing over: a name still owned afterwards is registered for as any other, and its
/// owner answers or not. So a running copy that has not said yet, or cannot say, that it
/// is the one costs this launch some time, and never becomes a second owner.
fn wait_for_release(connection: &gio::DBusConnection, app_id: &str) {
    let owned =
        || bus::ask::<bool>(connection, "NameHasOwner", &(app_id,).to_variant()) == Some(true);
    let started = Instant::now();
    // The bus hears of an end only after it: what an ending copy took is not counted.
    let mut unknown_since = started;
    while let Some(patience) = patience(owner_pid(app_id)) {
        if !owned() {
            break;
        }
        let since = if patience == ENDING_PATIENCE {
            unknown_since = Instant::now();
            started
        } else {
            unknown_since
        };
        if since.elapsed() >= patience {
            log::warn!("waited {patience:?} for the owner of {app_id}, which has not ended");
            return;
        }
        std::thread::sleep(RELEASE_PAUSE);
    }
    if started.elapsed() > RELEASE_PAUSE {
        log::info!(
            "waited {:?} for the copy that owned {app_id} to end",
            started.elapsed()
        );
    }
}

/// Wait until no copy known under any of `names` is ending, whether or not the bus knows it.
/// A separate copy that starts right after one crashed would leave the session to it, and
/// nobody would have it; or, on another bus or none, would take the session without its
/// `lent.lock`, which goes only with the process, and a later launch would open it again.
pub(crate) fn wait_for_ending_copies(names: &[&str]) {
    let started = Instant::now();
    for name in names {
        let mut waited = false;
        while is_any_ending(name) {
            if started.elapsed() >= ENDING_PATIENCE {
                log::warn!("waited {ENDING_PATIENCE:?} for a copy of {name} that has not ended");
                return;
            }
            waited = true;
            std::thread::sleep(RELEASE_PAUSE);
        }
        // The bus hears of its end a moment later.
        if waited {
            if let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE) {
                wait_for_release(&bus, name);
            }
        }
    }
}

fn is_any_ending(id: &str) -> bool {
    [owner_pid(id), off_the_bus_pid(id)]
        .into_iter()
        .any(|pid| pid.is_some() && patience(pid) == Some(ENDING_PATIENCE))
}

/// Go on when `connection` closes, where GLib would end the process, and say from then on
/// that this copy of `id` is one no launch can reach. Only for the connection this copy is
/// known on: one that closed during an earlier attempt says nothing about it.
///
/// All of a user's sessions share one `gdbus.exe`, a child of the copy that started it.
/// Ended with that copy, or by itself, it took every session along, without a question
/// about unsaved text (TDD 33.19a).
///
/// The survivor does not go back on the next bus: GLib shares one connection per process
/// for as long as anything holds it, and a registered application holds the dead one for
/// good. A guest takes back what it said instead: launches would go on taking it for the copy
/// they reach, and a mark would let it stand in for the copy it left the session to.
pub(crate) fn outlive(connection: &gio::DBusConnection, id: &str) {
    connection.set_exit_on_close(false);
    let (id, was) = (id.to_owned(), sessions::current());
    connection.connect_closed(move |_, _, error| {
        log::warn!("the session bus has ended ({error:?}): no launch reaches this copy now");
        if crate::session::is_held_elsewhere() {
            withdraw();
        } else {
            // The session may have been saved under another name since, and launches of that
            // one are what looks for the mark.
            let now = sessions::current();
            if now == was {
                mark_off_the_bus(&id);
            } else {
                mark_off_the_bus(&sessions::name::app_id_for(crate::APP_ID, now));
            }
        }
    });
}

/// Whether a copy of `id` runs that has the session and that the bus of today does not know.
/// Only for a process that has found nobody of that ID on the bus, or that has no bus: a copy
/// that is on one then has the session just the same.
fn runs_off_the_bus(id: &str) -> bool {
    has_the_session(off_the_bus_pid(id), primary_pid(id), is_another_copy)
}

/// Whether anybody has the session of an ID, by who has said so
/// (`sessions::platform::win32` has the rule).
///
/// A survivor marks itself from its main loop, so one that is frozen or busy has not yet.
/// The pid it published before is there all the same.
fn has_the_session(
    marked: Option<u32>,
    published: Option<u32>,
    lives: impl Fn(u32) -> bool,
) -> bool {
    marked.is_some_and(&lives) || published.is_some_and(&lives)
}

fn attempt(app: &gio::Application) -> Result<(), glib::Error> {
    // Asked for here because `g_application_register` reports a missing bus as success.
    // GLib shares one connection per process, so held until registration has taken it up,
    // this one costs a normal launch nothing.
    let bus = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE)?;
    let id = app.application_id().unwrap_or_default();
    // Closed while it is still something to retry, it must not end the process either.
    bus.set_exit_on_close(false);
    wait_for_release(&bus, &id);
    app.register(Cancellable::NONE)?;
    outlive(&bus, &id);
    Ok(())
}

/// Leave the session to a copy under any of `ids` that has it and that the bus does not know;
/// with none, claim it for this copy, saying so under `own`. Only for a process that has found
/// nobody on the bus, or has none (`on_the_bus`).
pub(crate) fn claim_or_leave(ids: &[&str], own: &str, on_the_bus: bool) {
    if ids.iter().any(|id| runs_off_the_bus(id)) {
        log::info!("a copy that the bus does not know is running: the saved session is left to it");
        crate::session::leave_to_running_instance();
    } else if on_the_bus {
        publish_primary(own);
    } else {
        mark_off_the_bus(own);
    }
}

/// Decide whether the session is this copy's, which has just become the one launches of
/// `id` reach, and publish its pid as that. In the `startup` handler, ahead of whatever
/// asks whose the session is: GLib runs that inside `g_application_register`, once the name
/// is owned, and publishing first would overwrite the pid that tells of a survivor.
pub(crate) fn take_or_leave_session(id: &str) {
    claim_or_leave(&[id], id, true);
    if crate::session::is_held_elsewhere() {
        publish_guest(id);
    }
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

/// Register `app` ahead of GLib's own attempt; when it cannot be joined to a running
/// instance, go on in a process of its own, as for a `--new-instance` launch.
pub(crate) fn register(app: &gio::Application) {
    crate::app::handoff::register(app, attempt, drop_closed_connection);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::gio::ApplicationFlags;
    use std::io::{BufRead, BufReader};
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    use crate::platform::win32::process::testing::Ending;

    const COPY_OF: &str = "SCRIB_TEST_COPY_OF";
    const BUS_ENDS: &str = "SCRIB_TEST_BUS_ENDS";
    const CLOSED_AT_FIRST: &str = "SCRIB_TEST_CLOSED_AT_FIRST";
    const SEPARATE: &str = "SCRIB_TEST_SEPARATE";
    /// The state folder, for copies of one user's.
    const HOME: &str = "SCRIB_TEST_HOME";
    /// An address that fails at once: a refused connection takes two seconds.
    const NO_BUS: Option<&str> = Some("none:");
    type Said = std::io::Lines<BufReader<std::process::ChildStdout>>;

    /// A process of a test's own, which ends with it, however the test ends: a frozen one
    /// left behind would never go.
    struct Copy(Child);

    impl std::ops::Deref for Copy {
        type Target = Child;
        fn deref(&self) -> &Child {
            &self.0
        }
    }

    impl Copy {
        /// End it, and wait until it has.
        fn end(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    impl Drop for Copy {
        fn drop(&mut self) {
            self.end();
        }
    }

    /// Start another copy of `id` in a process of its own, with `switches` set for it alone;
    /// `bus` is one that will end.
    fn start(id: &str, bus: Option<&str>, switches: &[&str]) -> (Copy, Said) {
        let home = tempfile::tempdir().unwrap();
        start_in(home.path(), id, bus, switches)
    }

    fn start_in(home: &Path, id: &str, bus: Option<&str>, switches: &[&str]) -> (Copy, Said) {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "platform::win32::handoff::tests::a_copy"])
            .args(["--nocapture", "--test-threads=1"])
            .env(COPY_OF, id)
            .env(HOME, home)
            .envs(switches.iter().map(|switch| (switch, "1")))
            .stdout(Stdio::piped());
        if let Some(address) = bus {
            command.env("DBUS_SESSION_BUS_ADDRESS", address);
        }
        let mut copy = command.spawn().unwrap();
        let said = BufReader::new(copy.stdout.take().unwrap()).lines();
        (Copy(copy), said)
    }

    /// Wait until the copy says `what`; `false` when it ended without.
    fn says(said: &mut Said, what: &str) -> bool {
        said.map_while(Result::ok).any(|line| line.contains(what))
    }

    /// Another copy, once it is the running copy of `id`.
    fn copy_of(id: &str) -> Copy {
        let (copy, mut said) = start(id, None, &[]);
        assert!(
            says(&mut said, "the running copy"),
            "the copy joined another, or went on alone"
        );
        copy
    }

    /// Not a test: what [`start`] runs.
    #[test]
    fn a_copy() {
        let Ok(id) = std::env::var(COPY_OF) else {
            return;
        };
        let us = Some(std::process::id());
        if std::env::var_os(SEPARATE).is_some() {
            let home = std::env::var_os(HOME).unwrap();
            let _bus = crate::session::with_state_home_for_test(Path::new(&home), || {
                crate::app::handoff::borrow_or_stand_beside(&id)
            });
            let left = crate::session::is_held_elsewhere();
            println!("a separate copy, {}", if left { "beside" } else { "alone" });
            goes_on_without_the_bus(|| off_the_bus_pid(&format!("{id}.separate-copy")) != us);
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        let app = gio::Application::new(Some(&id), ApplicationFlags::HANDLES_OPEN);
        // As `app::setup` does.
        let own_id = id.clone();
        app.connect_startup(move |_| take_or_leave_session(&own_id));
        if std::env::var_os(CLOSED_AT_FIRST).is_some() {
            let first = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE).unwrap();
            first.close_sync(Cancellable::NONE).unwrap();
            assert!(attempt(&app).is_err(), "precondition");
            drop(first);
            drop_closed_connection();
        }
        register(&app);
        if app.flags().contains(ApplicationFlags::NON_UNIQUE) {
            let left = crate::session::is_held_elsewhere();
            println!("on its own, {}", if left { "beside" } else { "alone" });
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        assert!(app.is_registered() && !app.is_remote());
        if std::env::var_os(CLOSED_AT_FIRST).is_some() {
            drop_closed_connection();
            assert_eq!(off_the_bus_pid(&id), None, "marked, though on the bus");
        }
        assert!(!app.flags().contains(ApplicationFlags::NON_UNIQUE));
        let guest = crate::session::is_held_elsewhere();
        println!(
            "the running copy, {}",
            if guest { "a guest" } else { "its own" }
        );
        goes_on_without_the_bus(|| match guest {
            true => owner_pid(&id) == us,
            false => off_the_bus_pid(&id) != us,
        });
        std::thread::sleep(Duration::from_secs(60));
    }

    /// In a copy whose bus is to end ([`BUS_ENDS`]): run until it has noticed, and say so.
    fn goes_on_without_the_bus(on_the_bus: impl Fn() -> bool) {
        if std::env::var_os(BUS_ENDS).is_none() {
            return;
        }
        let started = Instant::now();
        assert!(on_the_bus(), "precondition");
        while on_the_bus() {
            assert!(started.elapsed() < Duration::from_secs(20), "not noticed");
            glib::MainContext::default().iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("goes on without the bus");
    }

    /// A session bus of our own that knows what a registration asks, until it is dropped.
    struct Bus {
        address: String,
        running: glib::MainLoop,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Bus {
        fn start() -> Self {
            const ASKED: &str = "<node><interface name='org.freedesktop.DBus'>\
                <method name='Hello'><arg type='s' direction='out'/></method>\
                <method name='AddMatch'><arg type='s'/></method>\
                <method name='RequestName'><arg type='s'/><arg type='u'/>\
                  <arg type='u' direction='out'/></method>\
                <method name='NameHasOwner'><arg type='s'/>\
                  <arg type='b' direction='out'/></method>\
                </interface></node>";
            let context = glib::MainContext::new();
            let running = glib::MainLoop::new(Some(&context), false);
            let (tell, address) = std::sync::mpsc::channel();
            let thread = std::thread::spawn({
                let running = running.clone();
                move || {
                    let serve = || {
                        let server = gio::DBusServer::new_sync(
                            "nonce-tcp:",
                            gio::DBusServerFlags::NONE,
                            &gio::dbus_generate_guid(),
                            None,
                            Cancellable::NONE,
                        )
                        .unwrap();
                        let clients = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
                        let kept = clients.clone();
                        server.connect_new_connection(move |_, client| {
                            let node = gio::DBusNodeInfo::for_xml(ASKED).unwrap();
                            let interface = node.lookup_interface("org.freedesktop.DBus").unwrap();
                            client
                                .register_object("/org/freedesktop/DBus", &interface)
                                .method_call(|_, _, _, _, method, _, invocation| {
                                    let answer = match method {
                                        "Hello" => Some((":1.0",).to_variant()),
                                        "RequestName" => Some((1u32,).to_variant()),
                                        "NameHasOwner" => Some((false,).to_variant()),
                                        _ => None,
                                    };
                                    invocation.return_value(answer.as_ref());
                                })
                                .build()
                                .unwrap();
                            kept.borrow_mut().push(client.clone());
                            true
                        });
                        server.start();
                        tell.send(server.client_address().to_string()).unwrap();
                        running.run();
                        for client in clients.take() {
                            client.close_sync(Cancellable::NONE).unwrap();
                        }
                    };
                    context.with_thread_default(serve).unwrap();
                }
            });
            Self {
                address: address.recv().unwrap(),
                running,
                thread: Some(thread),
            }
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            self.running.quit();
            let ended = self.thread.take().map(std::thread::JoinHandle::join);
            assert!(matches!(ended, Some(Ok(()))) || std::thread::panicking());
        }
    }

    /// A connection that closed before this copy was on the bus says nothing about it: the
    /// next attempt would find the mark, and take this very process for the survivor.
    /// Mutation: the mark set for any connection an attempt met.
    #[test]
    fn a_connection_closed_before_registration_marks_nothing() {
        let id = "com.extollit.scribobulate.test.closedfirst";
        let (_copy, mut said) = start(id, None, &[CLOSED_AT_FIRST]);
        assert!(says(&mut said, "the running copy, its own"));
    }

    /// TDD 33.19a: a copy whose bus ends goes on, and a later launch, which finds nobody on
    /// the next bus, leaves the session to it; not once it has ended, however it did.
    /// Mutations: exit-on-close left on; no mark; no question about one; one of a copy that
    /// has ended believed.
    #[test]
    fn a_copy_outlives_the_bus_and_keeps_its_session() {
        let id = "com.extollit.scribobulate.test.outlives";
        let bus = Bus::start();
        let (mut survivor, mut said) = start(id, Some(&bus.address), &[BUS_ENDS]);
        assert!(says(&mut said, "the running copy, its own"));
        assert_eq!(off_the_bus_pid(id), None, "not before");
        drop(bus);
        assert!(says(&mut said, "goes on without the bus"));

        let launch_is = |what| {
            let (mut next, mut said) = start(id, None, &[]);
            assert!(says(&mut said, what), "{what}");
            next.end();
        };
        launch_is("the running copy, a guest");
        let (mut other, mut said) = start(&format!("{id}.other"), None, &[]);
        assert!(
            says(&mut said, "the running copy, its own"),
            "another session"
        );
        other.end();

        // Held open, so that the mark is still there when its process is not.
        let still_there = sessions::platform::win32::testing::hold_mark(id);
        survivor.end();
        assert_eq!(off_the_bus_pid(id), Some(survivor.id()), "precondition");
        launch_is("the running copy, its own");
        drop(still_there);
        assert_eq!(off_the_bus_pid(id), None);
    }

    /// TDD 33.19a, 8.5: a separate copy goes on without its bus too, and the next one leaves
    /// the session to it. Mutations: exit-on-close left on; no mark.
    #[test]
    fn a_separate_copy_outlives_the_bus() {
        let id = "com.extollit.scribobulate.test.separateoutlives";
        let bus = Bus::start();
        let (_copy, mut said) = start(id, Some(&bus.address), &[SEPARATE, BUS_ENDS]);
        assert!(says(&mut said, "a separate copy, alone"));
        drop(bus);
        assert!(says(&mut said, "goes on without the bus"));
        let (_next, mut said) = start(id, None, &[SEPARATE]);
        assert!(says(&mut said, "a separate copy, beside"));
    }

    /// TDD 33.19a: a survivor that is frozen, or busy, has not marked itself; a launch made
    /// then leaves the session to it all the same. That launch is a guest, and does not
    /// stand in for the survivor once that has ended. Mutations: only the mark believed; a
    /// guest published as the running copy; the pid published before the decision.
    #[test]
    fn a_survivor_that_cannot_say_so_yet_keeps_its_session() {
        let id = "com.extollit.scribobulate.test.frozen";
        let bus = Bus::start();
        let (mut survivor, mut said) = start(id, Some(&bus.address), &[]);
        assert!(says(&mut said, "the running copy, its own"));
        freeze(&survivor);
        drop(bus);
        assert_eq!(off_the_bus_pid(id), None, "precondition: no mark");
        assert_eq!(primary_pid(id), Some(survivor.id()), "precondition");

        let (guest, mut said) = start(id, None, &[]);
        assert!(says(&mut said, "the running copy, a guest"));
        assert_eq!(owner_pid(id), Some(guest.id()), "the one launches reach");
        assert!(runs_off_the_bus(id));
        let _still_there = sessions::platform::win32::testing::hold_primary(id);
        survivor.end();
        assert_eq!(primary_pid(id), Some(survivor.id()), "precondition");
        assert!(!runs_off_the_bus(id), "the guest is taken for it");
    }

    /// TDD 33.19a: a guest whose bus ends is not the copy launches reach any more, nor does
    /// it pass for the one it left the session to. Mutation: nothing withdrawn, or a mark.
    #[test]
    fn a_guest_that_loses_the_bus_takes_back_what_it_said() {
        let id = "com.extollit.scribobulate.test.guestlost";
        let (survivor, mut said) = start(id, NO_BUS, &[]);
        assert!(says(&mut said, "on its own, alone"));
        let bus = Bus::start();
        let (_guest, mut said) = start(id, Some(&bus.address), &[BUS_ENDS]);
        assert!(says(&mut said, "the running copy, a guest"));
        drop(bus);
        assert!(says(&mut said, "goes on without the bus"));
        assert_eq!(owner_pid(id), None);
        assert_eq!(off_the_bus_pid(id), Some(survivor.id()));
    }

    /// TDD 8.5, 33.19a: a launch that gets no bus leaves the session to a copy that has it,
    /// and has it when nobody does. Mutations, for either kind of launch: nobody asked; not
    /// said that it has the session.
    #[test]
    fn without_a_bus_the_session_is_left_to_the_copy_that_has_it() {
        for (id, kind) in [
            ("com.extollit.scribobulate.test.nobus", &[] as &[&str]),
            ("com.extollit.scribobulate.test.nobusseparate", &[SEPARATE]),
        ] {
            let on = |bus, what: &str| {
                let (copy, mut said) = start(id, bus, kind);
                assert!(says(&mut said, what), "{id}: {what}");
                copy
            };
            let mut first = on(NO_BUS, ", alone");
            on(NO_BUS, ", beside").end();
            first.end();
            on(NO_BUS, ", alone").end();
        }
        let id = "com.extollit.scribobulate.test.nobusordinary";
        let _running = copy_of(id);
        for kind in [&[] as &[&str], &[SEPARATE]] {
            let (_copy, mut said) = start(id, NO_BUS, kind);
            assert!(says(&mut said, ", beside"), "{kind:?}");
        }
    }

    /// TDD 8.7a: a separate copy started right after a crash waits for the copy that is
    /// ending, of either kind and whatever bus either has, and has the session, with the lock
    /// that says it is lent. Mutations: no wait; either name left out; the mark not looked at;
    /// a wait only with a bus, or none for the bus to hear of the end; only the copy that has the
    /// session asked about; a separate copy that does not say which process it is.
    #[test]
    fn a_separate_copy_waits_for_one_that_is_ending() {
        const SEPARATELY: &[&str] = &[SEPARATE];
        const GUEST: &str = ".guest-copy";
        // The crashed copy's bus and kind, what its pid is published under, the next one's bus.
        for (case, bus, kind, under, next_bus) in [
            ("crashed", None, &[] as &[&str], "", None),
            ("crashedguest", None, &[], GUEST, None),
            ("crashedseparate", None, SEPARATELY, ".separate-copy", None),
            ("crashedbus", None, SEPARATELY, ".separate-copy", NO_BUS),
            (
                "crashednobus",
                NO_BUS,
                SEPARATELY,
                ".separate-copy.off-the-bus",
                None,
            ),
        ] {
            let id = format!("com.extollit.scribobulate.test.{case}");
            let published = format!("{id}{under}");
            let home = tempfile::tempdir().unwrap();
            let lent = crate::session::with_state_home_for_test(home.path(), || {
                sessions::lock::lent_lock_path(&crate::session::state_directory().unwrap())
            });
            let is_lent = || lent.exists() && sessions::lock::is_held(&lent).unwrap();
            let (mut crashed, mut said) = start_in(home.path(), &id, bus, kind);
            let alone = if kind.is_empty() { "its own" } else { "alone" };
            assert!(says(&mut said, alone));
            // An ordinary copy stands in for a guest.
            let said_so = if under == GUEST { &id } else { &published };
            assert_eq!(primary_pid(said_so), Some(crashed.id()));
            assert_eq!(is_lent(), !kind.is_empty(), "precondition: {case}");
            let ending = now_ending(&crashed, &published);
            let (_next, mut said) = start_in(home.path(), &id, next_bus, SEPARATELY);
            std::thread::sleep(UNKNOWN_PATIENCE);
            if under.is_empty() {
                drop(ending);
                // The bus hears of it.
                std::thread::sleep(Duration::from_millis(300));
                crashed.end();
            } else {
                crashed.end();
                drop(ending);
            }
            assert!(says(&mut said, "a separate copy, alone"), "{case}");
            assert!(is_lent(), "{case}");
        }
    }

    /// Make `copy` pass for one that was killed and is long about its end. How long Windows
    /// takes is not ours to say, so it is put together: `copy` is frozen, which keeps its
    /// name on the bus, and the pid published under `id` is that of a process that a
    /// debugger keeps at its end.
    fn now_ending(copy: &Child, id: &str) -> impl Sized {
        freeze(copy);
        let mut other = copy_of(&format!("{id}.stand-in"));
        let ending = Ending::of(&mut other.0);
        let published = sessions::platform::win32::testing::publish_as(id, other.id());
        (published, ending, other)
    }

    /// Mutations: either answer not asked.
    #[test]
    fn the_session_is_somebodys_by_the_mark_or_by_the_pid_of_one_that_lives() {
        let lives = |pid| pid < 10;
        assert!(!has_the_session(None, None, lives));
        assert!(has_the_session(Some(1), None, lives));
        assert!(has_the_session(None, Some(1), lives));
        assert!(has_the_session(Some(10), Some(1), lives));
        assert!(!has_the_session(Some(10), Some(11), lives));
    }

    /// A pid published for us is believed only of our own program. Mutation: the name not
    /// asked.
    #[test]
    fn another_program_is_no_copy_of_ours() {
        let id = "com.extollit.scribobulate.test.foreign";
        let mut other = Command::new("ping");
        other.args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null());
        let other = Copy(other.spawn().unwrap());
        let _published = sessions::platform::win32::testing::publish_as(id, other.id());
        assert!(!runs_off_the_bus(id));
    }

    /// Stop every thread of `copy`: it keeps its name and answers nothing, as one that is
    /// ending does.
    fn freeze(copy: &Child) {
        #[link(name = "ntdll")]
        extern "system" {
            fn NtSuspendProcess(process: *mut std::ffi::c_void) -> i32;
        }
        // SAFETY: the child's own handle, open for as long as `copy` lives.
        assert_eq!(unsafe { NtSuspendProcess(copy.as_raw_handle().cast()) }, 0);
    }

    /// TDD 8.7a: a launch made while a killed copy is still ending waits for that, and is
    /// the running copy. Mutation: no `wait_for_release` in `attempt`, and the launch waits
    /// 25 seconds for an answer and goes on alone.
    ///
    #[test]
    fn a_copy_that_is_ending_is_waited_for_and_replaced() {
        let id = "com.extollit.scribobulate.test.ending";
        let mut copy = copy_of(id);
        let held = now_ending(&copy, id);
        // Before the thread: one that starts late would measure less than the sleep below.
        let started = Instant::now();
        let next = std::thread::spawn(move || (copy_of(id), started.elapsed()));
        let ending = UNKNOWN_PATIENCE + Duration::from_millis(500);
        std::thread::sleep(ending);
        copy.end();
        drop(held);
        let (mut next, took) = next.join().expect("the next launch is the running copy");
        next.end();
        assert!(took >= ending && took < Duration::from_secs(20), "{took:?}");
    }

    /// The bus hears of an end only after it, so a wait for the copy that ended goes on until
    /// it has. Mutation: the time an unknown owner gets counted from the wait's start.
    #[test]
    fn an_owner_that_has_ended_gets_its_time_from_then() {
        let id = "com.extollit.scribobulate.test.heardlate";
        let mut copy = copy_of(id);
        let held = now_ending(&copy, id);
        let connection = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE).unwrap();
        let owned = std::thread::spawn(move || {
            wait_for_release(&connection, id);
            bus::ask::<bool>(&connection, "NameHasOwner", &(id,).to_variant())
        });
        std::thread::sleep(UNKNOWN_PATIENCE + Duration::from_millis(500));
        drop(held);
        // The bus hears of it.
        std::thread::sleep(Duration::from_millis(700));
        copy.end();
        assert_eq!(owned.join().unwrap(), Some(false));
    }

    /// Only a copy that ends, or that cannot be known, is waited for. Mutation: any other
    /// arm of `patience`.
    #[test]
    fn a_running_copy_is_never_waited_for() {
        assert_eq!(patience(Some(std::process::id())), None);
        assert_eq!(patience(None), Some(UNKNOWN_PATIENCE));
        let id = "com.extollit.scribobulate.test.patience";
        let mut copy = copy_of(id);
        assert_eq!(patience(Some(copy.id())), None);
        let connection = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE).unwrap();
        let started = Instant::now();
        wait_for_release(&connection, id);
        assert!(started.elapsed() < UNKNOWN_PATIENCE / 2, "published");
        // Nor is its name taken from it when it has not said which process it is, however
        // long it has been waited for.
        let _unknown = sessions::platform::win32::testing::publish_as(id, 0);
        let started = Instant::now();
        wait_for_release(&connection, id);
        assert!(started.elapsed() >= UNKNOWN_PATIENCE);
        let owned = bus::ask::<bool>(&connection, "NameHasOwner", &(id,).to_variant());
        assert_eq!(owned, Some(true));
        let ending = Ending::of(&mut copy.0);
        assert_eq!(patience(Some(copy.id())), Some(ENDING_PATIENCE));
        drop(ending);
        copy.end();
        assert_eq!(patience(Some(copy.id())), Some(UNKNOWN_PATIENCE), "over");
    }
}

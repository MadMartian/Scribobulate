//! Claiming application IDs on a real session bus (TDD 8.22), with every launch made by a
//! second process. Run through `scripts/gtk-run.sh`, which provides the bus.

use std::cell::{Cell, OnceCell, RefCell};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use gio::prelude::*;
use gio::subclass::prelude::*;
use sessions::identity::{deliver, ClaimError, RemoteAction};
use sessions::platform::bus::{ask, Identity};
use sessions::SessionName;

const ACTION: &str = "update-failed";
/// Set in the second process: `<application id>|<what to send>`.
const LAUNCH: &str = "SESSIONS_TEST_LAUNCH";

mod imp {
    use super::*;

    /// An application that records what reaches it, as `GtkApplication` does more with.
    #[derive(Default)]
    pub struct Recorder {
        pub seen: RefCell<Vec<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Recorder {
        const NAME: &'static str = "SessionsTestRecorder";
        type Type = super::Recorder;
        type ParentType = gio::Application;
    }

    impl ObjectImpl for Recorder {}

    impl ApplicationImpl for Recorder {
        fn before_emit(&self, data: &glib::Variant) {
            let data = glib::VariantDict::new(Some(data));
            if let Ok(Some(token)) = data.lookup::<String>("activation-token") {
                self.note(format!("token {token}"));
            }
        }
        fn activate(&self) {
            self.note("activate".to_owned());
        }
        fn open(&self, files: &[gio::File], hint: &str) {
            let names: Vec<_> = files.iter().filter_map(FileExt::basename).collect();
            self.note(format!("open {names:?} {hint}"));
        }
    }

    impl Recorder {
        pub fn note(&self, what: String) {
            self.seen.borrow_mut().push(what);
        }
    }
}

glib::wrapper! {
    pub struct Recorder(ObjectSubclass<imp::Recorder>)
        @extends gio::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

/// This process as a running copy of the everyday session, and the means to move it.
struct Copy {
    context: glib::MainContext,
    app: Recorder,
    identity: RefCell<Identity>,
    base: String,
}

fn name(raw: &str) -> SessionName {
    SessionName::parse(raw).expect("a valid name")
}

/// GLib registers objects from one thread at a time in an application, and two tests doing
/// so at once raise a critical, which ends the program: they take turns.
static ONE_COPY: Mutex<()> = Mutex::new(());

/// Run `body` against a running copy whose IDs are this test's alone.
fn with_copy(case: &str, body: impl FnOnce(&Copy)) {
    with_copy_flagged(case, gio::ApplicationFlags::HANDLES_OPEN, body);
}

fn with_copy_flagged(case: &str, flags: gio::ApplicationFlags, body: impl FnOnce(&Copy)) {
    if cfg!(target_os = "macos") {
        eprintln!("SKIPPED [TDD 8.22]: macOS has no session bus; `platform::mac` holds names");
        return;
    }
    let _turn = ONE_COPY.lock().unwrap_or_else(PoisonError::into_inner);
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let base = format!("org.example.sessions.t{}_{case}", std::process::id());
            let app: Recorder = glib::Object::builder()
                .property("application-id", &base)
                .property("flags", flags)
                .build();
            let action = gio::SimpleAction::new(ACTION, Some(glib::VariantTy::STRING));
            let to = app.downgrade();
            action.connect_activate(move |_, word| {
                if let Some(app) = to.upgrade() {
                    let word = word.and_then(glib::Variant::str).unwrap_or("none");
                    app.imp().note(format!("told {word}"));
                }
            });
            app.add_action(&action);
            app.register(gio::Cancellable::NONE)
                .expect("a session bus: run through scripts/gtk-run.sh");
            assert!(!app.is_remote(), "precondition");
            // Never finalized: finalizing a gtk-rs application that was never run panics.
            std::mem::forget(app.clone());
            let remote = RemoteAction {
                name: ACTION,
                parameter: Some(glib::VariantTy::STRING.to_owned()),
            };
            let to = app.clone();
            let identity = Identity::new(app.upcast_ref(), &base, vec![remote], move |delivery| {
                deliver(to.upcast_ref(), delivery);
            });
            body(&Copy {
                context: context.clone(),
                app,
                identity: RefCell::new(identity),
                base,
            });
        })
        .expect("the context is this thread's");
}

impl Copy {
    fn id(&self, session: Option<&str>) -> String {
        sessions::name::app_id_for(&self.base, session.map(name).as_ref())
    }

    fn move_to(&self, session: Option<&str>) {
        self.identity
            .borrow_mut()
            .claim(session.map(name).as_ref())
            .expect("free")
            .commit();
    }

    fn turn_until(&self, what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < deadline, "never: {what}");
            if !self.context.iteration(false) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// Launch a second process for `session` asking `what`: whether it joined this one.
    fn launch(&self, session: Option<&str>, what: &str) -> bool {
        let mut child = Command::new(std::env::current_exe().expect("this test binary"))
            .args(["--exact", "the_second_process", "--nocapture"])
            .env(LAUNCH, format!("{}|{what}", self.id(session)))
            .stdout(Stdio::piped())
            .spawn()
            .expect("the second process starts");
        self.turn_until("the second process ends", || {
            child.try_wait().expect("waited for").is_some()
        });
        let out = child.wait_with_output().expect("its output");
        assert!(out.status.success(), "{out:?}");
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(said.contains("joined") != said.contains("alone"), "{said}");
        said.contains("joined")
    }

    /// Everything recorded, once `expected` entries have been.
    fn heard(&self, expected: usize) -> Vec<String> {
        self.turn_until("it all arrives", || {
            self.app.imp().seen.borrow().len() >= expected
        });
        self.app.imp().seen.take()
    }

    /// Exactly `session`'s ID reaches this copy, of those in `every`.
    fn answers_only_to(&self, session: Option<&str>, every: &[Option<&str>]) {
        for &other in every {
            let joined = self.launch(other, "activate");
            assert_eq!(joined, other == session, "launch for {other:?}");
            if joined {
                assert_eq!(self.heard(1), ["activate"]);
            }
        }
    }
}

/// Not a test of its own: what a second process does, when [`Copy::launch`] starts it.
#[test]
fn the_second_process() {
    let Ok(launch) = std::env::var(LAUNCH) else {
        return;
    };
    let (id, what) = launch.split_once('|').expect("id|what");
    let app = gio::Application::new(Some(id), gio::ApplicationFlags::HANDLES_OPEN);
    app.register(gio::Cancellable::NONE).expect("registers");
    if !app.is_remote() {
        println!("alone");
        return;
    }
    println!("joined");
    match what {
        "open" => app.open(&[gio::File::for_path("/nowhere/a.md")], "hint"),
        "told" => app.activate_action(ACTION, Some(&"approval".to_variant())),
        _ => app.activate(),
    }
    app.dbus_connection()
        .expect("a bus")
        .flush_sync(gio::Cancellable::NONE)
        .expect("sent");
}

fn claim_error(copy: &Copy, session: Option<&str>) -> Option<ClaimError> {
    copy.identity
        .borrow_mut()
        .claim(session.map(name).as_ref())
        .err()
}

/// Claim `session`'s ID and give it straight back.
fn abandon(copy: &Copy, session: Option<&str>) {
    drop(
        copy.identity
            .borrow_mut()
            .claim(session.map(name).as_ref())
            .expect("free"),
    );
}

/// A connection of its own, as another process has.
fn another_connection() -> gio::DBusConnection {
    let address = gio::dbus_address_get_for_bus_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .expect("the session bus's address");
    gio::DBusConnection::for_address_sync(
        &address,
        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None,
        gio::Cancellable::NONE,
    )
    .expect("connects")
}

/// Mutation: a proxy that hands nothing on, or a commit that releases nothing.
#[test]
fn a_launch_for_the_new_name_reaches_this_copy_and_one_for_the_old_does_not() {
    with_copy("moved", |copy| {
        assert!(!copy.launch(Some("Vet notes"), "activate"), "not yet");
        copy.move_to(Some("Vet notes"));

        assert!(copy.launch(Some("vet NOTES"), "open"));
        assert_eq!(copy.heard(1), [r#"open ["a.md"] hint"#]);
        assert!(copy.launch(Some("Vet notes"), "activate"));
        assert_eq!(copy.heard(1), ["activate"]);
        assert!(copy.launch(Some("Vet notes"), "told"));
        assert_eq!(copy.heard(1), ["told approval"]);

        assert!(!copy.launch(None, "activate"), "the old name is given up");
        assert!(
            !copy.launch(Some("vet_notes"), "activate"),
            "another session"
        );

        // The name is released before its proxy goes: no turn of the loop between these.
        let given_up = (copy.id(Some("Vet notes")),).to_variant();
        copy.move_to(Some("two"));
        let owned = ask::<bool>(&another_connection(), "NameHasOwner", &given_up);
        assert_eq!(owned, Some(false));
    });
}

/// What carries the right to come to the front reaches the application's class. Mutation:
/// `deliver` without the class's `before_emit`, or a proxy that keeps no platform data.
#[test]
fn the_senders_platform_data_reaches_the_application() {
    with_copy("data", |copy| {
        copy.move_to(Some("work"));
        let id = copy.id(Some("work"));
        let data = glib::VariantDict::new(None);
        data.insert("activation-token", "abc");
        let path = format!("/{}", id.replace('.', "/"));
        another_connection().call(
            Some(&id),
            &path,
            "org.freedesktop.Application",
            "Activate",
            Some(&glib::Variant::tuple_from_iter([data.end()])),
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::Cancellable::NONE,
            |answer| {
                answer.expect("taken");
            },
        );
        assert_eq!(copy.heard(2), ["token abc", "activate"]);
    });
}

/// Mutation: a claim that takes a held name anyway, or lets go of the one held first.
#[test]
fn a_held_name_is_refused_and_nothing_changes() {
    with_copy("held", |copy| {
        let holder = another_connection();
        let held = copy.id(Some("work"));
        assert_eq!(
            ask::<u32>(&holder, "RequestName", &(&held, 0u32).to_variant()),
            Some(1),
            "precondition"
        );
        let refused = claim_error(copy, Some("work"));
        assert_eq!(refused, Some(ClaimError::Held));
        copy.answers_only_to(None, &[None]);
        assert_eq!(
            ask::<bool>(&holder, "NameHasOwner", &(&held,).to_variant()),
            Some(true)
        );

        ask::<u32>(&holder, "ReleaseName", &(&held,).to_variant());
        copy.move_to(Some("work"));
        copy.answers_only_to(Some("work"), &[None, Some("work")]);

        // The first name, taken by another meanwhile, is refused in the same way.
        let first = copy.id(None);
        ask::<u32>(&holder, "RequestName", &(&first, 0u32).to_variant());
        assert_eq!(claim_error(copy, None), Some(ClaimError::Held));
        copy.answers_only_to(Some("work"), &[Some("work")]);
    });
}

/// A claim runs on the thread that draws the windows. Mutation: a proxy without
/// `IS_SERVICE`, which becomes a remote of the holder and waits for it to describe itself.
#[test]
fn a_name_held_by_a_frozen_process_is_refused_at_once() {
    with_copy("frozen", |copy| {
        let holder = another_connection();
        // Takes every call and answers none.
        holder.add_filter(|_, message, incoming| {
            let call = message.message_type() == gio::DBusMessageType::MethodCall;
            (!(incoming && call)).then(|| message.clone())
        });
        let held = copy.id(Some("work"));
        ask::<u32>(&holder, "RequestName", &(&held, 0u32).to_variant());

        let started = Instant::now();
        let refused = claim_error(copy, Some("work"));

        assert_eq!(refused, Some(ClaimError::Held));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "waited {:?}",
            started.elapsed()
        );
    });
}

/// Mutation: going back by registering a second application under the first name, or a
/// commit that leaves a proxy's objects exported.
#[test]
fn names_can_be_changed_again_and_again() {
    with_copy("chain", |copy| {
        let every = [None, Some("one"), Some("two"), Some("six")];
        for session in [
            Some("one"),
            Some("two"),
            Some("six"),
            None,
            Some("one"),
            Some("two"),
            Some("one"),
        ] {
            copy.move_to(session);
            copy.answers_only_to(session, &every);
        }
        // The same name in other capitals is the same ID: nothing to do.
        copy.move_to(Some("ONE"));
        copy.answers_only_to(Some("one"), &every);
    });
}

/// Mutation: no `Drop` for `Claim`.
#[test]
fn an_abandoned_claim_leaves_nothing_behind() {
    with_copy("abandoned", |copy| {
        abandon(copy, Some("work"));
        copy.answers_only_to(None, &[None, Some("work")]);
        abandon(copy, Some("work"));
        copy.move_to(Some("home"));
        abandon(copy, None);
        copy.answers_only_to(Some("home"), &[None, Some("home"), Some("work")]);
    });
}

/// The object path GLib exports `id` under.
fn object_path(id: &str) -> String {
    format!("/{}", id.replace('.', "/"))
}

/// Send `member` to `id` as another process would, and leave it queued here: received by
/// the connection, and not dispatched.
fn queue(id: &str, interface: &str, member: &str, body: glib::Variant) {
    let sender = another_connection();
    let message =
        gio::DBusMessage::new_method_call(Some(id), &object_path(id), Some(interface), member);
    message.set_flags(gio::DBusMessageFlags::NO_REPLY_EXPECTED);
    message.set_body(&body);
    sender
        .send_message(&message, gio::DBusSendMessageFlags::NONE)
        .expect("sent");
    sender.flush_sync(gio::Cancellable::NONE).expect("flushed");
    // A round trip on this process's own connection after the bus has routed the call.
    ask::<bool>(&sender, "NameHasOwner", &(id,).to_variant());
    std::thread::sleep(Duration::from_millis(200));
}

fn no_data() -> glib::Variant {
    glib::VariantDict::new(None).end()
}

fn queue_activate(id: &str) {
    let body = glib::Variant::tuple_from_iter([no_data()]);
    queue(id, "org.freedesktop.Application", "Activate", body);
}

impl Copy {
    /// Handle all that is queued, and the dropping of what was given up.
    fn settle(&self) {
        let until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < until {
            if !self.context.iteration(false) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

/// A launch already sent to a name, and not handled yet, is not lost by giving the name up
/// (TDD 8.22). Mutation: a proxy dropped at once.
#[test]
fn what_was_queued_for_a_name_given_up_is_still_delivered() {
    with_copy("queued", |copy| {
        for (held, next) in [(None, Some("one")), (Some("one"), Some("two"))] {
            copy.move_to(held);
            queue_activate(&copy.id(held));
            copy.move_to(next);
            assert_eq!(copy.heard(1), ["activate"], "{held:?}");
        }
        // And for a claim abandoned.
        copy.settle();
        let held = copy.id(Some("six"));
        {
            let mut identity = copy.identity.borrow_mut();
            let claim = identity.claim(Some(&name("six"))).expect("free");
            queue_activate(&held);
            drop(claim);
        }
        assert_eq!(copy.heard(1), ["activate"]);
    });
}

/// A name taken up again while its proxy still waits to be dropped is answered to, by the
/// same proxy or another. Mutation: a claim that registers a second proxy under a path
/// still exported.
#[test]
fn a_name_is_claimed_again_before_the_old_proxy_is_dropped() {
    with_copy("again", |copy| {
        copy.move_to(Some("one"));
        // No turn of the main loop between these.
        copy.move_to(Some("two"));
        copy.move_to(Some("one"));
        copy.settle();
        copy.answers_only_to(Some("one"), &[None, Some("one"), Some("two")]);
        abandon(copy, Some("two"));
        copy.move_to(Some("two"));
        copy.settle();
        copy.answers_only_to(Some("two"), &[Some("one"), Some("two")]);
    });
}

/// A claim committed from inside a delivery that came through the name it gives up: the
/// proxy delivering is freed afterwards, not under GLib's feet (run under Valgrind to see
/// it). A second turn of the main loop inside the delivery, as a dialog's, drops nothing
/// either. Mutation: a `let_go` that drops the proxy at once, or a sweep that takes one
/// that is delivering.
#[test]
fn a_move_made_from_inside_a_delivery_is_safe() {
    let context = glib::MainContext::new();
    let _turn = ONE_COPY.lock().unwrap_or_else(PoisonError::into_inner);
    if cfg!(target_os = "macos") {
        eprintln!("SKIPPED [TDD 8.22]: macOS has no session bus");
        return;
    }
    context
        .with_thread_default(|| {
            let base = format!("org.example.sessions.t{}_inside", std::process::id());
            let app: Recorder = glib::Object::builder()
                .property("application-id", &base)
                .property("flags", gio::ApplicationFlags::HANDLES_OPEN)
                .build();
            app.register(gio::Cancellable::NONE).expect("a session bus");
            std::mem::forget(app.clone());
            let slot: Rc<OnceCell<RefCell<Identity>>> = Rc::default();
            let moves = Rc::new(Cell::new(0));
            let remote = RemoteAction {
                name: ACTION,
                parameter: Some(glib::VariantTy::STRING.to_owned()),
            };
            let (to, moved, turn) = (Rc::downgrade(&slot), moves.clone(), context.clone());
            let identity = Identity::new(app.upcast_ref(), &base, vec![remote], move |_| {
                let slot = to.upgrade().expect("still there");
                let next = if moved.get() == 0 { "two" } else { "six" };
                let identity = slot.get().expect("set");
                identity
                    .borrow_mut()
                    .claim(Some(&name(next)))
                    .expect("free")
                    .commit();
                for _ in 0..20 {
                    turn.iteration(false);
                }
                moved.set(moved.get() + 1);
            });
            assert!(slot.set(RefCell::new(identity)).is_ok());
            let identity = slot.get().expect("set");
            identity
                .borrow_mut()
                .claim(Some(&name("one")))
                .expect("free")
                .commit();

            // Through an action, then through the application's own interface.
            let id = |session| sessions::name::app_id_for(&base, Some(&name(session)));
            let word = "x".to_variant().to_variant();
            let body = glib::Variant::tuple_from_iter([
                ACTION.to_variant(),
                glib::Variant::array_from_iter::<glib::Variant>([word]),
                no_data(),
            ]);
            queue(
                &id("one"),
                "org.freedesktop.Application",
                "ActivateAction",
                body,
            );
            let deadline = Instant::now() + Duration::from_secs(20);
            while moves.get() < 1 && Instant::now() < deadline {
                context.iteration(false);
            }
            queue_activate(&id("two"));
            while moves.get() < 2 && Instant::now() < deadline {
                context.iteration(false);
            }
            for _ in 0..50 {
                context.iteration(false);
            }
            assert_eq!(moves.get(), 2);
        })
        .expect("the context is this thread's");
}

/// A `--new-instance` copy holds no name: a claim asks the bus, its application ID
/// included, and what it claims reaches it. Mutation: `Identity::new` taking the ID for
/// held whatever the flags.
#[test]
fn a_copy_that_holds_no_name_claims_its_own_like_any_other() {
    let flags = gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::NON_UNIQUE;
    with_copy_flagged("beside", flags, |copy| {
        let holder = another_connection();
        let taken = (&copy.base, 0u32).to_variant();
        assert_eq!(
            ask::<u32>(&holder, "RequestName", &taken),
            Some(1),
            "precondition"
        );
        assert_eq!(claim_error(copy, None), Some(ClaimError::Held));
        ask::<u32>(&holder, "ReleaseName", &(&copy.base,).to_variant());
        copy.move_to(None);
        copy.answers_only_to(None, &[None]);
        copy.move_to(Some("one"));
        copy.answers_only_to(Some("one"), &[None, Some("one")]);
    });
}

/// The process given the right to come to the front follows the name (TDD 8.22).
/// Mutation: a commit that publishes nothing, or a claim that leaves its pid published.
#[test]
fn the_published_process_follows_the_name() {
    if !cfg!(windows) {
        eprintln!("SKIPPED [TDD 8.22]: a process is published on Windows alone");
        return;
    }
    with_copy("published", |copy| {
        let mut identity = copy.identity.borrow_mut();
        let claim = identity.claim(Some(&name("work"))).expect("free");
        let claimed = published(&copy.id(Some("work")));
        assert_eq!(claimed, Some(std::process::id()), "claimed");
        drop(claim);
        drop(identity);
        assert_eq!(published(&copy.id(Some("work"))), None, "abandoned");
        copy.move_to(Some("home"));
        assert_eq!(published(&copy.id(Some("home"))), Some(std::process::id()));
        copy.move_to(Some("work"));
        assert_eq!(published(&copy.id(Some("home"))), None, "given up");
        assert_eq!(published(&copy.id(Some("work"))), Some(std::process::id()));
    });
}

#[cfg(windows)]
fn published(id: &str) -> Option<u32> {
    sessions::platform::win32::primary_pid(id)
}

#[cfg(not(windows))]
fn published(_id: &str) -> Option<u32> {
    None
}

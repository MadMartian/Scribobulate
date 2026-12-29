//! The running copy's side of a second launch: it listens, answers and acts, and stops the
//! moment it can no longer act. Why it must is in the parent module's header; what is said
//! on the wire is defined there, for both ends.

use super::{CONFIRMED_TAG, FAILED_UPDATE, MAX_MESSAGE_BYTES, PROTOCOL_TAG, READY, TAKEN};
use gtk::gio;
use gtk::prelude::*;
use gtk::{glib, Application};
use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::rc::Rc;

/// Serve launches on `sock_path` for as long as `app` runs.
pub(super) fn listen(app: &gio::Application, sock_path: &Path) -> Option<Rc<Reception>> {
    let service = gio::SocketService::new();
    let address = gio::UnixSocketAddress::new(sock_path);
    if let Err(e) = service.add_address(
        &address,
        gio::SocketType::Stream,
        gio::SocketProtocol::Default,
        None::<&glib::Object>,
    ) {
        log::warn!(
            "single-instance: cannot listen on {}: {e}",
            sock_path.display()
        );
        return None;
    }
    // Belt-and-braces alongside `ensure_private_dir`: that directory is the
    // actual access-control boundary (nobody else can even resolve a path
    // into it), but narrowing the socket's own mode costs nothing and means
    // it is never world-connectable even if it somehow ends up somewhere
    // less private than expected. QA finding R1-S02 was that the previous
    // version of this code discarded a failure here (`let _ = ...`), so the
    // socket could stay world-connectable permanently with nothing logged.
    // This version treats that failure the same as a failed `add_address`
    // above: tear the listener down and fall back to an independent launch
    // rather than serve on a socket whose permissions could not be confirmed.
    if let Err(e) = std::fs::set_permissions(sock_path, std::fs::Permissions::from_mode(0o600)) {
        log::warn!(
            "single-instance: cannot narrow {} to owner-only: {e}; launching independently",
            sock_path.display()
        );
        service.stop();
        service.close();
        let _ = std::fs::remove_file(sock_path);
        return None;
    }

    let reception = Rc::new(Reception::new(service));
    // Weak: the service, which the reception owns, owns this handler.
    let to = Rc::downgrade(&reception);
    reception.service.connect_incoming(glib::clone!(
        #[weak]
        app,
        #[upgrade_or]
        true,
        move |_service, connection, _| {
            // Belt-and-braces alongside the owner-only rendezvous directory:
            // confirming the credential the KERNEL attaches to this specific
            // connection does not depend on the directory still being what we
            // think it is by the time this fires, and costs one syscall.
            if !peer_is_us(connection) {
                log::warn!("single-instance: rejecting a connection from a different local user");
                let _ = connection.close(gio::Cancellable::NONE);
                return true;
            }
            if let Some(reception) = to.upgrade() {
                reception.receive(&app, connection);
            }
            // Handled; no other handler should see this connection.
            true
        }
    ));
    let ending = Rc::clone(&reception);
    app.connect_shutdown(move |_| ending.end());
    reception.service.start();
    Some(reception)
}

/// Whether this process can serve a launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// It is starting up, or shows a window.
    Open,
    /// Its last window has gone. It is about to end, unless a file is still being read.
    NoWindowLeft,
    /// Its main loop is over: nothing it is asked now can be done.
    Ended,
}

/// The primary's side of every launch it has not answered yet.
pub(super) struct Reception {
    service: gio::SocketService,
    stage: Cell<Stage>,
    /// Whoever has connected and has not been answered.
    unanswered: RefCell<Vec<gio::SocketConnection>>,
    /// What those that came at [`Stage::NoWindowLeft`] said; `None` is the question.
    waiting: RefCell<Vec<(gio::SocketConnection, Option<Vec<u8>>)>>,
}

impl Reception {
    fn new(service: gio::SocketService) -> Self {
        Self {
            service,
            stage: Cell::new(Stage::Open),
            unanswered: RefCell::default(),
            waiting: RefCell::default(),
        }
    }

    /// Follow `app`'s windows, which say whether it is about to end.
    pub(super) fn watch_windows(self: &Rc<Self>, app: &Application) {
        let to = Rc::downgrade(self);
        app.connect_window_added(move |app, _| {
            if let Some(reception) = to.upgrade() {
                reception.window_opened(app.upcast_ref());
            }
        });
        let to = Rc::downgrade(self);
        app.connect_window_removed(move |app, _| {
            if let Some(reception) = to.upgrade() {
                if app.windows().is_empty() && reception.stage.get() == Stage::Open {
                    reception.stage.set(Stage::NoWindowLeft);
                }
            }
        });
    }

    fn window_opened(self: &Rc<Self>, app: &gio::Application) {
        if self.stage.get() != Stage::NoWindowLeft {
            return;
        }
        self.stage.set(Stage::Open);
        // Not from here: serving a launch may build a window, and one is being built.
        let (reception, app) = (Rc::clone(self), app.clone());
        glib::MainContext::default().spawn_local(async move {
            for (connection, said) in reception.waiting.take() {
                reception.hear(&app, &connection, said);
            }
        });
    }

    /// Read what a new `connection` has to say, then see to it.
    fn receive(self: &Rc<Self>, app: &gio::Application, connection: &gio::SocketConnection) {
        self.unanswered.borrow_mut().push(connection.clone());
        // `GSocketService` drops its reference as soon as its handler returns, so the
        // connection has to be owned by the async read.
        let (reception, app, connection) = (Rc::clone(self), app.clone(), connection.clone());
        glib::MainContext::default().spawn_local(async move {
            match read_bounded_line(connection.input_stream()).await {
                Ok(said) => reception.hear(&app, &connection, said),
                Err(e) => {
                    log::warn!("single-instance: read failed: {e}");
                    reception.hang_up(&connection);
                }
            }
        });
    }

    /// See to what `connection` said, `None` being the question whether anyone is there.
    fn hear(
        &self,
        app: &gio::Application,
        connection: &gio::SocketConnection,
        said: Option<Vec<u8>>,
    ) {
        // A launch by an older build has gone, sure of having been served, and cannot be
        // told to ask again. So it is served whenever that is possible at all.
        let unconfirmed = said
            .as_deref()
            .is_some_and(|line| !line.starts_with(CONFIRMED_TAG.as_bytes()));
        match self.stage.get() {
            Stage::NoWindowLeft if !unconfirmed => {
                self.waiting.borrow_mut().push((connection.clone(), said));
                return;
            }
            Stage::Ended => {
                if unconfirmed {
                    log::warn!("single-instance: a launch by an older build came too late");
                }
                self.hang_up(connection);
                return;
            }
            Stage::Open | Stage::NoWindowLeft => {}
        }
        match said {
            None => {
                reply(connection, READY);
            }
            Some(line) if unconfirmed || reply(connection, TAKEN) => dispatch(app, &line),
            Some(_) => log::info!("single-instance: a launch gave up waiting; not serving it"),
        }
        self.hang_up(connection);
    }

    fn hang_up(&self, connection: &gio::SocketConnection) {
        self.unanswered.borrow_mut().retain(|c| c != connection);
        let _ = connection.close(gio::Cancellable::NONE);
    }

    /// Take nobody from now on: whoever is listening for an answer hears at once that there
    /// is none, and whoever comes later finds nobody listening.
    ///
    /// The socket's file stays until the lock is about to be released, which is how a
    /// launch tells this from a holder that never listened ([`Unserved`]).
    pub(super) fn end(&self) {
        if self.stage.replace(Stage::Ended) == Stage::Ended {
            return;
        }
        self.service.stop();
        self.service.close();
        self.waiting.take();
        for connection in self.unanswered.take() {
            // Not `close`, which a read in progress would refuse.
            let _ = connection.socket().shutdown(true, true);
        }
        log::info!("single-instance: ending; the next launch takes over");
    }
}

/// Send `answer`; `false` when nobody is at the other end any more.
fn reply(connection: &gio::SocketConnection, answer: &[u8]) -> bool {
    connection
        .socket()
        .send(answer, gio::Cancellable::NONE)
        .is_ok_and(|sent| sent == answer.len())
}

/// Whether the peer at the far end of `connection` is running as this same
/// local user.
///
/// `getpeereid` reads the credential the *kernel* attached to the connection
/// at `connect()` time — a peer cannot spoof it by sending anything on the
/// wire. QA finding R1-S01 asked for exactly this ("no LOCAL_PEERCRED, no
/// getpeereid, no token beyond `PROTOCOL_TAG`, which is a public constant").
fn peer_is_us(connection: &gio::SocketConnection) -> bool {
    let fd = connection.socket().as_raw_fd();
    let mut euid: libc::uid_t = 0;
    let mut egid: libc::gid_t = 0;
    // SAFETY: `fd` is the live, connected AF_UNIX socket backing `connection`
    // for the duration of this call, and the two out-parameters are valid,
    // correctly-typed stack locations for `getpeereid` to write through.
    let ok = unsafe { libc::getpeereid(fd, &mut euid, &mut egid) } == 0;
    ok && euid == unsafe { libc::getuid() }
}

/// Read up to a newline or [`MAX_MESSAGE_BYTES`], whichever comes first.
///
/// `DataInputStream::read_line` grows its internal buffer without a
/// documented size cap while it searches for the delimiter, so it is not
/// safe to hand a peer that might never send one (QA finding R1-S01,
/// sub-point (c)). This reads fixed-size chunks off the raw stream instead
/// and stops the moment the budget is exhausted, returning an error the
/// caller logs and treats as a dropped connection — never partial data.
async fn read_bounded_line(stream: gio::InputStream) -> Result<Option<Vec<u8>>, glib::Error> {
    let mut buf = Vec::new();
    loop {
        let chunk = stream
            .read_bytes_future(4096, glib::Priority::DEFAULT)
            .await?;
        if chunk.is_empty() {
            // Zero-length read is GIO's EOF signal.
            return Ok(if buf.is_empty() { None } else { Some(buf) });
        }
        for &byte in chunk.as_ref() {
            if byte == b'\n' {
                return Ok(Some(buf));
            }
            buf.push(byte);
            if buf.len() > MAX_MESSAGE_BYTES {
                return Err(glib::Error::new(
                    gio::IOErrorEnum::InvalidData,
                    "forwarded message exceeded the length limit",
                ));
            }
        }
    }
}

/// Turn one forwarded line into the same `open`/`activate` emission GIO's D-Bus
/// path produces on Linux, so both platforms converge on `app/setup.rs`'s
/// handlers with identical inputs.
fn dispatch(app: &gio::Application, line: &[u8]) {
    let Ok(text) = std::str::from_utf8(line) else {
        log::warn!("single-instance: ignoring non-UTF-8 message");
        return;
    };
    let text = text.trim_end_matches(['\r', '\n']);
    let Some(payload) = text
        .strip_prefix(CONFIRMED_TAG)
        .or_else(|| text.strip_prefix(PROTOCOL_TAG))
    else {
        log::warn!("single-instance: ignoring message with an unrecognised protocol tag");
        return;
    };

    let mut files = Vec::new();
    let mut rejected = 0usize;
    let mut total = 0usize;
    let mut told = None;
    for uri in payload.split_whitespace() {
        if let Some(word) = uri.strip_prefix(FAILED_UPDATE) {
            told = Some(word);
            continue;
        }
        total += 1;
        // Only local files. The peer is same-uid-verified (`peer_is_us`) and
        // reachable only through the owner-only rendezvous directory, but
        // `open` would otherwise happily be pointed at a remote URI — the
        // same containment reflex `links.rs` applies to document resources,
        // applied to the process's other input surface.
        if is_local_file_uri(uri) {
            files.push(gio::File::for_uri(uri));
        } else {
            rejected += 1;
            log::warn!("single-instance: ignoring non-local-file URI in forwarded arguments");
        }
    }

    if let Some(word) = told {
        crate::app::report_failed_update(app, word);
        // The launch was an installer's, to say this and open nothing: a new window would
        // cover the notice (TDD 32.18).
        let has_window = app
            .downcast_ref::<gtk::Application>()
            .is_some_and(|app| !app.windows().is_empty());
        if total == 0 && has_window {
            return;
        }
    }

    if total == 0 {
        // A genuinely bare re-launch: no arguments were forwarded at all.
        // `on_activate` already distinguishes this from a first activation
        // by "windows exist", so it opens a fresh document rather than
        // replaying the saved session.
        // Nothing is done to the cold-start latch here, deliberately. A line forcing it
        // "not a cold start" stood here and was a TEST hook
        // (`coldstart::force_for_test`) on the shipping forwarding path: gated
        // `cfg(all(test, feature = ...))`, so it compiled in no library build and broke
        // the macOS build outright. No Linux gate could see it — this file is
        // `cfg(target_os = "macos")`, so the compiler that rejects it never runs here.
        //
        // Leaving the latch alone is correct under BOTH orderings, which is why no
        // production substitute is needed either:
        //   - Normally this process claimed at its own `activate`/`open`, which
        //     `g_application_run` emits before the main loop turns; this dispatch only
        //     ever runs from a `spawn_local` on that loop. So `claim()` already answers
        //     false and there is nothing to suppress.
        //   - If a forwarded message ever DID land first, claiming here restores the
        //     session exactly once and the primary's own activation then sees false.
        //     Forcing "not cold" in that order is the harmful choice: it would restore
        //     nothing at all.
        app.activate();
    } else if files.is_empty() {
        // QA finding R1-17: every forwarded argument was rejected. That is a
        // malformed (or hostile) message, not "no arguments" — falling
        // through to `activate()` here would let a peer supplying only
        // garbage URIs pop a blank window as if the user had asked for one.
        log::warn!(
            "single-instance: forwarded message carried {rejected} URI(s), all rejected; ignoring"
        );
    } else {
        // The empty hint is the non-interactive one: a forwarded command line
        // gets TDD 1.5/1.6's batch rule, not File ▸ Open's active-window rule.
        app.open(&files, "");
    }
}

/// Whether `uri` is a `file://` URI with no remote host component.
///
/// QA finding R1-S04: the previous check was `uri.starts_with("file://")`, a
/// prefix test that also accepts `file://some-host/share/x` — a URI naming a
/// REMOTE host, which `gio::File::for_uri` would then happily resolve as
/// such. A real scheme parse costs nothing extra and is the honest way to
/// express "local files only": accept an absent host (`file:///path`, the
/// normal form) or an explicit `localhost`, reject everything else.
fn is_local_file_uri(uri: &str) -> bool {
    let Ok(parsed) = glib::Uri::parse(uri, glib::UriFlags::NONE) else {
        return false;
    };
    if !parsed.scheme().eq_ignore_ascii_case("file") {
        return false;
    }
    matches!(
        parsed.host().as_deref(),
        None | Some("") | Some("localhost")
    )
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::super::{ask, hear_reply, Unserved};
    use super::*;
    use crate::docio::settle;
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream;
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
        let reception = listen(&app, &path).unwrap();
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
                while accepted.unanswered.borrow().is_empty() {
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
            let said = hear_reply(launch);
            assert!(
                matches!(&said, Err(Unserved::Leaving)) || said.as_deref() == Ok(b""),
                "launch {which} heard {said:?}"
            );
        }
        assert_eq!(
            ask(&path, Instant::now() + Duration::from_secs(10)),
            Err(Unserved::Leaving),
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
        let reception = listen(app.upcast_ref(), &path).unwrap();
        reception.watch_windows(&app);

        let starting = question(&path);
        assert!(settle(|| answered(&starting).is_some_and(|a| a == READY)));

        let window = gtk::ApplicationWindow::new(&app);
        let open = launch(&path, &format!("{CONFIRMED_TAG}\n"));
        assert!(settle(|| answered(&open).is_some_and(|a| a == TAKEN)));
        assert_eq!(served.get(), 1);

        window.destroy();
        let asking = question(&path);
        let sent = launch(&path, &format!("{CONFIRMED_TAG}\n"));
        assert!(settle(|| reception.waiting.borrow().len() == 2));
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
        assert!(settle(|| reception.waiting.borrow().len() == 1));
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
        let reception = listen(app.upcast_ref(), &path).unwrap();
        // Nothing turns the main loop between these two, as in a frozen process.
        drop(launch(&path, &format!("{CONFIRMED_TAG}\n")));
        let after = launch(&path, &format!("{CONFIRMED_TAG}\n"));
        assert!(settle(|| answered(&after).is_some_and(|a| a == TAKEN)));
        assert!(settle(|| reception.unanswered.borrow().is_empty()));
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
        let reception = listen(app.upcast_ref(), &path).unwrap();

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

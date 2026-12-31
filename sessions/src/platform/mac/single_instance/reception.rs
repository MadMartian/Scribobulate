//! The running copy's side of a second launch: it listens, answers and acts, and stops the
//! moment it can no longer act. Why it must is in the parent module's header; what is said
//! on the wire is defined there, for both ends.

use super::{Served, CONFIRMED_TAG, FAILED_UPDATE, MAX_MESSAGE_BYTES, PROTOCOL_TAG, READY, TAKEN};
use crate::platform::uri::is_local_file_uri;
use crate::reach::COME_FORWARD;
use gio::prelude::*;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::rc::Rc;

/// Serve launches on `sock_path` for as long as `app` runs.
pub(super) fn listen(
    app: &gio::Application,
    sock_path: &Path,
    served: Served,
) -> Option<Rc<Reception>> {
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

    let reception = Rc::new(Reception::new(service, served));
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
    // Weak: a reception a session has moved away from is gone, not kept by this.
    let ending = Rc::downgrade(&reception);
    app.connect_shutdown(move |_| {
        if let Some(reception) = ending.upgrade() {
            reception.end();
        }
    });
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
pub struct Reception {
    service: gio::SocketService,
    served: Served,
    stage: Cell<Stage>,
    /// Whoever has connected and has not been answered.
    unanswered: RefCell<Vec<gio::SocketConnection>>,
    /// What those that came at [`Stage::NoWindowLeft`] said; `None` is the question.
    waiting: RefCell<Vec<(gio::SocketConnection, Option<Vec<u8>>)>>,
}

impl Reception {
    fn new(service: gio::SocketService, served: Served) -> Self {
        Self {
            service,
            served,
            stage: Cell::new(Stage::Open),
            unanswered: RefCell::default(),
            waiting: RefCell::default(),
        }
    }

    /// Follow `app`'s windows, which say whether it is about to end. An application with
    /// no windows to follow (no `window-added` signal) never is.
    pub(super) fn watch_windows(self: &Rc<Self>, app: &gio::Application) {
        if glib::subclass::signal::SignalId::lookup("window-added", app.type_()).is_none() {
            return;
        }
        let to = Rc::downgrade(self);
        let owner = app.downgrade();
        app.connect_local("window-added", false, move |_| {
            if let (Some(reception), Some(app)) = (to.upgrade(), owner.upgrade()) {
                reception.window_opened(&app);
            }
            None
        });
        let to = Rc::downgrade(self);
        let owner = app.downgrade();
        app.connect_local("window-removed", false, move |_| {
            if let (Some(reception), Some(app)) = (to.upgrade(), owner.upgrade()) {
                if !(reception.served.has_window)(&app) && reception.stage.get() == Stage::Open {
                    reception.stage.set(Stage::NoWindowLeft);
                }
            }
            None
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
            Some(line) if unconfirmed || reply(connection, TAKEN) => {
                dispatch(app, self.served, &line)
            }
            Some(_) => log::info!("single-instance: a launch gave up waiting; not serving it"),
        }
        self.hang_up(connection);
    }

    fn hang_up(&self, connection: &gio::SocketConnection) {
        self.unanswered.borrow_mut().retain(|c| c != connection);
        let _ = connection.close(gio::Cancellable::NONE);
    }

    /// How many have connected and have not been answered.
    #[cfg(any(test, feature = "test-support"))]
    pub fn unanswered_count(&self) -> usize {
        self.unanswered.borrow().len()
    }

    /// How many are kept waiting for a window.
    #[cfg(any(test, feature = "test-support"))]
    pub fn waiting_count(&self) -> usize {
        self.waiting.borrow().len()
    }

    /// Take nobody from now on: whoever is listening for an answer hears at once that there
    /// is none, and whoever comes later finds nobody listening.
    ///
    /// The socket's file stays until the lock is about to be released, which is how a
    /// launch tells this from a holder that never listened ([`Unserved`]).
    pub fn end(&self) {
        if self.stop() {
            self.service.close();
            log::info!("single-instance: ending; the next launch takes over");
        }
    }

    /// [`end`](Self::end) for a copy that goes on under another name, whose main loop still
    /// waits on the socket: closed now, the loop would be left polling a closed descriptor.
    /// The loop's next turn drops it, and only then is the socket closed; a launch that
    /// connects until then hears so a moment later. The caller unlinks the socket.
    pub(super) fn leave(&self) {
        if !self.stop() {
            return;
        }
        let service = glib::thread_guard::ThreadGuard::new(self.service.clone());
        glib::idle_source_new(
            Some("left-session-socket"),
            glib::Priority::DEFAULT_IDLE,
            move || {
                service.get_ref().close();
                glib::ControlFlow::Break
            },
        )
        .attach(Some(&glib::MainContext::ref_thread_default()));
    }

    /// Accept nobody more and hang up on whoever has not been answered; `false` when that
    /// was done before.
    fn stop(&self) -> bool {
        if self.stage.replace(Stage::Ended) == Stage::Ended {
            return false;
        }
        self.service.stop();
        self.waiting.take();
        for connection in self.unanswered.take() {
            // Not `close`, which a read in progress would refuse.
            let _ = connection.socket().shutdown(true, true);
        }
        true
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
/// path produces on Linux, so both platforms converge on the application's
/// handlers with identical inputs.
fn dispatch(app: &gio::Application, served: Served, line: &[u8]) {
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

    if payload.trim() == COME_FORWARD {
        app.activate_action(COME_FORWARD, None);
        return;
    }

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
        (served.told)(app, word);
        // The launch was an installer's, to say this and open nothing: a new window would
        // cover the notice (TDD 32.18).
        if total == 0 && (served.has_window)(app) {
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

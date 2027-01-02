//! macOS single-instance activation — the substitute for the D-Bus handoff
//! `GApplication` performs on Linux.
//!
//! GIO implements `GApplication` uniqueness over a **D-Bus session bus**. macOS
//! runs no session bus (and Homebrew's GLib ships no macOS-specific replacement
//! backend), so `g_application_register()` there finds no peer, every launch
//! elects itself primary, and TDD §8.1/8.2 fail silently: two processes, two
//! windows, two independent live-reload monitors on the same file. There is no
//! GIO switch to flip — the substitute has to be app-side.
//!
//! Shape follows `platform/win32/`, the Windows port's precedent for an
//! OS-integration module: `#[cfg]`-gated at the module *declaration* and never
//! internally, hand-rolled FFI rather than a new binding crate, and it does **only**
//! the OS-specific handoff — the forwarded arguments are fed into the application's
//! `GApplication` `open`/`activate` handlers, which this module never reimplements or
//! second-guesses. What only the application can do is handed in ([`Served`]).
//!
//! Primitive: an `flock`ed lock file elects the primary; a Unix domain socket
//! beside it carries forwarded arguments to the winner. Both live inside a
//! `0700`, owner-only directory under `$TMPDIR` (see [`support::privatedir::ensure_private_dir`] for
//! why a bare shared directory is not a safe rendezvous point — that used to be
//! the design here, and QA round R1 (S01/S02) is why it no longer is). The
//! kernel releases the lock when the primary exits *however* it exits, so a
//! crashed instance cannot wedge subsequent launches — the next primary unlinks
//! the stale socket once it holds the lock.
//!
//! ## A copy that is ending takes no launch
//!
//! `GApplication` leaves its main loop, stops being registered, and only then runs what is
//! still waiting on the main context. A launch read there reached an application that can
//! neither activate nor open, and was lost with its file, though the launching process had
//! already been told it was in good hands. So:
//!
//! - The primary says it took a message ([`TAKEN`]) before it acts on it, and a launch that
//!   does not hear so has not been taken: it asks again. The primary acts only if it could
//!   say so, so a launch that gave up waiting is not served a second time.
//! - At `shutdown`, the first thing after the main loop, the primary stops listening and
//!   hangs up on everyone it has not answered ([`Reception::end`]). It keeps the lock until
//!   the process is done with the session, so the next primary reads a finished one.
//! - Between its last window and that moment it may be ending or may have a file still being
//!   read, which will open a window. Callers wait for the few milliseconds that takes to
//!   show ([`reception::Stage::NoWindowLeft`]).
//!
//! Builds before this one neither confirm nor expect it, and may be at either end. The first
//! question shows which kind the primary is, because only a newer one says [`READY`].

use crate::reach::{Reached, COME_FORWARD};
use gio::prelude::*;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::name::{short_tag, SessionName};
use support::privatedir::{ensure_private_dir, rendezvous_dir};

mod held;
mod reception;

pub use held::Held;
use reception::{listen, Reception};

/// Wire-format tag. A version suffix is cheap now and the only thing that lets a
/// future format change fail loudly instead of misreading a mixed-version pair
/// of builds (which, sharing a `$TMPDIR`, genuinely can meet).
pub const PROTOCOL_TAG: &str = "scribobulate-open-v1";

/// The tag of a message whose sender waits to hear [`TAKEN`]. Sent only to a primary that
/// said [`READY`]: an older one would refuse the message.
pub const CONFIRMED_TAG: &str = "scribobulate-open-v2";

/// Begins the word of a message that says what `--update-failed` said to its sender (TDD
/// 32.18). It is no file, so a primary that does not know it leaves it alone.
const FAILED_UPDATE: &str = "update-failed:";

/// The primary's answer to the question, a connection that ends without a message. An older
/// primary only hangs up; an older launch takes either for an answer.
pub const READY: &[u8] = b"scribobulate-ready-v2\n";

/// The primary's answer to a [`CONFIRMED_TAG`] message it is about to act on.
pub const TAKEN: &[u8] = b"scribobulate-taken-v2\n";

/// More than either answer is long.
const MAX_REPLY_BYTES: u64 = 64;

/// Hard cap on one forwarded message. Generous for any real command line —
/// room for well over a thousand `file://` URIs — while turning
/// `DataInputStream::read_line`'s uncapped internal buffer growth into a
/// small, logged, contained failure instead of unbounded heap growth (QA R1,
/// finding R1-S01, sub-point (c): a connected peer that never sends a
/// newline could otherwise grow this process's memory without bound).
const MAX_MESSAGE_BYTES: usize = 64 * 1024;

/// How often a launch asks again when the lock is held and there is no socket, and how long
/// it waits before asking again for any reason: half a second in all, as `app::handoff`
/// allows on the other platforms.
const ELECTION_ATTEMPTS: u32 = 6;
const ELECTION_WAIT: Duration = Duration::from_millis(100);

/// How often, [`ELECTION_WAIT`] apart, a launch looks whether an older primary ended rather
/// than act on what it was sent.
const ENDING_CHECKS: u32 = 3;

/// How long a running instance may take to answer, over the whole of a launch's dealings
/// with it, as GLib has it on the other platforms
/// (`app::handoff` says why it is not shortened: one still starting up answers late too).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(25);

/// The outcome of the election. `main` keeps the [`Guard`] alive for the
/// process's lifetime and exits immediately on [`Launch::Forwarded`].
pub enum Launch {
    /// This process owns the instance and must run normally.
    Primary(Guard),
    /// Another copy holds the name and could not be handed anything. This one runs, and
    /// leaves the saved session to it.
    Guest,
    /// The arguments were handed to the already-running primary, the process given where
    /// macOS says which it is. Exit.
    Forwarded(Option<libc::pid_t>),
}

/// Holds the primary's claim. Dropping it releases the lock and unlinks the
/// socket; every field is optional because a failure to establish the handoff
/// degrades to *exactly today's behaviour* (an independent process) rather than
/// refusing to launch — a broken `$TMPDIR` must not make the app unstartable.
#[derive(Default)]
pub struct Guard {
    lock: Option<Held>,
    reception: Option<Rc<Reception>>,
    socket: Option<PathBuf>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(reception) = self.reception.take() {
            reception.leave();
        }
        if let Some(path) = self.socket.take() {
            let _ = std::fs::remove_file(path);
        }
        // The rendezvous directory itself, and the now-unlocked lock file
        // inside it, are deliberately left behind for the next launch to
        // reuse via `ensure_private_dir`'s "already exists" branch.
        self.lock.take();
    }
}

/// What the application does for the running copy this module serves launches to.
#[derive(Debug, Clone, Copy)]
pub struct Served {
    /// Say that an update failed, as `word`, which a launch passed on.
    pub told: fn(&gio::Application, &str),
    /// Whether a window of the application is open.
    pub has_window: fn(&gio::Application) -> bool,
}

/// What a separate copy (`--new-instance`, TDD 8.5) finds and holds.
pub struct Separate {
    /// Tells the next separate copy that this one runs; the caller keeps it.
    pub held: Option<Held>,
    /// Another copy is running, frozen or not: the saved session is left to it.
    pub beside_another: bool,
}

impl Guard {
    /// Whether this process is the one that holds its name's lock.
    pub(super) fn holds_lock(&self) -> bool {
        self.lock.is_some()
    }

    /// Listen as the session whose `lock` this process has taken while running; `None`
    /// when its socket cannot be listened on, and then the lock is let go.
    pub(super) fn take_over(
        app: &gio::Application,
        lock: File,
        sock_path: PathBuf,
        served: Served,
    ) -> Option<Self> {
        let guard = become_primary(app, lock, sock_path, served);
        guard.reception.is_some().then_some(guard)
    }
}

/// How often a claim tries a lock again, and how long it waits first: somebody asking
/// whether it is held ([`is_locked`]) has it for an instant.
const CLAIM_ATTEMPTS: u32 = 3;
const CLAIM_WAIT: Duration = Duration::from_millis(10);

/// Take `lock` for a running copy moving to its name: `false` when another has it. Never
/// hands anything over, as a launch would ([`elect`]).
pub(super) fn lock_for_claim(lock: &File) -> std::io::Result<bool> {
    for attempt in 1..=CLAIM_ATTEMPTS {
        match lock.try_lock() {
            Ok(()) => return Ok(true),
            Err(std::fs::TryLockError::WouldBlock) if attempt < CLAIM_ATTEMPTS => {
                std::thread::sleep(CLAIM_WAIT);
            }
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
    }
    Ok(false)
}

/// Start this process as a separate copy: the counterpart of the application's
/// `app::handoff::start_separate_copy`, with lock files in place of bus names.
pub fn start_separate_copy() -> Option<Separate> {
    let (lock_path, _) = paths(crate::current())?;
    Some(start_separate_copy_beside(&lock_path))
}

/// [`start_separate_copy`], where an instance later launches join would hold `lock_path`.
fn start_separate_copy_beside(lock_path: &Path) -> Separate {
    let joinable = is_locked(lock_path);
    let (beside_separate, held) = hold_separate(&lock_path.with_extension("separate"));
    let beside_another = joinable || beside_separate;
    if beside_another {
        log::info!("single-instance: another instance is running: the saved session is left to it");
    }
    Separate {
        held,
        beside_another,
    }
}

/// Whether a process holds the lock at `lock_path`.
///
/// The probe is exclusive because separate copies hold theirs shared (TDD 8.5), which a
/// shared one would not see. Asking takes the lock for an instant when nobody does. A launch electing itself in that
/// instant finds the lock held and nothing listening, and [`elect`] tries again.
fn is_locked(lock_path: &Path) -> bool {
    File::options()
        .write(true)
        .open(lock_path)
        .is_ok_and(|lock| match lock.try_lock() {
            Ok(()) => {
                drop(Held(lock));
                false
            }
            Err(e) => matches!(e, std::fs::TryLockError::WouldBlock),
        })
}

/// Whether another separate copy holds `path`, and this one's own hold on it. The holds are
/// shared, so the file stays locked until the last separate copy ends.
fn hold_separate(path: &Path) -> (bool, Option<Held>) {
    let others = is_locked(path);
    let held = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .and_then(|file| file.lock_shared().map(|()| Held(file)))
        .inspect_err(|e| log::warn!("single-instance: cannot hold {}: {e}", path.display()))
        .ok();
    (others, held)
}

/// Elect this process primary, or forward `args` to the running primary.
///
/// `args` is argv minus the program name and minus the already-stripped
/// `--new-instance` switch — i.e. exactly the list `run_with_args` would hand to
/// `open`. `told` is the word `--update-failed` gave this launch, to pass on. `reopening` is
/// a launch nobody asked for, made only so that its session is open again: with nothing to
/// pass on, it asks nothing of a primary it finds.
pub fn elect(
    app: &gio::Application,
    args: &[String],
    told: Option<&str>,
    reopening: bool,
    served: Served,
) -> Launch {
    let Some((lock_path, sock_path)) = paths(crate::current()) else {
        return Launch::Primary(Guard::default());
    };
    elect_at(
        &lock_path,
        sock_path,
        args,
        told,
        reopening,
        ANSWER_TIMEOUT,
        |lock, sock_path| Launch::Primary(become_primary(app, lock, sock_path, served)),
    )
}

/// [`elect`] at this lock and socket, giving a primary `patience` to answer. `lead` makes
/// this process the primary, once the lock is its own.
fn elect_at(
    lock_path: &Path,
    sock_path: PathBuf,
    args: &[String],
    told: Option<&str>,
    reopening: bool,
    patience: Duration,
    lead: impl FnOnce(File, PathBuf) -> Launch,
) -> Launch {
    let lock = match File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
    {
        Ok(f) => f,
        Err(e) => {
            log::warn!("single-instance: cannot open {}: {e}", lock_path.display());
            return Launch::Primary(Guard::default());
        }
    };

    match join(&lock, &sock_path, args, told, reopening, patience) {
        Joined::Elected => lead(lock, sock_path),
        Joined::HandedOver(to) => {
            log::info!(
                "single-instance: handed {} argument(s) to the running instance",
                args.len()
            );
            Launch::Forwarded(to)
        }
        Joined::GuestOfUnanswering => {
            log::warn!("single-instance: the running instance does not answer; continuing in a process of its own");
            Launch::Guest
        }
        // Launching independently is the honest fallback: refusing to start would turn a
        // failing lock into a failure to open a document. The session stays this launch's:
        // nothing says that another copy runs, and no launch here could ever say otherwise.
        Joined::Independent => {
            log::warn!(
                "single-instance: cannot tell whether an instance holds {}; launching independently",
                lock_path.display()
            );
            Launch::Primary(Guard::default())
        }
    }
}

/// What came of [`join`].
#[derive(Debug, PartialEq, Eq)]
enum Joined {
    /// The lock is ours.
    Elected,
    /// The running primary, this process, has the arguments. No process where there was
    /// nothing to give it.
    HandedOver(Option<libc::pid_t>),
    /// A primary is there and did not take them in the time allowed, or it has no socket to
    /// be reached by. The session is its own.
    GuestOfUnanswering,
    /// The lock cannot be tried, so nobody can be found by it.
    Independent,
}

/// Take `lock`, or hand `args` to the process that holds it.
fn join(
    lock: &File,
    sock_path: &Path,
    args: &[String],
    told: Option<&str>,
    reopening: bool,
    patience: Duration,
) -> Joined {
    let deadline = Instant::now() + patience;
    // A bare launch is a request for a window, and nobody asked for one.
    let asks_nothing = reopening && args.is_empty() && told.is_none();
    let mut nobody = 0;
    loop {
        match lock.try_lock() {
            Ok(()) => return Joined::Elected,
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(e) => {
                log::warn!("single-instance: cannot lock: {e}");
                return Joined::Independent;
            }
        }
        let handed = ask(sock_path, deadline).and_then(|confirms| match asks_nothing {
            true => Ok((Receipt::Confirmed, None)),
            false => forward(sock_path, args, told, confirms, deadline),
        });
        match handed {
            Ok((Receipt::Confirmed, to)) => return Joined::HandedOver(to),
            Ok((Receipt::Unconfirmed, _)) if ends_shortly(lock) => return Joined::Elected,
            Ok((Receipt::Unconfirmed, to)) => return Joined::HandedOver(to),
            Err(Unserved::Withheld | Unserved::TooLong) => return Joined::GuestOfUnanswering,
            // It ends when it ends: its last writes must not be raced, and it is not what
            // `ELECTION_ATTEMPTS` is short for. One that never gets there is a frozen one.
            Err(Unserved::Leaving) if Instant::now() < deadline => {}
            Err(Unserved::Leaving) => return Joined::GuestOfUnanswering,
            // The lock is held and there is no socket: the holder is about to bind it, or
            // could not, or is a `--new-instance` launch asking whether the lock is held
            // ([`is_locked`]), or is about to release the lock.
            Err(Unserved::NobodyThere) => {
                nobody += 1;
                if nobody == ELECTION_ATTEMPTS {
                    return Joined::GuestOfUnanswering;
                }
            }
        }
        std::thread::sleep(ELECTION_WAIT);
    }
}

/// Whether the primary, an older build that was sent a message and says nothing of having
/// taken it, ends at once instead: then it was already ending and lost the message, and
/// `lock` is ours. One that acted on the message has a window to show and goes on.
fn ends_shortly(lock: &File) -> bool {
    (0..ENDING_CHECKS).any(|_| {
        std::thread::sleep(ELECTION_WAIT);
        lock.try_lock().is_ok()
    })
}

/// Where the lock file and socket live.
///
/// Read from `std::env`, deliberately **not** through GLib's user-directory
/// helpers. Both processes in a handoff must derive the *same* path from their
/// own environments, and GLib's user dirs are XDG-derived — the same coupling
/// `workaround.rs` already redirects `XDG_CONFIG_HOME` through, and that
/// `clippy.toml` bans `glib::user_config_dir` over. That redirect is inert here
/// (it is gated on GTK < 4.12, and Homebrew ships 4.22), but an agreement
/// protocol whose rendezvous point is only stable *because a defence upstream
/// of it happens not to fire* is a bad bargain: a mismatch would not fail, it
/// would silently return two primaries — the exact defect this module removes.
/// `$TMPDIR` has no such coupling, and on macOS it is already per-user
/// (`/var/folders/<hash>/T/`), which `open`-launched bundles and terminal
/// launches are confirmed to share.
///
/// The lock and socket themselves live one level down, inside a private
/// owner-only directory — see [`support::privatedir::ensure_private_dir`] for why a bare shared
/// directory (which is all `$TMPDIR` guarantees, and *all* the `/tmp`
/// fallback below it guarantees) is not a safe rendezvous point on its own.
///
/// Returns `None` when no usable path exists, which callers treat as "no
/// single-instance handoff" rather than an error.
pub(super) fn paths(name: Option<&SessionName>) -> Option<(PathBuf, PathBuf)> {
    let base = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    // The uid keeps the directory name per-user under the `/tmp` fallback;
    // under a real `$TMPDIR` it is merely redundant.
    let dir = rendezvous_dir(&base);
    #[cfg(any(test, feature = "test-support"))]
    let dir = testing::folder().unwrap_or(dir);

    if !ensure_private_dir(&dir) {
        return None;
    }

    // One rendezvous per instance (TDD 8.9). The default instance keeps the names it
    // always used, so it still meets a running older build. A named instance's carry a
    // short tag rather than the name itself: a 32-character name would push the socket
    // path past the limit checked below and silently switch its handoff off.
    let stem = match name {
        Some(name) => format!("handoff-{}", short_tag(name)),
        None => "handoff".to_owned(),
    };
    let sock = dir.join(format!("{stem}.sock"));
    let lock = dir.join(format!("{stem}.lock"));

    // `sockaddr_un.sun_path` is 104 bytes on macOS (`sys/un.h`) and an
    // over-long path is TRUNCATED, not rejected — two processes would then bind
    // and connect to different-but-equally-truncated names with no error
    // anywhere. Refuse the handoff instead of shipping a silent mismatch.
    //
    // ⚠️ **THIS REFUSAL IS ALSO HOW A TEST OF SINGLE-INSTANCE BEHAVIOUR SILENTLY
    // MEASURES NOTHING** (GEP-84). A harness that isolates its launches into a
    // session scratchpad — the correct instinct, so it does not disturb the user's
    // real rendezvous — easily produces a path past this limit: 148 bytes measured
    // against the 44 of `/tmp/sbmac/…`. The handoff is then declined, every launch
    // becomes its own primary, nothing ever forwards, and MANUAL-TEST §8.2a and
    // §8.2b both PASS having exercised a mechanism that was switched off. The
    // `warn` below is the only trace, and nobody reads it.
    //
    // So a harness here must assert this seam's ABILITY TO RUN before the check:
    // that `handoff.sock` exists and is a socket, AND — once no other process owns
    // the rendezvous — that its holder is the pid the harness launched, since by
    // then a socket may be a leftover of the harness's own previous run.
    if sock.as_os_str().len() >= 100 {
        log::warn!(
            "single-instance: {} exceeds the macOS socket-path limit; handoff disabled",
            sock.display()
        );
        return None;
    }
    Some((lock, sock))
}

// ── primary side ─────────────────────────────────────────────────────────────

fn become_primary(app: &gio::Application, lock: File, sock_path: PathBuf, served: Served) -> Guard {
    // We hold the lock, so no live peer can own this path: anything here is the
    // corpse of a killed primary.
    let _ = std::fs::remove_file(&sock_path);

    let reception = listen(app, &sock_path, served);
    if let Some(reception) = &reception {
        reception.watch_windows(app);
        log::info!(
            "single-instance: primary, listening on {}",
            sock_path.display()
        );
    }
    Guard {
        lock: Some(Held(lock)),
        socket: reception.is_some().then_some(sock_path),
        reception,
    }
}

// ── secondary side ───────────────────────────────────────────────────────────

/// Why the primary did not take a launch.
#[derive(Debug, PartialEq, Eq)]
enum Unserved {
    /// Connected, and silent for the whole time allowed: frozen. The kernel accepts
    /// connections for a stopped process, so connecting says nothing.
    Withheld,
    /// Its socket is there and nobody listens on it, or it hung up instead of answering. A
    /// primary that is ending gives this and never [`Unserved::Withheld`]; so does the
    /// corpse of a killed one, but nobody holds its lock.
    Leaving,
    /// There is no socket.
    NobodyThere,
    /// The message is longer than a primary reads.
    TooLong,
}

/// How sure a launch is that its message was acted on.
#[derive(Debug, PartialEq, Eq)]
enum Receipt {
    Confirmed,
    /// The primary is an older build, which does not say.
    Unconfirmed,
}

/// A connection to the primary on which nothing outlasts `deadline`.
///
/// A socket's own timeouts are for one read or write each, and one that moved a few bytes
/// before it timed out counts as a success, so each is given only the time that is left.
struct Primary {
    stream: UnixStream,
    deadline: Instant,
}

impl Primary {
    /// Which process it is.
    fn pid(&self) -> Option<libc::pid_t> {
        let mut pid: libc::pid_t = 0;
        let mut size = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        // SAFETY: `pid` and `size` are valid for the write, and `size` is `pid`'s.
        let got = unsafe {
            libc::getsockopt(
                self.stream.as_raw_fd(),
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                std::ptr::addr_of_mut!(pid).cast(),
                &mut size,
            )
        };
        (got == 0 && pid > 0).then_some(pid)
    }

    fn time_left(&self) -> std::io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| ErrorKind::TimedOut.into())
    }
}

/// What came of limiting how long the next read or write may wait. macOS refuses with
/// `EINVAL` once the peer has hung up, even with its answer still to be read; nothing waits
/// for a peer that is gone, so that is no failure.
fn limited(set: std::io::Result<()>) -> std::io::Result<()> {
    set.or_else(|e| match e.kind() {
        ErrorKind::InvalidInput => Ok(()),
        _ => Err(e),
    })
}

impl Read for Primary {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        limited(self.stream.set_read_timeout(Some(self.time_left()?)))?;
        self.stream.read(buf)
    }
}

impl Write for Primary {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        limited(self.stream.set_write_timeout(Some(self.time_left()?)))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// Why a read from the primary, or a write to it, failed.
fn unserved(e: &std::io::Error) -> Unserved {
    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) {
        Unserved::Withheld
    } else {
        log::debug!("single-instance: the primary went away: {e}");
        Unserved::Leaving
    }
}

fn connect(sock_path: &Path, deadline: Instant) -> Result<Primary, Unserved> {
    UnixStream::connect(sock_path)
        .map(|stream| Primary { stream, deadline })
        .map_err(|e| {
            log::debug!("single-instance: no primary to reach: {e}");
            match e.kind() {
                ErrorKind::NotFound => Unserved::NobodyThere,
                _ => Unserved::Leaving,
            }
        })
}

/// What `primary` says next: one line, or nothing when it hangs up.
fn hear_reply(primary: impl Read) -> Result<Vec<u8>, Unserved> {
    let mut said = Vec::new();
    BufReader::new(primary.take(MAX_REPLY_BYTES))
        .read_until(b'\n', &mut said)
        .map(|_| said)
        .map_err(|e| unserved(&e))
}

/// Ask the primary behind `sock_path` to answer, sending nothing it could act on later.
/// `Ok` says whether it confirms what it takes.
///
/// The question is a connection that ends without a message. Every version of the app
/// answers one from its main loop, the older ones by hanging up.
///
/// So does a copy that ends or moves to another name just then, and one that confirms must
/// not be sent a message as if it did not: where another has the name by the time it
/// arrives, it could be lost, or acted on by both. So a hang-up counts for an older
/// primary's answer only the second time running.
fn ask(sock_path: &Path, deadline: Instant) -> Result<bool, Unserved> {
    Ok(ask_once(sock_path, deadline)? || ask_once(sock_path, deadline)?)
}

fn ask_once(sock_path: &Path, deadline: Instant) -> Result<bool, Unserved> {
    let primary = connect(sock_path, deadline)?;
    primary
        .stream
        .shutdown(std::net::Shutdown::Write)
        .map_err(|_| Unserved::Leaving)?;
    Ok(hear_reply(primary)? == READY)
}

/// Tell the running primary of the session `name` to come forward ([`crate::reach`]).
///
/// Where that is found is settled here; the returned closure asks, for any thread. It
/// blocks for [`ANSWER_TIMEOUT`] at most.
pub(crate) fn come_forward(
    name: Option<&SessionName>,
) -> impl FnOnce() -> Reached + Send + 'static {
    let (at, state) = (paths(name), crate::reach::state_folder(name));
    #[cfg(not(any(test, feature = "test-support")))]
    let patience = ANSWER_TIMEOUT;
    #[cfg(any(test, feature = "test-support"))]
    let patience = testing::patience().unwrap_or(ANSWER_TIMEOUT);
    move || {
        match at {
            Some((lock_path, sock_path)) if is_locked(&lock_path) => {
                come_forward_at(&sock_path, patience)
            }
            // Nobody answers launches for it, which is not yet that nobody has it open.
            _ => crate::reach::unanswered(state.as_deref()),
        }
    }
}

/// [`come_forward`] for the primary listening at this socket.
fn come_forward_at(sock_path: &Path, patience: Duration) -> Reached {
    let deadline = Instant::now() + patience;
    let told = ask(sock_path, deadline).and_then(|confirms| {
        // An older build would open the word as a file.
        if !confirms {
            return Ok(Reached::Silent);
        }
        let mut primary = connect(sock_path, deadline)?;
        let to = primary.pid();
        primary
            .write_all(format!("{CONFIRMED_TAG} {COME_FORWARD}\n").as_bytes())
            .map_err(|e| unserved(&e))?;
        Ok(if hear_reply(primary)? == TAKEN {
            Reached::Told(to)
        } else {
            Reached::Silent
        })
    });
    match told {
        Ok(reached) => reached,
        // Ending, or not there to be reached: a launch elects itself or joins.
        Err(Unserved::Leaving | Unserved::NobodyThere) => Reached::NotRunning,
        Err(Unserved::Withheld | Unserved::TooLong) => Reached::Silent,
    }
}

/// Hand `args` to the running primary, which `confirms` what it takes or does not.
fn forward(
    sock_path: &Path,
    args: &[String],
    told: Option<&str>,
    confirms: bool,
    deadline: Instant,
) -> Result<(Receipt, Option<libc::pid_t>), Unserved> {
    let mut line = String::from(if confirms {
        CONFIRMED_TAG
    } else {
        PROTOCOL_TAG
    });
    if let Some(word) = told {
        line.push(' ');
        line.push_str(FAILED_UPDATE);
        line.push_str(word);
    }
    for arg in args {
        // `for_commandline_arg` resolves a relative path against THIS process's
        // cwd — the user's shell, which is the correct anchor and the reason the
        // conversion happens here rather than in the primary (whose cwd is
        // unrelated). It is also exactly what GIO's own D-Bus forwarding does,
        // so a macOS handoff and a Linux one deliver the same URIs. Percent
        // encoding makes the space-separated wire format safe for paths
        // containing spaces or newlines.
        line.push(' ');
        line.push_str(&gio::File::for_commandline_arg(arg).uri());
    }
    if line.len() > MAX_MESSAGE_BYTES {
        log::warn!("single-instance: too many arguments to hand over");
        return Err(Unserved::TooLong);
    }
    line.push('\n');

    let mut primary = connect(sock_path, deadline)?;
    let to = primary.pid();
    // Without its newline a message is not acted on.
    primary
        .write_all(line.as_bytes())
        .map_err(|e| unserved(&e))?;
    let said = hear_reply(primary);
    if !confirms {
        // The message is out of our hands whatever came of it.
        return Ok((Receipt::Unconfirmed, to));
    }
    if said? == TAKEN {
        Ok((Receipt::Confirmed, to))
    } else {
        Err(Unserved::Leaving)
    }
}

/// The running copy's side, for the application's GTK tests: what listens, and the wire.
#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    pub use super::reception::Reception;
    use super::{become_primary, paths, File, Guard, Held, Path, PathBuf, Served, SessionName};
    pub use super::{CONFIRMED_TAG, PROTOCOL_TAG, READY, TAKEN};
    use std::cell::RefCell;
    use std::os::unix::net::UnixListener;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    thread_local! {
        static MEETING: RefCell<Option<(PathBuf, Duration)>> = const { RefCell::new(None) };
    }

    /// While it lives, this thread finds the copies that run in a folder of its own, never
    /// the user's.
    pub struct Meeting(());

    impl Drop for Meeting {
        fn drop(&mut self) {
            // Also dropped as the thread ends, when this may already be gone.
            let _ = MEETING.try_with(std::cell::RefCell::take);
        }
    }

    /// Meet other copies in a private folder within `folder`.
    pub fn meet_in(folder: &Path) -> Meeting {
        MEETING.set(Some((folder.join("meet"), super::ANSWER_TIMEOUT)));
        Meeting(())
    }

    /// Give a copy asked to come forward only `patience` to answer, while [`meet_in`] holds.
    pub fn answer_within(patience: Duration) {
        MEETING.with_borrow_mut(|m| m.as_mut().expect("meet_in comes first").1 = patience);
    }

    pub(super) fn folder() -> Option<PathBuf> {
        MEETING.with_borrow(|m| m.as_ref().map(|(folder, _)| folder.clone()))
    }

    pub(super) fn patience() -> Option<Duration> {
        MEETING.with_borrow(|m| m.as_ref().map(|(_, patience)| *patience))
    }

    /// The lock of the session `name`, taken, and where its socket belongs. Only where
    /// [`meet_in`] says.
    fn hold(name: Option<&SessionName>) -> (File, PathBuf) {
        assert!(folder().is_some(), "a test has its own meeting place");
        let (lock_path, sock_path) =
            paths(name).expect("a private folder short enough for a socket");
        let lock = File::create(lock_path).unwrap();
        lock.try_lock().unwrap();
        (lock, sock_path)
    }

    /// Have `app` stand in for the running copy of the session `name`.
    pub fn run_as(app: &gio::Application, name: Option<&SessionName>, served: Served) -> Guard {
        let (lock, sock_path) = hold(name);
        let guard = become_primary(app, lock, sock_path, served);
        assert!(guard.reception.is_some(), "the stand-in listens");
        guard
    }

    /// A copy that runs and answers nobody, as a stopped process does.
    pub struct Frozen {
        _lock: Held,
        _listener: UnixListener,
    }

    /// Hold the session `name` as a [`Frozen`] copy.
    pub fn freeze_as(name: Option<&SessionName>) -> Frozen {
        let (lock, sock_path) = hold(name);
        Frozen {
            _lock: Held(lock),
            _listener: UnixListener::bind(sock_path).unwrap(),
        }
    }

    /// [`super::reception::listen`], following the windows of `app`.
    pub fn listen(
        app: &gio::Application,
        sock_path: &Path,
        served: Served,
    ) -> Option<Rc<Reception>> {
        let reception = super::reception::listen(app, sock_path, served)?;
        reception.watch_windows(app);
        Some(reception)
    }

    /// Whether what a launch hears from `answer` says it was not taken: a hang-up.
    pub fn not_taken(answer: impl std::io::Read) -> bool {
        let said = super::hear_reply(answer);
        matches!(&said, Err(super::Unserved::Leaving)) || said.as_deref() == Ok(b"")
    }

    /// Whether a launch asking the question now finds nobody listening.
    pub fn nobody_listens(sock_path: &Path, deadline: Instant) -> bool {
        super::ask(sock_path, deadline) == Err(super::Unserved::Leaving)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, Barrier};

    /// TDD 32.18. What this launch was told is forwarded as a word of the message.
    #[test]
    fn a_launch_that_was_told_of_a_failed_update_passes_it_on() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s");
        let listener = UnixListener::bind(&path).unwrap();
        let primary = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            (&stream).write_all(TAKEN).unwrap();
            line
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        let receipt = forward(
            &path,
            &["/nowhere/a.md".to_owned()],
            Some("approval"),
            true,
            deadline,
        );

        assert_eq!(receipt.map(|(receipt, _)| receipt), Ok(Receipt::Confirmed));
        assert_eq!(
            primary.join().unwrap(),
            format!("{CONFIRMED_TAG} update-failed:approval file:///nowhere/a.md\n")
        );
    }

    /// Two launches at once with no rendezvous directory yet (the default instance and a
    /// named one, say) both try to create it. The one that loses must still accept the
    /// directory the winner made: refusing it left that process with its handoff off, so
    /// every later launch of it started a process of its own. Many rounds, because one
    /// round rarely lands in the gap between looking and creating.
    #[test]
    fn launches_racing_to_create_the_rendezvous_directory_all_accept_it() {
        const THREADS: usize = 8;
        const ROUNDS: usize = 200;
        let root = tempfile::tempdir().unwrap();
        for round in 0..ROUNDS {
            let dir = Arc::new(root.path().join(format!("r{round}")));
            let barrier = Arc::new(Barrier::new(THREADS));
            let refused = (0..THREADS)
                .map(|_| {
                    let (dir, barrier) = (Arc::clone(&dir), Arc::clone(&barrier));
                    std::thread::spawn(move || {
                        barrier.wait();
                        ensure_private_dir(&dir)
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(std::thread::JoinHandle::join)
                .filter(|joined| !matches!(joined, Ok(true)))
                .count();
            assert_eq!(
                refused, 0,
                "round {round}: a racing launch refused the directory"
            );
        }
    }

    /// TDD 8.5: a `--new-instance` launch finds the instance later launches join.
    #[test]
    fn a_running_instance_is_found_by_its_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.lock");
        assert!(!is_locked(&path), "no instance has ever run");
        let held = File::create(&path).unwrap();
        assert!(!is_locked(&path), "one ran and ended");
        held.try_lock().unwrap();
        assert!(is_locked(&path));
    }

    /// TDD 8.5: a separate copy finds another, for as long as any of them runs.
    #[test]
    fn separate_copies_find_each_other_until_the_last_one_ends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.separate");
        let (others, first) = hold_separate(&path);
        assert!(!others, "the first one is alone");
        let (others, second) = hold_separate(&path);
        assert!(others);
        drop(first);
        assert!(is_locked(&path), "the second one still runs");
        drop(second);
        assert!(!is_locked(&path));
    }

    /// Hang up. Closing alone is not enough: macOS cannot accept a connection closed on exec, so
    /// a child that another test starts can inherit it. Nor is `Both`: refused after a question.
    fn hang_up(connection: UnixStream) {
        let _ = connection.shutdown(std::net::Shutdown::Write);
        let _ = connection.shutdown(std::net::Shutdown::Read);
    }

    /// The next connection, once there is something to read from it or its end. Waited for by
    /// `poll`, as the application's main loop does: macOS at times does not wake a thread asleep
    /// in `read` when the asker closes its side at that moment, though a new `read` or a `poll`
    /// sees it (82 of 12 million on 27.3, none of 34 million with the `poll`).
    fn accept(listener: &UnixListener) -> UnixStream {
        let (connection, _) = listener.accept().unwrap();
        let mut waiting = libc::pollfd {
            fd: connection.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid `pollfd`, as counted, for the length of the call.
        assert_eq!(unsafe { libc::poll(&mut waiting, 1, -1) }, 1);
        connection
    }

    fn within(time: Duration) -> Instant {
        Instant::now() + time
    }

    /// TDD 8.7: a frozen primary withholds its answer; one that ends, or has ended leaving
    /// its socket behind, does not, so the next launch is not taken for its guest.
    #[test]
    fn only_a_primary_that_stays_silent_is_taken_for_frozen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let short = Duration::from_millis(200);
        let long = Duration::from_secs(20);
        assert_eq!(
            ask(&path, within(long)),
            Err(Unserved::NobodyThere),
            "no socket"
        );

        let listener = UnixListener::bind(&path).unwrap();
        assert_eq!(
            ask(&path, within(short)),
            Err(Unserved::Withheld),
            "never accepts, as a stopped process does not"
        );

        let primary = std::thread::spawn(move || {
            // The one asked above is still queued, and a hang-up is asked about again.
            for _ in 0..3 {
                let mut connection = accept(&listener);
                assert_eq!(connection.read(&mut [0]).unwrap(), 0, "nothing was sent");
                hang_up(connection);
            }
            listener
        });
        assert_eq!(
            ask(&path, within(long)),
            Ok(false),
            "an older build hangs up"
        );
        let mut listener = primary.join().unwrap();

        // Again if a child of another test inherited the listener: nothing can end it then.
        loop {
            let ends = std::thread::spawn(move || {
                std::thread::sleep(short);
                drop(listener);
            });
            let heard = ask(&path, within(long));
            ends.join().unwrap();
            if UnixStream::connect(&path).is_err() {
                assert_ne!(heard, Err(Unserved::Withheld), "ends while asked");
                break;
            }
            std::fs::remove_file(&path).unwrap();
            listener = UnixListener::bind(&path).unwrap();
        }
        assert_eq!(
            ask(&path, within(long)),
            Err(Unserved::Leaving),
            "a leftover socket"
        );
    }

    /// TDD 8.7: an answer counts however soon the primary hangs up after it. Mutation:
    /// passing on the refusal to set a timeout then loses the answer, and the launch is
    /// handed over a second time.
    #[test]
    fn an_answer_is_heard_from_a_primary_that_has_hung_up() {
        for asking in [false, true] {
            let (stream, mut primary) = UnixStream::pair().unwrap();
            if asking {
                stream.shutdown(std::net::Shutdown::Write).unwrap();
            }
            primary.write_all(TAKEN).unwrap();
            hang_up(primary);
            let deadline = within(Duration::from_secs(20));
            let mut launch = Primary { stream, deadline };
            assert_eq!(hear_reply(&mut launch), Ok(TAKEN.to_vec()));
            // Nor is a message to it, which never arrives, anything but an ending.
            assert_eq!(
                launch.write_all(TAKEN).map_err(|e| unserved(&e)),
                Err(Unserved::Leaving)
            );
        }
    }

    /// A lock as another process holds it: an open file description of its own.
    fn held_and_asking(dir: &Path) -> (Held, File) {
        let path = dir.join("handoff.lock");
        let held = File::create(&path).unwrap();
        held.try_lock().unwrap();
        (Held(held), File::options().write(true).open(&path).unwrap())
    }

    /// Everything the next connection sends, up to its newline or its end.
    fn heard(listener: &UnixListener) -> (UnixStream, String) {
        let connection = accept(listener);
        let mut line = String::new();
        BufReader::new(&connection).read_line(&mut line).unwrap();
        (connection, line)
    }

    /// TDD 8.7: a launch is handed over only once the primary says it took it. A primary
    /// that hangs up on the message instead is ending, and the launch takes its place, even
    /// when the ending takes longer than a launch waits for a socket to appear. Mutation:
    /// taking a written message for a delivered one hands this launch over to nobody.
    #[test]
    fn a_launch_the_primary_hangs_up_on_takes_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let (held, asking) = held_and_asking(dir.path());
        let listener = UnixListener::bind(&path).unwrap();
        let slow_ending = ELECTION_WAIT * (ELECTION_ATTEMPTS + 4);
        let primary = std::thread::spawn(move || {
            let (mut question, said) = heard(&listener);
            assert_eq!(said, "");
            question.write_all(READY).unwrap();
            drop(question);
            let (message, said) = heard(&listener);
            assert!(said.starts_with(CONFIRMED_TAG), "{said}");
            drop(listener);
            hang_up(message);
            std::thread::sleep(slow_ending);
            drop(held);
        });
        let joined = join(
            &asking,
            &path,
            &["a.md".into()],
            None,
            false,
            Duration::from_secs(20),
        );
        assert_eq!(joined, Joined::Elected);
        primary.join().unwrap();
    }

    /// TDD 8.7: one that says it took the launch has it, and nothing more is asked of it.
    #[test]
    fn a_launch_the_primary_takes_is_handed_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let (_held, asking) = held_and_asking(dir.path());
        let listener = UnixListener::bind(&path).unwrap();
        let primary = std::thread::spawn(move || {
            heard(&listener).0.write_all(READY).unwrap();
            heard(&listener).0.write_all(TAKEN).unwrap();
        });
        let joined = join(&asking, &path, &[], None, false, Duration::from_secs(20));
        assert!(matches!(joined, Joined::HandedOver(_)), "{joined:?}");
        primary.join().unwrap();
    }

    /// TDD 32.34: a session started again that runs already, started by something else in
    /// the same moment, gets no window more; what the launch brings is still handed over.
    /// Mutations: a bare launch handed over whoever made it; a reopening one never, its
    /// file or what it was told with it; one the reader made left unserved.
    #[test]
    fn a_session_started_again_asks_nothing_of_the_copy_that_runs() {
        let file = ["/nowhere/a.md".to_owned()];
        for (reopening, args, told, is_served) in [
            (true, &file[..0], None, false),
            (true, &file[..], None, true),
            (true, &file[..0], Some("failed"), true),
            (false, &file[..0], None, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("handoff.sock");
            let (_held, asking) = held_and_asking(dir.path());
            let listener = UnixListener::bind(&path).unwrap();
            let primary = std::thread::spawn(move || {
                heard(&listener).0.write_all(READY).unwrap();
                let (mut launch, said) = heard(&listener);
                // The one below, which only ends this, is gone by now.
                let _ = launch.write_all(TAKEN);
                said
            });
            let patience = Duration::from_secs(20);
            let joined = join(&asking, &path, args, told, reopening, patience);
            let case = format!("reopening: {reopening}, {args:?}, {told:?}");
            assert!(
                matches!(joined, Joined::HandedOver(_)),
                "{case}: {joined:?}"
            );
            drop(UnixStream::connect(&path));
            let said = primary.join().unwrap();
            assert_eq!(!said.is_empty(), is_served, "{case}: {said:?}");
        }
    }

    /// TDD 8.7: a primary that freezes at any point, its own ending included, is given up
    /// after the time allowed, and the session is left to it.
    #[test]
    fn a_primary_frozen_at_any_point_is_given_up() {
        let patience = Duration::from_millis(400);
        let mut kept = Vec::new();
        for answered_first in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("handoff.sock");
            let (_held, asking) = held_and_asking(dir.path());
            let listener = UnixListener::bind(&path).unwrap();
            let primary = std::thread::spawn(move || {
                if answered_first {
                    heard(&listener).0.write_all(READY).unwrap();
                }
                listener
            });
            assert_eq!(
                join(&asking, &path, &[], None, false, patience),
                Joined::GuestOfUnanswering,
                "answered the question first: {answered_first}"
            );
            kept.push(primary.join().unwrap());
        }

        // Ending, and never done with it: the socket is left and the lock is held.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let (_held, asking) = held_and_asking(dir.path());
        drop(UnixListener::bind(&path).unwrap());
        let started = Instant::now();
        assert_eq!(
            join(&asking, &path, &[], None, false, patience),
            Joined::GuestOfUnanswering
        );
        assert!(started.elapsed() >= patience, "it was given its time");
    }

    /// TDD 8.7: a primary that freezes once it has answered the question reads nothing of a
    /// message too long for the socket to hold, and is given up all the same. Mutation: a
    /// write without a timeout never returns.
    #[test]
    fn a_primary_that_freezes_before_a_long_message_is_given_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let (_held, asking) = held_and_asking(dir.path());
        let listener = UnixListener::bind(&path).unwrap();
        let primary = std::thread::spawn(move || {
            heard(&listener).0.write_all(READY).unwrap();
            listener
        });
        let args: Vec<String> = (0..500).map(|n| format!("/{n:0>100}.md")).collect();
        let (told, outcome) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let joined = join(
                &asking,
                &path,
                &args,
                None,
                false,
                Duration::from_millis(400),
            );
            let _ = told.send(joined);
        });
        assert_eq!(
            outcome.recv_timeout(Duration::from_secs(20)),
            Ok(Joined::GuestOfUnanswering)
        );
        drop(primary.join().unwrap());
    }

    /// TDD 8.7: the time allowed is for the question and the hand-over together. Mutation:
    /// giving the hand-over the full time again fails this.
    #[test]
    fn a_primary_that_answers_late_and_then_freezes_gets_no_second_wait() {
        let patience = Duration::from_secs(4);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let (_held, asking) = held_and_asking(dir.path());
        let listener = UnixListener::bind(&path).unwrap();
        let primary = std::thread::spawn(move || {
            let mut question = heard(&listener).0;
            std::thread::sleep(patience / 2);
            question.write_all(READY).unwrap();
            listener
        });
        let started = Instant::now();
        let joined = join(&asking, &path, &[], None, false, patience);
        let took = started.elapsed();
        assert_eq!(joined, Joined::GuestOfUnanswering);
        assert!(
            took >= patience && took < patience * 5 / 4,
            "it took {took:?} of {patience:?}"
        );
        drop(primary.join().unwrap());
    }

    /// An older build confirms nothing. One that goes on has the launch, as ever; one that
    /// ends right after the message was ending already, and the launch takes its place.
    #[test]
    fn a_launch_sent_to_an_older_build_is_lost_neither_way() {
        for ends in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("handoff.sock");
            let (held, asking) = held_and_asking(dir.path());
            let listener = UnixListener::bind(&path).unwrap();
            let primary = std::thread::spawn(move || {
                hang_up(heard(&listener).0);
                hang_up(heard(&listener).0);
                let (message, said) = heard(&listener);
                assert!(said.starts_with(PROTOCOL_TAG), "the only tag it knows");
                hang_up(message);
                (!ends).then_some(held)
            });
            let joined = join(&asking, &path, &[], None, false, Duration::from_secs(20));
            let expected = if ends {
                Joined::Elected
            } else {
                // The one that answers is this very process.
                Joined::HandedOver(Some(std::process::id() as libc::pid_t))
            };
            assert_eq!(joined, expected);
            primary.join().unwrap();
        }
    }

    /// TDD 8.22: a copy that gives up its name just as it is asked hangs up as an older build
    /// does, and the next to have the name is still told whom to confirm to. Mutation: taking
    /// the first hang-up for an older build's answer.
    #[test]
    fn a_hang_up_from_a_copy_moving_away_is_not_taken_for_an_older_build() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.sock");
        let (_held, asking) = held_and_asking(dir.path());
        let listener = UnixListener::bind(&path).unwrap();
        let primary = std::thread::spawn(move || {
            hang_up(heard(&listener).0);
            heard(&listener).0.write_all(READY).unwrap();
            let (mut message, said) = heard(&listener);
            message.write_all(TAKEN).unwrap();
            said
        });
        let joined = join(&asking, &path, &[], None, false, Duration::from_secs(20));
        assert!(matches!(joined, Joined::HandedOver(_)), "{joined:?}");
        assert!(primary.join().unwrap().starts_with(CONFIRMED_TAG));
    }

    /// A holder of the lock without any socket is not waited for as one that is ending is.
    #[test]
    fn a_holder_that_never_listened_is_not_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let (_held, asking) = held_and_asking(dir.path());
        let path = dir.path().join("handoff.sock");
        let started = Instant::now();
        let joined = join(&asking, &path, &[], None, false, Duration::from_secs(20));
        assert_eq!(joined, Joined::GuestOfUnanswering);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// What a launch in `dir` came to.
    #[derive(Debug, PartialEq, Eq)]
    struct Outcome {
        /// It was made the primary, holding the lock.
        leads: bool,
        /// It runs, rather than ending because another copy has its arguments.
        runs: bool,
        /// It leaves the saved session to another copy.
        leaves_session: bool,
    }

    /// [`elect_at`] in `dir`.
    fn launched(dir: &Path, patience: Duration) -> Outcome {
        let lock_path = dir.join("handoff.lock");
        let mut leads = false;
        let launch = elect_at(
            &lock_path,
            dir.join("handoff.sock"),
            &["a.md".into()],
            None,
            false,
            patience,
            |lock, _| {
                leads = is_locked(&lock_path);
                Launch::Primary(Guard {
                    lock: Some(Held(lock)),
                    reception: None,
                    socket: None,
                })
            },
        );
        Outcome {
            leads,
            runs: !matches!(launch, Launch::Forwarded(_)),
            leaves_session: matches!(launch, Launch::Guest),
        }
    }

    /// TDD 8.7: a launch beside a primary that does not answer runs, and leaves the saved
    /// session to it: closing this one's window would replace every window of the other's.
    /// Mutation: `elect_at` answering `Primary` for this case fails this.
    #[test]
    fn a_launch_beside_a_frozen_primary_leaves_it_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let (_held, _) = held_and_asking(dir.path());
        let _silent = UnixListener::bind(dir.path().join("handoff.sock")).unwrap();
        let expected = Outcome {
            leads: false,
            runs: true,
            leaves_session: true,
        };
        assert_eq!(launched(dir.path(), Duration::from_millis(400)), expected);
    }

    /// TDD 8.1: the first launch leads, and the saved session is its own.
    #[test]
    fn the_first_launch_leads_and_keeps_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let expected = Outcome {
            leads: true,
            runs: true,
            leaves_session: false,
        };
        assert_eq!(launched(dir.path(), Duration::from_secs(20)), expected);
    }

    /// TDD 8.1: a launch the primary took ends.
    #[test]
    fn a_launch_handed_over_ends() {
        let dir = tempfile::tempdir().unwrap();
        let (_held, _) = held_and_asking(dir.path());
        let listener = UnixListener::bind(dir.path().join("handoff.sock")).unwrap();
        let primary = std::thread::spawn(move || {
            heard(&listener).0.write_all(READY).unwrap();
            let (mut message, said) = heard(&listener);
            message.write_all(TAKEN).unwrap();
            said
        });
        let expected = Outcome {
            leads: false,
            runs: false,
            leaves_session: false,
        };
        assert_eq!(launched(dir.path(), Duration::from_secs(20)), expected);
        assert!(primary.join().unwrap().contains("a.md"));
    }

    /// TDD 8.7: a launch beside a copy that has no socket to be reached by runs, and leaves
    /// that copy the session. Mutation: taking the held lock for no copy at all fails this.
    #[test]
    fn a_launch_beside_a_primary_that_never_listened_leaves_it_the_session() {
        let expected = Outcome {
            leads: false,
            runs: true,
            leaves_session: true,
        };
        let dir = tempfile::tempdir().unwrap();
        let (_held, _) = held_and_asking(dir.path());
        assert_eq!(launched(dir.path(), Duration::from_secs(20)), expected);
    }

    /// With no lock to be had nothing says that another copy runs, so the session is kept.
    #[test]
    fn a_launch_without_a_lock_runs_and_keeps_the_session() {
        let expected = Outcome {
            leads: false,
            runs: true,
            leaves_session: false,
        };
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        assert_eq!(launched(&missing, Duration::from_secs(20)), expected);
    }

    /// TDD 8.5: a separate copy leaves the saved session to whichever copy runs already, of
    /// either kind, and keeps it when it is alone. Mutation: `beside_another` without
    /// `joinable` in `start_separate_copy_beside` fails this.
    #[test]
    fn a_separate_copy_leaves_the_session_to_any_other() {
        let leaves = |lock_path: &Path| {
            let Separate {
                held,
                beside_another,
            } = start_separate_copy_beside(lock_path);
            assert!(held.is_some(), "the next separate copy finds this one");
            (beside_another, held)
        };
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join("handoff.lock");
        let (left, first) = leaves(&lock_path);
        assert!(!left, "alone");
        let (left, second) = leaves(&lock_path);
        assert!(left, "beside another separate copy");
        drop((first, second));
        let (_held, _) = held_and_asking(dir.path());
        assert!(leaves(&lock_path).0, "beside the instance launches join");
    }
}

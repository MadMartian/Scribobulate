//! The helper: this executable, started by [`super::LockedInstaller::start`] to exchange
//! the application's bundle once the session manager, which started it, has ended, and the
//! editors with it.
//!
//! It believes nothing it is told. It works on the bundle it runs from itself, takes no
//! path from anyone, and its two open files are only ever inherited. Its code is in memory
//! before it says it is ready, so exchanging the files it was started from changes nothing.

use super::staging::{command, Installed, Staging, Steps, STEP_LIMIT};
use super::{explain, is_socket, Ending, Word, HELPER_SWITCH, PROTOCOL, STATE_HOME};
use crate::platform::update::Failure;
use crate::{Host, SessionName};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Asks LaunchServices for a new copy, which a child of this process would not be: it would
/// inherit this one's standing with macOS's privacy settings.
const OPEN: &str = "/usr/bin/open";

/// How often a condition nothing announces is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// How long the application may take from its promise to end until it has.
const GONE_WITHIN: Duration = Duration::from_secs(60);

/// How long the editors may take to be gone once the manager is. It ends only after every
/// session has been let go of, so what is left of one is its last few milliseconds. A
/// separate copy goes on running, and is told from those only by holding no session: it
/// costs this wait.
const EDITORS_GONE_WITHIN: Duration = Duration::from_secs(5);

/// How long a new copy may take to appear. macOS examines a bundle it has not seen before
/// starting it.
const APPEARS_WITHIN: Duration = Duration::from_secs(60);

/// How long a copy that has appeared is watched closely for its word that it runs, and how
/// often it is looked at after that. It may be reading documents from a slow volume, or macOS
/// may be holding it up with a question.
const WATCHED_CLOSELY: Duration = Duration::from_secs(60);
const LOOK_SELDOM: Duration = Duration::from_secs(1);

/// How long one that runs and never says so is watched at all. Until then the old version is
/// kept to go back to, and no other update of this bundle can begin.
pub(super) const WATCHED_AT_MOST: Duration = Duration::from_secs(24 * 60 * 60);

/// To the system log, the only one there is: the application's own belongs to the
/// application, which may be starting while this still runs.
pub(super) fn note(text: &str) {
    if let Ok(text) = std::ffi::CString::new(format!("Scribobulate update: {text}")) {
        // SAFETY: the format takes one string and is given one, NUL-terminated.
        unsafe { libc::syslog(libc::LOG_NOTICE, c"%s".as_ptr(), text.as_ptr()) };
    }
}

/// Run as the helper if `argv` says so. Before anything of GTK, of the application's
/// settings or of its log is touched. `any_session_open` says whether an editor still holds
/// a session once the manager has ended: nothing is replaced under one.
pub fn run_if_asked(
    argv: &[String],
    host: Host,
    any_session_open: fn() -> bool,
) -> Option<glib::ExitCode> {
    let [_, switch, arguments @ ..] = argv else {
        return None;
    };
    if switch != HELPER_SWITCH {
        return None;
    }
    Some(match run(arguments, &host, any_session_open) {
        Ok(()) => glib::ExitCode::SUCCESS,
        Err(ending) => {
            note(&format!("ended without updating: {ending:?}"));
            glib::ExitCode::from(ending as u8)
        }
    })
}

/// What a helper is told on its command line.
#[derive(Debug, PartialEq, Eq)]
struct Orders {
    wait: Duration,
    name: Option<SessionName>,
}

impl Orders {
    fn read(arguments: &[String], host: &Host) -> Option<Self> {
        let (protocol, wait, name) = match arguments {
            [protocol, wait] => (protocol, wait, None),
            [protocol, wait, name] => (protocol, wait, Some(host.session(name)?)),
            _ => return None,
        };
        (protocol == PROTOCOL).then_some(())?;
        let wait = Duration::from_secs(wait.parse::<u32>().ok()?.into());
        Some(Self { wait, name })
    }
}

fn run(arguments: &[String], host: &Host, any_session_open: fn() -> bool) -> Result<(), Ending> {
    let orders = Orders::read(arguments, host).ok_or(Ending::Failed)?;
    let failed = |_| Ending::Failed;
    let stdin = std::io::stdin();
    if !is_socket(&stdin) {
        return Err(Ending::Failed);
    }
    let socket = UnixStream::from(stdin.as_fd().try_clone_to_owned().map_err(failed)?);
    let installer = std::io::stdout();
    let installer = File::from(installer.as_fd().try_clone_to_owned().map_err(failed)?);
    // SAFETY: takes nothing and touches no memory. Out of the application's session, so
    // that closing the terminal it was started from does not end this too.
    unsafe { libc::setsid() };

    let mut application = Application::new(socket)?;
    let bundle = super::own_bundle().ok_or(Ending::Failed)?;
    super::replaceable(&bundle, host.app_id).map_err(|_| Ending::Failed)?;
    let installed = Installed::hold(&bundle)?;
    let mut staging = Staging::create(host.app_id)?;
    staging.prepare(installer, &installed, &mut application)?;
    application.wait_for_its_end(orders.wait)?;

    // The application has ended to be updated, so from here on one is started whatever
    // happens.
    editors_gone(
        || is_running(&installed.program()),
        any_session_open,
        EDITORS_GONE_WITHIN,
    )
    .and_then(|()| install(&mut staging, &installed, orders.name.as_ref(), host))
    .inspect_err(|ending| {
        let why = explain(*ending as i32);
        if let Err(why) = start(&installed, orders.name.as_ref(), Some(why), host) {
            note(&format!(
                "the application could not be started again: {why}"
            ));
        }
    })
}

/// Wait until no editor `runs`, but for no longer than `limit`. One that still holds a
/// session then ends the update; a separate copy does not.
fn editors_gone(
    mut runs: impl FnMut() -> bool,
    any_session_open: impl FnOnce() -> bool,
    limit: Duration,
) -> Result<(), Ending> {
    let since = Instant::now();
    while runs() && since.elapsed() < limit {
        std::thread::sleep(LOOK_EVERY);
    }
    if any_session_open() {
        note("a session is still open");
        return Err(Ending::Expired);
    }
    Ok(())
}

/// Exchange the bundles and start the new one; if it does not run, exchange them back.
fn install(
    staging: &mut Staging,
    installed: &Installed,
    name: Option<&SessionName>,
    host: &Host,
) -> Result<(), Ending> {
    staging.exchange(installed)?;
    let started = start(installed, name, None, host).and_then(|()| {
        let look = || Seen {
            confirmed: staging.is_confirmed(),
            running: is_running(&installed.program()),
        };
        watch(look, &PATIENCE)
    });
    started.map_err(|why| {
        note(&format!("the new version did not start: {why}"));
        if let Err(why) = staging.exchange_back(installed) {
            note(&format!("the old version could not be put back: {why}"));
            staging.keep();
        }
        Ending::WillNotRun
    })
}

/// Have LaunchServices start a new copy of the installed bundle.
fn start(
    installed: &Installed,
    name: Option<&SessionName>,
    failure: Option<Failure>,
    host: &Host,
) -> Result<(), String> {
    let mut args = Vec::new();
    if let Some(name) = name {
        args.extend([host.session_switch.to_owned(), name.shown().to_owned()]);
    }
    if let Some(failure) = failure {
        args.push(format!("{}={}", Failure::SWITCH, failure.word()));
    }
    open_bundle(installed.path(), &args)
}

/// Start a new copy of `bundle` with `args`, in front as one started from the Dock is.
pub(super) fn open_bundle(bundle: &Path, args: &[String]) -> Result<(), String> {
    let mut open = command(OPEN);
    // `open` hands it on to what it starts.
    if let Some(home) = std::env::var_os(STATE_HOME) {
        open.env(STATE_HOME, home);
    }
    open.args(["-n", "-a"]).arg(bundle);
    if !args.is_empty() {
        open.arg("--args").args(args);
    }
    let mut opening = open.spawn().map_err(|why| why.to_string())?;
    let status = finish(&mut opening, STEP_LIMIT, || true).map_err(|why| why.to_string())?;
    match status {
        Some(status) if status.success() => Ok(()),
        Some(status) => Err(format!("open: {status}")),
        None => Err("open did not answer".to_owned()),
    }
}

/// What can be seen of a copy that was started.
/// `running` is any process of the installed program, not the one `open` started: that one may
/// have handed its launch to another and ended.
#[derive(Clone, Copy)]
struct Seen {
    confirmed: bool,
    running: bool,
}

/// How long [`watch`] waits for what.
struct Patience {
    appears: Duration,
    closely: Duration,
    at_most: Duration,
    seldom: Duration,
}

const PATIENCE: Patience = Patience {
    appears: APPEARS_WITHIN,
    closely: WATCHED_CLOSELY,
    at_most: WATCHED_AT_MOST,
    seldom: LOOK_SELDOM,
};

/// Wait until the copy that was started says it runs. One that ends without having said so is
/// broken, however long it ran: it may have been reading documents all that time.
fn watch(mut look: impl FnMut() -> Seen, patience: &Patience) -> Result<(), String> {
    let since = Instant::now();
    let mut appeared = None;
    loop {
        // The process first: one that confirms and ends between the two is a success.
        let Seen { confirmed, running } = look();
        if confirmed {
            return Ok(());
        }
        match (appeared, running) {
            (None, true) => appeared = Some(Instant::now()),
            (None, false) if since.elapsed() > patience.appears => {
                return Err("it did not appear".to_owned())
            }
            (Some(_), false) if look().confirmed => return Ok(()),
            (Some(_), false) => {
                return Err("it ended before it had a window and a session manager".to_owned())
            }
            (Some(at), true) if at.elapsed() > patience.at_most => return Ok(()),
            _ => {}
        }
        let is_slow = appeared.is_some_and(|at: Instant| at.elapsed() > patience.closely);
        std::thread::sleep(if is_slow { patience.seldom } else { LOOK_EVERY });
    }
}

/// Whether another process runs the program at `program`. One started from a bundle that has
/// since been exchanged is found where that bundle is now.
pub(super) fn is_running(program: &Path) -> bool {
    let mut pids = vec![0 as libc::pid_t; 4096];
    loop {
        let size = std::mem::size_of_val(&pids[..]) as libc::c_int;
        // SAFETY: the buffer's own size in bytes is given.
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
        let count = usize::try_from(count).unwrap_or(0);
        if count < pids.len() {
            pids.truncate(count);
            break;
        }
        pids.resize(pids.len() * 2, 0);
    }
    let own = std::process::id() as libc::pid_t;
    pids.iter().filter(|pid| **pid != own).any(|pid| {
        support::platform::mac::process::executable_path(*pid).is_some_and(|p| p == program)
    })
}

/// Wait for `child`, for as long as `limit` and while `goes_on`. `None` when it was ended
/// for either.
pub(super) fn finish(
    child: &mut Child,
    limit: Duration,
    mut goes_on: impl FnMut() -> bool,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let since = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if since.elapsed() > limit || !goes_on() {
            child.kill()?;
            child.wait()?;
            return Ok(None);
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// The application that started this helper.
struct Application {
    socket: UnixStream,
    pid: libc::pid_t,
}

/// What came from the application.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Word(u8),
    Nothing,
    /// Its end of the socket is closed: it called the update off, or it is gone.
    Closed,
}

impl Application {
    fn new(socket: UnixStream) -> Result<Self, Ending> {
        // SAFETY: always succeeds and touches nothing.
        let pid = unsafe { libc::getppid() };
        let application = Self { socket, pid };
        // Adopted already: it was gone before it could be recognised.
        if pid <= 1 {
            return Err(Ending::CalledOff);
        }
        Ok(application)
    }

    /// Whether the process that started this one is still its parent. It is until it ends,
    /// and no later process can become it, so no process number is ever trusted.
    fn is_there(&self) -> bool {
        // SAFETY: always succeeds and touches nothing.
        unsafe { libc::getppid() == self.pid }
    }

    fn listen(&mut self, for_at_most: Duration) -> Heard {
        let since = Instant::now();
        loop {
            let mut poll = libc::pollfd {
                fd: self.socket.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let left = for_at_most.saturating_sub(since.elapsed());
            let millis = i32::try_from(left.as_millis()).unwrap_or(i32::MAX);
            // SAFETY: one valid `pollfd` for a descriptor this owns.
            match unsafe { libc::poll(&mut poll, 1, millis) } {
                1.. => break,
                // A signal cut the wait short, or it is longer than one call can wait.
                _ if since.elapsed() < for_at_most => {}
                _ => return Heard::Nothing,
            }
        }
        let mut word = [0];
        match self.socket.read(&mut word) {
            Ok(1) => Heard::Word(word[0]),
            _ => Heard::Closed,
        }
    }

    /// Say that all is ready, and return once the application was told to go ahead and has
    /// ended of its own accord.
    fn wait_for_its_end(&mut self, wait: Duration) -> Result<(), Ending> {
        let gone = |_| Ending::CalledOff;
        self.socket.write_all(&[Word::Ready as u8]).map_err(gone)?;
        match self.listen(wait) {
            Heard::Word(word) if word == Word::Proceed as u8 => {}
            Heard::Nothing => return Err(Ending::Expired),
            _ => return Err(Ending::CalledOff),
        }
        self.socket
            .write_all(&[Word::Accepted as u8])
            .map_err(gone)?;
        match self.listen(GONE_WITHIN) {
            Heard::Word(word) if word == Word::Leaving as u8 => {}
            Heard::Nothing => return Err(Ending::Expired),
            _ => return Err(Ending::CalledOff),
        }
        let since = Instant::now();
        while self.is_there() {
            if since.elapsed() > GONE_WITHIN {
                return Err(Ending::Expired);
            }
            std::thread::sleep(LOOK_EVERY);
        }
        Ok(())
    }

    /// Run a step to its end, unless the application calls the update off meanwhile.
    fn step(&mut self, child: &mut Child) -> Result<bool, Ending> {
        let mut called_off = false;
        let status = finish(child, STEP_LIMIT, || {
            // Nothing is to be said before the new version is ready.
            called_off = self.listen(Duration::ZERO) != Heard::Nothing;
            !called_off
        });
        match status {
            _ if called_off => Err(Ending::CalledOff),
            Ok(status) => Ok(status.is_some_and(|status| status.success())),
            Err(_) => Err(Ending::Failed),
        }
    }
}

impl Steps for Application {
    fn run(&mut self, mut command: Command) -> Result<bool, Ending> {
        let mut child = command.spawn().map_err(|_| Ending::Failed)?;
        // The command keeps the files it was given; the child has its own.
        drop(command);
        self.step(&mut child)
    }

    fn read(&mut self, mut command: Command) -> Result<Option<String>, Ending> {
        /// More than any answer waited for, and less than a pipe holds.
        const MOST: u64 = 4096;
        let mut child = command
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| Ending::WillNotRun)?;
        let succeeded = self.step(&mut child)?;
        let mut said = String::new();
        let read = child
            .stdout
            .take()
            .map(|out| out.take(MOST).read_to_string(&mut said));
        Ok((succeeded && matches!(read, Some(Ok(_)))).then_some(said))
    }
}

#[cfg(test)]
mod tests;

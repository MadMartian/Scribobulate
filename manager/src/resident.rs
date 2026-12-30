//! The resident Manager. It keeps no list of sessions: it asks the system who holds each
//! session's lock, so one that crashed or was replaced finds every open session again.
//!
//! It waits on each held lock, which the system releases however its holder ends, and
//! looks at them all again before it ends. Every editor starts a Manager; one that finds
//! it is not elected asks this one to look, which is how a new session is learned of. It
//! writes what it sees to a log of its own (`diary.rs`): the evidence that it took part.
//! A session whose lock cannot be read counts as open.
//!
//! **It makes way for a newer build.** It outlives the files it was started from when an
//! update replaces them under open sessions, and no new editor may be served by it then.
//! An update the application makes asks it to leave. For one made by other means, on
//! Linux and macOS: asked to look, it first sees whether its own program file is still the
//! one it runs, and ends unanswered if not, so that the one asking, started from the
//! installed file, takes over.
//! Windows: Setup, which speaks no pipe, sets
//! [`LEAVE_EVENT`](sessions::manager::LEAVE_EVENT).

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::time::{Duration, Instant};

use sessions::messages::{Address, Listener, Request};
use sessions::statehome::app_state_directory;
use sessions::{lock, store};

use crate::diary;

#[cfg(windows)]
#[path = "leave.rs"]
mod leave;

const LOG_TARGET: &str = "scribobulate::manager";

/// How long a new Manager goes on trying to be it, while one that is ending still holds on.
const ELECTION_LIMIT: Duration = Duration::from_secs(2);
const ELECTION_PAUSE: Duration = Duration::from_millis(25);

/// The pauses before a lock that could not be waited on is tried again, doubling from the
/// first to the longest.
const FAILED_WAIT_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_FAILED_WAIT_PAUSE: Duration = Duration::from_secs(60);

/// A waiter does nothing but block, so it needs next to no stack.
const WAITER_STACK: usize = 64 * 1024;

/// How long the thread answering waits for the decision.
const DECIDING_LIMIT: Duration = Duration::from_millis(400);

/// What a session with no name is logged as.
const EVERYDAY: &str = "(everyday)";

enum Event {
    Asked(Request, SyncSender<()>),
    /// The holder of this lock let go of it.
    Released(PathBuf),
    /// An installer set the event.
    #[cfg(windows)]
    Leave,
}

pub(crate) fn run() -> ExitCode {
    let Some(app_state) = app_state_directory() else {
        return ExitCode::FAILURE;
    };
    match manage(&app_state) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            gave_up(&e);
            ExitCode::FAILURE
        }
    }
}

/// Say why this process ends without having done what it was started for.
pub(crate) fn gave_up(why: &io::Error) {
    log::error!(target: LOG_TARGET, "ending: {why}");
}

/// Be the Manager, if no other is, until no session is open.
fn manage(app_state: &Path) -> io::Result<()> {
    // Before the address: it holds the lock, and is told apart by where it really is.
    support::privatedir::create_state_dir(app_state)?;
    let address = Address::of(app_state)
        .ok_or_else(|| io::Error::other("there is no private place to be reached in"))?;
    match elected(&address)? {
        Some(listener) => serve(app_state, listener),
        None => Ok(()),
    }
}

/// Windows: start the Manager that stays, as no child of the editor that started this one.
#[cfg(windows)]
pub(crate) fn start_another() -> ExitCode {
    let started = std::env::current_exe().and_then(|program| {
        support::detached::start(&program, &[], sessions::manager::is_kept_by_the_manager)
    });
    match started {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            gave_up(&e);
            ExitCode::FAILURE
        }
    }
}

/// Become the Manager. `None` when another is, which then has been asked to look.
fn elected(address: &Address) -> io::Result<Option<Listener>> {
    let deadline = Instant::now() + ELECTION_LIMIT;
    loop {
        if let Some(listener) = address.elect()? {
            return Ok(Some(listener));
        }
        match address.look() {
            Ok(()) => return Ok(None),
            Err(e) if Instant::now() >= deadline => {
                log::warn!(target: LOG_TARGET, "ending: another is elected and does not answer: {e}");
                return Ok(None);
            }
            Err(_) => std::thread::sleep(ELECTION_PAUSE),
        }
    }
}

fn serve(app_state: &Path, listener: Listener) -> io::Result<()> {
    diary::elected();

    let (events, inbox) = mpsc::channel();
    let asked = events.clone();
    listener.serve(move |request| {
        let (taken, decided) = mpsc::sync_channel(1);
        asked.send(Event::Asked(request, taken)).is_ok()
            && decided.recv_timeout(DECIDING_LIMIT).is_ok()
    })?;

    #[cfg(windows)]
    {
        let asked = events.clone();
        // The event has one name for the logon session, which another account's editor
        // may have made first: without it an update still asks over the pipe.
        if let Err(e) = leave::watch(move || drop(asked.send(Event::Leave))) {
            log::warn!(target: LOG_TARGET, "cannot be asked to leave by an installer: {e}");
        }
    }

    Manager {
        app_state,
        installed: Installed::this(),
        events,
        watched: BTreeMap::new(),
        open: BTreeSet::new(),
    }
    .run(&inbox);
    Ok(())
}

struct Manager<'a> {
    app_state: &'a Path,
    installed: Installed,
    events: Sender<Event>,
    /// The locks a thread is waiting on, each with its session.
    watched: BTreeMap<PathBuf, String>,
    /// The sessions the log has as open: one may hold two locks.
    open: BTreeSet<String>,
}

impl Manager<'_> {
    /// Until no session is open. What asks after that gets no answer, and
    /// becomes the next Manager.
    fn run(mut self, inbox: &Receiver<Event>) {
        loop {
            self.watch_every_open_session();
            self.report();
            let event = if !self.watched.is_empty() {
                inbox.recv().ok()
            } else {
                match inbox.try_recv() {
                    Ok(event) => Some(event),
                    Err(_) => break,
                }
            };
            match event {
                // Answered first: the next thing this thread does is look.
                Some(Event::Asked(Request::Look, taken)) => {
                    if self.installed.replaced() {
                        log::info!(target: LOG_TARGET, "ending: this program was replaced");
                        return;
                    }
                    let _ = taken.send(());
                }
                // Ends whether or not the answer gets out: the asker goes on either way.
                Some(Event::Asked(Request::Leave, taken)) => {
                    log::info!(target: LOG_TARGET, "ending: asked to by an update");
                    let _ = taken.send(());
                    return;
                }
                Some(Event::Released(lock)) => {
                    self.watched.remove(&lock);
                }
                #[cfg(windows)]
                Some(Event::Leave) => {
                    log::info!(target: LOG_TARGET, "ending: asked to by an installer's event");
                    return;
                }
                None => {}
            }
        }
        log::info!(target: LOG_TARGET, "ending: no session is open");
    }

    /// Log what has opened and ended since the last look.
    fn report(&mut self) {
        let open: BTreeSet<String> = self.watched.values().cloned().collect();
        for session in self.open.difference(&open) {
            log::info!(target: LOG_TARGET, "session {session}: ended");
        }
        for session in open.difference(&self.open) {
            log::info!(target: LOG_TARGET, "session {session}: open");
        }
        self.open = open;
    }

    fn watch_every_open_session(&mut self) {
        let named = store::folders(self.app_state).unwrap_or_else(|e| {
            log::warn!(target: LOG_TARGET, "cannot list the sessions: {e}");
            Vec::new()
        });
        let everyday = (EVERYDAY.to_owned(), self.app_state.to_owned());
        let named = named
            .into_iter()
            .map(|(name, folder)| (name.key().to_owned(), folder));
        let sessions = std::iter::once(everyday).chain(named);
        let held: Vec<(String, PathBuf)> = sessions
            .flat_map(|(session, folder)| {
                lock::held_locks(&folder)
                    .into_iter()
                    .map(move |lock| (session.clone(), lock))
            })
            .collect();
        for (session, lock) in held {
            self.watch(session, lock);
        }
    }

    fn watch(&mut self, session: String, path: PathBuf) {
        if self.watched.contains_key(&path) {
            return;
        }
        let events = self.events.clone();
        let waited = path.clone();
        let spawned = std::thread::Builder::new()
            .name("await".into())
            .stack_size(WAITER_STACK)
            .spawn(move || {
                await_release(|| lock::wait_while_held(&waited), std::thread::sleep);
                let _ = events.send(Event::Released(waited));
            });
        match spawned {
            Ok(_) => {
                self.watched.insert(path, session);
            }
            Err(e) => log::warn!(target: LOG_TARGET, "cannot wait for a session: {e}"),
        }
    }
}

/// Return once `wait` does. A lock that cannot be waited on counts as held: it is tried
/// again, ever less often, so that it costs next to nothing however long it lasts.
fn await_release(mut wait: impl FnMut() -> io::Result<()>, mut pause: impl FnMut(Duration)) {
    let mut next = FAILED_WAIT_PAUSE;
    while let Err(e) = wait() {
        if next == FAILED_WAIT_PAUSE {
            log::warn!(target: LOG_TARGET, "cannot wait for a session, which counts as open: {e}");
        }
        pause(next);
        next = (next * 2).min(LONGEST_FAILED_WAIT_PAUSE);
    }
}

/// The program file this process was started from, as it then was. Unix only: Windows
/// does not let a running program's file be taken from under its name by an installer
/// without the installer asking first.
struct Installed {
    #[cfg(unix)]
    file: Option<(PathBuf, (u64, u64))>,
}

impl Installed {
    fn this() -> Self {
        Self {
            #[cfg(unix)]
            file: std::env::current_exe()
                .ok()
                .and_then(|path| identity(&path).map(|id| (path, id))),
        }
    }

    /// Whether the name now leads to another file, or to none. A running program's file
    /// cannot lend its number to a new one.
    fn replaced(&self) -> bool {
        #[cfg(unix)]
        if let Some((path, id)) = &self.file {
            return identity(path) != Some(*id);
        }
        false
    }
}

#[cfg(unix)]
fn identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path)
        .ok()
        .map(|file| (file.dev(), file.ino()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 33.18. Mutations: no pause, a pause that does not grow or grows without end, and
    /// giving up at the first failure.
    #[test]
    fn a_lock_that_cannot_be_waited_on_is_tried_again_ever_less_often() {
        let mut failures = 8;
        let mut pauses = Vec::new();
        await_release(
            || {
                if failures == 0 {
                    return Ok(());
                }
                failures -= 1;
                Err(io::ErrorKind::PermissionDenied.into())
            },
            |pause| pauses.push(pause.as_secs()),
        );
        assert_eq!(pauses, [1, 2, 4, 8, 16, 32, 60, 60]);
    }
}

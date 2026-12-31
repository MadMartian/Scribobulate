//! The resident Manager. It keeps no list of sessions: it asks the system who holds each
//! session's lock, so one that crashed or was replaced finds every open session again.
//!
//! It waits on each held lock, which the system releases however its holder ends, and
//! looks at them all again before it ends. Every editor starts a Manager; one that finds
//! it is not elected asks this one to look, which is how a new session is learned of.
//! Editors then keep a connection to it (`editors.rs`), which says nothing about what is
//! open. It
//! writes what it sees to a log of its own (`diary.rs`): the evidence that it took part.
//! A session whose lock cannot be read counts as open.
//!
//! **It carries an update out** (`updating.rs`), and does not end while it has one.
//!
//! **It ends with the last session, and never while one is open**: no editor outlives its
//! Manager, so one replaced by an upgrade goes on serving, and a newer editor joins it.
//! Windows: Setup, which speaks no pipe, sets
//! [`LEAVE_EVENT`](sessions::manager::LEAVE_EVENT), heeded only while no session is open:
//! otherwise any program of the user's could end them all by it.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sessions::messages::{Address, Editor, FromEditor, Listener, Request, Say, Who};
use sessions::statehome::app_state_directory;
use sessions::{lock, store};
use updater::platform::update::Platform;

use crate::diary;
use crate::editors::Editors;
use crate::inbox::{self, Handled, Inbox, Queued};
use crate::record::Record;
use crate::restart::Session;
use crate::updates::{Fetched, Updates};
use crate::updating::{self, Updating};

#[cfg(windows)]
#[path = "leave.rs"]
mod leave;

pub(crate) const LOG_TARGET: &str = "scribobulate::manager";

/// How long a new Manager goes on trying to be it, while one that is ending still holds on.
const ELECTION_LIMIT: Duration = Duration::from_secs(2);
const ELECTION_PAUSE: Duration = Duration::from_millis(25);

/// The pauses before a lock that could not be waited on is tried again, doubling from the
/// first to the longest.
const FAILED_WAIT_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_FAILED_WAIT_PAUSE: Duration = Duration::from_secs(60);

/// A waiter does nothing but block, so it needs next to no stack.
const WAITER_STACK: usize = 64 * 1024;

/// Ending, the lines editors have already written are dealt with: until none has come for
/// the first, and for no longer than the second.
const LAST_LINES_QUIET: Duration = Duration::from_millis(200);
const LAST_LINES_LIMIT: Duration = Duration::from_secs(1);

/// How long the thread answering waits for the decision.
const DECIDING_LIMIT: Duration = Duration::from_millis(400);

/// What a session with no name is logged as.
pub(crate) const EVERYDAY: &str = "(everyday)";

enum Event {
    Asked(Request, SyncSender<()>),
    /// An editor connected, under a number of its own.
    Joined(u64, Who, Editor),
    /// What an editor said on its connection, or that it has gone.
    Heard(u64, FromEditor, Handled),
    /// The holder of this lock let go of it.
    Released(PathBuf),
    /// A check's fetch is back, and whether this installation can replace itself.
    Checked(Fetched, bool),
    /// An installer set the event.
    #[cfg(windows)]
    Leave,
}

impl Queued for Event {
    fn is_an_editors(&self) -> bool {
        matches!(self, Self::Joined(..) | Self::Heard(..))
    }
}

impl Event {
    /// Whether the sessions' locks may be held otherwise than at the last look: a new
    /// holder asks for one, and a lock let go of may be held again.
    fn may_change_the_locks(&self) -> bool {
        matches!(self, Self::Asked(Request::Look, _) | Self::Released(_))
    }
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

    let (events, arriving) = mpsc::channel();
    let asked = events.clone();
    let joining = events.clone();
    let connections = AtomicU64::new(0);
    let _leaving = listener.serve(
        move |request| {
            let (taken, decided) = mpsc::sync_channel(1);
            asked.send(Event::Asked(request, taken)).is_ok()
                && decided.recv_timeout(DECIDING_LIMIT).is_ok()
        },
        move |who, editor| {
            let id = connections.fetch_add(1, Ordering::Relaxed);
            let _ = joining.send(Event::Joined(id, who, editor));
            inbox::hearer(joining.clone(), move |from, handled| {
                Event::Heard(id, from, handled)
            })
        },
    )?;

    #[cfg(windows)]
    {
        let asked = events.clone();
        // The event has one name for the logon session, which another account's editor
        // may have made first: without it an installer finds this one in its way.
        if let Err(e) = leave::watch(move || drop(asked.send(Event::Leave))) {
            log::warn!(target: LOG_TARGET, "cannot be asked to leave by an installer: {e}");
        }
    }

    let updates = Updates::new(
        Record::open(app_state),
        updater::Source::current(),
        Instant::now(),
    );
    let mut updating = Updating::new(app_state, updating::host(), starter());
    updating.resume(Instant::now(), unix_now());
    Manager {
        app_state,
        updates,
        updating,
        events,
        watched: BTreeMap::new(),
        open: BTreeSet::new(),
        editors: Editors::under(&Platform::current(updating::host())),
    }
    .run(Inbox::new(arriving));
    Ok(())
}

struct Manager<'a> {
    app_state: &'a Path,
    events: Sender<Event>,
    /// The locks a thread is waiting on, each with its session.
    watched: BTreeMap<PathBuf, String>,
    /// The sessions the log has as open: one may hold two locks.
    open: BTreeSet<String>,
    editors: Editors<Editor>,
    updates: Updates,
    updating: Updating,
}

impl Manager<'_> {
    /// Until no session is open and no reader waits for a check. What asks after that gets
    /// no answer, and becomes the next Manager.
    fn run(mut self, mut inbox: Inbox<Event>) {
        self.serve_until_done(&mut inbox);
        // With the installer told to go on, nothing is to keep this process.
        if !self.updating.has_left() {
            self.deal_with_the_last_lines(&mut inbox);
        }
        self.updates.ending();
    }

    /// An editor counts an answer as given once it is written.
    fn deal_with_the_last_lines(&mut self, inbox: &mut Inbox<Event>) {
        let deadline = Instant::now() + LAST_LINES_LIMIT;
        while Instant::now() < deadline {
            match inbox.wait(Some(LAST_LINES_QUIET)) {
                // Not the join of an editor with a session: told anything, it would take
                // this for its Manager, and never join the next.
                Some(event @ (Event::Heard(..) | Event::Joined(_, Who::Separate, _))) => {
                    self.hear(event);
                }
                Some(_) => {}
                None => return,
            }
        }
    }

    fn serve_until_done(&mut self, inbox: &mut Inbox<Event>) {
        // Whether the locks are to be looked at: each look reads every session's folder.
        let mut look = true;
        loop {
            if std::mem::take(&mut look) {
                self.look();
            }
            self.updating
                .tick(&mut self.editors, Instant::now(), unix_now());
            if self.updating.has_left() {
                break;
            }
            let event = if self.has_a_session() || self.updating.is_busy() {
                let tick = self.updates.tick(&self.editors, Instant::now(), unix_now());
                if let Some(source) = tick {
                    self.fetch(source);
                }
                let wait = self.updates.wait(&self.editors, Instant::now());
                match self.updating.is_busy() {
                    true => inbox.wait(Some(wait.unwrap_or(updating::POLL).min(updating::POLL))),
                    false => inbox.wait(wait),
                }
            } else if self.updates.is_answering(&self.editors) {
                inbox.wait(None)
            } else if let Some(event) = inbox.waiting() {
                Some(event)
            } else {
                // Once more before ending, for a session that has not asked yet.
                self.look();
                if !self.has_a_session() {
                    break;
                }
                continue;
            };
            look = event.as_ref().is_some_and(Event::may_change_the_locks);
            match event {
                // Answered first: the next thing this thread does is look.
                Some(Event::Asked(Request::Look, taken)) => {
                    let _ = taken.send(());
                }
                Some(event @ (Event::Joined(..) | Event::Heard(..))) => self.hear(event),
                Some(Event::Checked(fetched, can_update)) => {
                    self.updates.can_update(can_update);
                    self.updates.checked(&mut self.editors, fetched, unix_now());
                }
                Some(Event::Released(lock)) => {
                    self.watched.remove(&lock);
                }
                #[cfg(windows)]
                Some(Event::Leave) if self.heeds_the_installer() => break,
                // Not heeded: `heeds_the_installer` has said why.
                #[cfg(windows)]
                Some(Event::Leave) => {}
                None => {}
            }
        }
        log::info!(target: LOG_TARGET, "ending: no session is open");
    }

    /// Whether a session is open: its lock is waited for, or its editor is connected,
    /// whose lock may be one that could not be waited for.
    fn has_a_session(&self) -> bool {
        !self.watched.is_empty() || self.editors.has_session()
    }

    /// What comes of an editor's connection.
    fn hear(&mut self, event: Event) {
        match event {
            Event::Joined(id, who, editor) => {
                self.editors.join(id, who.clone(), editor);
                self.updates.joined(&mut self.editors, id, &who);
                self.updating.joined(&mut self.editors, id, &who);
            }
            // Its thread goes on once `_handled` is dropped, at the end of this.
            Event::Heard(id, from, _handled) => match self.editors.hear(id, from) {
                Some(said) => self.heed(id, said),
                // One that has gone leaves what it showed to another.
                None => self.updates.settle(&mut self.editors),
            },
            // dispatch-selector: callers pass an editor's events alone; this is the Manager's own enum
            _ => {}
        }
    }

    /// Do what the editor `id` asked.
    fn heed(&mut self, id: u64, said: Say) {
        let now = Instant::now();
        let said = match said {
            Say::Update(version) => match self.updates.installable(version) {
                Some((offer, source)) => {
                    let platform = Platform::current(updating::host());
                    self.updating
                        .begin(&mut self.editors, id, offer, source, platform, version);
                    return;
                }
                // The offer has gone since it was shown, as after a later check, or this
                // installation can no longer replace itself: answer with what is found.
                None => Say::Check,
            },
            Say::Cancel | Say::Asking | Say::Ready | Say::NotClosing | Say::Quitting => {
                self.updating.said(&mut self.editors, id, said);
                return;
            }
            said => said,
        };
        if let Some(source) = self.updates.said(&mut self.editors, id, said, now) {
            self.fetch(source);
        }
    }

    /// Whether an installer that asks this process to end is heeded: while no session is
    /// open, since every editor would be left without a Manager, and no update is under way,
    /// which this process has yet to tell its own installer to go on with.
    #[cfg(any(windows, test))]
    fn heeds_the_installer(&mut self) -> bool {
        self.look();
        let is_free = !self.has_a_session() && !self.updating.is_busy();
        if is_free {
            log::info!(target: LOG_TARGET, "ending: asked to by an installer's event");
        } else {
            log::warn!(target: LOG_TARGET, "asked to leave while there is work: ignored");
        }
        is_free
    }

    /// Fetch from `source` on a thread of its own, which comes back as an event however it
    /// ends.
    fn fetch(&mut self, source: updater::Source) {
        let events = self.events.clone();
        let platform = Platform::current(updating::host());
        let spawned = std::thread::Builder::new()
            .name("check".into())
            .spawn(move || {
                let can_update = || platform.can_update_itself();
                let _ = events.send(came_back(|| source.fetch(), can_update));
            });
        if let Err(e) = spawned {
            log::warn!(target: LOG_TARGET, "cannot check for updates: {e}");
            self.updates.checked(&mut self.editors, None, unix_now());
        }
    }

    fn look(&mut self) {
        self.watch_every_open_session();
        self.report();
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

/// Seconds since 1970.
/// What a fetch comes back as, however it ended: a panic in it is a check that failed.
fn came_back(
    fetch: impl FnOnce() -> Result<Vec<u8>, updater::FetchError>,
    can_update: impl FnOnce() -> bool,
) -> Event {
    let fetched = catch_unwind(AssertUnwindSafe(fetch)).ok();
    let can_update = catch_unwind(AssertUnwindSafe(can_update)).unwrap_or(false);
    Event::Checked(fetched, can_update)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_secs()).ok())
        .unwrap_or(0)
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

/// Starts the editor installed beside this program, as it was found at this start: after an
/// update that is the installed one, under the same name.
fn starter() -> updating::Start {
    let editor = std::env::current_exe().map(|manager| {
        manager.with_file_name(if cfg!(windows) {
            "scribobulate.exe"
        } else {
            "scribobulate"
        })
    });
    Box::new(move |session: &Session, behind| {
        let editor = editor
            .as_ref()
            .map_err(|e| io::Error::new(e.kind(), e.to_string()))?;
        let name = session.as_ref().map(|name| name.shown());
        sessions::manager::start_editor(editor, name, behind)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mutations: a look for every line an editor writes; none for a session that asks.
    #[test]
    fn the_locks_are_looked_at_only_for_what_can_change_them() {
        let (taken, _decided) = mpsc::sync_channel(1);
        assert!(Event::Asked(Request::Look, taken).may_change_the_locks());
        assert!(Event::Released(PathBuf::new()).may_change_the_locks());
        assert!(!Event::Checked(None, false).may_change_the_locks());
        let (events, arriving) = mpsc::channel();
        let mut hear = inbox::hearer(events, |from, handled| Event::Heard(1, from, handled));
        let writing = std::thread::spawn(move || hear(FromEditor::Refused));
        let line = arriving.recv().unwrap();
        assert!(!line.may_change_the_locks());
        assert!(line.is_an_editors());
        drop(line);
        writing.join().unwrap();
    }

    /// TDD 33.18. Mutations: the event heeded whatever is open; never heeded.
    #[test]
    fn an_installers_event_is_heeded_only_while_no_session_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let manager = |events| Manager {
            app_state: dir.path(),
            updates: Updates::new(Record::open(dir.path()), None, Instant::now()),
            updating: Updating::new(dir.path(), updating::host(), starter()),
            events,
            watched: BTreeMap::new(),
            open: BTreeSet::new(),
            editors: Editors::new(),
        };
        let (events, _arriving) = mpsc::channel();
        assert!(manager(events.clone()).heeds_the_installer());
        let mut updating = manager(events.clone());
        updating.updating.await_for_test(None);
        assert!(!updating.heeds_the_installer(), "an update under way");
        let held = lock::SessionLock::claim(dir.path()).unwrap();
        assert!(!manager(events).heeds_the_installer());
        drop(held);
    }

    /// TDD 32.7. Mutations: a fetch that panics takes its thread with it, and nothing comes
    /// back; what it could not answer taken for a yes.
    #[test]
    fn a_fetch_that_panics_comes_back_all_the_same() {
        let event = came_back(|| panic!("the fetch"), || panic!("the platform"));
        assert!(matches!(event, Event::Checked(None, false)));
        let event = came_back(|| Ok(Vec::new()), || true);
        assert!(matches!(event, Event::Checked(Some(Ok(_)), true)));
    }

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

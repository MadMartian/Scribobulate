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
//! **It is on a thread of its own** ([`run`]): the process's main thread is the window's
//! (`window.rs`), which it hands things to and never waits for. The process ends when the
//! Manager does, however the window is.
//!
//! **It ends with the last session, and never while one is open**, nor while its window is:
//! a reader who deletes the last open session there still has the others in front of them.
//! Closing the window then ends it. No editor outlives its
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
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sessions::alter::Unaltered;
use sessions::messages::{
    Address, Editor, FromEditor, Listener, Notice, Reason, Request, Say, Tell, Who,
};
use sessions::statehome::app_state_directory;
use sessions::{lock, store};
use updater::platform::update::Platform;

use crate::diary;
use crate::editors::Editors;
use crate::inbox::{self, Handled, Inbox, Queued};
use crate::managing::{self, Change, Managing, Outcome};
use crate::record::Record;
use crate::restart::Session;
use crate::updates::{Fetched, Updates};
use crate::updating::{self, Updating};
use crate::window::{self, Desk, Order};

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

/// How long the main thread has to end by itself once the Manager has. A window that is held
/// up is not to keep the process: an installer may be waiting for its end.
const WINDOW_LIMIT: Duration = Duration::from_secs(2);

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
    /// What the window, or its reader, says.
    Ordered(Order),
    /// The thread that changed a session on the disk is done.
    Changed(Result<(), Unaltered>),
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
        matches!(
            self,
            Self::Asked(Request::Look, _) | Self::Released(_) | Self::Changed(_)
        )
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
        Some(listener) => beside_the_window(app_state.to_owned(), listener),
        None => Ok(()),
    }
}

/// Serve on a thread of its own, this one being the window's until that has ended.
fn beside_the_window(app_state: PathBuf, listener: Listener) -> io::Result<()> {
    // For GTK, which may never start: it reads the environment, which only a process of one
    // thread may change.
    gtkbase::prepare();
    let main_loop = glib::MainLoop::new(None, false);
    let (served, is_served) = mpsc::sync_channel(1);
    let until = main_loop.clone();
    std::thread::Builder::new()
        .name("manager".into())
        .spawn(move || {
            let served_out = catch_unwind(AssertUnwindSafe(|| serve(&app_state, listener)))
                .unwrap_or_else(|_| Err(io::Error::other("something went wrong")));
            let is_ok = served_out.is_ok();
            let _ = served.send(served_out);
            // Also where the loop has not begun yet: it quits as soon as it does.
            glib::MainContext::default().invoke(move || until.quit());
            std::thread::sleep(WINDOW_LIMIT);
            log::warn!(target: LOG_TARGET, "the window: held up, so it is ended");
            std::process::exit(i32::from(!is_ok));
        })?;
    main_loop.run();
    is_served
        .recv()
        .unwrap_or_else(|_| Err(io::Error::other("the Manager is gone")))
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
    let ordered = events.clone();
    let desk = Desk::new(app_state, move |order| {
        let _ = ordered.send(Event::Ordered(order));
    });
    tidy(app_state, &Platform::current(updating::host()));
    Manager {
        app_state,
        updates,
        updating,
        watched: BTreeMap::new(),
        open: BTreeSet::new(),
        editors: Editors::under(&Platform::current(updating::host())),
        managing: Managing::new(app_state, on_disk(app_state, events.clone())),
        desk,
        window: Window::default(),
        events,
    }
    .run(Inbox::new(arriving));
    Ok(())
}

/// What is waited for, and whether that can be given up.
type Waiting = (Option<String>, bool);

/// What the Manager knows of its window.
#[derive(Default)]
struct Window {
    /// From when it is asked for until it is closed.
    is_open: bool,
    /// The editors that asked for it and have had no answer.
    asked_by: Vec<u64>,
    /// What it was last told is waited for.
    waiting: Waiting,
    /// All it was told of that.
    #[cfg(test)]
    told: Vec<Waiting>,
}

impl Window {
    /// It was asked for, and could be shown or not. It may be a new one, which has been told
    /// nothing.
    fn answered(&mut self, is_shown: bool) {
        self.is_open &= is_shown;
        self.waiting = Waiting::default();
    }

    /// `waiting`, if it has not been told that.
    fn is_to_be_told(&mut self, waiting: Waiting) -> Option<Waiting> {
        if waiting == self.waiting {
            return None;
        }
        self.waiting.clone_from(&waiting);
        #[cfg(test)]
        self.told.push(waiting.clone());
        Some(waiting)
    }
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
    managing: Managing,
    desk: Desk,
    window: Window,
}

impl Manager<'_> {
    /// Until no session is open, no reader waits for a check and the window is closed. What asks after that gets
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
            let outcome = self.managing.tick(&mut self.editors, Instant::now());
            self.tell_the_window(outcome);
            if let Some(name) = self.managing.asks(Instant::now()) {
                self.desk.bring_forward(name);
            }
            let is_working = self.updating.is_busy() || self.managing.is_busy();
            let event = if self.has_a_session() || is_working || self.window.is_open {
                let tick = self.updates.tick(&self.editors, Instant::now(), unix_now());
                if let Some(source) = tick {
                    self.fetch(source);
                }
                let wait = self.updates.wait(&self.editors, Instant::now());
                match is_working {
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
                Some(Event::Ordered(order)) => self.obey(order),
                Some(Event::Changed(result)) => {
                    let outcome = self.managing.done(result);
                    self.tell_the_window(outcome);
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
                // It may be a session that has another name now.
                self.desk.refresh(self.editors.names());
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
        let outcome = self.managing.said(&mut self.editors, id, &said, now);
        self.tell_the_window(outcome);
        let said = match said {
            Say::Manage(right) => {
                self.window.is_open = true;
                self.window.asked_by.push(id);
                let right = right.map(|right| right.as_str().to_owned());
                let may_change = self.editors.may_change_sessions();
                self.desk.show(right, may_change, self.editors.names());
                return;
            }
            Say::Update(version) if self.managing.is_busy() => {
                let why = Reason::Managing;
                let version = Some(version);
                let refused = Tell::Notice(Notice::NotUpdated { version, why });
                self.editors.tell(id, &refused);
                return;
            }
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

    /// Do what the window says.
    fn obey(&mut self, order: Order) {
        match order {
            Order::Shown(is_shown) => {
                self.window.answered(is_shown);
                self.tell_the_window(None);
                for id in std::mem::take(&mut self.window.asked_by) {
                    self.editors.tell(id, &Tell::Window(is_shown));
                }
            }
            Order::Closed => self.window.is_open = false,
            Order::Change(change) => {
                let is_updating = self.updating.is_busy();
                let now = Instant::now();
                let outcome = self
                    .managing
                    .begin(&mut self.editors, change, is_updating, now);
                self.tell_the_window(outcome);
            }
            Order::Stop => {
                let outcome = self.managing.stop(&mut self.editors);
                self.tell_the_window(outcome);
            }
        }
    }

    /// Hand the window what came of a change, and what is waited for now.
    fn tell_the_window(&mut self, outcome: Option<Outcome>) {
        if let Some(outcome) = outcome {
            let is_there = match (&outcome.failed, &outcome.change) {
                (None, Change::Add(name) | Change::Rename { to: name, .. }) => Some(name.clone()),
                _ => None,
            };
            self.window.waiting = (None, false);
            self.desk.over(outcome.to_string(), is_there);
        }
        let waiting = (self.managing.waits_for(), self.managing.can_stop());
        if let Some((what, can_stop)) = self.window.is_to_be_told(waiting) {
            self.desk.waiting(what, can_stop);
        }
    }

    /// Whether an installer that asks this process to end is heeded: while no session is
    /// open, since every editor would be left without a Manager, no update is under way,
    /// which this process has yet to tell its own installer to go on with, and no session is
    /// being changed. Its window alone does not keep it.
    #[cfg(any(windows, test))]
    fn heeds_the_installer(&mut self) -> bool {
        self.look();
        let is_working = self.updating.is_busy() || self.managing.is_busy();
        let is_free = !self.has_a_session() && !is_working;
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
        if open != self.open {
            self.desk.refresh(self.editors.names());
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

/// What a fetch comes back as, however it ended: a panic in it is a check that failed.
fn came_back(
    fetch: impl FnOnce() -> Result<Vec<u8>, updater::FetchError>,
    can_update: impl FnOnce() -> bool,
) -> Event {
    let fetched = catch_unwind(AssertUnwindSafe(fetch)).ok();
    let can_update = catch_unwind(AssertUnwindSafe(can_update)).unwrap_or(false);
    Event::Checked(fetched, can_update)
}

/// Seconds since 1970.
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

/// The editor installed beside this program, as this was found at its start: after an upgrade
/// or an update that is the installed one, under the same name.
pub(crate) fn editor_program() -> io::Result<PathBuf> {
    match sessions::manager::this_program() {
        Ok(manager) => Ok(window::beside(manager)),
        Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
    }
}

/// Clear away, off this thread, what a crash left of a change. A Manager that runs as
/// administrator changes no session (TDD 33.36), and leaves that to the next one.
fn tidy(app_state: &Path, platform: &Platform) -> Option<std::thread::JoinHandle<()>> {
    if platform.outranks_the_user() {
        return None;
    }
    let app_state = app_state.to_owned();
    std::thread::Builder::new()
        .name("tidy".into())
        .spawn(move || sessions::alter::tidy(&app_state))
        .inspect_err(|e| log::warn!(target: LOG_TARGET, "cannot look for what a crash left: {e}"))
        .ok()
}

/// Changes sessions on a thread of its own, which comes back as an event however it ends.
fn on_disk(app_state: &Path, events: Sender<Event>) -> managing::OnDisk {
    let app_state: Arc<Path> = Arc::from(app_state);
    Box::new(move |change| {
        let (app_state, done) = (Arc::clone(&app_state), events.clone());
        let spawned = std::thread::Builder::new()
            .name("change".into())
            .spawn(move || {
                let work = || managing::carry_out(&app_state, &change);
                let result = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
                    Err(Unaltered::Failed(io::Error::other("something went wrong")))
                });
                let _ = done.send(Event::Changed(result));
            });
        if let Err(e) = spawned {
            let _ = events.send(Event::Changed(Err(Unaltered::Failed(e))));
        }
    })
}

fn starter() -> updating::Start {
    let editor = editor_program();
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
    use sessions::SessionName;

    /// TDD 33.36: a Manager that runs as administrator changes no session, not even one that a
    /// crash left out of order. Mutation: put in order by any Manager.
    #[test]
    fn a_manager_that_runs_as_administrator_puts_nothing_in_order() {
        use updater::platform::update::testing::StandIn;
        let dir = tempfile::tempdir().unwrap();
        let name = SessionName::parse("Vet notes").unwrap();
        let aside = store::folder(dir.path(), &name).join("save-as.part");
        std::fs::create_dir_all(&aside).unwrap();
        std::fs::write(aside.join("session.toml"), "windows = []\n").unwrap();
        let elevated = StandIn::new();
        elevated.be_elevated();
        assert!(tidy(dir.path(), &elevated.platform()).is_none());
        assert!(aside.exists());
        let tidied = tidy(dir.path(), &StandIn::new().platform()).unwrap();
        tidied.join().unwrap();
        assert!(!aside.exists(), "the control");
    }

    fn a_manager(app_state: &Path, events: Sender<Event>) -> Manager<'_> {
        Manager {
            app_state,
            updates: Updates::new(Record::open(app_state), None, Instant::now()),
            updating: Updating::new(app_state, updating::host(), starter()),
            events,
            watched: BTreeMap::new(),
            open: BTreeSet::new(),
            editors: Editors::new(),
            managing: Managing::new(app_state, Box::new(|_| {})),
            desk: Desk::new(app_state, |_| {}),
            window: Window::default(),
        }
    }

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
        let manager = |events| a_manager(dir.path(), events);
        let (events, _arriving) = mpsc::channel();
        assert!(manager(events.clone()).heeds_the_installer());
        let mut updating = manager(events.clone());
        updating.updating.await_for_test(None);
        assert!(!updating.heeds_the_installer(), "an update under way");
        let mut windowed = manager(events.clone());
        windowed.window.is_open = true;
        assert!(windowed.heeds_the_installer(), "its window alone");
        let work = SessionName::parse("Work").unwrap();
        windowed.obey(Order::Change(Change::Add(work)));
        assert!(!windowed.heeds_the_installer(), "a session being changed");
        let held = lock::SessionLock::claim(dir.path()).unwrap();
        assert!(!manager(events).heeds_the_installer());
        drop(held);
        // TDD 33.11. Mutation: `begin` not told that an update is under way.
        let name = SessionName::parse("Work").unwrap();
        updating.obey(Order::Change(Change::Delete { name, unsaved: 0 }));
        assert!(!updating.managing.is_busy());
    }

    /// TDD 33.11a. Mutation: a window opened anew taken to show what the last was told.
    #[test]
    fn a_window_opened_anew_is_told_of_the_wait() {
        struct Silent;
        impl crate::editors::Told for Silent {
            fn tell(&self, _: &Tell) -> io::Result<()> {
                Ok(())
            }
            fn is_elevated(&self) -> bool {
                false
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let name = SessionName::parse("Vet notes").unwrap();
        let _open = lock::SessionLock::claim(&store::folder(dir.path(), &name)).unwrap();
        let (events, _arriving) = mpsc::channel();
        let mut manager = a_manager(dir.path(), events);
        let mut editors = Editors::new();
        editors.join(1, Who::Named(name.clone()), Silent);
        let delete = Change::Delete { name, unsaved: 0 };
        let begun = manager
            .managing
            .begin(&mut editors, delete, false, Instant::now());
        assert!(begun.is_none(), "it waits for the editor");
        manager.tell_the_window(None);
        manager.tell_the_window(None);
        let told = std::mem::take(&mut manager.window.told);
        assert!(matches!(&told[..], [(Some(_), true)]), "{told:?}");
        manager.obey(Order::Closed);
        manager.obey(Order::Shown(true));
        assert_eq!(manager.window.told, told);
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

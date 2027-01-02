//! One update carried out for every session (TDD §32): the download and the installer
//! (`updater::Update`), then the editors are asked about their unsaved documents, then all
//! are told to close, and only then is the installer told to go on.
//!
//! **Nothing closes until every open session has said it is ready.** A session is open
//! while its lock is held by its owner; one that is and is not connected cannot be asked,
//! so the update is called off. A separate copy (`--new-instance`) holds no session and is
//! asked nothing. They are asked one at a time, the one clicked in first, so that no two
//! questions cover each other. A session that has said `ready` takes no input until the
//! update is over, so that nothing comes to await an answer after it.
//!
//! **A session is never left closed by an update that did not happen**, unless its reader
//! quit it. Every open session is listed (`restart.rs`) before any is told to close, and
//! one that is called off while still closing is started again once it lets go.
//!
//! **A Manager that runs as administrator** installs for an elevated editor alone, and its
//! calling off starts only such again (`editors.rs`).
//!
//! **The installer is started by this process**, which checked its signature and digest,
//! and is told to go on as the last thing this process does.
//!
//! It tells editors with fixed words and writes no sentence. The clock is handed in.

use std::io;
use std::mem::discriminant;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sessions::messages::{Notice, Reason, Say, Tell, Version, Who};
use sessions::{lock, store, SessionName};
use updater::platform::update::{Failure, Platform};
use updater::{Host, NotUpdated, Now, Offer, Outcome, Source, Update};

use crate::editors::{Editors, Told};
use crate::restart::{self, Session};

const LOG_TARGET: &str = "scribobulate::manager";

/// The application's id, which an installer's bundle must carry.
pub(crate) const APP_ID: &str = "com.extollit.scribobulate";

/// How often an update is looked at.
pub(crate) const POLL: Duration = Duration::from_millis(100);

/// How often the same step, further along, is told. A line that finds no room ends the
/// editor's connection, and one whose main loop is held up reads none meanwhile.
const TELL_EVERY: Duration = Duration::from_secs(1);

/// How long an editor, once asked, has to say that it is putting its questions.
const ACKNOWLEDGE_LIMIT: Duration = Duration::from_secs(10);

/// How long the sessions have to end once told to close, and how long one that has not is
/// watched for, to be started again.
const CLOSE_LIMIT: Duration = Duration::from_secs(30);

/// An update asked for while a session is open and not connected waits this long before
/// its download: one just started joins within it, and one that has no Manager never does.
const JOIN_WAIT: Duration = Duration::from_secs(30);

/// A process that ends, by a quit or killed, can lose its connection a moment before it lets
/// go of its session's lock.
const GONE_GRACE: Duration = Duration::from_secs(2);

/// How long a session started again has to join and be told what it is owed.
const OWED_LIMIT: Duration = Duration::from_secs(30);

/// The pauses before what is left of a download is removed again: a cancelled installer
/// takes a moment to end, and Windows removes no open file.
const REMOVAL_RETRIES: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
];

pub(crate) fn host() -> Host {
    Host {
        app_id: APP_ID,
        state_directory: sessions::statehome::app_state_directory,
        installer_limit: updater::MAX_INSTALLER_BYTES,
        session_switch: sessions::manager::INSTANCE_SWITCH,
        session_name: |raw| {
            SessionName::parse(raw)
                .ok()
                .map(|name| name.shown().to_owned())
        },
    }
}

/// Start the editor as a session, behind the window in front or not.
pub(crate) type Start = Box<dyn FnMut(&Session, bool) -> io::Result<()>>;

pub(crate) struct Updating {
    app_state: PathBuf,
    host: Host,
    start: Start,
    held_back: Option<HeldBack>,
    running: Option<Running>,
    owed: Option<Owed>,
    /// Sessions that may yet close for an update that did not happen, each to be started
    /// if it lets go by then without its reader having quit it, and behind the others or not.
    awaited: Vec<(Session, Instant, bool)>,
    /// The last removal of a download: no update begins while it runs.
    sweeping: Option<JoinHandle<()>>,
    /// The installer has been told to go on: this process has only to end.
    left: bool,
}

/// An update not begun, for want of a session that has not joined.
struct HeldBack {
    clicked: u64,
    offer: Offer,
    source: Source,
    platform: Platform,
    version: Version,
    until: Instant,
}

struct Running {
    update: Update,
    version: Version,
    size: u64,
    /// The editor the reader clicked in, and who it is.
    clicked: u64,
    who: Who,
    /// The step last told to it, and when a step of the download last was.
    told: Option<Notice>,
    told_at: Option<Instant>,
    phase: Phase,
}

enum Phase {
    /// Downloading, checking and starting the installer.
    Getting,
    /// The sessions, in the order they are asked in.
    Asking(Vec<Asked>),
    Closing(Closing),
}

/// Every change of kind, and the same kind further along only every [`TELL_EVERY`].
fn is_to_be_told(
    (told, at): (Option<Notice>, Option<Instant>),
    step: &Notice,
    now: Instant,
) -> bool {
    let is_new = told.is_none_or(|told| discriminant(&told) != discriminant(step));
    let is_due = at.is_none_or(|at| now.duration_since(at) >= TELL_EVERY);
    is_new || (is_due && told != Some(*step))
}

struct Asked {
    id: u64,
    who: Who,
    answer: Answer,
    gone_since: Option<Instant>,
    /// It said that it ends of its own accord.
    quitting: bool,
}

#[derive(PartialEq, Eq)]
enum Answer {
    /// Its turn has not come.
    Unasked,
    /// Asked, and nothing yet: due by then.
    Due(Instant),
    /// The reader is being asked, for as long as it takes.
    Asking,
    Ready,
}

struct Closing {
    version: Version,
    /// Those of `sessions` whose editor ran as administrator.
    elevated: Vec<Session>,
    /// The sessions that were open when they were told to close.
    sessions: Vec<Session>,
    until: Instant,
    /// Why it is called off, once it is: those still ending are waited for first.
    failed: Option<Reason>,
    /// Those that chose not to close.
    refused: Vec<Session>,
    /// Those their reader quit.
    quit: Vec<Session>,
}

impl Asked {
    fn new(id: u64, who: &Who) -> Self {
        Self {
            id,
            who: who.clone(),
            answer: Answer::Unasked,
            gone_since: None,
            quitting: false,
        }
    }
}

fn of(asked: &mut [Asked], id: u64) -> Option<&mut Asked> {
    asked.iter_mut().find(|one| one.id == id)
}

/// Ask the first session that is not ready, unless it has been asked. Says whether all are
/// ready.
fn ask_next<C: Told>(editors: &mut Editors<C>, asked: &mut [Asked], now: Instant) -> bool {
    // One that has just gone may have crashed, ready or not.
    let Some(next) = asked
        .iter_mut()
        .find(|one| one.answer != Answer::Ready || !editors.is_connected(one.id))
    else {
        return true;
    };
    if next.answer == Answer::Unasked && editors.is_connected(next.id) {
        next.answer = Answer::Due(now + ACKNOWLEDGE_LIMIT);
        editors.tell(next.id, &Tell::AskUnsaved);
    }
    false
}

/// What a session that was closed for nothing is told once it is back.
struct Owed {
    who: Who,
    notice: Notice,
    until: Instant,
}

/// The session `who` holds, if it holds one.
fn session_of(who: &Who) -> Option<Session> {
    match who {
        Who::Everyday => Some(None),
        Who::Named(name) => Some(Some(name.clone())),
        Who::Separate => None,
    }
}

fn same(a: &Session, b: &Session) -> bool {
    a.as_ref().map(SessionName::key) == b.as_ref().map(SessionName::key)
}

fn folder(app_state: &Path, session: &Session) -> PathBuf {
    match session {
        Some(name) => store::folder(app_state, name),
        None => app_state.to_owned(),
    }
}

/// Every session an editor holds now.
fn open_sessions(app_state: &Path) -> io::Result<Vec<Session>> {
    let named = store::folders(app_state)?
        .into_iter()
        .filter(|(_, folder)| lock::is_owned(folder))
        .map(|(keyed, _)| Some(keyed));
    let everyday = lock::is_owned(app_state).then_some(None);
    Ok(everyday.into_iter().chain(named).collect())
}

/// `session` under the name its editor joined with, which is the one its reader gave it.
fn as_joined<C: Told>(editors: &Editors<C>, session: Session) -> Session {
    let mut theirs = editors
        .ids()
        .into_iter()
        .filter_map(|id| editors.who(id).and_then(session_of));
    theirs.find(|one| same(one, &session)).unwrap_or(session)
}

/// Whether `session`'s editor runs as administrator. One of two that does not counts.
fn is_elevated_session<C: Told>(editors: &Editors<C>, session: &Session) -> bool {
    let mut theirs = editors.ids().into_iter().filter(|id| {
        let theirs = editors.who(*id).and_then(session_of);
        theirs.is_some_and(|theirs| same(&theirs, session))
    });
    let first = theirs.next();
    first.is_some_and(|id| editors.is_elevated(id)) && theirs.all(|id| editors.is_elevated(id))
}

/// Whether an editor of `session` is connected.
fn is_joined<C: Told>(editors: &Editors<C>, session: &Session) -> bool {
    editors.ids().into_iter().any(|id| {
        let theirs = editors.who(id).and_then(session_of);
        theirs.is_some_and(|theirs| same(&theirs, session))
    })
}

impl Updating {
    pub(crate) fn new(app_state: &Path, host: Host, start: Start) -> Self {
        Self {
            app_state: app_state.to_owned(),
            host,
            start,
            held_back: None,
            running: None,
            owed: None,
            awaited: Vec::new(),
            sweeping: None,
            left: false,
        }
    }

    /// Whether this Manager has something to finish, sessions open or not.
    pub(crate) fn is_busy(&self) -> bool {
        self.held_back.is_some()
            || self.running.is_some()
            || self.owed.is_some()
            || !self.awaited.is_empty()
    }

    /// As after an update called off with `session` still ending.
    #[cfg(test)]
    pub(crate) fn await_for_test(&mut self, session: Session) {
        let until = Instant::now() + CLOSE_LIMIT;
        self.awaited.push((session, until, true));
    }

    /// Whether the installer waits for nothing but this process's end.
    pub(crate) fn has_left(&self) -> bool {
        self.left
    }

    /// Update to `offer`, for the reader in the editor `id`, unless an update is under way.
    pub(crate) fn begin<C: Told>(
        &mut self,
        editors: &mut Editors<C>,
        id: u64,
        offer: Offer,
        source: Source,
        platform: Platform,
        version: Version,
    ) {
        let Some(who) = editors
            .who(id)
            .filter(|who| **who != Who::Separate)
            .cloned()
        else {
            log::warn!(target: LOG_TARGET, "updates: only a session can ask for an update");
            return;
        };
        // Whatever it was shown: nothing is fetched for it.
        if !editors.may_update(id) {
            log::warn!(target: LOG_TARGET, "updates: refused to an editor that is not elevated");
            editors.tell(id, &Tell::Notice(Notice::Available(version)));
            return;
        }
        let is_removing = self.sweeping.as_ref().is_some_and(|s| !s.is_finished());
        if self.running.is_some() || self.held_back.is_some() || is_removing {
            let notice = Notice::NotUpdated {
                version: Some(version),
                why: Reason::AnotherUpdate,
            };
            editors.tell(id, &Tell::Notice(notice));
            return;
        }
        // Before anything is downloaded. Sessions that cannot be listed are left to `ask`.
        if self.unaskable(editors) == Some(Reason::NotConnected) {
            editors.tell(id, &Tell::Notice(Notice::Awaiting(version)));
            self.held_back = Some(HeldBack {
                clicked: id,
                offer,
                source,
                platform,
                version,
                until: Instant::now() + JOIN_WAIT,
            });
            return;
        }
        let restart = session_of(&who)
            .flatten()
            .and_then(|name| self.host.session(name.shown()));
        let update = Update::begin(offer, source, platform, self.host, restart, |work| {
            if let Err(e) = std::thread::Builder::new()
                .name("update".into())
                .spawn(work)
            {
                log::warn!(target: LOG_TARGET, "updates: cannot work on the update: {e}");
            }
        });
        log::info!(target: LOG_TARGET, "updates: updating to {version}");
        self.running = Some(Running {
            update,
            version,
            size: offer.download.map_or(0, |download| download.size),
            clicked: id,
            who,
            told: None,
            told_at: None,
            phase: Phase::Getting,
        });
    }

    /// What the editor `id` said of the update under way.
    pub(crate) fn said<C: Told>(&mut self, editors: &mut Editors<C>, id: u64, said: Say) {
        let quit = (said == Say::Quitting)
            .then(|| editors.who(id).and_then(session_of))
            .flatten();
        if let Some(quit) = &quit {
            self.awaited.retain(|(one, ..)| !same(one, quit));
        }
        let is_held_back = self.held_back.as_ref().is_some_and(|h| h.clicked == id);
        if said == Say::Cancel && is_held_back {
            if let Some(held) = self.held_back.take() {
                let size = held.offer.download.map_or(0, |download| download.size);
                editors.tell(id, &Tell::GoOn);
                editors.tell(id, &Tell::Notice(offered(held.version, size)));
            }
            return;
        }
        let Some(running) = &mut self.running else {
            return;
        };
        let is_clicked = running.clicked == id;
        match (said, &mut running.phase) {
            (Say::Cancel, Phase::Getting | Phase::Asking(_)) if is_clicked => {
                self.call_off(editors, None, false);
            }
            (Say::Asking, Phase::Asking(asked)) => {
                if let Some(one) = of(asked, id) {
                    // Also from one that was ready: its reader's quit asks again.
                    if matches!(one.answer, Answer::Due(_) | Answer::Ready) {
                        one.answer = Answer::Asking;
                    }
                }
            }
            (Say::Quitting, Phase::Asking(asked)) => {
                if let Some(one) = of(asked, id) {
                    one.quitting = true;
                }
            }
            (Say::Ready, Phase::Asking(asked)) => {
                if let Some(one) = of(asked, id) {
                    one.answer = Answer::Ready;
                }
            }
            (Say::Quitting, Phase::Closing(closing)) => closing.quit.extend(quit),
            (Say::NotClosing, Phase::Asking(asked)) if asked.iter().any(|one| one.id == id) => {
                // The clicked session's own reader chose it, and needs no telling why.
                self.call_off(editors, Some(Reason::Refused), is_clicked);
            }
            (Say::NotClosing, Phase::Closing(closing)) => {
                if let Some(session) = editors.who(id).and_then(session_of) {
                    closing.refused.push(session);
                    closing.failed.get_or_insert(Reason::Refused);
                }
            }
            _ => {}
        }
    }

    /// `id` has joined `editors`.
    pub(crate) fn joined<C: Told>(&mut self, editors: &mut Editors<C>, id: u64, who: &Who) {
        let is_owed = |owed: &Owed| {
            let sessions = session_of(&owed.who).zip(session_of(who));
            sessions.is_some_and(|(owed, joined)| same(&owed, &joined))
        };
        if self.owed.as_ref().is_some_and(is_owed) {
            if let Some(owed) = self.owed.take() {
                editors.tell(id, &Tell::Notice(owed.notice));
            }
        }
        if *who == Who::Separate {
            return;
        }
        match self.running.as_mut().map(|running| &mut running.phase) {
            Some(Phase::Asking(asked)) => asked.push(Asked::new(id, who)),
            // Opened too late to be asked.
            Some(Phase::Closing(closing)) => {
                closing.failed.get_or_insert(Reason::NotConnected);
            }
            Some(Phase::Getting) | None => {}
        }
    }

    /// Look where the update is, and do what follows.
    pub(crate) fn tick<C: Told>(&mut self, editors: &mut Editors<C>, now: Instant, unix_now: i64) {
        if self.owed.as_ref().is_some_and(|owed| now >= owed.until) {
            self.owed = None;
        }
        self.start_those_let_go(editors, now);
        self.begin_those_held_back(editors, now);
        let Some(running) = &mut self.running else {
            return;
        };
        let is_closing = matches!(running.phase, Phase::Closing(_));
        if !is_closing && !editors.is_connected(running.clicked) {
            log::info!(target: LOG_TARGET, "updates: the session that asked has gone");
            self.call_off(editors, None, false);
            return;
        }
        let at = running.update.poll();
        let step = match at {
            Now::Over(Outcome::AlreadyInstalled(found)) if !is_closing => {
                self.already_installed(editors, &found.to_string());
                return;
            }
            Now::Over(Outcome::AlreadyInstalled(_)) => {
                self.fail(editors, Reason::WentWrong);
                None
            }
            Now::Over(Outcome::Failed(why)) => {
                self.fail(editors, reason(why));
                None
            }
            Now::Downloading(received) => Some(Notice::Downloading {
                version: running.version,
                received,
                size: running.size,
            }),
            Now::Checking => Some(Notice::Checking(running.version)),
            Now::Preparing => Some(Notice::Preparing(running.version)),
            Now::Ready => None,
        };
        let Some(running) = &mut self.running else {
            return;
        };
        match &running.phase {
            Phase::Getting => {
                let told = (running.told, running.told_at);
                if let Some(step) = step.filter(|step| is_to_be_told(told, step, now)) {
                    running.told = Some(step);
                    running.told_at = Some(now);
                    editors.tell(running.clicked, &Tell::Notice(step));
                }
                if at == Now::Ready {
                    self.ask(editors, now);
                }
            }
            Phase::Asking(_) => self.hear_answers(editors, now, unix_now),
            Phase::Closing(_) => self.see_them_end(editors, now),
        }
    }

    /// Begin an update that waited, once every open session can be asked, or call it off.
    fn begin_those_held_back<C: Told>(&mut self, editors: &mut Editors<C>, now: Instant) {
        let Some(held) = &self.held_back else {
            return;
        };
        if !editors.is_connected(held.clicked) {
            self.held_back = None;
            return;
        }
        let until = held.until;
        let why = self
            .unaskable(editors)
            .filter(|why| *why == Reason::NotConnected);
        if why.is_some() && now < until {
            return;
        }
        let Some(held) = self.held_back.take() else {
            return;
        };
        let Some(why) = why else {
            let (offer, source, platform) = (held.offer, held.source, held.platform);
            self.begin(editors, held.clicked, offer, source, platform, held.version);
            return;
        };
        log::info!(target: LOG_TARGET, "updates: not begun: {why:?}");
        editors.tell(held.clicked, &Tell::GoOn);
        let notice = Notice::NotUpdated {
            version: Some(held.version),
            why,
        };
        editors.tell(held.clicked, &Tell::Notice(notice));
    }

    /// Ask every session about its unsaved documents, closing nothing.
    fn ask<C: Told>(&mut self, editors: &mut Editors<C>, now: Instant) {
        if let Some(why) = self.unaskable(editors) {
            self.fail(editors, why);
            return;
        }
        let Some(running) = &mut self.running else {
            return;
        };
        let mut asked: Vec<Asked> = editors
            .ids()
            .into_iter()
            .filter_map(|id| {
                let who = editors.who(id).filter(|who| **who != Who::Separate)?;
                let mut one = Asked::new(id, who);
                // It may have said so before there was anything to ask.
                one.quitting = editors.is_quitting(id);
                Some(one)
            })
            .collect();
        asked.sort_by_key(|one| one.id != running.clicked);
        log::info!(target: LOG_TARGET, "updates: asking {} sessions", asked.len());
        // The reader is told that they are being asked, and can still cancel.
        let asking = Notice::AskingAll(running.version);
        running.told = Some(asking);
        editors.tell(running.clicked, &Tell::Notice(asking));
        ask_next(editors, &mut asked, now);
        running.phase = Phase::Asking(asked);
    }

    /// Why some open session cannot be asked, if one cannot.
    fn unaskable<C: Told>(&self, editors: &Editors<C>) -> Option<Reason> {
        let open = match open_sessions(&self.app_state) {
            Ok(open) => open,
            Err(e) => {
                log::warn!(target: LOG_TARGET, "updates: cannot list the sessions: {e}");
                return Some(Reason::WentWrong);
            }
        };
        let connected: Vec<Session> = editors
            .ids()
            .into_iter()
            .filter_map(|id| editors.who(id).and_then(session_of))
            .collect();
        open.iter()
            .any(|session| !connected.iter().any(|one| same(one, session)))
            .then_some(Reason::NotConnected)
    }

    fn hear_answers<C: Told>(&mut self, editors: &mut Editors<C>, now: Instant, unix_now: i64) {
        let Some(Running {
            phase: Phase::Asking(asked),
            ..
        }) = &mut self.running
        else {
            return;
        };
        let app_state = &self.app_state;
        // One quit and started again is listed under its new connection, which holds the lock.
        let there: Vec<Session> = asked
            .iter()
            .filter(|one| editors.is_connected(one.id))
            .filter_map(|one| session_of(&one.who))
            .collect();
        asked.retain(|one| {
            let is_there = |session: Session| there.iter().any(|other| same(other, &session));
            editors.is_connected(one.id)
                || !one.quitting
                || !session_of(&one.who).is_some_and(is_there)
        });
        let mut lost = None;
        asked.retain_mut(|one| {
            if editors.is_connected(one.id) {
                if matches!(one.answer, Answer::Due(due) if now >= due) {
                    lost = Some(Reason::NoAnswer);
                }
                return true;
            }
            let session = session_of(&one.who).unwrap_or_default();
            let has_rejoined = there.iter().any(|other| same(other, &session));
            if has_rejoined || !lock::is_owned(&folder(app_state, &session)) {
                // Gone without a word of quitting: it crashed or was killed, and there is
                // nothing left for the reader to close. Its answer will not come.
                if !one.quitting {
                    lost = Some(Reason::NoAnswer);
                }
                // Quit by its reader: nothing is left to ask.
                return !one.quitting;
            }
            // It still runs, or is on its way out.
            let since = *one.gone_since.get_or_insert(now);
            if now.duration_since(since) >= GONE_GRACE {
                lost = Some(Reason::NotConnected);
            }
            true
        });
        if let Some(why) = lost {
            self.fail(editors, why);
            return;
        }
        if ask_next(editors, asked, now) {
            self.close(editors, now, unix_now);
        }
    }

    /// Every session is ready: have them all close.
    fn close<C: Told>(&mut self, editors: &mut Editors<C>, now: Instant, unix_now: i64) {
        if let Some(why) = self.unaskable(editors) {
            self.fail(editors, why);
            return;
        }
        let mut sessions: Vec<Session> = match open_sessions(&self.app_state) {
            Ok(sessions) => sessions
                .into_iter()
                .map(|session| as_joined(editors, session))
                .collect(),
            Err(e) => {
                log::warn!(target: LOG_TARGET, "updates: cannot list the sessions: {e}");
                self.fail(editors, Reason::WentWrong);
                return;
            }
        };
        // One still to be started for an earlier update is this one's to start.
        for (session, ..) in self.awaited.drain(..) {
            if !sessions.iter().any(|one| same(one, &session)) {
                sessions.push(session);
            }
        }
        let elevated = sessions
            .iter()
            .filter(|session| is_elevated_session(editors, session))
            .cloned()
            .collect();
        // Before anyone is told: a session that closed is on it, whatever happens next.
        if let Err(e) = restart::save(&self.app_state, &sessions, unix_now) {
            log::warn!(target: LOG_TARGET, "updates: cannot list the sessions to start: {e}");
            self.fail(editors, Reason::WentWrong);
            return;
        }
        let Some(running) = &mut self.running else {
            return;
        };
        log::info!(target: LOG_TARGET, "updates: closing {} sessions", sessions.len());
        running.phase = Phase::Closing(Closing {
            version: running.version,
            elevated,
            sessions,
            until: now + CLOSE_LIMIT,
            failed: None,
            refused: Vec::new(),
            quit: Vec::new(),
        });
        editors.tell(
            running.clicked,
            &Tell::Notice(Notice::Leaving(running.version)),
        );
        for id in editors.ids() {
            if editors.is_session(id) {
                editors.tell(id, &Tell::Close);
            }
        }
    }

    fn see_them_end<C: Told>(&mut self, editors: &mut Editors<C>, now: Instant) {
        let Some(Running {
            phase: Phase::Closing(closing),
            ..
        }) = &mut self.running
        else {
            return;
        };
        let app_state = &self.app_state;
        let still_open = |session: &Session| lock::is_owned(&folder(app_state, session));
        let waiting = closing.sessions.iter().any(|session| {
            !closing.refused.iter().any(|one| same(one, session)) && still_open(session)
        });
        if now >= closing.until && waiting {
            closing.failed.get_or_insert(Reason::DidNotClose);
        } else if waiting {
            return;
        }
        if closing.failed.is_some() {
            self.bring_back(editors, now);
            return;
        }
        // One that opened meanwhile, or an editor still on its way out.
        let others = open_sessions(app_state).map_or(true, |open| !open.is_empty());
        let connected = editors.ids().into_iter().any(|id| editors.is_session(id));
        if others || connected {
            if now >= closing.until {
                closing.failed = Some(Reason::DidNotClose);
            }
            return;
        }
        self.leave(editors, now);
    }

    /// Every session has ended: tell the installer to go on.
    fn leave<C: Told>(&mut self, editors: &mut Editors<C>, now: Instant) {
        let Some(running) = self.running.take() else {
            return;
        };
        let Phase::Closing(closing) = running.phase else {
            return;
        };
        log::info!(target: LOG_TARGET, "updates: leaving to be updated to {}", running.version);
        match running.update.proceed() {
            Ok(()) => self.left = true,
            Err(state) => {
                log::error!(target: LOG_TARGET, "updates: the installer did not go on: {state:?}");
                self.forget_the_list();
                self.sweep();
                let notice = Notice::NotUpdated {
                    version: Some(running.version),
                    why: Reason::InstallerFailed,
                };
                self.start_again(
                    editors,
                    &closing,
                    running.clicked,
                    &running.who,
                    notice,
                    now,
                );
            }
        }
    }

    /// Call off an update that has closed some sessions, and start those again.
    fn bring_back<C: Told>(&mut self, editors: &mut Editors<C>, now: Instant) {
        let Some(running) = self.running.take() else {
            return;
        };
        let Phase::Closing(closing) = running.phase else {
            return;
        };
        let why = closing.failed.unwrap_or(Reason::WentWrong);
        log::warn!(target: LOG_TARGET, "updates: called off while closing: {why:?}");
        drop(running.update);
        self.sweep();
        self.forget_the_list();
        go_on(editors);
        let clicked = session_of(&running.who).unwrap_or_default();
        let notice = match closing.refused.iter().any(|one| same(one, &clicked)) {
            true => offered(running.version, running.size),
            false => Notice::NotUpdated {
                version: Some(running.version),
                why,
            },
        };
        self.start_again(
            editors,
            &closing,
            running.clicked,
            &running.who,
            notice,
            now,
        );
    }

    /// An update called off brings nothing back later.
    fn forget_the_list(&self) {
        if let Err(e) = restart::remove(&self.app_state) {
            log::warn!(target: LOG_TARGET, "updates: the list is left: {e}");
        }
    }

    /// Start each session that was told to close and has, and keep watch on those that
    /// still may. Tell `who` the `notice`, in the editor `clicked` or once it is back; where
    /// one is left closed, that sessions have to be opened again instead.
    fn start_again<C: Told>(
        &mut self,
        editors: &mut Editors<C>,
        closing: &Closing,
        clicked: u64,
        who: &Who,
        notice: Notice,
        now: Instant,
    ) {
        let theirs = session_of(who).unwrap_or_default();
        // Whether the editor that asked has ended, or may yet.
        let (mut has_ended, mut may_end) = (false, false);
        let mut left_closed = false;
        for session in &closing.sessions {
            if closing.quit.iter().any(|one| same(one, session)) {
                continue;
            }
            let is_open = lock::is_owned(&folder(&self.app_state, session));
            if is_open && closing.refused.iter().any(|one| same(one, session)) {
                continue;
            }
            let was_elevated = closing.elevated.iter().any(|one| same(one, session));
            if !editors.may_start_again(was_elevated) {
                left_closed = true;
            } else if !is_open {
                self.start_one(session, !same(session, &theirs));
                has_ended |= same(session, &theirs);
            } else {
                let behind = !same(session, &theirs);
                self.awaited
                    .push((session.clone(), now + CLOSE_LIMIT, behind));
                may_end |= !behind;
            }
        }
        let notice = match left_closed {
            true => Notice::NotUpdated {
                version: Some(closing.version),
                why: Reason::Reopen,
            },
            false => notice,
        };
        // Its connection can outlast its session by a moment.
        let is_told = !has_ended && editors.is_connected(clicked);
        if is_told {
            editors.tell(clicked, &Tell::Notice(notice));
        }
        if !is_told || may_end {
            self.owed = Some(Owed {
                who: who.clone(),
                notice,
                until: now + OWED_LIMIT,
            });
        }
    }

    /// Start what was still closing and has since let go. One still connected has not been
    /// heard to the end, which may say that its reader quit it.
    fn start_those_let_go<C: Told>(&mut self, editors: &Editors<C>, now: Instant) {
        let app_state = &self.app_state;
        let mut let_go = Vec::new();
        self.awaited.retain(|(session, until, behind)| {
            if lock::is_owned(&folder(app_state, session)) || is_joined(editors, session) {
                return now < *until;
            }
            let_go.push((session.clone(), *behind));
            false
        });
        for (session, behind) in &let_go {
            self.start_one(session, *behind);
        }
    }

    /// Start one session, logging what cannot be.
    fn start_one(&mut self, session: &Session, behind: bool) {
        if let Err(e) = (self.start)(session, behind) {
            log::warn!(target: LOG_TARGET, "updates: cannot start a session again: {e}");
        }
    }

    /// Start the sessions the last update listed. One open now may be on its way out, and
    /// is watched.
    pub(crate) fn resume(&mut self, now: Instant, unix_now: i64) {
        for session in restart::take(&self.app_state, unix_now) {
            if lock::is_owned(&folder(&self.app_state, &session)) {
                self.awaited.push((session, now + CLOSE_LIMIT, true));
            } else {
                self.start_one(&session, true);
            }
        }
    }

    /// Call it off for `why`, waiting first for sessions that are ending.
    fn fail<C: Told>(&mut self, editors: &mut Editors<C>, why: Reason) {
        match self.running.as_mut().map(|running| &mut running.phase) {
            Some(Phase::Closing(closing)) => {
                closing.failed.get_or_insert(why);
            }
            Some(_) => self.call_off(editors, Some(why), false),
            None => {}
        }
    }

    /// End an update before anything was closed. With no `why`, or one the reader chose
    /// there, the version is offered again.
    fn call_off<C: Told>(
        &mut self,
        editors: &mut Editors<C>,
        why: Option<Reason>,
        chosen_there: bool,
    ) {
        let Some(running) = self.running.take() else {
            return;
        };
        log::info!(target: LOG_TARGET, "updates: called off: {why:?}");
        let asked = matches!(running.phase, Phase::Asking(_));
        drop(running.update);
        self.sweep();
        // The one clicked in is told in any case: an offer alone does not say that its
        // update is over.
        if asked {
            go_on(editors);
        } else {
            editors.tell(running.clicked, &Tell::GoOn);
        }
        let notice = match why {
            Some(why) if !chosen_there => Notice::NotUpdated {
                version: Some(running.version),
                why,
            },
            _ => offered(running.version, running.size),
        };
        editors.tell(running.clicked, &Tell::Notice(notice));
    }

    fn already_installed<C: Told>(&mut self, editors: &mut Editors<C>, installed: &str) {
        let Some(running) = self.running.take() else {
            return;
        };
        if matches!(running.phase, Phase::Asking(_)) {
            go_on(editors);
        }
        let version = parsed(installed).unwrap_or(running.version);
        drop(running.update);
        self.sweep();
        editors.tell(running.clicked, &Tell::Notice(Notice::Installed(version)));
    }

    /// Remove what the update left on disk, trying again for a while.
    fn sweep(&mut self) {
        let host = self.host;
        let removing = std::thread::Builder::new()
            .name("sweep".into())
            .spawn(move || {
                let mut retries = REMOVAL_RETRIES.into_iter();
                while !updater::sweep(host) {
                    let Some(wait) = retries.next() else {
                        log::info!(target: LOG_TARGET, "updates: the download is left");
                        return;
                    };
                    std::thread::sleep(wait);
                }
            });
        match removing {
            Ok(removing) => self.sweeping = Some(removing),
            Err(e) => log::warn!(target: LOG_TARGET, "updates: cannot remove the download: {e}"),
        }
    }
}

fn go_on<C: Told>(editors: &mut Editors<C>) {
    for id in editors.ids() {
        if editors.is_session(id) {
            editors.tell(id, &Tell::GoOn);
        }
    }
}

/// The notice the reader clicked in, put back.
fn offered(version: Version, size: u64) -> Notice {
    Notice::Updatable { version, size }
}

fn parsed(text: &str) -> Option<Version> {
    let mut numbers = text.split('.').map(|number| number.parse().ok());
    Some(Version {
        major: numbers.next()??,
        minor: numbers.next()??,
        patch: numbers.next()??,
    })
}

fn reason(why: NotUpdated) -> Reason {
    match why {
        NotUpdated::WentWrong => Reason::WentWrong,
        NotUpdated::NoInstaller => Reason::NoInstaller,
        NotUpdated::NotSaved => Reason::NotSaved,
        NotUpdated::NotRead => Reason::NotRead,
        NotUpdated::NotWhatWasSigned => Reason::NotWhatWasSigned,
        NotUpdated::DownloadError(code) => Reason::DownloadError(code),
        NotUpdated::DownloadUnreachable => Reason::DownloadUnreachable,
        NotUpdated::DownloadCertificate => Reason::DownloadCertificate,
        NotUpdated::ConnectionLost => Reason::ConnectionLost,
        NotUpdated::CutShort => Reason::CutShort,
        NotUpdated::Cancelled => Reason::Cancelled,
        NotUpdated::Installer(failure) => match failure {
            Failure::AnotherUpdate => Reason::AnotherUpdate,
            Failure::InUse => Reason::InUse,
            Failure::Approval => Reason::Approval,
            Failure::Runtime => Reason::Runtime,
            Failure::Failed => Reason::InstallerFailed,
        },
    }
}

#[cfg(test)]
mod tests;

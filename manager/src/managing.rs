//! Adding, renaming, deleting and closing sessions for the reader of the Manager's window
//! (TDD 33.11, 33.11a, 33.11b), one at a time.
//!
//! | | A closed session | An open one |
//! |---|---|---|
//! | Rename | `sessions::alter`, under its lock | its editor is told to, by a moment that the editor checks |
//! | Delete | `sessions::alter`, under its lock | its editor asks what Quit asks, closes, and lets go of the lock first |
//! | Close | nothing to do | as a delete, without the delete: its windows are remembered, as at Quit |
//!
//! **Whether a session is open is what its lock says**, never a connection: one that is open
//! and not connected cannot be asked, and is left alone. Nothing of a session is touched
//! without its lock, so one opened at the last moment stays as it is.
//!
//! **What came of a rename is read from the disk.** The editor that did it is a new
//! connection by then, and one that was killed halfway has said nothing.
//!
//! Nothing here waits: the disk is worked on by a thread of its own, and [`Managing::tick`]
//! looks whether an editor's time is up. Closing goes by the messages of an update
//! (`updating.rs`), so an update and a change here are never under way together.
//!
//! **Windows: a Manager that runs as administrator changes no session** (TDD 33.36). It would
//! work with those rights in a folder that every program of the user's can change, and an
//! editor it started would have them too. Where every program of the user's has them (User
//! Account Control is off) it does. It closes one all the same: the editor does that, and the
//! Manager writes nothing.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sessions::alter::{self, Unaltered};
use sessions::messages::{Moment, NotRenamed, Say, Tell, Who};
use sessions::{lock, store, SessionName};

use crate::editors::{Editors, Told};
use crate::resident::LOG_TARGET;
use crate::restart::Session;

/// How long an editor, once asked, has to say that it is putting its questions.
const ACKNOWLEDGE_LIMIT: Duration = Duration::from_secs(10);

/// How long after that it is taken to be asking its reader something: one with nothing to
/// ask is ready at once.
const QUESTION_AFTER: Duration = Duration::from_millis(400);

/// How long a session has to end once told to close.
const CLOSE_LIMIT: Duration = Duration::from_secs(30);

/// How long an editor has to begin renaming itself. It checks this too.
const RENAME_LIMIT: Duration = Duration::from_secs(15);

/// What it is waited for beyond that, to have done it.
const RENAME_GRACE: Duration = Duration::from_secs(5);

/// What the reader asked for in the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Add(SessionName),
    Rename {
        from: SessionName,
        to: SessionName,
    },
    /// `unsaved` is how many documents' unsaved work the reader was told goes with it.
    Delete {
        name: SessionName,
        unsaved: usize,
    },
    /// Quit the session, the everyday one being `None`.
    Close(Session),
}

/// What came of a change, in the words the window shows.
#[derive(Debug)]
pub(crate) struct Outcome {
    pub(crate) change: Change,
    pub(crate) failed: Option<Why>,
    /// Nothing was to be done, which is not worth saying: a session closed already.
    pub(crate) quietly: bool,
}

/// Why a change was not made.
#[derive(Debug)]
pub(crate) enum Why {
    /// One at a time.
    AnotherChange,
    AnUpdate,
    /// This Manager runs as administrator.
    Elevated,
    /// It is open, and its editor is not connected.
    CannotBeAsked,
    /// The same, of a session to be closed.
    CannotBeAskedToClose,
    /// It is open, and its reader chose not to close it.
    Kept,
    NoAnswer,
    DidNotClose,
    /// Its editor ended without a word.
    Crashed,
    /// The reader stopped waiting.
    Stopped,
    /// Its editor was doing something else.
    Busy,
    WentWrong,
    Disk(Unaltered),
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.quietly {
            return Ok(());
        }
        let Some(why) = &self.failed else {
            return match &self.change {
                Change::Add(name) => write!(f, "“{}” was added.", name.shown()),
                Change::Rename { from, to } => {
                    write!(f, "“{}” is now called “{}”.", from.shown(), to.shown())
                }
                Change::Delete { name, .. } => write!(f, "“{}” was deleted.", name.shown()),
                Change::Close(session) => write!(f, "“{}” was closed.", called(session)),
            };
        };
        let (name, done) = match &self.change {
            Change::Add(name) => (name.shown(), "added"),
            Change::Rename { from, .. } => (from.shown(), "renamed"),
            Change::Delete { name, .. } => (name.shown(), "deleted"),
            Change::Close(session) => (called(session), "closed"),
        };
        write!(f, "“{name}” was not {done}: {why}.")
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words = match self {
            Self::AnotherChange => "another session is being changed",
            Self::AnUpdate => "an update is under way. Try again once it is over",
            Self::Elevated => "Scribobulate runs as administrator",
            Self::CannotBeAsked => "it is open and cannot be asked. Close it first",
            Self::CannotBeAskedToClose => {
                "it cannot be asked from here. Quit it from one of its own windows"
            }
            Self::Kept => "closing it was cancelled, so it is still open",
            Self::NoAnswer => "it is open and did not answer",
            Self::DidNotClose => "it did not close in time",
            Self::Crashed => "it ended without closing properly",
            Self::Stopped => "it is still open",
            Self::Busy => "it is busy. Try again in a moment",
            Self::WentWrong => "something went wrong. Its log says more",
            Self::Disk(Unaltered::NameTaken) => "a session has the new name already",
            Self::Disk(Unaltered::Open) => "it was opened meanwhile",
            Self::Disk(Unaltered::Gone) => "it is no longer there",
            Self::Disk(Unaltered::Linked) => "its folder is a link to another place",
            Self::Disk(Unaltered::Shared) => {
                "a separate copy of Scribobulate works in it. Close that copy first"
            }
            Self::Disk(Unaltered::Unsaved(1)) => {
                "it is closed now, with unsaved work in one document. Delete it again to delete \
                 that too"
            }
            Self::Disk(Unaltered::Unsaved(count)) => {
                return write!(
                    f,
                    "it is closed now, with unsaved work in {count} documents. Delete it again \
                     to delete that too"
                )
            }
            Self::Disk(Unaltered::Failed(e)) => return write!(f, "{e}"),
        };
        f.write_str(words)
    }
}

impl From<NotRenamed> for Why {
    fn from(why: NotRenamed) -> Self {
        match why {
            NotRenamed::NameTaken => Self::Disk(Unaltered::NameTaken),
            NotRenamed::Busy => Self::Busy,
            NotRenamed::Late => Self::NoAnswer,
            NotRenamed::WentWrong => Self::WentWrong,
        }
    }
}

/// Where the change under way is.
enum Step {
    /// A thread works on the disk.
    OnDisk,
    /// The editor is told to rename itself, and waited for until then.
    Renaming { id: u64, until: Instant },
    /// The editor asks its reader; `due` until it has said that it does. From `question` on
    /// its reader has something to answer, until the window has brought that forward.
    Asking {
        id: u64,
        due: Option<Instant>,
        question: Option<Instant>,
    },
    /// It is ready and told to close, and has until then.
    Closing { id: u64, until: Instant },
}

struct UnderWay {
    change: Change,
    step: Step,
    /// The editor has said that it ends of its own accord.
    is_quitting: bool,
}

/// Runs a [`Change`] on the disk and says what came of it, not on this thread.
pub(crate) type OnDisk = Box<dyn Fn(Change)>;

pub(crate) struct Managing {
    app_state: PathBuf,
    on_disk: OnDisk,
    under_way: Option<UnderWay>,
}

/// Make `change` in the sessions under `app_state`, none of which is open.
pub(crate) fn carry_out(app_state: &Path, change: &Change) -> Result<(), Unaltered> {
    match change {
        Change::Add(name) => alter::create(app_state, name),
        Change::Rename { from, to } => alter::rename(app_state, from, to),
        Change::Delete { name, unsaved } => alter::delete(app_state, name, *unsaved),
        // A session that is closed is closed already.
        Change::Close(_) => Ok(()),
    }
}

impl Managing {
    pub(crate) fn new(app_state: &Path, on_disk: OnDisk) -> Self {
        Self {
            app_state: app_state.to_owned(),
            on_disk,
            under_way: None,
        }
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.under_way.is_some()
    }

    /// What the window shows while a change waits for somebody, and `None` while it does not.
    pub(crate) fn waits_for(&self) -> Option<String> {
        let under_way = self.under_way.as_ref()?;
        match (&under_way.step, &under_way.change) {
            (Step::Asking { .. } | Step::Closing { .. }, Change::Delete { name, .. }) => {
                Some(format!("Waiting for “{}” to close…", name.shown()))
            }
            (Step::Asking { .. } | Step::Closing { .. }, Change::Close(session)) => {
                Some(format!("Waiting for “{}” to close…", called(session)))
            }
            (Step::Renaming { .. }, Change::Rename { from, .. }) => {
                Some(format!("Renaming “{}”…", from.shown()))
            }
            _ => None,
        }
    }

    /// The session whose question its reader is to be shown, once for each time it asks: it
    /// may be behind every other window, and the change waits for its answer.
    pub(crate) fn asks(&mut self, now: Instant) -> Option<Session> {
        let under_way = self.under_way.as_mut()?;
        let Step::Asking { question, .. } = &mut under_way.step else {
            return None;
        };
        let session = match &under_way.change {
            Change::Delete { name, .. } => Some(name.clone()),
            Change::Close(session) => session.clone(),
            Change::Add(_) | Change::Rename { .. } => return None,
        };
        question.take_if(|at| now >= *at)?;
        Some(session)
    }

    /// Whether what is waited for can be given up: a session that has not agreed to close.
    pub(crate) fn can_stop(&self) -> bool {
        let step = self.under_way.as_ref().map(|under_way| &under_way.step);
        matches!(step, Some(Step::Asking { .. }))
    }

    /// The reader asks for `change`. What came of it, where that is known at once.
    pub(crate) fn begin<C: Told>(
        &mut self,
        editors: &mut Editors<C>,
        change: Change,
        is_updating: bool,
        now: Instant,
    ) -> Option<Outcome> {
        let is_added = matches!(change, Change::Add(_));
        let is_closed = matches!(change, Change::Close(_));
        // Closing is the editor's, which writes what it writes with its own rights.
        let refused = if !editors.may_change_sessions() && !is_closed {
            Some(Why::Elevated)
        } else if self.is_busy() {
            Some(Why::AnotherChange)
        } else if is_updating && !is_added {
            Some(Why::AnUpdate)
        } else {
            None
        };
        if refused.is_some() {
            return over(change, refused);
        }
        if let Change::Close(session) = &change {
            return self.begin_closing(editors, change.clone(), session.clone(), now);
        }
        let (name, to) = match &change {
            Change::Add(name) => (name, None),
            Change::Rename { from, to } => (from, Some(to)),
            Change::Delete { name, .. } => (name, None),
            Change::Close(_) => unreachable!("closed above"),
        };
        if is_added || !self.is_open(name) {
            self.on_disk(change);
            return None;
        }
        let Some(id) = editors.of_the_session(name) else {
            return over(change, Some(Why::CannotBeAsked));
        };
        let step = match to {
            Some(to) => {
                let before = Moment::now().plus(RENAME_LIMIT);
                let to = to.clone();
                editors.tell(id, &Tell::Rename { before, to });
                Step::Renaming {
                    id,
                    until: now + RENAME_LIMIT + RENAME_GRACE,
                }
            }
            None => {
                // Found out only afterwards, it would have been closed for nothing. The rest
                // that stands in a delete's way is the editor's to know (`Say::Shared`).
                if self.is_lent(name) {
                    return over(change, Some(Why::Disk(Unaltered::Shared)));
                }
                editors.tell(id, &Tell::AskToDelete);
                Step::Asking {
                    id,
                    due: Some(now + ACKNOWLEDGE_LIMIT),
                    question: None,
                }
            }
        };
        self.under_way = Some(UnderWay {
            change,
            step,
            is_quitting: editors.is_quitting(id),
        });
        None
    }

    /// Ask the session to close as its Quit would. One that is closed already is so quietly,
    /// and a separate copy working in it is no matter: it is closed, not deleted.
    fn begin_closing<C: Told>(
        &mut self,
        editors: &mut Editors<C>,
        change: Change,
        session: Session,
        now: Instant,
    ) -> Option<Outcome> {
        if !self.is_session_open(&session) {
            return quietly(change);
        }
        let Some(id) = editors.of(&session) else {
            return over(change, Some(Why::CannotBeAskedToClose));
        };
        editors.tell(id, &Tell::AskUnsaved);
        self.under_way = Some(UnderWay {
            change,
            step: Step::Asking {
                id,
                due: Some(now + ACKNOWLEDGE_LIMIT),
                question: None,
            },
            is_quitting: editors.is_quitting(id),
        });
        None
    }

    fn on_disk(&mut self, change: Change) {
        self.under_way = Some(UnderWay {
            change: change.clone(),
            step: Step::OnDisk,
            is_quitting: false,
        });
        (self.on_disk)(change);
    }

    fn is_open(&self, name: &SessionName) -> bool {
        lock::is_owned(&store::folder(&self.app_state, name))
    }

    /// The everyday session's lock is in the state folder itself.
    fn is_session_open(&self, session: &Session) -> bool {
        match session {
            Some(name) => self.is_open(name),
            None => lock::is_owned(&self.app_state),
        }
    }

    fn is_lent(&self, name: &SessionName) -> bool {
        // Where that cannot be told, the delete itself says why it cannot be.
        lock::is_lent(&store::folder(&self.app_state, name)).unwrap_or(false)
    }

    /// The thread that worked on the disk is done.
    pub(crate) fn done(&mut self, result: Result<(), Unaltered>) -> Option<Outcome> {
        let under_way = self.under_way.take()?;
        over(under_way.change, result.err().map(Why::Disk))
    }

    /// What the editor `id` said, where it is the one a change waits for.
    pub(crate) fn said<C: Told>(
        &mut self,
        editors: &mut Editors<C>,
        id: u64,
        said: &Say,
        now: Instant,
    ) -> Option<Outcome> {
        let under_way = self.under_way.as_mut()?;
        let is_asked = match &under_way.step {
            Step::OnDisk => false,
            Step::Renaming { id: asked, .. }
            | Step::Asking { id: asked, .. }
            | Step::Closing { id: asked, .. } => *asked == id,
        };
        if !is_asked {
            return None;
        }
        match (said, &mut under_way.step) {
            (Say::Quitting, _) => under_way.is_quitting = true,
            // Of this request or of one given up before it. This one's own end is `until`.
            (Say::NotRenamed(NotRenamed::Late), Step::Renaming { .. }) => {}
            (Say::NotRenamed(why), Step::Renaming { .. }) => {
                return self.fail(editors, Why::from(*why));
            }
            // Also from one that was ready: its reader's quit asks again.
            (Say::Asking, Step::Asking { due, question, .. }) => {
                *due = None;
                *question = Some(now + QUESTION_AFTER);
            }
            (Say::Ready, step @ Step::Asking { .. }) => {
                *step = Step::Closing {
                    id,
                    until: now + CLOSE_LIMIT,
                };
                editors.tell(id, &Tell::Close);
            }
            (Say::Shared, Step::Asking { .. }) => {
                return self.fail(editors, Why::Disk(Unaltered::Shared));
            }
            (Say::NotClosing, Step::Asking { .. } | Step::Closing { .. }) => {
                return self.fail(editors, Why::Kept);
            }
            _ => {}
        }
        None
    }

    /// The reader stops waiting for a session that has not agreed to close.
    pub(crate) fn stop<C: Told>(&mut self, editors: &mut Editors<C>) -> Option<Outcome> {
        if !self.can_stop() {
            return None;
        }
        self.fail(editors, Why::Stopped)
    }

    /// Look how far an editor is.
    pub(crate) fn tick<C: Told>(
        &mut self,
        editors: &mut Editors<C>,
        now: Instant,
    ) -> Option<Outcome> {
        let under_way = self.under_way.as_ref()?;
        let is_quitting = under_way.is_quitting;
        match (&under_way.step, &under_way.change) {
            (Step::Renaming { id, until }, Change::Rename { from, to }) => {
                if editors.is_connected(*id) && now < *until {
                    return None;
                }
                if is_renamed(&self.app_state, from, to) {
                    let under_way = self.under_way.take()?;
                    return over(under_way.change, None);
                }
                let why = if now >= *until {
                    Why::NoAnswer
                } else {
                    Why::Crashed
                };
                self.fail(editors, why)
            }
            (Step::Asking { id, due, .. }, Change::Delete { .. } | Change::Close(_)) => {
                if editors.is_connected(*id) {
                    let is_late = due.is_some_and(|due| now >= due);
                    return is_late.then(|| self.fail(editors, Why::NoAnswer)).flatten();
                }
                // One that crashed has asked nobody anything.
                if !is_quitting {
                    return self.fail(editors, Why::Crashed);
                }
                // Its reader quit it, which asked the same. The lock follows in a moment.
                if self.is_closing_open() {
                    let (id, until) = (*id, now + CLOSE_LIMIT);
                    if let Some(under_way) = &mut self.under_way {
                        under_way.step = Step::Closing { id, until };
                    }
                    return None;
                }
                self.closed()
            }
            (Step::Closing { until, .. }, Change::Delete { .. } | Change::Close(_)) => {
                if !self.is_closing_open() {
                    return self.closed();
                }
                (now >= *until)
                    .then(|| self.fail(editors, Why::DidNotClose))
                    .flatten()
            }
            _ => None,
        }
    }

    /// Whether the session being closed, to be deleted or not, still holds its lock.
    fn is_closing_open(&self) -> bool {
        match self.under_way.as_ref().map(|under_way| &under_way.change) {
            Some(Change::Delete { name, .. }) => self.is_open(name),
            Some(Change::Close(session)) => self.is_session_open(session),
            _ => false,
        }
    }

    /// The session has let go of its lock: deleted now, or simply closed.
    fn closed(&mut self) -> Option<Outcome> {
        let under_way = self.under_way.take()?;
        if matches!(under_way.change, Change::Close(_)) {
            return over(under_way.change, None);
        }
        self.on_disk(under_way.change);
        None
    }

    fn fail<C: Told>(&mut self, editors: &mut Editors<C>, why: Why) -> Option<Outcome> {
        let under_way = self.under_way.take()?;
        if let Step::Asking { id, .. } | Step::Closing { id, .. } = under_way.step {
            // What its reader discarded is unsaved work again, and it takes no `close`.
            editors.tell(id, &Tell::GoOn);
        }
        over(under_way.change, Some(why))
    }
}

fn over(change: Change, failed: Option<Why>) -> Option<Outcome> {
    log_and_give(Outcome {
        change,
        failed,
        quietly: false,
    })
}

/// Done, with nothing to have done or to say.
fn quietly(change: Change) -> Option<Outcome> {
    log_and_give(Outcome {
        change,
        failed: None,
        quietly: true,
    })
}

fn log_and_give(outcome: Outcome) -> Option<Outcome> {
    // By the sessions' keys, as all of this log.
    let (what, key) = match &outcome.change {
        Change::Add(name) => ("add", name.key()),
        Change::Rename { from, .. } => ("rename", from.key()),
        Change::Delete { name, .. } => ("delete", name.key()),
        Change::Close(Some(name)) => ("close", name.key()),
        Change::Close(None) => ("close", "(everyday)"),
    };
    match &outcome.failed {
        None => log::info!(target: LOG_TARGET, "session {key}: {what}: done"),
        Some(why) => log::info!(target: LOG_TARGET, "session {key}: {what}: not done: {why}"),
    }
    Some(outcome)
}

/// Whether the disk has the session `from` as `to` and no longer as itself. The name as typed
/// is written after a session has moved, so it tells only where nothing moves.
fn is_renamed(app_state: &Path, from: &SessionName, to: &SessionName) -> bool {
    if from.key() != to.key() {
        return store::exists(app_state, to) && !store::exists(app_state, from);
    }
    store::list(app_state).is_ok_and(|all| all.iter().any(|one| one.name.shown() == to.shown()))
}

/// Whether `who` is the session `name`.
pub(crate) fn is(who: &Who, name: &SessionName) -> bool {
    matches!(who, Who::Named(other) if other.key() == name.key())
}

/// Whether `who` is `session`, the everyday one being `None`.
pub(crate) fn is_the(who: &Who, session: &Session) -> bool {
    match session {
        Some(name) => is(who, name),
        None => matches!(who, Who::Everyday),
    }
}

/// What a session is called in the window's words.
fn called(session: &Session) -> &str {
    crate::window::called(session)
}

#[cfg(test)]
mod tests;

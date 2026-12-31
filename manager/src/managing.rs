//! Adding, renaming and deleting sessions for the reader of the Manager's window (TDD 33.11,
//! 33.11a), one at a time.
//!
//! | | A closed session | An open one |
//! |---|---|---|
//! | Rename | `sessions::alter`, under its lock | its editor is told to, by a moment that the editor checks |
//! | Delete | `sessions::alter`, under its lock | its editor asks what Quit asks, closes, and lets go of the lock first |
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
//! editor it started would have them too.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sessions::alter::{self, Unaltered};
use sessions::messages::{Moment, NotRenamed, Say, Tell, Who};
use sessions::{lock, store, SessionName};

use crate::editors::{Editors, Told};
use crate::resident::LOG_TARGET;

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
}

/// What came of a change, in the words the window shows.
#[derive(Debug)]
pub(crate) struct Outcome {
    pub(crate) change: Change,
    pub(crate) failed: Option<Why>,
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
        let Some(why) = &self.failed else {
            return match &self.change {
                Change::Add(name) => write!(f, "“{}” was added.", name.shown()),
                Change::Rename { from, to } => {
                    write!(f, "“{}” is now called “{}”.", from.shown(), to.shown())
                }
                Change::Delete { name, .. } => write!(f, "“{}” was deleted.", name.shown()),
            };
        };
        let (name, done) = match &self.change {
            Change::Add(name) => (name, "added"),
            Change::Rename { from, .. } => (from, "renamed"),
            Change::Delete { name, .. } => (name, "deleted"),
        };
        write!(f, "“{}” was not {done}: {why}.", name.shown())
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words = match self {
            Self::AnotherChange => "another session is being changed",
            Self::AnUpdate => "an update is under way. Try again once it is over",
            Self::Elevated => "Scribobulate runs as administrator",
            Self::CannotBeAsked => "it is open and cannot be asked. Close it first",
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
            (Step::Renaming { .. }, Change::Rename { from, .. }) => {
                Some(format!("Renaming “{}”…", from.shown()))
            }
            _ => None,
        }
    }

    /// The session whose question its reader is to be shown, once for each time it asks: it
    /// may be behind every other window, and the change waits for its answer.
    pub(crate) fn asks(&mut self, now: Instant) -> Option<SessionName> {
        let under_way = self.under_way.as_mut()?;
        let (Step::Asking { question, .. }, Change::Delete { name, .. }) =
            (&mut under_way.step, &under_way.change)
        else {
            return None;
        };
        question.take_if(|at| now >= *at)?;
        Some(name.clone())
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
        let refused = if editors.runs_elevated() {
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
        let (name, to) = match &change {
            Change::Add(name) => (name, None),
            Change::Rename { from, to } => (from, Some(to)),
            Change::Delete { name, .. } => (name, None),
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
            (Step::Asking { id, due, .. }, Change::Delete { name, .. }) => {
                if editors.is_connected(*id) {
                    let is_late = due.is_some_and(|due| now >= due);
                    return is_late.then(|| self.fail(editors, Why::NoAnswer)).flatten();
                }
                // One that crashed has asked nobody anything.
                if !is_quitting {
                    return self.fail(editors, Why::Crashed);
                }
                // Its reader quit it, which asked the same. The lock follows in a moment.
                if self.is_open(name) {
                    let (id, until) = (*id, now + CLOSE_LIMIT);
                    if let Some(under_way) = &mut self.under_way {
                        under_way.step = Step::Closing { id, until };
                    }
                    return None;
                }
                self.delete_it()
            }
            (Step::Closing { until, .. }, Change::Delete { name, .. }) => {
                if !self.is_open(name) {
                    return self.delete_it();
                }
                (now >= *until)
                    .then(|| self.fail(editors, Why::DidNotClose))
                    .flatten()
            }
            _ => None,
        }
    }

    /// The session has let go of its lock.
    fn delete_it(&mut self) -> Option<Outcome> {
        let under_way = self.under_way.take()?;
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
    let outcome = Outcome { change, failed };
    // By the sessions' keys, as all of this log.
    let (what, key) = match &outcome.change {
        Change::Add(name) => ("add", name.key()),
        Change::Rename { from, .. } => ("rename", from.key()),
        Change::Delete { name, .. } => ("delete", name.key()),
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

#[cfg(test)]
mod tests;

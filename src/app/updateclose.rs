//! This editor's part in an update the session manager carries out (TDD 32.12–32.19): the
//! steps it shows where the reader clicked, the questions about unsaved documents, and the
//! quit that follows only when the Manager says to close.
//!
//! **Nothing closes on `ask-unsaved`.** The questions are a [`Departure`]'s, which holds
//! every Discard until `close` lets it be. They are all given back when the update ends any
//! other way: `go-on`, a Cancel, the reader's own quit, a Manager that is lost or cannot be
//! told, the system closing the application.
//!
//! **A session that has said `ready` is frozen** ([`Freeze`]) until the update is over.
//! **On `close` nothing is asked**: what was discarded is gone, and anything unsaved that has
//! come up since is kept in its recovery copy, as at a sign-out. A copy that cannot be
//! written is answered with `not-closing`.

use super::managerlink;
use super::updatenotice::{reason_text, Notice, Step};
use crate::window::{Departed, Departure, Freeze};
use gtk::glib;
use gtk::prelude::*;
use gtk::Application;
use sessions::messages::{self, Reason, Say};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use updater::Version;

/// How often the questions are asked how far they are.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// The timer that looks after one departure. It goes with it.
struct Poll(Option<glib::SourceId>);

impl Drop for Poll {
    fn drop(&mut self) {
        if let Some(timer) = self.0.take() {
            timer.remove();
        }
    }
}

struct Asked {
    departure: Departure,
    /// Held from the moment `ready` is said.
    frozen: Option<Freeze>,
    poll: Poll,
}

/// This session's part in an update. Each event below is one `match` on it.
///
/// **A match takes the part out of its place**, leaving [`Idle`](Part::Idle): calling a
/// question off comes back into [`quit_called_off`], which is to find nothing to answer for.
enum Part {
    Idle,
    /// The questions are up, or are answered and `ready` said.
    Asked(Asked),
    /// `close` has been read. The end comes with the next poll.
    Closing(Asked),
    /// The reader's quit has taken the answers back, and is still asking.
    Quitting(Poll),
    /// `cancel` or `not-closing` is said: until `go-on` this session agrees to nothing.
    Refused,
    /// The application is ending, for the update or for the system, and by no quit of its
    /// reader's. The update's end keeps what it asked.
    Ending(Option<Asked>),
}

thread_local! {
    /// The reader asked for the update here.
    static CLICKED: Cell<bool> = const { Cell::new(false) };
    /// The step the Manager last told of.
    static UNDER: Cell<Option<(Version, u64, Step)>> = const { Cell::new(None) };
    static PART: RefCell<Part> = const { RefCell::new(Part::Idle) };
}

fn take() -> Part {
    PART.replace(Part::Idle)
}

fn put(part: Part) {
    // Dropped once the new one is in its place.
    let before = PART.replace(part);
    drop(before);
}

/// Refused, where the Manager was told: its `go-on` ends that.
fn refused(is_told: bool) -> Part {
    if is_told {
        Part::Refused
    } else {
        Part::Idle
    }
}

/// An offer to update is up only once the last one is over, and a refusal with it.
fn end_refusal() {
    match take() {
        Part::Refused => {}
        part => put(part),
    }
}

/// The reader answered "Update and Restart", or "Update and Close".
pub(super) fn start(app: &Application, version: Version) {
    let Some(told_of) = super::update::said_version(version) else {
        return;
    };
    end_refusal();
    CLICKED.set(true);
    if !managerlink::say(&Say::Update(told_of)) {
        CLICKED.set(false);
        not_updated(app, Some(version));
    }
}

/// The reader cancelled: this session is as before at once, whether or not the Manager can
/// answer. It answers by offering the version again.
pub(super) fn cancel() {
    // A button left up from an update that has ended: no `go-on` would follow.
    if !is_underway() {
        return;
    }
    match take() {
        part @ (Part::Refused | Part::Ending(_)) => put(part),
        part => {
            let is_told = managerlink::say(&Say::Cancel);
            // A Manager that has begun to close the sessions no longer heeds a `cancel`.
            if matches!(part, Part::Closing(_)) {
                managerlink::say(&Say::NotClosing);
            }
            drop(part);
            put(refused(is_told));
        }
    }
    clear_shown();
}

/// Whether an update is asking this session about its unsaved documents, or has been
/// answered and is yet to close it.
pub(super) fn is_asking() -> bool {
    PART.with_borrow(|part| matches!(part, Part::Asked(_) | Part::Closing(_) | Part::Ending(_)))
}

/// Whether this session is shown an update under way.
pub(super) fn is_underway() -> bool {
    UNDER.get().is_some()
}

/// Whether an update has asked anything of this session, shown here or not.
pub(super) fn has_a_part() -> bool {
    is_underway() || PART.with_borrow(|part| !matches!(part, Part::Idle))
}

fn notice() -> Option<Notice> {
    UNDER.get().map(|(version, size, step)| Notice::Updating {
        version,
        size,
        step,
    })
}

/// Show where the update is in the window in front, for a reader who asked.
pub(super) fn show_again(app: &Application) {
    if let Some(notice) = notice() {
        super::update::say(app, notice);
    }
}

/// Put the step shown back up if the window that had it has closed.
pub(super) fn keep_shown(app: &Application) {
    let Some(notice) = notice() else { return };
    if !crate::window::refresh_update_notice(app, &notice) {
        super::update::say(app, notice);
    }
}

/// Whether what has arrived answers the click itself, as the news of a check does where the
/// Manager had not found the version clicked. It does until the first step is told.
pub(super) fn answered() -> bool {
    let is_answer = CLICKED.get() && !is_underway();
    if is_answer {
        CLICKED.set(false);
    }
    is_answer
}

/// The Manager tells of a step.
pub(super) fn step(app: &Application, version: messages::Version, size: u64, step: Step) {
    // Told before the refusal was read.
    if PART.with_borrow(|part| matches!(part, Part::Refused)) {
        return;
    }
    let Some(version) = super::update::theirs(version) else {
        return;
    };
    UNDER.set(Some((version, size, step)));
    keep_shown(app);
}

fn clear_shown() {
    CLICKED.set(false);
    UNDER.set(None);
}

/// The update is over, however it ended.
pub(super) fn over() {
    clear_shown();
    end_refusal();
}

/// Pass on the right to come to the front, for another session's question, for the
/// installer and for what it starts.
fn pass_front() {
    crate::handin::platform().pass_front();
}

fn departure(app: &Application) -> Asked {
    let timer = glib::timeout_add_local(
        POLL_INTERVAL,
        glib::clone!(
            #[weak]
            app,
            // Never `Break`: only what holds this source removes it, and removing one that
            // has ended panics.
            #[upgrade_or]
            glib::ControlFlow::Continue,
            move || {
                tick(&app);
                glib::ControlFlow::Continue
            }
        ),
    );
    Asked {
        departure: Departure::new(),
        frozen: None,
        poll: Poll(Some(timer)),
    }
}

/// Take down the questions and the freeze: what was discarded is unsaved work again. The
/// poll is what is left.
fn give_back(asked: Asked) -> Poll {
    let Asked {
        departure,
        frozen,
        poll,
    } = asked;
    drop(departure);
    drop(frozen);
    poll
}

/// `ask-to-delete`: as [`ask`], unless a separate copy works in this session: it could not be
/// deleted then, and would have been closed for nothing. Only an editor can tell that before
/// it is closed, since to anybody else its own unsaved work looks the same.
pub(super) fn ask_to_delete(app: &Application) {
    if crate::session::is_worked_in_elsewhere() {
        managerlink::say(&Say::Shared);
    } else {
        ask(app);
    }
}

/// `ask-unsaved`: put the questions, close nothing.
pub(super) fn ask(app: &Application) {
    match take() {
        // Said at once: the reader may take as long as they like after it.
        Part::Idle if managerlink::say(&Say::Asking) => {
            // New gives way: the two would take each other's answers.
            crate::app::give_up_new_session();
            put(Part::Asked(departure(app)));
            tick(app);
        }
        part => put(part),
    }
}

/// `close`: every session agreed.
///
/// The end comes with the next poll, not here: a `go-on` that is queued behind the `close`,
/// as after this process was held up, is read first and calls it off.
pub(super) fn close() {
    match take() {
        Part::Asked(asked) => {
            // From every session: the last to close hands on the front.
            pass_front();
            put(Part::Closing(asked));
        }
        // It crossed this session's refusal, or the reader's own quit is still asking.
        Part::Idle | Part::Quitting(_) | Part::Refused => {
            managerlink::say(&Say::NotClosing);
            put(Part::Refused);
        }
        part @ (Part::Closing(_) | Part::Ending(_)) => put(part),
    }
}

/// `go-on`: the update is called off. What the reader chose to discard is unsaved again.
pub(super) fn go_on() {
    match take() {
        // Read by an application that has already quit for the update: too late.
        part @ Part::Ending(_) => put(part),
        part => drop(part),
    }
}

/// The reader quits. What was given up for the update is unsaved work again first, so that
/// the quit asks about it: the update may never happen.
pub(crate) fn reader_quits() {
    match take() {
        Part::Asked(asked) => {
            put(Part::Quitting(give_back(asked)));
            // A `ready` is taken back, so that no session closes while this quit asks.
            managerlink::say(&Say::Asking);
        }
        Part::Closing(asked) => put(Part::Quitting(give_back(asked))),
        part => put(part),
    }
}

/// A question about an unsaved document was cancelled: a session whose quit it was goes on,
/// and no longer agrees to the update.
pub(crate) fn quit_called_off() {
    match take() {
        Part::Quitting(_) => {
            managerlink::say(&Say::NotClosing);
            put(Part::Refused);
        }
        part => put(part),
    }
}

/// End for the update, asking nothing: what is unsaved is written down, as at a sign-out.
fn end_for_the_update(app: &Application, asked: Asked) {
    if !crate::window::commit_unsaved_work(app) {
        drop(asked);
        managerlink::say(&Say::NotClosing);
        put(Part::Refused);
        return;
    }
    asked.departure.done();
    // Kept, and the session frozen, until the application has ended.
    put(Part::Ending(Some(asked)));
    crate::window::quit_now(app);
}

fn end_unless_called_off(app: &Application) {
    match take() {
        // The Manager went after its `close`: the word of it is on its way, and calls it off.
        Part::Closing(asked) if !managerlink::is_over() => end_for_the_update(app, asked),
        part => put(part),
    }
}

fn tick(app: &Application) {
    match take() {
        Part::Asked(asked) => ask_on(app, asked),
        // Not from here: the connection is read at a lower priority than this timer, so what
        // came behind the `close`, its own end too, may be waiting. An idle runs after it.
        Part::Closing(asked) => {
            put(Part::Closing(asked));
            glib::idle_add_local_once(glib::clone!(
                #[weak]
                app,
                move || end_unless_called_off(&app)
            ));
        }
        Part::Quitting(poll) => {
            // A window opened from outside while it asked outlives the quit (TDD 8.20),
            // which then ends without a word: called off all the same.
            let is_outlived = !crate::session::is_frozen()
                && app
                    .windows()
                    .iter()
                    .any(|w| w.is::<gtk::ApplicationWindow>());
            if is_outlived {
                managerlink::say(&Say::NotClosing);
                put(Part::Refused);
            } else {
                put(Part::Quitting(poll));
            }
        }
        part => put(part),
    }
}

fn ask_on(app: &Application, mut asked: Asked) {
    match asked.departure.poll(app) {
        Departed::CalledOff => {
            managerlink::say(&Say::NotClosing);
            put(Part::Refused);
            return;
        }
        Departed::Answered if asked.frozen.is_none() => {
            asked.frozen = Some(Freeze::default());
            // Before the next is asked, whose question is to come to the front. Only the
            // session in front can pass that on, which the last to be asked is.
            pass_front();
            // A Manager that cannot be told carries no update out: the discards go back.
            if !managerlink::say(&Say::Ready) {
                return;
            }
        }
        Departed::Asking | Departed::Answered => {}
    }
    let is_joined_by_a_window = asked.frozen.as_mut().is_some_and(|frozen| frozen.hold(app));
    put(Part::Asked(asked));
    // It comes up over the window that has Cancel: the notice goes with it.
    if is_joined_by_a_window {
        show_again(app);
    }
}

/// This session is ending for an update, which nothing takes back.
pub(super) fn is_ending() -> bool {
    PART.with_borrow(|part| matches!(part, Part::Ending(_)))
}

/// The Manager is gone: an update under way is off, unless this session is already ending
/// for it. Says whether the reader is owed word that it was not made.
pub(super) fn manager_gone() -> bool {
    if is_ending() {
        return false;
    }
    let was_updating = CLICKED.get() || is_underway();
    // Also from a quit that is still asking, which goes on asking, and from a refusal that
    // no `go-on` is to end now.
    go_on();
    over();
    was_updating
}

pub(super) fn not_updated(app: &Application, version: Option<Version>) {
    let why = reason_text(Reason::WentWrong);
    super::update::say(app, Notice::NotUpdated { version, why });
}

/// The application is being ended for the system, and so not for an update: no installer is
/// to start on a machine shutting down. What was discarded for it is unsaved work again,
/// before that is written down.
pub(crate) fn system_is_closing() {
    match take() {
        Part::Asked(asked) | Part::Closing(asked) => {
            drop(asked);
            managerlink::say(&Say::NotClosing);
            put(Part::Ending(None));
        }
        // The end already under way may be the update's own.
        part @ Part::Ending(_) => put(part),
        Part::Idle | Part::Quitting(_) | Part::Refused => put(Part::Ending(None)),
    }
}

/// The application has ended, having `failed` or not: what was asked for an update is not to
/// be taken back.
pub(crate) fn departed(failed: bool) {
    let asked = match take() {
        Part::Ending(asked) => asked,
        part => {
            // A reader's own quit is said, so that the session is not started again. A
            // failure is none.
            if !failed {
                managerlink::say(&Say::Quitting);
            }
            match part {
                Part::Asked(asked) | Part::Closing(asked) => Some(asked),
                _ => None,
            }
        }
    };
    if let Some(mut asked) = asked {
        asked.departure.done();
        if let Some(frozen) = asked.frozen.take() {
            frozen.abandon();
        }
    }
}

/// Forget how the last test's application ended.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn reset_for_test() {
    put(Part::Idle);
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests;

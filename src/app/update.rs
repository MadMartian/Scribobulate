//! Updates at the GTK edge: the two Help commands, what the session manager says shown as
//! notices, and the reader's answers passed back to it (TDD §32).
//!
//! **This process checks nothing.** The Manager keeps the answers, the schedule and the
//! one check of every session; `managerlink.rs` carries what is said both ways. Every
//! sentence and address is made here, from the closed vocabulary (`updatenotice.rs`).
//!
//! **A check the reader asked for is always answered** ([`PENDING`]): by the Manager, or
//! after [`ANSWER_LIMIT`] by saying that it did not answer. Silence never reads as having
//! the latest version. Which version that is, this copy judges against its own: the
//! Manager may be another.
//!
//! **While a failed update is being told**, news waits ([`BEHIND`]).
//!
//! **With the Manager gone, or not to be had, the editor goes on**, and what needs one is
//! off until Scribobulate is started again ([`without_a_manager`]).

use super::managerlink::{self, Heard};
use super::updateclose;
use super::updatenotice::{
    reason_text, Answer, Notice, Step, MANAGER_NOT_STARTED, MANAGER_STOPPED,
};
use crate::winstate::BusyNotice;
use gtk::gio::SimpleAction;
use gtk::glib;
use gtk::prelude::*;
use gtk::Application;
use sessions::messages::{self, Consent, FromManager, Say, Tell};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use updater::{Origin, Source, Version};

/// Help ▸ Check for Updates.
pub(super) const CHECK: &str = "check-for-updates";
/// Help ▸ Check for Updates Automatically.
pub(super) const AUTOMATIC: &str = "automatic-updates";

/// How long the Manager has to answer a check: twice what its fetch may take.
const ANSWER_LIMIT: Duration = Duration::from_secs(30);

thread_local! {
    /// The timer of the check the reader waits for.
    static PENDING: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    /// "Checking for updates…", while that check takes a while.
    static BUSY: RefCell<Option<BusyNotice>> = const { RefCell::new(None) };
    /// Whether windows exist to say things in ([`begin`]).
    static READY: Cell<bool> = const { Cell::new(false) };
    /// What the Manager said before that.
    static HELD: RefCell<Vec<Tell>> = const { RefCell::new(Vec::new()) };
    /// What waits until the notice of a failed update is gone.
    static BEHIND: RefCell<Behind> = RefCell::default();
    /// The version last found newer, until it is withdrawn or checks are turned off.
    static FOUND: Cell<Option<messages::Version>> = const { Cell::new(None) };
    /// Whether the standing answer has been told.
    static GREETED: Cell<bool> = const { Cell::new(false) };
    /// What waits for a Manager's first word, or for none ([`once_a_manager_serves`]).
    #[cfg(target_os = "macos")]
    static UNTIL_SERVED: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    /// Whether a Manager has said anything to this copy, or been given up.
    #[cfg(target_os = "macos")]
    static SERVED: Cell<bool> = const { Cell::new(false) };
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    static TEST_LIMIT: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// How a newer version can be installed from here, by the Manager's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Install {
    No,
    AndRestart,
    /// Nothing is started afterwards.
    AndClose,
}

/// State, not the messages that brought it: what has been shown or answered meanwhile is
/// struck off.
#[derive(Default)]
struct Behind {
    /// The first-time question.
    question: bool,
    /// The version there is news of, and how it can be installed from here.
    news: Option<(messages::Version, Install)>,
    /// Why a check nobody asked for failed.
    quiet: Option<messages::Reason>,
}

fn answer_limit() -> Duration {
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    if let Some(limit) = TEST_LIMIT.get() {
        return limit;
    }
    ANSWER_LIMIT
}

/// Register the two commands, and hear the Manager.
pub(super) fn add_actions(app: &Application) {
    let check = SimpleAction::new(CHECK, None);
    check.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| check_asked(&app)
    ));
    app.add_action(&check);

    add_automatic(app);

    // The notice of a failed update goes with its window too.
    app.connect_window_removed(|app, _| release_later(app));

    let weak = app.downgrade();
    managerlink::listen(move |what| {
        if let Some(app) = weak.upgrade() {
            hear(&app, what);
        }
    });
}

fn add_automatic(app: &Application) {
    // Unavailable until the Manager says what stands; until then, the choice on record.
    let on = recorded_choice().unwrap_or(false);
    let automatic = SimpleAction::new_stateful(AUTOMATIC, None, &on.to_variant());
    automatic.set_enabled(false);
    automatic.connect_change_state(glib::clone!(
        #[weak]
        app,
        move |_, value| {
            if let Some(on) = value.and_then(|v| v.get::<bool>()) {
                choose(&app, on);
            }
        }
    ));
    app.add_action(&automatic);
}

/// The reader's last known choice about automatic checks, read without a Manager.
fn recorded_choice() -> Option<bool> {
    let folder = sessions::statehome::app_state_directory()?;
    updater::recorded_choice(&folder.join(sessions::statehome::UPDATE_RECORD))
}

/// No Manager ever said what the reader chose: go on showing the choice on record. Where
/// there is none to show, the item loses its tick box, which would say that checks are off.
fn show_recorded_choice(app: &Application) {
    match recorded_choice() {
        Some(on) => {
            if let Some(action) = app.lookup_action(AUTOMATIC).and_downcast::<SimpleAction>() {
                action.set_state(&on.to_variant());
            }
        }
        None => app.add_action(&SimpleAction::new(AUTOMATIC, None)),
    }
}

/// What a launch does about updates, once it has a window to say anything in.
pub(super) fn begin(app: &Application) {
    log::info!("updates: this copy is {}", Origin::MARK);
    // What an update that was cut off left behind.
    remove_downloads();
    // Ahead of the question and of any news, which would take its place.
    super::updatefailed::tell(app);
    READY.set(true);
    for tell in HELD.take() {
        told(app, tell);
    }
}

/// How long after an attempt to remove what an update left the next one is made. Windows
/// removes no open file. What is left after the last is for the next start.
const REMOVAL_RETRIES: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
];

/// Remove what updates have left on disk, trying again for a while.
fn remove_downloads() {
    glib::MainContext::default().spawn_local(async {
        let mut retries = REMOVAL_RETRIES.into_iter();
        while !crate::docio::work_on_update(|| updater::sweep(crate::handin::updater())).await {
            let Some(wait) = retries.next() else {
                log::info!("updates: a download is left on disk");
                return;
            };
            glib::timeout_future(wait).await;
        }
    });
}

/// The menu item can be used where this build can believe an answer and the Manager can
/// hear the choice: an editor without one would lose it (TDD 32.9).
fn enable_automatic(app: &Application, on: bool) {
    if let Some(action) = app.lookup_action(AUTOMATIC).and_downcast::<SimpleAction>() {
        action.set_enabled(on && Source::current().is_some());
    }
}

/// Run `then` once a Manager has spoken to this copy or been given up, or now if it
/// depends on none. A connection alone proves nothing: it may be to one that is just ending.
#[cfg(target_os = "macos")]
pub(crate) fn once_a_manager_serves(then: impl FnOnce() + 'static) {
    if SERVED.get() || !managerlink::keeps_one() {
        then();
    } else {
        UNTIL_SERVED.set(Some(Box::new(then)));
    }
}

/// A Manager has spoken, understood or not, or none is to.
#[cfg(target_os = "macos")]
fn served() {
    SERVED.set(true);
    // Out of the cell first: what it does may come back here.
    let waiting = UNTIL_SERVED.take();
    if let Some(then) = waiting {
        then();
    }
}

/// The Manager is gone or never came, for the rest of this process's life: turn off what
/// needs one, the session commands among them, and withdraw what it would have to answer.
fn without_a_manager(app: &Application, had_one: bool) {
    log::warn!("updates are off until Scribobulate is started again");
    // First: what was discarded for an update is unsaved work again, and the thaw turns
    // back on what the freeze turned off.
    let was_updating = updateclose::manager_gone();
    if !GREETED.get() {
        show_recorded_choice(app);
    }
    for name in [CHECK, AUTOMATIC] {
        if let Some(action) = app.lookup_action(name).and_downcast::<SimpleAction>() {
            action.set_enabled(false);
        }
    }
    crate::app::sessionsmenu::apply(app);
    drop_news();
    drop_held_question();
    HELD.with_borrow_mut(|held| {
        use messages::Notice as Told;
        held.retain(|tell| {
            matches!(
                tell,
                Tell::Notice(Told::Installed(_) | Told::NotUpdated { .. })
            )
        });
    });
    crate::window::withdraw_update_notices(app, |notice| {
        matches!(
            notice,
            Notice::Question
                | Notice::Available { .. }
                | Notice::Updatable { .. }
                | Notice::UpdatableToClose { .. }
                | Notice::Updating { .. }
        )
    });
    if end_waiting() {
        unanswered(app, "the session manager is not running");
    }
    if was_updating {
        updateclose::not_updated(app, None);
    }
    // A version just installed has started: it is not to be taken back for want of one.
    // An ending editor's windows are about to go.
    if !updateclose::is_ending() {
        let line = if had_one {
            MANAGER_STOPPED
        } else {
            MANAGER_NOT_STARTED
        };
        crate::window::mention_in_every_window(app, line);
    }
    #[cfg(target_os = "macos")]
    served();
}

fn hear(app: &Application, what: Heard) {
    let from = match what {
        Heard::From(from) => from,
        Heard::Over { had_one } => {
            without_a_manager(app, had_one);
            return;
        }
    };
    #[cfg(target_os = "macos")]
    if matches!(from, FromManager::Told(_) | FromManager::Refused) {
        served();
    }
    match from {
        FromManager::Joined => {
            if !managerlink::keeps_one() {
                managerlink::say(&Say::Check);
                return;
            }
            enable_automatic(app, true);
            if is_waiting() {
                managerlink::say(&Say::Check);
            }
        }
        FromManager::Told(tell) => {
            if READY.get() {
                told(app, tell.clone());
            } else {
                HELD.with_borrow_mut(|held| held.push(tell.clone()));
            }
        }
        FromManager::Gone => {
            // A connection that keeps is made again; a separate copy's check is over.
            enable_automatic(app, false);
            if !managerlink::keeps_one() && end_waiting() {
                unanswered(app, "the session manager stopped");
            }
        }
        FromManager::Refused => {}
    }
}

/// Show what the Manager says, or act on it.
fn told(app: &Application, tell: Tell) {
    use messages::Notice as Told;
    match tell {
        Tell::Automatic(consent) => heed_consent(app, consent),
        Tell::Notice(Told::Question) => ask(app),
        Tell::Notice(Told::Available(version)) => {
            updateclose::answered();
            found(app, version, Install::No);
        }
        Tell::Notice(Told::Updatable { version, .. }) => {
            // News, or an offer put back after `go-on`.
            updateclose::answered();
            found(app, version, Install::AndRestart);
        }
        Tell::Notice(Told::UpdatableToClose { version, .. }) => {
            updateclose::answered();
            found(app, version, Install::AndClose);
        }
        Tell::Notice(Told::Downloading {
            version,
            received,
            size,
        }) => updateclose::step(app, version, size, Step::Downloading { received }),
        Tell::Notice(Told::Checking(version)) => {
            updateclose::step(app, version, 0, Step::Checking);
        }
        Tell::Notice(Told::Preparing(version)) => {
            updateclose::step(app, version, 0, Step::Preparing);
        }
        Tell::Notice(Told::Awaiting(version)) => {
            updateclose::step(app, version, 0, Step::Awaiting);
        }
        Tell::Notice(Told::AskingAll(version)) => {
            updateclose::step(app, version, 0, Step::Asking);
        }
        Tell::Notice(Told::Leaving(version)) => {
            updateclose::step(app, version, 0, Step::Leaving);
        }
        Tell::Notice(Told::LeavingToClose(version)) => {
            updateclose::step(app, version, 0, Step::LeavingToClose);
        }
        Tell::AskUnsaved => updateclose::ask(app),
        Tell::AskToDelete => updateclose::ask_to_delete(app),
        Tell::Close => updateclose::close(),
        Tell::GoOn => {
            updateclose::go_on();
            updateclose::over();
        }
        Tell::Notice(Told::Installed(version)) => {
            updateclose::over();
            end_waiting();
            if let Some(version) = theirs(version) {
                say(app, Notice::AlreadyInstalled { version });
            }
        }
        // The Manager's own version may be other than this copy's.
        Tell::Notice(Told::UpToDate(version)) if is_waiting() && is_newer(version) => {
            found(app, version, Install::No);
        }
        Tell::Notice(Told::NoneKnown(Some(version))) if is_waiting() && is_newer(version) => {
            found(app, version, Install::No);
        }
        Tell::Notice(Told::UpToDate(version)) => {
            if is_owed_an_answer() {
                nothing_newer(app, version);
            }
        }
        Tell::Notice(Told::NoneKnown(_)) => {
            if is_owed_an_answer() {
                none_newer(app);
            }
        }
        Tell::Notice(Told::CheckFailed(why)) => {
            log::warn!("updates: check failed: {why:?}");
            if is_owed_an_answer() {
                let why = reason_text(why);
                check_failed(app, why.clone(), Notice::Failed { why });
            }
        }
        Tell::Notice(Told::NotUpdated { version, why }) => {
            updateclose::over();
            let version = version.and_then(theirs);
            let why = reason_text(why);
            say(app, Notice::NotUpdated { version, why });
        }
        Tell::CheckFailedQuietly(why) => {
            let window = super::setup::front_window(app);
            if is_telling_of_failure(app) {
                BEHIND.with_borrow_mut(|behind| behind.quiet = Some(why));
            } else if let Some(window) = window.filter(|_| is_automatic(app)) {
                crate::window::mention_failed_check(&window, reason_text(why));
            }
        }
        Tell::Window(is_shown) => super::sessionsmanage::window_answered(app, is_shown),
        Tell::Rename { before, to } => super::sessionsmanage::rename(app, before, to),
        Tell::Withdraw(version) => {
            if FOUND.get() == Some(version) {
                drop_news();
            }
            let version = theirs(version);
            crate::window::withdraw_update_notices(app, |notice| {
                news_of(notice).is_some() && news_of(notice) == version
            });
        }
    }
}

/// Whether `version` is later than this copy.
fn is_newer(version: messages::Version) -> bool {
    theirs(version) > updater::running_version().parse().ok()
}

fn is_telling_of_failure(app: &Application) -> bool {
    notices(app).any(|notice| matches!(notice, Notice::NotUpdated { .. }))
}

/// The notices up in any window.
fn notices(app: &Application) -> impl Iterator<Item = Notice> {
    app.windows()
        .into_iter()
        .filter_map(|window| crate::winstate::chrome(window.downcast_ref()?))
        .filter_map(|chrome| chrome.update_toast.notice())
}

/// Once the main loop is idle, so that what takes a notice's place is up by then. One
/// notice at a time: the next is released when that one goes.
fn release_later(app: &Application) {
    let weak = app.downgrade();
    glib::idle_add_local_once(move || {
        let Some(app) = weak.upgrade() else { return };
        if super::setup::front_window(&app).is_none() {
            return;
        }
        // The step of an update goes with its reader to the next window.
        updateclose::keep_shown(&app);
        if notices(&app).next().is_some() {
            return;
        }
        if let Some(why) = BEHIND.with_borrow_mut(|behind| behind.quiet.take()) {
            told(&app, Tell::CheckFailedQuietly(why));
        }
        if BEHIND.with_borrow_mut(|behind| std::mem::take(&mut behind.question)) {
            ask(&app);
        } else if let Some((version, install)) = BEHIND.with_borrow_mut(|behind| behind.news.take())
        {
            found(&app, version, install);
        }
    });
}

/// The version found is news no longer.
fn drop_news() {
    FOUND.set(None);
    BEHIND.with_borrow_mut(|behind| behind.news = None);
}

/// `version` as the rest of the application knows one.
pub(super) fn theirs(version: messages::Version) -> Option<Version> {
    version.to_string().parse().ok()
}

/// The version `notice` offers, if it offers one.
fn news_of(notice: &Notice) -> Option<Version> {
    match notice {
        Notice::Available { version, .. } | Notice::AlreadyInstalled { version } => Some(*version),
        Notice::Updatable { version } | Notice::UpdatableToClose { version } => Some(*version),
        _ => None,
    }
}

/// The standing answer, at joining and whenever a session changes it: the menu follows it,
/// and a question put here has been answered.
fn heed_consent(app: &Application, consent: Consent) {
    let changed = GREETED.replace(true);
    let on = consent == Consent::On;
    if let Some(action) = app.lookup_action(AUTOMATIC).and_downcast::<SimpleAction>() {
        action.set_state(&on.to_variant());
    }
    // Nothing unasked is to show now.
    if consent == Consent::Off {
        drop_news();
        BEHIND.with_borrow_mut(|behind| behind.quiet = None);
    }
    // An off at joining may be no more than the question having been seen.
    if on || (changed && consent == Consent::Off) {
        drop_held_question();
        crate::window::withdraw_update_notices(app, |n| matches!(n, Notice::Question));
    }
}

fn drop_held_question() {
    BEHIND.with_borrow_mut(|behind| behind.question = false);
}

/// Put the first-time question. Its being on screen is what counts as having asked: one
/// still waiting for the corner when the application closes is put at another launch.
fn ask(app: &Application) {
    // Neither a failure nor an update under way is to be replaced.
    if is_telling_of_failure(app) || updateclose::is_underway() {
        BEHIND.with_borrow_mut(|behind| behind.question = true);
        return;
    }
    let Some(window) = super::setup::front_window(app) else {
        return;
    };
    show(app, &window, Notice::Question);
    if let Some(chrome) = crate::winstate::chrome(&window) {
        chrome
            .update_toast
            .when_seen(|| tell_manager(Say::QuestionSeen));
    }
}

/// A newer version is out: say so, unless it is on disk already, which the platform knows,
/// off the main thread because it looks there. `install` is the Manager's word on whether
/// this installation can be replaced by it.
fn found(app: &Application, told_of: messages::Version, install: Install) {
    let was_asked = end_waiting();
    let Some(version) = theirs(told_of) else {
        return;
    };
    // A Manager older than this copy may announce what this copy is, or is past.
    if !is_newer(told_of) {
        if was_asked {
            nothing_newer(app, told_of);
        }
        return;
    }
    // There is news enough, and the notice about it is not to be replaced.
    if updateclose::is_underway() {
        return;
    }
    FOUND.set(Some(told_of));
    let platform = crate::handin::platform();
    let weak = app.downgrade();
    glib::MainContext::default().spawn_local(async move {
        let installed =
            crate::docio::work_on_update(move || updater::installed_at_least(&platform, version))
                .await;
        let Some(app) = weak.upgrade() else { return };
        // While the disk was looked at, an update may have begun, the news may have been
        // withdrawn, or an earlier update's failure may have come to be told.
        if updateclose::is_underway() || !was_asked && FOUND.get() != Some(told_of) {
            return;
        }
        if !was_asked && is_telling_of_failure(&app) {
            BEHIND.with_borrow_mut(|behind| behind.news = Some((told_of, install)));
            return;
        }
        match installed {
            Some(version) => say(&app, Notice::AlreadyInstalled { version }),
            // The Manager went while the disk was looked at.
            None if managerlink::is_over() => {
                if was_asked {
                    unanswered(&app, "the session manager is not running");
                }
            }
            None => say(&app, news(version, install, Origin::current())),
        }
    });
}

/// The notice of `version`. The update is offered to a published copy that can be
/// replaced, and whose windows the next start brings back: those of a guest of the copy
/// that holds the session, and of a separate copy, would be lost (TDD 32.19).
fn news(version: Version, install: Install, origin: Origin) -> Notice {
    let is_replaceable = origin == Origin::Published && managerlink::keeps_one();
    match install {
        Install::AndRestart if is_replaceable => Notice::Updatable { version },
        Install::AndClose if is_replaceable => Notice::UpdatableToClose { version },
        _ => Notice::Available { version, origin },
    }
}

/// The reader's answer about automatic checks, from the question or the menu.
fn choose(app: &Application, on: bool) {
    if let Some(action) = app.lookup_action(AUTOMATIC).and_downcast::<SimpleAction>() {
        action.set_state(&on.to_variant());
    }
    drop_held_question();
    if !on {
        drop_news();
        BEHIND.with_borrow_mut(|behind| behind.quiet = None);
    }
    crate::window::withdraw_update_notices(app, |n| matches!(n, Notice::Question));
    tell_manager(Say::Automatic(on));
}

/// Pass what the reader did to the Manager. A copy that keeps no connection has a skip to
/// pass on, and no more.
fn tell_manager(say: Say) {
    match say {
        Say::Skip(version) if !managerlink::keeps_one() => {
            managerlink::skip_as_a_separate_copy(version)
        }
        say => drop(managerlink::say(&say)),
    }
}

/// Whether automatic checks are on.
fn is_automatic(app: &Application) -> bool {
    app.action_state(AUTOMATIC)
        .and_then(|state| state.get::<bool>())
        .unwrap_or(false)
}

fn is_waiting() -> bool {
    PENDING.with_borrow(Option::is_some)
}

/// The check the reader waits for is over. False when none was waited for.
fn end_waiting() -> bool {
    let Some(timer) = PENDING.take() else {
        return false;
    };
    timer.remove();
    BUSY.take();
    managerlink::end_check();
    true
}

/// Whether the reader waits for this answer: to a check, or to a click on "Update and
/// Restart" that became one. What waited is over.
fn is_owed_an_answer() -> bool {
    let clicked = updateclose::answered();
    end_waiting() || clicked
}

/// Help ▸ Check for Updates.
fn check_asked(app: &Application) {
    if Source::current().is_none() {
        let why = reason_text(messages::Reason::NoKey);
        say(app, Notice::Failed { why });
        return;
    }
    // There is news enough, and the notice about it is not to be replaced.
    if updateclose::is_underway() {
        updateclose::show_again(app);
        return;
    }
    if is_waiting() {
        return; // The one out answers this too.
    }
    let chrome = super::setup::front_window(app).and_then(|w| crate::winstate::chrome(&w));
    BUSY.set(chrome.map(|c| BusyNotice::arm(&c, "Checking for updates…")));
    let weak = app.downgrade();
    let timer = glib::timeout_add_local_once(answer_limit(), move || {
        // The source has run: it is not to be removed.
        let _ran = PENDING.take();
        BUSY.take();
        managerlink::end_check();
        if let Some(app) = weak.upgrade() {
            unanswered(&app, "the session manager did not answer");
        }
    });
    PENDING.set(Some(timer));
    if managerlink::is_joined() {
        managerlink::say(&Say::Check);
    } else if managerlink::keeps_one() {
        // Asked once it is joined.
        managerlink::join_unless_joined();
    } else if !managerlink::join_for_a_check() {
        end_waiting();
        unanswered(app, "the session manager could not be reached");
    }
}

/// The check the reader asked for has no answer to come.
fn unanswered(app: &Application, why: &'static str) {
    log::warn!("updates: check failed: {why}");
    check_failed(app, why.to_owned(), Notice::Unanswered { why });
}

/// The answer to a check that found nothing newer than this copy: "latest" only where
/// what was found is this copy (TDD 32.10).
fn nothing_newer(app: &Application, found: messages::Version) {
    if theirs(found) == updater::running_version().parse().ok() {
        let running = updater::running_version();
        up_to_date(
            app,
            &format!("Scribobulate {running} is the latest version."),
        );
    } else {
        none_newer(app);
    }
}

fn none_newer(app: &Application) {
    let running = updater::running_version();
    let text = format!("No version newer than {running} has been announced.");
    up_to_date(app, &text);
}

/// Say that the check the reader asked for failed. The notice of an update under way is
/// not to be replaced: the status bar says it then.
fn check_failed(app: &Application, why: String, notice: Notice) {
    if !updateclose::is_underway() {
        say(app, notice);
    } else if let Some(window) = super::setup::front_window(app) {
        crate::window::mention_failed_check(&window, why);
    }
}

fn up_to_date(app: &Application, text: &str) {
    // An older notice, such as a failure, is no longer true, nor is news still held. An
    // update under way goes on.
    drop_news();
    crate::window::withdraw_update_notices(app, |n| {
        !matches!(n, Notice::Question | Notice::Updating { .. })
    });
    if let Some(window) = super::setup::front_window(app) {
        crate::window::show_up_to_date_notice(&window, text);
    }
}

/// Show `notice` in the window in front.
pub(super) fn say(app: &Application, notice: Notice) {
    match super::setup::front_window(app) {
        Some(window) => show(app, &window, notice),
        None => log::info!("updates: no window to say so in"),
    }
}

fn show(app: &Application, window: &gtk::ApplicationWindow, notice: Notice) {
    let weak = app.downgrade();
    // Putting the news away is an answer the Manager is to know.
    let news = news_of(&notice);
    // Held news of it, or of an older one, has nothing left to say.
    if let Some(shown) = news {
        BEHIND.with_borrow_mut(|behind| {
            let is_past = |(held, _): (messages::Version, Install)| theirs(held) <= Some(shown);
            if behind.news.is_some_and(is_past) {
                behind.news = None;
            }
        });
    }
    crate::window::show_update_notice(app, window, notice, move |answer| {
        if let Some(app) = weak.upgrade() {
            if let (Answer::Dismiss, Some(version)) = (answer, news) {
                pass_on(version, Say::Dismiss);
            }
            heed(&app, answer);
        }
    });
    if let Some(chrome) = crate::winstate::chrome(window) {
        let weak = app.downgrade();
        chrome.update_toast.when_gone(move || {
            if let Some(app) = weak.upgrade() {
                release_later(&app);
            }
        });
    }
}

/// `version` as a message carries it.
pub(super) fn said_version(version: Version) -> Option<messages::Version> {
    let text = version.to_string();
    let mut numbers = text.split('.').filter_map(|number| number.parse().ok());
    Some(messages::Version {
        major: numbers.next()?,
        minor: numbers.next()?,
        patch: numbers.next()?,
    })
}

/// Tell the Manager something of `version`.
fn pass_on(version: Version, about: fn(messages::Version) -> Say) {
    if let Some(version) = said_version(version) {
        tell_manager(about(version));
    }
}

/// Do what the reader answered.
fn heed(app: &Application, answer: Answer) {
    match answer {
        Answer::CheckAutomatically => choose(app, true),
        Answer::NoAutomaticChecks => choose(app, false),
        Answer::ReadNotes(version) => crate::links::open_url(&updater::release_page(version)),
        Answer::OpenReleasePage(version) => {
            let page = version.map_or_else(updater::latest_release_page, updater::release_page);
            crate::links::open_url(&page);
        }
        Answer::UpdateAndRestart(version) | Answer::UpdateAndClose(version) => {
            updateclose::start(app, version);
        }
        Answer::Cancel => updateclose::cancel(),
        Answer::Skip(version) => {
            log::info!("updates: {version} skipped");
            pass_on(version, Say::Skip);
        }
        Answer::Dismiss => {}
    }
}

/// The notices up in any window.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn notices_for_test(app: &Application) -> Vec<Notice> {
    notices(app).collect()
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) mod gtk_integration_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn a_version_is_the_same_in_a_message_and_out_of_it() {
        for text in ["1.4.0", "0.12.345", "20.0.7"] {
            let said = said_version(version(text)).unwrap();
            assert_eq!(said.to_string(), text);
            assert_eq!(theirs(said), Some(version(text)));
        }
    }

    /// Mutation: this copy's own version taken for a newer one.
    #[test]
    fn only_a_later_version_than_this_copy_is_newer() {
        let running = said_version(version(updater::running_version())).unwrap();
        assert!(!is_newer(running));
        let mut later = running;
        later.patch += 1;
        assert!(is_newer(later));
        let mut earlier = later;
        (earlier.major, earlier.minor) = (0, 0);
        assert!(!is_newer(earlier));
    }

    #[test]
    fn a_notice_that_offers_a_version_says_which() {
        let version = version("9.1.0");
        let origin = Origin::Published;
        for notice in [
            Notice::Available { version, origin },
            Notice::AlreadyInstalled { version },
            Notice::Updatable { version },
            Notice::UpdatableToClose { version },
        ] {
            assert_eq!(news_of(&notice), Some(version));
        }
        assert_eq!(news_of(&Notice::Question), None);
        assert_eq!(news_of(&Notice::Failed { why: "x".into() }), None);
    }

    /// TDD 32.19. Mutation: a copy built from source offered the update.
    #[test]
    fn a_copy_built_from_source_is_offered_the_download_page_alone() {
        for install in [Install::AndRestart, Install::AndClose] {
            let offered = news(version("9.1.0"), install, Origin::FromSource);
            assert!(matches!(offered, Notice::Available { .. }));
        }
    }
}

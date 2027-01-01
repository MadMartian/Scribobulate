//! A running copy becomes another session, without closing or restarting (TDD 33.4–33.9).
//!
//! | Step | Undone by |
//! |---|---|
//! | 1. Claim the new session: its lock, then its name | dropping both |
//! | 2. Ask, if a closed session has that name | the same |
//! | 3. Write the session in the new folder, in place of the closed one | [`Replacement`] and the snapshots' `Moved`, dropped |
//! | 4. Settle the old session's folder, while it is still this copy's | nothing: a failure is only logged |
//! | 5. Become the new one: name, lock, launches, titles, Manager | nothing: none of it can fail |
//! | 6. Clear away the closed one | the next start of the session does it |
//!
//! **Steps 3 to 5 are one stretch of the main loop's turn**, so nobody types, closes a window
//! or is handed a file halfway: only the process dying can come between. [`Replacement`]'s
//! commit then decides which session the new folder holds, and each document's recovery copy
//! moves by one rename after it, so its unsaved text is in exactly one session at any moment.
//! The log moves last of what can fail, since it alone would have to be moved back.
//!
//! The name asked for and the question are the caller's.
//!
//! **Renaming** ([`rename_session`], TDD 33.11) is the same with one difference: nothing stays
//! in the old folder. The whole session goes to the new one by the steps the session manager
//! renames a closed one by (`sessions::alter`), so that a crash leaves one session, under one
//! of the two names, and nothing is ever replaced.
//!
//! **What was derived from the old name and kept** does not follow by itself, and a new one
//! of its kind belongs in [`switch`].

use std::cell::{Cell, RefCell};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{glib, Application, ApplicationWindow};
use sessions::contents;
use sessions::identity::{ClaimError, Identity};
use sessions::lock::SessionLock;
use sessions::messages::{Moment, NotRenamed};
use sessions::replace::Replacement;
use sessions::SessionName;

use super::{managerlink, spellmenu, updateclose};
use crate::session::Session;

/// How long recovery copies being written are waited for. A folder that takes longer than
/// this over one is not to be trusted with the session's.
const WRITES_LIMIT: Duration = Duration::from_secs(10);
const WRITES_POLL: Duration = Duration::from_millis(20);

/// Why this copy is still the session it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refused {
    /// Something else is going on, or this copy cannot do it at all.
    NotNow(&'static str),
    /// A process has a session of that name open.
    Open,
    /// The closed session of that name is not to be replaced.
    Declined,
    Failed(String),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotNow(why) => write!(f, "{why}"),
            Self::Open => write!(f, "A session with that name is open. Close it first."),
            Self::Declined => write!(f, "The session with that name is kept."),
            Self::Failed(why) => write!(f, "{why}. This session is as it was."),
        }
    }
}

fn failed(why: impl fmt::Display) -> Refused {
    Refused::Failed(why.to_string())
}

thread_local! {
    /// What launches reach this copy by, for as long as the process runs.
    static IDENTITY: RefCell<Option<Identity>> = const { RefCell::new(None) };
    static UNDER_WAY: Cell<bool> = const { Cell::new(false) };
}

/// Answer launches through `identity` from now on.
#[cfg(target_os = "macos")]
pub(crate) fn answer_through(identity: Identity) {
    IDENTITY.set(Some(identity));
}

/// Give up every name this process answers to, as it ends.
pub(crate) fn answer_no_more() {
    drop(IDENTITY.take());
}

/// The process's identity, out of its place while a claim borrows it.
struct Borrowed(Option<Identity>);

impl Borrowed {
    fn take(app: &Application) -> Self {
        Self(IDENTITY.take().or_else(|| first_identity(app)))
    }
}

impl Drop for Borrowed {
    fn drop(&mut self) {
        IDENTITY.set(self.0.take());
    }
}

/// The application actions another process may ask this copy for, under every name it takes.
/// The one place that lists them: what is not here is not reached by a name taken later.
#[cfg(not(target_os = "macos"))]
fn remote_actions() -> Vec<sessions::identity::RemoteAction> {
    use sessions::identity::RemoteAction;
    vec![
        RemoteAction {
            name: super::updatefailed::ACTION,
            parameter: Some(glib::VariantTy::STRING.to_owned()),
        },
        RemoteAction {
            name: sessions::reach::COME_FORWARD,
            parameter: None,
        },
    ]
}

/// The ID the application registered itself; what comes for another is handed to it.
#[cfg(not(target_os = "macos"))]
fn first_identity(app: &Application) -> Option<Identity> {
    let to = app.downgrade();
    Some(Identity::new(
        app.upcast_ref(),
        crate::APP_ID,
        remote_actions(),
        move |delivery| {
            if let Some(app) = to.upgrade() {
                sessions::identity::deliver(app.upcast_ref(), delivery);
            }
        },
    ))
}

/// Only the launch that was elected has one there ([`answer_through`]).
#[cfg(target_os = "macos")]
fn first_identity(_: &Application) -> Option<Identity> {
    None
}

/// One at a time: the next would claim a name beside the one being moved to.
struct UnderWay(());

impl UnderWay {
    fn begin() -> Result<Self, Refused> {
        if UNDER_WAY.replace(true) {
            return Err(Refused::NotNow("This session is being saved already."));
        }
        Ok(Self(()))
    }
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        UNDER_WAY.set(false);
    }
}

/// Whether `name`, in any capitals, is the session this process is.
pub(crate) fn is_the_present_session(name: &SessionName) -> bool {
    sessions::current().is_some_and(|current| current.key() == name.key())
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn is_under_way_for_test() -> bool {
    UNDER_WAY.get()
}

fn document_windows(app: &Application) -> Vec<ApplicationWindow> {
    app.windows()
        .into_iter()
        .filter_map(|window| window.downcast().ok())
        .collect()
}

/// Whether this copy can become `name` now.
fn check(app: &Application, name: &SessionName) -> Result<(), Refused> {
    if is_the_present_session(name) {
        return Err(Refused::NotNow("This session has that name already."));
    }
    check_whole(app)
}

/// Whether this copy has its session whole and to itself, and nothing is taking it apart.
fn check_whole(app: &Application) -> Result<(), Refused> {
    let refuse = |why| Err(Refused::NotNow(why));
    if crate::session::is_held_elsewhere() || crate::session::lent::is_ours() {
        return refuse("This is a separate copy, which has no session of its own to save.");
    }
    if !sessions::lock::is_had() {
        return refuse("Another copy still has this session open. Try again once it has ended.");
    }
    if !crate::session::may_write() {
        return refuse("This session is not as this copy found it.");
    }
    if crate::window::is_restoring_session() || crate::window::is_recovering() {
        return refuse("This session is still being opened. Try again in a moment.");
    }
    if updateclose::has_a_part() {
        return refuse("An update is under way. Try again once it is over.");
    }
    let windows = document_windows(app);
    if windows.is_empty()
        || crate::session::is_frozen()
        || windows.iter().any(crate::window::is_on_its_way_out)
    {
        return refuse("A window is being closed. Try again once it is.");
    }
    Ok(())
}

/// Become the session `name`. `may_replace` is asked when a closed session has that name,
/// with the number of documents whose unsaved work it holds.
///
/// The new session is claimed while it asks: a launch of it in between is served here, in
/// the session this still is.
pub(crate) async fn become_session(
    app: &Application,
    name: SessionName,
    may_replace: impl AsyncFnOnce(usize) -> bool,
) -> Result<(), Refused> {
    let _one = UnderWay::begin()?;
    check(app, &name)?;
    let no_folder = || failed("There is no folder to keep a session in");
    let app_state = sessions::statehome::app_state_directory().ok_or_else(no_folder)?;
    let old = Old {
        name: sessions::current(),
        folder: crate::session::state_directory().ok_or_else(no_folder)?,
    };
    let folder = sessions::store::folder(&app_state, &name);

    let mut borrowed = Borrowed::take(app);
    let Some(identity) = borrowed.0.as_mut() else {
        return Err(failed("Launches cannot reach this copy"));
    };
    let lock = SessionLock::claim(&folder)
        .map_err(|e| failed(format!("The session's folder cannot be locked: {e}")))?
        .ok_or(Refused::Open)?;
    let claim = identity.claim(Some(&name)).map_err(|why| match why {
        ClaimError::Held => Refused::Open,
        ClaimError::Unavailable(why) => failed(format!("Launches could not reach it: {why}")),
    })?;

    let _ = reached(Step::Claimed);
    // A separate copy may have borrowed it between the two, and looks only for the name.
    match sessions::lock::is_lent(&folder) {
        Ok(false) => {}
        Ok(true) => return Err(Refused::Open),
        Err(e) => return Err(failed(format!("The session may be open: {e}"))),
    }

    contents::settle(&folder)
        .map_err(|e| failed(format!("The session's folder cannot be put in order: {e}")))?;
    if sessions::store::exists(&app_state, &name)
        && !may_replace(contents::unsaved_documents(&folder)).await
    {
        return Err(Refused::Declined);
    }
    let writes = writes_are_done(app).await;
    // Much may have happened during either wait.
    check(app, &name)?;
    writes?;

    // No `await` from here until the session is settled (the header).
    let session = crate::window::open_session(app);
    let replacement = write(app, &old, &name, &folder, &session)
        .map_err(|why| failed(format!("The session cannot be written: {why}")))?;
    // While its lock and name are still held: whoever has them next finds it settled.
    old.settle(session);
    let _ = reached(Step::OldSettled);
    sessions::set_current(Some(name.clone()));
    sessions::lock::adopt(lock);
    claim.commit();
    replacement.finish();
    log::info!(
        "this copy was {} and is the session \"{}\" from here on",
        old.name.map_or("the everyday session".to_owned(), |old| {
            format!("the session \"{}\"", old.shown())
        }),
        name.shown()
    );
    switch(app);
    let _ = reached(Step::Switched);
    // A quit during the wait below finds the identity in its place.
    drop(borrowed);

    // What was replaced may be large. The next start of this session does it otherwise.
    if let Err(e) = crate::docio::settle_session(folder).await {
        log::warn!("what the replaced session left cannot be removed yet: {e}");
    }
    Ok(())
}

/// Call this session `name`, unless that has not begun `before` then. A session of that name
/// is never replaced, and none of the old name stays.
pub(crate) async fn rename_session(
    app: &Application,
    name: SessionName,
    before: Moment,
) -> Result<(), NotRenamed> {
    let went_wrong = |why: &dyn fmt::Display| {
        log::warn!("this session cannot be renamed: {why}");
        NotRenamed::WentWrong
    };
    let busy = |why: Refused| {
        log::warn!("this session cannot be renamed now: {why}");
        NotRenamed::Busy
    };
    // First: whoever asked has given up, and may be waiting for another answer.
    if before.has_passed() {
        return Err(NotRenamed::Late);
    }
    let _one = UnderWay::begin().map_err(busy)?;
    check_whole(app).map_err(busy)?;
    // The everyday session has no name to change.
    let (Some(current), Some(app_state), Some(old)) = (
        sessions::current(),
        sessions::statehome::app_state_directory(),
        crate::session::state_directory(),
    ) else {
        return Err(NotRenamed::WentWrong);
    };
    if current.key() == name.key() {
        let session = crate::window::open_session(app);
        crate::session::write_to(&old, Some(&name), &session).map_err(|e| went_wrong(&e))?;
        sessions::set_current(Some(name));
        switch(app);
        return Ok(());
    }
    if crate::session::is_worked_in_elsewhere() {
        return Err(busy(Refused::NotNow("A separate copy works in it.")));
    }
    let new = sessions::store::folder(&app_state, &name);
    let mut borrowed = Borrowed::take(app);
    let identity = borrowed
        .0
        .as_mut()
        .ok_or_else(|| went_wrong(&"launches cannot reach this copy"))?;
    let lock = SessionLock::claim(&new)
        .map_err(|e| went_wrong(&e))?
        .ok_or(NotRenamed::NameTaken)?;
    let claim = identity.claim(Some(&name)).map_err(|why| match why {
        ClaimError::Held => NotRenamed::NameTaken,
        ClaimError::Unavailable(why) => went_wrong(&why),
    })?;
    contents::settle(&new).map_err(|e| went_wrong(&e))?;
    if sessions::store::exists(&app_state, &name) {
        return Err(NotRenamed::NameTaken);
    }
    writes_are_done(app).await.map_err(busy)?;
    // Much may have happened during the wait.
    check_whole(app).map_err(busy)?;
    if before.has_passed() {
        return Err(NotRenamed::Late);
    }

    // No `await` from here on (the header).
    let session = crate::window::open_session(app);
    crate::session::write_to(&old, Some(current), &session).map_err(|e| went_wrong(&e))?;
    sessions::alter::move_to(&old, &new, |step| {
        let step = match step {
            sessions::alter::Moved::Aside => Step::SetAside,
            sessions::alter::Moved::Given => Step::Committed,
        };
        reached(step).map_err(std::io::Error::other)
    })
    .map_err(|e| went_wrong(&e))?;
    // It is the session `name` from here on: what fails is only logged.
    if let Err(e) = crate::session::write_to(&new, Some(&name), &session) {
        log::warn!("the session shows its new name when it is next saved: {e}");
    }
    log::info!(
        "the session \"{}\" is called \"{}\" from here on",
        current.shown(),
        name.shown()
    );
    sessions::set_current(Some(name));
    let before = sessions::lock::exchange(lock);
    claim.commit();
    crate::window::snapshots_were_moved(app, &new);
    // The log that is being written with them, before it is opened where it is then.
    sessions::alter::take_traces(&old, Some(&new));
    if let Err(e) = support::forensics::repoint(&new) {
        log::warn!("the log is not followed to the session's new folder: {e}");
    }
    if let Some(before) = before {
        before.leave_nothing(&old);
    }
    // Last, since it tells the Manager, which looks at once.
    switch(app);
    let _ = reached(Step::Switched);
    Ok(())
}

/// Bring the recovery copies up to date, and see that none is still being written.
async fn writes_are_done(app: &Application) -> Result<(), Refused> {
    crate::window::flush_every_window(app);
    let deadline = Instant::now() + WRITES_LIMIT;
    while crate::window::is_a_write_out(app) {
        if Instant::now() >= deadline {
            return Err(failed("Unsaved changes are still being backed up"));
        }
        glib::timeout_future(WRITES_POLL).await;
    }
    Ok(())
}

/// Step 3. On failure all of it is undone, and the error says why.
fn write(
    app: &Application,
    old: &Old,
    name: &SessionName,
    folder: &Path,
    session: &Session,
) -> Result<Replacement, String> {
    // Before anything else is touched: these are its windows whether or not this succeeds.
    if old.name.is_some() {
        old.write(session)?;
    }
    reached(Step::OldSaved)?;
    let replacement = sessions::alter::soon(|| Replacement::begin(folder, contents::CONTENTS))
        .map_err(|e| e.to_string())?;
    reached(Step::SetAside)?;
    let new = Session {
        // The everyday session's alone, from before the session manager kept it.
        updates: None,
        ..session.clone()
    };
    crate::session::write_to(folder, Some(name), &new).map_err(|e| e.to_string())?;
    reached(Step::Written)?;
    crate::spell::ignore::copy_instance_list_to(folder)?;
    reached(Step::WordsWritten)?;
    replacement.commit().map_err(|e| e.to_string())?;
    reached(Step::Committed)?;
    let moved = crate::window::move_snapshots(app, folder)?;
    reached(Step::Moved)?;
    support::forensics::repoint(folder).map_err(|e| e.to_string())?;
    moved.keep();
    Ok(replacement)
}

/// Bring along what took the old name when it was made, now that [`sessions::current`] is
/// the new one, windows and menus alike. All else asks it each time.
fn switch(app: &Application) {
    for window in document_windows(app) {
        crate::window::update_window_title(&window);
    }
    group_windows(app);
    spellmenu::instance_renamed();
    managerlink::rejoin();
    super::sessionsmenu::refresh(app);
    crate::window::protect_now(app);
}

/// The taskbar puts the windows, later ones too, with the new name's (TDD 8.24), by the two
/// names a start of this session would have given them (`lib.rs`).
fn group_windows(app: &Application) {
    let session = sessions::current();
    let program = std::env::args()
        .next()
        .and_then(|program| sessions::name::program_name_for(&program, session));
    if let Some(program) = program {
        let app_id = sessions::name::app_id_for(crate::APP_ID, session);
        gtkbase::grouping::group_windows_under(app, &program, &app_id);
    }
}

/// The session this copy was.
struct Old {
    name: Option<&'static SessionName>,
    folder: PathBuf,
}

impl Old {
    fn write(&self, session: &Session) -> Result<(), String> {
        crate::session::write_to(&self.folder, self.name, session).map_err(|e| e.to_string())
    }

    /// The everyday session opens blank next time, in the settings it had. A named one was
    /// given its windows already.
    fn settle(&self, session: Session) {
        if self.name.is_some() {
            return;
        }
        let blank = Session {
            windows: Vec::new(),
            ..session
        };
        if let Err(e) = self.write(&blank) {
            log::warn!("the everyday session keeps the windows it last saved: {e}");
        }
    }
}

/// Where a test stops, or looks at what a crash would leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Claimed,
    OldSaved,
    SetAside,
    Written,
    WordsWritten,
    Committed,
    Moved,
    OldSettled,
    Switched,
}

#[cfg(not(test))]
fn reached(_: Step) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
type Hook = Box<dyn Fn(Step) -> Result<(), String>>;

#[cfg(test)]
thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

#[cfg(test)]
fn reached(step: Step) -> Result<(), String> {
    HOOK.with_borrow(|hook| hook.as_ref().map_or(Ok(()), |hook| hook(step)))
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn session() -> Session {
        Session {
            windows: vec![Default::default()],
            spell_check: true,
            ..Default::default()
        }
    }

    /// What `folder` holds: how many windows, and whether spelling is on.
    fn left_in(folder: &Path) -> Option<(usize, bool)> {
        let text = std::fs::read_to_string(folder.join("session.toml")).ok()?;
        let session: toml::Table = text.parse().unwrap();
        let windows = session.get("windows").and_then(|w| w.as_array());
        let spelling = session.get("spell_check").and_then(|s| s.as_bool());
        Some((windows.map_or(0, Vec::len), spelling == Some(true)))
    }

    /// TDD 33.5: the everyday session left behind opens blank in the settings it had; a
    /// named one keeps the windows it was given. Mutations: the windows left in the
    /// everyday one; a named one blanked too; the settings lost.
    #[test]
    fn the_session_left_behind_is_settled() {
        let state = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(state.path(), || {
            let folder = crate::session::state_directory().unwrap();
            std::fs::create_dir_all(&folder).unwrap();
            let everyday = Old {
                name: None,
                folder: folder.clone(),
            };
            everyday.write(&session()).unwrap();
            assert_eq!(left_in(&folder), Some((1, true)), "the control");
            everyday.settle(session());
            assert_eq!(left_in(&folder), Some((0, true)));

            let name = Box::leak(Box::new(SessionName::parse("Vet notes").unwrap()));
            let folder = state.path().join("named");
            std::fs::create_dir_all(&folder).unwrap();
            let named = Old {
                name: Some(name),
                folder: folder.clone(),
            };
            named.settle(session());
            assert_eq!(left_in(&folder), None, "given its windows already");
        });
    }

    /// TDD 33.4: one at a time. Mutation: the mark left behind, or never looked at.
    #[test]
    fn one_change_of_session_runs_at_a_time() {
        let Ok(first) = UnderWay::begin() else {
            panic!("nothing else runs");
        };
        assert!(matches!(UnderWay::begin(), Err(Refused::NotNow(_))));
        drop(first);
        assert!(UnderWay::begin().is_ok());
    }

    /// A later name answers to what a launch asks of a running copy. Mutation: one left out.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_name_taken_later_answers_to_the_same_actions() {
        let actions: Vec<_> = remote_actions()
            .into_iter()
            .map(|action| (action.name, action.parameter.is_some()))
            .collect();
        assert_eq!(
            actions,
            [
                (crate::app::updatefailed::ACTION, true),
                (sessions::reach::COME_FORWARD, false)
            ]
        );
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) mod tests;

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
//! The name asked for and the question are the caller's, so that the session manager can ask
//! for the same steps as Sessions ▸ Save As.
//!
//! **What was derived from the old name and kept** does not follow by itself, and a new one
//! of its kind belongs in [`switch`]. The window class (X11) and the application ID GTK gave
//! each window stay those of the start: a window keeps what it was made with.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{glib, Application, ApplicationWindow};
use sessions::identity::{ClaimError, Identity};
use sessions::lock::SessionLock;
use sessions::replace::Replacement;
use sessions::SessionName;

use super::{managerlink, spellmenu, updateclose};
use crate::session::{replaced, Session};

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

/// Whether this copy can become `name` now: it has its session whole and to itself, and
/// nothing is taking it apart.
fn check(app: &Application, name: &SessionName) -> Result<(), Refused> {
    let refuse = |why| Err(Refused::NotNow(why));
    if is_the_present_session(name) {
        return refuse("This session has that name already.");
    }
    if crate::session::is_held_elsewhere() || crate::session::lent::is_ours() {
        return refuse("This is a separate copy, which has no session of its own to save.");
    }
    if !sessions::lock::is_had() {
        return refuse("Another copy still has this session open. Try again once it has ended.");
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

    replaced::settle(&folder)
        .map_err(|e| failed(format!("The session's folder cannot be put in order: {e}")))?;
    if sessions::store::exists(&app_state, &name)
        && !may_replace(replaced::unsaved_documents(&folder)).await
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
    let replacement = Replacement::begin(folder, replaced::CONTENTS).map_err(|e| e.to_string())?;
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
    spellmenu::instance_renamed();
    managerlink::rejoin();
    super::sessionsmenu::refresh(app);
    crate::window::protect_now(app);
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

#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) mod tests;

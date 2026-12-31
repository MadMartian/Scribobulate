//! What the session manager's window needs of an editor (TDD 33.10, 33.11): Sessions ▸
//! Manage…, which has it shown, and renaming this session where it runs.
//!
//! **A request to rename has a time limit, which is checked here**, right before the first
//! step that changes anything (`rebind::rename_session`): the Manager has told its reader by
//! then that a session that was held up was not renamed.

use std::cell::RefCell;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{glib, Application};
use sessions::messages::{FrontToken, Moment, Say};
use sessions::SessionName;

use super::{managerlink, rebind, sessionsmenu};

/// The action every surface names, as `app.session-manage`.
pub(super) const MANAGE: &str = "session-manage";

/// How long the Manager has to say whether its window is there. One from before it had a
/// window drops the request, and says nothing.
const ANSWER_LIMIT: Duration = Duration::from_secs(10);

thread_local! {
    /// The wait for the Manager's answer, and what announced its window to the desktop.
    static ASKED: RefCell<Option<(glib::SourceId, Option<String>)>> = const { RefCell::new(None) };
}

/// Have the Manager show its window, or bring it forward.
pub(super) fn show_window(app: &Application) {
    let right = sessionsmenu::right_to_the_front();
    crate::platform::give_the_front_to_the_manager();
    forget_the_wait();
    let token = right.as_deref().and_then(FrontToken::new);
    if !managerlink::say(&Say::Manage(token)) {
        sessionsmenu::launch_failed(right);
        sessionsmenu::notify(app, "The session manager is not running");
        return;
    }
    let weak = app.downgrade();
    let timer = glib::timeout_add_local_once(answer_limit(), move || {
        // It has run, and is not to be removed.
        let right = ASKED.take().and_then(|(_, right)| right);
        sessionsmenu::launch_failed(right);
        if let Some(app) = weak.upgrade() {
            sessionsmenu::notify(&app, "The session manager's window did not open");
        }
    });
    ASKED.set(Some((timer, right)));
}

#[cfg(not(test))]
fn answer_limit() -> Duration {
    ANSWER_LIMIT
}

#[cfg(test)]
thread_local! {
    static TEST_LIMIT: std::cell::Cell<Duration> = const { std::cell::Cell::new(ANSWER_LIMIT) };
}

#[cfg(test)]
fn answer_limit() -> Duration {
    TEST_LIMIT.get()
}

fn forget_the_wait() -> Option<String> {
    let (timer, right) = ASKED.take()?;
    timer.remove();
    right
}

/// The Manager's window is there, or cannot be.
pub(super) fn window_answered(app: &Application, is_shown: bool) {
    let right = forget_the_wait();
    if !is_shown {
        sessionsmenu::launch_failed(right);
        sessionsmenu::notify(app, "The session manager's window could not be opened");
    }
}

/// The Manager's reader calls this session `to`, if it can be done `before` then.
pub(super) fn rename(app: &Application, before: Moment, to: SessionName) {
    let app = app.clone();
    glib::spawn_future_local(async move {
        if let Err(why) = rebind::rename_session(&app, to, before).await {
            log::warn!("this session keeps its name: {why:?}");
            managerlink::say(&Say::NotRenamed(why));
        }
    });
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod tests;

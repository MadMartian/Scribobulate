//! Telling a session's running copy to come to the front, as it is: with the windows it
//! has, and nothing added. A plain launch handed to that copy would add a blank document.
//!
//! The copy is found by its application ID on the session bus, and on macOS by the
//! session's lock and socket. It is asked to activate its [`COME_FORWARD`] action, so
//! every identity a copy answers to has to export that one
//! ([`crate::identity::RemoteAction`]).

use crate::name::SessionName;
use std::path::{Path, PathBuf};

/// The application action that brings a session's windows forward.
pub const COME_FORWARD: &str = "come-forward";

/// What came of [`come_forward`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reached {
    /// The running copy was told. macOS: with its process ID, to which the right to the
    /// front is still to be passed.
    Told(Option<i32>),
    /// No copy of the session is running: it is to be started.
    NotRunning,
    /// A copy is running and did not take the request. Nothing is to be started beside it.
    Silent,
}

/// Bring the session `name` (the everyday one for `None`) of the application `base`
/// forward, if it runs. `bus` is the session bus, and `right` what lets that copy come to
/// the front. Windows: the foreground right is passed here.
#[cfg(not(target_os = "macos"))]
pub async fn come_forward(
    bus: Option<gio::DBusConnection>,
    base: String,
    name: Option<SessionName>,
    right: Option<String>,
) -> Reached {
    use gio::prelude::*;
    use std::collections::HashMap;

    let Some(bus) = bus else {
        return unanswered(state_folder(name.as_ref()).as_deref());
    };
    let id = crate::name::app_id_for(&base, name.as_ref());
    // Where `GApplication` exports itself.
    let path = format!("/{}", id.replace('.', "/").replace('-', "_"));
    let mut platform_data = HashMap::new();
    if let Some(right) = right {
        for key in ["desktop-startup-id", "activation-token"] {
            platform_data.insert(key.to_owned(), right.to_variant());
        }
    }
    let parameters = (COME_FORWARD, Vec::<glib::Variant>::new(), platform_data).to_variant();
    #[cfg(windows)]
    crate::platform::win32::hand_over_to_primary(&id);
    let called = bus
        .call_future(
            Some(&id),
            &path,
            "org.freedesktop.Application",
            "ActivateAction",
            Some(&parameters),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            -1,
        )
        .await;
    match called {
        Ok(_) => Reached::Told(None),
        Err(e)
            if e.matches(gio::DBusError::ServiceUnknown)
                || e.matches(gio::DBusError::NameHasNoOwner)
                // A connection that has ended asks nobody.
                || e.matches(gio::IOErrorEnum::Closed) =>
        {
            unanswered(state_folder(name.as_ref()).as_deref())
        }
        Err(e) => {
            log::warn!("{id} did not take the request to come forward: {e}");
            Reached::Silent
        }
    }
}

/// Where the session `name` keeps its state, and so the lock that shows it open.
pub(crate) fn state_folder(name: Option<&SessionName>) -> Option<PathBuf> {
    let app_state = crate::statehome::app_state_directory()?;
    Some(crate::name::state_dir_for(app_state, name))
}

/// What it means that no copy of the session kept in `folder` was there to be asked: a copy
/// that its lock shows open runs all the same, on another bus or not yet on this one (macOS:
/// with another folder for temporary files). One that cannot be asked about counts as open.
pub(crate) fn unanswered(folder: Option<&Path>) -> Reached {
    let Some(folder) = folder else {
        return Reached::NotRunning;
    };
    match crate::lock::is_open(folder) {
        Ok(false) => Reached::NotRunning,
        Ok(true) => Reached::Silent,
        Err(e) => {
            log::warn!("cannot tell whether a session is open, so it counts as open: {e}");
            Reached::Silent
        }
    }
}

/// See the other platforms' `come_forward`: macOS has no session bus, and needs neither
/// `bus` nor `right`.
#[cfg(target_os = "macos")]
pub async fn come_forward(
    _bus: Option<gio::DBusConnection>,
    _base: String,
    name: Option<SessionName>,
    _right: Option<String>,
) -> Reached {
    // A frozen copy keeps the question waiting. A thread of its own: the shared pool is
    // budgeted by the application.
    let asked = std::thread::spawn(crate::platform::mac::single_instance::come_forward(
        name.as_ref(),
    ));
    while !asked.is_finished() {
        glib::timeout_future(std::time::Duration::from_millis(20)).await;
    }
    asked.join().unwrap_or(Reached::Silent)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 33.3: a copy its lock shows open runs even where it cannot be asked, and nothing
    /// is started beside it. Mutations: an open session taken for one that does not run; a
    /// folder that cannot be told about, too.
    #[test]
    fn a_session_nobody_answered_for_runs_if_its_lock_is_held() {
        let state = tempfile::tempdir().expect("a folder");
        let folder = state.path().join("session");
        assert_eq!(unanswered(None), Reached::NotRunning);
        assert_eq!(unanswered(Some(&folder)), Reached::NotRunning);
        let lock = crate::lock::SessionLock::claim(&folder)
            .expect("a lock")
            .expect("free");
        assert_eq!(unanswered(Some(&folder)), Reached::Silent);
        drop(lock);
        assert_eq!(unanswered(Some(&folder)), Reached::NotRunning);
        // A lock that no platform can open, and that is there.
        let unreadable = state.path().join("unreadable");
        std::fs::create_dir_all(unreadable.join(crate::lock::OPEN_LOCK)).expect("a folder");
        assert_eq!(unanswered(Some(&unreadable)), Reached::Silent);
    }

    /// Each session keeps its state under the everyday one's folder.
    #[test]
    fn a_named_sessions_folder_is_under_the_everyday_ones() {
        let everyday = state_folder(None).expect("tests have a state folder");
        let name = SessionName::parse("Nobody has this").expect("a name");
        let named = state_folder(Some(&name)).expect("a folder");
        assert!(named.starts_with(&everyday) && named != everyday);
    }

    /// With no session bus, what the lock says is the answer.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn with_no_bus_a_session_nobody_has_open_is_not_running() {
        let name = SessionName::parse("Nobody has this either").expect("a name");
        let asked = come_forward(None, "org.example.reach".into(), Some(name), None);
        let reached = glib::MainContext::new().block_on(asked);
        assert_eq!(reached, Reached::NotRunning);
    }
}

//! How one operating system does its part of holding a session's identity.
//!
//! | Module | Built on | Does |
//! |---|---|---|
//! | [`bus`] | every platform | questions to the session bus, and claiming an ID on it |
//! | `mac` | macOS | the lock and socket that stand in for the bus: the launch side and the running copy's |
//! | `win32` | Windows | publishing which process to give the right to come to the front |
//! | `rendezvous` | Unix and Windows, one each | the private channel to the Manager, both ends |
//! | `answering` | Unix and Windows | answering the callers of that channel, a few at a time |
//! | `manager` | macOS, and the others | how an editor starts the Manager |

mod answering;
pub mod bus;
#[cfg(target_os = "macos")]
pub mod mac;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only its handoff reads one
mod uri;
#[cfg(windows)]
pub mod win32;

#[cfg_attr(unix, path = "rendezvous/unix.rs")]
#[cfg_attr(windows, path = "rendezvous/win32.rs")]
pub mod rendezvous;

#[cfg_attr(target_os = "macos", path = "mac/manager.rs")]
#[cfg_attr(not(target_os = "macos"), path = "manager_beside.rs")]
pub(crate) mod manager;

/// Where the Manager that looks after `app_state` is found.
#[cfg(unix)]
pub(crate) fn rendezvous_of(app_state: &std::path::Path) -> Option<rendezvous::Address> {
    // By where the folder really is, so that two spellings of it find one Manager.
    let folder = app_state.canonicalize();
    let folder = folder.as_deref().unwrap_or(app_state);
    rendezvous::Address::new(folder, &crate::messages::tag_of(folder))
}

/// Where the Manager that looks after `app_state` is found.
#[cfg(windows)]
pub(crate) fn rendezvous_of(app_state: &std::path::Path) -> Option<rendezvous::Address> {
    rendezvous::Address::new(app_state, &crate::messages::tag_of(app_state))
}

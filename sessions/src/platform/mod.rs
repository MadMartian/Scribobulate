//! How one operating system does its part of holding a session's identity.
//!
//! | Module | Built on | Does |
//! |---|---|---|
//! | [`bus`] | every platform | questions to the session bus, and claiming an ID on it |
//! | `mac` | macOS | the lock and socket that stand in for the bus: the launch side and the running copy's |
//! | `win32` | Windows | publishing which process to give the right to come to the front |

pub mod bus;
#[cfg(target_os = "macos")]
pub mod mac;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only its handoff reads one
mod uri;
#[cfg(windows)]
pub mod win32;

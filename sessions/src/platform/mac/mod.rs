//! macOS runs no session bus, so which copy holds a session's name is a lock and a socket
//! of the application's own.
//!
//! | Module | Owns |
//! |---|---|
//! | [`single_instance`] | the lock and socket, the launch side and the running copy's |
//! | [`identity`] | moving a running copy from one name's pair to another's |

pub mod identity;
pub mod single_instance;

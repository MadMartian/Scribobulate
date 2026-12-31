//! A session: a named set of windows with state of its own, or the everyday one, which has
//! no name.
//!
//! | Module | Owns |
//! |---|---|
//! | [`name`] | what a session may be called, and everything derived from the name |
//! | [`current`] | which session this process is |
//! | [`lock`] | the lock that says a session is open |
//! | [`store`] | the sessions on disk |
//! | [`alter`] | creating, renaming and deleting a session that is closed |
//! | [`replace`] | putting one session in place of a closed one, or not at all |
//! | [`contents`] | what of a session's folder is the session, and the unsaved work in it |
//! | [`swapfile`] | a recovery copy's name and header, and whether its writer runs |
//! | [`statehome`] | where the state of every session lives |
//! | [`messages`] | what one program says to another |
//! | [`manager`] | how an editor sees that the Manager runs |
//! | [`identity`] | claiming and giving up an application ID while running |
//! | [`platform`] | how one operating system does its part of the above |
//!
//! It knows of no window, and of what a session saves only its name and which files are
//! unsaved work.

pub mod alter;
pub mod contents;
pub mod current;
pub mod identity;
pub mod lock;
pub mod manager;
pub mod messages;
pub mod name;
pub mod platform;
pub mod reach;
pub mod replace;
pub mod statehome;
pub mod store;
pub mod swapfile;

pub use current::{current, set_current};
pub use name::{NameError, SessionName};

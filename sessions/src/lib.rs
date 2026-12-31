//! A session: a named set of windows with state of its own, or the everyday one, which has
//! no name.
//!
//! | Module | Owns |
//! |---|---|
//! | [`name`] | what a session may be called, and everything derived from the name |
//! | [`current`] | which session this process is |
//! | [`lock`] | the lock that says a session is open |
//! | [`store`] | the sessions on disk |
//! | [`replace`] | putting one session in place of a closed one, or not at all |
//! | [`statehome`] | where the state of every session lives |
//! | [`messages`] | what one program says to another |
//! | [`manager`] | how an editor sees that the Manager runs |
//! | [`identity`] | claiming and giving up an application ID while running |
//! | [`platform`] | how one operating system does its part of the above |
//!
//! It knows of no window and nothing about what a session saves beyond its name.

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

pub use current::{current, set_current};
pub use name::{NameError, SessionName};

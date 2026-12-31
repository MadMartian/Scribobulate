//! What one of the application's programs says to another, and how it reaches it.
//!
//! Over a channel of the user's own ([`platform::rendezvous`]) the Manager listens. A
//! [`Request`] is one line each way: a Manager just started that finds it is not the one
//! asks it to look at the sessions again. An editor instead keeps its connection ([`Address::join`]): it [`Say`]s
//! lines and the Manager [`Tell`]s it lines until either side ends. A line this build does
//! not know is dropped, so a newer program and an older one do each other no harm.
//!
//! **No free text crosses.** A line holds fixed words, versions, numbers and a session's
//! name, which its rules bound, each message has one spelling, and whatever is spelled otherwise is refused.

use std::io;
use std::path::Path;

use crate::name::fnv1a;
use crate::platform::{self, rendezvous};

mod lines;
mod vocabulary;

pub(crate) use lines::Lines;
pub use vocabulary::{
    Consent, FrontToken, Moment, NotRenamed, Notice, Reason, Say, Tell, Version, Who,
};

pub use rendezvous::{Leaving, Listener};

/// The name the Manager is found by. No session's application ID can equal it, since a
/// session's key holds no hyphen.
pub const MANAGER_ID: &str = "com.extollit.scribobulate.session-manager";

/// No message is longer than this, newline included.
pub const MAX_MESSAGE_BYTES: usize = 256;

/// What the Manager is asked. Each is one line: the version, the verb, and a newline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Look at the sessions again.
    Look,
}

impl Request {
    pub(crate) fn line(self) -> &'static str {
        match self {
            Self::Look => "scrib 1 look\n",
        }
    }

    pub(crate) fn parse(line: &str) -> Option<Self> {
        (line == Self::Look.line()).then_some(Self::Look)
    }
}

/// The answer to a request that was taken, and to a join that was accepted.
pub const TAKEN: &str = "ok 1\n";

/// What the first line of a connection asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Opening {
    Request(Request),
    Join(Who),
}

impl Opening {
    pub(crate) fn parse(line: &str) -> Option<Self> {
        match Request::parse(line) {
            Some(request) => Some(Self::Request(request)),
            None => match Say::parse(line)? {
                Say::Join(who) => Some(Self::Join(who)),
                _ => None,
            },
        }
    }
}

/// What the Manager hears from one editor.
#[derive(Debug, PartialEq, Eq)]
pub enum FromEditor {
    Said(Say),
    /// A line that is not understood, which is dropped.
    Refused,
    /// The connection is over. Nothing follows.
    Gone,
}

/// What an editor hears from the Manager.
#[derive(Debug, PartialEq, Eq)]
pub enum FromManager {
    /// The join was accepted.
    Joined,
    Told(Tell),
    /// A line that is not understood, which is dropped.
    Refused,
    /// The connection is over. Nothing follows.
    Gone,
}

/// What takes the lines of an editor that has joined, on a thread that is that editor's.
pub type Hearer = Box<dyn FnMut(FromEditor) + Send>;

/// The Manager's end of one editor's connection. Dropping it ends the connection.
#[derive(Debug)]
pub struct Editor(pub(crate) rendezvous::Peer);

impl Editor {
    /// Say `tell` to this editor, without ever waiting. An error ends the connection: the
    /// editor has gone, or has stopped reading.
    pub fn tell(&self, tell: &Tell) -> io::Result<()> {
        self.0.send(&tell.line())
    }

    /// Whether this editor runs as administrator, as the system says of the connection and
    /// never as the editor does. Only Windows has such an editor.
    pub fn is_elevated(&self) -> bool {
        self.0.is_elevated()
    }
}

/// An editor's end of its connection. Dropping it ends the connection.
#[derive(Debug)]
pub struct Link(rendezvous::Link);

impl Link {
    /// Say `say`, without ever waiting. An error means the connection is of no more use.
    pub fn say(&self, say: &Say) -> io::Result<()> {
        self.0.send(&say.line())
    }
}

/// What tells the meeting place of one state folder's Manager from another's.
pub(crate) fn tag_of(app_state: &Path) -> String {
    format!("{:08x}", fnv1a(app_state.as_os_str().as_encoded_bytes()))
}

/// Where the Manager of one state folder is: a user with two state homes has two, each
/// watching its own sessions.
#[derive(Debug)]
pub struct Address(rendezvous::Address);

impl Address {
    /// The Manager that looks after the sessions under `app_state`, or `None` when the
    /// system cannot say where it would be.
    pub fn of(app_state: &Path) -> Option<Self> {
        platform::rendezvous_of(app_state).map(Self)
    }

    /// Become the Manager; `None` when there is one already.
    pub fn elect(&self) -> std::io::Result<Option<Listener>> {
        self.0.elect()
    }

    /// Open a lasting connection to the Manager, as the editor `who`, waiting for nothing.
    /// What the Manager says is given to `hear` from the thread-default main context,
    /// [`FromManager::Joined`] first.
    pub fn join(
        &self,
        who: Who,
        hear: impl FnMut(FromManager) + Send + 'static,
    ) -> io::Result<Link> {
        self.0.join(&Say::Join(who).line(), hear).map(Link)
    }

    /// Ask the Manager to look, and wait for it to say it will.
    pub fn look(&self) -> std::io::Result<()> {
        self.0.send(Request::Look.line())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_lines_this_build_knows_are_requests() {
        assert_eq!(Request::parse(Request::Look.line()), Some(Request::Look));
        for line in ["", "scrib 1 look", "scrib 2 look\n", "scrib 1 stop\n"] {
            assert_eq!(Request::parse(line), None, "{line:?}");
        }
    }

    /// Mutation: any line `Say` knows taken as an opening.
    #[test]
    fn only_a_request_or_a_join_opens_a_connection() {
        assert_eq!(
            Opening::parse("scrib 1 look\n"),
            Some(Opening::Request(Request::Look))
        );
        assert_eq!(
            Opening::parse("scrib 1 join everyday\n"),
            Some(Opening::Join(Who::Everyday))
        );
        assert_eq!(Opening::parse("scrib 1 front\n"), None);
        assert_eq!(Opening::parse("ok 1\n"), None);
    }
}

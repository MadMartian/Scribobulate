//! What one of the application's programs says to another, and how it reaches it.
//!
//! One line each way, over a channel of the user's own ([`platform::rendezvous`]): the
//! Manager listens, and a Manager just started that finds it is not the one asks it to
//! look at the sessions again. An update about to replace the Manager asks it to leave. A
//! line this build does not know gets no answer, so a newer program and an older Manager
//! do each other no harm.

use std::path::Path;

use crate::name::fnv1a;
use crate::platform::{self, rendezvous};

pub use rendezvous::Listener;

/// The name the Manager is found by. No session's application ID can equal it, since a
/// session's key holds no hyphen.
pub const MANAGER_ID: &str = "com.extollit.scribobulate.session-manager";

/// No message is longer than this, and no more of one is read.
pub const MAX_MESSAGE_BYTES: u64 = 256;

/// What the Manager is asked. Each is one line: the version, the verb, and a newline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Look at the sessions again.
    Look,
    /// End: the program is about to be replaced.
    Leave,
}

impl Request {
    pub(crate) fn line(self) -> &'static str {
        match self {
            Self::Look => "scrib 1 look\n",
            Self::Leave => "scrib 1 leave\n",
        }
    }

    pub(crate) fn parse(line: &str) -> Option<Self> {
        [Self::Look, Self::Leave]
            .into_iter()
            .find(|request| request.line() == line)
    }
}

/// The answer to a message that was taken.
pub const TAKEN: &str = "ok 1\n";

/// What tells the meeting place of one state folder's Manager from another's.
pub(crate) fn tag_of(app_state: &Path) -> String {
    format!("{:08x}", fnv1a(app_state.as_os_str().as_encoded_bytes()))
}

/// Where the Manager of one state folder is: a user with two state homes has two, each
/// watching its own sessions.
#[derive(Debug)]
pub struct Address(rendezvous::Address);

impl Address {
    /// The Manager that looks after the sessions under `app_state`, or `None` when this
    /// system offers no private place to meet in.
    pub fn of(app_state: &Path) -> Option<Self> {
        platform::rendezvous_of(app_state).map(Self)
    }

    /// Become the Manager; `None` when there is one already.
    pub fn elect(&self) -> std::io::Result<Option<Listener>> {
        self.0.elect()
    }

    /// Ask the Manager to look, and wait for it to say it will.
    pub fn look(&self) -> std::io::Result<()> {
        self.0.send(Request::Look.line())
    }

    /// Ask the Manager to end, and wait for it to say it will.
    pub fn leave(&self) -> std::io::Result<()> {
        self.0.send(Request::Leave.line())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_lines_this_build_knows_are_requests() {
        for request in [Request::Look, Request::Leave] {
            assert_eq!(Request::parse(request.line()), Some(request));
        }
        for line in ["", "scrib 1 look", "scrib 2 look\n", "scrib 1 stop\n"] {
            assert_eq!(Request::parse(line), None, "{line:?}");
        }
    }
}

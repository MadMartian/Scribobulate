//! What the updater may not know of the application that runs it, handed to it.

use std::path::PathBuf;

/// What the application tells the updater about itself.
#[derive(Clone, Copy)]
pub struct Host {
    /// The application id an installer's bundle must carry.
    pub app_id: &'static str,
    /// The folder downloads are kept under. **Asked each time it is needed.**
    pub state_directory: fn() -> Option<PathBuf>,
    /// The largest installer that is downloaded or opened, in bytes.
    pub installer_limit: u64,
    /// The switch that starts the application as a named session.
    pub session_switch: &'static str,
    /// The name of the session this process is, if it is a named one.
    pub current_session: fn() -> Option<&'static str>,
    /// `raw` as a session's name, or `None` if the application takes no such name.
    pub session_name: fn(&str) -> Option<String>,
}

impl Host {
    /// The session named `raw`, under the application's own rule for names.
    pub fn session(&self, raw: &str) -> Option<SessionName> {
        (self.session_name)(raw).map(SessionName)
    }

    /// The session this process is.
    pub(crate) fn current(&self) -> Option<SessionName> {
        (self.current_session)().map(|name| SessionName(name.to_owned()))
    }
}

/// A session's name, which the application's own rule has passed: it is put on a command
/// line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionName(String);

impl SessionName {
    /// The name as the reader wrote it.
    pub fn shown(&self) -> &str {
        &self.0
    }
}

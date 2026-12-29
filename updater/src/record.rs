//! What an update check remembers between runs. The application keeps it.

/// What is remembered about updates (TDD §32), app-wide: one application, one answer.
/// Every field is written the moment it changes (`app::update`), through
/// the application's session.
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq, Clone, Debug, Default)]
#[serde(default)]
pub struct UpdateSession {
    /// Whether the application may check by itself. Off until the reader says yes.
    pub automatic: bool,
    /// Whether the first-time question has been on screen, or answered on the Help menu.
    pub asked: bool,
    /// Whether a version that can ask has been launched before: the question waits for
    /// the second launch.
    pub launched: bool,
    /// When a check last had an answer, in seconds since 1970.
    pub last_check: Option<i64>,
    /// The version the reader chose to skip.
    pub skipped: Option<String>,
    /// The newest version the project's own information ever named.
    pub newest: Option<String>,
}

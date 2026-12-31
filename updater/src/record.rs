//! What an update check remembers between runs. The session manager keeps it; an editor
//! only looks at it, for the choice to show while it has no Manager to tell it.

use std::io::{self, Read};
use std::path::Path;

/// More than a record or a session file ever holds.
const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// What is remembered about updates (TDD §32), app-wide: one application, one answer.
/// Every field is written the moment it changes (`manager/src/record.rs`).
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

/// Whether the record at `path` has automatic checks on, or `None` where it says nothing:
/// there is none, or it cannot be read.
pub fn recorded_choice(path: &Path) -> Option<bool> {
    let text = read_record(path).ok().flatten()?;
    let saved: UpdateSession = toml::from_str(&text).ok()?;
    Some(saved.automatic)
}

/// The text of the file at `path`, or `None` when there is none.
pub fn read_record(path: &Path) -> io::Result<Option<String>> {
    // Not a pipe or a device, which reading would wait on.
    match std::fs::metadata(path) {
        Ok(file) if file.is_file() => {}
        Ok(_) => return Err(io::Error::other("it is not a file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES)
        .read_to_string(&mut text)?;
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 33.18. Mutation: a record that does not read taken for a choice of off.
    #[test]
    fn a_choice_is_known_only_from_a_record_that_reads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updates.toml");
        assert_eq!(recorded_choice(&path), None, "no record");
        for (text, choice) in [
            ("automatic = true\nasked = true\n", Some(true)),
            ("automatic = false\nasked = true\n", Some(false)),
            ("", Some(false)),
            ("automatic = perhaps", None),
        ] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(recorded_choice(&path), choice, "{text:?}");
        }
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert_eq!(recorded_choice(&path), None, "not text");
        assert_eq!(recorded_choice(dir.path()), None, "not a file");
    }
}

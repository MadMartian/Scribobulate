//! Every session that was open when an update told them to close, under the names their
//! readers typed: `restart.toml` in the everyday session's state folder (SCHEMA § The
//! sessions to start again). Written before anyone is told to close, removed when the
//! update is called off, and read by the next Manager elected there.
//!
//! **It is removed before anything is started**, so that a crash cannot repeat it, and one
//! that cannot be removed starts nothing.

use std::io;
use std::path::Path;

use sessions::SessionName;

const LOG_TARGET: &str = "scribobulate::manager";
const LIST: &str = "restart.toml";

/// An older list is of an update nobody is waiting on any more.
const MAX_AGE_SECS: i64 = 60 * 60;

/// More sessions than a list is taken to name.
const MAX_SESSIONS: usize = 64;

/// A session: `None` is the everyday one.
pub(crate) type Session = Option<SessionName>;

/// Save `sessions` as of `unix_now`. No sessions, no file.
pub(crate) fn save(app_state: &Path, sessions: &[Session], unix_now: i64) -> io::Result<()> {
    if sessions.is_empty() {
        return remove(app_state);
    }
    let names = sessions
        .iter()
        .flatten()
        .map(|name| toml::Value::from(name.shown()))
        .collect::<Vec<_>>();
    let mut list = toml::Table::new();
    list.insert("at".to_owned(), unix_now.into());
    list.insert(
        "everyday".to_owned(),
        sessions.iter().any(Option::is_none).into(),
    );
    list.insert("sessions".to_owned(), names.into());
    let path = app_state.join(LIST);
    support::atomic_io::write_atomic(&path, &list.to_string())?;
    // The folder is the user's alone already; the file says so too.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub(crate) fn remove(app_state: &Path) -> io::Result<()> {
    match std::fs::remove_file(app_state.join(LIST)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The sessions to start, the list removed. Empty when there is none to go by.
pub(crate) fn take(app_state: &Path, unix_now: i64) -> Vec<Session> {
    let text = match crate::record::read(&app_state.join(LIST)) {
        Ok(Some(text)) => Ok(text),
        Ok(None) => return Vec::new(),
        Err(e) => Err(e),
    };
    if let Err(e) = remove(app_state) {
        log::warn!(target: LOG_TARGET, "cannot remove the list of sessions to start: {e}");
        return Vec::new();
    }
    match text {
        Ok(text) => listed(&text, unix_now),
        Err(e) => {
            log::warn!(target: LOG_TARGET, "cannot read the list of sessions to start: {e}");
            Vec::new()
        }
    }
}

/// What `text` names, if it is recent: at most [`MAX_SESSIONS`], each once. What no session
/// may be called is left out.
fn listed(text: &str, unix_now: i64) -> Vec<Session> {
    let Ok(list) = text.parse::<toml::Table>() else {
        log::warn!(target: LOG_TARGET, "the list of sessions to start is damaged");
        return Vec::new();
    };
    let at = list.get("at").and_then(toml::Value::as_integer);
    let is_recent =
        at.is_some_and(|at| unix_now.saturating_sub(at).unsigned_abs() <= MAX_AGE_SECS as u64);
    if !is_recent {
        log::info!(target: LOG_TARGET, "the list of sessions to start is too old");
        return Vec::new();
    }
    let everyday = list.get("everyday").and_then(toml::Value::as_bool) == Some(true);
    let named = list
        .get("sessions")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
        .filter_map(|name| SessionName::parse(name).ok())
        .map(Some);
    let mut seen = std::collections::BTreeSet::new();
    everyday
        .then_some(None)
        .into_iter()
        .chain(named)
        .filter(|session| seen.insert(session.as_ref().map(|name| name.key().to_owned())))
        .take(MAX_SESSIONS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000_000;

    fn name(raw: &str) -> Session {
        SessionName::parse(raw).ok()
    }

    fn keys(sessions: &[Session]) -> Vec<Option<&str>> {
        sessions
            .iter()
            .map(|session| session.as_ref().map(SessionName::key))
            .collect()
    }

    /// TDD 32.34. Mutations: the list kept once read; the hour's limit dropped or moved.
    #[test]
    fn a_list_is_read_once_and_only_within_the_hour() {
        let dir = tempfile::tempdir().unwrap();
        for (age, expected) in [
            (0, vec![None, Some("work")]),
            (MAX_AGE_SECS, vec![None, Some("work")]),
            (MAX_AGE_SECS + 1, Vec::new()),
            (-MAX_AGE_SECS - 1, Vec::new()),
        ] {
            save(dir.path(), &[None, name("Work")], NOW).unwrap();
            assert_eq!(keys(&take(dir.path(), NOW + age)), expected, "{age}");
            assert!(!dir.path().join(LIST).exists(), "{age}");
            assert!(take(dir.path(), NOW).is_empty());
        }
    }

    /// TDD 32.34. Mutation: a name taken as it stands.
    #[test]
    fn what_no_session_may_be_called_is_left_out() {
        let text = format!(
            "at = {NOW}\nsessions = [\"../x\", \"a/b\", \"--new-instance\", \"x \", \"\", \"Vet Notes\", 3]\n"
        );
        let names = listed(&text, NOW);
        assert_eq!(names, [name("Vet Notes")]);
        assert!(listed("sessions = [\"home\"]", NOW).is_empty());
        assert!(listed("at = ", NOW).is_empty());
    }

    /// TDD 32.34. Mutations: a session named twice started twice; a list without end.
    #[test]
    fn a_list_names_each_session_once_and_no_more_than_64() {
        let many: String = (0..100).map(|n| format!("\"s{n:03}\", ")).collect();
        let text = format!("at = {NOW}\nsessions = [\"Work\", \"work\", {many}]\n");
        let names = listed(&text, NOW);
        assert_eq!(names.len(), MAX_SESSIONS);
        assert_eq!(keys(&names[..2]), [Some("work"), Some("s000")]);
    }

    /// TDD 32.34. Mutation: an older update's list left where this one has none to write.
    #[test]
    fn saving_no_session_leaves_no_older_list() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &[name("work")], NOW).unwrap();
        save(dir.path(), &[], NOW).unwrap();
        assert!(take(dir.path(), NOW).is_empty());
    }

    /// TDD 32.34: or every Manager after this one would start them again. Mutation: start
    /// them all the same.
    #[cfg(unix)]
    #[test]
    fn a_list_that_cannot_be_removed_starts_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mode = |mode| {
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        };
        save(dir.path(), &[None, name("work")], NOW).unwrap();
        mode(0o500);
        let taken = take(dir.path(), NOW);
        let is_left = dir.path().join(LIST).exists();
        mode(0o700);
        if !is_left {
            println!("SKIPPED [32.34 removal]: this system removes from a read-only folder");
            return;
        }
        assert!(taken.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn the_list_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &[None], NOW).unwrap();
        let mode = std::fs::metadata(dir.path().join(LIST))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
    }
}

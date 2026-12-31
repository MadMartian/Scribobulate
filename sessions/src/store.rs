//! The sessions on disk: one folder per named session under [`INSTANCES_DIR`], called by
//! its key. `app_state` below is the everyday session's state folder.
//!
//! A folder that holds nothing but the locks and what was logged is no session, whoever holds
//! them: a start that was refused or crashed leaves that much, and so may a session that was
//! renamed or deleted. One in which a session was being replaced when its process crashed
//! holds the one it settles to
//! ([`crate::replace`]).
//!
//! Reading here creates, changes and locks nothing beyond the instant [`is_open`] asks. Of
//! a session file only `name` is read, the session's name as typed (SCHEMA § The session's
//! name); the rest of the file is the editor's.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::lock::{is_open, is_owned};
use crate::name::{state_dir_for, SessionName, INSTANCES_DIR};
use crate::{contents, replace};

/// The session file in a session's state folder.
pub(crate) const SESSION_FILE: &str = "session.toml";

/// No session file is near this long; one that is, is not read for its name.
const MAX_SESSION_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// A named session found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// The name as it was typed, or as the folder spells it, in lower case.
    pub name: SessionName,
    /// Whether a process owns it now.
    pub open: bool,
}

/// The named sessions under `app_state`, sorted by key. A folder whose name is no key, one
/// that is no session, and anything that is not a folder, is left out.
pub fn list(app_state: &Path) -> io::Result<Vec<Stored>> {
    let mut found = Vec::new();
    for (keyed, path) in folders(app_state)? {
        let open = is_open(&path).unwrap_or_else(|e| {
            // Not known to be closed, so nothing may treat it as if it were.
            log::warn!("cannot tell whether {} is open: {e}", path.display());
            true
        });
        // An editor writes its log before it has saved anything.
        if !(is_session(&path) || (open && holds_a_log(&path))) {
            continue;
        }
        found.push(Stored {
            name: typed_name(&path, &keyed).unwrap_or(keyed),
            open,
        });
    }
    found.sort_by(|a, b| a.name.key().cmp(b.name.key()));
    Ok(found)
}

/// Every entry under `app_state` called by a session's key, with that name, in no order.
/// It may be no session yet: a process can hold the locks of one that nothing has been
/// saved in, which is what the Manager must not miss.
pub fn folders(app_state: &Path) -> io::Result<Vec<(SessionName, PathBuf)>> {
    let entries = match std::fs::read_dir(app_state.join(INSTANCES_DIR)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let keyed = path
            .file_name()
            .and_then(|folder| folder.to_str())
            .and_then(SessionName::from_key);
        if let Some(keyed) = keyed {
            found.push((keyed, path));
        }
    }
    Ok(found)
}

/// Whether the named session `name` is on disk.
pub fn exists(app_state: &Path, name: &SessionName) -> bool {
    is_session(&folder(app_state, name))
}

fn holds_a_log(folder: &Path) -> bool {
    replace::entries(folder).is_ok_and(|entries| {
        let mut names = entries.iter().filter_map(|entry| entry.file_name());
        names.any(support::forensics::is_forensic_file)
    })
}

/// Whether `folder` holds anything of a session: something besides its locks, its log and
/// its crash reports. One that cannot be read is taken to.
pub(crate) fn is_session(folder: &Path) -> bool {
    if let Some(is_one) = replace::holds_a_session_unsettled(folder) {
        return is_one;
    }
    holds_a_session(
        std::fs::read_dir(folder)
            .map(|entries| entries.map(|entry| entry.map(|entry| entry.path()))),
    )
}

/// [`is_session`], of the entries a folder was read to hold.
fn holds_a_session<I>(entries: io::Result<I>) -> bool
where
    I: Iterator<Item = io::Result<PathBuf>>,
{
    let is_nothing = |entry: PathBuf| {
        replace::is_not_the_sessions(entry.file_name().unwrap_or_default())
            || !contents::is_something(&entry)
    };
    match entries {
        // An entry that cannot be read is something of a session too.
        Ok(mut entries) => entries.any(|entry| !entry.is_ok_and(is_nothing)),
        Err(e) => !matches!(
            e.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ),
    }
}

/// The state folder of `name` under `app_state`.
pub fn folder(app_state: &Path, name: &SessionName) -> PathBuf {
    state_dir_for(app_state.to_owned(), Some(name))
}

/// Whether an editor holds any session under `app_state` as its own. Where that cannot be
/// told, one does.
pub fn is_any_owned(app_state: &Path) -> bool {
    is_owned(app_state)
        || folders(app_state).map_or(true, |all| all.iter().any(|(_, folder)| is_owned(folder)))
}

/// The line that begins a named session's file, with its name as typed. A top-level key, so
/// it comes before the first table.
pub fn name_line(name: &SessionName) -> String {
    format!("name = {}\n", toml::Value::from(name.shown()))
}

/// The name the session file in `folder` records, if it is a spelling of `keyed`.
fn typed_name(folder: &Path, keyed: &SessionName) -> Option<SessionName> {
    #[derive(serde::Deserialize)]
    struct Named {
        name: Option<String>,
    }
    let path = folder.join(SESSION_FILE);
    // Not a pipe or a device, which reading would wait on.
    if !std::fs::metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(&path)
        .ok()?
        .take(MAX_SESSION_FILE_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    let named: Named = toml::from_str(&text).ok()?;
    SessionName::parse(&named.name?)
        .ok()
        .filter(|name| name.key() == keyed.key())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock::SessionLock;

    fn name(raw: &str) -> SessionName {
        SessionName::parse(raw).expect("a valid name")
    }

    /// Mutations: the everyday session, or a named one, not looked at.
    #[test]
    fn any_session_an_editor_holds_is_noticed() {
        let state = tempfile::tempdir().unwrap();
        assert!(!is_any_owned(state.path()));
        for folder in [
            state.path().to_owned(),
            folder(state.path(), &name("Vet notes")),
        ] {
            let held = SessionLock::claim(&folder).unwrap();
            assert!(is_any_owned(state.path()), "{folder:?}");
            drop(held);
            assert!(!is_any_owned(state.path()), "{folder:?}");
        }
    }

    /// Every path under `root`, with each file's bytes; of a lock only its length, since
    /// Windows lets nobody read one that is held.
    fn tree(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        let mut out = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    out.push((path.clone(), None));
                    pending.push(path);
                } else if path.ends_with("open.lock") {
                    let length = std::fs::metadata(&path).unwrap().len();
                    out.push((path, Some(length.to_le_bytes().to_vec())));
                } else {
                    out.push((path.clone(), Some(std::fs::read(&path).unwrap())));
                }
            }
        }
        out.sort();
        out
    }

    /// TDD 33.25: a start that was refused or crashed leaves no session. Mutation: a log
    /// taken for something saved.
    #[test]
    fn a_folder_holding_only_what_was_logged_is_no_session() {
        let state = tempfile::tempdir().unwrap();
        let name = name("Vet notes");
        let folder = folder(state.path(), &name);
        std::fs::create_dir_all(&folder).unwrap();
        for file in [
            "open.lock",
            "scribobulate.log",
            "scribobulate.log.1",
            "crash-20260729T015439Z-1.log",
            "crash-last-seen",
        ] {
            std::fs::write(folder.join(file), "").unwrap();
        }
        assert!(!exists(state.path(), &name));
        assert_eq!(list(state.path()).unwrap(), []);
        std::fs::write(folder.join(SESSION_FILE), "").unwrap();
        assert!(exists(state.path(), &name));
    }

    /// TDD 8.21: names as typed where the session file has one, open ones marked, and
    /// what is no session left alone and unchanged.
    #[test]
    fn the_sessions_on_disk_are_listed_and_nothing_is_touched() {
        let state = tempfile::tempdir().unwrap();
        assert_eq!(list(state.path()).unwrap(), []);
        let instances = state.path().join(INSTANCES_DIR);
        let folder_of = |key: &str| {
            let folder = instances.join(key);
            std::fs::create_dir_all(&folder).unwrap();
            folder
        };
        std::fs::write(
            folder_of("vet_snotes").join(SESSION_FILE),
            "name = \"Vet Notes\"\npreview_theme = \"sepia\"\n[[windows]]\n",
        )
        .unwrap();
        // Written before names were recorded, hand-damaged, and naming another session.
        std::fs::write(folder_of("work").join(SESSION_FILE), "").unwrap();
        std::fs::write(folder_of("_2024").join(SESSION_FILE), "name = [").unwrap();
        std::fs::write(folder_of("home").join(SESSION_FILE), "name = \"Other\"").unwrap();
        // No session: not a key, and not a folder.
        folder_of("Not A Key");
        // No session either: nothing in it, or nothing but a lock.
        folder_of("empty");
        std::fs::write(folder_of("locked").join("open.lock"), "").unwrap();
        std::fs::write(instances.join("stray"), "").unwrap();
        // A lock that cannot be asked about: not known to be closed.
        std::fs::write(folder_of("unknown").join(SESSION_FILE), "").unwrap();
        std::fs::create_dir(folder_of("unknown").join("open.lock")).unwrap();
        let held = SessionLock::claim(&instances.join("work")).unwrap();

        let before = tree(state.path());
        let listed: Vec<(String, bool)> = list(state.path())
            .unwrap()
            .into_iter()
            .map(|s| (s.name.shown().to_owned(), s.open))
            .collect();
        assert_eq!(
            listed,
            [
                ("2024".to_owned(), false),
                ("home".to_owned(), false),
                ("unknown".to_owned(), true),
                ("Vet Notes".to_owned(), false),
                ("work".to_owned(), true),
            ]
        );
        assert_eq!(tree(state.path()), before);
        drop(held);
    }

    /// TDD 8.23: what cannot be read is taken for a session. Mutation: an error, of the
    /// folder or of an entry, read as none.
    #[test]
    fn what_cannot_be_read_is_taken_for_a_session() {
        type Names = std::vec::IntoIter<io::Result<PathBuf>>;
        let unread = |kind: io::ErrorKind| holds_a_session::<Names>(Err(kind.into()));
        assert!(unread(io::ErrorKind::PermissionDenied));
        assert!(!unread(io::ErrorKind::NotFound));
        let entry = vec![Err(io::ErrorKind::Other.into())];
        assert!(holds_a_session(Ok(entry.into_iter())));
    }

    /// TDD 8.22: what a claim leaves in an empty folder makes no session of it.
    #[test]
    fn a_session_exists_when_its_folder_holds_more_than_locks() {
        let state = tempfile::tempdir().unwrap();
        assert!(!exists(state.path(), &name("Vet notes")));
        let vet = folder(state.path(), &name("Vet notes"));
        let claimed = SessionLock::claim(&vet).unwrap().expect("free");
        assert!(!exists(state.path(), &name("Vet notes")), "claimed only");
        std::fs::write(vet.join(SESSION_FILE), "").unwrap();
        drop(claimed);
        assert!(exists(state.path(), &name("vet NOTES")));
        assert!(!exists(state.path(), &name("vet_notes")));
    }

    /// TDD 33.11: what a renamed or deleted session leaves behind of its log is no session,
    /// while an open one that has written nothing else yet is one. Mutations: the log taken
    /// for a session; the open one left out.
    #[test]
    fn a_log_makes_no_session_of_a_closed_folder() {
        let state = tempfile::tempdir().unwrap();
        let vet = folder(state.path(), &name("Vet notes"));
        std::fs::create_dir_all(vet.join(crate::swapfile::SWAP_DIR_NAME)).unwrap();
        std::fs::write(vet.join("scribobulate.log"), "x").unwrap();
        assert!(!exists(state.path(), &name("Vet notes")));
        assert_eq!(list(state.path()).unwrap(), []);
        let held = SessionLock::claim(&vet).unwrap();
        let listed = list(state.path()).unwrap();
        assert!(matches!(&listed[..], [one] if one.open), "{listed:?}");
        drop(held);
    }
}

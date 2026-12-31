//! Creating, renaming and deleting a session that no process has open (TDD 33.11), for the
//! session manager. Each does its work under the lock of every session it touches, so that
//! an editor either has the session open already, or waits, before it reads anything, until
//! it can find it as it is afterwards (the application's `session::hold`).
//!
//! | | How a crash is survived |
//! |---|---|
//! | [`create`] | the session file is written whole or not at all; a folder without it is no session |
//! | [`rename`] | all of the session is moved aside in its folder, and one rename takes it to the other |
//! | [`delete`] | all of it is moved aside, and one rename makes that rubbish |
//!
//! What a crash leaves is whole under one name, or gone, whoever looks; [`tidy`] clears away
//! what is left over. The steps are those of [`crate::replace`], as is what a session holds
//! ([`crate::contents`]).
//!
//! **No link is followed out of the sessions' folder.** A session whose own folder is a link
//! is left alone, and one inside it is moved and removed as a link.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::contents::{self, CONTENTS};
use crate::lock::SessionLock;
use crate::name::SessionName;
use crate::replace::{self, Replacement};
use crate::store::{self, SESSION_FILE};

/// Why a session is as it was.
#[derive(Debug)]
pub enum Unaltered {
    /// There is a session of the new name, or a process has it open.
    NameTaken,
    /// A process has the session open.
    Open,
    /// There is no such session any more.
    Gone,
    /// Its folder is a link.
    Linked,
    /// A separate copy that still runs works in it.
    Shared,
    /// It holds the unsaved work of this many documents, more than the reader was told of.
    Unsaved(usize),
    Failed(io::Error),
}

impl From<io::Error> for Unaltered {
    fn from(e: io::Error) -> Self {
        Self::Failed(e)
    }
}

impl fmt::Display for Unaltered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NameTaken => write!(f, "the name is in use"),
            Self::Open => write!(f, "it is open"),
            Self::Gone => write!(f, "it is no longer there"),
            Self::Linked => write!(f, "its folder is a link"),
            Self::Shared => write!(f, "another copy works in it"),
            Self::Unsaved(count) => write!(f, "it holds unsaved work in {count} documents"),
            Self::Failed(e) => write!(f, "{e}"),
        }
    }
}

/// A session of `name`, with no windows yet.
pub fn create(app_state: &Path, name: &SessionName) -> Result<(), Unaltered> {
    let (folder, _lock) = claim_free(app_state, name)?;
    // `windows`: without it an editor takes the file for one of its first version's.
    let text = store::name_line(name) + "windows = []\n";
    write_file(&folder, &text)?;
    Ok(())
}

/// Call the closed session `from` by the name `to`.
pub fn rename(app_state: &Path, from: &SessionName, to: &SessionName) -> Result<(), Unaltered> {
    let (old, lock) = claim_closed(app_state, from)?;
    if from.key() == to.key() {
        respell(&old, to)?;
        return Ok(());
    }
    let (new, _new_lock) = claim_free(app_state, to)?;
    move_to(&old, &new, |_| Ok(()))?;
    if let Err(e) = respell(&new, to) {
        log::warn!("the renamed session shows its name in small letters: {e}");
    }
    take_traces(&old, Some(&new));
    lock.leave_nothing(&old);
    Ok(())
}

/// Delete the closed session `name`, of whose unsaved work the reader knows of `known`
/// documents. The documents themselves are elsewhere, and are not touched.
pub fn delete(app_state: &Path, name: &SessionName, known: usize) -> Result<(), Unaltered> {
    let (folder, lock) = claim_closed(app_state, name)?;
    let unsaved = contents::unsaved_documents(&folder);
    if unsaved > known {
        return Err(Unaltered::Unsaved(unsaved));
    }
    let aside = soon(|| Replacement::begin(&folder, CONTENTS))?;
    aside.commit()?;
    aside.finish();
    // It is no session from here on. What cannot be removed now is `tidy`'s.
    take_traces(&folder, None);
    if let Err(e) = contents::settle(&folder) {
        log::warn!("a deleted session cannot be cleared away yet: {e}");
    }
    lock.leave_nothing(&folder);
    Ok(())
}

/// Where [`move_to`] has got to, for whoever moves a session that is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// All of it is aside, still in its old folder.
    Aside,
    /// It is the new folder's, and nothing takes that back.
    Given,
}

/// Move the session in `old` into `new`, which holds none, both settled and both locked by
/// the caller. `reached` runs after each step; its error, like any before
/// [`Given`](Moved::Given), leaves the session where it was. After that only the log tells
/// of a failure, and the session is put in order by its next start.
pub fn move_to(
    old: &Path,
    new: &Path,
    reached: impl Fn(Moved) -> io::Result<()>,
) -> io::Result<()> {
    let aside = soon(|| Replacement::begin(old, CONTENTS))?;
    reached(Moved::Aside)?;
    aside.give_to(new)?;
    if let Err(e) = reached(Moved::Given).and_then(|()| soon(|| contents::settle(new))) {
        log::warn!("the renamed session is put in order by its next start: {e}");
    }
    Ok(())
}

/// Do `step`, which leaves everything as it was when it fails, trying again for a moment: on
/// Windows a virus scanner may have one of the files open, and an editor that is renamed
/// goes on in its new folder at once.
pub fn soon<T>(mut step: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    const TRIES: u32 = 10;
    const PAUSE: std::time::Duration = std::time::Duration::from_millis(50);
    for _ in 1..TRIES {
        if let Ok(done) = step() {
            return Ok(done);
        }
        std::thread::sleep(PAUSE);
    }
    step()
}

/// Rid the session's folder `old` of what is no part of a session: its log and its crash
/// reports, which go to `new` if there is one, and its folder of recovery copies, if none
/// is left in it.
pub fn take_traces(old: &Path, new: Option<&Path>) {
    let entries = replace::entries(old).unwrap_or_default();
    let names = entries
        .iter()
        .filter_map(|entry| Some((entry, entry.file_name()?)));
    for (entry, name) in names.filter(|(_, name)| support::forensics::is_forensic_file(name)) {
        let taken = match new {
            Some(new) => std::fs::rename(entry, new.join(name)),
            None => replace::remove(entry),
        };
        if let Err(e) = taken {
            log::warn!("a session's log is left behind: {e}");
        }
    }
    let _ = std::fs::remove_dir(old.join(crate::swapfile::SWAP_DIR_NAME));
}

/// Clear away what a crash left of a rename or a delete, in every session that is closed.
/// Never waits for one that is open.
pub fn tidy(app_state: &Path) {
    let folders = store::folders(app_state).unwrap_or_default();
    for (name, folder) in folders {
        if !replace::is_a_folder(&folder) || !replace::is_unsettled(&folder) {
            continue;
        }
        let Ok(Some(lock)) = SessionLock::claim(&folder) else {
            continue;
        };
        match contents::settle(&folder) {
            Ok(()) => log::info!("session {}: put in order after a crash", name.key()),
            Err(e) => {
                log::warn!("session {}: cannot be put in order: {e}", name.key());
                continue;
            }
        }
        if !store::is_session(&folder) {
            take_traces(&folder, None);
            lock.leave_nothing(&folder);
        }
    }
}

/// Write `name` as that of the session in `folder`, whose key it has. Fails while that is
/// not [settled](contents::settle): its file may be aside, and one made now would stand in
/// its place.
pub fn respell(folder: &Path, name: &SessionName) -> io::Result<()> {
    if replace::is_unsettled(folder) {
        return Err(io::Error::other("the session is not in order yet"));
    }
    let text = match std::fs::read_to_string(folder.join(SESSION_FILE)) {
        Ok(text) => text,
        // One that holds only recovery copies.
        Err(e) if e.kind() == io::ErrorKind::NotFound => "windows = []\n".to_owned(),
        Err(e) => return Err(e),
    };
    write_file(folder, &with_name(&text, name))
}

/// `text`, a session file, with `name` in place of the one it has. The rest is the editor's
/// and stays as it is, to the letter.
fn with_name(text: &str, name: &SessionName) -> String {
    // The editor writes the name on the first line, and `name` is no other key's beginning.
    let rest = match text.split_once('\n') {
        Some((first, rest)) if first.starts_with("name = ") => rest,
        _ => text,
    };
    store::name_line(name) + rest
}

fn write_file(folder: &Path, text: &str) -> io::Result<()> {
    support::atomic_io::write_atomic(&folder.join(SESSION_FILE), text)
}

/// A session's folder, its lock held, and nothing in it left undone.
type Claimed = (PathBuf, SessionLock);

/// The folder of the closed session `name`.
fn claim_closed(app_state: &Path, name: &SessionName) -> Result<Claimed, Unaltered> {
    let folder = store::folder(app_state, name);
    // Before a claim, which would make the folder.
    if !store::is_session(&folder) {
        return Err(Unaltered::Gone);
    }
    let lock = claim(&folder)?.ok_or(Unaltered::Open)?;
    if !store::is_session(&folder) {
        return Err(Unaltered::Gone);
    }
    if contents::is_shared(&folder) {
        return Err(Unaltered::Shared);
    }
    Ok((folder, lock))
}

/// The folder of `name`, for a session that is to be there.
fn claim_free(app_state: &Path, name: &SessionName) -> Result<Claimed, Unaltered> {
    let folder = store::folder(app_state, name);
    let lock = claim(&folder)?.ok_or(Unaltered::NameTaken)?;
    if store::is_session(&folder) {
        return Err(Unaltered::NameTaken);
    }
    Ok((folder, lock))
}

fn claim(folder: &Path) -> Result<Option<SessionLock>, Unaltered> {
    let is_a_link = || std::fs::symlink_metadata(folder).is_ok_and(|found| !found.is_dir());
    if is_a_link() {
        return Err(Unaltered::Linked);
    }
    let lock = SessionLock::claim(folder)?;
    if lock.is_some() {
        if is_a_link() {
            return Err(Unaltered::Linked);
        }
        contents::settle(folder)?;
    }
    Ok(lock)
}

#[cfg(test)]
mod tests;

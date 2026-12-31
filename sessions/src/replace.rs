//! Putting one session in place of another that is closed, in the closed one's folder, so
//! that it can be taken back whole until it is certain, even by a process that comes after a
//! crash. Giving a session another folder, and deleting one, are the same steps ended
//! otherwise ([`crate::alter`]).
//!
//! What the closed session holds is moved aside within its own folder. How far that has got
//! is the name of the folder it is moved to:
//!
//! | In the session's folder | The session there | [`settle`] |
//! |---|---|---|
//! | [`PART`] | the closed one, some of it moved aside, or one that came from another folder | moves that back, or in |
//! | [`UNDO`] | the closed one, all of it moved aside; the rest is the new one's | removes the rest, then as above |
//! | [`DONE`], and the file [`WHOLE`] | the new one | removes what was moved aside, then the file |
//! | [`DONE`] alone | the closed one, all of it moved aside: the new one was taken back | as for [`UNDO`] |
//!
//! Each folder is a rename from the one before, and each step of [`settle`] leaves one of these
//! states, so it can be stopped anywhere and run again. Taking a committed session back is the
//! removal of [`WHOLE`] and nothing more: a rename can be refused, by whoever has a file open in
//! the folder (Windows) or for want of space, and the closed session would then pass for one no
//! longer wanted. Everything here is for whoever holds
//! the session's lock, and [`settle`] comes before that session is read or replaced.
//!
//! What stays in place is the caller's to say ([`Contents`]), the locks apart: this module
//! knows nothing of what a session saves.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use crate::lock::is_lock_file;

const PART: &str = "save-as.part";
const UNDO: &str = "save-as.undo";
const DONE: &str = "save-as.done";
/// An empty file: the new session is whole and stands.
const WHOLE: &str = "save-as.whole";

/// What a session's folder holds that is not simply the session's.
#[derive(Clone, Copy)]
pub struct Contents {
    /// The one folder whose entries are asked about one by one, and which itself stays.
    pub divided: &'static str,
    /// Whether an entry, of the session's folder or of the divided one, is no part of the
    /// session and is left where it is.
    pub stays: fn(&Path) -> bool,
}

/// A closed session moved aside for another. Dropped before [`finish`](Self::finish), it is
/// put back, and what was written in its place is removed.
#[must_use]
pub struct Replacement {
    folder: PathBuf,
    contents: Contents,
    finished: bool,
}

impl Replacement {
    /// Move aside what the session in `folder` holds, which may be nothing, once an earlier
    /// replacement there is [settled](settle). On failure everything is back.
    pub fn begin(folder: &Path, contents: Contents) -> io::Result<Self> {
        settle(folder, contents)?;
        let part = folder.join(PART);
        support::privatedir::create_state_dir(&part)?;
        // From here on, put back when it is dropped.
        let replacement = Self {
            folder: folder.to_owned(),
            contents,
            finished: false,
        };
        for entry in entries(folder)? {
            if is_ours(&entry) || (contents.stays)(&entry) {
                continue;
            }
            let name = name_of(&entry);
            // Not a link: what it names is not the session's.
            if name == contents.divided && is_a_folder(&entry) {
                let aside = part.join(contents.divided);
                support::privatedir::create_state_dir(&aside)?;
                for inner in entries(&entry)? {
                    if !(contents.stays)(&inner) {
                        std::fs::rename(&inner, aside.join(name_of(&inner)))?;
                    }
                }
            } else {
                std::fs::rename(&entry, part.join(name))?;
            }
        }
        std::fs::rename(&part, folder.join(UNDO))?;
        Ok(replacement)
    }

    /// The session there is the new one from here on, whoever looks, and after a crash too.
    /// Until [`finish`](Self::finish) it can still be taken back.
    pub fn commit(&self) -> io::Result<()> {
        // First: without it the rename says that the new one was taken back.
        std::fs::File::create(self.folder.join(WHOLE))?;
        std::fs::rename(self.folder.join(UNDO), self.folder.join(DONE))
    }

    /// What was moved aside is the session in `to` from here on, whoever looks, and after a
    /// crash too: one rename takes it from the one folder to the other, so it is in exactly
    /// one of them at any moment. [`settle`] in `to` puts it in its place there. `to` holds
    /// no session, is [settled](settle), and its lock is the caller's too. On failure it is
    /// back where it was.
    pub fn give_to(mut self, to: &Path) -> io::Result<()> {
        std::fs::rename(self.folder.join(UNDO), to.join(PART))?;
        self.finished = true;
        Ok(())
    }

    /// Nothing takes it back any more. What was moved aside is left for [`settle`], which
    /// may take long over it.
    pub fn finish(mut self) {
        self.finished = true;
    }

    fn take_back(&self) -> io::Result<()> {
        if let Err(e) = remove_if_there(&self.folder.join(WHOLE)) {
            log::warn!("cannot say that a session was taken back: {e}");
            let done = self.folder.join(DONE);
            if exists(&done)? {
                std::fs::rename(&done, self.folder.join(UNDO))?;
            }
        }
        settle(&self.folder, self.contents)
    }
}

impl Drop for Replacement {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        if let Err(e) = self.take_back() {
            log::error!(
                "cannot put back the session in {}: {e}; its next start tries again",
                self.folder.display()
            );
        }
    }
}

/// End whatever a replacement in `folder` left undone, when a crash or a failure stopped it:
/// the session there is then the closed one or the new one, whole.
pub fn settle(folder: &Path, contents: Contents) -> io::Result<()> {
    let [part, undo, done, whole] = [PART, UNDO, DONE, WHOLE].map(|name| folder.join(name));
    if exists(&done)? && !exists(&whole)? {
        std::fs::rename(&done, &undo)?;
    }
    if exists(&undo)? {
        for entry in entries(folder)? {
            let stays =
                is_ours(&entry) || name_of(&entry) == contents.divided || (contents.stays)(&entry);
            if !stays {
                remove(&entry)?;
            }
        }
        std::fs::rename(&undo, &part)?;
        log::info!("a session is put back that was not replaced after all");
    }
    if exists(&part)? {
        for entry in entries(&part)? {
            let name = name_of(&entry);
            if name == contents.divided && is_a_folder(&entry) {
                let home = folder.join(contents.divided);
                // What is there under that name stays as it is, and is not written in.
                if exists(&home)? && !is_a_folder(&home) {
                    return Err(io::Error::new(
                        io::ErrorKind::NotADirectory,
                        format!("{} is no folder of the session's", home.display()),
                    ));
                }
                support::privatedir::create_state_dir(&home)?;
                for inner in entries(&entry)? {
                    put_in(&inner, &home)?;
                }
                std::fs::remove_dir(&entry)?;
            } else {
                put_in(&entry, folder)?;
            }
        }
        std::fs::remove_dir(&part)?;
    }
    if exists(&done)? {
        std::fs::remove_dir_all(&done)?;
    }
    // Last: what is left of the closed session would come back without it.
    remove_if_there(&whole)
}

/// Move `entry` into `folder`, unless one of its name is there: that was written since, by
/// an editor that went on in a session whose files could not all be put in at once. Fails
/// where one of the two is a folder, which no editor makes of a file.
fn put_in(entry: &Path, folder: &Path) -> io::Result<()> {
    let to = folder.join(name_of(entry));
    if !exists(&to)? || is_a_folder(&to) {
        std::fs::rename(entry, to)
    } else if is_a_folder(entry) {
        // Windows would have the folder replace the file.
        Err(io::ErrorKind::NotADirectory.into())
    } else {
        remove(entry)
    }
}

/// Whether the names in `folder`, a session's, are those of a replacement not settled, and
/// if so whether the session there now holds anything. `None` when there is none.
pub(crate) fn holds_a_session_unsettled(folder: &Path) -> Option<bool> {
    let anything = |name: &str| entries(&folder.join(name)).map(|all| !all.is_empty()).ok();
    let taken_back = || {
        let is_whole = exists(&folder.join(WHOLE)).unwrap_or(true);
        anything(DONE).filter(|_| !is_whole)
    };
    // All of the closed session, once it is all aside. Until then the rest says it too.
    anything(UNDO)
        .or_else(taken_back)
        .or_else(|| anything(PART).filter(|any| *any))
}

/// Whether something in `folder` waits to be [settled](settle), if only [`WHOLE`].
pub(crate) fn is_unsettled(folder: &Path) -> bool {
    [PART, UNDO, DONE, WHOLE]
        .iter()
        .any(|mark| exists(&folder.join(mark)).unwrap_or(false))
}

/// Whether some of the session that is to be in `folder` is still aside there. What is only
/// left to be removed is none of it. One that cannot be looked at counts.
pub(crate) fn is_incomplete(folder: &Path) -> bool {
    let is_there = |mark: &str| exists(&folder.join(mark)).unwrap_or(true);
    is_there(PART) || is_there(UNDO) || (is_there(DONE) && !is_there(WHOLE))
}

/// Whether `name` is one this module or the locks use.
pub(crate) fn is_not_the_sessions(name: &OsStr) -> bool {
    is_lock_file(name) || [PART, UNDO, DONE, WHOLE].iter().any(|ours| name == *ours)
}

fn is_ours(entry: &Path) -> bool {
    is_not_the_sessions(name_of(entry))
}

fn name_of(entry: &Path) -> &OsStr {
    entry.file_name().unwrap_or_default()
}

pub(crate) fn entries(folder: &Path) -> io::Result<Vec<PathBuf>> {
    std::fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect()
}

/// A failure to look is a failure: taken for "no", an unsettled folder would be read.
fn exists(path: &Path) -> io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn remove_if_there(file: &Path) -> io::Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Whether `path` is a folder of its own, and no link to one.
pub(crate) fn is_a_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|found| found.is_dir())
}

/// Never through a link: what it names is not the session's.
pub(crate) fn remove(entry: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(entry)?.is_dir() {
        std::fs::remove_dir_all(entry)
    } else {
        std::fs::remove_file(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock::SessionLock;

    const CONTENTS: Contents = Contents {
        divided: "work",
        stays: |entry| name_of(entry).to_string_lossy().starts_with("stays"),
    };

    fn put(folder: &Path, name: &str, text: &str) {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Every file under `folder` but the lock, with its text.
    fn files(folder: &Path) -> Vec<(String, String)> {
        let mut found = Vec::new();
        let mut pending = vec![folder.to_owned()];
        while let Some(dir) = pending.pop() {
            for path in entries(&dir).unwrap() {
                if path.is_dir() {
                    pending.push(path);
                } else if !is_lock_file(name_of(&path)) {
                    let name = path.strip_prefix(folder).unwrap().to_string_lossy();
                    let text = std::fs::read_to_string(&path).unwrap();
                    found.push((name.replace('\\', "/"), text));
                }
            }
        }
        found.sort();
        found
    }

    /// A folder with a closed session in it.
    fn closed() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for name in ["list", "words", "stays.log", "work/one", "work/stays"] {
            put(folder.path(), name, "closed");
        }
        folder
    }

    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for path in entries(from).unwrap() {
            let to = to.join(name_of(&path));
            if path.is_dir() {
                copy(&path, &to);
            } else {
                std::fs::copy(&path, to).unwrap();
            }
        }
    }

    /// TDD 33.11: an editor that went on while some of its session was still aside keeps what
    /// it wrote since. Mutation: the older one put over it.
    #[test]
    fn what_was_written_since_is_not_replaced() {
        let folder = tempfile::tempdir().unwrap();
        for name in [
            "save-as.part/list",
            "save-as.part/work/one",
            "save-as.part/words",
        ] {
            put(folder.path(), name, "older");
        }
        put(folder.path(), "list", "newer");
        put(folder.path(), "work/one", "newer");
        settle(folder.path(), CONTENTS).unwrap();
        let text = |name: &str| std::fs::read_to_string(folder.path().join(name)).unwrap();
        let now = ["list", "work/one", "words"].map(text);
        assert_eq!(now, ["newer", "newer", "older"]);
    }

    /// TDD 33.7. Mutations: nothing put back; what was written in its place left there.
    #[test]
    fn a_session_not_replaced_after_all_is_back_as_it_was() {
        let folder = closed();
        let before = files(folder.path());
        for committed in [false, true] {
            let replacement = Replacement::begin(folder.path(), CONTENTS).unwrap();
            let left: Vec<_> = files(folder.path())
                .into_iter()
                .filter(|(name, _)| !name.starts_with(UNDO))
                .map(|(name, _)| name)
                .collect();
            assert_eq!(left, ["stays.log", "work/stays"], "the control");
            put(folder.path(), "list", "new");
            put(folder.path(), "more", "new");
            if committed {
                replacement.commit().unwrap();
            }
            drop(replacement);
            assert_eq!(files(folder.path()), before, "committed: {committed}");
        }
    }

    /// TDD 33.7: a replacement whose taking back is refused for the moment is taken back by
    /// the next to settle there, and listed as the closed session until then. Mutations: what
    /// is left taken for the new session, by either.
    #[test]
    fn a_session_that_cannot_be_put_back_at_once_is_put_back_later() {
        let state = tempfile::tempdir().unwrap();
        let name = crate::SessionName::parse("Vet notes").unwrap();
        for held in [true, false] {
            let folder = crate::store::folder(state.path(), &name);
            if held {
                copy(closed().path(), &folder);
            } else {
                std::fs::create_dir_all(&folder).unwrap();
            }
            let before = files(&folder);
            let replacement = Replacement::begin(&folder, CONTENTS).unwrap();
            put(&folder, "list", "new");
            replacement.commit().unwrap();
            // Stands for any refusal of the rename, such as a scanner's on Windows.
            let in_the_way = folder.join(UNDO);
            put(&in_the_way, "in the way", "");
            drop(replacement);
            std::fs::remove_dir_all(&in_the_way).unwrap();
            assert!(folder.join(DONE).exists(), "the control");
            assert_eq!(crate::store::exists(state.path(), &name), held);
            settle(&folder, CONTENTS).unwrap();
            assert_eq!(files(&folder), before);
            assert!(!folder.join(DONE).exists());
            std::fs::remove_dir_all(&folder).unwrap();
        }
    }

    /// TDD 33.7: clearing away a replaced session can be stopped at any point and never
    /// brings what is left of it back. Mutation: the file that says so removed first.
    #[test]
    fn a_replaced_session_half_cleared_away_stays_gone() {
        let folder = closed();
        let replacement = Replacement::begin(folder.path(), CONTENTS).unwrap();
        put(folder.path(), "list", "new");
        replacement.commit().unwrap();
        replacement.finish();
        // What a removal that fails half way leaves: its folder made a file, which is refused.
        let (done, aside) = (folder.path().join(DONE), folder.path().join("stays.aside"));
        std::fs::rename(&done, &aside).unwrap();
        std::fs::write(&done, "").unwrap();
        assert!(settle(folder.path(), CONTENTS).is_err(), "the control");
        std::fs::remove_file(&done).unwrap();
        std::fs::rename(&aside, &done).unwrap();
        settle(folder.path(), CONTENTS).unwrap();
        let list = std::fs::read_to_string(folder.path().join("list")).unwrap();
        assert_eq!(list, "new");
        assert!(!done.exists() && !folder.path().join(WHOLE).exists());
    }

    /// TDD 33.6. Mutation: what was moved aside kept.
    #[test]
    fn a_replaced_session_is_gone_once_settled() {
        let folder = closed();
        let replacement = Replacement::begin(folder.path(), CONTENTS).unwrap();
        put(folder.path(), "list", "new");
        replacement.commit().unwrap();
        replacement.finish();
        settle(folder.path(), CONTENTS).unwrap();
        let names: Vec<_> = files(folder.path());
        let names: Vec<_> = names
            .iter()
            .map(|(n, t)| (n.as_str(), t.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("list", "new"),
                ("stays.log", "closed"),
                ("work/stays", "closed")
            ]
        );
        assert!(!folder.path().join(DONE).exists());
    }

    /// TDD 33.7: a crash at any point leaves one session whole. The states between are made
    /// by hand, one entry at a time. Mutations: settling that starts by removing what is in
    /// place while only a part has been moved aside; one that cannot be stopped and run again.
    #[test]
    fn a_crash_at_any_point_leaves_the_closed_session_whole() {
        let folder = closed();
        let before = files(folder.path());
        let crashed = |what: &str, make: &dyn Fn(&Path)| {
            let copied = tempfile::tempdir().unwrap();
            copy(folder.path(), copied.path());
            make(copied.path());
            settle(copied.path(), CONTENTS).unwrap();
            assert_eq!(files(copied.path()), before, "{what}");
            settle(copied.path(), CONTENTS).unwrap();
            assert_eq!(files(copied.path()), before, "{what}, twice");
        };
        let move_to = |folder: &Path, mark: &str, names: &[&str]| {
            std::fs::create_dir_all(folder.join(mark).join("work")).unwrap();
            for name in names {
                std::fs::rename(folder.join(name), folder.join(mark).join(name)).unwrap();
            }
        };
        let all = ["list", "words", "work/one"];
        for moved in 0..=all.len() {
            crashed("setting aside, or putting back", &|folder| {
                move_to(folder, PART, &all[..moved]);
            });
        }
        crashed("written in its place", &|folder| {
            move_to(folder, UNDO, &all);
            put(folder, "list", "new");
        });
    }

    /// TDD 33.5, 33.7: a name nobody used leaves nothing behind. Mutation: the folders of
    /// the replacement left there.
    #[test]
    fn a_new_name_given_back_leaves_nothing() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("instances/new");
        let lock = SessionLock::claim(&folder).unwrap().expect("free");
        let replacement = Replacement::begin(&folder, CONTENTS).unwrap();
        put(&folder, "list", "new");
        drop(replacement);
        drop(lock);
        assert!(!folder.exists());
    }

    /// A crash while a session was being saved under a new name leaves no session of that
    /// name to list; one that was being replaced is listed still. Mutations: the marks taken
    /// for a session; a session moved aside taken for none.
    #[test]
    fn an_unsettled_folder_holds_the_session_it_settles_to() {
        let state = tempfile::tempdir().unwrap();
        let name = crate::SessionName::parse("Vet notes").unwrap();
        let folder = crate::store::folder(state.path(), &name);
        for (mark, held, is_one) in [
            (UNDO, None, false),
            (UNDO, Some("list"), true),
            (PART, None, false),
            (PART, Some("list"), true),
        ] {
            std::fs::create_dir_all(folder.join(mark)).unwrap();
            if mark == UNDO {
                put(&folder, "list", "new");
            }
            if let Some(held) = held {
                put(&folder.join(mark), held, "closed");
            }
            assert_eq!(crate::store::exists(state.path(), &name), is_one, "{mark}");
            std::fs::remove_dir_all(&folder).unwrap();
        }
        std::fs::create_dir_all(folder.join(DONE)).unwrap();
        put(&folder, WHOLE, "");
        assert!(!crate::store::exists(state.path(), &name), "the marks");
        put(&folder, "list", "new");
        assert!(crate::store::exists(state.path(), &name));
    }

    /// A folder that cannot be put in order is not built on. Mutation: the failure passed
    /// over, so that the closed session's file is moved onto what is left there.
    #[test]
    fn a_folder_that_cannot_be_settled_is_left_as_it_is() {
        let folder = closed();
        put(folder.path(), "save-as.part/words/in the way", "?");
        let before = files(folder.path());
        assert!(Replacement::begin(folder.path(), CONTENTS).is_err());
        assert_eq!(files(folder.path()), before);
    }
}

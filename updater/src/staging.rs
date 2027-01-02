//! Where a downloaded installer is kept: a new folder for each update, readable and
//! writable by this user alone, under a name nobody can guess (TDD 32.13).
//!
//! It is gone when its [`Staging`] is, unless the installer in it is to run after this
//! process ([`Staging::leave`]). [`sweep`] removes what a crash, or that, left behind; the
//! lock each folder holds keeps it away from the download of another running copy.
//!
//! A process with rights the user's own programs lack keeps it where those cannot change it
//! (`support::privatedir::create_administrators_dir`), and a later one of its kind removes it.

use crate::Host;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// The folder of such folders, in this instance's state directory.
const FOLDER: &str = "updates";
/// How the name of one that administrators keep begins, which is among other programs'.
const ADMINISTRATORS_PREFIX: &str = "scribobulate-update-";
/// The file in each that its owner holds locked.
const LOCK: &str = "lock";
/// How many random bytes a folder's name is made of.
const NAME_BYTES: usize = 16;

/// One update's folder.
#[derive(Debug)]
pub(super) struct Staging {
    folder: PathBuf,
    /// `None` once it was let go for the folder to be removed, or left.
    lock: Option<File>,
}

impl Staging {
    pub(super) fn new(host: Host) -> io::Result<Self> {
        let staging = Self::new_as(host, support::privatedir::outranks_the_user());
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(staging) = &staging {
            crate::testing::note_download(&staging.folder);
        }
        staging
    }

    fn new_as(host: Host, outranks_the_user: bool) -> io::Result<Self> {
        // The user's programs lack the rights the installer will run with, and can change
        // everything in the state directory, between the check and the start too.
        if outranks_the_user {
            let name = format!("{ADMINISTRATORS_PREFIX}{}", unguessable_name()?);
            return Self::held(support::privatedir::create_administrators_dir(&name)?);
        }
        let state = (host.state_directory)().ok_or(io::ErrorKind::NotFound)?;
        support::privatedir::create_state_dir(&state)?;
        Self::under(&state.join(FOLDER))
    }

    fn under(root: &Path) -> io::Result<Self> {
        let folder = root.join(unguessable_name()?);
        // Each private to this user from its first moment.
        support::privatedir::create_state_dir(root)?;
        support::privatedir::create_state_dir(&folder)?;
        Self::held(folder)
    }

    /// The staging in `folder`, which is new.
    fn held(folder: PathBuf) -> io::Result<Self> {
        // Held by a `Staging` from here, so that a failure below removes the folder.
        let mut staging = Self { folder, lock: None };
        let lock = File::create_new(staging.folder.join(LOCK))?;
        lock.try_lock()?;
        staging.lock = Some(lock);
        Ok(staging)
    }

    /// A new file called `name` in the folder. `name` is one this application made.
    pub(super) fn create(&self, name: &str) -> io::Result<(PathBuf, File)> {
        let path = self.folder.join(name);
        File::create_new(&path).map(|file| (path, file))
    }

    /// Keep the folder: its installer runs once this process has ended. [`sweep`] removes
    /// it later, in a process with the same rights as this one.
    pub(super) fn leave(mut self) {
        // Released only when the process ends, so that no other copy removes it meanwhile.
        std::mem::forget(self.lock.take());
        self.folder = PathBuf::new();
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if self.folder.as_os_str().is_empty() {
            return;
        }
        // Windows removes no folder with an open file in it.
        self.lock = None;
        remove(&self.folder);
    }
}

/// Whether `folder` is gone.
fn remove(folder: &Path) -> bool {
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            // Tried again by the caller, which says when it gives up.
            log::debug!("updates: a download cannot be removed yet: {e}");
            false
        }
        _ => true,
    }
}

fn unguessable_name() -> io::Result<String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; NAME_BYTES];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| io::Error::other("the system gives no random numbers"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn is_ours(name: &str) -> bool {
    name.len() == 2 * NAME_BYTES && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Remove what earlier updates left, except what a running copy is using. `false` if some of
/// it could not be removed, which on Windows is so while an installer that was cancelled
/// still has its file open. **Blocks**; not for the main thread.
#[must_use]
pub fn sweep(host: Host) -> bool {
    sweep_as(host, support::privatedir::outranks_the_user())
}

fn sweep_as(host: Host, outranks_the_user: bool) -> bool {
    if outranks_the_user {
        // Not in the state directory: there the user's programs can change what a path
        // leads to meanwhile. The next ordinary start sweeps that.
        return match support::privatedir::administrators_dirs(is_administrators) {
            Ok(folders) => clear(folders),
            Err(e) => {
                log::debug!("updates: earlier downloads cannot be looked for: {e}");
                true
            }
        };
    }
    (host.state_directory)().is_none_or(|state| sweep_under(&state.join(FOLDER)))
}

fn is_administrators(name: &str) -> bool {
    name.strip_prefix(ADMINISTRATORS_PREFIX)
        .is_some_and(is_ours)
}

fn sweep_under(root: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(root) else {
        return true; // No update was ever downloaded.
    };
    clear(entries.flatten().filter_map(|entry| {
        // A link is left alone, whatever it is called.
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        (is_folder && entry.file_name().to_str().is_some_and(is_ours)).then(|| entry.path())
    }))
}

/// Remove those of `folders` that no copy is using. Whether all of them are gone.
fn clear(folders: impl IntoIterator<Item = PathBuf>) -> bool {
    let mut is_clean = true;
    for folder in folders {
        if !is_in_use(&folder) {
            is_clean &= remove(&folder);
        }
    }
    is_clean
}

/// Whether another copy, or this one, holds `folder`'s lock.
fn is_in_use(folder: &Path) -> bool {
    File::options()
        .write(true)
        .open(folder.join(LOCK))
        .is_ok_and(|lock| lock.try_lock().is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(root: &Path) -> usize {
        std::fs::read_dir(root).map_or(0, Iterator::count)
    }

    /// TDD 32.13.
    #[test]
    fn each_update_has_a_private_folder_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("updates");
        let (one, two) = (
            Staging::under(&root).unwrap(),
            Staging::under(&root).unwrap(),
        );
        assert_ne!(one.folder, two.folder);
        assert!(is_ours(one.folder.file_name().unwrap().to_str().unwrap()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for folder in [&root, &one.folder] {
                let mode = std::fs::metadata(folder).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o700, "{}", folder.display());
            }
        }
        #[cfg(not(unix))]
        println!("SKIPPED [32.13 folder mode]: `session::create_state_dir`'s own test has it");
        let (path, _file) = one.create("setup").unwrap();
        assert!(path.starts_with(&one.folder));
        assert!(one.create("setup").is_err(), "never an existing file");
    }

    #[test]
    fn a_folder_goes_with_its_update_unless_it_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let staging = Staging::under(dir.path()).unwrap();
        staging.create("setup").unwrap();
        drop(staging);
        assert_eq!(folders(dir.path()), 0);
        Staging::under(dir.path()).unwrap().leave();
        assert_eq!(folders(dir.path()), 1);
    }

    /// TDD 32.13. Mutation: a sweep that ignores the lock removes a running download.
    #[test]
    fn leftovers_are_removed_and_a_running_download_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let running = Staging::under(dir.path()).unwrap();
        let killed = dir.path().join("ab".repeat(NAME_BYTES));
        std::fs::create_dir(&killed).unwrap();
        std::fs::write(killed.join(LOCK), b"").unwrap();
        std::fs::write(killed.join("setup"), b"half").unwrap();
        let unlocked = dir.path().join("cd".repeat(NAME_BYTES));
        std::fs::create_dir(&unlocked).unwrap();
        let not_ours = dir.path().join("notes");
        std::fs::create_dir(&not_ours).unwrap();

        assert!(sweep_under(dir.path()));
        assert!(!killed.exists() && !unlocked.exists());
        assert!(running.folder.exists() && not_ours.exists());
        assert!(sweep_under(&dir.path().join("absent")));
    }

    /// Held by a test that sweeps the administrators' folder, of which a machine has one. Of
    /// two sweeps removing the same leftover at once, Windows can refuse one.
    static ADMINISTRATORS_FOLDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn administrators_folder() -> std::sync::MutexGuard<'static, ()> {
        ADMINISTRATORS_FOLDER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Mutations: a download kept in the state directory by a process with rights the user's
    /// programs lack; what such a one left behind never removed, or removed while in use.
    #[test]
    fn with_more_rights_than_the_user_a_download_is_not_kept_among_their_files() {
        let _alone = administrators_folder();
        fn state() -> Option<PathBuf> {
            Some(std::env::temp_dir().join(format!("scrib-kept-{}", std::process::id())))
        }
        let host = Host {
            state_directory: state,
            ..crate::testing::host()
        };
        let root = state().unwrap();
        if crate::platform::update::this_process_is_elevated() {
            let mut left = Staging::new_as(host, true).unwrap();
            let running = Staging::new_as(host, true).unwrap();
            let killed = std::mem::take(&mut left.folder);
            drop(left);
            assert!(!killed.starts_with(&root) && killed.exists());
            assert!(sweep_as(host, true));
            assert!(!killed.exists() && running.folder.exists());
        } else {
            println!("SKIPPED [32.13 elevated]: only an administrator can make that folder");
            assert!(Staging::new_as(host, true).is_err());
        }
        assert!(!root.exists());
        assert!(Staging::new_as(host, false).is_ok());
        assert!(root.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_of_the_administrators_is_known_by_its_whole_name() {
        let hex = "ab".repeat(NAME_BYTES);
        assert!(is_administrators(&format!("scribobulate-update-{hex}")));
        for other in [
            hex.clone(),
            format!("scribobulate-update-{hex}0"),
            "scribobulate-update-notes".into(),
        ] {
            assert!(!is_administrators(&other), "{other}");
        }
    }

    /// Mutation: a sweep by a process with rights the user's programs lack.
    #[test]
    fn with_more_rights_than_the_user_nothing_is_removed() {
        let _alone = administrators_folder();
        fn state() -> Option<PathBuf> {
            Some(std::env::temp_dir().join(format!("scrib-sweep-{}", std::process::id())))
        }
        let host = Host {
            state_directory: state,
            ..crate::testing::host()
        };
        let root = state().unwrap();
        let left = root.join(FOLDER).join("ab".repeat(NAME_BYTES));
        std::fs::create_dir_all(&left).unwrap();
        assert!(sweep_as(host, true));
        assert!(left.exists());
        assert!(sweep_as(host, false));
        assert!(!left.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}

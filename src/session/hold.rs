//! Making a session this process's own before anything of it is read, and what is done when
//! it cannot be known to be that yet (TDD 8.21, 33.38).
//!
//! The session manager renames and deletes a closed session under its lock, and an editor
//! that is ending holds its own for a moment longer. A start that read the folder meanwhile
//! would show what is about to go, or nothing of what is about to come, and its next save
//! would make that the session. So a start waits for the lock, for [`PATIENCE`] at most.
//!
//! One that has waited in vain goes on, since no start is refused, but is [`Unsure`]: before
//! it writes the session it looks at the folder again, and leaves alone a session that is not
//! the one it read.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::statedir::SESSION_FILE;
use super::{is_held_elsewhere, leave_to_running_instance, lent, state_directory};
use sessions::lock::Found;
use sessions::{contents, lock};

/// How long a start waits, before it has a window. A rename takes milliseconds.
const PATIENCE: Duration = Duration::from_secs(2);

/// This process went on while another had the lock, or with some of the session's files not in place.
struct Unsure {
    folder: PathBuf,
    /// The session file as this process read or last wrote it.
    found: Option<Vec<u8>>,
}

thread_local! {
    static UNSURE: RefCell<Option<Unsure>> = const { RefCell::new(None) };
}

fn session_file(folder: &Path) -> Option<Vec<u8>> {
    std::fs::read(folder.join(SESSION_FILE)).ok()
}

/// End what a crash left undone in `folder`; whether the session is whole there.
fn put_in_order(folder: &Path) -> bool {
    if let Err(e) = contents::settle(folder) {
        log::error!("a change of this session that was stopped cannot be put in order: {e}");
    }
    !contents::is_incomplete(folder)
}

/// Hold the lock that says this process's session is open (TDD 8.21), if the session is
/// this process's: a guest owns nothing, and a separate copy that borrowed the session
/// holds the lock of its loan, which counts just as well, and only waits until nobody holds
/// the other. Either then first ends what a crash left of a Save As, a rename or a delete in
/// that folder, so this comes before anything there is read.
pub(crate) fn hold_open_lock() {
    hold_open_lock_within(PATIENCE);
}

fn hold_open_lock_within(patience: Duration) {
    UNSURE.take();
    if is_held_elsewhere() {
        return;
    }
    let Some(folder) = state_directory() else {
        return;
    };
    let is_free = if lent::is_ours() {
        lock::is_free_within(&folder, patience)
    } else {
        match lock::hold_within(&folder, patience) {
            Found::Free => true,
            Found::Held => false,
            // Nobody can hold it there, so nobody changes the session under it either.
            Found::Unusable => return,
        }
    };
    if is_free && put_in_order(&folder) {
        return;
    }
    log::warn!("this session is not known to be this copy's alone yet");
    let found = session_file(&folder);
    UNSURE.set(Some(Unsure { folder, found }));
}

/// Whether the session in this process's folder is the one it has read, so that it may write
/// it. If it is another by now, or gone, this process leaves it alone from here on.
pub(crate) fn may_write() -> bool {
    let Some(unsure) = UNSURE.take() else {
        return true;
    };
    // It has become another session since, whose lock it holds.
    if state_directory().as_ref() != Some(&unsure.folder) {
        return true;
    }
    let is_free = if lent::is_ours() {
        !lock::is_owned(&unsure.folder)
    } else {
        lock::is_had()
    };
    let is_whole = if is_free {
        put_in_order(&unsure.folder)
    } else {
        !contents::is_incomplete(&unsure.folder)
    };
    if !is_whole {
        log::warn!("session not saved: its files are not all in place yet");
        UNSURE.set(Some(unsure));
        return false;
    }
    if session_file(&unsure.folder) != unsure.found {
        log::warn!("session not saved from here on: it has changed since this copy started");
        leave_to_running_instance();
        return false;
    }
    if !is_free {
        UNSURE.set(Some(unsure));
    }
    true
}

/// This process has written its session.
pub(super) fn note_written() {
    UNSURE.with_borrow_mut(|unsure| {
        if let Some(unsure) = unsure {
            unsure.found = session_file(&unsure.folder);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::{amend, load, save, with_state_home_for_test, write_to, Session};
    use super::super::{HeldElsewhereGuard, WindowSession};
    use super::*;
    use sessions::lock::SessionLock;

    /// Longer than a loaded machine delays the thread that is to let go.
    const LONG: Duration = Duration::from_secs(60);
    const SHORT: Duration = Duration::from_millis(20);

    fn of(windows: usize) -> Session {
        Session {
            windows: vec![WindowSession::default(); windows],
            ..Session::default()
        }
    }

    /// A start that finds the lock held for longer than it waits, then `meanwhile` by the
    /// holder, which lets go, and then two saves of a session of one window.
    fn a_late_start(before: usize, meanwhile: impl FnOnce(&Path)) -> usize {
        let home = tempfile::tempdir().unwrap();
        with_state_home_for_test(home.path(), || {
            let _undo = HeldElsewhereGuard;
            let folder = state_directory().unwrap();
            if before > 0 {
                write_to(&folder, None, &of(before)).unwrap();
            }
            let held = SessionLock::claim(&folder).unwrap().expect("free");
            hold_open_lock_within(SHORT);
            assert!(!lock::is_had(), "precondition");
            meanwhile(&folder);
            drop(held);
            // What the timer of the lock does once a main loop runs.
            lock::hold(&folder);
            save(&of(1));
            save(&of(1));
            lock::release();
            UNSURE.take();
            load().windows.len()
        })
    }

    /// TDD 33.38: a start that waited in vain never saves over a session that came, nor
    /// brings back one that went; one that found nothing changed saves as any does.
    /// Mutations: the folder not looked at again; nothing saved after any such start.
    #[test]
    fn a_start_that_waited_in_vain_leaves_alone_what_has_changed() {
        assert_eq!(a_late_start(0, |f| write_to(f, None, &of(3)).unwrap()), 3);
        let gone = |f: &Path| std::fs::remove_file(f.join(SESSION_FILE)).unwrap();
        assert_eq!(a_late_start(2, gone), 0);
        assert_eq!(a_late_start(2, |_| {}), 1, "the control");
        // Its own saves while it still waits are no change. Mutation: taken for one.
        assert_eq!(a_late_start(2, |_| save(&of(3))), 1);
    }

    /// TDD 33.37: a session that is still partly aside is not saved over. Mutation: only the
    /// session file looked at, which is not there.
    #[test]
    fn a_session_not_all_in_place_is_not_saved_over() {
        let left = a_late_start(0, |folder| {
            let old = folder.with_file_name("old");
            write_to(&old, None, &of(3)).unwrap();
            sessions::alter::move_to(&old, folder, |step| match step {
                sessions::alter::Moved::Given => Err(std::io::ErrorKind::Other.into()),
                sessions::alter::Moved::Aside => Ok(()),
            })
            .unwrap();
            save(&of(1));
            assert!(!folder.join(SESSION_FILE).exists());
        });
        assert_eq!(left, 3);
    }

    /// TDD 33.38: a start on the name a closed session is just being given finds that session.
    /// Mutation: the lock not waited for.
    #[test]
    fn a_start_finds_the_session_that_is_being_renamed_to_its_name() {
        let home = tempfile::tempdir().unwrap();
        with_state_home_for_test(home.path(), || {
            let folder = state_directory().unwrap();
            let old = home.path().join("old");
            write_to(&old, None, &of(2)).unwrap();
            let held = SessionLock::claim(&folder).unwrap().expect("free");
            let to = folder.clone();
            let manager = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                sessions::alter::move_to(&old, &to, |_| Ok(())).unwrap();
                drop(held);
            });
            hold_open_lock_within(LONG);
            let found = load().windows.len();
            manager.join().unwrap();
            lock::release();
            assert_eq!(found, 2);
        });
    }

    /// TDD 8.5, 33.38: a separate copy waits for whoever holds the session too, and takes no
    /// lock but its loan's. Mutation: put in order while another has the lock.
    #[test]
    fn a_borrower_waits_for_the_lock_too() {
        let home = tempfile::tempdir().unwrap();
        with_state_home_for_test(home.path(), || {
            let folder = state_directory().unwrap();
            let old = home.path().join("old");
            write_to(&old, None, &of(2)).unwrap();
            let held = SessionLock::claim(&folder).unwrap().expect("free");
            let to = folder.clone();
            let holder = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                sessions::alter::move_to(&old, &to, |_| Ok(())).unwrap();
                drop(held);
            });
            let found = std::thread::spawn(|| {
                lent::borrow_unless_beside_another(|| {});
                assert!(lent::is_ours(), "precondition");
                hold_open_lock_within(LONG);
                (load().windows.len(), lock::is_had())
            });
            assert_eq!(found.join().unwrap(), (2, false));
            holder.join().unwrap();
        });
    }

    /// TDD 33.11: a copy beside a session that has been renamed or deleted since makes none
    /// of the old name. Mutation: a setting changed there written as ever.
    #[test]
    fn a_setting_changed_beside_a_session_that_is_gone_brings_nothing_back() {
        let home = tempfile::tempdir().unwrap();
        with_state_home_for_test(home.path(), || {
            sessions::current::testing::as_session("Vet notes", || {
                let _beside = HeldElsewhereGuard::set();
                let folder = state_directory().unwrap();
                amend(|session| session.preview_theme = "sepia".to_owned());
                assert!(!folder.exists());
                write_to(&folder, None, &of(1)).unwrap();
                amend(|session| session.preview_theme = "sepia".to_owned());
                assert_eq!(load().preview_theme, "sepia", "the control");
            });
        });
    }
}

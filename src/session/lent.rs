//! The saved session while a separate copy (`--new-instance`) that started alone holds it,
//! and how the everyday copy takes it back (TDD 8.5).
//!
//! Such a copy restores and saves the session like any launch, until the everyday copy
//! starts. From then on the session is the everyday copy's, even once that copy has ended:
//! the separate one saving after it would put back windows the user has since changed.
//!
//! Two files beside `session.toml`, so that every platform does the same:
//!
//! - `lent.lock`, locked by the separate copy for as long as it runs. The system releases it
//!   however the process ends, so a killed one lends nothing.
//! - `lent.returned`, made by an ordinary launch that finds the lock held. The separate copy
//!   looks for it whenever it is about to save.

use std::cell::RefCell;
use std::fs::File;
use std::path::PathBuf;

thread_local! {
    /// The lock, in the process the session is lent to.
    static LENT_TO_US: RefCell<Option<Locked>> = const { RefCell::new(None) };
}

/// The lock file while it is locked here, unlocked rather than only closed: the lock is the
/// open file's, so another descriptor of it, such as a child's between fork and exec, would
/// keep it held.
struct Locked(File);

impl Drop for Locked {
    fn drop(&mut self) {
        if let Err(e) = self.0.unlock() {
            log::warn!("cannot release the session's lock: {e}");
        }
    }
}

fn lock_path() -> Option<PathBuf> {
    Some(sessions::lock::lent_lock_path(&super::state_directory()?))
}

fn returned_path() -> Option<PathBuf> {
    Some(super::state_directory()?.join("lent.returned"))
}

/// Start `look_for_others`, which calls [`super::leave_to_running_instance`] when this
/// separate copy is not alone, and borrow the session when it is.
///
/// The lock is taken before looking, as an ordinary launch claims its own name before it
/// looks for the lock: of two copies starting together, at least one then sees the other.
pub(crate) fn borrow_unless_beside_another<T>(look_for_others: impl FnOnce() -> T) -> T {
    let lock = take_lock();
    let looked = look_for_others();
    if !super::is_held_elsewhere() {
        LENT_TO_US.with(|l| *l.borrow_mut() = lock);
    }
    looked
}

/// The lock, with what an earlier loan left removed; `None` when another process has it or
/// it cannot be had, and then this process saves as if nobody could take the session back.
fn take_lock() -> Option<Locked> {
    let lock = sessions::lock::open_lent_lock(&super::state_directory()?)
        .inspect_err(|e| log::warn!("cannot open the session's lock: {e}"))
        .ok()?;
    if !sessions::lock::lock_alone(&lock).unwrap_or(false) {
        return None;
    }
    let lock = Locked(lock);
    if let Err(e) = std::fs::remove_file(returned_path()?) {
        if e.kind() != std::io::ErrorKind::NotFound {
            log::warn!("cannot clear the mark of an earlier loan: {e}");
        }
    }
    Some(lock)
}

/// Whether this process is the separate copy that borrowed the session.
pub(crate) fn is_ours() -> bool {
    LENT_TO_US.with(|l| l.borrow().is_some())
}

/// Whether a separate copy that borrowed the session is running. It may then have unsaved
/// work filed under the document ids the session names.
pub(crate) fn is_lent() -> bool {
    if is_ours() {
        return false;
    }
    lock_path().is_some_and(|path| {
        sessions::lock::is_held(&path).unwrap_or_else(|e| {
            log::warn!("cannot tell whether the session is lent: {e}");
            false
        })
    })
}

/// Take the session back at an ordinary launch's cold start. `true` when it was lent until
/// now: this launch then owes the user the saved windows, whatever it was asked to open,
/// because the copy that has them no longer remembers them.
pub(crate) fn take_back() -> bool {
    if !is_lent() {
        return false;
    }
    let Some(mark) = returned_path() else {
        return false;
    };
    match File::create_new(mark) {
        Ok(_) => {
            log::info!("a separate copy held the saved session: it is this copy's from now on");
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(e) => {
            log::warn!("cannot take the saved session back from a separate copy: {e}");
            false
        }
    }
}

/// Leave the session alone from now on if it was lent to this process and has been taken
/// back since.
pub(super) fn notice_return() {
    let ours = LENT_TO_US.with(|l| l.borrow().is_some());
    if ours && !super::is_held_elsewhere() && returned_path().is_some_and(|mark| mark.exists()) {
        log::info!("another instance has started since: the saved session is left to it");
        super::leave_to_running_instance();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{load, save, with_state_home_for_test, HeldElsewhereGuard, Session};

    /// Runs `body` as another process would: the loan and the latch are per thread.
    fn elsewhere<T: Send>(body: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|s| s.spawn(body).join().unwrap())
    }

    fn themed(name: &str) -> Session {
        Session {
            preview_theme: name.to_owned(),
            ..Session::default()
        }
    }

    /// Ends the loan as the process ending would, and undoes the latch.
    struct EndLoan;
    impl Drop for EndLoan {
        fn drop(&mut self) {
            LENT_TO_US.with(|l| l.borrow_mut().take());
            drop(HeldElsewhereGuard);
        }
    }

    /// TDD 8.21: neither a process beside the one that holds the session, nor the separate
    /// copy that borrowed it, marks it as its own; the one that keeps it does.
    #[test]
    fn only_the_process_that_keeps_the_session_marks_it_open() {
        let home = tempfile::tempdir().unwrap();
        with_state_home_for_test(home.path(), || {
            let folder = crate::session::state_directory().expect("a state folder");
            let own_lock = folder.join("open.lock");
            {
                let _beside = HeldElsewhereGuard::set();
                crate::session::hold_open_lock();
                assert!(!own_lock.exists(), "beside the holder");
            }
            {
                let _end = EndLoan;
                borrow_unless_beside_another(|| {});
                assert!(is_ours());
                crate::session::hold_open_lock();
                assert!(!own_lock.exists(), "a borrower holds the loan's lock alone");
            }
            crate::session::hold_open_lock();
            let is_open = sessions::lock::is_open(&folder).unwrap();
            sessions::lock::release();
            assert!(is_open && own_lock.exists(), "the control");
        });
    }

    /// Somebody who waits for the loan to end holds the lock shared for an instant as it
    /// gets it; the next borrower is not refused for that.
    #[test]
    fn a_borrower_waits_out_somebody_asking_about_the_loan() {
        let home = tempfile::tempdir().unwrap();
        with_state_home_for_test(home.path(), || {
            let _end = EndLoan;
            borrow_unless_beside_another(|| {});
            LENT_TO_US.with(|l| l.borrow_mut().take());
            let asker = File::open(lock_path().expect("a path")).unwrap();
            asker.lock_shared().unwrap();
            let asking = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(20));
                asker.unlock().unwrap();
            });
            borrow_unless_beside_another(|| {});
            asking.join().unwrap();
            assert!(is_ours());
        });
    }

    /// TDD 8.5: a separate copy that is alone saves, until an ordinary launch takes the
    /// session back, and not again once that launch has ended.
    #[test]
    fn a_borrowed_session_is_saved_until_an_ordinary_launch_takes_it_back() {
        let home = tempfile::tempdir().unwrap();
        with_state_home_for_test(home.path(), || {
            let _end = EndLoan;
            borrow_unless_beside_another(|| {});
            save(&themed("alone"));
            assert_eq!(load().preview_theme, "alone");
            assert!(!is_lent(), "the borrower does not take it from itself");

            assert!(elsewhere(take_back), "the first ordinary launch");
            assert!(!elsewhere(take_back), "a later one is owed no windows");
            assert!(elsewhere(is_lent), "the separate copy still runs");
            save(&themed("too late"));
            assert_eq!(load().preview_theme, "alone");
        });
    }

    /// TDD 8.5: nothing is lent by a separate copy that has ended, or that found another
    /// copy running; and an earlier loan's mark does not end a new one.
    #[test]
    fn a_loan_ends_with_its_process_and_is_never_made_beside_another_copy() {
        let home = tempfile::tempdir().unwrap();
        with_state_home_for_test(home.path(), || {
            assert!(!take_back(), "never lent");
            {
                let _end = EndLoan;
                borrow_unless_beside_another(crate::session::leave_to_running_instance);
                assert!(!elsewhere(is_lent), "a guest borrows nothing");
            }
            {
                let _end = EndLoan;
                borrow_unless_beside_another(|| {});
                assert!(elsewhere(take_back));
            }
            assert!(!is_lent(), "its process ended");
            let _end = EndLoan;
            borrow_unless_beside_another(|| {});
            save(&themed("second loan"));
            assert_eq!(load().preview_theme, "second loan");
        });
    }

    /// TDD 8.5: a loan is over once its owner is done with it, though a child that is still
    /// starting holds another descriptor of the same open file.
    #[test]
    fn a_loan_ends_while_a_copy_of_its_descriptor_is_still_open() {
        let home = tempfile::tempdir().unwrap();
        with_state_home_for_test(home.path(), || {
            let end = EndLoan;
            borrow_unless_beside_another(|| {});
            let copy = LENT_TO_US.with(|l| l.borrow().as_ref().map(|lock| lock.0.try_clone()));
            let copy = copy.expect("lent").expect("a second descriptor");
            assert!(elsewhere(is_lent), "precondition: the loan stands");
            drop(end);
            assert!(!is_lent(), "its owner is done with it");
            drop(copy);
        });
    }
}

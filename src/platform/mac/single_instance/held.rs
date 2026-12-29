//! A lock file for as long as this process holds it locked.

use std::fs::File;

/// Unlocked when dropped, rather than only closed: an `flock` belongs to the open file, so
/// another descriptor of it, such as a child's between `fork` and `exec`, would keep it held
/// and have the next launch take this process for one that still runs.
pub(crate) struct Held(pub(super) File);

impl Drop for Held {
    fn drop(&mut self) {
        if let Err(e) = self.0.unlock() {
            log::warn!("single-instance: cannot release a lock: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{hold_separate, is_locked, Guard};
    use super::*;

    /// TDD 8.2 and 8.5: a copy that has ended is not found by its lock, though a child that is
    /// still starting holds another descriptor of the file. Mutation: no `Drop` for `Held`.
    #[test]
    fn a_lock_ends_while_a_copy_of_its_descriptor_is_still_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("handoff.lock");
        let file = File::create(&path).unwrap();
        file.try_lock().unwrap();
        let copy = file.try_clone().unwrap();
        let mut guard = Guard::default();
        guard.lock = Some(Held(file));
        assert!(is_locked(&path), "precondition: a primary runs");
        drop(guard);
        assert!(!is_locked(&path), "the primary has ended");
        drop(copy);

        let path = dir.path().join("handoff.separate");
        let (_, held) = hold_separate(&path);
        let held = held.expect("the lock");
        let copy = held.0.try_clone().unwrap();
        assert!(is_locked(&path), "precondition: a separate copy runs");
        drop(held);
        assert!(!is_locked(&path), "the separate copy has ended");
        drop(copy);
    }
}

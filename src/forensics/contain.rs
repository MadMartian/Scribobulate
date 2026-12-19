//! Panics this application catches on purpose, so that nothing calls one a crash.
//!
//! The panic hook ([`super::report::install_panic_hook`]) runs for every panic, caught or
//! not. [`contained`] marks the calls whose panics are caught, and the hook logs those
//! instead of writing a crash report for a crash that did not happen.
//!
//! For a library given data this application does not control, where a panic is the
//! library's and nothing of ours is left half done.

use std::cell::Cell;

thread_local! {
    /// How many [`contained`] calls this thread is inside.
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

struct Inside;

impl Drop for Inside {
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get() - 1);
    }
}

/// Run `call`; `None` if it panicked. The caller must not go on using anything `call` may
/// have left half changed.
pub(crate) fn contained<T>(call: impl FnOnce() -> T) -> Option<T> {
    DEPTH.set(DEPTH.get() + 1);
    // Dropped after the panic has been caught, so the hook, which runs at the panic,
    // sees it.
    let _inside = Inside;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)).ok()
}

/// Whether a panic now would be caught by [`contained`].
pub(super) fn in_progress() -> bool {
    DEPTH.get() > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_caught_and_known_to_be() {
        assert!(!in_progress());
        assert_eq!(contained(in_progress), Some(true));
        assert_eq!(contained(|| -> u8 { panic!("on purpose") }), None);
        assert!(!in_progress(), "a panic inside ends it too");
    }
}

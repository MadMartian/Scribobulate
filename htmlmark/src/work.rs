//! How much has been looked at, counted in tests so that a guard can hold it to a bound no
//! load can move: this crate's own tests, and the application's, which turn on the
//! `work-count` feature. Otherwise [`charge`] does nothing.
//!
//! Charged where the length looked at follows the input: each search, and each pass over a
//! run of text, elements or cells. A search written without a charge is not counted.

/// Count `examined` more positions.
#[cfg(not(any(test, feature = "work-count")))]
#[inline(always)]
pub fn charge(_examined: usize) {}

#[cfg(any(test, feature = "work-count"))]
pub use counted::{charge, within};

#[cfg(any(test, feature = "work-count"))]
mod counted {
    use std::cell::Cell;

    thread_local! {
        static SPENT: Cell<usize> = const { Cell::new(0) };
        static CEILING: Cell<usize> = const { Cell::new(usize::MAX) };
    }

    /// Count `examined` more positions, and stop at the ceiling: a walk that has turned
    /// quadratic then fails in a moment instead of running on.
    pub fn charge(examined: usize) {
        let spent = SPENT.get().saturating_add(examined);
        SPENT.set(spent);
        let ceiling = CEILING.get();
        assert!(spent <= ceiling, "more than {ceiling} positions looked at");
    }

    /// Run `body` allowed `ceiling` positions, and say how many it looked at.
    pub fn within<R>(ceiling: usize, body: impl FnOnce() -> R) -> (R, usize) {
        // Lifted however `body` ends: one thread runs many tests.
        struct Lift;
        impl Drop for Lift {
            fn drop(&mut self) {
                CEILING.set(usize::MAX);
            }
        }
        let _lift = Lift;
        SPENT.set(0);
        CEILING.set(ceiling);
        let result = body();
        (result, SPENT.get())
    }
}

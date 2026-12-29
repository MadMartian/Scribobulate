//! Cairo's FreeType backend (1.16 and 1.18) is not safe for threads that draw or measure
//! text at once: one can close a font face another is reading, which ends the test binary
//! with SIGSEGV. The app does its text on the main thread; libtest does not. So every test
//! that reaches a font holds this lock.

use std::cell::RefCell;
use std::sync::{Mutex, MutexGuard, PoisonError};

static LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    static HELD: RefCell<Option<MutexGuard<'static, ()>>> = const { RefCell::new(None) };
}

/// Take the lock until this thread ends, which for a libtest thread is the end of its test.
pub(crate) fn hold() {
    HELD.with(|held| {
        held.borrow_mut()
            .get_or_insert_with(|| LOCK.lock().unwrap_or_else(PoisonError::into_inner));
    });
}

/// The lock for one GTK test body: they all share a thread, which never ends.
#[cfg(feature = "gtk-integration-tests")]
pub(crate) fn scope() -> Scope {
    hold();
    Scope
}

#[cfg(feature = "gtk-integration-tests")]
pub(crate) struct Scope;

#[cfg(feature = "gtk-integration-tests")]
impl Drop for Scope {
    fn drop(&mut self) {
        HELD.with(|held| held.borrow_mut().take());
    }
}

/// A Pango context on the default font map, for a test.
pub(crate) fn context() -> gtk::pango::Context {
    crate::pangospan::widget_font_context()
}

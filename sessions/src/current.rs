//! Which session this process is. It is read from any thread, often, and changes only
//! through [`set_current`]: at startup, and when a session is saved under another name.
//!
//! Each name published is leaked, so a reference handed out stays good after the next
//! change and reading needs no lock. A change is a user's action; there are never many.

use std::sync::atomic::{AtomicPtr, Ordering};

use crate::name::SessionName;

/// Null for the everyday session.
static CURRENT: AtomicPtr<SessionName> = AtomicPtr::new(std::ptr::null_mut());

/// This process's session, or `None` for the everyday one.
pub fn current() -> Option<&'static SessionName> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(name) = testing::NAMED.get() {
        return Some(name);
    }
    // SAFETY: the pointer is null or was leaked by `set_current`, and never freed.
    unsafe { CURRENT.load(Ordering::Acquire).as_ref() }
}

/// Make this process the session `name`. Whatever asks [`current`] afterwards follows;
/// what was derived from the name earlier and kept does not.
pub fn set_current(name: Option<SessionName>) {
    let name = name.map_or(std::ptr::null_mut(), |name| Box::into_raw(Box::new(name)));
    CURRENT.store(name, Ordering::Release);
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use crate::name::SessionName;
    use std::cell::Cell;

    thread_local! {
        pub(super) static NAMED: Cell<Option<&'static SessionName>> = const { Cell::new(None) };
    }

    /// Run `body` as if this thread's process were the session `name`.
    pub fn as_session<T>(name: &str, body: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                NAMED.set(None);
            }
        }
        let name = SessionName::parse(name).expect("a valid name");
        NAMED.set(Some(Box::leak(Box::new(name))));
        let _reset = Reset;
        body()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name already handed out stays readable after the next change, and other threads
    /// see the change. The one test that changes the process-wide name.
    #[test]
    fn a_change_is_seen_everywhere_and_keeps_old_references_good() {
        let parse = |raw| SessionName::parse(raw).expect("a valid name");
        assert_eq!(current(), None);
        set_current(Some(parse("First")));
        let first = current().expect("named");
        set_current(Some(parse("Second one")));
        assert_eq!(first.shown(), "First");
        let elsewhere = std::thread::spawn(|| current().map(SessionName::shown))
            .join()
            .expect("no panic");
        assert_eq!(elsewhere, Some("Second one"));
        set_current(None);
        assert_eq!(current(), None);
    }
}

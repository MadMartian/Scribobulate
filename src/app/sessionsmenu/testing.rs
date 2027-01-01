//! Stand-ins a test drives the Sessions commands with.

use std::cell::RefCell;
use std::path::Path;

thread_local! {
    static BASE: RefCell<Option<String>> = const { RefCell::new(None) };
    static REFUSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static STARTED: RefCell<Vec<Option<String>>> = const { RefCell::new(Vec::new()) };
    static RIGHT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// While it lives, sessions are reached where only a test's stand-ins are.
pub(super) struct Reaching {
    #[cfg(target_os = "macos")]
    _meeting: sessions::platform::mac::single_instance::testing::Meeting,
}

impl Drop for Reaching {
    fn drop(&mut self) {
        BASE.take();
    }
}

/// Reach sessions under the application ID `base`, and on macOS by the locks and sockets
/// in `folder`.
#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
pub(super) fn reach_under(base: &str, folder: &Path) -> Reaching {
    BASE.set(Some(base.to_owned()));
    Reaching {
        #[cfg(target_os = "macos")]
        _meeting: sessions::platform::mac::single_instance::testing::meet_in(folder),
    }
}

/// Panics outside [`reach_under`]: the session reached would be the user's own.
pub(super) fn base_id() -> String {
    BASE.with_borrow(Clone::clone)
        .expect("a test that reaches a session does so under an ID of its own")
}

/// Have every start fail from now on, or succeed again.
pub(super) fn refuse_starts(refuse: bool) {
    REFUSING.set(refuse);
}

/// Stands in for the start of an editor.
pub(super) fn start(name: Option<&str>, right: Option<&str>, not_started: impl FnOnce()) {
    RIGHT.set(right.map(str::to_owned));
    if REFUSING.get() {
        not_started();
        return;
    }
    STARTED.with_borrow_mut(|all| all.push(name.map(str::to_owned)));
}

/// The sessions started since the last call, the everyday one as `None`.
pub(super) fn started() -> Vec<Option<String>> {
    STARTED.take()
}

/// The right to the front the last start was given.
pub(super) fn right() -> Option<String> {
    RIGHT.take()
}

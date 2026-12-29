//! Where this application's own state lives on disk, and how that directory comes
//! into existence.
//!
//! Two jobs, and they are here together because the second is only correct if it is
//! the ONLY way the first's directory is ever created: the tree it resolves holds
//! the paths of every open document and every crash report, so the directory's MODE
//! is a privacy boundary rather than a detail. Three call sites used to create it
//! with a bare `create_dir_all` and landed it group- and world-readable.
//!
//! Consumed by [`super::load`]/[`super::save`] and, for the same tree, by
//! `support::forensics` — one lookup, so the two cannot drift into different places.

use std::path::PathBuf;

/// Where the session file lives, or `None` if no state directory can be located
/// (in which case save and load both no-op and the app simply starts fresh).
pub(super) fn session_path() -> Option<PathBuf> {
    Some(state_directory()?.join("session.toml"))
}

/// The application's state directory (`…/scribobulate`, or
/// `…/scribobulate/instances/<name>` for a named instance), or `None` if none can be
/// located.
///
/// **The single state-directory lookup in the tree.** `session.toml` and the
/// crash-forensics log and reports (`forensics::state_directory`) both resolve
/// through here, so they cannot drift into different places, and the warning below
/// is emitted once for the process rather than once per consumer.
///
/// `XDG_STATE_HOME` is checked FIRST on **every** platform, and read **live** rather
/// than cached — [`with_state_home_for_test`] sets it at runtime to redirect the
/// tests at a temp dir, and 14 call sites across this module and `window/mod.rs`
/// depend on that still working. This is also why the lookup is hand-rolled from
/// `std::env` rather than delegating to `glib::user_state_dir()`: GLib caches its
/// answer on first call and would ignore the helper entirely.
///
/// Only the FALLBACK differs per platform, because `HOME` is a POSIX convention that
/// Windows does not set — assuming it there left this returning `None` forever, so
/// nothing persisted at all (GEP-42).
pub(crate) fn state_directory() -> Option<PathBuf> {
    let Some(base) = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(state_home_fallback)
    else {
        // Warn once, not per save/load. This hid for a whole port precisely
        // because the failure was silent — "nothing restored" is indistinguishable
        // from "nothing was ever saved" (GEP-42).
        //
        // Gated on the warning being DELIVERABLE, not just on having warned (QA round
        // 5, L-4). The first caller is `forensics::install`, which runs at
        // `logging.rs:131` — one line BEFORE `log::set_logger` at :132. With no logger
        // installed, `log::warn!` is a no-op against a max-level of `Off`, so that call
        // dropped the message into a void *and consumed the latch*, and every later
        // caller — the ones that run with a working logger — stayed silent forever.
        // A one-shot warning that fires exactly once, before anything can hear it, is
        // the GEP-42 silence rebuilt inside its own fix.
        if log::log_enabled!(log::Level::Warn) {
            static WARNED: std::sync::Once = std::sync::Once::new();
            WARNED.call_once(|| {
                log::warn!(
                    "no user state directory could be located \
                 (checked XDG_STATE_HOME, then the platform fallback); \
                 window geometry and open tabs will not persist"
                );
            });
        }
        return None;
    };
    // A named instance keeps its state one level down, in `instances/<name>`, so the
    // default instance's folder is the one it always used (TDD 8.12, 8.15). Applied
    // here, in the single lookup, so session, swap and forensics all follow it.
    Some(sessions::name::state_dir_for(
        base.join("scribobulate"),
        sessions::current(),
    ))
}

/// The platform fallback, read from the process environment.
fn state_home_fallback() -> Option<PathBuf> {
    state_home_fallback_in(|var| std::env::var_os(var))
}

/// POSIX fallback: `~/.local/state`, per the XDG Base Directory spec.
///
/// Takes the environment as a lookup so a test can assert the convention —
/// `.cargo/config.toml` pins `XDG_STATE_HOME`, so no other test reaches this.
#[cfg(unix)]
fn state_home_fallback_in(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    env("HOME").map(|h| PathBuf::from(h).join(".local").join("state"))
}

/// Windows fallback: **Local** AppData, deliberately not Roaming. Session state is
/// window geometry, open tabs and per-monitor layout — machine-specific things that
/// should not follow a roaming profile onto a different machine with a different
/// screen setup. User *configuration* takes the opposite decision; see
/// `config::config_home_fallback_in`.
#[cfg(windows)]
fn state_home_fallback_in(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    env("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| env("USERPROFILE").map(|p| PathBuf::from(p).join("AppData").join("Local")))
}

#[cfg(test)]
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Run `f` with `XDG_STATE_HOME` pointed at `dir` for the duration, restoring
/// the prior value on the way out. Holds [`ENV_LOCK`] for the duration.
///
/// **Every window `f` opened is closed first, with each of its tabs' snapshots
/// discarded**, before the redirect is lifted, and on a failing test as well as a
/// passing one. A dirty tab left alive keeps a snapshot timer armed, and when it fires
/// it resolves the swap directory from `XDG_STATE_HOME` at that moment, which is
/// process-global: a later test's redirect then receives the stray write and its
/// recovery reopens it into a tab that test never asked for. Windows that existed
/// before `f` are left alone.
#[cfg(test)]
pub(crate) fn with_state_home_for_test<T>(dir: &std::path::Path, f: impl FnOnce() -> T) -> T {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _restore = RestoreStateHome {
        prev: std::env::var_os("XDG_STATE_HOME"),
        windows_before: crate::window::toplevels_for_test(),
    };
    std::env::set_var("XDG_STATE_HOME", dir);
    f()
}

/// The teardown half of [`with_state_home_for_test`], in a `Drop` so a test that fails
/// is cleaned up too. Declared after the lock guard, so it runs while the lock is held.
#[cfg(test)]
struct RestoreStateHome {
    prev: Option<std::ffi::OsString>,
    windows_before: Vec<gtk::Window>,
}

#[cfg(test)]
impl Drop for RestoreStateHome {
    fn drop(&mut self) {
        crate::window::close_windows_opened_since_for_test(&self.windows_before);
        match self.prev.take() {
            Some(v) => std::env::set_var("XDG_STATE_HOME", v),
            None => std::env::remove_var("XDG_STATE_HOME"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fallback follows the host's convention, through a fake environment — the
    /// real one has `XDG_STATE_HOME` pinned, so nothing else reaches it. Each platform
    /// asserts its own convention.
    #[test]
    fn the_state_fallback_follows_the_platform_convention() {
        use std::ffi::OsString;
        use std::path::PathBuf;
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |var: &str| {
                vars.iter()
                    .find(|(k, _)| *k == var)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        let fallback = |vars| super::state_home_fallback_in(env(vars));

        assert_eq!(fallback(&[]), None, "no base variable, no directory");
        if cfg!(windows) {
            assert_eq!(
                fallback(&[("LOCALAPPDATA", "local"), ("USERPROFILE", "profile")]),
                Some(PathBuf::from("local")),
                "LOCALAPPDATA wins"
            );
            assert_eq!(
                fallback(&[("USERPROFILE", "profile")]),
                Some(PathBuf::from("profile").join("AppData").join("Local")),
                "without LOCALAPPDATA, the profile's Local directory"
            );
        } else {
            assert_eq!(
                fallback(&[("HOME", "home")]),
                Some(PathBuf::from("home").join(".local").join("state"))
            );
        }
    }

    /// The state directory must resolve on EVERY supported platform from the real
    /// environment — no `XDG_STATE_HOME` override in sight (GEP-42).
    ///
    /// This is the shape of test that would actually have caught it. A
    /// `#[cfg(windows)]` test asserting on a path would not have: the failure was
    /// that no path was produced *at all*, silently, because the only fallback was
    /// `HOME` — a POSIX convention Windows does not set. Every other session test
    /// goes through `with_state_home_for_test`, which sets `XDG_STATE_HOME` and so
    /// masks exactly this bug.
    #[test]
    fn state_directory_resolves_without_any_xdg_override() {
        let _g = super::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var_os("XDG_STATE_HOME");
        std::env::remove_var("XDG_STATE_HOME");
        let resolved = session_path();
        match prev {
            Some(v) => std::env::set_var("XDG_STATE_HOME", v),
            None => std::env::remove_var("XDG_STATE_HOME"),
        }
        assert!(
            resolved.is_some(),
            "with XDG_STATE_HOME unset the platform fallback must still yield a \
             state path; returning None here means session save/load silently \
             no-ops and nothing persists (GEP-42)"
        );
    }
}

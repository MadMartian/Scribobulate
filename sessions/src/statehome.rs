//! Where the application's state lives: the everyday session's folder, under which every
//! named session has its own (`name::state_dir_for`). Both programs ask here, so that
//! they cannot look in different places.

use std::path::PathBuf;

/// The session manager's record of updates, in [`app_state_directory`] (SCHEMA § The
/// update record). An editor looks only for whether it is there.
pub const UPDATE_RECORD: &str = "updates.toml";

/// The everyday session's state folder, or `None` when the environment names no place, or
/// one that this process must not use ([`support::privatedir::is_usable`]).
///
/// A relative `XDG_STATE_HOME` is ignored, as the XDG specification says: each program
/// would take it from its own current folder, and the Manager's is not the editor's.
///
/// `XDG_STATE_HOME` is checked first on **every** platform and read live rather than
/// cached: GLib caches its answer on first call. Only the fallback differs, because
/// `HOME` is a POSIX convention that Windows does not set (GEP-42).
pub fn app_state_directory() -> Option<PathBuf> {
    app_state_directory_in(|var| std::env::var_os(var))
        .filter(|folder| support::privatedir::is_usable(folder))
}

/// [`app_state_directory`] of the environment `env` looks up.
fn app_state_directory_in(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    env("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .or_else(|| state_home_fallback_in(env))
        .map(|base| base.join("scribobulate"))
}

/// POSIX fallback: `~/.local/state`, per the XDG Base Directory spec.
///
/// Takes the environment as a lookup so a test can assert the convention —
/// `.cargo/config.toml` pins `XDG_STATE_HOME`, so no other test reaches this.
#[cfg(unix)]
pub fn state_home_fallback_in(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    env("HOME").map(|h| PathBuf::from(h).join(".local").join("state"))
}

/// Windows fallback: **Local** AppData, deliberately not Roaming. Session state is
/// window geometry, open tabs and per-monitor layout — machine-specific things that
/// should not follow a roaming profile onto a different machine with a different
/// screen setup. User *configuration* takes the opposite decision; see the
/// application's `config::config_home_fallback_in`.
#[cfg(windows)]
pub fn state_home_fallback_in(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    env("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| env("USERPROFILE").map(|p| PathBuf::from(p).join("AppData").join("Local")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 8.14. Mutation: a relative value taken as it is.
    #[test]
    fn a_relative_state_home_is_ignored() {
        let named = |value: &std::path::Path| {
            let value = value.as_os_str().to_owned();
            app_state_directory_in(move |var| {
                Some(match var {
                    "XDG_STATE_HOME" => value.clone(),
                    _ => std::env::temp_dir().into_os_string(),
                })
            })
        };
        let absolute = std::env::temp_dir().join("s");
        assert_eq!(named(&absolute), Some(absolute.join("scribobulate")));
        let unnamed = app_state_directory_in(|var| {
            (var != "XDG_STATE_HOME").then(|| std::env::temp_dir().into_os_string())
        });
        assert_eq!(named(std::path::Path::new("state")), unnamed);
    }
}

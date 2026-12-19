//! Where this application's own data files are looked for: the user's configuration
//! directory, then the per-user data directory, then each system data directory.
//!
//! One list, because two features read files a package installs and a user may override
//! (the reading themes, the spelling dictionaries), and a search order written twice is
//! one that drifts. What each does with the candidates differs and stays with it: a
//! themes file is the first one that exists (`theme::read_first_existing`), dictionaries
//! are gathered from all of them (`spell::dictionary::discover`).

use std::path::{Path, PathBuf};

/// The directories the search path is derived from, snapshotted once.
///
/// **A data seam, not a trait.** Reading `config::user_config_dir()`,
/// `glib::user_data_dir()` and `glib::system_data_dirs()` inline made every rule SCHEMA
/// states about the search path — row ordering, `$XDG_DATA_DIRS` being *iterated* rather
/// than hard-coded to `/usr/share` — reachable only by mutating `std::env`, which is
/// process-global and breaks `cargo test`'s parallelism. SCHEMA records that this is not
/// hypothetical: the ordering once made user theme overrides unreachable on Windows
/// outright.
///
/// The split that buys the tests is between *"where would I look?"* (pure, over this
/// struct) and *"read what is there"* (each caller's thin I/O).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SearchBases {
    /// The user's configuration directory — row 1, the override.
    pub(crate) config: Option<PathBuf>,
    /// The per-user data directory — row 2.
    pub(crate) data_home: PathBuf,
    /// The system data directories, **in order** — row 3, one candidate each.
    pub(crate) system_dirs: Vec<PathBuf>,
}

impl SearchBases {
    /// The bases this host actually offers.
    ///
    /// ⚠️ **`XDG_CONFIG_HOME` is snapshotted, never read through GLib** — see
    /// [`crate::config::user_config_dir`]. `XDG_DATA_HOME`/`XDG_DATA_DIRS` are untouched
    /// by that redirect, so the GLib helpers are correct and order-independent for those.
    pub(crate) fn from_env() -> SearchBases {
        SearchBases {
            config: crate::config::user_config_dir(),
            data_home: glib::user_data_dir(),
            system_dirs: glib::system_data_dirs(),
        }
    }

    /// Every candidate path for `leaf` (a file or directory name under `scribobulate/`),
    /// **in search order**. Pure.
    ///
    /// `system_dirs` is *iterated* and never hard-coded to `/usr/share` — on a KDE box its
    /// first entry is `/usr/share/plasma`, so a hard-coded path works on GNOME and fails
    /// there.
    pub(crate) fn candidates(&self, leaf: &str) -> Vec<PathBuf> {
        let at = |dir: &Path| dir.join("scribobulate").join(leaf);
        let mut paths = Vec::with_capacity(2 + self.system_dirs.len());
        paths.extend(self.config.as_deref().map(at));
        paths.push(at(&self.data_home));
        paths.extend(self.system_dirs.iter().map(|d| at(d)));
        paths
    }
}

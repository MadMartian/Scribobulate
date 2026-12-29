//! Reading the reader's `keymap.toml`, and putting the merged keymap in force at
//! startup. The file is untrusted (SCHEMA § Keymap file,
//! "Limits and refusals"): it is read only if it is a regular file within
//! [`super::MAX_FILE_BYTES`], through the project's one admission test.

use super::{FileError, Outcome, Wording};
use crate::accel::Platform;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Where the reader's keymap lives: `keymap.toml` beside `themes.toml`, in the user
/// configuration directory (`~/.config/scribobulate/` on Linux,
/// `%APPDATA%\scribobulate\` on Windows). From `config::user_config_dir`, never
/// GLib's (the Compose workaround redirects `XDG_CONFIG_HOME` and GLib caches it).
pub(crate) fn user_keymap_path() -> Option<PathBuf> {
    crate::config::user_config_dir().map(|d| d.join("scribobulate").join("keymap.toml"))
}

/// The reader's keymap text: `None` when there is no file, `Some(Err)` when there is
/// one that cannot be used.
///
/// The type test runs on the path first, so a FIFO or device is never opened (opening
/// a FIFO for reading blocks until a writer appears); then again on the open
/// handle, with the read bounded by `take`, so a file swapped or grown in between is
/// still held to the limits. A FIFO swapped in after the first test still blocks the
/// open; that needs write access to the reader's own configuration directory.
pub(crate) fn read_user_file(path: &Path) -> Option<Result<String, FileError>> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => return Some(Err(FileError::Io(e.to_string()))),
    };
    if let Err(refusal) = admit(&meta) {
        return Some(Err(refusal));
    }
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) => return Some(Err(FileError::Io(e.to_string()))),
    };
    match file.metadata() {
        Ok(m) => {
            if let Err(refusal) = admit(&m) {
                return Some(Err(refusal));
            }
        }
        Err(e) => return Some(Err(FileError::Io(e.to_string()))),
    }
    let mut bytes = Vec::new();
    if let Err(e) = file.take(super::MAX_FILE_BYTES + 1).read_to_end(&mut bytes) {
        return Some(Err(FileError::Io(e.to_string())));
    }
    if bytes.len() as u64 > super::MAX_FILE_BYTES {
        return Some(Err(FileError::TooLarge));
    }
    Some(String::from_utf8(bytes).map_err(|_| FileError::NotUtf8))
}

fn admit(meta: &std::fs::Metadata) -> Result<(), FileError> {
    crate::limits::is_regular_file_within(meta, super::MAX_FILE_BYTES).map_err(|r| match r {
        crate::limits::LoadRefusal::NotARegularFile => FileError::NotARegularFile,
        crate::limits::LoadRefusal::TooLarge { .. } => FileError::TooLarge,
    })
}

/// The most problem lines written to the log for one startup.
const MAX_LOGGED_PROBLEMS: usize = 20;

/// Log what the merge found: the file error, or each problem up to
/// [`MAX_LOGGED_PROBLEMS`] lines and a count of the rest, worded by `w`.
pub(crate) fn log_outcome(outcome: &Outcome, path: &Path, w: &Wording<'_>) {
    if let Some(e) = &outcome.file_error {
        log::warn!(
            "keymap: {} not read because {e}; using the usual shortcuts",
            support::quoted::escaped(&path.display().to_string())
        );
        return;
    }
    if outcome.problems.is_empty() {
        log::info!(
            "keymap: applied {}",
            support::quoted::escaped(&path.display().to_string())
        );
        return;
    }
    log::warn!(
        "keymap: {} applied with {} problem(s):",
        support::quoted::escaped(&path.display().to_string()),
        outcome.problems.len()
    );
    for p in outcome.problems.iter().take(MAX_LOGGED_PROBLEMS) {
        log::warn!("keymap:   {}", p.describe(w));
    }
    if outcome.problems.len() > MAX_LOGGED_PROBLEMS {
        log::warn!(
            "keymap:   …and {} more",
            outcome.problems.len() - MAX_LOGGED_PROBLEMS
        );
    }
}

/// The keymap a startup puts in force, and the status-bar sentence it earns: the
/// shipped keymap for `platform` with the reader's file at `path` (if any) merged over
/// it. `label` gives a command's menu label, and `None` for a name no command has. Pure
/// apart from reading `path`, so it is tested against a real file.
pub(crate) fn startup_keymap(
    path: Option<&Path>,
    platform: Platform,
    label: &dyn Fn(&str) -> Option<String>,
) -> (super::Keymap, Option<String>) {
    let base = super::shipped(platform);
    let Some(path) = path else {
        return (base, None);
    };
    let Some(user) = read_user_file(path) else {
        return (base, None);
    };
    let known = |name: &str| label(name).is_some();
    let outcome = super::resolve(&base, Some(user), platform, &known);
    log_outcome(&outcome, path, &Wording { platform, label });
    let notice = super::notice(&outcome);
    (outcome.keymap, notice)
}

/// Read the reader's keymap, merge it over this platform's shipped keymap, put the
/// result in force, and return the status-bar sentence it earns, if any. Called once
/// from application startup, before anything binds or shows a shortcut. `label` is as
/// for [`startup_keymap`].
pub(crate) fn install_for_startup(label: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let path = user_keymap_path();
    let (keymap, notice) = startup_keymap(path.as_deref(), Platform::host(), label);
    if super::install(keymap) {
        notice
    } else {
        // The shipped keymap was already in force, so the reader's was not applied:
        // say so rather than describe a merge that never took effect.
        path.filter(|p| p.exists())
            .map(|_| super::NOT_READ_NOTICE.to_string())
    }
}

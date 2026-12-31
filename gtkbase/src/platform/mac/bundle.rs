//! Point GTK at the data staged inside the application's `.app`, for both of its programs.
//!
//! `packaging/macos/bundle.sh` copies the icon themes, the GSettings schemas and the
//! gdk-pixbuf loaders into `Scribobulate.app`, and GTK finds none of it by itself: it looks
//! in the prefix it was compiled against, which a recipient does not have. Both programs
//! need the same paths, from the same bundle: the editor's is the one it runs from, the
//! session manager's the one it is nested in (`Contents/Helpers/ScribManager.app`).
//!
//! **The Manager cannot live on what it inherits.** `open` hands it the environment of the
//! editor that started it, the loader cache that editor wrote among it, and that cache is
//! the editor's own: once that editor has ended, the next one sweeps it, and the Manager's
//! first window then has no SVG loader. Nor is `GSETTINGS_SCHEMA_DIR` passed on at all. So it
//! sets its own, in two steps ([`prepare_for_a_window`], [`write_the_prepared_cache`]),
//! because it has other threads by the time a window is asked for.
//!
//! All of it is inert outside a bundle: a `cargo run` and the test suites take an early
//! return, so a developer's Homebrew paths keep working.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A loader cache is `<temp dir>/<this><pid>-<rest>.cache`. Regenerated every launch rather
/// than cached, because it encodes the bundle's ABSOLUTE path and the bundle can be moved
/// between launches — a stale one would name a directory that is no longer there.
///
/// **One file per process, never a shared name.** A fixed name is rewritten by every
/// launch of every copy of the bundle, so the cache gdk-pixbuf reads at its first image
/// need not be the one the editor checked at startup: another copy, launched in between,
/// puts its own loader paths there. The pid is what [`sweep_dead_caches`] reads.
pub const LOADER_CACHE_PREFIX: &str = "scribobulate-loaders-";

/// Set the search paths for a run from the bundle whose `Contents` is `contents`, and write
/// this process's loader cache; the cache's path when one was written. A no-op, `None`, for
/// a bundle without staged data.
///
/// Call before GTK initialises, and while this process has one thread: it sets the
/// environment. Every failure here is soft: the program still starts, with whatever GTK
/// finds by itself, because a missing icon theme is a degraded window and refusing to
/// launch over it would be worse than the defect.
pub fn configure_paths(contents: &Path) -> Option<PathBuf> {
    let resources = set_search_paths(contents)?;

    // The loader cache has to be rewritten rather than shipped ready to use, because the
    // absolute paths inside it are only knowable once the bundle is somewhere. A failure
    // leaves gdk-pixbuf on its compiled-in cache.
    let temp = std::env::temp_dir();
    sweep_dead_caches(&temp);
    let cache = install_loader_cache(
        &resources.join("loaders.cache"),
        &contents.join("Frameworks"),
        &temp,
    )?;
    std::env::set_var("GDK_PIXBUF_MODULE_FILE", &cache);
    Some(cache)
}

/// The cache [`prepare_for_a_window`] named, and what [`write_the_prepared_cache`] makes it
/// from.
struct Prepared {
    template: PathBuf,
    loaders_dir: PathBuf,
    cache: PathBuf,
}

static PREPARED: OnceLock<Prepared> = OnceLock::new();

/// Everything [`configure_paths`] does, for a program that starts GTK only when a window is
/// wanted, if ever, but the loader cache: the environment now, at the start, while there is
/// one thread, with `GDK_PIXBUF_MODULE_FILE` naming a cache of this process's that
/// [`write_the_prepared_cache`] writes when the window is wanted. Nothing reads that file
/// before GTK starts. A no-op outside a bundle with staged data.
pub fn prepare_for_a_window(contents: &Path) {
    let Some(resources) = set_search_paths(contents) else {
        return;
    };
    let cache = prepared_cache(&std::env::temp_dir(), std::process::id());
    std::env::set_var("GDK_PIXBUF_MODULE_FILE", &cache);
    let _ = PREPARED.set(Prepared {
        template: resources.join("loaders.cache"),
        loaders_dir: contents.join("Frameworks"),
        cache,
    });
}

/// Write the cache [`prepare_for_a_window`] named, sweeping the dead processes' first. Call
/// before GTK initialises; again, or without the preparation, it does nothing.
pub fn write_the_prepared_cache() {
    static WRITTEN: OnceLock<()> = OnceLock::new();
    let Some(prepared) = PREPARED.get() else {
        return;
    };
    WRITTEN.get_or_init(|| {
        if let Some(dir) = prepared.cache.parent() {
            sweep_dead_caches(dir);
        }
        if !write_cache(&prepared.template, &prepared.loaders_dir, &prepared.cache) {
            log::warn!(
                "the loader cache {} could not be written; images may not show",
                prepared.cache.display()
            );
        }
    });
}

/// The cache [`prepare_for_a_window`] names for the process `pid`, in `dir`. Distinct from
/// [`install_loader_cache`]'s, whose suffix is a number.
fn prepared_cache(dir: &Path, pid: u32) -> PathBuf {
    dir.join(format!("{LOADER_CACHE_PREFIX}{pid}-window.cache"))
}

/// Write `template`, absolutized against `loaders_dir`, to `target`, this process's name. A
/// file already there can only be one a dead process of the same pid left, and it is
/// replaced. Created exclusively (mode 0600), so nothing else holds it.
fn write_cache(template: &Path, loaders_dir: &Path, target: &Path) -> bool {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let Ok(template) = std::fs::read_to_string(template) else {
        return false;
    };
    let text = absolutize_loader_cache(&template, loaders_dir);
    let _ = std::fs::remove_file(target);
    let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(target)
    else {
        return false;
    };
    if file.write_all(text.as_bytes()).is_err() {
        let _ = std::fs::remove_file(target);
        return false;
    }
    true
}

/// Point `XDG_DATA_DIRS` and `GSETTINGS_SCHEMA_DIR` into the bundle at `contents`, and
/// return its `Resources`; `None`, with nothing set, when it has no staged data.
fn set_search_paths(contents: &Path) -> Option<PathBuf> {
    let resources = contents.join("Resources");
    let share = resources.join("share");
    if !share.is_dir() {
        // A bundle without staged data — an older build, or one assembled by hand. Leave
        // the environment alone rather than pointing GTK at directories that do not exist.
        return None;
    }

    // Icon themes, and anything else GTK resolves through the XDG data path.
    //
    // PREPENDED, AND THE FALLBACK IS NOT AN EMPTY STRING. Setting this variable REPLACES
    // the platform default rather than adding to it — measured by the Windows seat, whose
    // state E pointed it at one unrelated directory and broke a lookup that had been
    // working, because the default was what had been carrying it. So when the variable is
    // unset, the XDG default has to be written back explicitly or this function silently
    // takes /usr/local/share and /usr/share away from every other data lookup in the
    // process. A value already set is the operator's and outranks ours.
    //
    // The entry is the `share` ROOT, never a directory below it: consumers append their
    // own subdirectory (`gtksourceview-5/language-specs`, `icons/…`), so an entry one
    // level deeper looks correct in a listing and matches nothing.
    const XDG_DEFAULT: &str = "/usr/local/share:/usr/share";
    let existing = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let tail = if existing.is_empty() {
        XDG_DEFAULT
    } else {
        existing.as_str()
    };
    std::env::set_var(
        "XDG_DATA_DIRS",
        format!("{}:{tail}", share.to_string_lossy()),
    );

    let schemas = share.join("glib-2.0").join("schemas");
    if schemas.is_dir() {
        std::env::set_var("GSETTINGS_SCHEMA_DIR", &schemas);
    }
    Some(resources)
}

/// Rewrite a `loaders.cache` so every module is named by ABSOLUTE path.
///
/// The staged cache holds bare basenames, and a bare name is the one spelling that is
/// silently wrong here: gdk-pixbuf passes the string to `g_module_open` verbatim on a
/// non-relocatable build (Homebrew's is `-Drelocatable=false`), and a name with no slash
/// then falls through to the dynamic loader's own search. On the machine that built the
/// bundle that search finds Homebrew's copy and everything works; on the recipient's it
/// finds nothing and images silently fail to decode. Absolute is also the spelling that
/// stays correct if that build flag ever flips, since the relocatable branch passes an
/// absolute path through unchanged.
///
/// Module lines are the ones starting with `"` at column zero; every other line —
/// comments, the MIME/extension/signature blocks, blank lines — is copied through
/// untouched. `# LoaderDir = …` is a comment and inert, so it is deliberately not special
/// cased.
pub fn absolutize_loader_cache(cache: &str, loaders_dir: &Path) -> String {
    let mut out = String::with_capacity(cache.len() + 512);
    for line in cache.lines() {
        match module_basename(line) {
            Some(name) => {
                let full = loaders_dir.join(name);
                out.push('"');
                out.push_str(&full.to_string_lossy());
                out.push_str("\"\n");
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// The module basename a cache line names, if it is a module line.
///
/// A module line is a quoted path ALONE on the line. The blocks beneath one also begin
/// with a quote — `"image/png" ""` and so on — so quoting is not the discriminator and
/// treating it as one would rewrite MIME types into filesystem paths.
pub fn module_basename(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('"')?;
    let inner = rest.strip_suffix('"')?;
    if inner.is_empty() || inner.contains('"') {
        return None;
    }
    Some(inner.rsplit('/').next().unwrap_or(inner))
}

/// Write the staged cache `template`, absolutized against `loaders_dir`, to a file of
/// this process's own in `dir`, and return its path; `None` when nothing was written.
///
/// Created exclusively (`O_EXCL`, mode 0600), so no other process's file is ever
/// overwritten or reused, and nothing else holds this one: the content read back is the
/// content written. That is also why it needs no write-then-rename: nobody but this
/// process reads it, and only after this returns. A name left by an earlier process
/// that had this pid is skipped for the next suffix.
pub fn install_loader_cache(template: &Path, loaders_dir: &Path, dir: &Path) -> Option<PathBuf> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let text = absolutize_loader_cache(&std::fs::read_to_string(template).ok()?, loaders_dir);
    let pid = std::process::id();
    for n in 0..16 {
        let target = dir.join(format!("{LOADER_CACHE_PREFIX}{pid}-{n}.cache"));
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&target)
        {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        };
        if file.write_all(text.as_bytes()).is_err() {
            let _ = std::fs::remove_file(&target);
            return None;
        }
        return Some(target);
    }
    None
}

/// Delete the loader caches in `dir` left by processes that have exited, so one file per
/// launch does not accumulate. A file whose pid is alive, or that is not ours, is left.
pub fn sweep_dead_caches(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|n| n.strip_prefix(LOADER_CACHE_PREFIX))
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(pid, _)| pid.parse::<libc::pid_t>().ok())
        else {
            continue;
        };
        if !process_is_alive(pid) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Whether `pid` names a live process. Only `ESRCH` is "dead": `EPERM` means it exists.
fn process_is_alive(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 sends nothing; it only checks that the process exists.
    pid > 0
        && (unsafe { libc::kill(pid, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH))
}

#[cfg(test)]
mod tests {
    use super::{prepared_cache, sweep_dead_caches, write_cache, LOADER_CACHE_PREFIX};

    /// The Manager's cache is its own: named by its pid, kept by the sweep while it lives,
    /// and swept once it has ended. Mutations: a name the sweep cannot read a pid from, or
    /// another process's.
    #[test]
    fn a_prepared_cache_is_swept_only_once_its_process_has_ended() {
        let dir = tempfile::tempdir().unwrap();
        let ours = prepared_cache(dir.path(), std::process::id());
        let name = ours.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with(LOADER_CACHE_PREFIX), "{name}");
        std::fs::write(&ours, "").unwrap();
        // Far above any pid macOS hands out (`kern.maxproc` is in the thousands).
        let dead = prepared_cache(dir.path(), 999_999);
        std::fs::write(&dead, "").unwrap();
        sweep_dead_caches(dir.path());
        assert!(ours.exists(), "a live process's");
        assert!(!dead.exists(), "a dead one's");
    }

    /// Written lazily, the cache names every module absolutely, and replaces what a dead
    /// process of the same pid left there. Mutations: the template copied as it is; a file
    /// in the way kept.
    #[test]
    fn the_prepared_cache_is_written_whole_over_a_leftover() {
        let dir = tempfile::tempdir().unwrap();
        let template = dir.path().join("loaders.cache");
        std::fs::write(
            &template,
            "\"libpixbufloader_svg.so\"\n\"svg\" 6 \"gdk-pixbuf\"\n",
        )
        .unwrap();
        let frameworks = dir.path().join("Frameworks");
        let target = prepared_cache(dir.path(), std::process::id());
        std::fs::write(&target, "left by another").unwrap();
        assert!(write_cache(&template, &frameworks, &target));
        let written = std::fs::read_to_string(&target).unwrap();
        let module = frameworks.join("libpixbufloader_svg.so");
        assert!(
            written.starts_with(&format!("\"{}\"\n", module.display())),
            "{written}"
        );
        assert!(written.contains("\"svg\" 6"), "{written}");
        assert!(!written.contains("left by another"));
    }

    /// No template, no file: the cache is not written empty.
    #[test]
    fn a_missing_template_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let target = prepared_cache(dir.path(), std::process::id());
        assert!(!write_cache(&dir.path().join("none"), dir.path(), &target));
        assert!(!target.exists());
    }
}

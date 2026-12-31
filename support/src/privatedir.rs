//! A directory private to the owning user: where the application keeps what names the
//! documents a reader had open, and what a crash left behind.

use std::path::Path;

/// Where two copies of the application meet: a folder of the user's own under `base`, which
/// may be a directory everyone can write to.
#[cfg(unix)]
pub fn rendezvous_dir(base: &Path) -> std::path::PathBuf {
    // SAFETY: takes nothing and cannot fail.
    let uid = unsafe { libc::getuid() };
    base.join(format!("scribobulate-{uid}"))
}

/// Whether this process has rights that the user's ordinary programs lack, so that what
/// those can change must not lead it. Windows alone tells the two apart.
pub fn outranks_the_user() -> bool {
    #[cfg(windows)]
    return crate::platform::win32::privacy::outranks_the_user();
    #[cfg(not(windows))]
    false
}

/// Whether what is in the state directory `dir` may be read: `false` where an elevated
/// process on Windows would not write there either. Judged once for each directory.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn is_usable(dir: &Path) -> bool {
    #[cfg(windows)]
    return crate::platform::win32::privacy::is_usable(dir);
    #[cfg(not(windows))]
    true
}

/// The first directory this process refused, by [`is_usable`] or [`create_state_dir`], and
/// why.
pub fn refused() -> Option<(std::path::PathBuf, String)> {
    #[cfg(windows)]
    return crate::platform::win32::privacy::refused_folder();
    #[cfg(not(windows))]
    None
}

/// Create the new folder `name` where only administrators can put anything in its place, and
/// say where it is: for a process of which [`outranks_the_user`] is true, and no other.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn create_administrators_dir(name: &str) -> std::io::Result<std::path::PathBuf> {
    #[cfg(windows)]
    return crate::platform::win32::privacy::create_administrators_directory(name);
    #[cfg(not(windows))]
    Err(std::io::ErrorKind::Unsupported.into())
}

/// The folders [`create_administrators_dir`] made that are still there, of those called as
/// `is_ours` says. Nobody but administrators can have changed or replaced one.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn administrators_dirs(
    is_ours: impl Fn(&str) -> bool,
) -> std::io::Result<Vec<std::path::PathBuf>> {
    #[cfg(windows)]
    return crate::platform::win32::privacy::administrators_directories(is_ours);
    #[cfg(not(windows))]
    Ok(Vec::new())
}

/// Create the state directory **private to the owning user**, and tighten it if an
/// earlier version left it open.
///
/// **The one place the state directory comes into existence.** Three call sites created
/// it with a bare `create_dir_all` — `session::save`, `forensics::sink`,
/// `forensics::report` — which is `0777 & !umask`, so under the common `umask 0002` it
/// landed at **0775**. MEASURED on the reference machine before this existed:
///
/// ```text
/// drwxrwxr-x  ~/.local/state/scribobulate
/// -rw-rw-r--  session.toml
/// ```
///
/// Group- and world-readable, and `session.toml` records **the paths of every open
/// document** along with window geometry. The crash reports beside it were correctly
/// `0600` via [`crate::forensics::private_options`], but a private file in a traversable
/// directory still leaks its *name*, and these names carry a timestamp and a pid.
///
/// **Why the directory and not each file.** `session.toml` is written through
/// `atomic_io::write_atomic`, which deliberately *relaxes* a new file from its private
/// creation mode to the umask default — correct, because the same function saves the
/// user's own documents, where forcing `0600` would be wrong. So there is no per-file fix
/// that does not either break document saving or get re-omitted at the next call site.
/// A `0700` directory subsumes all of it: nothing inside is reachable by another user
/// whatever its own mode says.
///
/// That is also the **platform-symmetric** answer. The Windows seat measured the identical
/// exposure there and reached the same place from the other direction: `OpenOptionsExt`
/// has no security-descriptor hook, so file-level privacy is not expressible at all, and
/// the fix is a PROTECTED DACL on the directory that everything inside then inherits.
/// POSIX inheritance is traversal rather than ACEs, but the seam is the same one, which is
/// what lets TDD 21.12 be stated once for both platforms instead of per-platform.
/// `0700` is also what the XDG Base Directory spec asks for.
///
/// Existing directories are tightened, not just new ones — otherwise every installation
/// that has already run keeps the open mode forever, which is the same
/// only-applies-on-creation trap that made the signal handler's `0600` a no-op
/// (GTK4Rs/AP-108/GTK4Rs/AP-130). Only this app's own leaf directory is touched, never a parent.
pub fn create_state_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        // Whether this is a MIGRATION or a fresh creation, decided before creating.
        //
        // An unconditional tighten would be simpler and equally safe — and that is what
        // this did first. It was wrong in a way worth recording: it made the creation
        // mode dead weight, because the chmod that followed corrected 0755 just as
        // happily as it corrected 0775. MUTATION-TESTED: changing `.mode(0o700)` to
        // `.mode(0o755)` left the guard GREEN. Two mechanisms where one carries the
        // property is a mechanism nothing tests, and this round is largely about those.
        //
        // Splitting them makes each load-bearing: creation privacy is what leaves no
        // window in which the directory exists world-readable (a chmod-after-create has
        // one), and the tighten is what reaches installations that already ran. Racing
        // this only loses if another process creates the directory between the check and
        // the create — and the only thing that does is another instance of this app,
        // which creates it 0700.
        let migrating = std::fs::symlink_metadata(dir).is_ok();
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        if migrating {
            // `create_dir_all` leaves an EXISTING directory's mode alone, so a tree made
            // by an earlier build stays 0775 until something narrows it.
            //
            // **A tighten that does not take is an error, as on Windows.** An existing
            // directory has no `0700`-created floor under it: if the chmod is refused
            // (owned by someone else, a read-only mount) the directory stays readable by
            // other local users, and callers writing unsaved document text into it must
            // be able to decline. The session save already degrades on an `Err`.
            let meta = std::fs::metadata(dir)?;
            if meta.permissions().mode() & 0o077 != 0 {
                if let Err(e) =
                    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                {
                    log::warn!(
                        // The name this record has always been filed under.
                        target: "scribobulate::session::statedir",
                        "state dir {}: could not narrow mode {:o} to 0700: {e}",
                        dir.display(),
                        meta.permissions().mode() & 0o777
                    );
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        // Windows needs a PROTECTED DACL, which `std::fs` cannot express — hence the
        // seam. `create_private_directory` creates with `SECURITY_ATTRIBUTES` so there
        // is no instant in which the directory exists unprotected, and tightens an
        // existing one through its handle, mirroring the create/migrate split above for
        // the same reason: a creation-time-only fix reaches nobody who has already run
        // the app. An elevated process tightens nothing, and refuses one that is open.
        //
        // The error is PROPAGATED, not swallowed. Unlike the unix tighten there is no
        // `0700`-created floor underneath a failure here: if the DACL does not land the
        // directory may be genuinely writable by other local users, and callers writing
        // unsaved document text into it need to be able to decline. See
        // `platform/win32/privacy.rs` for the measured exposure this closes.
        crate::platform::win32::create_private_directory(dir)
    }
    #[cfg(all(not(unix), not(windows)))]
    {
        std::fs::create_dir_all(dir)
    }
}

#[cfg(unix)]
/// Create, or validate a pre-existing, directory that only its owner can
/// enter — the actual access-control boundary for the whole handoff.
///
/// QA round R1, finding R1-S01: a bare shared temp directory (`/tmp` when
/// `$TMPDIR` is unset, and even a real per-user `$TMPDIR` is still just "not
/// world-writable", not "world-unreadable") lets a local attacker pre-create
/// the lock/socket filenames themselves, at a mode of their own choosing, and
/// either hijack a forwarded document path or wedge every future launch by
/// holding the lock. Putting both files one level down, inside a directory
/// only `getuid()` can *traverse into*, removes that class of attack
/// entirely: path resolution requires search (`x`) permission on every
/// parent path component, so a `0700` directory makes everything inside it
/// unreachable to every other local user — regardless of what mode ends up on
/// the files themselves. This is also why R1-S02's socket-narrowing race is
/// no longer the primary defence: it still happens (where each socket is bound,
/// belt-and-braces), but the directory is what actually
/// keeps other users out during the window before that narrowing runs.
///
/// A pre-existing entry is trusted only if it is *exactly* ours: a real
/// directory — `symlink_metadata` does not follow links, so a symlink here
/// reports its own type and fails `is_dir()`, never the target's — owned by
/// us, with no group/other permission bits at all. Anything else is refused
/// rather than reused: repairing a suspicious directory in place would just
/// be R1-S02's original mistake (best-effort narrowing after the fact) one
/// level up.
///
/// `/tmp` itself carries the sticky bit on macOS, so once this directory is
/// created no other local user can unlink or replace it out from under a
/// later check even though `/tmp` is world-writable — only its owner (or
/// root) can remove an entry they don't own from a sticky directory.
pub fn ensure_private_dir(dir: &Path) -> bool {
    said(make_private_dir(dir))
}

#[cfg(unix)]
fn said(made: std::io::Result<()>) -> bool {
    made.map_err(|e| log::warn!("rendezvous: {e}")).is_ok()
}

#[cfg(unix)]
/// [`ensure_private_dir`] for a caller that says for itself why not, or not every time.
pub fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    // Create first and verify on `AlreadyExists`, never look first and then create:
    // launches started together (the default instance and a named one) race here, and
    // the loser of a look-then-create gets `EEXIST` for a directory that did not exist
    // when it looked. Refusing that left the process with its handoff off. An entry
    // that appeared mid-race is held to exactly the same check as one that was there
    // first, because nothing says it is the winner's and not an attacker's.
    //
    // `DirBuilder::mode` can only be narrowed by the process umask, never widened by
    // it — umask clears requested bits, it never sets ones we didn't ask for — so a
    // `0700` request can never produce a directory with group/other bits set,
    // regardless of the ambient umask. No follow-up `chmod` is needed for correctness;
    // unlike R1-S02's socket narrowing, there is no window here where the directory
    // exists at a looser mode.
    use std::os::unix::fs::DirBuilderExt;
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(0o700);
    match builder.create(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => check_private_dir(dir),
        Err(e) => Err(std::io::Error::new(
            e.kind(),
            format!("cannot create {}: {e}", dir.display()),
        )),
    }
}

#[cfg(unix)]
/// Whether the existing entry at `dir` is exactly ours: a real directory (not a
/// symlink), owned by this uid, with no group/other bits. Creates nothing.
pub fn check_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let uid = unsafe { libc::getuid() };
    let meta = std::fs::symlink_metadata(dir).map_err(|e| {
        std::io::Error::new(e.kind(), format!("cannot inspect {}: {e}", dir.display()))
    })?;
    let is_dir = meta.file_type().is_dir();
    let owner_uid = meta.uid();
    let mode = meta.mode();
    if is_dir && owner_uid == uid && mode & 0o077 == 0 {
        return Ok(());
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        format!(
            "refusing pre-existing {} (is_dir={is_dir}, uid={owner_uid}, expected {uid}, mode={mode:#o}); not used",
            dir.display()
        ),
    ))
}

#[cfg(test)]
mod tests {
    /// The state directory is private to its owner, and an over-permissive one is
    /// tightened (QA round 5, M-6's Linux half).
    ///
    /// MEASURED before the fix, on the reference machine under the default `umask 0002`:
    /// `drwxrwxr-x ~/.local/state/scribobulate` holding `-rw-rw-r-- session.toml` — the
    /// paths of every open document, world-readable. The crash reports beside it were
    /// already `0600`, which is why this went unnoticed: the per-file seam was correct
    /// and the directory containing it was not, so a private file sat in a traversable
    /// directory advertising its own name.
    ///
    /// Both halves are asserted because each is now load-bearing, and getting that true
    /// took a second attempt worth recording: the first version tightened
    /// unconditionally, which made the *creation* mode untested dead weight —
    /// MUTATION-TESTED, `.mode(0o700)` → `.mode(0o755)` stayed GREEN, because the chmod
    /// that followed corrected either one. `create_state_dir` now tightens only when
    /// migrating, so this kills both mutants: 0755-at-creation fails the fresh case, and
    /// dropping the tighten fails the stale case. The stale case is the
    /// only-applies-on-creation trap that made the signal handler's `0600` a no-op.
    ///
    /// **Both platforms now assert, by their own privacy mechanism.** Windows carries the
    /// property on a PROTECTED DACL rather than on mode bits, so the Windows arm reads
    /// the DACL back out of the OS and checks the same two things the unix arm does: that
    /// a freshly created directory is private, and (beside the code that does it) that one an
    /// earlier build left open is TIGHTENED. Asserting the SDDL we passed in would prove nothing — this
    /// reads what the OS stored.
    #[test]
    fn the_state_directory_is_private_to_its_owner() {
        #[cfg(windows)]
        {
            use super::create_state_dir;

            // `P` in the DACL flags is the protected bit — inheritance severed. Without
            // it our ACEs would sit alongside the inherited permissive ones and the
            // directory would still be exposed, which is the exact defect this closes.
            // `AU` (Authenticated Users) and `BU` (BUILTIN\Users) are the two the
            // off-profile volume was granting; on a second volume they arrived as
            // `(I)(M)` — MODIFY, not merely read.
            let assert_private = |dir: &std::path::Path, case: &str| {
                let sddl = crate::platform::win32::directory_dacl_sddl(dir)
                    .unwrap_or_else(|| panic!("{case}: could not read the DACL back"));
                assert!(
                    // An elevated process has judged what it inherits instead.
                    sddl.starts_with("D:P") || super::outranks_the_user(),
                    "{case}: DACL is not PROTECTED, so it still inherits: {sddl}",
                );
                for principal in [";AU)", ";BU)", ";WD)"] {
                    assert!(
                        !sddl.contains(principal),
                        "{case}: DACL still grants {principal}: {sddl}",
                    );
                }
            };

            let base = std::env::temp_dir().join(format!(
                "scrib-dacl-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&base);

            // Fresh creation: never open for an instant.
            let fresh = base.join("fresh");
            create_state_dir(&fresh).expect("create");
            assert_private(&fresh, "freshly created");

            // One an earlier build left open: `platform/win32/privacy/existing/tests.rs`,
            // since what becomes of it depends on whether this process is elevated.

            let _ = std::fs::remove_dir_all(&base);
        }
        #[cfg(all(not(unix), not(windows)))]
        {
            crate::testsymlink::skipped(
                "TDD 21.12 state-directory permissions",
                "neither POSIX modes nor Windows ACLs apply on this platform",
            );
        }
        #[cfg(unix)]
        {
            use super::create_state_dir;
            use std::os::unix::fs::PermissionsExt;
            use std::path::Path;
            let tmp = tempfile::tempdir().unwrap();
            let mode_of = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;

            // Freshly created, including intermediate components.
            let fresh = tmp.path().join("state").join("scribobulate");
            create_state_dir(&fresh).expect("create");
            assert_eq!(
                mode_of(&fresh),
                0o700,
                "a new state directory must not be readable by anyone else — it holds \
                 session.toml, which records the path of every open document"
            );

            // An existing directory left open by an earlier build is tightened.
            let stale = tmp.path().join("stale");
            std::fs::create_dir_all(&stale).unwrap();
            std::fs::set_permissions(&stale, std::fs::Permissions::from_mode(0o775)).unwrap();
            assert_eq!(mode_of(&stale), 0o775, "precondition: the pre-fix mode");
            create_state_dir(&stale).expect("create over an existing directory");
            assert_eq!(
                mode_of(&stale),
                0o700,
                "an installation that has already run keeps its open directory forever \
                 unless creation also narrows an existing one"
            );

            // And the point of doing this at the directory: a file inside keeps whatever
            // mode its own writer chose (write_atomic deliberately relaxes new files, so
            // that documents are not forced to 0600) and is still unreachable to others,
            // because reaching it requires traversing this directory.
            let inside = fresh.join("session.toml");
            std::fs::write(&inside, "x").unwrap();
            assert_eq!(
                mode_of(fresh.as_path()) & 0o077,
                0,
                "no group/other bits on the directory is what protects {}",
                inside.display()
            );
        }
    }

    /// TDD 22.15. Mutation: on Windows, a file there given a directory's permissions and
    /// taken for one.
    #[test]
    fn a_file_where_the_state_directory_belongs_is_no_directory() {
        let parent = tempfile::tempdir().unwrap();
        let file = parent.path().join("swap");
        std::fs::write(&file, "").unwrap();
        assert!(super::create_state_dir(&file).is_err());
    }

    /// An existing directory that others can enter is refused, whether it was there
    /// first or appeared mid-race. Mutation: any existing entry accepted.
    #[test]
    fn an_existing_directory_others_can_enter_is_still_refused() {
        #[cfg(not(unix))]
        crate::testsymlink::skipped("TDD 33.19", "no POSIX modes on this platform");
        #[cfg(unix)]
        {
            use super::ensure_private_dir;
            use std::os::unix::fs::PermissionsExt;

            let root = tempfile::tempdir().unwrap();
            let dir = root.path().join("open");
            std::fs::create_dir(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(!ensure_private_dir(&dir));
            let link = root.path().join("link");
            std::os::unix::fs::symlink(root.path(), &link).unwrap();
            assert!(
                !ensure_private_dir(&link),
                "a symlink is never the meeting place"
            );
        }
    }
}

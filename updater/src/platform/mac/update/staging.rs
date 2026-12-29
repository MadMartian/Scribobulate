//! Where the new bundle is made ready, and exchanging it with the installed one.
//!
//! Everything lies in the per-user temporary folder macOS keeps for this account alone
//! ([`private_folder`]), never beside the application, so an interrupted update leaves
//! nothing in `/Applications`. Whatever a killed helper leaves, or one whose old bundle
//! another copy still ran from, is cleared by a later start ([`clear_leftovers`]) or update
//! ([`Staging::create`]), and by macOS after a few days in any case.

use super::plist::Info;
use super::{is_newer, Ending};
use std::ffi::{CStr, CString, OsStr};
use std::fs::{DirBuilder, File, TryLockError};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Names the folders made here: `<this><pid>-<n>`.
const FOLDER_PREFIX: &str = "scribobulate-update-";
/// Names the folders a version that could not be put back is kept in.
const KEPT_PREFIX: &str = "scribobulate-previous-";
/// Names the markers a new copy deletes: `<this><device>-<inode>` of its bundle.
const MARKER_PREFIX: &str = "scribobulate-updated-";
/// Names the installer's copy, for the instant it has a name.
const INSTALLER_PREFIX: &str = "scribobulate-installer-";

/// The bundle an installer holds.
const BUNDLE_IN_INSTALLER: &str = "Scribobulate.app";
/// The staged one. Not `.app`: Launch Services must never offer it as an application.
const STAGED: &CStr = c"bundle";
/// Where the installer is mounted.
const MOUNT: &str = "mount";
/// A bundle's program.
const PROGRAM: &str = "Contents/MacOS/scribobulate";

/// A leftover younger than this may be one another helper is just making.
const LEFTOVER_AFTER: Duration = Duration::from_secs(600);

/// A marker younger than this may be one a helper still watches, to which a missing one says
/// that the new version runs. The rest is for what comes before the watch.
const MARKER_LEFTOVER_AFTER: Duration =
    super::helper::WATCHED_AT_MOST.saturating_add(LEFTOVER_AFTER);

/// By absolute path, each of them: a `PATH` must not choose what installs an update.
const DISKUTIL: &str = "/usr/sbin/diskutil";
const DITTO: &str = "/usr/bin/ditto";
const CODESIGN: &str = "/usr/bin/codesign";

/// `diskutil image attach`'s options. `hdiutil` cannot attach a file that has no name.
const ATTACH: [&str; 3] = ["image", "attach", "--readOnly"];
const ATTACH_UNSEEN: &str = "--nobrowse";
const ATTACH_AT: &str = "--mountPoint";

/// The standard input of the program that is given it.
const OWN_STDIN: &str = "/dev/fd/0";

/// How long a step may take. Generous: macOS examines a new program before it first runs.
pub(super) const STEP_LIMIT: Duration = Duration::from_secs(120);

/// A command with nothing of this process's environment or open files.
pub(super) fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .current_dir("/")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command
}

/// Whether this macOS's `diskutil` can do what [`Staging::prepare`] has it do.
pub(super) fn system_can_attach() -> bool {
    let help = command(DISKUTIL)
        .args(["image", "attach", "--help"])
        .stdout(std::process::Stdio::piped())
        .output();
    help.is_ok_and(|help| {
        let text = String::from_utf8_lossy(&help.stdout);
        help.status.success()
            && [ATTACH[2], ATTACH_UNSEEN, ATTACH_AT]
                .iter()
                .all(|option| text.contains(option))
    })
}

/// The temporary folder macOS keeps for this account, if nobody else can enter it. Asked
/// of the system and not of `TMPDIR`, which anything that starts the application can set.
pub(super) fn private_folder() -> Option<PathBuf> {
    let mut buffer = [0_u8; libc::PATH_MAX as usize];
    // SAFETY: the buffer's own size is given; the call writes a NUL-terminated string of at
    // most that size and returns the size it needed.
    let needed = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
        )
    };
    if needed == 0 || needed > buffer.len() {
        return None;
    }
    let path = CStr::from_bytes_until_nul(&buffer).ok()?;
    let path = std::fs::canonicalize(OsStr::from_bytes(path.to_bytes())).ok()?;
    let is_private = std::fs::metadata(&path).is_ok_and(|folder| {
        // SAFETY: `geteuid` always succeeds and touches nothing.
        folder.is_dir()
            && folder.uid() == unsafe { libc::geteuid() }
            && folder.permissions().mode() & 0o077 == 0
    });
    is_private.then_some(path)
}

/// The first of `<prefix><pid>-<n>` in `folder` that `make` does not find taken.
fn first_free<T>(
    folder: &Path,
    prefix: &str,
    make: impl Fn(&Path) -> std::io::Result<T>,
) -> std::io::Result<(PathBuf, T)> {
    let mut taken = std::io::Error::from(std::io::ErrorKind::AlreadyExists);
    for n in 0..64 {
        let path = folder.join(format!("{prefix}{}-{n}", std::process::id()));
        match make(&path) {
            Ok(made) => return Ok((path, made)),
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => taken = why,
            Err(why) => return Err(why),
        }
    }
    Err(taken)
}

/// A new, empty file on `folder`'s volume that has no name, so only a process handed it can
/// read or change it.
pub(super) fn unnamed_file(folder: &Path) -> std::io::Result<File> {
    let (path, file) = first_free(folder, INSTALLER_PREFIX, |path| {
        File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
    })?;
    std::fs::remove_file(path)?;
    Ok(file)
}

/// The marker a copy started from `bundle` deletes to say that it runs. `None` when there
/// is no bundle there, or no private folder.
pub(super) fn marker_for(bundle: &Path) -> Option<PathBuf> {
    let bundle = std::fs::symlink_metadata(bundle).ok()?;
    let name = format!("{MARKER_PREFIX}{}-{}", bundle.dev(), bundle.ino());
    Some(private_folder()?.join(name))
}

/// Whether `path` is on a volume nothing can be written to: a disk image, or the place
/// macOS runs a quarantined application from (App Translocation).
pub(super) fn is_on_a_read_only_volume(path: &Path) -> bool {
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return true;
    };
    // SAFETY: a zeroed `statfs` is a valid buffer and the path is NUL-terminated.
    unsafe {
        let mut volume: libc::statfs = std::mem::zeroed();
        libc::statfs(path.as_ptr(), &mut volume) != 0
            || volume.f_flags & libc::MNT_RDONLY as u32 != 0
    }
}

/// Whether this account may add, remove and exchange entries of the folder at `path`.
pub(super) fn may_write(path: &Path) -> bool {
    CString::new(path.as_os_str().as_bytes()).is_ok_and(|path| {
        // SAFETY: the path is NUL-terminated, and the call only asks.
        unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
    })
}

/// The numbers of a dotted version, for the system's, which may have two or three.
fn numbers(version: &str) -> Vec<u32> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .chain(std::iter::repeat(0))
        .take(3)
        .collect()
}

/// This macOS's version.
fn system_version() -> Option<String> {
    let mut buffer = [0_u8; 32];
    let mut size = buffer.len();
    // SAFETY: the name is NUL-terminated and the buffer's own size is given.
    let answered = unsafe {
        libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } == 0;
    let text = CStr::from_bytes_until_nul(&buffer).ok()?.to_str().ok()?;
    answered.then(|| text.to_owned())
}

fn open_folder(path: &Path) -> std::io::Result<File> {
    File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

/// The installed bundle, held so that one update at a time touches it.
///
/// The hold is on the bundle itself and not on a file beside it, so it is one hold however
/// the bundle was reached.
#[derive(Debug)]
pub(super) struct Installed {
    path: PathBuf,
    name: CString,
    folder: File,
    held: File,
}

impl Installed {
    /// Hold the bundle at `path`.
    pub(super) fn hold(path: &Path) -> Result<Self, Ending> {
        let failed = |_| Ending::Failed;
        let folder = open_folder(path.parent().ok_or(Ending::Failed)?).map_err(failed)?;
        let name = path.file_name().ok_or(Ending::Failed)?;
        let name = CString::new(name.as_bytes()).map_err(|_| Ending::Failed)?;
        let held = open_folder(path).map_err(failed)?;
        lock(&held)?;
        let held = Self {
            path: path.to_path_buf(),
            name,
            folder,
            held,
        };
        // The one held may have been exchanged between opening it and holding it.
        held.is_still_there()
            .then_some(held)
            .ok_or(Ending::AnotherUpdate)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn program(&self) -> PathBuf {
        self.path.join(PROGRAM)
    }

    /// Whether the held bundle is the one at its path.
    fn is_still_there(&self) -> bool {
        same_file(self.held.metadata(), std::fs::symlink_metadata(&self.path))
    }
}

fn same_file(
    one: std::io::Result<std::fs::Metadata>,
    other: std::io::Result<std::fs::Metadata>,
) -> bool {
    matches!((one, other), (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino()))
}

fn lock(file: &File) -> Result<(), Ending> {
    file.try_lock().map_err(|why| match why {
        TryLockError::WouldBlock => Ending::AnotherUpdate,
        TryLockError::Error(_) => Ending::Failed,
    })
}

/// Runs a step of the preparation and says whether it succeeded, or why to stop.
pub(super) trait Steps {
    fn run(&mut self, command: Command) -> Result<bool, Ending>;
    /// As [`Self::run`], and gives what it printed.
    fn read(&mut self, command: Command) -> Result<Option<String>, Ending>;
}

/// The folder an update is made ready in, removed with everything in it when dropped.
#[derive(Debug)]
pub(super) struct Staging {
    /// What a bundle must call itself to take the place of this one.
    app_id: &'static str,
    path: PathBuf,
    folder: File,
    marker: Option<PathBuf>,
    /// Held as the installed bundle is, from the moment this takes its place.
    staged: Option<File>,
    is_kept: bool,
}

impl Staging {
    /// Clear what earlier helpers left, and make a folder.
    pub(super) fn create(app_id: &'static str) -> Result<Self, Ending> {
        let private = private_folder().ok_or(Ending::Failed)?;
        sweep(&private);
        let (path, ()) = first_free(&private, FOLDER_PREFIX, |path| {
            DirBuilder::new().mode(0o700).create(path)
        })
        .map_err(|_| Ending::Failed)?;
        let folder = open_folder(&path).map_err(|_| Ending::Failed)?;
        lock(&folder)?;
        Ok(Self {
            app_id,
            path,
            folder,
            marker: None,
            staged: None,
            is_kept: false,
        })
    }

    fn bundle(&self) -> PathBuf {
        self.path.join(OsStr::from_bytes(STAGED.to_bytes()))
    }

    /// Copy the bundle out of `installer`, and make sure that it is ours, later than
    /// `installed`, undamaged, and runs on this Mac.
    pub(super) fn prepare(
        &mut self,
        installer: File,
        installed: &Installed,
        steps: &mut impl Steps,
    ) -> Result<(), Ending> {
        self.unpack(installer, steps)?;
        self.check(installed, steps)
    }

    /// Copy the bundle out of `installer`.
    fn unpack(&self, installer: File, steps: &mut impl Steps) -> Result<(), Ending> {
        let mount = self.path.join(MOUNT);
        DirBuilder::new()
            .mode(0o700)
            .create(&mount)
            .map_err(|_| Ending::Failed)?;
        let mut attach = command(DISKUTIL);
        attach
            .args(ATTACH)
            .args([ATTACH_UNSEEN, ATTACH_AT])
            .arg(&mount)
            .arg(OWN_STDIN)
            .stdin(installer);
        if !steps.run(attach)? {
            return Err(Ending::BadInstaller);
        }
        let source = mount.join(BUNDLE_IN_INSTALLER);
        if !std::fs::symlink_metadata(&source).is_ok_and(|bundle| bundle.is_dir()) {
            return Err(Ending::BadInstaller);
        }
        let mut copy = command(DITTO);
        copy.arg("--noqtn").arg(&source).arg(self.bundle());
        if !steps.run(copy)? {
            return Err(Ending::Failed);
        }
        detach(&mount);
        Ok(())
    }

    /// Hold the copy, if it may take the place of `installed`.
    fn check(&mut self, installed: &Installed, steps: &mut impl Steps) -> Result<(), Ending> {
        self.check_version(installed)?;
        self.check_runs(steps)?;
        let staged = open_folder(&self.bundle()).map_err(|_| Ending::Failed)?;
        lock(&staged)?;
        self.staged = Some(staged);
        Ok(())
    }

    fn check_version(&self, installed: &Installed) -> Result<(), Ending> {
        let offered = Info::of(&self.bundle()).ok_or(Ending::BadInstaller)?;
        let present = Info::of(&installed.path).ok_or(Ending::Failed)?;
        if offered.identifier != self.app_id || present.identifier != self.app_id {
            return Err(Ending::BadInstaller);
        }
        if !is_newer(&offered.version, &present.version) {
            return Err(Ending::NotNewer);
        }
        let system = system_version().ok_or(Ending::Failed)?;
        if numbers(&offered.minimum_system) > numbers(&system) {
            return Err(Ending::WillNotRun);
        }
        Ok(())
    }

    /// Checks the copy against its own signature, which finds damage and not forgery, and
    /// starts it as far as printing a line, which opens nothing and saves nothing.
    fn check_runs(&self, steps: &mut impl Steps) -> Result<(), Ending> {
        let mut verify = command(CODESIGN);
        verify
            .args(["--verify", "--deep", "--strict"])
            .arg(self.bundle());
        if !steps.run(verify)? {
            return Err(Ending::BadInstaller);
        }
        let mut probe = command(self.bundle().join(PROGRAM));
        probe.arg(crate::STARTUP_PROBE_SWITCH);
        let said = steps.read(probe)?;
        if said.is_some_and(|said| said.trim_end() == crate::STARTUP_PROBE_MARKER) {
            Ok(())
        } else {
            Err(Ending::WillNotRun)
        }
    }

    /// Put the new bundle where the installed one is, and that one here, in one step.
    pub(super) fn exchange(&mut self, installed: &Installed) -> Result<(), Ending> {
        if !installed.is_still_there() {
            return Err(Ending::AnotherUpdate);
        }
        self.check_version(installed)?;
        let staged = self.staged.as_ref().ok_or(Ending::Failed)?;
        if !same_file(staged.metadata(), std::fs::symlink_metadata(self.bundle())) {
            return Err(Ending::Failed);
        }
        let marker = marker_for(&self.bundle()).ok_or(Ending::Failed)?;
        File::options()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&marker)
            .map_err(|_| Ending::Failed)?;
        self.marker = Some(marker);
        self.swap(installed).map_err(|why| {
            super::helper::note(&format!("the bundles could not be exchanged: {why}"));
            Ending::Failed
        })
    }

    /// Undo [`Self::exchange`]: the bundle that was installed is again, itself.
    pub(super) fn exchange_back(&mut self, installed: &Installed) -> std::io::Result<()> {
        self.swap(installed)
    }

    fn swap(&self, installed: &Installed) -> std::io::Result<()> {
        // SAFETY: both descriptors are open folders held by the caller, and both names are
        // NUL-terminated single components.
        let swapped = unsafe {
            libc::renameatx_np(
                self.folder.as_raw_fd(),
                STAGED.as_ptr(),
                installed.folder.as_raw_fd(),
                installed.name.as_ptr(),
                libc::RENAME_SWAP,
            )
        };
        if swapped == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    /// Leave the bundle in here for the reader to take: it is the installed one, could not be
    /// put back, and may be the only version there is that works. No [`sweep`] knows its new
    /// folder, so it stays until macOS clears that, as it does with the private folder's
    /// contents after some days.
    pub(super) fn keep(&mut self) {
        self.is_kept = true;
        let kept = self
            .path
            .parent()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
            .and_then(|private| {
                first_free(private, KEPT_PREFIX, |path| {
                    DirBuilder::new().mode(0o700).create(path)
                })
            })
            .and_then(|(folder, ())| {
                let bundle = folder.join(BUNDLE_IN_INSTALLER);
                std::fs::rename(self.bundle(), &bundle).map(|()| bundle)
            });
        super::helper::note(&match kept {
            Ok(bundle) => format!("the old version is kept at {}", bundle.display()),
            Err(why) => format!(
                "the old version is left at {} until the next start: {why}",
                self.bundle().display()
            ),
        });
    }

    /// Whether the new copy has said that it runs.
    pub(super) fn is_confirmed(&self) -> bool {
        self.marker.as_ref().is_some_and(|marker| !marker.exists())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if let Some(marker) = &self.marker {
            let _ = std::fs::remove_file(marker);
        }
        if self.is_kept && self.bundle().exists() {
            return;
        }
        remove(&self.path);
    }
}

/// Remove a staging folder, taking an installer still mounted in it down first.
///
/// Not while another copy still runs from the bundle that was exchanged into it: macOS
/// looks at a process's own bundle before it shows it a file panel, and shows none once the
/// bundle is gone (`platform::mac::filepanel`). It is content with the bundle in here.
fn remove(folder: &Path) {
    detach(&folder.join(MOUNT));
    let program = folder
        .join(OsStr::from_bytes(STAGED.to_bytes()))
        .join(PROGRAM);
    if super::helper::is_running(&program) {
        super::helper::note(&format!("{} is still used", folder.display()));
        return;
    }
    if let Err(why) = std::fs::remove_dir_all(folder) {
        super::helper::note(&format!("{} is left behind: {why}", folder.display()));
    }
}

/// Take down the image mounted at `mount`, if one is.
fn detach(mount: &Path) {
    let is_mounted = |mount: &Path| {
        let device = |path: &Path| std::fs::symlink_metadata(path).map(|m| m.dev()).ok();
        let above = mount.parent().and_then(device);
        device(mount).is_some_and(|own| Some(own) != above)
    };
    for how in [&["eject"][..], &["unmount", "force"][..]] {
        if is_mounted(mount) {
            let taken_down = command(DISKUTIL)
                .args(how)
                .arg(mount)
                .spawn()
                .and_then(|mut child| super::helper::finish(&mut child, STEP_LIMIT, || true));
            if let Err(why) = taken_down {
                super::helper::note(&format!("the installer is still open: {why}"));
            }
        }
    }
}

/// Clear what earlier helpers left, but for what is still used.
pub(super) fn clear_leftovers() {
    if let Some(private) = private_folder() {
        sweep(&private);
    }
}

/// Clear `private` of the folders and markers of helpers that have ended.
fn sweep(private: &Path) {
    let Ok(entries) = std::fs::read_dir(private) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let begins = |prefix: &str| name.as_bytes().starts_with(prefix.as_bytes());
        if begins(FOLDER_PREFIX) {
            // Its helper holds it for as long as it lives.
            let path = entry.path();
            let is_left = open_folder(&path).is_ok_and(|folder| {
                folder.try_lock().is_ok() && (is_older(&entry, LEFTOVER_AFTER) || !is_empty(&path))
            });
            if is_left {
                remove(&path);
            }
        } else if begins(MARKER_PREFIX) && is_older(&entry, MARKER_LEFTOVER_AFTER) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn is_empty(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none())
}

fn is_older(entry: &std::fs::DirEntry, than: Duration) -> bool {
    let age = entry
        .metadata()
        .and_then(|m| m.modified())
        .map(|made| made.elapsed().unwrap_or_default());
    age.is_ok_and(|age| age > than)
}

#[cfg(test)]
mod tests;

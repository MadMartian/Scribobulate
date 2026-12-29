//! Replacing this copy with a downloaded installer: what each platform supplies, behind one
//! seam, and the check that stands between the download and running it (TDD §32).
//!
//! # What a platform fills in
//!
//! A module of its own (`win32::update`, `mac::update`) with exactly what [`absent`] has:
//!
//! | Item | What it must do |
//! |---|---|
//! | `installed_version() -> Option<String>` | The version on disk now, not the running one. |
//! | `can_update_itself() -> bool` | Whether this copy is where the project's installer puts it, for this user alone, and can be written to. |
//! | `lock_installer(&Path) -> io::Result<LockedInstaller>` | Open the file so that nobody can write, replace or delete it while the handle lives. |
//! | `LockedInstaller: Read + Send` | Read the file from its start, through that handle. |
//! | `LockedInstaller::start(self, Option<&InstanceName>, u32) -> Pending` | Start the installer and return at once. The seconds are how long it waits for this process to end, counted from [`State::Ready`]. |
//! | `Pending::state(&self) -> State` | Asked several times a second, on the main thread, so it must not block. An installer that could not be started is [`State::Ended`]. |
//! | `Pending::cancel(self)` | End the installer with nothing changed. Dropping one does the same. |
//! | `Pending::proceed(self) -> Result<(), State>` | This process is ending: go on once it has. |
//! | `explain(i32) -> Failure` | What the platform's own end code means. |
//!
//! An installer that starts the application again after a failure passes it
//! [`Failure::SWITCH`], `=` and [`Failure::word`]. Where `proceed` fails, no installer is
//! left to do that, and this process does it instead ([`Platform::start_again`]).
//!
//! Then point `native` at it, below. The first three may be slow and are called off the main
//! thread; `start` and everything on `Pending` are called on it.
//!
//! `proceed` is called after the application's `run_with_args` has returned and immediately
//! before `main` returns 0. Nothing calls `process::exit` before it, and nothing aborts
//! after it, so an `atexit` handler still runs.
//!
//! # Only a checked file can be started
//!
//! [`Locked`] can only be read by [`Locked::verify`], and only the [`Verified`] that returns
//! can be started. Both fields are private to this module, so nothing else can make one. The
//! check reads the locked handle, never the path, so a file put in its place is not run.
//!
//! # Tests
//!
//! They drive a stand-in through the same seam. It is compiled only into test builds, and
//! there [`Platform::current`] never answers with the real one.

#[allow(dead_code)] // Only tests use it where the platform has a half of its own.
mod absent;
#[cfg(test)]
pub(crate) mod testing;

/// This platform's half. A platform that cannot update itself yet uses [`absent`]; one that
/// can names its own module here, under its own `cfg`.
#[cfg(not(any(target_os = "macos", windows)))]
use absent as native;

#[cfg(target_os = "macos")]
use crate::platform::mac::update as native;

#[cfg(windows)]
use crate::platform::win32::update as native;

use crate::instance::InstanceName;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;

/// How long the installer waits for this process to end, in seconds from being ready. Long,
/// because the questions about unsaved documents are answered meanwhile.
const WAIT_SECONDS: u32 = 3600;

/// How much of the installer is read at a time while it is checked.
const READ_BYTES: usize = 64 * 1024;

/// Where a started installer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // Only a platform that replaces its copy gets past the first.
pub(crate) enum State {
    /// Getting ready, which includes asking for approval and can take a while. It can be
    /// cancelled, and this process must go on running.
    Waiting,
    /// Waiting only for this process to end.
    Ready,
    /// It is gone, with the platform's own code. Nothing was changed by it.
    Ended(i32),
}

/// Why an update did not happen, as far as the reader is concerned. Also what a platform
/// says to the copy it starts after a failure ([`Failure::word`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// Another copy is updating this installation right now.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))] // Told only there.
    AnotherUpdate,
    /// Files that had to be replaced were in use.
    InUse,
    /// The administrator's approval was refused.
    Approval,
    /// The system lacks something the new version needs, and it could not be installed.
    Runtime,
    /// Anything else.
    Failed,
}

impl Failure {
    /// What precedes the word on that command line, before an `=`.
    pub(crate) const SWITCH: &'static str = "--update-failed";

    /// How a copy started after a failure is told of it: `--update-failed=<word>`, whatever
    /// the platform (SCHEMA § A failed update).
    pub(crate) fn word(self) -> &'static str {
        match self {
            Failure::InUse => "in-use",
            Failure::Approval => "approval",
            Failure::Runtime => "runtime",
            // Another update is found out before anything has closed, so nobody is started
            // to hear of it.
            Failure::AnotherUpdate | Failure::Failed => "failed",
        }
    }

    /// What `word` means. Any other word is a failure all the same.
    pub(crate) fn from_word(word: &str) -> Self {
        [Failure::InUse, Failure::Approval, Failure::Runtime]
            .into_iter()
            .find(|failure| failure.word() == word)
            .unwrap_or(Failure::Failed)
    }
}

/// Why a downloaded installer was refused.
#[derive(Debug)]
pub(crate) enum Refusal {
    /// It is not the size, or not the content, that the signed manifest promises.
    Different,
    /// It could not be read to the end.
    Unreadable(io::Error),
}

/// What the platform supplies, in a form a test can stand in for. Private: everything
/// outside goes through [`Platform`].
trait Supplies: Send + Sync {
    fn installed_version(&self) -> Option<String>;
    fn can_update_itself(&self) -> bool;
    fn lock_installer(&self, path: &Path) -> io::Result<Box<dyn Startable>>;
    fn explain(&self, code: i32) -> Failure;
    fn start_again(&self, args: &[String]) -> io::Result<()>;
}

trait Startable: Read + Send {
    fn start(self: Box<Self>, instance: Option<&InstanceName>, wait: u32) -> Box<dyn Awaits>;
}

trait Awaits {
    fn state(&self) -> State;
    fn cancel(self: Box<Self>);
    fn proceed(self: Box<Self>) -> Result<(), State>;
}

struct Native;

/// Start the program this process runs, with `args`, and leave it to itself.
#[cfg(unix)]
pub(super) fn spawn_this_program(args: &[String]) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    Command::new(std::env::current_exe()?)
        .args(args)
        .stdin(Stdio::null())
        // Not ended with the terminal, if this process was started from one.
        .process_group(0)
        .spawn()
        .map(drop)
}

/// `std::process::Command` would let it inherit this process's handles, the connection to
/// the session bus among them.
#[cfg(windows)]
use crate::platform::win32::update::start_this_program;

#[cfg(target_os = "macos")]
use crate::platform::mac::update::start_this_program;

#[cfg(all(unix, not(target_os = "macos")))]
use spawn_this_program as start_this_program;

impl Supplies for Native {
    fn installed_version(&self) -> Option<String> {
        native::installed_version()
    }

    fn can_update_itself(&self) -> bool {
        native::can_update_itself()
    }

    fn lock_installer(&self, path: &Path) -> io::Result<Box<dyn Startable>> {
        native::lock_installer(path).map(|locked| Box::new(locked) as Box<dyn Startable>)
    }

    fn explain(&self, code: i32) -> Failure {
        native::explain(code)
    }

    fn start_again(&self, args: &[String]) -> io::Result<()> {
        start_this_program(args)
    }
}

impl Startable for native::LockedInstaller {
    fn start(self: Box<Self>, instance: Option<&InstanceName>, wait: u32) -> Box<dyn Awaits> {
        Box::new((*self).start(instance, wait))
    }
}

impl Awaits for native::Pending {
    fn state(&self) -> State {
        native::Pending::state(self)
    }

    fn cancel(self: Box<Self>) {
        (*self).cancel();
    }

    fn proceed(self: Box<Self>) -> Result<(), State> {
        (*self).proceed()
    }
}

/// The platform this copy runs on, for updating it. Cheap to clone and safe to send to the
/// thread that does the slow questions.
#[derive(Clone)]
pub(crate) struct Platform(Arc<dyn Supplies>);

impl Platform {
    pub(crate) fn current() -> Self {
        #[cfg(test)]
        return testing::in_force();
        #[cfg(not(test))]
        Self::real()
    }

    #[cfg_attr(test, allow(dead_code))] // `current` answers with a test's stand-in there.
    fn real() -> Self {
        Self(Arc::new(Native))
    }

    /// The version installed on disk. **May block**; not for the main thread.
    pub(crate) fn installed_version(&self) -> Option<String> {
        self.0.installed_version()
    }

    /// Whether this copy can be replaced by its own installer. **May block**; not for the
    /// main thread.
    pub(crate) fn can_update_itself(&self) -> bool {
        self.0.can_update_itself()
    }

    /// Open the downloaded installer against every change. **May block**; not for the main
    /// thread.
    pub(crate) fn lock_installer(&self, path: &Path) -> io::Result<Locked> {
        self.0.lock_installer(path).map(Locked)
    }

    /// What the end code `code` means here.
    pub(crate) fn explain(&self, code: i32) -> Failure {
        self.0.explain(code)
    }

    /// Start this copy again with `args`, beside this process, which is ending.
    pub(crate) fn start_again(&self, args: &[String]) -> io::Result<()> {
        self.0.start_again(args)
    }
}

/// A downloaded installer nobody can change any more, and nobody has checked yet.
pub(crate) struct Locked(Box<dyn Startable>);

impl Locked {
    /// Read the whole file and compare it with what the signed manifest says of it. Never
    /// reads more than one byte past `size`. **Blocks**; not for the main thread.
    pub(crate) fn verify(mut self, size: u64, sha256: &[u8; 32]) -> Result<Verified, Refusal> {
        let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
        let mut rest = (&mut self.0).take(size.saturating_add(1));
        let mut buffer = vec![0; READ_BYTES];
        let mut read = 0u64;
        loop {
            match rest.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    digest.update(&buffer[..count]);
                    read += count as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(Refusal::Unreadable(e)),
            }
        }
        if read == size && digest.finish().as_ref() == sha256 {
            Ok(Verified(self.0))
        } else {
            Err(Refusal::Different)
        }
    }
}

/// An installer whose locked content is what the project signed: the only kind that runs.
pub(crate) struct Verified(Box<dyn Startable>);

impl Verified {
    /// Start it, to restart this copy as `instance` when it is done.
    pub(crate) fn start(self, instance: Option<&InstanceName>) -> Pending {
        Pending(self.0.start(instance, WAIT_SECONDS))
    }
}

/// A started installer. Dropping it cancels it.
pub(crate) struct Pending(Box<dyn Awaits>);

impl Pending {
    pub(crate) fn state(&self) -> State {
        self.0.state()
    }

    pub(crate) fn cancel(self) {
        self.0.cancel();
    }

    /// Let it go on once this process has ended. The last thing this process does.
    pub(crate) fn proceed(self) -> Result<(), State> {
        self.0.proceed()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{Installer, StandIn};
    use super::*;

    const GOOD: &[u8] = b"the installer the project signed";

    fn sha256(bytes: &[u8]) -> [u8; 32] {
        let mut sum = [0; 32];
        sum.copy_from_slice(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref());
        sum
    }

    /// What a check against [`GOOD`] says of a file holding `bytes`.
    fn check(bytes: &[u8]) -> Result<Verified, Refusal> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("setup");
        std::fs::write(&path, bytes).unwrap();
        let stand_in = StandIn::new();
        let locked = stand_in.platform().lock_installer(&path).unwrap();
        locked.verify(GOOD.len() as u64, &sha256(GOOD))
    }

    /// TDD 32.13. Mutation: leaving out the size or the digest admits one of these.
    #[test]
    fn only_the_signed_content_passes() {
        assert!(check(GOOD).is_ok(), "the control: unaltered, it passes");
        let mut altered = GOOD.to_vec();
        altered[3] ^= 1;
        let longer = [GOOD, b"x"].concat();
        for wrong in [&altered[..], &GOOD[..GOOD.len() - 1], &longer, b""] {
            assert!(
                matches!(check(wrong), Err(Refusal::Different)),
                "{} bytes",
                wrong.len()
            );
        }
        // A size that agrees with the file and a digest that does not, and the reverse.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("setup");
        std::fs::write(&path, GOOD).unwrap();
        let stand_in = StandIn::new();
        let lock = || stand_in.platform().lock_installer(&path).unwrap();
        let size = GOOD.len() as u64;
        assert!(lock().verify(size, &sha256(b"another")).is_err());
        assert!(lock().verify(size + 1, &sha256(GOOD)).is_err());
        assert!(lock().verify(u64::MAX, &sha256(GOOD)).is_err());
    }

    /// TDD 32.13. The path is changed under the lock, both ways: only the handle counts,
    /// and reading the path again would reverse both answers.
    #[test]
    fn what_is_checked_and_started_is_the_locked_file_not_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("setup");
        let replace = |bytes: &[u8]| {
            let other = dir.path().join("other");
            std::fs::write(&other, bytes).unwrap();
            std::fs::rename(&other, &path)
        };
        let stand_in = StandIn::new();
        let lock = || stand_in.platform().lock_installer(&path).unwrap();

        std::fs::write(&path, GOOD).unwrap();
        let locked = lock();
        if replace(b"a program put there since").is_err() {
            println!("SKIPPED [32.13]: this system refuses to replace an open file");
            return;
        }
        let verified = locked
            .verify(GOOD.len() as u64, &sha256(GOOD))
            .expect("the locked file is the signed one");
        let _pending = verified.start(None);
        assert_eq!(stand_in.started().unwrap().content, GOOD);

        std::fs::write(&path, b"a program that was there first").unwrap();
        let locked = lock();
        replace(GOOD).unwrap();
        assert!(locked.verify(GOOD.len() as u64, &sha256(GOOD)).is_err());
    }

    #[test]
    fn the_installer_is_told_the_instance_and_how_long_to_wait() {
        let stand_in = StandIn::new();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("setup");
        std::fs::write(&path, GOOD).unwrap();
        let name = InstanceName::parse("Work").unwrap();
        let locked = stand_in.platform().lock_installer(&path).unwrap();
        let verified = locked.verify(GOOD.len() as u64, &sha256(GOOD)).unwrap();
        let pending = verified.start(Some(&name));
        let started = stand_in.started().unwrap();
        assert_eq!(
            (started.instance.as_deref(), started.wait),
            (Some("Work"), 3600)
        );
        assert_eq!(pending.state(), State::Waiting);
        stand_in.set(State::Ready);
        assert_eq!(pending.state(), State::Ready);
        drop(pending);
        assert_eq!(stand_in.installer(), Installer::Cancelled);
    }

    /// What this platform answers until its half is written: nothing changes for anybody.
    #[test]
    fn a_platform_without_a_half_updates_nothing() {
        assert_eq!(absent::installed_version(), None);
        assert!(!absent::can_update_itself());
        assert!(absent::lock_installer(Path::new("anything")).is_err());
        assert_eq!(absent::explain(2), Failure::Failed);
        assert!(
            !Platform::current().can_update_itself(),
            "a test that supplies no stand-in cannot update either"
        );
    }
}

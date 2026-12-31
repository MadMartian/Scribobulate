//! Replacing this copy's `.app` with a newer one, and starting that.
//!
//! Nothing on macOS installs a `.dmg`, so the application replaces its own bundle: the one
//! around the session manager, which drives the update and is nested in it. It cannot do that
//! while it runs, so a second process does: the manager's own executable in a mode of its
//! own ([`helper`]). It gets the new bundle ready beside the running application, says so,
//! waits for the manager and the editors to end, exchanges the two bundles in one step and
//! starts the new one.
//!
//! **What was verified is what is installed.** [`lock_installer`] copies the download into a
//! file that has no name, and the caller checks *that*. The helper inherits the open file and
//! mounts it from there, so nothing done to the download's path afterwards matters, and no
//! other account can reach the copy. What this does not stop is a program already running as
//! the same user: that one could replace the application directly.
//!
//! **What passes between the two processes** is one socket pair, single bytes ([`Word`]).
//! The helper acts only once it has been told to proceed, has then heard
//! [`Word::Leaving`], which the application sends from `atexit` and so never when it crashes,
//! and has seen its parent go. Losing the socket before that means stop.

mod helper;
mod plist;
mod staging;

pub use helper::run_if_asked;

use crate::platform::update::{Failure, State};
use crate::{Host, SessionName, Version};
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, Write};
use std::os::fd::{AsRawFd, IntoRawFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::OnceLock;

use std::time::Duration;
use support::platform::mac::bundle::application as own_bundle;

/// The first argument of a helper. It is a mode, not an option: it counts nowhere else.
const HELPER_SWITCH: &str = "--update-helper";

/// The helper's second argument. The helper is started from the bundle on disk, which
/// another copy may have updated since this one started, so it can be a later version than
/// this process. Raised by any change to its arguments or to [`Word`].
const PROTOCOL: &str = "1";

/// How long the helper may take to acknowledge. It is only waiting to be told.
const ACKNOWLEDGE_WITHIN: Duration = Duration::from_secs(5);

/// What the two processes say to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Word {
    /// Helper: the new bundle is ready.
    Ready = b'R',
    /// Application: act once I have gone.
    Proceed = b'P',
    /// Helper: I will.
    Accepted = b'A',
    /// Application: I am ending normally.
    Leaving = b'L',
}

/// How a helper ended without having updated anything: its exit status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
enum Ending {
    /// Something that is not one of the below; the system log says what.
    Failed = 10,
    /// Another copy is updating this bundle.
    AnotherUpdate = 11,
    /// The bundle on disk is already this version or a later one.
    NotNewer = 12,
    /// The download could not be opened, or holds no application of ours.
    BadInstaller = 13,
    /// This Mac cannot run the new version.
    WillNotRun = 14,
    /// The application did not end in the time allowed.
    Expired = 15,
    /// The update was called off, or the application did not end normally.
    CalledOff = 16,
}

/// What a helper that ended with `code` means to the reader.
pub fn explain(code: i32) -> Failure {
    if code == Ending::AnotherUpdate as i32 {
        Failure::AnotherUpdate
    } else {
        Failure::Failed
    }
}

/// The two variables a helper is given: where the sessions it starts again are kept.
const STATE_HOME: &str = "XDG_STATE_HOME";
const KEPT_VARIABLES: [&str; 2] = [STATE_HOME, "HOME"];

/// The version installed where this copy was started from. Read from the file each time,
/// because another copy may have replaced the bundle and `NSBundle` keeps its first answer.
pub fn installed_version() -> Option<String> {
    plist::Info::of(&own_bundle()?).map(|info| info.version)
}

/// macOS has no copy that runs as administrator.
pub fn is_elevated() -> bool {
    false
}

/// Whether this copy is a bundle that this account can replace.
///
/// Runs `diskutil` the first time, so not on the main thread.
pub fn can_update_itself(host: &Host) -> bool {
    let why_not = own_bundle()
        .ok_or("not running from an application bundle")
        .and_then(|bundle| replaceable(&bundle, host.app_id))
        .and_then(|()| {
            static ATTACHES: OnceLock<bool> = OnceLock::new();
            ATTACHES
                .get_or_init(staging::system_can_attach)
                .then_some(())
                .ok_or("this macOS cannot open the installer the way it has to be opened")
        });
    match why_not {
        Ok(()) => true,
        Err(why) => {
            log::info!("update: this copy cannot update itself: {why}");
            false
        }
    }
}

/// Whether this account can put another bundle where `bundle` is, or why not.
fn replaceable(bundle: &Path, app_id: &str) -> Result<(), &'static str> {
    let unreadable = |_| "its bundle cannot be read";
    let own = std::fs::symlink_metadata(bundle).map_err(unreadable)?;
    // SAFETY: `geteuid` always succeeds and touches nothing.
    let user = unsafe { libc::geteuid() };
    if !own.is_dir() || own.uid() != user {
        return Err("its bundle belongs to another account");
    }
    if staging::is_on_a_read_only_volume(bundle) {
        return Err("it runs from a disk image or a read-only place");
    }
    let folder = bundle.parent().ok_or("it is in no folder")?;
    // Both: a folder's entry can be exchanged only by an account that may write to the
    // folder and, because the bundle moves to another one, to the bundle itself.
    if !staging::may_write(folder) || !staging::may_write(bundle) {
        return Err("this account cannot write to its folder");
    }
    let private = staging::private_folder().ok_or("there is no private folder to prepare in")?;
    let private = std::fs::metadata(private).map_err(unreadable)?;
    if private.dev() != own.dev() {
        return Err("it is on another volume than the private folder");
    }
    match plist::Info::of(bundle) {
        Some(info) if info.identifier == app_id => Ok(()),
        _ => Err("its bundle is not Scribobulate's"),
    }
}

/// An installer nobody can change any more, to be checked by reading it from here.
#[derive(Debug)]
pub struct LockedInstaller {
    file: File,
}

/// Take the installer at `path` out of everybody's reach. Copies it, so not on the main
/// thread.
pub(crate) fn lock_installer(path: &Path, host: &Host) -> std::io::Result<LockedInstaller> {
    let source = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !source.metadata()?.is_file() {
        return Err(std::io::Error::new(
            ErrorKind::InvalidInput,
            "the installer is not a file",
        ));
    }
    let folder = staging::private_folder()
        .ok_or_else(|| std::io::Error::new(ErrorKind::NotFound, "no private folder"))?;
    let mut file = staging::unnamed_file(&folder)?;
    let copied = std::io::copy(&mut source.take(host.installer_limit + 1), &mut file)?;
    if copied > host.installer_limit {
        return Err(std::io::Error::new(
            ErrorKind::FileTooLarge,
            "the installer is too large",
        ));
    }
    file.rewind()?;
    Ok(LockedInstaller { file })
}

impl Read for LockedInstaller {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.file.read(buf)
    }
}

impl LockedInstaller {
    /// Start getting this installer's version ready to take the place of the running one,
    /// and to be started as the instance `name`. Returns at once. Once it is ready, the
    /// application has `wait_secs` to end.
    pub(crate) fn start(self, name: Option<&SessionName>, wait_secs: u32) -> Pending {
        let started = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .and_then(|exe| self.spawn(&exe, name, wait_secs));
        match started {
            Ok((child, socket)) => Pending {
                helper: RefCell::new(Some(Helper { child, socket })),
                state: Cell::new(State::Waiting),
            },
            Err(why) => {
                log::warn!("update: cannot start the helper: {why}");
                Pending {
                    helper: RefCell::new(None),
                    state: Cell::new(State::Ended(Ending::Failed as i32)),
                }
            }
        }
    }

    fn spawn(
        mut self,
        exe: &Path,
        name: Option<&SessionName>,
        wait_secs: u32,
    ) -> std::io::Result<(Child, UnixStream)> {
        // The helper shares this file's position, and the check has read it to the end.
        self.file.rewind()?;
        let (ours, theirs) = UnixStream::pair()?;
        ours.set_nonblocking(true)?;
        // The socket and the installer travel as the standard streams, which is the one way
        // to hand over open files without unsafe code between fork and exec. Of the
        // environment it gets where the sessions are, and nothing that could decide what an
        // installation does.
        let child = Command::new(exe)
            .arg(HELPER_SWITCH)
            .arg(PROTOCOL)
            .arg(wait_secs.to_string())
            .args(name.map(SessionName::shown))
            .env_clear()
            .envs(
                KEPT_VARIABLES
                    .iter()
                    .filter_map(|name| std::env::var_os(name).map(|value| (*name, value))),
            )
            .current_dir("/")
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            .stdout(Stdio::from(self.file))
            .stderr(Stdio::null())
            .spawn()?;
        Ok((child, ours))
    }
}

/// The application's end of a running helper.
#[derive(Debug)]
struct Helper {
    child: Child,
    socket: UnixStream,
}

/// An update that is being made ready, or is waiting for this process to end. Dropping it
/// calls it off, and then nothing has changed.
#[derive(Debug)]
pub struct Pending {
    helper: RefCell<Option<Helper>>,
    state: Cell<State>,
}

/// The socket [`say_leaving`] writes to, or -1.
static LAST_WORD_TO: AtomicI32 = AtomicI32::new(-1);

/// The last thing the application does. A crash, a kill and `_exit` never come here.
extern "C" fn say_leaving() {
    let socket = LAST_WORD_TO.load(Ordering::Acquire);
    if socket >= 0 {
        let word = [Word::Leaving as u8];
        // SAFETY: the descriptor was given up to this function by `proceed` and is never
        // closed; the buffer is one byte, as stated.
        unsafe { libc::write(socket, word.as_ptr().cast(), word.len()) };
    }
}

impl Pending {
    /// Where the update stands now. Never blocks.
    pub fn state(&self) -> State {
        let mut slot = self.helper.borrow_mut();
        if let Some(helper) = slot.as_mut() {
            let mut word = [0];
            if matches!(helper.socket.read(&mut word), Ok(1)) && word[0] == Word::Ready as u8 {
                self.state.set(State::Ready);
            }
            let code = match helper.child.try_wait() {
                Ok(None) => return self.state.get(),
                Ok(Some(status)) => {
                    log::warn!("update: the helper ended: {status}");
                    status.code()
                }
                Err(why) => {
                    log::warn!("update: the helper cannot be watched: {why}");
                    None
                }
            };
            *slot = None;
            self.state.set(ended(code));
        }
        self.state.get()
    }

    /// Call the update off.
    pub fn cancel(self) {}

    /// Have the update installed once this process has ended. Call it when nothing but
    /// returning from `main` is left to do: a process that ends any other way after this
    /// is taken to have crashed, and is not updated. Waits for the helper's answer.
    pub fn proceed(self) -> Result<(), State> {
        let state = self.state();
        let (State::Ready, Some(mut helper)) = (state, self.helper.take()) else {
            return Err(state);
        };
        if let Err(why) = accepted(&mut helper.socket) {
            log::warn!("update: the helper did not answer: {why}");
            // It may have heard and be about to act. This process is not ending on its
            // word, so it must not.
            let _ = helper.child.kill();
            return Err(ended(helper.child.wait().ok().and_then(|s| s.code())));
        }
        LAST_WORD_TO.store(helper.socket.into_raw_fd(), Ordering::Release);
        // SAFETY: a function with C linkage that captures nothing and cannot unwind.
        if unsafe { libc::atexit(say_leaving) } != 0 {
            let _ = helper.child.kill();
            return Err(ended(None));
        }
        Ok(())
    }
}

/// The state after a helper ended with `code`, or by a signal.
fn ended(code: Option<i32>) -> State {
    State::Ended(code.unwrap_or(Ending::Failed as i32))
}

/// Tell the helper to proceed and hear that it will.
fn accepted(socket: &mut UnixStream) -> std::io::Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(ACKNOWLEDGE_WITHIN))?;
    socket.write_all(&[Word::Proceed as u8])?;
    let mut word = [0];
    socket.read_exact(&mut word)?;
    if word[0] == Word::Accepted as u8 {
        Ok(())
    } else {
        Err(std::io::Error::from(ErrorKind::InvalidData))
    }
}

/// This launch was handed to a running copy, which is all the start there will be. Where that
/// copy runs this very program it speaks for itself, once it has its windows and a session
/// manager; any other says
/// nothing about this version, so this process does.
pub fn launch_was_forwarded() {
    let program = std::env::current_exe().and_then(std::fs::canonicalize);
    if !program.is_ok_and(|program| helper::is_running(&program)) {
        confirm_started();
    }
}

/// Let another copy of this application come to the front in place of this one, which macOS
/// does not let it do by itself: the one with a question about unsaved documents. The new
/// version needs none of it: Launch Services opens it in front.
///
/// `-[NSApplication yieldActivationToApplicationWithBundleIdentifier:]`, which changes nothing
/// until that copy asks. Nothing where there is no bundle, or no AppKit in the process.
pub fn pass_front() {
    use std::ffi::{c_char, c_void};
    type Id = *mut c_void;
    type Sel = *const c_void;
    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        /// Untyped on purpose: cast to the exact signature of each message.
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }
    // SAFETY: on the main thread. The names are NUL-terminated literals; the runtime answers
    // null for a class that is not loaded, and a message to null does nothing. The signatures
    // are those of `NSApplication.h` and `NSBundle.h`; the method is macOS 14's, and the
    // bundle requires a later one.
    unsafe {
        let get: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let give: extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
        let pool = objc_autoreleasePoolPush();
        let selector = |name: &std::ffi::CStr| sel_registerName(name.as_ptr());
        let bundle = get(objc_getClass(c"NSBundle".as_ptr()), selector(c"mainBundle"));
        let identifier = get(bundle, selector(c"bundleIdentifier"));
        let application = objc_getClass(c"NSApplication".as_ptr());
        if !identifier.is_null() && !application.is_null() {
            give(
                get(application, selector(c"sharedApplication")),
                selector(c"yieldActivationToApplicationWithBundleIdentifier:"),
                identifier,
            );
        }
        objc_autoreleasePoolPop(pool);
    }
}

/// Tell the helper that started this copy, if one did, that it runs: once it shows a window
/// and a session manager serves it, or it has handed its launch to another ([`launch_was_forwarded`]). Until then a copy that
/// ends, with whatever code, is taken to be broken and the old one put back.
///
/// The marker's name is made from this bundle's own identity, so no argument and no other
/// process's word chooses what is deleted.
pub fn confirm_started() {
    let marker = own_bundle().and_then(|bundle| staging::marker_for(&bundle));
    if let Some(marker) = marker {
        if std::fs::remove_file(marker).is_ok() {
            log::info!("update: this version was just installed");
        }
    }
}

/// Clear what earlier updates left behind, on a thread of its own: it can be a whole
/// bundle. For a copy that is a bundle itself, so that no build in a source tree does it, and
/// only once it runs as [`confirm_started`] means it: what is left may be the version before this one, whose
/// helper the Mac's restart ended before it could put it back.
pub fn clear_leftovers() {
    if own_bundle().is_none() {
        return;
    }
    let thread = std::thread::Builder::new().name("update-leftovers".to_owned());
    if let Err(why) = thread.spawn(staging::clear_leftovers) {
        log::warn!("update: leftovers are not looked for: {why}");
    }
}

/// Whether `offered` may replace `installed`: only a later version may.
fn is_newer(offered: &str, installed: &str) -> bool {
    match (offered.parse::<Version>(), installed.parse::<Version>()) {
        (Ok(offered), Ok(installed)) => offered > installed,
        _ => false,
    }
}

/// Whether `socket` is a socket at all, so that a helper started by hand does nothing.
fn is_socket(socket: &impl AsRawFd) -> bool {
    // SAFETY: a zeroed `stat` is a valid buffer, and `fstat` fills it for a descriptor the
    // caller holds open.
    unsafe {
        let mut stat: libc::stat = std::mem::zeroed();
        libc::fstat(socket.as_raw_fd(), &mut stat) == 0
            && stat.st_mode & libc::S_IFMT == libc::S_IFSOCK
    }
}

#[cfg(test)]
mod tests;

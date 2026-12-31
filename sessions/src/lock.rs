//! The lock that says a session is open (TDD 8.21).
//!
//! Each process that owns a session holds `open.lock` in the session's state folder,
//! exclusively, until it gives the session up or ends; the system releases it however the
//! process ends. A separate copy that borrowed the session holds `lent.lock` instead (TDD
//! 8.5, the application's `session::lent`), so a session is open when either is held.
//!
//! Nothing here starts a thread. An editor that starts waits for an owner for a moment and no
//! longer ([`hold_within`], [`is_free_within`]), since it reads the session next; after that
//! a lock it finds owned is tried for again from a timer on its main loop. The Manager waits
//! as long as it takes, in [`wait_while_held`], on threads of its own. The lock only reports: which process may start, and which one
//! answers launches, is decided by the application ID as before.
//!
//! The few things here that differ by platform stay beside the protocol they are part of,
//! an exception to POLICY's platform seams: the order of removal and unlocking, how the file
//! is opened and known to be the same one, and which errors mean it is being removed.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Held by the process that owns the session.
pub(crate) const OPEN_LOCK: &str = "open.lock";

/// Held by a separate copy that borrowed the session.
const LENT_LOCK: &str = "lent.lock";

/// How long an owner goes on trying for a lock that another process holds, and the pauses
/// between tries, doubling from the first to the longest: a previous copy may take a while
/// to end.
const PATIENCE: Duration = Duration::from_secs(60);
const FIRST_PAUSE: Duration = Duration::from_millis(10);
const LONGEST_PAUSE: Duration = Duration::from_secs(1);

/// The lock of one session, held. Dropping it unlocks rather than only closes: the lock is
/// the open file's, so another descriptor of it, such as a child's between `fork` and
/// `exec`, would keep it held.
#[derive(Debug)]
pub struct SessionLock {
    /// `None` once dropped.
    file: Option<File>,
    /// What a claim made for itself and takes away with it, unless the lock is adopted.
    unused: Option<PathBuf>,
}

/// Take back what a claim nobody kept leaves in `folder`: the lock file, and the folder if
/// nothing else is in it, since a folder holding only locks is not a session.
fn remove_unused(folder: &Path) {
    // Windows refuses while anyone who would lock it has it open (`lock_options`).
    if let Err(e) = std::fs::remove_file(folder.join(OPEN_LOCK)) {
        log::debug!("a session's unused lock is left: {e}");
    } else if !folder.is_symlink() {
        // A link or a junction is the user's, however empty what it names.
        if let Err(e) = std::fs::remove_dir(folder) {
            log::debug!("a claimed session's folder is kept: {e}");
        }
    }
}

impl SessionLock {
    /// Unlock, taking back what an unused claim leaves. `look` runs after each step, where
    /// a test sees what another process would.
    fn let_go(&mut self, look: impl Fn()) {
        let mut unused = self.unused.take();
        // On Unix the file is removed while still locked, so that nobody can have taken it
        // over first; Windows cannot remove a file that this handle keeps from deletion.
        if cfg!(unix) {
            if let Some(folder) = unused.take() {
                remove_unused(&folder);
                look();
            }
        }
        if let Some(file) = self.file.take() {
            if let Err(e) = file.unlock() {
                log::warn!("cannot release a session's lock: {e}");
            }
        }
        look();
        if let Some(folder) = unused {
            remove_unused(&folder);
        }
    }
}

impl Drop for SessionLock {
    fn drop(&mut self) {
        self.let_go(|| {});
    }
}

/// How a lock file is opened by whoever means to hold it: private to the user, readable as
/// well as writable (a shared lock on a network folder needs that), and on Windows not
/// removable by another while open.
fn lock_options() -> std::fs::OpenOptions {
    let mut options = File::options();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_SHARE_READ | FILE_SHARE_WRITE`, without `FILE_SHARE_DELETE`.
        const SHARED: u32 = 0x1 | 0x2;
        options.share_mode(SHARED);
    }
    options
}

/// Whether `file` is still the one `path` names. An abandoned claim removes its lock file,
/// and somebody may have opened it just before: a lock on that one holds nothing.
fn is_still_at(file: &File, path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |m: std::fs::Metadata| (m.dev(), m.ino());
        match (file.metadata(), std::fs::metadata(path)) {
            (Ok(held), Ok(named)) => id(held) == id(named),
            _ => false,
        }
    }
    // Windows removes no file a taker has open (`lock_options`).
    #[cfg(not(unix))]
    {
        let _ = (file, path);
        true
    }
}

/// Whether making a session's folder or opening its lock file failed because it was being
/// removed: the folder went, after it was found there (`AlreadyExists`) or before, which
/// macOS reports as `EINVAL` when it goes in that very moment (measured), or, on Windows,
/// the file is still on its way out, or its remover has it open that very moment, which
/// [`lock_options`] does not share (measured).
fn is_being_removed(error: &io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::AlreadyExists
    ) || (cfg!(target_os = "macos") && error.kind() == io::ErrorKind::InvalidInput)
        || (cfg!(windows)
            && (error.kind() == io::ErrorKind::PermissionDenied
                || error.raw_os_error() == Some(ERROR_SHARING_VIOLATION)))
}

/// Open the lock file at `path`, private to the user, in the folder `make` makes for it,
/// both again, while `again` says so, if an abandoned claim is removing them.
fn open_in(
    path: &Path,
    mut make: impl FnMut() -> io::Result<()>,
    mut again: impl FnMut() -> bool,
) -> io::Result<File> {
    loop {
        // The folder may go while it is being made or looked at, as well as after.
        match make().and_then(|()| lock_options().open(path)) {
            Err(e) if is_being_removed(&e) && again() => {}
            opened => return opened,
        }
    }
}

/// Open the lock file a separate copy holds on the session it borrows ([`lent_lock_path`]),
/// creating the folder too.
pub fn open_lent_lock(folder: &Path) -> io::Result<File> {
    let make = || support::privatedir::create_state_dir(folder);
    open_in(&lent_lock_path(folder), make, patience())
}

impl SessionLock {
    /// Lock the session whose state folder is `folder`, creating the folder and the file
    /// private to the user; `None` when another process holds it. Waits for those asking
    /// about it ([`lock_alone`]), never for an owner. A folder or file that is being
    /// removed is tried again while `again` says so.
    fn try_take(folder: &Path, again: impl FnMut() -> bool) -> io::Result<Option<Self>> {
        Self::take_meanwhile(folder, again, || {})
    }

    /// [`try_take`](Self::try_take), running `meanwhile` between opening the file and
    /// locking it, where a test puts what another process may do there.
    fn take_meanwhile(
        folder: &Path,
        mut again: impl FnMut() -> bool,
        mut meanwhile: impl FnMut(),
    ) -> io::Result<Option<Self>> {
        let path = folder.join(OPEN_LOCK);
        loop {
            let make = || support::privatedir::create_state_dir(folder);
            let file = open_in(&path, make, &mut again)?;
            meanwhile();
            if !lock_alone(&file)? {
                return Ok(None);
            }
            if is_still_at(&file, &path) {
                return Ok(Some(Self {
                    file: Some(file),
                    unused: None,
                }));
            }
            if !again() {
                return Err(io::ErrorKind::NotFound.into());
            }
        }
    }

    /// Lock a session other than this process's own, before moving into its folder:
    /// `None` when it is open anywhere. A process that holds it may pass it to [`adopt`].
    /// One dropped instead takes away the lock file, and the folder if that leaves it
    /// empty; what the caller wrote there is the caller's to remove. The folder the
    /// sessions' folders are in stays. Never waits for an owner.
    pub fn claim(folder: &Path) -> io::Result<Option<Self>> {
        let Some(mut lock) = Self::try_take(folder, patience())? else {
            return Ok(None);
        };
        lock.unused = Some(folder.to_owned());
        Ok((!is_lent(folder)?).then_some(lock))
    }

    /// Let go of the lock of the session that was in `folder` and is no more, leaving
    /// nothing of it: the lock file goes, and the folder if that leaves it empty.
    pub fn leave_nothing(mut self, folder: &Path) {
        // Where a separate copy had borrowed the session. Nobody holds it: this lock is had.
        let _ = std::fs::remove_file(lent_lock_path(folder));
        self.unused = Some(folder.to_owned());
    }
}

/// Whether `name` is that of a lock file in a session's state folder.
pub(crate) fn is_lock_file(name: &std::ffi::OsStr) -> bool {
    name == OPEN_LOCK || name == LENT_LOCK
}

/// The lock a separate copy that borrowed the session in `folder` holds.
pub fn lent_lock_path(folder: &Path) -> PathBuf {
    folder.join(LENT_LOCK)
}

/// Whether a separate copy has borrowed the session in `folder`. One that borrows takes its
/// lock and then looks for the session's name, so whoever takes both the lock and the name
/// of a session asks this again once it has the name: one of the two then sees the other.
pub fn is_lent(folder: &Path) -> io::Result<bool> {
    is_held(&lent_lock_path(folder))
}

/// How long a lock held only by those asking about it, or a lock file being removed, is
/// tried for, and the pause between tries once yielding has not been enough.
// Longer under test, where a loaded machine delays the thread that is to let go.
const ASKER_PATIENCE: Duration = Duration::from_millis(if cfg!(test) { 5000 } else { 250 });
const ASKER_PAUSE: Duration = Duration::from_millis(1);
const ASKER_YIELDS: u32 = 16;

/// The pause before another try: `false`, with none, once [`ASKER_PATIENCE`] is spent.
fn patience() -> impl FnMut() -> bool {
    let deadline = Instant::now() + ASKER_PATIENCE;
    let mut tries = 0;
    move || {
        if Instant::now() >= deadline {
            return false;
        }
        if tries < ASKER_YIELDS {
            tries += 1;
            std::thread::yield_now();
        } else {
            std::thread::sleep(ASKER_PAUSE);
        }
        true
    }
}

/// Lock `file` for this process alone; `false` when another owns it, holding it
/// exclusively. A shared holder is somebody asking about it ([`is_open`], or waiting for
/// its owner to end) and lets go at once, so it is waited out. **May block for that
/// instant**, at most [`ASKER_PATIENCE`].
pub fn lock_alone(file: &File) -> io::Result<bool> {
    let mut again = patience();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(true),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e),
        }
        match file.try_lock_shared() {
            Ok(()) => file.unlock()?,
            Err(TryLockError::WouldBlock) => return Ok(false),
            Err(TryLockError::Error(e)) => return Err(e),
        }
        if !again() {
            return Ok(false);
        }
    }
}

/// Whether a process holds the file at `path` exclusively; `false` when there is no file.
/// Asked with a shared lock, held for an instant, so that two askers never take each other
/// for an owner.
pub fn is_held(path: &Path) -> io::Result<bool> {
    let file = match File::options().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            Ok(false)
        }
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Whether a process owns the session whose state folder is `folder`, however busy or
/// frozen it is. Creates and changes nothing. An error means that it cannot be told.
pub fn is_open(folder: &Path) -> io::Result<bool> {
    Ok(is_held(&folder.join(OPEN_LOCK))? || is_held(&lent_lock_path(folder))?)
}

/// Whether an editor holds the session in `folder` as its own, a separate copy that has
/// borrowed it apart. One that cannot be asked about counts as held.
pub fn is_owned(folder: &Path) -> bool {
    is_held(&folder.join(OPEN_LOCK)).unwrap_or_else(|e| {
        log::warn!("cannot tell whether a session is open, so it counts as open: {e}");
        true
    })
}

/// The lock files of the session in `folder` that a process holds now: what to
/// [`wait_while_held`] on. Empty when the session is not open. One that cannot be asked
/// about counts as held.
pub fn held_locks(folder: &Path) -> Vec<PathBuf> {
    [OPEN_LOCK, LENT_LOCK]
        .into_iter()
        .map(|lock| folder.join(lock))
        .filter(|path| {
            is_held(path).unwrap_or_else(|e| {
                log::warn!("cannot tell whether a session is open, so it counts as open: {e}");
                true
            })
        })
        .collect()
}

/// Block until nobody holds the lock at `path` exclusively: its holder let it go or ended,
/// however it ended. Asked with a shared lock, held for an instant, so it takes nothing
/// from anybody and any number may wait. For a thread of its own: it waits as long as the
/// holder lives. No file is no holder: an abandoned claim takes its lock file with it.
pub fn wait_while_held(path: &Path) -> io::Result<()> {
    let file = match File::options().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    file.lock_shared()?;
    file.unlock()
}

/// The lock this process holds on its own session.
struct Own {
    /// Counts changes of mind, so that a retry for an earlier one gives up.
    generation: u64,
    lock: Option<SessionLock>,
    /// The timer of the next try, while the lock is being waited for.
    retry: Option<glib::Source>,
    /// What [`once_held`] was asked to run.
    then: Option<Box<dyn FnOnce() + Send>>,
}

static OWN: Mutex<Own> = Mutex::new(Own {
    generation: 0,
    lock: None,
    retry: None,
    then: None,
});

fn own() -> std::sync::MutexGuard<'static, Own> {
    OWN.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Own {
    /// Forget what was wanted until now: its generation, and the timer waiting for it.
    fn supersede(&mut self) -> u64 {
        self.generation += 1;
        if let Some(timer) = self.retry.take() {
            timer.destroy();
        }
        self.generation
    }
}

/// Hold the lock of this process's session, whose state folder is `folder`, from now on,
/// in place of any held before. Never waits for an owner: a lock owned elsewhere for the
/// moment (a copy still ending) is tried for again from a timer on the calling thread's
/// main context, which must be the one the main loop runs.
///
/// The first try is made at once, with or without a main loop. The later ones wait for one:
/// called before the loop runs, they start when it does, and in a process that never runs
/// one the lock stays untaken.
pub fn hold(folder: &Path) {
    let mut own = own();
    let generation = own.supersede();
    own.lock = None;
    if try_hold(&mut own, folder).is_some() {
        let deadline = Instant::now() + PATIENCE;
        wait(
            &mut own,
            generation,
            folder.to_owned(),
            FIRST_PAUSE,
            deadline,
        );
    }
}

/// What came of [`hold_within`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// This process holds the lock.
    Free,
    /// Another process still does.
    Held,
    /// The lock cannot be used there at all, by anybody.
    Unusable,
}

/// [`hold`], blocking until the lock is had, for `patience` at most: for a start, which has
/// no window yet and is about to read the session. Only an owner is waited for.
pub fn hold_within(folder: &Path, patience: Duration) -> Found {
    // Held already, it would be waited for as another's.
    release();
    let deadline = Instant::now() + patience;
    let mut found = Found::Held;
    // On Windows a file on its way out and one nobody may open fail alike: only the first
    // is gone in a moment.
    let mut going = None;
    let is_over = until(deadline, || {
        match SessionLock::try_take(folder, || false) {
            Ok(Some(lock)) => {
                adopt(lock);
                found = Found::Free;
            }
            Ok(None) => {
                going = None;
                return false;
            }
            Err(e) if is_being_removed(&e) && going.get_or_insert_with(self::patience)() => {
                return false;
            }
            Err(_) => found = Found::Unusable,
        }
        true
    });
    if !is_over || found == Found::Unusable {
        // Says why, and goes on trying.
        hold(folder);
        if is_had() {
            return Found::Free;
        }
    }
    found
}

/// Block until no editor and no Manager holds the session in `folder` as its own, for
/// `patience` at most, taking nothing; whether that is so.
pub fn is_free_within(folder: &Path, patience: Duration) -> bool {
    until(Instant::now() + patience, || !is_owned(folder))
}

/// Ask `is_so` until it is, or it is `deadline`; whether it is.
fn until(deadline: Instant, mut is_so: impl FnMut() -> bool) -> bool {
    loop {
        if is_so() {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        std::thread::sleep(left.min(FIRST_PAUSE));
    }
}

/// Run `then` once this process holds its session's lock: now, or when a try that
/// [`hold`] has pending succeeds, on the thread that try runs on. Never, if it gives up.
pub fn once_held(then: impl FnOnce() + Send + 'static) {
    let mut own = own();
    if own.lock.is_some() {
        drop(own);
        then();
    } else {
        own.then = Some(Box::new(then));
    }
}

/// Whether this process holds its session's lock now.
pub fn is_had() -> bool {
    own().lock.is_some()
}

/// Take `lock`, claimed for another session, as this process's own, giving up the one held
/// before: the step that moves a process from one session to another.
pub fn adopt(lock: SessionLock) {
    drop(exchange(lock));
}

/// [`adopt`], keeping the lock held before for as long as the caller needs it.
pub fn exchange(mut lock: SessionLock) -> Option<SessionLock> {
    lock.unused = None;
    let mut own = own();
    own.supersede();
    own.lock.replace(lock)
}

/// Give up this process's session. A process ending does this first, so that a child it
/// has just started cannot keep the lock.
pub fn release() {
    let mut own = own();
    own.supersede();
    own.lock = None;
}

/// One try for the lock; why it is not held now, if it is not.
fn try_hold(own: &mut Own, folder: &Path) -> Option<String> {
    // Once: a lasting error would hold up the main thread at every try, and the timer
    // is the wait for a passing one.
    match SessionLock::try_take(folder, || false) {
        Ok(lock) => own.lock = lock,
        Err(e) => {
            log::debug!("cannot lock the session in {}: {e}", folder.display());
            return Some(e.to_string());
        }
    }
    own.lock
        .is_none()
        .then(|| "another process holds it".to_owned())
}

/// Try again after `pause`, then at doubling pauses, until `deadline`.
fn wait(own: &mut Own, generation: u64, folder: PathBuf, pause: Duration, deadline: Instant) {
    let timer = glib::timeout_source_new(
        pause,
        Some("session-lock"),
        glib::Priority::DEFAULT,
        move || {
            try_again(generation, &folder, pause, deadline);
            glib::ControlFlow::Break
        },
    );
    timer.attach(Some(&glib::MainContext::ref_thread_default()));
    own.retry = Some(timer);
}

fn try_again(generation: u64, folder: &Path, pause: Duration, deadline: Instant) {
    let mut own = own();
    if own.generation != generation {
        return;
    }
    own.retry = None;
    let Some(why) = try_hold(&mut own, folder) else {
        let then = own.then.take();
        drop(own);
        if let Some(then) = then {
            then();
        }
        return;
    };
    if Instant::now() < deadline {
        let pause = (pause * 2).min(LONGEST_PAUSE);
        wait(&mut own, generation, folder.to_owned(), pause, deadline);
    } else {
        log::warn!(
            "could not lock the session in {}: it will not show as open ({why})",
            folder.display()
        );
    }
}

#[cfg(test)]
mod tests;

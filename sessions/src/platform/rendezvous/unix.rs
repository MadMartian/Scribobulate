//! The Manager's lock and socket. The lock, in the state folder whose sessions it watches,
//! elects one Manager for that folder; the socket is how a launch reaches it, in a folder
//! only its owner can enter, and each side checks that the other runs as the same user. No
//! session bus is needed. The lock is not beside the socket: the runtime folder a launch
//! names may differ, and may be cleaned under a running Manager. Where the usual folder
//! cannot be used, as when another account made it first, the Manager listens in a new
//! one, and the lock's file says where.
//!
//! An editor's connection lasts. Neither side waits to write on it: a line there is no room
//! for ends the connection. The Manager reads each on a thread of its own, the editor
//! from its main loop.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::messages::{
    Editor, FromEditor, FromManager, Hearer, Lines, Opening, Request, Say, Tell, Who,
    MAX_MESSAGE_BYTES, TAKEN,
};
use crate::platform::answering::{self, Places};

/// How long one read or write of a connection may take before it is dropped.
const PATIENCE: Duration = Duration::from_millis(500);

/// How much of a lasting connection is read at once.
const READ_BYTES: usize = 4096;

/// An editor's thread only reads lines and passes them on.
const EDITOR_STACK: usize = 128 * 1024;

/// The longest socket path both Linux (108 bytes) and macOS (104) take whole. macOS gives
/// every user a temporary folder of 49 bytes, and the folder in it names the user by
/// number, so the files' own names are kept short (`the_socket_fits_in_a_macos_folder`).
const MAX_SOCKET_PATH: usize = 100;

fn socket_name(tag: &str) -> String {
    format!("manager-{tag}.sock")
}

/// The lock's file, in the state folder.
const LOCK_FILE: &str = "manager.lock";

/// Where a folder is made for a socket that cannot be in the usual one: a short path,
/// and one every system has.
const SPARE_PARENT: &str = "/tmp";

/// What such a folder is called, ahead of six characters chosen by the system.
const SPARE_PREFIX: &str = "scrib-mgr-";
const SPARE_CHOSEN: usize = 6;

/// How often the Manager looks whether its socket is still there. A newcomer that finds
/// it gone goes on asking for longer than this.
const SOCKET_LOOK_MILLIS: libc::c_int = 1000;

/// The two files one Manager is found by.
#[derive(Debug)]
pub struct Address {
    lock: PathBuf,
    spots: Spots,
    /// The user each side requires the other to be: this process's own, but in a test.
    user: libc::uid_t,
}

impl Address {
    pub(crate) fn new(app_state: &Path, tag: &str) -> Option<Self> {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .or_else(|| std::env::var_os("TMPDIR"))
            .map(PathBuf::from)
            .filter(|base| base.is_absolute())
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        Some(Self::under(&base, app_state, tag))
    }

    /// The address whose usual socket is under the runtime folder `base`. Nothing is made
    /// or looked at: what cannot be used is found by the one elected.
    fn under(base: &Path, app_state: &Path, tag: &str) -> Self {
        Self {
            lock: app_state.join(LOCK_FILE),
            spots: Spots {
                usual: support::privatedir::rendezvous_dir(base).join(socket_name(tag)),
                spare_parent: PathBuf::from(SPARE_PARENT),
            },
            user: own_user(),
        }
    }

    pub(crate) fn elect(&self) -> io::Result<Option<Listener>> {
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&self.lock)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
        // A Manager that was killed leaves the folder it made.
        self.spots.remove_spare(&self.elected_socket());
        let (socket, path) = self.spots.bind()?;
        if let Err(e) = record_first(&lock, &path, &self.spots.usual) {
            self.spots.remove_spare(&path);
            return Err(e);
        }
        Ok(Some(Listener {
            socket,
            bound: Arc::new(Mutex::new(Bound { path, ended: false })),
            spots: self.spots.clone(),
            unkept: false,
            user: self.user,
            lock,
            lock_path: self.lock.clone(),
        }))
    }

    /// Where the elected one listens, which is not where this process would have if it
    /// was given another runtime folder.
    fn elected_socket(&self) -> PathBuf {
        match std::fs::read(&self.lock) {
            Ok(path) if !path.is_empty() => PathBuf::from(OsString::from_vec(path)),
            _ => self.spots.usual.clone(),
        }
    }

    /// A connection to the elected Manager, once it is known to be this user's.
    fn connect(&self) -> io::Result<UnixStream> {
        let socket = self.elected_socket();
        // What was recorded may name a folder that is no longer ours.
        if let Some(folder) = socket.parent() {
            support::privatedir::check_private_dir(folder)?;
        }
        let stream = connect_without_waiting(&socket)?;
        same_user(&stream, self.user)?;
        Ok(stream)
    }

    pub(crate) fn join(
        &self,
        line: &str,
        hear: impl FnMut(FromManager) + Send + 'static,
    ) -> io::Result<Link> {
        let stream = Arc::new(self.connect()?);
        stream.set_nonblocking(true)?;
        send_now(&stream, line)?;
        Ok(Link::watch(stream, hear))
    }

    pub(crate) fn send(&self, line: &str) -> io::Result<()> {
        let mut stream = self.connect()?;
        limited(stream.set_read_timeout(Some(PATIENCE)))?;
        limited(stream.set_write_timeout(Some(PATIENCE)))?;
        stream.write_all(line.as_bytes())?;
        let mut reply = String::new();
        stream
            .take(MAX_MESSAGE_BYTES as u64)
            .read_to_string(&mut reply)?;
        if reply == TAKEN {
            Ok(())
        } else {
            Err(io::ErrorKind::UnexpectedEof.into())
        }
    }
}

/// Where a Manager may listen.
#[derive(Debug, Clone)]
struct Spots {
    /// In the user's runtime folder. A launch that finds no record goes here.
    usual: PathBuf,
    /// Where a folder is made when the usual one cannot be used.
    spare_parent: PathBuf,
}

impl Spots {
    /// Bind the usual socket, or else one in a new folder, and say which.
    fn bind(&self) -> io::Result<(UnixListener, PathBuf)> {
        match bind_in(&self.usual) {
            Ok(socket) => Ok((socket, self.usual.clone())),
            Err(e) => {
                log::warn!("cannot listen at {}: {e}", self.usual.display());
                self.bind_spare()
            }
        }
    }

    fn bind_spare(&self) -> io::Result<(UnixListener, PathBuf)> {
        let name = self.usual.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let path = make_spare_folder(&self.spare_parent)?.join(name);
        match bind_in(&path) {
            Ok(socket) => Ok((socket, path)),
            Err(e) => {
                self.remove_spare(&path);
                Err(e)
            }
        }
    }

    /// Remove `socket` and its folder, if that is a folder one of this address's Managers
    /// made: the socket's name, directly in the spare parent, named as one, and private
    /// to this user. Anything else is left alone.
    fn remove_spare(&self, socket: &Path) {
        let Some(folder) = socket.parent() else {
            return;
        };
        let made = socket.file_name() == self.usual.file_name()
            && folder.parent() == Some(&self.spare_parent)
            && folder.file_name().is_some_and(|name| {
                let chosen = name.as_bytes().strip_prefix(SPARE_PREFIX.as_bytes());
                chosen.is_some_and(|chosen| {
                    chosen.len() == SPARE_CHOSEN && chosen.iter().all(u8::is_ascii_alphanumeric)
                })
            })
            && support::privatedir::check_private_dir(folder).is_ok();
        if made {
            let _ = std::fs::remove_file(socket);
            // Never what else is in it.
            let _ = std::fs::remove_dir(folder);
        }
    }
}

/// A new folder in `parent` that only this user can enter, under a name nobody can have
/// taken first.
fn make_spare_folder(parent: &Path) -> io::Result<PathBuf> {
    let template = format!("{SPARE_PREFIX}{}", "X".repeat(SPARE_CHOSEN));
    let mut path = parent.join(template).into_os_string().into_vec();
    path.push(0);
    // SAFETY: NUL-terminated and writable; only the `X`s are written over.
    if unsafe { libc::mkdtemp(path.as_mut_ptr().cast()) }.is_null() {
        return Err(io::Error::last_os_error());
    }
    path.pop();
    Ok(PathBuf::from(OsString::from_vec(path)))
}

/// Bind the socket at `path`, in a folder private to this user.
fn bind_in(path: &Path) -> io::Result<UnixListener> {
    if path.as_os_str().len() >= MAX_SOCKET_PATH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "too long for a socket",
        ));
    }
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    support::privatedir::make_private_dir(folder)?;
    bind(path)
}

/// Bind the socket at `path`. The caller holds the lock, so no Manager owns the path:
/// what is there was left by one that was killed.
fn bind(path: &Path) -> io::Result<UnixListener> {
    let _ = std::fs::remove_file(path);
    let socket = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(socket)
}

/// Write where the Manager listens into its lock's file. Written over what is there, so
/// that a failure does not first empty it.
fn record(lock: &File, socket: &Path) -> io::Result<()> {
    let bytes = socket.as_os_str().as_bytes();
    lock.write_all_at(bytes, 0)?;
    lock.set_len(bytes.len() as u64)
}

/// [`record`] for one just elected, whose lock's file holds what another wrote. A launch
/// that finds it empty goes to the usual socket, so only for that one may the writing fail.
fn record_first(lock: &File, socket: &Path, usual: &Path) -> io::Result<()> {
    let Err(e) = record(lock, socket) else {
        return Ok(());
    };
    let _ = lock.set_len(0);
    if socket != usual {
        return Err(e);
    }
    log::warn!("cannot say where the session manager listens: {e}");
    Ok(())
}

/// [`UnixStream::connect`], which on Linux waits without limit for a listener whose queue
/// is full. This one fails at once.
fn connect_without_waiting(path: &Path) -> io::Result<UnixStream> {
    // SAFETY: `sockaddr_un` is plain data, for which all zeroes is a value.
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let bytes = path.as_os_str().as_bytes();
    // One byte is left for the NUL that ends the path.
    if bytes.len() >= address.sun_path.len() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for (to, from) in address.sun_path.iter_mut().zip(bytes) {
        *to = *from as libc::c_char;
    }
    // SAFETY: takes plain numbers.
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a new descriptor that nothing else closes.
    let stream = UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) });
    // SAFETY: the descriptor is the stream's, open here.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    stream.set_nonblocking(true)?;
    let size = std::mem::size_of_val(&address) as libc::socklen_t;
    // SAFETY: `address` is valid for the read, and `size` is its size.
    if unsafe { libc::connect(fd, std::ptr::addr_of!(address).cast(), size) } != 0 {
        return Err(io::Error::last_os_error());
    }
    stream.set_nonblocking(false)?;
    Ok(stream)
}

/// The Manager's end. Held for as long as the process is the Manager.
#[derive(Debug)]
pub struct Listener {
    socket: UnixListener,
    bound: Arc<Mutex<Bound>>,
    spots: Spots,
    /// Set while the socket cannot be bound again, which has then been said.
    unkept: bool,
    user: libc::uid_t,
    /// Held for as long as this is.
    lock: File,
    lock_path: PathBuf,
}

/// Where the socket is, between the thread that keeps it there and the one that ends.
#[derive(Debug)]
struct Bound {
    path: PathBuf,
    /// The Manager is ending: nothing is to be bound again.
    ended: bool,
}

fn held(bound: &Mutex<Bound>) -> MutexGuard<'_, Bound> {
    bound.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Held while the Manager serves, and dropped as it ends: a folder made for its socket is
/// removed with it.
#[must_use = "dropping it says the Manager is ending"]
#[derive(Debug)]
pub struct Leaving {
    bound: Arc<Mutex<Bound>>,
    spots: Spots,
}

impl Drop for Leaving {
    fn drop(&mut self) {
        let mut bound = held(&self.bound);
        bound.ended = true;
        self.spots.remove_spare(&bound.path);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Closing alone leaves it held while a child being started has a copy of the file.
        let _ = self.lock.unlock();
    }
}

impl Listener {
    /// Answer from here on, on threads of its own, for as long as the process lives.
    /// `take` says whether a request was taken. `join` is given each editor that joins,
    /// and returns what hears it. Both are called from those threads.
    pub fn serve(
        mut self,
        take: impl Fn(Request) -> bool + Send + Sync + 'static,
        join: impl Fn(Who, Editor) -> Hearer + Send + Sync + 'static,
    ) -> io::Result<Leaving> {
        let leaving = Leaving {
            bound: Arc::clone(&self.bound),
            spots: self.spots.clone(),
        };
        let join = Arc::new(join);
        let places = Places::default();
        let user = self.user;
        answering::serve(
            move || self.next_caller(),
            move |stream| match answer(&stream, user, &take)? {
                Some((who, lines)) => keep(stream, lines, who, &join, &places),
                None => Ok(()),
            },
        )?;
        Ok(leaving)
    }

    /// A caller, or `None` when there is none for now.
    fn next_caller(&mut self) -> Option<UnixStream> {
        let mut waited = libc::pollfd {
            fd: self.socket.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid `pollfd`, and its number.
        if unsafe { libc::poll(&mut waited, 1, SOCKET_LOOK_MILLIS) } == 0 {
            if let Some(why) = self.keep_the_socket() {
                log::warn!("cannot listen for the sessions again: {why}");
            }
            return None;
        }
        let caller = self.socket.accept();
        if caller.is_err() {
            // Out of descriptors, say: do not spin on it.
            std::thread::sleep(PATIENCE);
        }
        caller.ok().map(|(stream, _)| stream)
    }

    /// Bind the socket again if it was cleaned away with its folder, or somewhere else if
    /// not there. The first failure is returned, to be said once until it works again.
    fn keep_the_socket(&mut self) -> Option<io::Error> {
        let mut bound = held(&self.bound);
        let ours = |folder| support::privatedir::check_private_dir(folder).is_ok();
        if bound.ended {
            return None;
        }
        if bound.path.exists() && bound.path.parent().is_some_and(ours) {
            // A move that failed, or anybody else, may have left the record naming
            // another place.
            let named = std::fs::read(&self.lock_path);
            if named.is_ok_and(|named| named != bound.path.as_os_str().as_bytes()) {
                // Tried again at the next look.
                match record(&self.lock, &bound.path) {
                    Ok(()) => self.unkept = false,
                    Err(e) if !std::mem::replace(&mut self.unkept, true) => {
                        log::warn!("cannot say again where the session manager listens: {e}");
                    }
                    Err(_) => {}
                }
            }
            return None;
        }
        let again = match bind_in(&bound.path) {
            Ok(socket) => Ok((socket, bound.path.clone())),
            Err(_) => self.spots.bind_spare().and_then(|(socket, path)| {
                record(&self.lock, &path).inspect_err(|_| self.spots.remove_spare(&path))?;
                Ok((socket, path))
            }),
        };
        match again {
            Ok((socket, path)) => {
                if path != bound.path {
                    log::warn!("listening at {} from here on", path.display());
                    self.spots.remove_spare(&bound.path);
                }
                self.socket = socket;
                bound.path = path;
                self.unkept = false;
                None
            }
            Err(e) => (!std::mem::replace(&mut self.unkept, true)).then_some(e),
        }
    }
}

/// Answer a caller's first line. An editor that joins is returned, with what it has said
/// since.
fn answer(
    mut stream: &UnixStream,
    user: libc::uid_t,
    take: &dyn Fn(Request) -> bool,
) -> io::Result<Option<(Who, Lines)>> {
    same_user(stream, user)?;
    limited(stream.set_read_timeout(Some(PATIENCE)))?;
    limited(stream.set_write_timeout(Some(PATIENCE)))?;
    // For the whole line, or one that comes a byte at a time keeps its place for good.
    let deadline = Instant::now() + PATIENCE;
    let mut lines = Lines::default();
    let line = loop {
        if let Some(line) = lines.next() {
            break line.ok();
        }
        if Instant::now() >= deadline || !wait_to_read(stream, Some(deadline)) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut read = [0; MAX_MESSAGE_BYTES];
        match stream.read(&mut read)? {
            0 => break None,
            count => lines.push(&read[..count]),
        }
    };
    match line.as_deref().and_then(Opening::parse) {
        Some(Opening::Request(request)) if take(request) => stream.write_all(TAKEN.as_bytes())?,
        Some(Opening::Join(who)) => return Ok(Some((who, lines))),
        _ => {}
    }
    Ok(None)
}

/// Keep an editor's connection, on a thread of its own.
fn keep(
    stream: UnixStream,
    mut lines: Lines,
    who: Who,
    join: &Arc<impl Fn(Who, Editor) -> Hearer + Send + Sync + 'static>,
    places: &Places,
) -> io::Result<()> {
    let Some(place) = places.take() else {
        log::warn!("too many editors are connected");
        return Ok(());
    };
    stream.set_nonblocking(true)?;
    let join = Arc::clone(join);
    std::thread::Builder::new()
        .name("editor".into())
        .stack_size(EDITOR_STACK)
        .spawn(move || {
            let _place = place;
            let stream = Arc::new(stream);
            // Ahead of `join`, so that nothing is told before the editor knows it is in.
            if let Err(e) = send_now(&stream, TAKEN) {
                log::debug!("an editor left as it joined: {e}");
                return;
            }
            let mut hear = join(who, Editor(Peer(Arc::clone(&stream))));
            loop {
                while let Some(line) = lines.next() {
                    let said = line.ok().as_deref().and_then(Say::parse);
                    hear(said.map_or(FromEditor::Refused, FromEditor::Said));
                }
                // An editor may be silent for as long as it likes. Waited for here rather
                // than in the read: macOS can fail to wake a blocked one (GEP-118).
                wait_to_read(&stream, None);
                if !read_into(&stream, &mut lines) {
                    break;
                }
            }
            hear(FromEditor::Gone);
        })
        .map(drop)
}

/// The Manager's end of one editor's connection.
#[derive(Debug)]
pub(crate) struct Peer(Arc<UnixStream>);

impl Peer {
    pub(crate) fn send(&self, line: &str) -> io::Result<()> {
        send_now(&self.0, line)
    }

    /// Linux and macOS have no editor that runs as administrator.
    pub(crate) fn is_elevated(&self) -> bool {
        false
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        // The reading thread holds the socket too; this ends its wait.
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// An editor's end: the socket, and the source that reads it.
#[derive(Debug)]
pub(crate) struct Link {
    stream: Arc<UnixStream>,
    source: glib::Source,
}

impl Link {
    fn watch(stream: Arc<UnixStream>, mut hear: impl FnMut(FromManager) + Send + 'static) -> Self {
        let watched = Arc::clone(&stream);
        let mut lines = Lines::default();
        let mut joined = false;
        let source = glib::unix_fd_source_new(
            stream.as_raw_fd(),
            glib::IOCondition::IN | glib::IOCondition::HUP | glib::IOCondition::ERR,
            Some("session-manager"),
            // Below drawing and input, whatever is sent.
            glib::Priority::DEFAULT_IDLE,
            move |_, _| {
                let open = read_into(&watched, &mut lines);
                while let Some(line) = lines.next() {
                    hear(match line.ok() {
                        Some(line) if !joined && line == TAKEN => {
                            joined = true;
                            FromManager::Joined
                        }
                        line => line
                            .as_deref()
                            .and_then(Tell::parse)
                            .map_or(FromManager::Refused, FromManager::Told),
                    });
                }
                if open {
                    return glib::ControlFlow::Continue;
                }
                hear(FromManager::Gone);
                glib::ControlFlow::Break
            },
        );
        source.attach(Some(&glib::MainContext::ref_thread_default()));
        Self { stream, source }
    }

    pub(crate) fn send(&self, line: &str) -> io::Result<()> {
        send_now(&self.stream, line)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.source.destroy();
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// Write `line` whole, or end the connection: a peer that has stopped reading is never
/// waited for. `stream` is non-blocking: macOS heeds `MSG_DONTWAIT` only when it receives,
/// and a send waits for room all the same (GEP-121).
fn send_now(stream: &UnixStream, line: &str) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const FLAGS: libc::c_int = libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL;
    // Elsewhere a Rust program's ignoring of SIGPIPE, from its start, stands in.
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const FLAGS: libc::c_int = libc::MSG_DONTWAIT;
    // SAFETY: the descriptor is the stream's, and the bytes are `line`'s, of that length.
    let sent = unsafe { libc::send(stream.as_raw_fd(), line.as_ptr().cast(), line.len(), FLAGS) };
    let why = match usize::try_from(sent) {
        Ok(sent) if sent == line.len() => return Ok(()),
        // Part of a line is in: nothing may follow it.
        Ok(_) => io::ErrorKind::WouldBlock.into(),
        Err(_) => io::Error::last_os_error(),
    };
    let _ = stream.shutdown(Shutdown::Both);
    Err(why)
}

/// Return once there is something to read, or the connection is over: true. False when
/// `deadline` passes first.
fn wait_to_read(stream: &UnixStream, deadline: Option<Instant>) -> bool {
    let limit = deadline.map_or(-1, |deadline| {
        let left = deadline.saturating_duration_since(Instant::now());
        // Rounded up, or the last part of a millisecond is spent asking.
        (left + Duration::from_micros(999)).as_millis() as libc::c_int
    });
    let mut waited = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid `pollfd`, and its number. A failure is found by the read.
    unsafe { libc::poll(&mut waited, 1, limit) != 0 }
}

/// Add what is there to `lines`, without waiting. False once the connection is over.
fn read_into(stream: &UnixStream, lines: &mut Lines) -> bool {
    let mut read = [0u8; READ_BYTES];
    // SAFETY: the descriptor is the stream's, and `read` is valid for its length.
    let count = unsafe {
        libc::recv(
            stream.as_raw_fd(),
            read.as_mut_ptr().cast(),
            read.len(),
            libc::MSG_DONTWAIT,
        )
    };
    match usize::try_from(count) {
        Ok(0) => false,
        Ok(count) => {
            lines.push(&read[..count]);
            true
        }
        Err(_) => matches!(
            io::Error::last_os_error().kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
        ),
    }
}

/// What came of limiting how long a read or write may wait. macOS refuses with `EINVAL`
/// once the peer has hung up, though what it said is still there to be read: an asker that
/// gave up on a Manager that was frozen is to be heard all the same. Nothing waits for a
/// peer that is gone, so that is no failure.
fn limited(set: io::Result<()>) -> io::Result<()> {
    set.or_else(|e| match e.kind() {
        io::ErrorKind::InvalidInput => Ok(()),
        _ => Err(e),
    })
}

fn own_user() -> libc::uid_t {
    // SAFETY: takes nothing and cannot fail.
    unsafe { libc::getuid() }
}

/// Refuse a peer that does not run as `user`.
fn same_user(stream: &UnixStream, user: libc::uid_t) -> io::Result<()> {
    if peer_uid(stream)? == user {
        Ok(())
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn peer_uid(stream: &UnixStream) -> io::Result<libc::uid_t> {
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `peer` and `size` are valid for the write, and `size` is `peer`'s.
    let got = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            std::ptr::addr_of_mut!(peer).cast(),
            &mut size,
        )
    };
    if got == 0 {
        Ok(peer.uid)
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn peer_uid(stream: &UnixStream) -> io::Result<libc::uid_t> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: both are valid for the write.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } == 0 {
        Ok(uid)
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
#[path = "unix_lasting_tests.rs"]
mod lasting_tests;

#[cfg(test)]
#[path = "unix_tests.rs"]
mod tests;

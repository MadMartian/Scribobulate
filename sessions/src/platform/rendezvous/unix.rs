//! The Manager's lock and socket. The lock, in the state folder whose sessions it watches,
//! elects one Manager for that folder; the socket is how a launch reaches it, in a folder
//! only its owner can enter, and each side checks that the other runs as the same user. No
//! session bus is needed. The lock is not beside the socket: the runtime folder a launch
//! names may differ, and may be cleaned under a running Manager.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::messages::{Request, MAX_MESSAGE_BYTES, TAKEN};
use crate::platform::answering;

/// How long one read or write of a connection may take before it is dropped.
const PATIENCE: Duration = Duration::from_millis(500);

/// The longest socket path both Linux (108 bytes) and macOS (104) take whole. macOS gives
/// every user a temporary folder of 49 bytes, and the folder in it names the user by
/// number, so the files' own names are kept short (`the_socket_fits_in_a_macos_folder`).
const MAX_SOCKET_PATH: usize = 100;

fn socket_name(tag: &str) -> String {
    format!("manager-{tag}.sock")
}

/// The lock's file, in the state folder.
const LOCK_FILE: &str = "manager.lock";

/// How often the Manager looks whether its socket is still there. A newcomer that finds
/// it gone goes on asking for longer than this.
const SOCKET_LOOK_MILLIS: libc::c_int = 1000;

/// The two files one Manager is found by.
#[derive(Debug)]
pub struct Address {
    lock: PathBuf,
    socket: PathBuf,
}

impl Address {
    pub(crate) fn new(app_state: &Path, tag: &str) -> Option<Self> {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .or_else(|| std::env::var_os("TMPDIR"))
            .map(PathBuf::from)
            .filter(|base| base.is_absolute())
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let dir = support::privatedir::rendezvous_dir(&base);
        if !support::privatedir::ensure_private_dir(&dir) {
            return None;
        }
        let socket = dir.join(socket_name(tag));
        if socket.as_os_str().len() >= MAX_SOCKET_PATH {
            log::warn!("{} is too long for a socket", socket.display());
            return None;
        }
        Some(Self {
            lock: app_state.join(LOCK_FILE),
            socket,
        })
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
        let socket = bind(&self.socket)?;
        if let Err(e) = record(&lock, &self.socket) {
            // Left empty, a launch goes by its own address, which is mostly this one.
            let _ = lock.set_len(0);
            log::warn!("cannot say where the session manager listens: {e}");
        }
        Ok(Some(Listener {
            socket,
            path: self.socket.clone(),
            unkept: false,
            _lock: lock,
        }))
    }

    /// Where the elected one listens, which is not where this process would have if it
    /// was given another runtime folder.
    fn elected_socket(&self) -> PathBuf {
        match std::fs::read(&self.lock) {
            Ok(path) if !path.is_empty() => PathBuf::from(OsString::from_vec(path)),
            _ => self.socket.clone(),
        }
    }

    pub(crate) fn send(&self, line: &str) -> io::Result<()> {
        let socket = self.elected_socket();
        // What was recorded may name a folder that is no longer ours.
        if let Some(folder) = socket.parent() {
            support::privatedir::check_private_dir(folder)?;
        }
        let mut stream = connect_without_waiting(&socket)?;
        same_user(&stream)?;
        limited(stream.set_read_timeout(Some(PATIENCE)))?;
        limited(stream.set_write_timeout(Some(PATIENCE)))?;
        stream.write_all(line.as_bytes())?;
        let mut reply = String::new();
        stream.take(MAX_MESSAGE_BYTES).read_to_string(&mut reply)?;
        if reply == TAKEN {
            Ok(())
        } else {
            Err(io::ErrorKind::UnexpectedEof.into())
        }
    }
}

/// Bind the socket at `path`. The caller holds the lock, so no Manager owns the path:
/// what is there was left by one that was killed.
fn bind(path: &Path) -> io::Result<UnixListener> {
    let _ = std::fs::remove_file(path);
    let socket = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(socket)
}

/// Write where the elected Manager listens into its lock's file.
fn record(mut lock: &File, socket: &Path) -> io::Result<()> {
    lock.set_len(0)?;
    lock.write_all(socket.as_os_str().as_bytes())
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
    path: PathBuf,
    /// Set while the socket cannot be bound again, which has then been said.
    unkept: bool,
    /// Held for as long as this is.
    _lock: File,
}

impl Listener {
    /// Answer from here on, on threads of its own, for as long as the process lives.
    /// `take` says whether a message was taken; it is called from those threads.
    pub fn serve(
        mut self,
        take: impl Fn(Request) -> bool + Send + Sync + 'static,
    ) -> io::Result<()> {
        answering::serve(
            move || self.next_caller(),
            move |stream| answer(stream, &take),
        )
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
                log::warn!("cannot listen at {} again: {why}", self.path.display());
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

    /// Bind the socket again if it was cleaned away with its folder. The first failure
    /// is returned, to be said once until it works again.
    fn keep_the_socket(&mut self) -> Option<io::Error> {
        let folder = self.path.parent()?;
        // Without the folder's own folder, as after a logout, there is nowhere to bind.
        if self.path.exists() || !folder.parent().is_some_and(Path::is_dir) {
            return None;
        }
        match support::privatedir::make_private_dir(folder).and_then(|()| bind(&self.path)) {
            Ok(socket) => {
                self.socket = socket;
                self.unkept = false;
                None
            }
            Err(e) => (!std::mem::replace(&mut self.unkept, true)).then_some(e),
        }
    }
}

fn answer(mut stream: UnixStream, take: &dyn Fn(Request) -> bool) -> io::Result<()> {
    same_user(&stream)?;
    limited(stream.set_read_timeout(Some(PATIENCE)))?;
    limited(stream.set_write_timeout(Some(PATIENCE)))?;
    let mut line = String::new();
    BufReader::new((&stream).take(MAX_MESSAGE_BYTES)).read_line(&mut line)?;
    if Request::parse(&line).is_some_and(take) {
        stream.write_all(TAKEN.as_bytes())?;
    }
    Ok(())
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

/// Refuse a peer that does not run as this user.
fn same_user(stream: &UnixStream) -> io::Result<()> {
    // SAFETY: takes nothing and cannot fail.
    let ours = unsafe { libc::getuid() };
    if peer_uid(stream)? == ours {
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
mod tests {
    use super::*;

    use std::os::unix::fs::DirBuilderExt;
    use std::sync::mpsc;

    use crate::platform::answering::MAX_CONNECTIONS;

    fn private(folder: &Path) {
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(folder)
            .unwrap();
    }

    fn reachable_by_all(folder: &Path, by_all: bool) {
        let mode = if by_all { 0o755 } else { 0o700 };
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// An address whose lock and socket are in `folder`.
    fn address_in(folder: &Path, socket: &str) -> Address {
        Address {
            lock: folder.join(LOCK_FILE),
            socket: folder.join(socket),
        }
    }

    /// Mutation: the folder's own folder not looked for.
    #[test]
    fn a_socket_whose_runtime_folder_is_gone_is_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let (runtime, state) = (root.path().join("run"), root.path().join("state"));
        private(&runtime);
        private(&state);
        private(&runtime.join("ours"));
        let address = Address {
            lock: state.join(LOCK_FILE),
            socket: runtime.join("ours").join("s"),
        };
        let mut listener = address.elect().unwrap().unwrap();
        std::fs::remove_dir_all(&runtime).unwrap();
        assert!(listener.keep_the_socket().is_none());
        assert!(!listener.unkept, "nothing was tried");
        assert!(!runtime.exists());
    }

    /// Mutations: the socket bound in a folder that is not private; a failure said every
    /// time, or never again once it has worked.
    #[test]
    fn a_socket_is_bound_again_only_in_a_private_folder_and_a_failure_said_once() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("ours");
        private(&folder);
        let address = address_in(&folder, "s");
        let mut listener = address.elect().unwrap().unwrap();
        for _ in 0..2 {
            std::fs::remove_file(&address.socket).unwrap();
            reachable_by_all(&folder, true);
            assert!(listener.keep_the_socket().is_some());
            assert!(listener.keep_the_socket().is_none(), "said twice");
            assert!(!address.socket.exists());
            reachable_by_all(&folder, false);
            assert!(listener.keep_the_socket().is_none());
            assert!(address.socket.exists());
        }
    }

    /// Mutation: the record not emptied before it is written.
    #[test]
    fn a_shorter_address_after_a_longer_one_is_recorded_whole() {
        let folder = tempfile::tempdir().unwrap();
        for socket in ["a-much-longer-socket-name", "s"] {
            let address = address_in(folder.path(), socket);
            let _elected = address.elect().unwrap().unwrap();
            assert_eq!(address.elected_socket(), address.socket);
        }
    }

    /// Mutation: the recorded path connected to without a look at its folder.
    #[test]
    fn a_recorded_path_in_a_folder_that_is_not_ours_is_not_connected_to() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("theirs");
        private(&folder);
        let address = address_in(&folder, "s");
        let listener = UnixListener::bind(&address.socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        reachable_by_all(&folder, true);
        let error = address.send(Request::Look.line()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    /// Mutation: a connect that waits for room in the listener's queue.
    #[test]
    fn a_listener_with_a_full_queue_is_not_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        reachable_by_all(folder.path(), false);
        let address = address_in(folder.path(), "s");
        let listener = UnixListener::bind(&address.socket).unwrap();
        // SAFETY: shortens the queue of a socket that is listening.
        assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 0) }, 0);
        let (done, gave_up) = mpsc::channel();
        std::thread::spawn(move || {
            let _queued: Vec<_> = (0..4)
                .map_while(|_| connect_without_waiting(&address.socket).ok())
                .collect();
            done.send(address.send(Request::Look.line()).is_err())
        });
        assert_eq!(gave_up.recv_timeout(Duration::from_secs(10)), Ok(true));
        drop(listener);
    }

    /// Callers that connect and say nothing hold their places for a moment and not for
    /// good. Mutation: a connection's read without a limit.
    #[test]
    fn callers_that_say_nothing_do_not_keep_the_others_out() {
        let folder = tempfile::tempdir().unwrap();
        reachable_by_all(folder.path(), false);
        let address = address_in(folder.path(), "manager.sock");
        let listener = address.elect().unwrap().unwrap();
        listener.serve(|_| true).unwrap();
        let _held: Vec<UnixStream> = (0..MAX_CONNECTIONS)
            .map(|_| UnixStream::connect(&address.socket).unwrap())
            .collect();
        let started = std::time::Instant::now();
        while address.send(Request::Look.line()).is_err() {
            assert!(started.elapsed() < Duration::from_secs(10), "kept out");
        }
    }

    /// The longest user number there is, in the folder macOS gives every user. Too long a
    /// path means no Manager at all, and nothing said about it but a line in the log.
    #[test]
    fn the_socket_fits_in_a_macos_folder() {
        let path = format!(
            "/var/folders/11/{}/T/scribobulate-{}/{}",
            "w".repeat(30),
            u32::MAX,
            super::socket_name("tagtagta")
        );
        assert!(path.len() < MAX_SOCKET_PATH, "{} bytes: {path}", path.len());
    }
}

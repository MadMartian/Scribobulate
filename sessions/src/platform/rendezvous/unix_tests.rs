//! Tests of the Manager's lock and socket: who is elected, and where it is met.

use super::*;

use std::os::unix::fs::DirBuilderExt;
use std::sync::mpsc;

use crate::platform::answering::MAX_CONNECTIONS;

fn nobody_joins(_: Who, _: Editor) -> Hearer {
    Box::new(|_| {})
}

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

/// An address whose lock and socket are in `folder`, where a spare folder is made
/// too.
fn address_in(folder: &Path, socket: &str) -> Address {
    reachable_by_all(folder, false);
    Address {
        lock: folder.join(LOCK_FILE),
        spots: Spots {
            usual: folder.join(socket),
            spare_parent: folder.to_owned(),
        },
        user: own_user(),
    }
}

/// A folder for a listener that is served: it makes that folder again when it is
/// gone, so it is put one below what the test throws away.
fn deeper(folder: &tempfile::TempDir) -> PathBuf {
    let inner = folder.path().join("i");
    private(&inner);
    inner
}

/// A runtime folder and a state folder apart, with somewhere to make a spare.
fn apart(root: &Path) -> Address {
    for folder in ["run", "state", "t"] {
        private(&root.join(folder));
    }
    let mut address = Address::under(&root.join("run"), &root.join("state"), "tag");
    address.spots.spare_parent = root.join("t");
    address
}

/// Elect, serve, and ask it: where it listens, and what ends it.
fn serving(address: &Address) -> (PathBuf, Leaving) {
    let listener = address.elect().unwrap().unwrap();
    let path = held(&listener.bound).path.clone();
    let leaving = listener.serve(|_| true, nobody_joins).unwrap();
    address.send(Request::Look.line()).unwrap();
    (path, leaving)
}

fn is_spare(address: &Address, socket: &Path) -> bool {
    socket.parent().and_then(Path::parent) == Some(&address.spots.spare_parent)
}

fn usual_folder(address: &Address) -> &Path {
    address.spots.usual.parent().unwrap()
}

/// Mutations: a record that cannot be written said at every look, or not at all.
#[test]
fn a_record_that_cannot_be_written_is_said_once() {
    let capture = support::testlog::capture();
    let root = tempfile::tempdir().unwrap();
    let address = apart(root.path());
    let mut listener = address.elect().unwrap().unwrap();
    std::fs::write(&listener.lock_path, "elsewhere").unwrap();
    // Opened to be read: nothing can be written through it.
    listener.lock = File::open(&listener.lock_path).unwrap();
    for _ in 0..3 {
        assert!(listener.keep_the_socket().is_none());
    }
    let records = capture.records();
    let said = records
        .iter()
        .filter(|r| r.message.contains("cannot say again"));
    assert_eq!(said.count(), 1);
}

/// The usual folder made by somebody else, as far as one user can stage it.
/// Mutations: no folder but the usual one; the spare one not recorded.
#[test]
fn a_folder_that_is_not_ours_alone_is_passed_over() {
    let root = tempfile::tempdir().unwrap();
    let address = apart(root.path());
    private(usual_folder(&address));
    reachable_by_all(usual_folder(&address), true);
    let (path, _leaving) = serving(&address);
    assert!(is_spare(&address, &path), "{path:?}");
    assert_eq!(address.elected_socket(), path);
    let mode = std::fs::metadata(path.parent().unwrap()).unwrap();
    assert_eq!(mode.permissions().mode() & 0o777, 0o700);
    assert!(!address.spots.usual.exists());
}

/// Mutation: a path too long for a socket ends the election.
#[test]
fn a_path_too_long_for_a_socket_is_passed_over() {
    let root = tempfile::tempdir().unwrap();
    let mut address = apart(root.path());
    let long = root.path().join("x".repeat(MAX_SOCKET_PATH));
    address.spots.usual = long.join("s");
    let (path, _leaving) = serving(&address);
    assert!(is_spare(&address, &path), "{path:?}");
    assert!(!long.exists(), "made for nothing");
}

/// Mutation: a socket that cannot be bound ends the election.
#[test]
fn a_folder_that_cannot_be_written_in_is_passed_over() {
    if own_user() == 0 {
        support::testsymlink::skipped("TDD 33.18", "root writes anywhere");
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let address = apart(root.path());
    private(usual_folder(&address));
    let sealed = std::fs::Permissions::from_mode(0o500);
    std::fs::set_permissions(usual_folder(&address), sealed).unwrap();
    let (path, _leaving) = serving(&address);
    assert!(is_spare(&address, &path), "{path:?}");
}

/// Mutations: a killed Manager's folder left; an ended one's left, or made again.
#[test]
fn a_spare_folder_goes_with_its_manager_or_with_the_next() {
    let root = tempfile::tempdir().unwrap();
    let address = apart(root.path());
    private(usual_folder(&address));
    reachable_by_all(usual_folder(&address), true);
    // Dropped before it serves: as one that is killed leaves it.
    let killed = address.elect().unwrap().unwrap();
    let left = held(&killed.bound).path.clone();
    drop(killed);
    assert!(left.exists());
    let (path, leaving) = serving(&address);
    assert_ne!(path, left);
    assert!(!left.parent().unwrap().exists(), "the killed one's");
    drop(leaving);
    assert!(!path.parent().unwrap().exists(), "the ended one's");
    // Longer than it takes to look for a socket that is gone.
    std::thread::sleep(Duration::from_millis(SOCKET_LOOK_MILLIS as u64 * 2));
    assert_eq!(std::fs::read_dir(root.path().join("t")).unwrap().count(), 0);
}

/// Mutations: whatever the record names removed, without one of the checks.
#[test]
fn a_recorded_folder_that_is_not_one_we_made_is_left_alone() {
    let root = tempfile::tempdir().unwrap();
    let address = apart(root.path());
    let parent = root.path().join("t");
    let name = socket_name("tag");
    private(&parent.join("scrib-mgr-nested"));
    let cases = [
        // Others can enter it.
        (parent.join("scrib-mgr-openAB"), name.as_str()),
        // Not named as one.
        (parent.join("somebody-elses"), name.as_str()),
        // Not directly in the spare parent.
        (parent.join("scrib-mgr-nested/scrib-mgr-deepAB"), &name),
        // Not six letters or digits, as the system chooses them.
        (parent.join("scrib-mgr-longerAB"), &name),
        (parent.join("scrib-mgr-ab-_cd"), &name),
        // Another address's socket.
        (parent.join("scrib-mgr-otherA"), "manager-other.sock"),
    ];
    for (index, (folder, socket)) in cases.iter().enumerate() {
        private(folder);
        reachable_by_all(folder, index == 0);
        let socket = folder.join(socket);
        std::fs::write(&socket, "").unwrap();
        std::fs::write(&address.lock, socket.as_os_str().as_bytes()).unwrap();
        drop(address.elect().unwrap().unwrap());
        assert!(socket.exists(), "{socket:?}");
    }
}

/// A lock opened for reading stands for a record that cannot be written. Mutation:
/// the failure passed over wherever the socket is.
#[test]
fn a_spare_place_that_cannot_be_recorded_is_no_place() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(LOCK_FILE);
    std::fs::write(&path, "").unwrap();
    let lock = File::open(&path).unwrap();
    let (usual, spare) = (Path::new("/u/s"), Path::new("/t/s"));
    assert!(record_first(&lock, usual, usual).is_ok());
    assert!(record_first(&lock, spare, usual).is_err());
}

/// A move that failed for want of room may have left the record wrong. Mutation: the
/// record written only when the socket is bound.
#[test]
fn a_record_that_no_longer_names_the_socket_is_written_again() {
    let root = tempfile::tempdir().unwrap();
    let address = apart(root.path());
    private(usual_folder(&address));
    reachable_by_all(usual_folder(&address), true);
    let mut listener = address.elect().unwrap().unwrap();
    let path = address.elected_socket();
    assert!(is_spare(&address, &path), "{path:?}");
    for wrong in [
        "",
        "/a/longer/path/than/the/one/it/listens/at/by/a/good/way",
    ] {
        std::fs::write(&address.lock, wrong).unwrap();
        assert!(listener.keep_the_socket().is_none());
        assert_eq!(address.elected_socket(), path, "{wrong:?}");
    }
}

/// Mutations: a runtime folder that is gone ends the listening, or is made again; the
/// new place not recorded.
#[test]
fn a_socket_whose_runtime_folder_is_gone_moves_to_a_spare_one() {
    let root = tempfile::tempdir().unwrap();
    let address = apart(root.path());
    let mut listener = address.elect().unwrap().unwrap();
    std::fs::remove_dir_all(root.path().join("run")).unwrap();
    assert!(listener.keep_the_socket().is_none());
    assert!(!root.path().join("run").exists());
    let path = address.elected_socket();
    assert!(is_spare(&address, &path), "{path:?}");
    assert!(path.exists());
    // Cleaned away there, it is bound where it was.
    std::fs::remove_file(&path).unwrap();
    assert!(listener.keep_the_socket().is_none());
    assert_eq!(address.elected_socket(), path);
    assert!(path.exists());
    // And where that is taken too, in another.
    reachable_by_all(path.parent().unwrap(), true);
    assert!(listener.keep_the_socket().is_none());
    assert_ne!(address.elected_socket(), path);
    assert!(address.elected_socket().exists());
}

/// Mutation: the folder moved away from left behind.
#[test]
fn a_spare_folder_that_can_no_longer_be_used_goes_as_the_socket_moves_on() {
    if own_user() == 0 {
        support::testsymlink::skipped("TDD 33.18", "root writes anywhere");
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let address = apart(root.path());
    private(usual_folder(&address));
    reachable_by_all(usual_folder(&address), true);
    let mut listener = address.elect().unwrap().unwrap();
    let path = address.elected_socket();
    std::fs::remove_file(&path).unwrap();
    let sealed = std::fs::Permissions::from_mode(0o500);
    std::fs::set_permissions(path.parent().unwrap(), sealed).unwrap();
    assert!(listener.keep_the_socket().is_none());
    assert!(address.elected_socket().exists() && address.elected_socket() != path);
    assert!(!path.parent().unwrap().exists());
}

/// A lock opened for reading stands for a record that cannot be written. Mutations: the
/// socket moved all the same, where no launch would look; the folder made for it left.
#[test]
fn a_move_that_cannot_be_recorded_is_not_made() {
    let root = tempfile::tempdir().unwrap();
    let address = apart(root.path());
    let mut listener = address.elect().unwrap().unwrap();
    let writable = std::mem::replace(&mut listener.lock, File::open(&address.lock).unwrap());
    std::fs::remove_dir_all(root.path().join("run")).unwrap();
    assert!(listener.keep_the_socket().is_some());
    let spares = || std::fs::read_dir(root.path().join("t")).unwrap().count();
    assert_eq!(spares(), 0);
    assert_eq!(address.elected_socket(), address.spots.usual);
    listener.lock = writable;
    assert!(listener.keep_the_socket().is_none());
    assert_eq!(spares(), 1);
    assert!(is_spare(&address, &address.elected_socket()));
}

/// Mutation: the folder made for a socket that cannot be bound in it left.
#[test]
fn a_spare_folder_nothing_can_be_bound_in_is_removed() {
    let root = tempfile::tempdir().unwrap();
    let mut address = apart(root.path());
    address.spots.usual = root.path().join("s".repeat(MAX_SOCKET_PATH));
    assert!(address.elect().is_err());
    assert_eq!(std::fs::read_dir(root.path().join("t")).unwrap().count(), 0);
}

/// Mutations: the socket left in a folder that is not private; a failure said every
/// time, or never again once it has worked.
#[test]
fn a_socket_with_nowhere_to_go_is_said_once() {
    let root = tempfile::tempdir().unwrap();
    let mut address = apart(root.path());
    address.spots.spare_parent = root.path().join("missing");
    let mut listener = address.elect().unwrap().unwrap();
    for _ in 0..2 {
        std::fs::remove_file(&address.spots.usual).unwrap();
        reachable_by_all(usual_folder(&address), true);
        assert!(listener.keep_the_socket().is_some());
        assert!(listener.keep_the_socket().is_none(), "said twice");
        assert!(!address.spots.usual.exists());
        reachable_by_all(usual_folder(&address), false);
        assert!(listener.keep_the_socket().is_none());
        assert!(address.spots.usual.exists());
    }
}

/// Mutation: each read given the time anew.
#[test]
fn a_line_that_comes_a_byte_at_a_time_is_not_waited_for() {
    let folder = tempfile::tempdir().unwrap();
    let address = address_in(&deeper(&folder), "s");
    let listener = address.elect().unwrap().unwrap();
    let _leaving = listener.serve(|_| true, nobody_joins).unwrap();
    let mut caller = UnixStream::connect(&address.spots.usual).unwrap();
    caller
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut drips = caller.try_clone().unwrap();
    let started = Instant::now();
    let dripping = std::thread::spawn(move || {
        while started.elapsed() < PATIENCE * 8 && drips.write_all(b"x").is_ok() {
            std::thread::sleep(PATIENCE / 3);
        }
    });
    let _ = caller.read(&mut [0; 1]);
    assert!(started.elapsed() < PATIENCE * 4, "{:?}", started.elapsed());
    dripping.join().unwrap();
}

/// Mutation: the record not emptied before it is written.
#[test]
fn a_shorter_address_after_a_longer_one_is_recorded_whole() {
    let folder = tempfile::tempdir().unwrap();
    for socket in ["a-much-longer-socket-name", "s"] {
        let address = address_in(folder.path(), socket);
        let _elected = address.elect().unwrap().unwrap();
        assert_eq!(address.elected_socket(), address.spots.usual);
    }
}

/// A copy of the lock's descriptor is what a child another thread is starting holds.
/// Mutation: the lock left to the closing of the file.
#[test]
fn a_dropped_listener_lets_the_lock_go_though_the_file_is_still_open() {
    let folder = tempfile::tempdir().unwrap();
    let address = address_in(folder.path(), "s");
    let listener = address.elect().unwrap().unwrap();
    let _held = listener.lock.try_clone().unwrap();
    assert!(address.elect().unwrap().is_none(), "the control");
    drop(listener);
    assert!(address.elect().unwrap().is_some());
}

/// No second account is to be had, so another user is required of the peer instead.
/// Mutation: the caller's side connects to anyone.
#[test]
fn a_manager_run_by_another_user_is_told_nothing() {
    let folder = tempfile::tempdir().unwrap();
    reachable_by_all(folder.path(), false);
    let mut address = address_in(folder.path(), "s");
    let listener = UnixListener::bind(&address.spots.usual).unwrap();
    address.user = own_user().wrapping_add(1);
    let error = address.send(Request::Look.line()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    let (mut caller, _) = listener.accept().unwrap();
    assert_eq!(caller.read(&mut [0; 1]).unwrap(), 0, "something was said");
}

/// Mutation: the Manager's side answers anyone.
#[test]
fn a_caller_run_by_another_user_is_not_answered() {
    for (other, answered) in [(0, true), (1, false)] {
        let folder = tempfile::tempdir().unwrap();
        let mut address = address_in(&deeper(&folder), "s");
        address.user = own_user().wrapping_add(other);
        let listener = address.elect().unwrap().unwrap();
        let (taken, took) = mpsc::channel();
        let taken = std::sync::Mutex::new(taken);
        let _leaving = listener
            .serve(
                move |_| taken.lock().unwrap().send(()).is_ok(),
                nobody_joins,
            )
            .unwrap();
        let mut caller = UnixStream::connect(&address.spots.usual).unwrap();
        caller
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        // The other side may have closed already.
        let _ = caller.write_all(Request::Look.line().as_bytes());
        let mut reply = Vec::new();
        let _ = caller.read_to_end(&mut reply);
        assert_eq!(reply == TAKEN.as_bytes(), answered);
        assert_eq!(took.try_recv().is_ok(), answered);
    }
}

/// Mutation: the recorded path connected to without a look at its folder.
#[test]
fn a_recorded_path_in_a_folder_that_is_not_ours_is_not_connected_to() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("theirs");
    private(&folder);
    let address = address_in(&folder, "s");
    let listener = UnixListener::bind(&address.spots.usual).unwrap();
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
    let listener = UnixListener::bind(&address.spots.usual).unwrap();
    // SAFETY: shortens the queue of a socket that is listening.
    assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 0) }, 0);
    let (done, gave_up) = mpsc::channel();
    std::thread::spawn(move || {
        let _queued: Vec<_> = (0..4)
            .map_while(|_| connect_without_waiting(&address.spots.usual).ok())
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
    let address = address_in(&deeper(&folder), "manager.sock");
    let listener = address.elect().unwrap().unwrap();
    let _leaving = listener.serve(|_| true, nobody_joins).unwrap();
    let _held: Vec<UnixStream> = (0..MAX_CONNECTIONS)
        .map(|_| UnixStream::connect(&address.spots.usual).unwrap())
        .collect();
    let started = std::time::Instant::now();
    while address.send(Request::Look.line()).is_err() {
        assert!(started.elapsed() < Duration::from_secs(10), "kept out");
    }
}

/// The longest user number there is, in the folder macOS gives every user: the usual
/// place is to be used there, and a spare one has to fit.
#[test]
fn the_socket_fits_in_a_macos_folder() {
    let path = format!(
        "/var/folders/11/{}/T/scribobulate-{}/{}",
        "w".repeat(30),
        u32::MAX,
        super::socket_name("tagtagta")
    );
    assert!(path.len() < MAX_SOCKET_PATH, "{} bytes: {path}", path.len());
    let spare = format!(
        "{SPARE_PARENT}/{SPARE_PREFIX}{}/{}",
        "w".repeat(SPARE_CHOSEN),
        super::socket_name("tagtagta")
    );
    assert!(spare.len() < MAX_SOCKET_PATH, "{spare}");
}

//! The connections that last: editors joining a Manager that listens.

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::sync::mpsc::{self, Receiver};
use std::sync::Mutex;
use std::time::Instant;

use super::*;
use crate::messages::Version;
use crate::platform::answering::{MAX_CONNECTIONS, MAX_EDITORS};

const WAIT: Duration = Duration::from_secs(10);

/// What the Manager's side hears: who joined, with its end, then its lines.
enum Heard {
    Joined(Who, Editor),
    From(FromEditor),
}

struct Rig {
    _leaving: Leaving,
    _folder: tempfile::TempDir,
    address: Address,
    heard: Receiver<Heard>,
}

fn rig() -> Rig {
    let folder = tempfile::tempdir().unwrap();
    // The socket a folder deeper: a listener binds it again when its folder is gone, but
    // not when that folder's own folder is.
    let inner = folder.path().join("i");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&inner)
        .unwrap();
    let address = Address {
        lock: inner.join(LOCK_FILE),
        spots: Spots {
            usual: inner.join("s"),
            spare_parent: inner.clone(),
        },
        user: own_user(),
    };
    let (sender, heard) = mpsc::channel();
    let sender = Mutex::new(sender);
    let listener = address.elect().unwrap().unwrap();
    let leaving = listener
        .serve(
            |_| true,
            move |who, editor| {
                let sender = sender.lock().unwrap().clone();
                let _ = sender.send(Heard::Joined(who, editor));
                Box::new(move |from| drop(sender.send(Heard::From(from))))
            },
        )
        .unwrap();
    Rig {
        _leaving: leaving,
        _folder: folder,
        address,
        heard,
    }
}

impl Rig {
    /// A caller that has joined by hand, and the Manager's end of it.
    fn joined(&self) -> (UnixStream, Editor) {
        let mut stream = UnixStream::connect(&self.address.spots.usual).unwrap();
        stream
            .write_all(Say::Join(Who::Everyday).line().as_bytes())
            .unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let mut reply = [0; TAKEN.len()];
        stream.read_exact(&mut reply).unwrap();
        assert_eq!(reply, TAKEN.as_bytes());
        (stream, self.editor())
    }

    fn editor(&self) -> Editor {
        match self.heard.recv_timeout(WAIT).unwrap() {
            Heard::Joined(_, editor) => editor,
            Heard::From(from) => panic!("{from:?} before the join"),
        }
    }

    fn next(&self) -> FromEditor {
        match self.heard.recv_timeout(WAIT).unwrap() {
            Heard::From(from) => from,
            Heard::Joined(who, _) => panic!("{who:?} joined"),
        }
    }

    fn answers_look(&self) {
        self.address.send(Request::Look.line()).unwrap();
    }
}

/// Mutations: a read time limit left on a kept connection; what followed the join in the
/// same read thrown away; the end of a connection not said.
#[test]
fn a_silent_editor_is_kept_and_heard_until_it_goes() {
    let rig = rig();
    let mut stream = UnixStream::connect(&rig.address.spots.usual).unwrap();
    let both = format!("{}{}", Say::Join(Who::Separate).line(), Say::Front.line());
    stream.write_all(both.as_bytes()).unwrap();
    let _editor = rig.editor();
    assert_eq!(rig.next(), FromEditor::Said(Say::Front));
    std::thread::sleep(PATIENCE * 3);
    assert!(rig.heard.try_recv().is_err(), "silence ends nothing");
    stream.write_all(Say::Check.line().as_bytes()).unwrap();
    assert_eq!(rig.next(), FromEditor::Said(Say::Check));
    drop(stream);
    assert_eq!(rig.next(), FromEditor::Gone);
}

/// Mutations: a refused line that ends the connection, or is passed on as said.
#[test]
fn garbage_and_an_over_long_line_are_dropped_and_the_next_line_is_heard() {
    let rig = rig();
    let (mut stream, _editor) = rig.joined();
    stream.write_all(b"rm -rf /\n\xff\xfe\n").unwrap();
    stream.write_all(&[b'x'; 100_000]).unwrap();
    stream.write_all(b"\n").unwrap();
    stream.write_all(Say::Front.line().as_bytes()).unwrap();
    for _ in 0..3 {
        assert_eq!(rig.next(), FromEditor::Refused);
    }
    assert_eq!(rig.next(), FromEditor::Said(Say::Front));
}

/// Mutations: a write that waits; a connection kept after a part of a line.
#[test]
fn an_editor_that_stops_reading_is_given_up_and_never_waited_for() {
    let rig = rig();
    let (_stream, editor) = rig.joined();
    let (done, gave_up) = mpsc::channel();
    std::thread::spawn(move || {
        let tell = Tell::GoOn;
        while editor.tell(&tell).is_ok() {}
        let refused = editor.tell(&tell).is_err();
        // Handed back, so that nothing but the failed write can have ended it.
        let _ = done.send((refused, editor));
    });
    let (refused, _editor) = gave_up.recv_timeout(WAIT).expect("a write waited");
    assert!(refused);
    assert_eq!(rig.next(), FromEditor::Gone);
}

/// Mutation: the Manager's end dropped without the connection ending.
#[test]
fn an_editor_let_go_by_the_manager_sees_the_connection_end() {
    let rig = rig();
    let (mut stream, editor) = rig.joined();
    drop(editor);
    assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
}

/// Mutation: an editor that keeps the place of a caller, so that no `look` is answered
/// once they are all taken.
#[test]
fn editors_do_not_take_the_places_of_those_who_ask() {
    let rig = rig();
    let held: Vec<_> = (0..MAX_CONNECTIONS + 4).map(|_| rig.joined()).collect();
    let started = Instant::now();
    while rig.address.send(Request::Look.line()).is_err() {
        assert!(started.elapsed() < WAIT, "kept out");
    }
    rig.answers_look();
    drop(held);
}

/// A main context of the test's own, so that no other test's pump holds it.
fn on_a_main_loop(body: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| body(&context))
        .expect("the context is this test's");
}

/// Turn `context` until `heard` has something.
fn pumped<T>(context: &glib::MainContext, heard: &Receiver<T>) -> T {
    let started = Instant::now();
    loop {
        context.iteration(false);
        if let Ok(heard) = heard.try_recv() {
            return heard;
        }
        assert!(started.elapsed() < WAIT, "nothing arrived");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Mutations: the Manager's `ok` read as a message; a line not understood passed on; the
/// end of the connection not said.
#[test]
fn an_editor_hears_the_manager_on_its_main_loop_until_it_goes() {
    let rig = rig();
    on_a_main_loop(|context| {
        let (hear, heard) = mpsc::channel();
        let link = rig
            .address
            .join(&Say::Join(Who::Everyday).line(), move |from| {
                drop(hear.send(from))
            })
            .unwrap();
        let editor = rig.editor();
        assert_eq!(pumped(context, &heard), FromManager::Joined);
        let tell = Tell::Notice(crate::messages::Notice::Available(Version {
            major: 1,
            minor: 2,
            patch: 3,
        }));
        editor.tell(&tell).unwrap();
        assert_eq!(pumped(context, &heard), FromManager::Told(tell));
        send_now(&editor.0 .0, "surprise\n").unwrap();
        assert_eq!(pumped(context, &heard), FromManager::Refused);
        link.send(&Say::Front.line()).unwrap();
        assert_eq!(rig.next(), FromEditor::Said(Say::Front));
        drop(editor);
        assert_eq!(pumped(context, &heard), FromManager::Gone);
    });
}

/// Mutation: an editor's connection left open when its end is dropped.
#[test]
fn an_editor_that_drops_its_end_is_gone_for_the_manager() {
    let rig = rig();
    on_a_main_loop(|_| {
        let link = rig
            .address
            .join(&Say::Join(Who::Everyday).line(), |_| {})
            .unwrap();
        let _editor = rig.editor();
        drop(link);
        assert_eq!(rig.next(), FromEditor::Gone);
    });
}

/// A Manager that is frozen: it listens and never answers. Mutation: a join that waits.
#[test]
fn a_manager_that_takes_nothing_holds_no_editor_up() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let address = Address {
        lock: folder.path().join(LOCK_FILE),
        spots: Spots {
            usual: folder.path().join("s"),
            spare_parent: folder.path().to_owned(),
        },
        user: own_user(),
    };
    let _listening = UnixListener::bind(&address.spots.usual).unwrap();
    on_a_main_loop(|_| {
        let (done, returned) = mpsc::channel();
        // Not scoped: a scope would wait for the very thread that hangs.
        std::thread::spawn(move || {
            let link = address
                .join(&Say::Join(Who::Everyday).line(), |_| {})
                .unwrap();
            while link.send(&Say::Front.line()).is_ok() {}
            let _ = done.send(());
        });
        assert!(returned.recv_timeout(WAIT).is_ok());
    });
}

/// Mutation: a socket beside what is thrown away with the rig, where the listener makes its
/// folder again.
#[test]
fn a_rig_leaves_nothing_behind() {
    let rig = rig();
    let folder = rig._folder.path().to_owned();
    drop(rig);
    // Longer than the listener takes to look for its socket.
    std::thread::sleep(Duration::from_millis(
        u64::from(SOCKET_LOOK_MILLIS.unsigned_abs()) * 2,
    ));
    assert!(!folder.exists());
}

/// Mutations: a place not taken; one never given back.
#[test]
fn a_full_house_turns_an_editor_away_until_one_leaves() {
    let rig = rig();
    let mut held: Vec<_> = (0..MAX_EDITORS).map(|_| rig.joined()).collect();
    let joins = || {
        let mut stream = UnixStream::connect(&rig.address.spots.usual).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        stream
            .write_all(Say::Join(Who::Everyday).line().as_bytes())
            .unwrap();
        stream.read(&mut [0; TAKEN.len()]).unwrap_or(0) == TAKEN.len()
    };
    assert!(!joins(), "one too many was let in");
    held.pop();
    assert_eq!(rig.next(), FromEditor::Gone);
    let started = Instant::now();
    while !joins() {
        assert!(started.elapsed() < WAIT, "the place was not given back");
    }
}

/// The Manager takes an editor for gone when its connection ends, which a program the editor
/// started would hold open. Mutation: the descriptor handed on to what is started.
#[test]
fn a_connection_is_not_handed_to_the_programs_an_editor_starts() {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("s");
    let _listener = UnixListener::bind(&socket).unwrap();
    let stream = connect_without_waiting(&socket).unwrap();
    // SAFETY: takes plain numbers; the descriptor is open.
    let flags = unsafe { libc::fcntl(stream.as_raw_fd(), libc::F_GETFD) };
    assert_ne!(flags & libc::FD_CLOEXEC, 0);
}

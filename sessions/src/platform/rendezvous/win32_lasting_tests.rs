//! The connections that last: editors joining a Manager that listens. The same as
//! `unix_lasting_tests.rs`, and what waiting for a pipe adds.

use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver};
use std::sync::Mutex;

use super::tests::{listening, scratch, Scratch};
use super::*;
use crate::messages::{Notice, Version, MAX_MESSAGE_BYTES};
use crate::platform::answering::{MAX_CONNECTIONS, MAX_EDITORS};

const WAIT: Duration = Duration::from_secs(10);

/// What the Manager's side hears: who joined, with its end, then its lines.
enum Heard {
    Joined(Who, Editor),
    From(FromEditor),
}

struct Rig {
    address: Scratch,
    heard: Receiver<Heard>,
}

fn address(what: &str) -> Scratch {
    scratch(&format!("lasting-{what}"))
}

fn rig(what: &str) -> Rig {
    let address = address(what);
    let (sender, heard) = mpsc::channel();
    let sender = Mutex::new(sender);
    let listener = address.elect().unwrap().unwrap();
    listener
        .serve(
            |_| true,
            move |who, editor| {
                let sender = sender.lock().unwrap().clone();
                let _ = sender.send(Heard::Joined(who, editor));
                Box::new(move |from| drop(sender.send(Heard::From(from))))
            },
        )
        .unwrap();
    Rig { address, heard }
}

/// Try again while every instance of the pipe is taken for the moment.
fn once_free<T>(mut connect: impl FnMut() -> io::Result<T>) -> T {
    let started = Instant::now();
    loop {
        match connect() {
            Ok(connected) => return connected,
            Err(e) => {
                let busy = e.raw_os_error() == Some(ERROR_PIPE_BUSY)
                    || e.kind() == io::ErrorKind::TimedOut;
                assert!(busy, "{e}");
                assert!(started.elapsed() < WAIT, "kept out");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

/// What `read` gives of a caller's end, whose reads have no limit of their own.
fn read<T: Send + 'static>(
    mut stream: File,
    read: impl FnOnce(&mut File) -> io::Result<T> + Send + 'static,
) -> (File, T) {
    let (done, arrived) = mpsc::channel();
    std::thread::spawn(move || {
        let what = read(&mut stream);
        let _ = done.send((stream, what));
    });
    let (stream, what) = arrived.recv_timeout(WAIT).expect("a read waited");
    (stream, what.unwrap())
}

impl Rig {
    /// A caller by hand, whose reads and writes wait.
    fn caller(&self) -> File {
        let name = self.address.recorded().unwrap();
        once_free(|| File::options().read(true).write(true).open(&name))
    }

    /// A caller that has joined by hand, and the Manager's end of it.
    fn joined(&self) -> (File, Editor) {
        let mut stream = self.caller();
        stream
            .write_all(Say::Join(Who::Everyday).line().as_bytes())
            .unwrap();
        let editor = self.editor();
        let (stream, reply) = read(stream, |stream| {
            let mut reply = [0; TAKEN.len()];
            stream.read_exact(&mut reply).map(|()| reply)
        });
        assert_eq!(reply, TAKEN.as_bytes());
        (stream, editor)
    }

    fn join(&self, hear: impl FnMut(FromManager) + Send + Clone + 'static) -> Link {
        let line = Say::Join(Who::Everyday).line();
        once_free(|| self.address.join(&line, hear.clone()))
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
}

/// Mutations: a read time limit left on a kept connection; what followed the join in the
/// same read thrown away; a read begun on the thread that answered the join, with which it
/// ends; the end of a connection not said.
#[test]
fn a_silent_editor_is_kept_and_heard_until_it_goes() {
    let rig = rig("silent");
    let mut stream = rig.caller();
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
    let rig = rig("garbage");
    let (mut stream, _editor) = rig.joined();
    // On a thread, since these writes wait for a Manager that reads.
    let says = std::thread::spawn(move || {
        stream.write_all(b"rm -rf /\n\xff\xfe\n").unwrap();
        stream.write_all(&[b'x'; 100_000]).unwrap();
        stream.write_all(b"\n").unwrap();
        stream.write_all(Say::Front.line().as_bytes()).unwrap();
        stream
    });
    for _ in 0..3 {
        assert_eq!(rig.next(), FromEditor::Refused);
    }
    assert_eq!(rig.next(), FromEditor::Said(Say::Front));
    drop(says.join().unwrap());
}

/// Windows says whether an editor is elevated: here it runs as this process does, so the
/// answer is this process's own, whichever that is. One that does not let itself be known is
/// not. Mutations: an editor's pipe opened anonymously; the caller read before its line is;
/// what cannot be read taken for elevated.
#[test]
fn an_editor_is_as_elevated_as_windows_says() {
    let rig = rig("elevated");
    let own = super::caller::testing::this_process_is_elevated();
    let _link = rig.join(|_| {});
    assert_eq!(rig.editor().0.is_elevated(), own);

    let mut anonymous = once_free(|| {
        let name = rig.address.recorded().unwrap();
        File::options()
            .read(true)
            .write(true)
            .security_qos_flags(0)
            .open(&name)
    });
    let line = Say::Join(Who::Everyday).line();
    anonymous.write_all(line.as_bytes()).unwrap();
    let editor = loop {
        // The first one's end may be heard of in between.
        if let Heard::Joined(_, editor) = rig.heard.recv_timeout(WAIT).unwrap() {
            break editor;
        }
    };
    assert!(!editor.0.is_elevated());
}

/// TDD 33.23. The same whether or not this process is elevated. Mutations: an editor's pipe
/// opened anonymously; a caller that Windows does not let be taken on counted as elevated.
#[test]
fn an_editor_lets_itself_be_known_and_what_cannot_be_is_ordinary() {
    let (ours, theirs) = {
        let address = address("known");
        let (name, ours) = listening(&address);
        (ours, open(&name, Instant::now() + WAIT).unwrap())
    };
    theirs.send("x\n").unwrap();
    let mut reader = Reader::new(Arc::new(ours)).unwrap();
    assert!(reader.line(Some(Instant::now() + WAIT)).unwrap().is_some());
    assert!(super::caller::testing::knows_the_caller(
        reader.pipe().as_handle()
    ));
    // No pipe, so nobody calls.
    let file = File::open(std::env::current_exe().unwrap()).unwrap();
    assert!(!super::caller::testing::knows_the_caller(file.as_handle()));
    assert!(!super::caller::is_elevated(file.as_handle()).unwrap());
}

/// Mutation: the caller's rights kept once it is known.
#[test]
fn who_an_editor_is_leaves_this_thread_its_own_rights() {
    let (ours, theirs) = {
        let address = address("reverted");
        let (name, ours) = listening(&address);
        (ours, open(&name, Instant::now() + WAIT).unwrap())
    };
    theirs.send("x\n").unwrap();
    let mut reader = Reader::new(Arc::new(ours)).unwrap();
    assert!(reader.line(Some(Instant::now() + WAIT)).unwrap().is_some());
    super::caller::is_elevated(reader.pipe().as_handle()).unwrap();
    assert!(super::caller::testing::is_itself());
}

/// Mutation: a first line without an end waited for until its caller's time is up.
#[test]
fn one_that_opens_with_an_over_long_line_is_let_go() {
    let rig = rig("opening");
    // More than one try: this process may itself be held up for as long.
    let at_once = (0..5).any(|_| {
        let started = Instant::now();
        let mut stream = rig.caller();
        stream.write_all(&[b'x'; MAX_MESSAGE_BYTES * 2]).unwrap();
        let (_, count) = read(stream, |stream| stream.read(&mut [0; 1]));
        assert_eq!(count, 0, "it was answered");
        started.elapsed() < PATIENCE
    });
    assert!(at_once);
    assert!(rig.heard.try_recv().is_err());
}

/// Mutations: a write that waits; a connection kept after a line there was no room for.
#[test]
fn an_editor_that_stops_reading_is_given_up_and_never_waited_for() {
    let rig = rig("deaf");
    let (stream, editor) = rig.joined();
    let (done, gave_up) = mpsc::channel();
    std::thread::spawn(move || {
        let tell = Tell::GoOn;
        while editor.tell(&tell).is_ok() {}
        // Handed back, so that nothing but the failed write can have ended it.
        let _ = done.send(editor);
    });
    let editor = gave_up.recv_timeout(WAIT).expect("a write waited");
    assert_eq!(rig.next(), FromEditor::Gone);
    // It reads after all: there is room again, and nothing more may follow the lost line.
    let _stream = read(stream, |stream| stream.read(&mut [0; 1024]));
    assert!(editor.tell(&Tell::GoOn).is_err());
}

/// Mutations: the Manager's end dropped without the connection ending, or what was said
/// before lost with it.
#[test]
fn an_editor_let_go_by_the_manager_hears_the_last_word_and_the_end() {
    let rig = rig("let-go");
    let (stream, editor) = rig.joined();
    editor.tell(&Tell::Close).unwrap();
    drop(editor);
    assert_eq!(rig.next(), FromEditor::Gone);
    // As late as an editor busy with something else would.
    std::thread::sleep(Duration::from_millis(200));
    let (_, said) = read(stream, |stream| {
        let mut said = String::new();
        stream.read_to_string(&mut said).map(|_| said)
    });
    assert_eq!(said, Tell::Close.line());
}

/// Mutation: an editor that keeps the place of a caller, so that no `look` is answered
/// once they are all taken.
#[test]
fn editors_do_not_take_the_places_of_those_who_ask() {
    let rig = rig("places");
    let held: Vec<_> = (0..MAX_CONNECTIONS + 4).map(|_| rig.joined()).collect();
    let started = Instant::now();
    while rig.address.send(Request::Look.line()).is_err() {
        assert!(started.elapsed() < WAIT, "kept out");
    }
    rig.address.send(Request::Look.line()).unwrap();
    drop(held);
    for _ in 0..MAX_CONNECTIONS + 4 {
        assert_eq!(rig.next(), FromEditor::Gone);
    }
}

/// One after another, more than there are places. Mutation: `keep` not giving an editor's
/// place back.
#[test]
fn an_editor_that_goes_gives_its_place_back() {
    let rig = rig("given-back");
    for _ in 0..=MAX_EDITORS {
        drop(rig.joined());
        assert_eq!(rig.next(), FromEditor::Gone);
    }
}

/// A Manager that dies while an editor does not run, with a read under way and a line it
/// has not read: that editor still holds its end of the old pipe. That keeps no new one
/// out, so there is a Manager for the other sessions.
#[test]
fn an_editor_that_does_not_run_keeps_no_new_manager_out() {
    let address = address("stopped");
    on_a_main_loop(|_| {
        let old = address.elect().unwrap().unwrap();
        let _link = address
            .join(&Say::Join(Who::Everyday).line(), |_| {})
            .unwrap();
        old.first.send(&Tell::GoOn.line()).unwrap();
        drop(old);
        let new = address.elect().unwrap().expect("nobody else is elected");
        new.serve(|_| true, |_, _| Box::new(|_| {})).unwrap();
        address.send(Request::Look.line()).unwrap();
    });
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
    let rig = rig("hears");
    on_a_main_loop(|context| {
        let (hear, heard) = mpsc::channel();
        let link = rig.join(move |from| drop(hear.send(from)));
        let editor = rig.editor();
        assert_eq!(pumped(context, &heard), FromManager::Joined);
        let tell = Tell::Notice(Notice::Available(Version {
            major: 1,
            minor: 2,
            patch: 3,
        }));
        editor.tell(&tell).unwrap();
        assert_eq!(pumped(context, &heard), FromManager::Told(tell));
        editor.0.send("surprise\n").unwrap();
        assert_eq!(pumped(context, &heard), FromManager::Refused);
        link.send(&Say::Front.line()).unwrap();
        assert_eq!(rig.next(), FromEditor::Said(Say::Front));
        drop(editor);
        assert_eq!(pumped(context, &heard), FromManager::Gone);
        let more = (0..20).any(|_| context.iteration(false));
        assert!(!more, "nothing follows the end");
    });
}

/// The main loop sleeps until the Manager speaks. Mutations: a timer that looks; an event
/// that stays set once a line has been read.
#[test]
fn an_editor_nothing_is_said_to_does_not_wake() {
    const SILENCE: Duration = Duration::from_millis(900);
    let rig = rig("idle");
    on_a_main_loop(|context| {
        let (hear, heard) = mpsc::channel();
        let _link = rig.join(move |from| drop(hear.send(from)));
        let editor = rig.editor();
        assert_eq!(pumped(context, &heard), FromManager::Joined);
        // Ends the wait below when nothing else does; until then it wakes nobody.
        let limit = glib::timeout_source_new(WAIT, None, glib::Priority::DEFAULT, || {
            glib::ControlFlow::Break
        });
        limit.attach(Some(context));
        std::thread::scope(|scope| {
            let speaks = scope.spawn(|| {
                std::thread::sleep(SILENCE);
                editor.tell(&Tell::GoOn).unwrap();
            });
            let started = Instant::now();
            // What a new context was told while it was set up may wake it once.
            let woken = std::iter::from_fn(|| (!context.iteration(true)).then_some(())).count();
            assert!(woken <= 1, "woke {woken} times for nothing");
            // The speaker may have begun its sleep a moment earlier.
            assert!(
                started.elapsed() > SILENCE / 2,
                "woke after {:?}",
                started.elapsed()
            );
            assert_eq!(heard.try_recv(), Ok(FromManager::Told(Tell::GoOn)));
            speaks.join().unwrap();
        });
    });
}

/// Dropping it from what it calls, as an editor that cannot answer does. Mutations: the
/// source freed under the call; the pipe kept open by it.
#[test]
fn an_editor_may_drop_its_end_while_it_is_being_told() {
    let rig = rig("dropped");
    on_a_main_loop(|context| {
        let held: Arc<Mutex<Option<Link>>> = Arc::default();
        let (dropped, heard) = (Arc::clone(&held), Arc::new(Mutex::new(Vec::new())));
        let hears = Arc::clone(&heard);
        let link = rig.join(move |from| {
            drop(dropped.lock().unwrap().take());
            hears.lock().unwrap().push(from);
        });
        *held.lock().unwrap() = Some(link);
        let _editor = rig.editor();
        let started = Instant::now();
        while heard.lock().unwrap().is_empty() {
            context.iteration(false);
            assert!(started.elapsed() < WAIT);
        }
        assert_eq!(
            *heard.lock().unwrap(),
            [FromManager::Joined, FromManager::Gone]
        );
        assert_eq!(rig.next(), FromEditor::Gone);
    });
}

/// Mutation: an editor's connection left open when its end is dropped.
#[test]
fn an_editor_that_drops_its_end_is_gone_for_the_manager() {
    let rig = rig("goes");
    on_a_main_loop(|_| {
        let link = rig.join(|_| {});
        let _editor = rig.editor();
        drop(link);
        assert_eq!(rig.next(), FromEditor::Gone);
    });
}

/// A Manager that is frozen: its pipe is there and nothing answers. Mutation: a join that
/// waits, or a write.
#[test]
fn a_manager_that_takes_nothing_holds_no_editor_up() {
    let address = address("frozen");
    let (_, _listening) = listening(&address);
    let (done, returned) = mpsc::channel();
    std::thread::spawn(move || {
        on_a_main_loop(|_| {
            let link = address
                .join(&Say::Join(Who::Everyday).line(), |_| {})
                .unwrap();
            while link.send(&Say::Front.line()).is_ok() {}
            drop(link);
            // Its one place is taken from here on.
            assert!(address.join("", |_| {}).is_err());
        });
        let _ = done.send(());
    });
    assert!(returned.recv_timeout(WAIT).is_ok());
}

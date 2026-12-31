//! The real Manager, started by stand-in editors through the code the editor calls. The
//! stand-in is this test program, installed beside a link to `scrib-manager`: it takes a
//! session's lock, asks for the Manager, and holds on until its input ends.

#[path = "resident/carriedout.rs"]
mod carriedout;
#[cfg(unix)]
#[path = "resident/unix.rs"]
mod host;
#[cfg(windows)]
#[path = "resident/win32.rs"]
mod host;
#[path = "resident/updates.rs"]
mod updates;
#[path = "resident/window.rs"]
mod window;

#[cfg(unix)]
use std::io::Write;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
#[cfg(windows)]
use std::sync::RwLockWriteGuard;
use std::sync::{PoisonError, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use gio::prelude::*;
use host::{alive, freeze, kill, thaw};
use sessions::lock::SessionLock;
use sessions::manager::PROGRAM;

/// Names the session the stand-in holds; `-` is the everyday one.
const STAND_IN: &str = "SCRIB_TEST_STAND_IN";
const READY: &str = "stand-in is ready";

/// Not a test of anything: what the other tests run as an editor.
#[test]
fn stand_in_editor() {
    let Ok(key) = std::env::var(STAND_IN) else {
        return;
    };
    // An editor that joins, says it has, and after a moment answers about checks.
    if key == "join" {
        let state = sessions::statehome::app_state_directory().unwrap();
        let link = sessions::messages::Address::of(&state)
            .unwrap()
            .join(sessions::messages::Who::Separate, |_| {})
            .unwrap();
        println!("{READY}");
        std::thread::sleep(Duration::from_millis(100));
        link.say(&sessions::messages::Say::Automatic(false))
            .unwrap();
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        return;
    }
    let state = sessions::statehome::app_state_directory().expect("a state folder");
    let (borrowed, key) = match key.strip_prefix("lent:") {
        Some(key) => (true, key),
        None => (false, key.as_str()),
    };
    let folder = match key {
        "-" => state,
        key => state.join("instances").join(key),
    };
    // A separate copy that borrowed the session, holding its lock.
    if borrowed {
        let lent = sessions::lock::open_lent_lock(&folder).unwrap();
        lent.lock().unwrap();
        sessions::manager::start();
        println!("{READY}");
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        return;
    }
    let lock = SessionLock::claim(&folder).unwrap();
    // Asked as the editor asks, once it has started.
    let app = gio::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
    sessions::manager::on_start(&app, sessions::manager::start_when_idle);
    app.register(gio::Cancellable::NONE).unwrap();
    run_the_loop();
    println!("{READY}");
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
    drop(lock);
}

fn run_the_loop() {
    while glib::MainContext::default().iteration(false) {}
}

/// Windows: held for writing by a test whose event reaches the Managers of all the others.
static TOGETHER: RwLock<()> = RwLock::new(());

/// How a test holds [`TOGETHER`], for as long as its rig lives.
enum Turn {
    Shared {
        _held: RwLockReadGuard<'static, ()>,
    },
    #[cfg(windows)]
    Alone {
        _held: RwLockWriteGuard<'static, ()>,
    },
}

/// One installation and one user's folders, thrown away with their Manager.
struct Rig {
    install: tempfile::TempDir,
    home: tempfile::TempDir,
    /// The runtime folder its programs are told of.
    runtime: PathBuf,
    _turn: Turn,
}

/// Put `program` at `there` without writing it: a copy still open for writing in one test
/// cannot be started by another. A hard link, but on macOS a clone, which `copy` makes on
/// one volume: macOS kills a program started by a hard link just made, unannounced and at
/// its start, 3 times in 24,000 (measured; no clone in 48,000).
fn install_program(program: &Path, there: &Path) {
    if cfg!(target_os = "macos") {
        std::fs::copy(program, there).map(drop).unwrap();
    } else {
        std::fs::hard_link(program, there).unwrap();
    }
}

/// A stand-in that runs: its process, and what keeps it alive.
struct Editor {
    child: Child,
    input: Option<ChildStdin>,
    #[cfg_attr(unix, allow(dead_code))] // Held open; the Windows tests read it to its end.
    output: BufReader<ChildStdout>,
}

impl Editor {
    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// End it as quitting does.
    fn quit(mut self) {
        drop(self.input.take());
        assert!(self.child.wait().unwrap().success());
    }

    /// Reap one that a signal ended.
    #[cfg(unix)]
    fn gone(mut self) {
        let mut ended = None;
        wait_for("the signal to end it", || {
            ended = self.child.try_wait().unwrap();
            ended.is_some()
        });
        assert!(!ended.unwrap().success());
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Rig {
    fn new() -> Self {
        Self::with(Turn::Shared {
            _held: TOGETHER.read().unwrap_or_else(PoisonError::into_inner),
        })
    }

    #[cfg(windows)]
    fn alone() -> Self {
        Self::with(Turn::Alone {
            _held: TOGETHER.write().unwrap_or_else(PoisonError::into_inner),
        })
    }

    fn with(turn: Turn) -> Self {
        // Under `target/`, on the programs' own volume, as `install_program` needs.
        let install = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        install_program(
            Path::new(env!("CARGO_BIN_EXE_scrib-manager")),
            &install.path().join(PROGRAM),
        );
        install_program(
            &std::env::current_exe().unwrap(),
            &install.path().join(host::EDITOR),
        );
        // Not in macOS's own temporary folder, whose path leaves no room for a socket's.
        let home = if cfg!(target_os = "macos") {
            tempfile::tempdir_in("/tmp").unwrap()
        } else {
            tempfile::tempdir().unwrap()
        };
        let runtime = home.path().join("run");
        host::create_private(&runtime);
        Self {
            install,
            home,
            runtime,
            _turn: turn,
        }
    }

    fn state(&self) -> PathBuf {
        self.home.path().join("state").join("scribobulate")
    }

    fn in_this_home(&self, command: &mut Command) {
        command
            .env("XDG_STATE_HOME", self.home.path().join("state"))
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .current_dir(self.home.path());
    }

    fn stand_in(&self, key: &str) -> Command {
        let mut command = Command::new(self.install.path().join(host::EDITOR));
        self.in_this_home(&mut command);
        command
            .args(["--exact", "stand_in_editor", "--nocapture"])
            .env(STAND_IN, key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        command
    }

    fn open(&self, key: &str) -> Editor {
        ready(self.stand_in(key).spawn().unwrap())
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.state().join("session-manager.log")).unwrap_or_default()
    }

    /// The process numbers of every Manager there has been.
    fn managers(&self) -> Vec<u32> {
        self.log()
            .lines()
            .filter_map(|line| line.strip_prefix("scribobulate session manager "))
            .filter_map(|line| line.split("pid ").nth(1)?.parse().ok())
            .collect()
    }

    fn said(&self, what: &str) -> usize {
        self.log().matches(what).count()
    }

    fn endings(&self) -> usize {
        self.said("ending: no session is open")
    }

    /// The one Manager there is, once it has said it sees `sessions`.
    #[track_caller]
    fn manager_of(&self, sessions: &[&str]) -> u32 {
        wait_for("the sessions to be seen", || {
            sessions
                .iter()
                .all(|session| self.said(&format!("session {session}: open")) > 0)
        });
        *self.managers().last().expect("a Manager")
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let log = self.log();
            let from = log.ceil_char_boundary(log.len().saturating_sub(3000));
            eprintln!("the Manager's log ends:\n{}", &log[from..]);
        }
        for pid in self.managers() {
            // One that is ending is let to end: killed there, it leaves a coverage
            // profile cut short.
            let deadline = Instant::now() + Duration::from_secs(1);
            while alive(pid) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if alive(pid) {
                kill(pid);
            }
        }
        #[cfg(unix)]
        host::wait_for_the_late(self.install.path());
    }
}

fn ready(mut child: Child) -> Editor {
    let input = child.stdin.take();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains(READY) {
        line.clear();
        assert_ne!(output.read_line(&mut line).unwrap(), 0, "it ended early");
    }
    Editor {
        child,
        input,
        output,
    }
}

#[track_caller]
fn wait_for(what: &str, mut held: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !held() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The Manager is still there a moment later, not merely not yet gone.
#[track_caller]
fn stays(manager: u32) {
    std::thread::sleep(Duration::from_millis(400));
    assert!(alive(manager));
}

/// TDD 33.18.
#[test]
fn a_new_manager_finds_the_sessions_a_killed_one_watched() {
    let rig = Rig::new();
    let work = rig.open("work");
    let first = rig.manager_of(&["work"]);
    kill(first);
    wait_for("it to die", || !alive(first));

    let everyday = rig.open("-");
    wait_for("another Manager", || rig.managers().len() == 2);
    wait_for("it to see both", || rig.said("session work: open") == 2);
    let second = rig.manager_of(&["work", "(everyday)"]);
    everyday.quit();
    stays(second);
    work.quit();
    wait_for("the Manager to end", || rig.endings() == 1);
}

/// TDD 33.18.
#[test]
fn a_frozen_manager_costs_an_editor_nothing() {
    let rig = Rig::new();
    let everyday = rig.open("-");
    let manager = rig.manager_of(&["(everyday)"]);
    freeze(manager);

    let started = Instant::now();
    let work = rig.open("work");
    let took = started.elapsed();
    // Long enough for the one it started to give up on the election.
    std::thread::sleep(Duration::from_secs(3));
    thaw(manager);

    // The one it started goes on trying for two seconds: the editor waited for none of it.
    assert!(took < Duration::from_millis(1500), "{took:?}");
    rig.manager_of(&["(everyday)", "work"]);
    assert_eq!(rig.managers(), [manager], "no second Manager beside it");
    everyday.quit();
    work.quit();
    wait_for("the Manager to end", || rig.endings() == 1);
}

/// TDD 33.19.
#[test]
fn editors_starting_at_the_same_moment_make_one_manager_that_sees_them_all() {
    for round in 0..25 {
        let rig = Rig::new();
        let keys: Vec<String> = (0..8).map(|i| format!("s{i}x")).collect();
        let children: Vec<Child> = keys
            .iter()
            .map(|key| rig.stand_in(key).spawn().unwrap())
            .collect();
        let editors: Vec<Editor> = children.into_iter().map(ready).collect();
        let names: Vec<&str> = keys.iter().map(String::as_str).collect();
        rig.manager_of(&names);
        assert_eq!(rig.managers().len(), 1, "round {round}: {}", rig.log());
        editors.into_iter().for_each(Editor::quit);
        // More than one, when a Manager an editor started gets to run only after the first
        // has ended: it finds nothing open, and ends as well.
        wait_for("the Manager to end", || rig.endings() >= 1);
    }
}

/// TDD 33.19.
#[test]
fn a_session_opening_as_the_last_one_closes_gets_a_manager() {
    let rig = Rig::new();
    for round in 0..100_u32 {
        let seen = rig.said("session work: open");
        let mut old = rig.open("-");
        rig.manager_of(&["(everyday)"]);
        // Let the close land at a different moment of the opening each round. A Manager
        // asking just as the old one ends is seldom met this way: on Linux and macOS the
        // retry for that is held by the test of a replaced program.
        let delay = Duration::from_micros(u64::from(round % 20) * 500);
        let input = old.input.take();
        let closing = std::thread::spawn(move || {
            std::thread::sleep(delay);
            drop(input);
        });
        let new = rig.open("work");
        closing.join().unwrap();
        old.child.wait().unwrap();
        wait_for("the new session to be seen", || {
            rig.said("session work: open") > seen
        });
        let manager = *rig.managers().last().unwrap();
        assert!(alive(manager), "round {round}: {}", rig.log());
        new.quit();
        wait_for("the Manager to end", || !alive(manager));
    }
}

/// TDD 33.18.
#[test]
fn a_missing_manager_keeps_no_session_from_opening() {
    let rig = Rig::new();
    std::fs::remove_file(rig.install.path().join(PROGRAM)).unwrap();
    rig.open("-").quit();
    assert!(!rig.state().join("session-manager.log").exists());
}

/// TDD 33.19.
#[test]
fn started_by_hand_with_nothing_open_it_ends() {
    let rig = Rig::new();
    for args in [&[][..], &["--instance", "x"], &["--nonsense"]] {
        let mut command = Command::new(rig.install.path().join(PROGRAM));
        rig.in_this_home(&mut command);
        let mut child = command.args(args).spawn().unwrap();
        wait_for("it to end", || child.try_wait().unwrap().is_some());
    }
    assert_eq!(rig.endings(), 3);
}

/// TDD 33.17.
#[test]
fn a_state_home_it_is_told_of_is_the_one_it_keeps() {
    let rig = Rig::new();
    let mut command = Command::new(rig.install.path().join(PROGRAM));
    rig.in_this_home(&mut command);
    command
        .env_remove("XDG_STATE_HOME")
        .env("HOME", rig.home.path().join("elsewhere"))
        .arg("--state-home")
        .arg(rig.home.path().join("state"));
    assert!(command.status().unwrap().success());
    assert_eq!(rig.endings(), 1, "logged under the home it was told");
}

/// TDD 33.19, 33.18. A session may be held by its owner and by a copy that borrowed it,
/// and it is open until both have let go. Mutations: the borrower's lock not looked at; a
/// line for each lock rather than for the session.
#[test]
fn a_session_is_open_until_the_last_that_holds_it_lets_go() {
    let rig = Rig::new();
    let work = rig.open("work");
    let manager = rig.manager_of(&["work"]);
    let borrower = rig.open("lent:work");
    // Opened after it, so that a look which finds this one has found the loan too.
    let everyday = rig.open("-");
    rig.manager_of(&["(everyday)"]);
    work.quit();
    everyday.quit();
    wait_for("the everyday session to end", || {
        rig.said("session (everyday): ended") == 1
    });
    stays(manager);
    assert_eq!(rig.said("session work: ended"), 0, "{}", rig.log());
    assert_eq!(rig.said("session work: open"), 1, "{}", rig.log());
    borrower.quit();
    wait_for("the Manager to end", || rig.endings() == 1);
    assert_eq!(rig.said("session work: ended"), 1);
}

/// TDD 33.18. More sessions than it answers at once, one after another. Mutation: a caller
/// answered is never given back.
#[test]
fn it_goes_on_answering_however_many_have_asked() {
    let rig = Rig::new();
    let everyday = rig.open("-");
    let manager = rig.manager_of(&["(everyday)"]);
    for round in 0..24 {
        let key = format!("s{round}x");
        let editor = rig.open(&key);
        rig.manager_of(&[&key]);
        editor.quit();
    }
    assert_eq!(rig.managers(), [manager]);
    everyday.quit();
    wait_for("the Manager to end", || rig.endings() == 1);
}

/// TDD 33.19. One Manager for each state folder, though they meet in one runtime folder.
/// Mutation: an address that does not tell the state folders apart.
#[test]
fn two_state_folders_under_one_runtime_folder_have_a_manager_each() {
    let first = Rig::new();
    let mut second = Rig::new();
    second.runtime.clone_from(&first.runtime);
    let one = first.open("-");
    first.manager_of(&["(everyday)"]);
    let two = second.open("-");
    second.manager_of(&["(everyday)"]);
    let work = first.open("work");
    first.manager_of(&["work"]);
    assert_eq!(first.managers().len(), 1, "{}", first.log());
    assert_eq!(second.managers().len(), 1, "{}", second.log());
    assert_eq!(second.said("session work"), 0, "{}", second.log());
    [one, two, work].into_iter().for_each(Editor::quit);
}

/// Mutations: an editor's join, or what it says, never reaching the list; two editors
/// under one number.
#[test]
fn an_editor_that_joins_is_listed_until_it_goes() {
    let rig = Rig::new();
    let work = rig.open("work");
    let _manager = rig.manager_of(&["work"]);
    let (one, two) = (rig.open("join"), rig.open("join"));
    wait_for("both to join", || rig.said("editor joined") == 2);
    wait_for("what it says to be heard", || {
        rig.said("updates: automatic checks off") == 2
    });
    assert_eq!(rig.said("editor gone"), 0);
    // A silent editor is waited for, not asked after without end.
    #[cfg(target_os = "linux")]
    {
        let before = host::processor_time(_manager);
        std::thread::sleep(Duration::from_millis(1000));
        let used = host::processor_time(_manager) - before;
        assert!(used < Duration::from_millis(200), "{used:?}");
    }
    one.quit();
    wait_for("one to go", || rig.said("editor gone") == 1);
    two.quit();
    wait_for("the other to go", || rig.said("editor gone") == 2);
    work.quit();
}

/// What an editor wrote just before the last session closed is still taken. Mutation: end
/// without dealing with what editors have written.
#[cfg(unix)]
#[test]
fn a_manager_first_takes_what_editors_have_written_as_the_last_session_closes() {
    let rig = Rig::new();
    let work = rig.open("work");
    let manager = rig.manager_of(&["work"]);
    let socket = std::fs::read_to_string(rig.state().join("manager.lock")).unwrap();
    let mut editor = std::os::unix::net::UnixStream::connect(socket).unwrap();
    // So many lines ahead of the answer that it is still unread when the session closes.
    let lines = format!(
        "scrib 1 join separate\n{}scrib 1 automatic off\n",
        "junk\n".repeat(700)
    );
    editor.write_all(lines.as_bytes()).unwrap();
    work.quit();
    wait_for("it to end", || !alive(manager));
    let record = std::fs::read_to_string(rig.state().join("updates.toml")).unwrap();
    assert!(record.contains("asked = true"), "{record}");
}

/// The usual end: an editor writes its last lines, and launches ask for a look meanwhile.
/// Mutation: the last lines given up at the first event that is no editor's.
#[cfg(unix)]
#[test]
fn a_launch_that_asks_as_a_manager_ends_costs_no_editor_its_last_words() {
    use std::os::unix::net::UnixStream;
    let rig = Rig::new();
    let work = rig.open("work");
    let manager = rig.manager_of(&["work"]);
    let socket = std::fs::read_to_string(rig.state().join("manager.lock")).unwrap();
    let mut editor = UnixStream::connect(&socket).unwrap();
    let lines = format!(
        "scrib 1 join separate\n{}scrib 1 automatic off\n",
        "junk\n".repeat(20_000)
    );
    let writing = std::thread::spawn(move || {
        let _ = editor.write_all(lines.as_bytes());
        editor
    });
    let asking = std::thread::spawn(move || {
        while let Ok(mut launch) = UnixStream::connect(&socket) {
            let _ = launch.write_all(b"scrib 1 look\n");
            let _ = launch.read_to_end(&mut Vec::new());
        }
    });
    work.quit();
    wait_for("it to end", || !alive(manager));
    asking.join().unwrap();
    drop(writing.join().unwrap());
    let record = std::fs::read_to_string(rig.state().join("updates.toml")).unwrap();
    assert!(record.contains("asked = true"), "{record}");
}

/// TDD 33.18. An editor that joins a Manager on its way out is told nothing, or it would
/// take it for its own and end with it. Mutation: its join dealt with as an editor's last
/// lines are.
#[cfg(unix)]
#[test]
fn an_editor_that_joins_as_a_manager_ends_is_told_nothing() {
    use std::os::unix::net::UnixStream;
    // Until a join has been answered while the last lines are still coming in.
    for _ in 0..20 {
        let rig = Rig::new();
        let work = rig.open("work");
        rig.manager_of(&["work"]);
        let socket = std::fs::read_to_string(rig.state().join("manager.lock")).unwrap();
        let mut talker = UnixStream::connect(&socket).unwrap();
        let lines = format!("scrib 1 join separate\n{}", "junk\n".repeat(100_000));
        let talking = std::thread::spawn(move || {
            let _ = talker.write_all(lines.as_bytes());
        });
        work.quit();
        wait_for("it to be ending", || rig.endings() == 1);
        let mut heard = String::new();
        if let Ok(mut editor) = UnixStream::connect(&socket) {
            let _ = editor.write_all(b"scrib 1 join everyday\n");
            let _ = editor.read_to_string(&mut heard);
        }
        talking.join().unwrap();
        let mut heard = heard.lines();
        if heard.next().is_some() {
            assert_eq!(heard.next(), None, "beyond that it was reached");
            return;
        }
    }
    panic!("no editor ever joined it in time");
}

/// What the packaging checks start it for. Mutation: the switch not looked for, which
/// starts a Manager and says nothing.
#[test]
fn asked_by_a_packaging_check_it_says_that_it_runs_and_touches_nothing() {
    let rig = Rig::new();
    let mut command = Command::new(rig.install.path().join(PROGRAM));
    rig.in_this_home(&mut command);
    let ran = command.arg(updater::STARTUP_PROBE_SWITCH).output().unwrap();
    assert!(ran.status.success());
    let said = String::from_utf8(ran.stdout).unwrap();
    assert_eq!(said.trim_end(), updater::STARTUP_PROBE_MARKER);
    assert!(!rig.state().exists());
}

/// TDD 32.33: the helper is the Manager's own program. Mutation: the mode not looked for,
/// so that every update on macOS starts a second Manager in place of its helper.
#[cfg(target_os = "macos")]
#[test]
fn it_is_the_updates_helper_when_started_as_one() {
    let rig = Rig::new();
    let mut command = Command::new(rig.install.path().join(PROGRAM));
    rig.in_this_home(&mut command);
    // With no socket for its input it is no update's, and says so by its end.
    let ran = command
        .args(["--update-helper", "1", "60"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(10));
    assert!(!rig.state().exists(), "it was a Manager");
}

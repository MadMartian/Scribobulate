//! What the tests of the Manager need of Linux and macOS, and what is true there alone.

use super::*;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;

pub(super) const EDITOR: &str = "editor";

pub(super) fn create_private(folder: &std::path::Path) {
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(folder)
        .unwrap();
}

fn signal(pid: u32, signal: libc::c_int) {
    // SAFETY: takes plain numbers.
    unsafe { libc::kill(pid.cast_signed(), signal) };
}

/// [`signal`] to the whole process group `pid` leads.
fn signal_group(pid: u32, signal: libc::c_int) {
    // SAFETY: takes plain numbers.
    unsafe { libc::kill(-pid.cast_signed(), signal) };
}

pub(super) fn kill(pid: u32) {
    signal(pid, libc::SIGKILL);
}

pub(super) fn freeze(pid: u32) {
    signal(pid, libc::SIGSTOP);
}

pub(super) fn thaw(pid: u32) {
    signal(pid, libc::SIGCONT);
}

/// Whether the process runs. A Manager is no child of the test, so none is left a zombie
/// of it.
pub(super) fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 sends nothing.
    unsafe { libc::kill(pid.cast_signed(), 0) == 0 }
}

/// TDD 33.17.
#[test]
fn the_manager_keeps_nothing_of_the_editor_that_started_it() {
    let rig = Rig::new();
    let (mut read, write) = std::io::pipe().unwrap();
    let mut command = rig.stand_in("work");
    command
        .env("SCRIB_TEST_SECRET", "a token")
        .env("XDG_ACTIVATION_TOKEN", "another");
    let fd = std::os::fd::AsRawFd::as_raw_fd(&write);
    // SAFETY: only `fcntl` runs between the fork and the exec.
    unsafe {
        command.pre_exec(move || {
            libc::fcntl(fd, libc::F_SETFD, 0);
            Ok(())
        });
    }
    let editor = ready(command.spawn().unwrap());
    drop(command);
    let manager = rig.manager_of(&["work"]);
    drop(write);

    #[cfg(target_os = "linux")]
    {
        let proc = PathBuf::from(format!("/proc/{manager}"));
        assert_eq!(
            std::fs::read_link(proc.join("cwd")).unwrap(),
            PathBuf::from("/")
        );
        for fd in ["0", "1", "2"] {
            assert_eq!(
                std::fs::read_link(proc.join("fd").join(fd)).unwrap(),
                PathBuf::from("/dev/null"),
                "descriptor {fd}"
            );
        }
        let environment = std::fs::read_to_string(proc.join("environ")).unwrap();
        assert!(environment.contains("XDG_STATE_HOME="));
        for gone in ["SCRIB_TEST_SECRET", "XDG_ACTIVATION_TOKEN"] {
            assert!(!environment.contains(gone), "{gone}");
        }
        // After the name: state, parent, group, session, terminal.
        let stat = std::fs::read_to_string(proc.join("stat")).unwrap();
        let fields: Vec<i64> = stat
            .rsplit_once(") ")
            .unwrap()
            .1
            .split(' ')
            .skip(1)
            .take(4)
            .map(|field| field.parse().unwrap())
            .collect();
        let [parent, group, session, terminal] = fields[..] else {
            unreachable!()
        };
        assert_ne!(parent, i64::from(editor.pid()), "no child of the editor");
        assert_ne!(group, i64::from(editor.pid()));
        // SAFETY: takes a plain number.
        assert_ne!(session, i64::from(unsafe { libc::getsid(0) }));
        assert_ne!(session, i64::from(manager), "could never take a terminal");
        assert_eq!(terminal, 0);
    }

    // The read ends only when every holder of the other end has let go of it: the editor
    // holds it until it ends, and the Manager, which another session keeps, never did.
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = read.read_to_end(&mut Vec::new());
        let _ = done.send(());
    });
    let other = rig.open("-");
    editor.quit();
    assert!(ended.recv_timeout(Duration::from_secs(10)).is_ok());
    assert!(alive(manager));
    other.quit();
    // More than one, when the Manager the other editor started gets to run only now.
    wait_for("the Manager to end", || rig.endings() >= 1);
    wait_for("its process to go", || !alive(manager));
    assert_eq!(rig.said("session work: ended"), 1);
}

/// TDD 33.19a.
#[test]
fn whatever_ends_the_editor_that_started_it_the_manager_goes_on() {
    type End = fn(u32);
    let ends: [(&str, End); 3] = [
        ("killed", |pid| signal(pid, libc::SIGKILL)),
        ("its process group ended", |pid| {
            signal_group(pid, libc::SIGTERM)
        }),
        ("its terminal closed", |pid| signal_group(pid, libc::SIGHUP)),
    ];
    for (how, end) in ends {
        let rig = Rig::new();
        let mut command = rig.stand_in("work");
        command.process_group(0);
        // Ignored by whoever started the tests, `nohup` say, the hangup would end nothing.
        // SAFETY: only `signal` runs between the fork and the exec.
        unsafe {
            command.pre_exec(|| {
                libc::signal(libc::SIGHUP, libc::SIG_DFL);
                Ok(())
            });
        }
        let first = ready(command.spawn().unwrap());
        let manager = rig.manager_of(&["work"]);
        let other = rig.open("-");
        rig.manager_of(&["work", "(everyday)"]);
        end(first.pid());
        first.gone();
        wait_for("that session to end", || {
            rig.said("session work: ended") == 1
        });
        stays(manager);
        assert_eq!(rig.managers(), [manager], "{how}");
        other.quit();
        wait_for("the Manager to end", || rig.endings() == 1);
    }
}

/// TDD 33.18.
#[test]
fn a_manager_whose_program_was_replaced_makes_way_for_the_installed_one() {
    let rig = Rig::new();
    let work = rig.open("work");
    let old = rig.manager_of(&["work"]);
    // As installers do it: a new file under the old name. Copied by another process, so
    // that no test's fork holds it open for writing.
    let program = rig.install.path().join(PROGRAM);
    std::fs::remove_file(&program).unwrap();
    let copied = Command::new("cp")
        .arg(env!("CARGO_BIN_EXE_scrib-manager"))
        .arg(&program)
        .status()
        .unwrap();
    assert!(copied.success());

    let everyday = rig.open("-");
    wait_for("the old one to end", || !alive(old));
    wait_for("the new one to see both", || {
        rig.said("session work: open") == 2 && rig.said("session (everyday): open") == 1
    });
    assert_eq!(rig.managers().len(), 2, "{}", rig.log());
    assert_eq!(rig.said("ending: this program was replaced"), 1);
    work.quit();
    everyday.quit();
    wait_for("the Manager to end", || rig.endings() == 1);
}

/// TDD 33.19. The runtime folder may be cleaned under a running Manager, which must not
/// gain a second beside it, and must go on being reached. Mutations: the electing lock
/// kept in the runtime folder; a socket that is gone not bound again.
#[test]
fn a_manager_whose_socket_was_cleaned_away_is_still_reached() {
    let rig = Rig::new();
    let work = rig.open("work");
    let manager = rig.manager_of(&["work"]);
    std::fs::remove_dir_all(&rig.runtime).unwrap();
    create_private(&rig.runtime);
    let everyday = rig.open("-");
    rig.manager_of(&["(everyday)"]);
    assert_eq!(rig.managers(), [manager], "{}", rig.log());
    work.quit();
    everyday.quit();
    wait_for("the Manager to end", || !alive(manager));
}

/// TDD 33.19. A launch told of another runtime folder than the Manager was. Mutation: the
/// place the elected one listens at not read from beside the lock.
#[test]
fn a_launch_with_another_runtime_folder_reaches_the_one_manager() {
    let rig = Rig::new();
    let work = rig.open("work");
    let manager = rig.manager_of(&["work"]);
    let other = rig.home.path().join("other-run");
    create_private(&other);
    let everyday = ready(
        rig.stand_in("-")
            .env("XDG_RUNTIME_DIR", &other)
            .spawn()
            .unwrap(),
    );
    wait_for("the one Manager to be asked", || {
        rig.said("session (everyday): open") == 1
    });
    assert_eq!(rig.managers(), [manager], "{}", rig.log());
    work.quit();
    everyday.quit();
    wait_for("the Manager to end", || !alive(manager));
}

/// TDD 33.19. Mutation: the meeting place told from the state folder as it is spelled.
#[test]
fn a_state_folder_reached_by_two_spellings_has_one_manager() {
    let rig = Rig::new();
    let work = rig.open("work");
    let manager = rig.manager_of(&["work"]);
    let other = rig.home.path().join("other");
    std::os::unix::fs::symlink(rig.home.path().join("state"), &other).unwrap();
    let everyday = ready(
        rig.stand_in("-")
            .env("XDG_STATE_HOME", &other)
            .spawn()
            .unwrap(),
    );
    wait_for("the one Manager to be asked", || {
        rig.said("session (everyday): open") == 1
    });
    assert_eq!(rig.managers(), [manager], "{}", rig.log());
    work.quit();
    everyday.quit();
    wait_for("the Manager to end", || !alive(manager));
}

/// TDD 33.18. An upgrade puts another file under the editor's name while it runs.
/// Mutation: the Manager looked for each time it is started.
#[test]
fn an_editor_whose_program_was_replaced_still_starts_the_manager() {
    let rig = Rig::new();
    let mut work = rig.open("work");
    let first = rig.manager_of(&["work"]);
    std::fs::remove_file(rig.install.path().join(EDITOR)).unwrap();
    kill(first);
    wait_for("it to die", || !alive(first));
    work.hand("activate");
    wait_for("another Manager to see it", || {
        rig.said("session work: open") == 2
    });
    work.quit();
    wait_for("the Manager to end", || rig.endings() == 1);
}

/// TDD 33.18. A detached Manager has nowhere but its log to say why it gives up.
/// Mutations: no logger installed; an end that is not recorded.
#[test]
fn a_manager_that_cannot_be_one_says_why_in_its_log() {
    let rig = Rig::new();
    // Too long a path to hold a socket.
    let long = rig.home.path().join("x".repeat(120));
    create_private(&long);
    let mut command = Command::new(rig.install.path().join(PROGRAM));
    rig.in_this_home(&mut command);
    let status = command.env("XDG_RUNTIME_DIR", &long).status().unwrap();
    assert!(!status.success());
    let log = rig.log();
    assert!(log.contains("is too long for a socket"), "{log}");
    assert!(log.contains("ending: there is no private place"), "{log}");
}

/// TDD 33.18. A lock that cannot be read counts as held, and is not tried without pause.
/// Mutations: read as not held; each failed wait reported as an end.
#[test]
fn a_lock_that_cannot_be_read_keeps_the_manager_without_keeping_it_busy() {
    let rig = Rig::new();
    let lock = rig.state().join("instances").join("odd").join("open.lock");
    std::fs::create_dir_all(&lock).unwrap();
    let mut command = Command::new(rig.install.path().join(PROGRAM));
    rig.in_this_home(&mut command);
    let mut manager = command.spawn().unwrap();
    wait_for("it to see the session", || {
        rig.said("session odd: open") == 1
    });
    #[cfg(target_os = "linux")]
    let before = processor_time(manager.id());
    std::thread::sleep(Duration::from_millis(2500));
    assert!(manager.try_wait().unwrap().is_none(), "{}", rig.log());
    // A wait that is not paused takes all of one processor.
    #[cfg(target_os = "linux")]
    {
        let used = processor_time(manager.id()) - before;
        assert!(used < Duration::from_millis(500), "{used:?}");
    }
    assert_eq!(rig.said("session odd"), 1, "{}", rig.log());
    std::fs::remove_dir(&lock).unwrap();
    wait_for("it to end", || manager.try_wait().unwrap().is_some());
    assert_eq!(rig.said("session odd: ended"), 1);
}

/// How long `pid` has run on a processor, its threads together.
#[cfg(target_os = "linux")]
fn processor_time(pid: u32) -> Duration {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    // After the name: the state, ten numbers, then the time in user and system mode.
    let ticks: u64 = stat
        .rsplit_once(") ")
        .unwrap()
        .1
        .split(' ')
        .skip(11)
        .take(2)
        .map(|field| field.parse::<u64>().unwrap())
        .sum();
    // SAFETY: takes a plain number.
    let per_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    Duration::from_millis(ticks * 1000 / per_second.cast_unsigned())
}

/// TDD 33.18. A log that cannot be opened ends no Manager. Mutation: the failure passed on.
#[test]
fn a_manager_that_has_no_log_runs_all_the_same() {
    let rig = Rig::new();
    std::fs::create_dir_all(rig.state().join("session-manager.log")).unwrap();
    let mut command = Command::new(rig.install.path().join(PROGRAM));
    rig.in_this_home(&mut command);
    assert!(command.status().unwrap().success());
}

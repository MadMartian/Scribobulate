//! The built editor starts a Manager, and goes on when that is killed (TDD 33.18, 33.19): the one link the tests of `manager/`, with their stand-in editors, cannot
//! reach. Linux; the other platforms try it by hand (MANUAL-TEST 33.a).
//!
//! Needs a display and a session bus (`scripts/gtk-run.sh`), and `scrib-manager` built
//! beside the editor, as `cargo test` of the whole workspace builds it.
//!
//! `harness = false`: it starts the program and waits, and has nothing for libtest to do.

#[cfg(not(target_os = "linux"))]
fn main() {
    support::testsymlink::skipped("TDD 33.19", "the built editor is started on Linux alone");
}

#[cfg(target_os = "linux")]
fn main() {
    use std::os::unix::fs::DirBuilderExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    /// Ends the editor however the test ends.
    struct Editor(Child);
    impl Drop for Editor {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn wait_for(log: &Path, line: &str) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let said = std::fs::read_to_string(log).unwrap_or_default();
            if said.contains(line) {
                return;
            }
            assert!(Instant::now() < deadline, "never {line:?} in:\n{said}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    let editor = Path::new(env!("CARGO_BIN_EXE_scribobulate"));
    let manager = editor.with_file_name(sessions::manager::PROGRAM);
    assert!(manager.is_file(), "build it: cargo build -p manager");

    let home = tempfile::tempdir().unwrap();
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(home.path().join("run"))
        .unwrap();
    let running = Editor(
        Command::new(editor)
            .args(["--instance", "startcheck"])
            .env("XDG_STATE_HOME", home.path().join("state"))
            .env("XDG_CONFIG_HOME", home.path().join("config"))
            .env("XDG_RUNTIME_DIR", home.path().join("run"))
            .stdin(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let log = home.path().join("state/scribobulate/session-manager.log");
    wait_for(&log, "session startcheck: open");
    drop(running);
    wait_for(&log, "ending: no session is open");
    println!("test the_built_editor_starts_a_manager ... ok");

    // TDD 33.18: an editor goes on without its Manager, and a file opened for its session
    // still reaches it. Mutations: the editor ended; another Manager started.
    let said_by_editor = home.path().join("editor.log");
    let mut command = Command::new(editor);
    command
        .args(["--instance", "endcheck"])
        .env("XDG_STATE_HOME", home.path().join("state"))
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .env("XDG_RUNTIME_DIR", home.path().join("run"))
        .stdin(Stdio::null());
    let said = std::fs::File::create(&said_by_editor).unwrap();
    let mut left = Editor(command.stderr(said).spawn().unwrap());
    wait_for(&log, "session endcheck: open");
    let managers = || {
        let said = std::fs::read_to_string(&log).unwrap();
        said.lines()
            .filter(|line| line.starts_with("scribobulate session manager "))
            .filter_map(|line| line.split("pid ").nth(1))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut killed = String::new();
    let mut known = 0;
    while !std::fs::read_to_string(&said_by_editor)
        .unwrap()
        .contains("updates are off")
    {
        assert!(Instant::now() < deadline, "it never gave its Manager up");
        // The last there is: one killed before it had taken the editor on is followed by
        // another.
        let pids = managers();
        let last = pids.last().unwrap();
        if killed != *last {
            // Time for the editor to have joined it, and heard from it.
            std::thread::sleep(Duration::from_secs(2));
            let status = Command::new("kill").args(["-KILL", last]).status();
            assert!(status.unwrap().success());
            killed = last.clone();
            known = managers().len();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let document = home.path().join("later.md");
    std::fs::write(&document, "text\n").unwrap();
    let status = command
        .arg(&document)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "the launch was not passed on: {status}");
    std::thread::sleep(Duration::from_secs(2));
    assert!(left.0.try_wait().unwrap().is_none(), "it ended");
    assert_eq!(managers().len(), known, "another Manager was started");
    println!("test the_built_editor_goes_on_without_its_manager ... ok");
}

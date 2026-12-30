//! The built editor starts a Manager, which the editor outlives in nothing (TDD 33.19,
//! 33.19a): the one link the tests of `manager/`, with their stand-in editors, cannot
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
}

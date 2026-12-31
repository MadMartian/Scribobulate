//! macOS: when a version that was just installed tells the update's helper that it has started
//! (TDD 32.22), and when what that update left behind may go (TDD 32.28). Only the whole
//! program can show either, since `run()` is where both are said. Needs `scrib-manager` built
//! beside the editor, as `cargo test` of the whole workspace builds it.
#![cfg(target_os = "macos")]

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A copy that shows a window clears what is left in the folder all of them share.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A bundle holding only the program, and the marker its helper would wait for the end of.
struct Bundle {
    program: PathBuf,
    marker: PathBuf,
}

impl Bundle {
    fn new(dir: &Path) -> Self {
        let bundle = dir.join("Scribobulate.app");
        let program = bundle.join("Contents/MacOS/scribobulate");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_scribobulate"), &program).unwrap();
        let bundle = Self {
            marker: marker_for(&bundle),
            program,
        };
        bundle.expect_confirmation();
        bundle
    }

    /// Give it a session manager, where a program outside a bundle of ours looks for one.
    fn with_a_manager(self) -> Self {
        let name = sessions::manager::PROGRAM;
        let built = Path::new(env!("CARGO_BIN_EXE_scribobulate")).with_file_name(name);
        std::fs::copy(built, self.program.with_file_name(name))
            .expect("build it: cargo build -p manager");
        self
    }

    fn expect_confirmation(&self) {
        std::fs::write(&self.marker, "").unwrap();
    }

    fn is_confirmed(&self) -> bool {
        !self.marker.exists()
    }

    fn command(&self, state: &Path) -> Command {
        let mut command = Command::new(&self.program);
        command.env("XDG_STATE_HOME", state).stdin(Stdio::null());
        command
    }
}

impl Drop for Bundle {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.marker);
    }
}

/// Ended however the test ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What a helper leaves that the Mac's restart ended: the previous version, held by nobody.
struct PreviousVersion(PathBuf);

impl PreviousVersion {
    fn new() -> Self {
        let left = private_folder().join(format!("scribobulate-update-{}-0", std::process::id()));
        std::fs::create_dir_all(left.join("bundle/Contents")).unwrap();
        Self(left)
    }
}

impl Drop for PreviousVersion {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn private_folder() -> PathBuf {
    let folder = Command::new("/usr/bin/getconf")
        .arg("DARWIN_USER_TEMP_DIR")
        .output()
        .unwrap();
    PathBuf::from(String::from_utf8(folder.stdout).unwrap().trim())
}

/// Where the application looks for the marker: `platform::mac::update::staging::marker_for`.
fn marker_for(bundle: &Path) -> PathBuf {
    let bundle = std::fs::symlink_metadata(bundle).unwrap();
    private_folder().join(format!(
        "scribobulate-updated-{}-{}",
        bundle.dev(),
        bundle.ino()
    ))
}

/// Started as a service that nothing calls, the application starts up, builds no window, and
/// ends with 0 when GIO's ten seconds are over. `--help` would prove nothing: GLib calls
/// `exit` for it, so `run()` never gets the code back.
/// Mutations: call `confirm_started` in `run()` once `run_with_args` has returned; call
/// `clear_leftovers` there from an idle.
#[test]
fn a_version_without_a_window_is_not_confirmed_and_leaves_the_previous_one() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let previous = PreviousVersion::new();
    let dir = tempfile::tempdir().unwrap();
    let bundle = Bundle::new(dir.path());
    let ran = bundle
        .command(dir.path())
        .arg("--gapplication-service")
        .output()
        .unwrap();
    assert!(ran.status.success(), "precondition: it ends with 0");
    assert!(!bundle.is_confirmed(), "taken for a version that runs");
    assert!(previous.0.exists(), "nothing is left to go back to");
}

/// A version whose session manager does not run has started once that manager is given up,
/// half a minute after its launch, and not before: it may yet end. It then stays open
/// without updates (TDD 32.22, 33.18). The copy that has one says how long a window takes
/// here.
/// Mutations: confirmed as soon as a window is built; never confirmed.
#[test]
fn a_version_whose_manager_does_not_run_is_confirmed_once_it_is_given_up() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let (whole, broken) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let with = Bundle::new(whole.path()).with_a_manager();
    let without = Bundle::new(broken.path());
    let start = |bundle: &Bundle, state: &Path| {
        let name = format!("--instance=Served{}", std::process::id());
        Running(bundle.command(state).arg(name).spawn().unwrap())
    };

    let running = start(&with, whole.path());
    let since = Instant::now();
    while !with.is_confirmed() {
        assert!(
            since.elapsed() < Duration::from_secs(60),
            "the control: a window and a manager confirm it"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let took = since.elapsed();
    drop(running);

    let previous = PreviousVersion::new();
    let mut running = start(&without, broken.path());
    // Past the window, and well inside the half minute.
    std::thread::sleep((took * 3 + Duration::from_secs(3)).min(Duration::from_secs(20)));
    assert!(!without.is_confirmed(), "taken for a version that runs");
    assert!(previous.0.exists(), "nothing is left to go back to");
    let since = Instant::now();
    while !without.is_confirmed() {
        assert!(
            since.elapsed() < Duration::from_secs(90),
            "it would give way to the previous version as its reader quits"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(running.0.try_wait().unwrap().is_none(), "it stays open");
}

/// A launch that a running copy took over says nothing for that copy, which may still be
/// restoring its session and speaks for itself, where both are the same program: the helper
/// watches every process of the installed program, so it goes on watching that one. A copy of
/// another bundle says nothing about this version, so the launch does.
/// Mutations: `launch_was_forwarded` always confirms; it never does.
#[test]
fn a_forwarded_launch_speaks_only_for_a_copy_of_another_bundle() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let previous = PreviousVersion::new();
    let (here, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let bundle = Bundle::new(here.path()).with_a_manager();
    let other = Bundle::new(elsewhere.path());
    let state = here.path();
    let name = format!("--instance=Forwarded{}", std::process::id());

    let _running = Running(bundle.command(state).arg(&name).spawn().unwrap());
    let since = Instant::now();
    while !bundle.is_confirmed() {
        assert!(
            since.elapsed() < Duration::from_secs(60),
            "precondition: its window and its manager confirm it"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    while previous.0.exists() {
        assert!(
            since.elapsed() < Duration::from_secs(60),
            "a version with a window clears what is left"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    bundle.expect_confirmation();
    for launched in [&bundle, &other] {
        let ran = launched.command(state).arg(&name).output().unwrap();
        assert!(ran.status.success(), "precondition: it was handed over");
    }
    assert!(!bundle.is_confirmed(), "spoke for the running copy");
    assert!(other.is_confirmed(), "nobody speaks for this version");
}

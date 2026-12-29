//! [`super::repoint`], in a re-executed test process: the forensic kit is installed once
//! per process and a crash ends it.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Set in the child: `<old folder>|<new folder>|<how it dies>`.
const CHILD: &str = "SUPPORT_REPOINT_CHILD";

fn old_folder() -> Option<PathBuf> {
    let spec = std::env::var(CHILD).ok()?;
    spec.split('|').next().map(PathBuf::from)
}

/// Not a test of its own: what the child does.
#[test]
fn the_child_that_is_repointed() {
    let Ok(spec) = std::env::var(CHILD) else {
        return;
    };
    let mut parts = spec.split('|').skip(1);
    let (new, death) = (
        parts.next().expect("a folder"),
        parts.next().expect("a way"),
    );
    crate::logging::init(crate::logging::Host {
        commit: "test",
        gtk_runtime: || "4".to_owned(),
        gtk_crate: "test",
        state_directory: old_folder,
        contained_elsewhere: || false,
        log_targets: &[],
    });
    log::info!("before the move");
    if death == "abort-moving" {
        die_while_moving(Path::new(new), &old_folder().expect("a folder"));
    }
    let moved = super::repoint(Path::new(new));
    println!("moved: {}", moved.is_ok());
    log::info!("after the move");
    match death {
        "panic" => panic!("on purpose"),
        // SAFETY: ends this process, which is what is under test.
        _ => unsafe { libc::abort() },
    }
}

/// Abort while another thread moves the log and the reports to and fro.
fn die_while_moving(new: &Path, old: &Path) -> ! {
    let (new, old) = (new.to_owned(), old.to_owned());
    let (moving, under_way) = std::sync::mpsc::channel();
    std::thread::spawn(move || loop {
        for folder in [&new, &old] {
            let _ = super::repoint(folder);
        }
        let _ = moving.send(());
    });
    under_way.recv().expect("it moves");
    println!("moved: true");
    std::thread::sleep(std::time::Duration::from_millis(5));
    // SAFETY: ends this process, which is what is under test.
    unsafe { libc::abort() }
}

/// The reports in `folder`.
fn reports(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("crash-"))
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect()
}

fn log_of(folder: &Path) -> String {
    std::fs::read_to_string(folder.join(super::sink::LOG_FILE_NAME)).unwrap_or_default()
}

fn die_after_moving(old: &Path, new: &Path, death: &str) -> bool {
    let out = Command::new(std::env::current_exe().expect("this test binary"))
        .args([
            "--exact",
            "forensics::repoint_tests::the_child_that_is_repointed",
            "--nocapture",
        ])
        .env(
            CHILD,
            format!("{}|{}|{death}", old.display(), new.display()),
        )
        .output()
        .expect("the child runs");
    assert!(!out.status.success(), "the child was to die: {out:?}");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("moved: "), "{out:?}");
    said.contains("moved: true")
}

/// TDD 21.16: after a move the log goes on in the new folder, and a panic and a fatal signal
/// report there. Mutation: a `repoint` that leaves out the sink, the signal path or the
/// panic hook.
#[test]
fn the_log_and_the_reports_follow_the_state_folder() {
    for death in ["panic", "abort"] {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("old"), root.path().join("new"));

        assert!(die_after_moving(&old, &new, death), "{death}");

        assert!(log_of(&old).contains("before the move"), "{death}");
        assert!(!log_of(&old).contains("after the move"), "{death}");
        assert!(log_of(&new).contains("after the move"), "{death}");
        assert!(log_of(&new).contains("=== run start ==="), "{death}");
        assert_eq!(reports(&old), Vec::<String>::new(), "{death}");
        let found = reports(&new);
        assert_eq!(found.len(), 1, "{death}");
        assert!(found[0].contains("before the move"), "breadcrumbs: {death}");
    }
}

/// TDD 21.16: a log that cannot be opened moves nothing.
#[test]
fn a_folder_that_cannot_be_used_leaves_the_log_and_the_reports_where_they_were() {
    for death in ["panic", "abort"] {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("old"), root.path().join("a-file"));
        std::fs::write(&new, b"not a folder").unwrap();

        assert!(!die_after_moving(&old, &new, death), "{death}");

        assert!(log_of(&old).contains("after the move"), "{death}");
        assert!(
            log_of(&old).contains("the log stays where it was"),
            "{death}"
        );
        assert_eq!(reports(&old).len(), 1, "{death}");
    }
}

/// TDD 21.16: a crash while the move is being made is reported whole, in one folder or the
/// other. Run many times, as the instant of the crash is not chosen.
#[test]
fn a_crash_during_a_move_is_reported_once_and_whole() {
    for _ in 0..20 {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("old"), root.path().join("new"));

        assert!(die_after_moving(&old, &new, "abort-moving"));

        let found = [reports(&old), reports(&new)].concat();
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("before the move"), "breadcrumbs");
    }
}

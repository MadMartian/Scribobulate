//! What no crate of the workspace may depend on. The Manager is small because nothing of
//! the editor or GTK is in it, and the two programs share only what the shared crates
//! hold. The compiler cannot say so: adding the dependency would simply build.

use std::process::Command;

/// Every package `package` is built with on this platform, by name. The pipeline asks on each
/// platform: asked here for all of them, cargo wants every crate of the others downloaded.
/// Not `--offline`: on a machine that has built nothing yet, cargo fetches this platform's.
fn built_with(package: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["tree", "--locked", "--package", package])
        .args(["--edges", "normal,build"])
        .args(["--prefix", "none", "--format", "{p}"])
        .output()
        .expect("cargo tree");
    assert!(
        output.status.success(),
        "cargo tree: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_manager_holds_nothing_of_the_editor_or_gtk() {
    let built = built_with("manager");
    assert!(built.iter().any(|name| name == "sessions"), "{built:?}");
    for barred in ["scribobulate", "gtk4", "gdk4", "sourceview5"] {
        assert!(!built.iter().any(|name| name == barred), "{barred}");
    }
}

#[test]
fn the_editor_and_the_shared_crates_hold_nothing_of_the_manager() {
    for package in ["scribobulate", "sessions", "support", "updater", "fetch"] {
        let built = built_with(package);
        assert!(built.iter().any(|name| name == package), "{built:?}");
        assert!(!built.iter().any(|name| name == "manager"), "{package}");
    }
}

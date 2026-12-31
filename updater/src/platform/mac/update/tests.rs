use super::*;
use crate::testing::{host, APP_ID};
use std::path::PathBuf;
use std::time::Instant;

fn read_all(mut installer: LockedInstaller) -> Vec<u8> {
    let mut bytes = Vec::new();
    installer.read_to_end(&mut bytes).unwrap();
    bytes
}

/// TDD 32.13. Mutation: reading the source instead of its copy fails the second half.
#[test]
fn a_locked_installer_keeps_its_content_and_has_no_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.dmg");
    std::fs::write(&path, b"verified").unwrap();
    let locked = lock_installer(&path, &host()).unwrap();
    assert_eq!(locked.file.metadata().unwrap().nlink(), 0, "it has a name");

    // Changed in place, which replacing the file would not test.
    std::fs::write(&path, b"changed!").unwrap();
    assert_eq!(read_all(locked), b"verified");
}

#[test]
fn only_a_plain_file_can_be_locked() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.dmg");
    std::fs::write(&file, b"x").unwrap();
    assert!(lock_installer(&file, &host()).is_ok(), "the control");

    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    assert!(lock_installer(&link, &host()).is_err(), "a link");
    assert!(lock_installer(dir.path(), &host()).is_err(), "a folder");
    assert!(lock_installer(&dir.path().join("none"), &host()).is_err());
}

/// TDD 32.10, once more on the way to the installation itself.
#[test]
fn only_a_later_version_may_replace_the_installed_one() {
    assert!(is_newer("1.10.0", "1.9.9"));
    for (offered, installed) in [
        ("1.4.0", "1.4.0"),
        ("1.3.9", "1.4.0"),
        ("", "1.4.0"),
        ("1.5.0", ""),
        ("2.0.0-rc1", "1.4.0"),
    ] {
        assert!(!is_newer(offered, installed), "{offered} over {installed}");
    }
}

/// The unit suite's own executable is in no bundle, as `cargo run`'s is not.
#[test]
fn a_copy_that_is_no_bundle_cannot_update_itself() {
    assert!(!can_update_itself(&host()));
    assert_eq!(installed_version(), None);
}

fn bundle_in(folder: &Path, identifier: &str) -> PathBuf {
    let bundle = folder.join("Some.app");
    std::fs::create_dir_all(bundle.join("Contents")).unwrap();
    std::fs::write(
        bundle.join("Contents/Info.plist"),
        format!(
            "<plist version=\"1.0\"><dict>\
             <key>CFBundleIdentifier</key><string>{identifier}</string>\
             <key>CFBundleShortVersionString</key><string>1.0.0</string>\
             <key>LSMinimumSystemVersion</key><string>1.0</string></dict></plist>"
        ),
    )
    .unwrap();
    bundle
}

/// TDD 32.11's last case: such a copy gets the link instead.
#[test]
fn a_bundle_this_account_cannot_replace_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let bundle = bundle_in(dir.path(), APP_ID);
    assert_eq!(replaceable(&bundle, APP_ID), Ok(()), "the control");

    let allow = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for path in [dir.path(), &bundle] {
        allow(path, 0o500);
        let refused = replaceable(&bundle, APP_ID);
        allow(path, 0o700);
        assert!(refused.is_err(), "{} was not writable", path.display());
    }
    // Every Mac has these: one on the read-only system volume, one that is root's.
    assert!(replaceable(Path::new("/System/Applications/Calculator.app"), APP_ID).is_err());
    assert!(replaceable(Path::new("/Library"), APP_ID).is_err());

    let link = dir.path().join("Link.app");
    std::os::unix::fs::symlink(&bundle, &link).unwrap();
    assert!(replaceable(&link, APP_ID).is_err(), "a link");
    bundle_in(dir.path(), "com.example.other");
    assert!(replaceable(&bundle, APP_ID).is_err(), "another application");
}

/// A stand-in for the helper: `script`, with the socket as its standard input.
fn helper(script: &str) -> Pending {
    let (ours, theirs) = UnixStream::pair().unwrap();
    ours.set_nonblocking(true).unwrap();
    let child = Command::new("/bin/sh")
        .args(["-c", script])
        .stdin(Stdio::from(OwnedFd::from(theirs)))
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    Pending {
        helper: RefCell::new(Some(Helper {
            child,
            socket: ours,
        })),
        state: Cell::new(State::Waiting),
    }
}

fn wait_for(pending: &Pending, wanted: State) {
    let since = Instant::now();
    while pending.state() != wanted {
        assert!(
            since.elapsed() < Duration::from_secs(20),
            "still {:?}, not {wanted:?}",
            pending.state()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_state_follows_the_helper() {
    let pending = helper("sleep 0.2; printf R >&0; read -r _; exit 15");
    assert_eq!(pending.state(), State::Waiting);
    wait_for(&pending, State::Ready);
    pending
        .helper
        .borrow_mut()
        .as_mut()
        .unwrap()
        .socket
        .write_all(b"\n")
        .unwrap();
    wait_for(&pending, State::Ended(15));
    assert_eq!(pending.state(), State::Ended(15), "and it stays so");
    assert_eq!(pending.proceed(), Err(State::Ended(15)));
}

/// Killed, it has no code of its own.
#[test]
fn a_killed_helper_has_ended() {
    let pending = helper("kill -9 $$");
    wait_for(&pending, State::Ended(Ending::Failed as i32));
}

#[test]
fn nothing_proceeds_before_it_is_ready() {
    let pending = helper("read -r _");
    assert_eq!(pending.proceed(), Err(State::Waiting));
}

/// The helper must not act on a word whose answer never came, so it is ended. Its script
/// would otherwise live on and leave the file behind.
#[test]
fn a_helper_that_does_not_acknowledge_is_ended() {
    let dir = tempfile::tempdir().unwrap();
    let acted = dir.path().join("acted");
    let script = format!(
        "printf R >&0; head -c 1 <&0 >/dev/null; printf X >&0; sleep 1; touch '{}'",
        acted.display()
    );
    let pending = helper(&script);
    wait_for(&pending, State::Ready);
    assert!(matches!(pending.proceed(), Err(State::Ended(_))));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!acted.exists(), "it went on");
}

/// Dropping is what cancelling does: the helper sees its socket close.
#[test]
fn dropping_an_update_calls_it_off() {
    let dir = tempfile::tempdir().unwrap();
    let heard = dir.path().join("heard");
    let pending = helper(&format!("cat <&0 >/dev/null; touch '{}'", heard.display()));
    drop(pending);
    let since = Instant::now();
    while !heard.exists() {
        assert!(since.elapsed() < Duration::from_secs(20), "it never heard");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_helper_that_cannot_be_started_has_ended() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.dmg");
    std::fs::write(&path, b"x").unwrap();
    let locked = lock_installer(&path, &host()).unwrap();
    assert!(locked.spawn(&dir.path().join("none"), None, 1).is_err());
}

/// The check reads the installer to its end, and the helper reads on from wherever that left
/// the file they share.
#[test]
fn a_helper_gets_the_installer_from_its_start() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.dmg");
    std::fs::write(&path, b"verified").unwrap();
    let mut locked = lock_installer(&path, &host()).unwrap();
    let checked = std::io::copy(&mut locked, &mut std::io::sink()).unwrap();
    assert_eq!(checked, 8);

    let script = dir.path().join("helper");
    std::fs::write(&script, "#!/bin/sh\n/bin/cat <&1 >\"$0.read\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let (mut child, _socket) = locked.spawn(&script, None, 1).unwrap();
    assert!(child.wait().unwrap().success());
    let read = std::fs::read(dir.path().join("helper.read")).unwrap();
    assert_eq!(read, b"verified");
}

/// Every code that is not about another update says nothing a reader could act on.
#[test]
fn an_end_is_explained() {
    assert_eq!(
        explain(Ending::AnotherUpdate as i32),
        Failure::AnotherUpdate
    );
    for code in [Ending::Failed as i32, Ending::WillNotRun as i32, 0, 1, -1] {
        assert_eq!(explain(code), Failure::Failed);
    }
}

/// An installer over the limit the application hands in is not opened. Mutation: no
/// comparison with it.
#[test]
fn an_installer_over_the_limit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let limited = Host {
        installer_limit: 4,
        ..host()
    };
    let at = |name: &str, content: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    };
    assert!(
        lock_installer(&at("four", b"1234"), &limited).is_ok(),
        "the control"
    );
    assert!(lock_installer(&at("five", b"12345"), &limited).is_err());
}

/// Mutations: nothing handed over, so that a redirected state folder's sessions come back
/// in another; all of it.
#[test]
fn a_helper_is_told_where_the_sessions_are_and_nothing_else_of_the_environment() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.dmg");
    std::fs::write(&path, b"x").unwrap();
    let script = dir.path().join("helper");
    std::fs::write(&script, "#!/bin/sh\n/usr/bin/env >\"$0.env\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let locked = lock_installer(&path, &host()).unwrap();
    let (mut child, _socket) = locked.spawn(&script, None, 1).unwrap();
    assert!(child.wait().unwrap().success());
    let given = std::fs::read_to_string(dir.path().join("helper.env")).unwrap();
    // The shell adds the last three itself.
    let own = ["PWD", "SHLVL", "_"];
    let mut names: Vec<&str> = given
        .lines()
        .filter_map(|line| line.split_once('=').map(|(name, _)| name))
        .filter(|name| !own.contains(name))
        .collect();
    names.sort_unstable();
    let mut expected: Vec<&str> = KEPT_VARIABLES
        .into_iter()
        .filter(|name| std::env::var_os(name).is_some())
        .collect();
    expected.sort_unstable();
    assert!(
        expected.contains(&STATE_HOME),
        "Cargo sets it for the tests"
    );
    assert_eq!(names, expected);
}

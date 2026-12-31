//! How an editor sees that the Manager runs, and how one of our programs starts another
//! that does not depend on it.
//!
//! An editor that holds its session's lock starts a Manager, found beside itself, and
//! waits for nothing. Where one already runs, the one just started finds itself not
//! elected, asks that one to look at the sessions again, and ends. The editor also keeps a
//! connection to the Manager (`messages`), and goes on without it once it is lost. Neither
//! is waited for, so a frozen Manager holds no editor up.
//!
//! A session the reader chose to open is started with what its windows need to come to the
//! front (TDD 33.40, [`start_session`]).

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use gio::prelude::*;

use crate::platform;

/// After it, the editor reads every argument as a file.
const END_OF_OPTIONS: &str = "--";

/// The Manager's file name, installed beside the editor's.
pub const PROGRAM: &str = if cfg!(windows) {
    "scrib-manager.exe"
} else {
    "scrib-manager"
};

/// The argument with which the Manager leaves whoever started it before it does anything,
/// so that the one that stays has no parent that still runs: on Windows it starts another
/// of itself and ends, elsewhere it forks (`support::detached`).
pub const DETACH_SWITCH: &str = "--detach";

/// Before a directory, gives the Manager its state home where it cannot inherit
/// `XDG_STATE_HOME`.
pub const STATE_HOME_SWITCH: &str = "--state-home";

/// macOS: the Manager's own application, from the editor's bundle's `Contents`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // read by its start there
pub(crate) const NESTED_BUNDLE: &str = "Helpers/ScribManager.app";

/// Windows: the event an installer sets to have every Manager of the logon session end,
/// so that no new editor meets one from before an update. The Manager creates it
/// (manual reset) and waits; `packaging/windows/scribobulate.iss` sets it.
pub const LEAVE_EVENT: &str = "Local\\com.extollit.scribobulate.session-manager.leave";

/// Start a Manager: it becomes the one, or has the one that runs look, and ends. How is
/// the platform's (`platform/manager_beside.rs`, `platform/mac/manager.rs`).
pub fn start() {
    static FAILING: AtomicBool = AtomicBool::new(false);
    let redirected = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute());
    report(&FAILING, platform::manager::start(redirected.as_deref()));
}

/// An editor asks again while no Manager can be joined: a failure is said once, until a
/// start works.
fn report(failing: &AtomicBool, started: io::Result<()>) {
    match started {
        Ok(()) => failing.store(false, Ordering::Relaxed),
        Err(e) if !failing.swap(true, Ordering::Relaxed) => {
            log::warn!("cannot start the session manager: {e}");
        }
        Err(e) => log::debug!("cannot start the session manager: {e}"),
    }
}

/// Call `tell` once `app` has started.
pub fn on_start(app: &gio::Application, tell: fn()) {
    // While the program's file is still where it was started from.
    let _ = beside_this_program();
    app.connect_startup(move |_| tell());
}

/// [`start`] once the main loop is idle, so that nothing waits on it: once for all who ask
/// before then.
pub fn start_when_idle() {
    once_when_idle(start);
}

fn once_when_idle(then: fn()) {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if !ASKED.swap(true, Ordering::Relaxed) {
        glib::idle_add_once(move || {
            ASKED.store(false, Ordering::Relaxed);
            then();
        });
    }
}

/// The Manager installed beside this program, as found the first time it was asked for.
/// Linux calls a running program's file deleted once an upgrade has put another under its
/// name, and no folder can then be told from that.
fn beside_this_program() -> &'static io::Result<PathBuf> {
    static FOUND: OnceLock<io::Result<PathBuf>> = OnceLock::new();
    FOUND.get_or_init(|| match this_program() {
        Ok(this) => Ok(this.with_file_name(PROGRAM)),
        Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
    })
}

/// This program's file, as found the first time it was asked for, which [`on_start`] does:
/// what another copy of it is started by. Asked at the time of a start, Linux would name a
/// deleted file after an upgrade.
pub fn this_program() -> &'static io::Result<PathBuf> {
    static FOUND: OnceLock<io::Result<PathBuf>> = OnceLock::new();
    FOUND.get_or_init(|| {
        let this = std::env::current_exe()?;
        // Windows: a program started by the `\\?\` path this gives runs in such a folder
        // too, from which it cannot move to the root of the drive, and then it holds the
        // installation's.
        #[cfg(not(windows))]
        let this = this.canonicalize()?;
        Ok(this)
    })
}

/// Start the program installed beside this one, detached from it.
pub(crate) fn start_beside_this_program() -> io::Result<()> {
    let program = beside_this_program()
        .as_ref()
        .map_err(|e| io::Error::new(e.kind(), e.to_string()))?;
    if !program.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is missing", program.display()),
        ));
    }
    let args = [OsString::from(DETACH_SWITCH)];
    support::detached::start_one_that_leaves(program, &args, is_kept_by_the_manager)
}

/// The variables the Manager is started with: where the user's files and desktop are, and
/// how to speak to them and to the network. It outlives the launch that started it, so
/// nothing else of that launch's environment goes with it. A proxy's password, held in a
/// proxy's address, does go along, which is accepted.
pub fn is_kept_by_the_manager(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "HOME",
        "USER",
        "LOGNAME",
        "PATH",
        "LANG",
        "LANGUAGE",
        "TZ",
        "TMPDIR",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "DBUS_SESSION_BUS_ADDRESS",
        "RUST_BACKTRACE",
        // How the Manager's update checks reach the network, as the editor's did.
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        // Where a build that measures coverage writes what it ran.
        "LLVM_PROFILE_FILE",
        // Windows, where names are not told apart by case.
        "SYSTEMROOT",
        "WINDIR",
        "SYSTEMDRIVE",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "USERPROFILE",
        "USERNAME",
        "TEMP",
        "TMP",
        "COMSPEC",
        "PATHEXT",
    ];
    const PREFIXES: &[&str] = &["LC_", "XDG_", "GDK_", "GTK_", "GSK_", "G_"];
    // A development build is pointed at a test server by these (`updater::Source`).
    if cfg!(debug_assertions) && name.starts_with("SCRIB_UPDATE_TEST_") {
        return true;
    }
    let name = if cfg!(windows) {
        name.to_uppercase()
    } else {
        name.to_owned()
    };
    !is_of_one_launch(&name)
        && (NAMES.contains(&name.as_str()) || PREFIXES.iter().any(|p| name.starts_with(p)))
}

/// What is said to one launch only: the token that lets it come to the front, and
/// [`CHOSEN`].
fn is_of_one_launch(name: &str) -> bool {
    matches!(name, "XDG_ACTIVATION_TOKEN" | "DESKTOP_STARTUP_ID") || name == CHOSEN
}

/// Before a session's name, has the editor run as that session.
pub const INSTANCE_SWITCH: &str = "--instance";

/// macOS: the variable, set to anything, that has an editor open its windows behind the one in
/// front. It takes it out of its own environment.
#[cfg(target_os = "macos")]
pub const BEHIND: &str = "SCRIB_OPEN_BEHIND";

/// X11 and Wayland: the variable that tells an editor the reader chose to open its session,
/// so that it asks for the window that was in front to be given to them (TDD 33.40). Its
/// value is the launch's right to the front, empty where there is none: under the names a
/// launcher gives it, GTK takes it out of the environment before the editor can read it
/// (`DESKTOP_STARTUP_ID`, and from 4.10 `XDG_ACTIVATION_TOKEN`). The editor takes this one
/// out, and the latter where GTK did not.
pub const CHOSEN: &str = "SCRIB_OPEN_CHOSEN";

/// Start `editor` as the session named `instance`, or the everyday one, detached: for the
/// Manager, which brings back the sessions an update closed. Only the one the reader chose
/// the update in is not to be `behind`.
///
/// macOS: from the Manager's bundle, the application around it is started instead of
/// `editor`, as one the user opens is.
pub fn start_editor(editor: &Path, instance: Option<&str>, behind: bool) -> io::Result<()> {
    let args = of_the_instance(instance);
    #[cfg(target_os = "macos")]
    if let Some(bundle) = platform::manager::our_bundle() {
        return platform::manager::start_editor_from_the_manager(&bundle, args, behind);
    }
    let keep = |name: &str| !is_of_one_launch(name);
    support::detached::start_for_the_user(editor, &args, keep, &[], behind)
}

fn of_the_instance(instance: Option<&str>) -> Vec<OsString> {
    instance
        .map(|name| [OsString::from(INSTANCE_SWITCH), OsString::from(name)])
        .into_iter()
        .flatten()
        .collect()
}

/// [`start_editor`] for a session the reader chose to open, by a program that has a main
/// loop and a reader to tell: in front, and `not_started` runs at most once, on this thread,
/// when the start cannot be made, now or from the main loop once the system has said so.
///
/// X11 and Wayland: `right` is what lets this launch come to the front. The editor's windows
/// carry its time, so the desktop keeps them behind what the reader has gone on to since.
pub fn start_session(
    editor: &Path,
    instance: Option<&str>,
    right: Option<&str>,
    not_started: impl FnOnce() + 'static,
) {
    let args = of_the_instance(instance);
    #[cfg(target_os = "macos")]
    if let Some(bundle) = platform::manager::our_bundle() {
        return platform::manager::start_editor(&bundle, args, not_started);
    }
    let keep = |name: &str| !is_of_one_launch(name);
    let mut given = Vec::new();
    // Windows has a way of its own for both.
    if cfg!(all(unix, not(target_os = "macos"))) {
        given.push((CHOSEN, right.unwrap_or_default()));
        if let Some(right) = right {
            // The names a launcher gives it under: X11's, and Wayland's since.
            given.extend(["DESKTOP_STARTUP_ID", "XDG_ACTIVATION_TOKEN"].map(|name| (name, right)));
        }
    }
    if let Err(e) = support::detached::start_for_the_user(editor, &args, keep, &given, false) {
        log::warn!("cannot start another session: {e}");
        not_started();
    }
}

/// Open `files` in the everyday session, as a launch of its own would: it runs apart from
/// this process, and hands over to the everyday session's copy when one runs (TDD 33.16).
///
/// For the documents a named session is handed while it is already running: macOS gives a
/// document opened from Finder to whichever copy has run longest. Those that arrive with
/// the session's own start stay with it, also when that start hands over to a running copy.
///
/// `not_opened` runs at most once, on this thread, when that launch cannot be made: now, or
/// from the main loop once the system has said so.
pub fn open_in_everyday_session(files: &[PathBuf], not_opened: impl FnOnce() + 'static) {
    match this_program() {
        Ok(editor) => open_with(editor, files, not_opened),
        Err(e) => {
            log::warn!("cannot tell which program this is: {e}");
            not_opened();
        }
    }
}

fn open_with(editor: &Path, files: &[PathBuf], not_opened: impl FnOnce() + 'static) {
    let args: Vec<OsString> = std::iter::once(OsString::from(END_OF_OPTIONS))
        .chain(files.iter().map(OsString::from))
        .collect();
    #[cfg(target_os = "macos")]
    if let Some(bundle) = platform::manager::our_bundle() {
        return platform::manager::start_editor(&bundle, args, not_opened);
    }
    if let Err(e) = support::detached::start(editor, &args, |name| !is_of_one_launch(name)) {
        log::warn!("cannot start another editor: {e}");
        not_opened();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// The Manager is not beside a test program. Mutations: a warning for every try; none
    /// again after one that worked.
    #[test]
    fn a_manager_that_cannot_be_started_is_warned_of_once() {
        assert!(!beside_this_program().as_ref().unwrap().is_file());
        let warnings = |capture: &support::testlog::Capture| {
            let records = capture.records();
            records
                .iter()
                .filter(|r| r.level == log::Level::Warn)
                .count()
        };
        let capture = support::testlog::capture();
        for _ in 0..3 {
            start();
        }
        assert_eq!(warnings(&capture), 1);

        let failing = AtomicBool::new(false);
        let fails = || report(&failing, Err(io::ErrorKind::NotFound.into()));
        fails();
        fails();
        report(&failing, Ok(()));
        fails();
        assert_eq!(warnings(&capture), 3);
    }

    /// TDD 33.28. Mutation: a start that fails is only logged.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_session_that_cannot_be_started_is_told_of() {
        let folder = tempfile::tempdir().unwrap();
        let told = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = std::rc::Rc::clone(&told);
        start_session(
            &folder.path().join("no-such-editor"),
            Some("Work"),
            None,
            move || count.set(count.get() + 1),
        );
        assert_eq!(told.get(), 1);
    }

    /// TDD 33.40. A shell stands in for the editor: it runs what `--instance` names.
    /// Mutations: the right not handed on, or under one name only; the launch not marked as
    /// chosen, or marked without its right; an earlier launch's token handed on where there is no right.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_session_the_reader_chose_is_started_with_the_right_to_the_front() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("editor");
        std::fs::write(
            &script,
            "#!/bin/sh\n\
             echo \"${DESKTOP_STARTUP_ID-none}/${XDG_ACTIVATION_TOKEN-none}/\
             ${SCRIB_OPEN_CHOSEN-unset}\" >\"$2.part\" && mv \"$2.part\" \"$2\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let told = |right: Option<&str>, file: &str| {
            let file = folder.path().join(file);
            start_session(&script, file.to_str(), right, || panic!("it was started"));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !file.exists() {
                assert!(std::time::Instant::now() < deadline, "it never ran");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            std::fs::read_to_string(file).unwrap()
        };
        assert_eq!(
            told(Some("right_TIME7"), "with"),
            "right_TIME7/right_TIME7/right_TIME7\n"
        );
        // What this process has of its own launch: no test reads `XDG_ACTIVATION_TOKEN`.
        std::env::set_var("XDG_ACTIVATION_TOKEN", "another");
        let without = told(None, "without");
        std::env::remove_var("XDG_ACTIVATION_TOKEN");
        assert!(without.ends_with("/none/\n"), "{without}");
    }

    /// Mutations: no flag, so that each asks for its own; a flag never lowered, so that no
    /// later launch is heard.
    #[test]
    fn a_burst_of_launches_is_answered_once_and_a_later_one_again() {
        static RUNS: AtomicUsize = AtomicUsize::new(0);
        let context = glib::MainContext::default();
        for runs in 1..=2 {
            for _ in 0..5 {
                once_when_idle(|| {
                    RUNS.fetch_add(1, Ordering::Relaxed);
                });
            }
            assert_eq!(RUNS.load(Ordering::Relaxed), runs - 1, "not before idle");
            while context.iteration(false) {}
            assert_eq!(RUNS.load(Ordering::Relaxed), runs);
        }
    }

    #[test]
    fn the_installer_speaks_of_the_same_program_and_event() {
        let setup = include_str!("../../packaging/windows/scribobulate.iss");
        assert!(setup.contains(&format!("#define LeaveEvent     \"{LEAVE_EVENT}\"")));
        let name = PROGRAM.strip_suffix(".exe").unwrap_or(PROGRAM);
        for (file, text, says) in [
            (
                "scribobulate.iss",
                setup,
                format!("#define ManagerExeName \"{name}.exe\""),
            ),
            (
                "stage.ps1",
                include_str!("../../packaging/windows/stage.ps1"),
                format!("target\\release\\{name}.exe\""),
            ),
            (
                "payload.sh",
                include_str!("../../packaging/linux/payload.sh"),
                format!("MANAGER_BIN=\"{name}\""),
            ),
            (
                "uninstall.sh",
                include_str!("../../packaging/linux/uninstall.sh"),
                format!("$BIN_DIR/{name}\""),
            ),
            (
                "bundle.sh",
                include_str!("../../packaging/macos/bundle.sh"),
                format!("target/release/{name}\""),
            ),
            (
                "bundle.sh",
                include_str!("../../packaging/macos/bundle.sh"),
                format!("Contents/MacOS/{name}\""),
            ),
            (
                "bundle.sh",
                include_str!("../../packaging/macos/bundle.sh"),
                format!("Contents/{NESTED_BUNDLE}\""),
            ),
            (
                "Manager-Info.plist.in",
                include_str!("../../packaging/macos/Manager-Info.plist.in"),
                format!("<string>{name}</string>"),
            ),
            (
                "manager/Cargo.toml",
                include_str!("../../manager/Cargo.toml"),
                format!("name = \"{name}\""),
            ),
        ] {
            assert!(text.contains(&says), "{file} does not say {says}");
        }
    }

    #[test]
    fn the_manager_is_given_no_more_of_a_launch_than_it_needs() {
        for kept in [
            "HOME",
            "XDG_STATE_HOME",
            "XDG_RUNTIME_DIR",
            "LC_ALL",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
            "no_proxy",
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
        ] {
            assert!(is_kept_by_the_manager(kept), "{kept}");
        }
        for dropped in [
            "XDG_ACTIVATION_TOKEN",
            "DESKTOP_STARTUP_ID",
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "SSH_AUTH_SOCK",
            "OLDPWD",
            "PWD",
        ] {
            assert!(!is_kept_by_the_manager(dropped), "{dropped}");
        }
    }

    /// A shell stands in for the editor: after `--` it runs its first argument.
    #[test]
    fn files_for_the_everyday_session_go_to_a_launch_that_stands_on_its_own() {
        if !cfg!(unix) {
            support::testsymlink::skipped("TDD 33.16", "a shell stands in for the editor");
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let (script, told) = (folder.path().join("a b.sh"), folder.path().join("told"));
        let held = inheritable_descriptor();
        // A token of the launch that is running, which is not the next one's to use.
        let was = std::env::var_os("DESKTOP_STARTUP_ID");
        std::env::set_var("DESKTOP_STARTUP_ID", "a token");
        // The file, then what the launch has of its starter's: its session (where `/proc`
        // tells it), its folder, the token and the descriptor.
        let text = format!(
            "{{ echo \"$1\"; cut -d' ' -f6 /proc/$$/stat 2>/dev/null || echo unknown; pwd; \
             echo \"${{DESKTOP_STARTUP_ID-no token}}\"; \
             [ -e /dev/fd/{held_number} ] && echo held || echo let go; }} > {0}.part; \
             mv {0}.part {0}",
            told.display(),
            held_number = held.1
        );
        std::fs::write(&script, text).unwrap();
        let files = [script.clone(), "c d.md".into()];
        open_with(Path::new("/bin/sh"), &files, || panic!("it was started"));
        // What was started has its own copy of the environment.
        match was {
            Some(was) => std::env::set_var("DESKTOP_STARTUP_ID", was),
            None => std::env::remove_var("DESKTOP_STARTUP_ID"),
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !told.exists() {
            assert!(std::time::Instant::now() < deadline, "it never ran");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let told = std::fs::read_to_string(told).unwrap();
        let said: Vec<&str> = told.lines().collect();
        let [file, session, folder, token, descriptor] = said[..] else {
            panic!("{told}")
        };
        assert_eq!(
            (file, folder, token, descriptor),
            ("c d.md", "/", "no token", "let go")
        );
        if session != "unknown" {
            assert_ne!(session, own_session(), "a session of its own");
        }
    }

    /// A descriptor, and its number, that a program started plainly would be left with.
    /// High, where the shell opens none of its own: it keeps its redirections at 10.
    fn inheritable_descriptor() -> (Option<std::io::PipeWriter>, i32) {
        #[cfg(unix)]
        {
            let (_, write) = std::io::pipe().unwrap();
            // SAFETY: makes a copy, without the close-on-exec flag, of a descriptor this
            // function holds. The copy lasts as long as the tests' process.
            let number =
                unsafe { libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&write), libc::F_DUPFD, 200) };
            assert!(number >= 200, "{}", std::io::Error::last_os_error());
            (Some(write), number)
        }
        #[cfg(not(unix))]
        (None, 0)
    }

    fn own_session() -> String {
        #[cfg(unix)]
        // SAFETY: takes a plain number.
        return unsafe { libc::getsid(0) }.to_string();
        #[cfg(not(unix))]
        String::new()
    }

    /// Mutation: without the call in `open_with`'s error branch nothing is heard.
    #[test]
    fn files_no_launch_can_be_made_for_are_given_back() {
        let given_back = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = given_back.clone();
        let missing = tempfile::tempdir().unwrap().path().join("none");
        open_with(&missing, &["a.md".into()], move || {
            count.set(count.get() + 1)
        });
        assert_eq!(given_back.get(), 1);
    }
}

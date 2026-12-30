//! How an editor sees that the Manager runs, and how one of our programs starts another
//! that does not depend on it.
//!
//! An editor that holds its session's lock starts a Manager, found beside itself, and
//! waits for nothing. Where one already runs, the one just started finds itself not
//! elected, asks that one to look at the sessions again, and ends. So the editor speaks
//! to no socket, holds no thread for an answer, and a frozen Manager costs it nothing.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use gio::prelude::*;

use crate::messages::Address;
use crate::platform;
use crate::statehome::app_state_directory;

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
    let redirected = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute());
    if let Err(e) = platform::manager::start(redirected.as_deref()) {
        log::warn!("cannot start the session manager: {e}");
    }
}

/// Call `tell` when `app` starts, and again whenever a launch is handed to it, which is when
/// a Manager that has died is replaced (TDD 33.18): a running copy takes its session's lock
/// only once. A launch arrives as `activate`, as `open`, or as one of `actions`, which the
/// application has added by the end of `startup`.
pub fn on_every_launch(app: &gio::Application, actions: &'static [&'static str], tell: fn()) {
    // While the program's file is still where it was started from.
    let _ = beside_this_program();
    app.connect_startup(move |app| {
        tell();
        for name in actions {
            match app.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                Some(action) => drop(action.connect_activate(move |_, _| tell())),
                None => log::warn!("no action {name} to hear a launch by"),
            }
        }
    });
    app.connect_activate(move |_| tell());
    app.connect_open(move |_, _, _| tell());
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
    FOUND.get_or_init(|| {
        let this = std::env::current_exe()?;
        // Windows: a program started by the `\\?\` path this gives runs in such a folder
        // too, from which it cannot move to the root of the drive, and then it holds the
        // installation's.
        #[cfg(not(windows))]
        let this = this.canonicalize()?;
        Ok(this.with_file_name(PROGRAM))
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

/// Ask the Manager of this state folder to end, so that the next editor starts the
/// installed one: for an update about to replace it, on every platform. Blocks for half a
/// second at most. Nothing happens where none runs.
pub fn ask_to_leave() {
    let Some(address) = app_state_directory().and_then(|folder| Address::of(&folder)) else {
        return;
    };
    if let Err(e) = address.leave() {
        log::debug!("no session manager answered: {e}");
    }
}

/// The variables the Manager is started with: where the user's files and desktop are, and
/// how to speak to them. It outlives the launch that started it, so nothing else of that
/// launch's environment goes with it, whatever secrets it holds.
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
    let name = if cfg!(windows) {
        name.to_uppercase()
    } else {
        name.to_owned()
    };
    !is_of_one_launch(&name)
        && (NAMES.contains(&name.as_str()) || PREFIXES.iter().any(|p| name.starts_with(p)))
}

/// A token that lets one launch come to the front.
fn is_of_one_launch(name: &str) -> bool {
    matches!(name, "XDG_ACTIVATION_TOKEN" | "DESKTOP_STARTUP_ID")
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
    match std::env::current_exe() {
        Ok(editor) => open_with(&editor, files, not_opened),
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
        for kept in ["HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR", "LC_ALL"] {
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

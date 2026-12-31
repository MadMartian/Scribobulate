//! How our programs start one another on macOS: through Launch Services, with `open`.
//!
//! **The Manager** is an application of its own nested in ours. A program the editor starts
//! itself is counted as part of the editor, and the Dock goes on showing Scribobulate as
//! running after it has quit, for as long as that program lives (measured, however well it
//! was detached). One that Launch Services starts belongs to nobody.
//!
//! - **A new instance each time** (`open -n`). A Manager just started that finds another
//!   elected is what asks that one to look at the sessions; opening the application that
//!   already runs would start nothing, and a new session would go unseen.
//! - `-g -j`: neither in front nor shown.
//!
//! **An editor** started this way comes to the front, as one the user opened does, also with
//! `-g`, which GTK undoes (measured): one that is to stay behind is told so by
//! [`crate::manager::BEHIND`]. One a running copy started directly stays behind it (measured).
//!
//! `open` hands its own environment to what it starts (measured), so it is given only what
//! a Manager may keep, for an editor too: that one belongs to another session than the one
//! asking, whose launch and its secrets are none of its business. A redirected state home
//! goes to the Manager as an argument as well.
//!
//! Outside a bundle (`cargo run`, the tests) there is nothing Launch Services could open,
//! and the program is started directly.

use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use glib::thread_guard::ThreadGuard;

use crate::manager::{is_kept_by_the_manager as is_kept, NESTED_BUNDLE, STATE_HOME_SWITCH};

const OPEN: &str = "/usr/bin/open";

pub(crate) fn start(redirected_state_home: Option<&Path>) -> io::Result<()> {
    let nested = support::platform::mac::bundle::contents_dir()
        .map(|contents| contents.join(NESTED_BUNDLE))
        .filter(|app| app.is_dir());
    let Some(app) = nested else {
        return crate::manager::start_beside_this_program();
    };
    let args: Vec<OsString> = redirected_state_home
        .map(|home| vec![STATE_HOME_SWITCH.into(), home.into()])
        .unwrap_or_default();
    open(OPEN, arguments(&["-n", "-g", "-j"], &app, args), || {});
    Ok(())
}

/// The application this program runs from, the Manager's being the one it is nested in;
/// `None` outside one.
pub(crate) fn our_bundle() -> Option<PathBuf> {
    support::platform::mac::bundle::application()
}

/// Start another editor of `bundle` on `args`, in front. `not_started` runs at most once,
/// on this thread, which is the main loop's.
pub(crate) fn start_editor(
    bundle: &Path,
    args: Vec<OsString>,
    not_started: impl FnOnce() + 'static,
) {
    let not_started = ThreadGuard::new(not_started);
    open(OPEN, arguments(&["-n"], bundle, args), move || {
        not_started.into_inner()();
    });
}

/// Start an editor of `bundle` on `args`, for the Manager, which has no main loop: a
/// thread waits for `open`, and logs a start that failed.
pub(crate) fn start_editor_from_the_manager(
    bundle: &Path,
    args: Vec<OsString>,
    behind: bool,
) -> io::Result<()> {
    let mut open = request(OPEN, arguments(how(behind), bundle, args))?;
    std::thread::Builder::new()
        .name("open".into())
        .spawn(move || match open.wait() {
            Ok(status) if status.success() => {}
            Ok(status) => log::warn!("macOS did not start a session: {status}"),
            Err(e) => log::warn!("cannot tell whether a session was started: {e}"),
        })
        .map(drop)
}

/// Have Launch Services start an application: run `program`, which is `open`, on `args`.
/// `failed` runs at most once: now if there is no running it, or from the main loop if it
/// ends with anything but success. Only `open` finds out that the bundle has been moved
/// since this process started.
///
/// `open` only passes the request on and ends, and what it starts shares no terminal, group
/// or descriptor with this process, so it is not detached as `support::detached` does it.
/// That forks, which copies this process's memory map while the main thread waits: 3 to
/// 20 ms, growing with the documents open, for each launch a running copy is handed
/// (measured). Without `pre_exec`, `Command` uses `posix_spawn` and copies nothing.
fn open(program: &str, args: Vec<OsString>, failed: impl FnOnce() + Send + 'static) {
    let open = match request(program, args) {
        Ok(open) => open,
        Err(e) => {
            log::warn!("cannot run {program}: {e}");
            return failed();
        }
    };
    // Waited for by the main loop, so that it is not left a zombie.
    let mut failed = Some(failed);
    let pid = glib::Pid(open.id() as libc::pid_t);
    let ended =
        glib::child_watch_source_new(pid, None, glib::Priority::DEFAULT, move |_, status| {
            if status != 0 {
                log::warn!("macOS did not start one of our programs: status {status:#x}");
                if let Some(failed) = failed.take() {
                    failed();
                }
            }
        });
    ended.attach(Some(&glib::MainContext::ref_thread_default()));
}

fn request(program: &str, args: Vec<OsString>) -> io::Result<Child> {
    Command::new(program)
        .args(args)
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name.to_str().is_some_and(is_kept)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
}

/// How `open` starts an editor for the Manager.
fn how(behind: bool) -> &'static [&'static str] {
    match behind {
        true => &["-n", "-g", "--env", "SCRIB_OPEN_BEHIND=1"],
        false => &["-n"],
    }
}

/// The command line of `open`.
fn arguments(how: &[&str], app: &Path, args: Vec<OsString>) -> Vec<OsString> {
    let mut all: Vec<OsString> = how.iter().map(OsString::from).collect();
    all.extend(["-a".into(), app.into()]);
    if !args.is_empty() {
        all.push("--args".into());
        all.extend(args);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manager::BEHIND;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// How often `failed` ran for `program`, once `open` is done with it: it lets go of
    /// `failed` then, whether it ran it or not.
    fn failures_of(program: &str) -> usize {
        let failures = Arc::new(AtomicUsize::new(0));
        let count = failures.clone();
        // One of its own: the default one also runs what other tests started.
        let context = glib::MainContext::new();
        let counted = move || {
            count.fetch_add(1, Ordering::SeqCst);
        };
        context
            .with_thread_default(|| open(program, Vec::new(), counted))
            .expect("a new main context");
        let deadline = Instant::now() + Duration::from_secs(20);
        while Arc::strong_count(&failures) > 1 {
            assert!(Instant::now() < deadline, "{program} was never waited for");
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(2));
        }
        failures.load(Ordering::SeqCst)
    }

    /// Mutations: a status that is only logged; one that is not looked at; a program that
    /// cannot be run and is only logged.
    #[test]
    fn a_request_that_fails_is_heard_of_once_and_one_that_succeeds_never() {
        assert_eq!(failures_of("/usr/bin/false"), 1);
        assert_eq!(failures_of("/usr/bin/true"), 0);
        assert_eq!(failures_of("/usr/bin/no such program"), 1);
    }

    /// TDD 32.34. Mutations: told to one that is to be in front; another variable's name.
    #[test]
    fn only_an_editor_that_is_to_stay_behind_is_told_so() {
        assert_eq!(how(false), ["-n"]);
        let told = how(true).last().unwrap();
        assert_eq!(told.split_once('='), Some((BEHIND, "1")));
    }

    #[test]
    fn open_is_told_the_application_and_its_arguments() {
        let app = Path::new("/A b/S.app");
        assert_eq!(
            arguments(
                &["-n", "-g"],
                app,
                vec!["--state-home".into(), "/s t".into()]
            ),
            [
                "-n",
                "-g",
                "-a",
                "/A b/S.app",
                "--args",
                "--state-home",
                "/s t"
            ]
        );
        assert_eq!(
            arguments(&["-n"], app, Vec::new()),
            ["-n", "-a", "/A b/S.app"]
        );
    }
}

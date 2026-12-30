//! Joining the running instance on Windows, and what a launch does when it cannot
//! (TDD 8.1, 8.7).
//!
//! GLib registers the application by itself, and two of its failures reach nobody
//! (GLib 2.90.1, from source; both MEASURED on the `windows` seat):
//!
//! - **No session bus.** On Windows the bus is a helper process that ends about three
//!   seconds after its last client leaves. A launch landing in the instant it ends gets
//!   no connection, and GLib then carries on as a primary that nothing can reach, with no
//!   error: every later launch starts a process of its own.
//! - **A running instance that does not answer.** Registration gives up after 25 seconds
//!   and the launch ends with exit status 1, printing to a console nobody sees. The file
//!   it was given is never opened.
//!
//! So [`register`] does the registering first, and retries a missing bus. `app::handoff` has
//! the decision, shared with Linux, and why GLib's 25 seconds are kept.
//!
//! **A copy that was killed, or crashed, can take long to end, and owns its name until it
//! has** (MEASURED, GTK 4.24.1, Windows 10: mostly 9 to 15 seconds for one killed soon after
//! its start, or 0.03; up to 57 at a quit, which gives the name back first). A thread
//! that began in `shcore.dll` is still inside the system then, and the process keeps its
//! connection to the bus, and the pid it published, until that returns. A launch made
//! meanwhile waited 25 seconds for its answer, and restored nothing. So [`wait_for_release`]
//! lets such a copy end first: it has an exit code already.

use std::time::{Duration, Instant};

use gtk::gio::{self, prelude::*, Cancellable};
use gtk::glib;
use sessions::platform::{bus, win32::primary_pid};

use super::process::is_ending;

/// How long a copy that is ending may take over it. It cannot be joined any more and will
/// end, so this only bounds the wait: after a kill, the longest MEASURED is 34 seconds.
const ENDING_PATIENCE: Duration = Duration::from_secs(60);
/// How long to wait for a name whose owner does not say which process it is.
const UNKNOWN_PATIENCE: Duration = Duration::from_secs(2);
const RELEASE_PAUSE: Duration = Duration::from_millis(20);

/// How long a launch waits for an owned name to be let go, by the pid published for it
/// (`primary_pid`). `None` for a copy that runs: it is there to be joined.
fn patience(primary: Option<u32>) -> Option<Duration> {
    match primary {
        None => Some(UNKNOWN_PATIENCE),
        Some(pid) if is_ending(pid) => Some(ENDING_PATIENCE),
        Some(_) => None,
    }
}

/// Wait until the bus has let go of `app_id`, if the copy that owns it is ending. It takes
/// nothing over: a name still owned afterwards is registered for as any other, and its
/// owner answers or not. So a running copy that has not said yet, or cannot say, that it
/// is the one costs this launch some time, and never becomes a second owner.
fn wait_for_release(connection: &gio::DBusConnection, app_id: &str) {
    let owned =
        || bus::ask::<bool>(connection, "NameHasOwner", &(app_id,).to_variant()) == Some(true);
    let started = Instant::now();
    while let Some(patience) = patience(primary_pid(app_id)) {
        if !owned() {
            break;
        }
        if started.elapsed() >= patience {
            log::warn!("waited {patience:?} for the owner of {app_id}, which has not ended");
            return;
        }
        std::thread::sleep(RELEASE_PAUSE);
    }
    if started.elapsed() > RELEASE_PAUSE {
        log::info!(
            "waited {:?} for the copy that owned {app_id} to end",
            started.elapsed()
        );
    }
}

fn attempt(app: &gio::Application) -> Result<(), glib::Error> {
    // Asked for here because `g_application_register` reports a missing bus as success.
    // GLib shares one connection per process, so held until registration has taken it up,
    // this one costs a normal launch nothing.
    let bus = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE)?;
    // GLib ends the process when a session-bus connection closes. Not while a closed one
    // is still something to retry.
    bus.set_exit_on_close(false);
    if let Some(id) = app.application_id() {
        wait_for_release(&bus, &id);
    }
    app.register(Cancellable::NONE)?;
    bus.set_exit_on_close(true);
    Ok(())
}

/// Let go of a connection that closed. GLib hands the same one out for as long as anything
/// holds it, and its own notice of the closing does, queued on a main loop that is not
/// running yet; without this every retry got the dead connection back.
fn drop_closed_connection() {
    let context = glib::MainContext::default();
    while context.pending() {
        context.iteration(false);
    }
}

/// Register `app` ahead of GLib's own attempt; when it cannot be joined to a running
/// instance, go on in a process of its own, as for a `--new-instance` launch.
pub(crate) fn register(app: &gio::Application) {
    crate::app::handoff::register(app, attempt, drop_closed_connection);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::gio::ApplicationFlags;
    use std::io::{BufRead, BufReader};
    use std::os::windows::io::AsRawHandle;
    use std::process::{Child, Command, Stdio};

    const COPY_OF: &str = "SCRIB_TEST_COPY_OF";

    /// Another copy, in a process of its own, once it is the running copy of `id`.
    fn copy_of(id: &str) -> Child {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "platform::win32::handoff::tests::a_copy"])
            .args(["--nocapture", "--test-threads=1"])
            .env(COPY_OF, id)
            .stdout(Stdio::piped());
        let mut copy = command.spawn().unwrap();
        let mut said = BufReader::new(copy.stdout.take().unwrap()).lines();
        assert!(
            said.any(|line| line.unwrap().contains("this is the running copy")),
            "the copy joined another, or went on alone"
        );
        copy
    }

    /// Not a test: what [`copy_of`] runs.
    #[test]
    fn a_copy() {
        let Ok(id) = std::env::var(COPY_OF) else {
            return;
        };
        let app = gio::Application::new(Some(&id), ApplicationFlags::HANDLES_OPEN);
        register(&app);
        assert!(app.is_registered() && !app.is_remote());
        assert!(!app.flags().contains(ApplicationFlags::NON_UNIQUE));
        println!("this is the running copy");
        std::thread::sleep(Duration::from_secs(60));
    }

    /// Stop every thread of `copy`: it keeps its name and answers nothing, as one that is
    /// ending does.
    fn freeze(copy: &Child) {
        #[link(name = "ntdll")]
        extern "system" {
            fn NtSuspendProcess(process: *mut std::ffi::c_void) -> i32;
        }
        // SAFETY: the child's own handle, open for as long as `copy` lives.
        assert_eq!(unsafe { NtSuspendProcess(copy.as_raw_handle().cast()) }, 0);
    }

    /// TDD 8.7a: a launch made while a killed copy is still ending waits for that, and is
    /// the running copy. Mutation: no `wait_for_release` in `attempt`, and the launch waits
    /// 25 seconds for an answer and goes on alone.
    ///
    /// How long Windows takes to end a process is not ours to say, so the ending copy is
    /// put together: the name is held by a frozen one, and the pid published for it is that
    /// of a process that has ended.
    #[test]
    fn a_copy_that_is_ending_is_waited_for_and_replaced() {
        let id = "com.extollit.scribobulate.test.ending";
        let mut copy = copy_of(id);
        freeze(&copy);
        let mut ended = Command::new("whoami")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        ended.wait().unwrap();
        let _published = sessions::platform::win32::testing::publish_as(id, ended.id());
        let next = std::thread::spawn(|| {
            let started = Instant::now();
            (copy_of(id), started.elapsed())
        });
        let ending = Duration::from_millis(1500);
        std::thread::sleep(ending);
        copy.kill().unwrap();
        copy.wait().unwrap();
        let (mut next, took) = next.join().expect("the next launch is the running copy");
        next.kill().unwrap();
        next.wait().unwrap();
        assert!(took >= ending && took < Duration::from_secs(20), "{took:?}");
    }

    /// Only a copy that ends, or that cannot be known, is waited for. Mutation: any other
    /// arm of `patience`.
    #[test]
    fn a_running_copy_is_never_waited_for() {
        assert_eq!(patience(Some(std::process::id())), None);
        assert_eq!(patience(None), Some(UNKNOWN_PATIENCE));
        let id = "com.extollit.scribobulate.test.patience";
        let mut copy = copy_of(id);
        assert_eq!(patience(Some(copy.id())), None);
        // Its name is not taken from it, however long it has been waited for.
        let connection = gio::bus_get_sync(gio::BusType::Session, Cancellable::NONE).unwrap();
        let started = Instant::now();
        wait_for_release(&connection, id);
        assert!(started.elapsed() >= UNKNOWN_PATIENCE);
        let owned = bus::ask::<bool>(&connection, "NameHasOwner", &(id,).to_variant());
        assert_eq!(owned, Some(true));
        copy.kill().unwrap();
        copy.wait().unwrap();
        assert_eq!(patience(Some(copy.id())), Some(ENDING_PATIENCE));
    }
}

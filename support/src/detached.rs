//! Start a program that shares nothing of this one's life: no terminal, process group or
//! open descriptor, and not a child of it, so that whatever ends this process, or all of
//! those started with it, leaves the other running.
//!
//! On Linux it stays in the control group this process was started in: nothing a process
//! does to itself leaves that.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::Mutex;

#[cfg(unix)]
use crate::platform::unix::detach as host;
#[cfg(windows)]
use crate::platform::win32::detach as host;

/// Start `program` with `args`, keeping of this process's environment the variables `keep`
/// accepts by name, in no folder of this process's. Returns once it is started.
///
/// Windows: an argument with a quote is refused, and one with a blank that ends in a
/// backslash.
pub fn start(program: &Path, args: &[OsString], keep: impl Fn(&str) -> bool) -> io::Result<()> {
    #[cfg(unix)]
    return host::start(program, args, &kept(keep));
    #[cfg(windows)]
    host::start(program, args, &kept(keep), None)
}

/// The Windows show command that has a window open without the keyboard.
#[cfg(windows)]
pub const SW_SHOWNOACTIVATE: u16 = 4;

/// [`start`] for a program of ours that the user works in, started by one that itself was
/// given few of their variables. It also gets the variables `given`, each a name and its
/// value, none of which `keep` may accept.
///
/// On Windows it has the user's own environment under what is kept of this process's, as a
/// start from Explorer has, for itself and for what it opens. One that is to open its
/// windows `behind` the one in front is told so by [`SW_SHOWNOACTIVATE`], and has to see to
/// it itself. Elsewhere this is [`start`].
pub fn start_for_the_user(
    program: &Path,
    args: &[OsString],
    keep: impl Fn(&str) -> bool,
    given: &[(&str, &str)],
    #[cfg_attr(unix, allow(unused_variables))] behind: bool,
) -> io::Result<()> {
    let mut variables = kept(keep);
    variables.extend(
        given
            .iter()
            .map(|&(name, value)| (name.into(), value.into())),
    );
    #[cfg(unix)]
    return host::start(program, args, &variables);
    #[cfg(windows)]
    {
        let environment = crate::platform::win32::environment::of_the_user_with(variables);
        host::start(
            program,
            args,
            &environment,
            behind.then_some(SW_SHOWNOACTIVATE),
        )
    }
}

/// [`start`] for a program of ours that leaves this process by itself, told so by `args`,
/// without waiting for it: on Linux and macOS the main loop reaps what was started. The
/// program then leaves: on Linux and macOS it calls [`leave_the_starter`] before anything else, on Windows it
/// starts itself again and ends. It costs this process the same however large it is.
pub fn start_one_that_leaves(
    program: &Path,
    args: &[OsString],
    keep: impl Fn(&str) -> bool,
) -> io::Result<()> {
    #[cfg(unix)]
    return host::start_one_that_leaves(program, args, &kept(keep)).map(drop);
    #[cfg(windows)]
    host::start(program, args, &kept(keep), None)
}

/// Linux and macOS: what a program [`start_one_that_leaves`] started does while it still
/// has one thread and has opened nothing. The process that returns from this is in no
/// terminal, group or session of the starter's, holds no descriptor of it above the
/// standard three, and is nobody's child. Its folder is still the starter's.
#[cfg(unix)]
pub fn leave_the_starter() -> io::Result<()> {
    host::leave_the_starter()
}

/// The variables this process changed for itself alone, each with what it was.
static OWN: Mutex<Vec<(&'static str, Option<OsString>)>> = Mutex::new(Vec::new());

/// Set the variable `name` to `value` for this process and the parts of it that read the
/// environment. What it starts with this module gets what it was before: the value may name
/// something that ends with this process. Only while the process has one thread.
pub fn set_for_this_process_only(name: &'static str, value: &std::ffi::OsStr) {
    let mut own = OWN.lock().unwrap_or_else(|e| e.into_inner());
    if !own.iter().any(|(known, _)| *known == name) {
        own.push((name, std::env::var_os(name)));
    }
    std::env::set_var(name, value);
}

fn kept(keep: impl Fn(&str) -> bool) -> Vec<(OsString, OsString)> {
    let own = OWN.lock().unwrap_or_else(|e| e.into_inner());
    let is_own = |name: &OsString| own.iter().any(|(known, _)| name == known);
    let others = std::env::vars_os().filter(|(name, _)| !is_own(name));
    let before = own
        .iter()
        .filter_map(|(name, was)| Some((OsString::from(name), was.clone()?)));
    others
        .chain(before)
        .filter(|(name, _)| name.to_str().is_some_and(&keep))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program started from here is not given a folder that goes with this process: GTK
    /// 4.6's is one (`gtkbase::workaround`). Mutations: the present value handed on; one
    /// that was not set before handed on; the filter passed by.
    #[test]
    fn what_this_process_set_for_itself_is_not_handed_on() {
        // Names nothing else reads: the environment is every test's.
        const HAD: &str = "SCRIB_TEST_HAD";
        const HAD_NOT: &str = "SCRIB_TEST_HAD_NOT";
        std::env::set_var(HAD, "theirs");
        set_for_this_process_only(HAD, "ours".as_ref());
        set_for_this_process_only(HAD, "ours again".as_ref());
        set_for_this_process_only(HAD_NOT, "ours".as_ref());
        assert_eq!(std::env::var(HAD).as_deref(), Ok("ours again"));
        let handed = kept(|name| name.starts_with("SCRIB_TEST_HAD"));
        assert_eq!(handed, [(HAD.into(), "theirs".into())]);
        assert_eq!(kept(|name| name == HAD_NOT), []);
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use std::cell::Cell;

        thread_local! {
            pub(super) static FORKS: Cell<u32> = const { Cell::new(0) };
        }

        pub(super) unsafe extern "C" fn count_a_fork() {
            FORKS.set(FORKS.get() + 1);
        }
    }

    /// `fork` runs what `pthread_atfork` was given, in the forking thread; `posix_spawn`
    /// does not. Mutations: a `pre_exec`, which makes std fork; no group of its own.
    #[test]
    fn what_leaves_by_itself_is_spawned_without_a_fork_and_in_its_own_group() {
        #[cfg(not(target_os = "linux"))]
        crate::testsymlink::skipped("TDD 33.17", "the forks are counted on Linux");
        #[cfg(target_os = "linux")]
        {
            use linux::{count_a_fork, FORKS};
            use std::time::{Duration, Instant};

            // SAFETY: the handler only counts, in a cell of its own thread.
            unsafe { libc::pthread_atfork(Some(count_a_fork), None, None) };
            let folder = tempfile::tempdir().unwrap();
            let told = folder.path().join("told");
            // After the name in `stat`: the group is the third field.
            let script = format!(
                "read -r pid name state parent group rest < /proc/$$/stat; \
                 echo $pid $group > {0}.part; mv {0}.part {0}",
                told.display()
            );
            let args = [OsString::from("-c"), script.into()];
            start_one_that_leaves(Path::new("/bin/sh"), &args, |_| true).unwrap();
            assert_eq!(FORKS.get(), 0);

            let deadline = Instant::now() + Duration::from_secs(20);
            while !told.exists() {
                assert!(Instant::now() < deadline, "it never ran");
                std::thread::sleep(Duration::from_millis(5));
            }
            let said = std::fs::read_to_string(&told).unwrap();
            let (pid, group) = said.trim().split_once(' ').unwrap();
            assert_eq!(pid, group);

            // The count is of the right thing: the other way of starting does fork.
            start(Path::new("/bin/true"), &[], |_| true).unwrap();
            assert_eq!(FORKS.get(), 1);
        }
    }

    /// Mutations: the start waits for it; nothing reaps it.
    #[test]
    fn what_leaves_by_itself_is_not_waited_for_and_is_reaped_by_the_main_loop() {
        #[cfg(not(unix))]
        crate::testsymlink::skipped("TDD 33.17", "Windows leaves no zombie to reap");
        #[cfg(unix)]
        {
            use std::time::{Duration, Instant};

            let began = Instant::now();
            let id =
                host::start_one_that_leaves(Path::new("/bin/sleep"), &["2".into()], &[]).unwrap();
            assert!(began.elapsed() < Duration::from_secs(1), "waited for");

            let context = glib::MainContext::default();
            // A zombie still answers signal 0; one that was reaped does not.
            // SAFETY: signal 0 sends nothing.
            while unsafe { libc::kill(id.cast_signed(), 0) } == 0 {
                assert!(began.elapsed() < Duration::from_secs(20), "not reaped");
                context.iteration(false);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

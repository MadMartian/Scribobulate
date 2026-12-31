//! Start a program that shares nothing of this one's life: no terminal, process group or
//! open descriptor, and not a child of it, so that whatever ends this process, or all of
//! those started with it, leaves the other running.
//!
//! On Linux it stays in the control group this process was started in: nothing a process
//! does to itself leaves that.

use std::ffi::OsString;
use std::io;
use std::path::Path;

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
/// given few of their variables.
///
/// On Windows it has the user's own environment under what is kept of this process's, as a
/// start from Explorer has, for itself and for what it opens. One that is to open its
/// windows `behind` the one in front is told so by [`SW_SHOWNOACTIVATE`], and has to see to
/// it itself. Elsewhere this is [`start`].
pub fn start_for_the_user(
    program: &Path,
    args: &[OsString],
    keep: impl Fn(&str) -> bool,
    #[cfg_attr(unix, allow(unused_variables))] behind: bool,
) -> io::Result<()> {
    #[cfg(unix)]
    return start(program, args, keep);
    #[cfg(windows)]
    {
        let environment = crate::platform::win32::environment::of_the_user_with(kept(keep));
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

fn kept(keep: impl Fn(&str) -> bool) -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| name.to_str().is_some_and(&keep))
        .collect()
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::*;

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

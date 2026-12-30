//! [`crate::detached`] on Linux and macOS: a session of its own, and a second fork, so
//! that the program started is nobody's child here and can never take a terminal. Either
//! the starter arranges that, between its fork and the exec ([`start`]), or the program
//! does it for itself ([`start_one_that_leaves`], [`leave_the_starter`]).

use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

pub(crate) fn start(
    program: &Path,
    args: &[OsString],
    environment: &[(OsString, OsString)],
) -> io::Result<()> {
    let mut command = quiet(program, args, environment);
    command.current_dir("/");
    // SAFETY: only `setsid`, `fork`, `_exit` and calls on descriptors run between the fork
    // and the exec, all of them safe after a fork.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            match libc::fork() {
                -1 => return Err(io::Error::last_os_error()),
                0 => {}
                _ => libc::_exit(0),
            }
            dispose_of_inherited(Disposal::OnExec);
            Ok(())
        });
    }
    // The child ends at once, having forked the one that runs the program.
    command.spawn()?.wait().map(drop)
}

/// Without `pre_exec`, so that std spawns with `posix_spawn`: a `fork` copies the tables
/// of all this process's memory, which took 80 ms of the main thread at 1.2 GB.
pub(crate) fn start_one_that_leaves(
    program: &Path,
    args: &[OsString],
    environment: &[(OsString, OsString)],
) -> io::Result<u32> {
    let mut command = quiet(program, args, environment);
    // A group of its own from the start: what ends this process's group, or hangs up its
    // terminal, before the program has left takes nothing with it.
    command.process_group(0);
    let id = command.spawn()?.id();
    // It ends as soon as it has forked the one that stays, and nothing here waits for
    // that: the main loop reaps it, so that it is not left a zombie.
    glib::child_watch_add(glib::Pid(id.cast_signed()), |_, status| {
        if status != 0 {
            log::warn!("one of our programs did not leave its starter: status {status:#x}");
        }
    });
    Ok(id)
}

fn quiet(program: &Path, args: &[OsString], environment: &[(OsString, OsString)]) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .envs(environment.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// What [`start_one_that_leaves`] started does first, while it has one thread: it gives up
/// every descriptor it was handed, and goes on in a process of a session of its own which
/// is nobody's child and leads nothing. Its folder is its own to change.
pub(crate) fn leave_the_starter() -> io::Result<()> {
    dispose_of_inherited(Disposal::Now);
    go_on_in_a_child()?;
    // SAFETY: takes nothing. It cannot fail in a process that has just been forked.
    unsafe { libc::setsid() };
    go_on_in_a_child()
}

/// Fork, and end the parent at once, running none of what it would run at its end.
fn go_on_in_a_child() -> io::Result<()> {
    // SAFETY: the caller has one thread, so the child lacks none that holds anything.
    match unsafe { libc::fork() } {
        -1 => Err(io::Error::last_os_error()),
        0 => Ok(()),
        // SAFETY: takes a plain number.
        _ => unsafe { libc::_exit(0) },
    }
}

#[derive(Clone, Copy)]
enum Disposal {
    /// Marked rather than closed: the pipe `spawn` reports a failed exec by is one of them.
    OnExec,
    Now,
}

/// Every descriptor above the standard three.
fn dispose_of_inherited(how: Disposal) {
    #[cfg(target_os = "linux")]
    {
        const CLOSE_RANGE_CLOEXEC: libc::c_uint = 4;
        let flags = match how {
            Disposal::OnExec => CLOSE_RANGE_CLOEXEC,
            Disposal::Now => 0,
        };
        // SAFETY: takes plain numbers.
        let marked = unsafe {
            libc::syscall(
                libc::SYS_close_range,
                3 as libc::c_uint,
                libc::c_uint::MAX,
                flags,
            )
        };
        if marked == 0 {
            return;
        }
    }
    // SAFETY: takes plain numbers.
    let limit = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
    let limit = libc::c_int::try_from(limit.clamp(3, 65_536)).unwrap_or(1024);
    for fd in 3..limit {
        // SAFETY: either, on a number that names no descriptor, only fails.
        match how {
            Disposal::OnExec => drop(unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) }),
            Disposal::Now => drop(unsafe { libc::close(fd) }),
        }
    }
}

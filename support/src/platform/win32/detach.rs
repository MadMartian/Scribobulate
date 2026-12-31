//! [`crate::detached`] on Windows: no handle and no console of ours, a process group of
//! its own, and out of the job this process is in.
//!
//! MEASURED (Windows 10 19045), in this order of preference. Leaving the job; where the
//! job refuses that, being started as a child of the desktop shell, which alone survives
//! both a job that ends its processes with it and `taskkill /T`, and is kept for that
//! case since security software may distrust a borrowed parent; and failing that, a plain
//! start.

use std::ffi::OsString;
use std::io;
use std::path::Path;

use super::environment::{self, CREATE_UNICODE_ENVIRONMENT};
use super::spawn;

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
const ERROR_ACCESS_DENIED: i32 = 5;

pub(crate) fn start(
    program: &Path,
    args: &[OsString],
    environment: &[(OsString, OsString)],
    show: Option<u16>,
) -> io::Result<()> {
    let args = args
        .iter()
        .map(|arg| {
            arg.to_str()
                .and_then(on_the_line)
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let block = environment::block(environment);
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_UNICODE_ENVIRONMENT;
    let start = |flags| spawn::start_with(program, &args, flags, Some(&block), show).map(drop);
    match start(flags | CREATE_BREAKAWAY_FROM_JOB) {
        // The job does not let its processes leave.
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED) => {
            spawn::start_from_the_shell(program, &args, flags, &block, show)
                .map(drop)
                .or_else(|_| start(flags))
        }
        started => started,
    }
}

/// `arg` as it goes on a command line: in quotes where it holds a blank, which a session's
/// name may. `None` for what quotes alone would not keep whole.
fn on_the_line(arg: &str) -> Option<String> {
    let has_blank = arg.contains([' ', '\t']);
    if arg.contains('"') || (has_blank && arg.ends_with('\\')) {
        None
    } else if arg.is_empty() || has_blank {
        Some(format!("\"{arg}\""))
    } else {
        Some(arg.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the test program, started by the test below, writes what it was started with.
    const TOLD: &str = "SCRIB_TEST_TOLD";

    /// TDD 32.34. This test program starts itself. Mutations: the command not passed on; its
    /// flag left out.
    #[test]
    fn the_show_command_reaches_the_program_started() {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetStartupInfoW(info: *mut [u32; 26]);
        }
        if let Some(told) = std::env::var_os(TOLD) {
            // `STARTUPINFOW` in words: its flags are the fifteenth, the command the next.
            let mut info = [0; 26];
            // SAFETY: 104 bytes, the size Windows defines.
            unsafe { GetStartupInfoW(&mut info) };
            std::fs::write(told, format!("{} {}.", info[15] & 1, info[16] & 0xffff)).unwrap();
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let this = std::env::current_exe().unwrap();
        let name = "platform::win32::detach::tests::the_show_command_reaches_the_program_started";
        for (show, expected) in [(None, "0 0."), (Some(4), "1 4.")] {
            let told = folder.path().join(format!("{show:?}"));
            let environment: Vec<_> = std::env::vars_os()
                .chain([(TOLD.into(), told.clone().into())])
                .collect();
            start(&this, &["--exact".into(), name.into()], &environment, show).unwrap();
            let began = std::time::Instant::now();
            let said = loop {
                match std::fs::read_to_string(&told) {
                    Ok(said) if said.ends_with('.') => break said,
                    _ => assert!(began.elapsed().as_secs() < 60, "it never ran"),
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            assert_eq!(said, expected);
        }
    }

    #[test]
    fn an_argument_with_a_blank_is_quoted_and_one_quotes_cannot_hold_is_refused() {
        assert_eq!(on_the_line("plain").as_deref(), Some("plain"));
        assert_eq!(on_the_line("Vet notes").as_deref(), Some("\"Vet notes\""));
        assert_eq!(on_the_line("").as_deref(), Some("\"\""));
        for bad in ["a\"b", "a b\\"] {
            assert_eq!(on_the_line(bad), None, "{bad:?}");
        }
    }
}

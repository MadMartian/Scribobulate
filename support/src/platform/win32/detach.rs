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
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use super::spawn;

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
const ERROR_ACCESS_DENIED: i32 = 5;

pub(crate) fn start(
    program: &Path,
    args: &[OsString],
    environment: &[(OsString, OsString)],
) -> io::Result<()> {
    let args = args
        .iter()
        .map(|arg| {
            arg.to_str()
                .filter(|arg| !arg.is_empty() && !arg.contains([' ', '\t', '"']))
                .map(str::to_owned)
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let block = environment_block(environment);
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_UNICODE_ENVIRONMENT;
    let start = |flags| spawn::start_with(program, &args, flags, Some(&block)).map(drop);
    match start(flags | CREATE_BREAKAWAY_FROM_JOB) {
        // The job does not let its processes leave.
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED) => {
            spawn::start_from_the_shell(program, &args, flags, &block)
                .map(drop)
                .or_else(|_| start(flags))
        }
        started => started,
    }
}

/// `name=value`, each ended by a NUL, and the whole ended by one more.
fn environment_block(environment: &[(OsString, OsString)]) -> Vec<u16> {
    let mut block = Vec::new();
    for (name, value) in environment {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

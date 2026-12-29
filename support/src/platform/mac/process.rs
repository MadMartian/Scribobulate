//! Where a running pid's executable is, via `libproc`'s `proc_pidpath`: a stable entry
//! point exported by `libSystem`, which every macOS binary links.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

/// The running `pid`'s executable, where the file is now, or `None` if there is no
/// such process or this account may not ask about it. On `None` the system's reason is
/// still the thread's last error (`std::io::Error::last_os_error`): callers read it.
pub fn executable_path(pid: libc::pid_t) -> Option<std::path::PathBuf> {
    // `libproc.h`'s own cap: `PROC_PIDPATHINFO_MAXSIZE` = 4 * `MAXPATHLEN`.
    const PROC_PIDPATHINFO_MAXSIZE: usize = 4 * 1024;

    unsafe extern "C" {
        fn proc_pidpath(
            pid: libc::c_int,
            buffer: *mut libc::c_void,
            buffersize: u32,
        ) -> libc::c_int;
    }

    let mut buf = [0u8; PROC_PIDPATHINFO_MAXSIZE];
    // SAFETY: `buf` is a valid, correctly-sized stack buffer that outlives the call;
    // `proc_pidpath` writes at most `buffersize` bytes into it and returns the number
    // of bytes actually written (<= 0 on failure), so the slice below never reads
    // past what the call itself just initialised.
    let len = unsafe { proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if len <= 0 {
        return None;
    }
    Some(OsStr::from_bytes(&buf[..len as usize]).into())
}

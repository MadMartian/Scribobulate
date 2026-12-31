//! What a running pid runs and where that is, via `libproc`'s `proc_pidpath`: a stable entry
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

/// The running `pid`'s executable basename, or `None` if `pid` does not exist, or
/// this process cannot inspect it. Both fold into "unknown" at every call site.
///
/// A process goes on running when its file is deleted, and `proc_pidpath` then fails with
/// `ENOENT` (measured; `ESRCH` once the process is gone). That is a copy left open while
/// another updated the application: its bundle is in the temporary folder, which macOS
/// clears. The name the kernel kept from its start is taken then.
pub fn executable_name(pid: u32) -> Option<String> {
    let pid = pid as libc::pid_t;
    if let Some(path) = executable_path(pid) {
        return path.file_name()?.to_str().map(str::to_string);
    }
    let file_is_gone = std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT);
    file_is_gone.then(|| name_at_start(pid)).flatten()
}

/// The file name `pid` was started from, of which the kernel keeps 32 bytes; `None` for a
/// process that has ended, reaped or not.
fn name_at_start(pid: libc::pid_t) -> Option<String> {
    // SAFETY: every field is a number or an array of them, for which zero is valid.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of_val(&info) as libc::c_int;
    // SAFETY: the buffer is `info`, of the size given, and is what this flavour fills.
    let got = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            std::ptr::addr_of_mut!(info).cast(),
            size,
        )
    };
    if got != size || info.pbi_status == libc::SZOMB {
        return None;
    }
    let name: Vec<u8> = info
        .pbi_name
        .iter()
        .map(|c| *c as u8)
        .take_while(|c| *c != 0)
        .collect();
    String::from_utf8(name).ok()
}

#[cfg(test)]
mod tests {
    use super::executable_name;

    #[test]
    fn a_pid_with_no_running_process_resolves_to_nothing() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("0")
            .spawn()
            .expect("spawn /bin/sleep");
        let pid = child.id();
        child.wait().expect("reap the child");
        assert_eq!(executable_name(pid), None);
    }

    #[test]
    fn a_live_process_resolves_to_its_own_executable_basename() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .expect("spawn /bin/sleep");
        let pid = child.id();
        assert_eq!(executable_name(pid).as_deref(), Some("sleep"));
        let _ = child.kill();
        let _ = child.wait();
    }
}

//! Whether the program at the other end of a pipe runs as administrator. Windows says so,
//! not the program: an ordinary one can say whatever an editor says.
//!
//! The caller opens the pipe at identification level ([`IDENTIFICATION`]), by which the
//! Manager learns who it is and can do nothing as it. A process ID would not do: it is
//! soon reused, and a pipe can be handed on. What an ordinary program can get of its
//! user's administrator token is of that same level, and Windows neither opens a pipe nor
//! writes to one for a thread that has taken it on.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};

/// `SECURITY_IDENTIFICATION`, for `security_qos_flags`.
pub(super) const IDENTIFICATION: u32 = 0x0001_0000;
const TOKEN_QUERY: u32 = 0x0008;
/// `TokenElevation`, whose answer is one number: not zero for an elevated token.
const TOKEN_ELEVATION: i32 = 20;

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThread() -> *mut c_void;
}

#[link(name = "advapi32")]
extern "system" {
    fn ImpersonateNamedPipeClient(pipe: *mut c_void) -> i32;
    fn RevertToSelf() -> i32;
    fn OpenThreadToken(
        thread: *mut c_void,
        access: u32,
        as_self: i32,
        token: *mut *mut c_void,
    ) -> i32;
    fn GetTokenInformation(
        token: *mut c_void,
        class: i32,
        information: *mut c_void,
        length: u32,
        needed: *mut u32,
    ) -> i32;
}

/// Whether whoever wrote what was last read from `pipe` is elevated. What cannot be found
/// out counts as not.
///
/// **An error means that this thread still goes by the caller's rights**: it must end, and
/// do nothing more.
pub(super) fn is_elevated(pipe: BorrowedHandle<'_>) -> io::Result<bool> {
    // SAFETY: the pipe is open for the call.
    if unsafe { ImpersonateNamedPipeClient(pipe.as_raw_handle()) } == 0 {
        log::debug!("who joined is not known: {}", io::Error::last_os_error());
        return Ok(false);
    }
    // Only the token is taken as the caller; what it says is read as ourselves.
    let token = token_of_this_thread();
    // SAFETY: takes nothing.
    if unsafe { RevertToSelf() } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(token
        .and_then(|token| elevation(&token))
        .unwrap_or_else(|e| {
            log::debug!("who joined is not known: {e}");
            false
        }))
}

fn token_of_this_thread() -> io::Result<OwnedHandle> {
    let mut token = std::ptr::null_mut();
    // SAFETY: the pseudo-handle needs no closing, and `token` is valid for the write. As
    // ourselves, since the caller need not be allowed to open it.
    if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a new handle that nothing else closes.
    Ok(unsafe { OwnedHandle::from_raw_handle(token) })
}

fn elevation(token: &OwnedHandle) -> io::Result<bool> {
    let (mut elevated, mut needed) = (0u32, 0);
    // SAFETY: the token is open for the call, and `elevated` has the length given.
    let read = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TOKEN_ELEVATION,
            (&raw mut elevated).cast(),
            size_of::<u32>() as u32,
            &mut needed,
        )
    };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(elevated != 0)
}

#[cfg(test)]
pub(super) mod testing {
    use super::*;

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
    }

    /// Whether this process is, asked of its own token.
    pub fn this_process_is_elevated() -> bool {
        let mut token = std::ptr::null_mut();
        // SAFETY: as in `token_of_this_thread`.
        let token = unsafe {
            assert_ne!(
                OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token),
                0
            );
            OwnedHandle::from_raw_handle(token)
        };
        elevation(&token).unwrap()
    }

    /// Whether Windows lets the caller of `pipe` be known, elevated or not.
    pub fn knows_the_caller(pipe: BorrowedHandle<'_>) -> bool {
        // SAFETY: the pipe is open for the call.
        let taken_on = unsafe { ImpersonateNamedPipeClient(pipe.as_raw_handle()) } != 0;
        let token = token_of_this_thread();
        // SAFETY: takes nothing.
        assert_ne!(unsafe { RevertToSelf() }, 0);
        taken_on && token.and_then(|token| elevation(&token)).is_ok()
    }

    /// Whether this thread goes by its process's rights.
    pub fn is_itself() -> bool {
        const ERROR_NO_TOKEN: i32 = 1008;
        token_of_this_thread().is_err_and(|e| e.raw_os_error() == Some(ERROR_NO_TOKEN))
    }
}

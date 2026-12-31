//! Windows: the event by which an installer asks the Manager to end.
//!
//! The user, the system and administrators may set it: an update for all users may have been
//! approved with an administrator's account that is not this user's.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use support::platform::win32::privacy::{with_private_security, SecurityAttributes};
use support::platform::win32::{wide, GetLastError};

const INFINITE: u32 = u32::MAX;
const WAIT_OBJECT_0: u32 = 0;

#[link(name = "kernel32")]
extern "system" {
    fn CreateEventW(
        security: *const SecurityAttributes,
        manual_reset: i32,
        signalled: i32,
        name: *const u16,
    ) -> *mut c_void;
    fn ResetEvent(event: *mut c_void) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
}

/// Call `asked`, on a thread of its own, each time the event is set.
pub(super) fn watch(asked: impl FnMut() + Send + 'static) -> io::Result<()> {
    watch_for(sessions::manager::LEAVE_EVENT, asked)
}

fn watch_for(name: &str, mut asked: impl FnMut() + Send + 'static) -> io::Result<()> {
    let event = unset_event(name)?;
    std::thread::Builder::new()
        .name("leave".into())
        .spawn(move || {
            // SAFETY: the handle is owned by this thread for the whole wait, and the reset.
            while unsafe { WaitForSingleObject(event.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0 {
                // Reset for the next: all who waited for this one have been woken.
                let reset = unsafe { ResetEvent(event.as_raw_handle()) };
                asked();
                if reset == 0 {
                    break;
                }
            }
        })?;
    Ok(())
}

/// The event `name`, new or another Manager's, and not set.
///
/// Nobody resets it after a request, and it lasts for as long as any Manager has it open.
/// So a frozen Manager kept it set, and each later one ended at once. A request from before
/// this Manager was there is not for it; those already waiting have been woken by then.
fn unset_event(name: &str) -> io::Result<OwnedHandle> {
    let name = wide(name);
    let (event, error) = with_private_security(|security| {
        // SAFETY: the name is NUL-terminated and outlives the call, as `security` does; the
        // error is read before anything else can change it. Manual reset, so that one set
        // wakes the Manager of every state folder.
        unsafe { (CreateEventW(security, 1, 0, name.as_ptr()), GetLastError()) }
    })?;
    if event.is_null() {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    // SAFETY: a new handle that nothing else closes, open for the call after it.
    let event = unsafe { OwnedHandle::from_raw_handle(event) };
    if unsafe { ResetEvent(event.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsHandle;
    use std::sync::mpsc;
    use std::time::Duration;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetEvent(event: *mut c_void) -> i32;
    }

    fn set(event: &OwnedHandle) {
        // SAFETY: the handle is open for the call.
        assert_ne!(unsafe { SetEvent(event.as_raw_handle()) }, 0);
    }

    /// Mutations: no reset; a reset without a request after it being heard.
    #[test]
    fn a_request_from_before_is_not_for_this_manager_and_the_next_one_is() {
        let name = format!(
            "Local\\com.extollit.scribobulate.test.leave-{}",
            std::process::id()
        );
        // What a frozen Manager holds.
        let held = unset_event(&name).unwrap();
        set(&held);
        let (tell, asked) = mpsc::channel();
        watch_for(&name, move || tell.send(()).unwrap()).unwrap();
        assert!(asked.recv_timeout(Duration::from_millis(300)).is_err());
        set(&held);
        assert!(asked.recv_timeout(Duration::from_secs(10)).is_ok());
    }

    /// An administrator who is not this user may set it, and no other user may. Mutation:
    /// the default security, which lets no other administrator in.
    #[test]
    fn administrators_may_ask_and_other_users_may_not() {
        let name = format!(
            "Local\\com.extollit.scribobulate.test.asks-{}",
            std::process::id()
        );
        let event = unset_event(&name).unwrap();
        let said = support::platform::win32::owner::testing::permissions(event.as_handle());
        let whose: Vec<_> = said.split(";;;").skip(1).map(|who| &who[..2]).collect();
        assert!(said.starts_with("D:P"), "{said}");
        assert_eq!(whose, ["US", "SY", "BA"], "{said}");
    }
}

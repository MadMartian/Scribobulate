//! Whose a named kernel object (a pipe, an event, a mutex) is: another user's program can
//! make one under a name of ours before we do. [`super::privacy::with_private_security`]
//! makes our own.

use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, BorrowedHandle};

use super::privacy::{current_user_sid, take_local_wide};

const SE_KERNEL_OBJECT: i32 = 6;
const OWNER_SECURITY_INFORMATION: u32 = 1;
/// The administrators' group, which owns what an elevated process of theirs makes.
const ADMINISTRATORS: &str = "S-1-5-32-544";

#[link(name = "advapi32")]
extern "system" {
    fn ConvertSidToStringSidW(sid: *mut c_void, text: *mut *mut u16) -> i32;
    fn GetSecurityInfo(
        object: *mut c_void,
        kind: i32,
        what: u32,
        owner: *mut *mut c_void,
        group: *mut *mut c_void,
        dacl: *mut *mut c_void,
        sacl: *mut *mut c_void,
        descriptor: *mut *mut c_void,
    ) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}

/// Whether the object belongs to this user, or to an administrator, who needs no trick.
pub fn is_trusted(object: BorrowedHandle<'_>) -> bool {
    owner(object).is_some_and(|owner| owner == ADMINISTRATORS || current_user_sid() == Some(owner))
}

fn owner(object: BorrowedHandle<'_>) -> Option<String> {
    let none: *mut *mut c_void = std::ptr::null_mut();
    let (mut sid, mut descriptor) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: the handle is open for the call, and both results are valid for the write.
    let error = unsafe {
        GetSecurityInfo(
            object.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut sid,
            none,
            none,
            none,
            &mut descriptor,
        )
    };
    if error != 0 {
        return None;
    }
    let mut text = std::ptr::null_mut();
    // SAFETY: `sid` points into `descriptor`, which is freed after it and once; the text is
    // a NUL-terminated string that the call allocated for us.
    unsafe {
        let converted = ConvertSidToStringSidW(sid, &mut text);
        LocalFree(descriptor);
        (converted != 0).then(|| take_local_wide(text))
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use super::*;

    const DACL_SECURITY_INFORMATION: u32 = 4;

    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor: *mut c_void,
            revision: u32,
            what: u32,
            text: *mut *mut u16,
            length: *mut u32,
        ) -> i32;
    }

    /// Who may do what with `object`, as Windows has it, in its own notation (SDDL), with
    /// `USER` for this user.
    pub fn permissions(object: BorrowedHandle<'_>) -> String {
        let none: *mut *mut c_void = std::ptr::null_mut();
        let (mut descriptor, mut text) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: as in `owner`.
        let said = unsafe {
            let error = GetSecurityInfo(
                object.as_raw_handle(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                none,
                none,
                none,
                none,
                &mut descriptor,
            );
            assert_eq!(error, 0);
            let converted = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                std::ptr::null_mut(),
            );
            LocalFree(descriptor);
            assert_ne!(converted, 0);
            take_local_wide(text)
        };
        let user = current_user_sid().unwrap();
        // Windows writes the computer's built-in administrator, account number 500, as `LA`.
        let said = if user.ends_with("-500") {
            said.replace(";;;LA)", ";;;USER)")
        } else {
            said
        };
        said.replace(&user, "USER")
    }

    /// Whether [`super::is_trusted`] would take an object that `owner` has.
    #[test]
    #[cfg(test)]
    fn what_this_process_makes_is_its_users() {
        use std::os::windows::io::AsHandle;
        let file = tempfile::tempfile().unwrap();
        // A file is no named object, and its owner is asked for in the same way.
        assert!(owner(file.as_handle()).is_some());
        assert!(is_trusted(file.as_handle()));
        // The system's own, which any user may open to read.
        let theirs = std::fs::File::open("C:\\Windows\\System32\\kernel32.dll").unwrap();
        assert!(!is_trusted(theirs.as_handle()));
    }
}

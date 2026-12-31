//! The user's own environment, as Explorer gives it to what it starts.

use std::ffi::{c_void, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

/// A program started with a [`block`] is told so by this flag.
pub(super) const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
const TOKEN_DUPLICATE: u32 = 0x0002;
const TOKEN_QUERY: u32 = 0x0008;

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
}

#[link(name = "userenv")]
extern "system" {
    fn CreateEnvironmentBlock(block: *mut *mut u16, token: *mut c_void, inherit: i32) -> i32;
    fn DestroyEnvironmentBlock(block: *mut u16) -> i32;
}

type Variables = Vec<(OsString, OsString)>;

/// `ours` laid over the variables the system and the user have set for every program: those
/// of ours stay, and what this process was started without is there again. `ours` alone
/// when Windows does not say.
pub(crate) fn of_the_user_with(ours: Variables) -> Variables {
    match of_the_user() {
        Ok(mut users) => {
            // Else what it starts would have to start itself again without them.
            if super::privacy::outranks_the_user() {
                users.retain(|(name, _)| !super::planted::is_a_librarys(name));
            }
            laid_over(users, ours)
        }
        Err(e) => {
            log::warn!("cannot read the user's environment: {e}");
            ours
        }
    }
}

/// Windows tells no names apart by case, and wants them in order.
///
/// An `XDG_` variable of `under` is left out: one the user has set since this process
/// started would give a session opened again another state folder, without what it is to
/// open and its recovery copies.
fn laid_over(under: Variables, over: Variables) -> Variables {
    let folded = |name: &OsString| name.to_string_lossy().to_uppercase();
    let mut all: std::collections::BTreeMap<_, _> = under
        .into_iter()
        .map(|variable| (folded(&variable.0), variable))
        .filter(|(name, _)| !name.starts_with("XDG_"))
        .collect();
    all.extend(
        over.into_iter()
            .map(|variable| (folded(&variable.0), variable)),
    );
    all.into_values().collect()
}

/// `name=value`, each ended by a NUL, and the whole ended by one more.
pub(super) fn block(environment: &[(OsString, OsString)]) -> Vec<u16> {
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

fn of_the_user() -> io::Result<Variables> {
    let mut token = std::ptr::null_mut();
    // SAFETY: the pseudo handle needs no closing, and `token` is valid for the write.
    let opened = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE,
            &mut token,
        )
    };
    if opened == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a new handle that nothing else closes.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut block = std::ptr::null_mut();
    // SAFETY: `block` is valid for the write, and the token open for the call. Nothing of
    // this process's environment is asked for.
    if unsafe { CreateEnvironmentBlock(&mut block, token.as_raw_handle(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: what the call made, read up to its end and freed once.
    unsafe {
        let variables = read(block);
        DestroyEnvironmentBlock(block);
        Ok(variables)
    }
}

/// # Safety
/// `block` holds strings that each end in a NUL, and one more NUL after the last.
unsafe fn read(mut block: *const u16) -> Variables {
    let mut variables = Vec::new();
    loop {
        let length = (0..).take_while(|&at| *block.add(at) != 0).count();
        if length == 0 {
            return variables;
        }
        let line = std::slice::from_raw_parts(block, length);
        // A name may begin with the sign itself.
        if let Some(at) = line.iter().skip(1).position(|&c| c == u16::from(b'=')) {
            let (name, value) = (&line[..=at], &line[at + 2..]);
            variables.push((OsString::from_wide(name), OsString::from_wide(value)));
        }
        block = block.add(length + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variables(all: &[(&str, &str)]) -> Variables {
        let owned = |&(name, value): &(&str, &str)| (name.into(), value.into());
        all.iter().map(owned).collect()
    }

    /// Mutations: this process's environment asked for with the user's; none read.
    #[test]
    fn the_users_environment_is_not_this_process_s() {
        let named = |all: &Variables, name: &str| {
            let is_it = |(n, _): &&(OsString, OsString)| n.eq_ignore_ascii_case(name);
            all.iter()
                .find(is_it)
                .map(|(_, v)| v.to_string_lossy().into_owned())
        };
        let users = of_the_user().unwrap();
        for name in ["PUBLIC", "HOMEDRIVE", "HOMEPATH", "USERPROFILE"] {
            assert!(
                named(&users, name).is_some_and(|value| !value.is_empty()),
                "{name}"
            );
        }
        // Cargo sets it for this process.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        assert_eq!(named(&users, "CARGO_MANIFEST_DIR"), None);
    }

    /// Mutations: the user's in place of ours; two of one name; an `XDG_` variable of
    /// the user's let through, or only one in capitals left out.
    #[test]
    fn ours_stay_whatever_their_case_and_the_rest_is_added() {
        let users = variables(&[
            ("Path", "theirs"),
            ("PUBLIC", "p"),
            ("Own", "o"),
            ("XDG_CONFIG_HOME", "theirs"),
            ("Xdg_Data_Home", "theirs"),
            ("XDG_STATE_HOME", "theirs"),
        ]);
        let ours = variables(&[("XDG_STATE_HOME", "s"), ("PATH", "ours")]);
        let expected = variables(&[
            ("Own", "o"),
            ("PATH", "ours"),
            ("PUBLIC", "p"),
            ("XDG_STATE_HOME", "s"),
        ]);
        assert_eq!(laid_over(users, ours), expected);
    }

    /// Mutations: a value cut at its second sign; a name that begins with one split there.
    #[test]
    fn a_block_is_read_to_its_end() {
        let block: Vec<u16> = "A=1\0B=x=y\0=C:=C:\\here\0E=\0\0".encode_utf16().collect();
        // SAFETY: it ends as said.
        let read = unsafe { read(block.as_ptr()) };
        let expected = variables(&[("A", "1"), ("B", "x=y"), ("=C:", "C:\\here"), ("E", "")]);
        assert_eq!(read, expected);
    }
}

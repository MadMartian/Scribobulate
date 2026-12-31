//! A folder where a private one belongs: whether it may be used.
//!
//! The name of the state folder comes from places any program of the user's may write to
//! (the environment, a junction). A process that runs as administrator must therefore not
//! open to the user what it finds there: it could be a folder that only administrators may
//! change, a program's own among them, which an ordinary program of the user's would then
//! rewrite.
//!
//! So an elevated process changes nothing. It opens the folder itself, never what a link
//! there leads to, and uses it only if it is private already. An ordinary process can do
//! no more to a folder than the user could: it follows a link, since a user may keep their
//! state elsewhere by one, and closes what it leads to. Either way everything is asked and
//! changed through the one handle.

use super::super::owner::{GetSecurityInfo, ADMINISTRATORS, OWNER_SECURITY_INFORMATION};
use super::*;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

const SYSTEM: &str = "S-1-5-18";
/// Whoever creates an entry in the folder, and whoever owns one: they stand for somebody
/// who could get there already.
const CREATOR_OWNER: &str = "S-1-3-0";
const OWNER_RIGHTS: &str = "S-1-3-4";

const READ_CONTROL: u32 = 0x0002_0000;
const WRITE_DAC: u32 = 0x0004_0000;
const FILE_LIST_DIRECTORY: u32 = 0x0001;
const FILE_READ_ATTRIBUTES: u32 = 0x0080;
/// Without it no folder is opened.
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
const ACCESS_DENIED_ACE_TYPE: u8 = 1;
const TOKEN_ELEVATION_TYPE_CLASS: u32 = 18;
const TOKEN_ELEVATION_TYPE_FULL: u32 = 2;

/// The head of an `ACL`.
#[repr(C)]
struct Acl {
    revision: u8,
    reserved: u8,
    size: u16,
    ace_count: u16,
    reserved_2: u16,
}

/// `ACCESS_ALLOWED_ACE`, up to where its SID begins.
#[repr(C)]
struct AllowedAce {
    kind: u8,
    flags: u8,
    size: u16,
    mask: u32,
    sid: u32,
}

#[link(name = "advapi32")]
extern "system" {
    fn SetSecurityInfo(
        object: *mut c_void,
        object_type: u32,
        info: u32,
        owner: *mut c_void,
        group: *mut c_void,
        dacl: *mut c_void,
        sacl: *mut c_void,
    ) -> u32;
    fn GetSecurityDescriptorDacl(
        descriptor: *mut c_void,
        present: *mut i32,
        acl: *mut *mut c_void,
        defaulted: *mut i32,
    ) -> i32;
    fn GetAce(acl: *mut c_void, index: u32, ace: *mut *mut c_void) -> i32;
}

/// Whether this process has rights that the user's ordinary programs lack: it runs as
/// administrator beside an ordinary half of the same sign-in. Not so with User Account
/// Control off, nor for the built-in Administrator, whose programs all have the same
/// rights. One that cannot be told is taken to have them.
pub(crate) fn outranks_the_user() -> bool {
    // A process keeps the rights it started with.
    static OUTRANKS: OnceLock<bool> = OnceLock::new();
    *OUTRANKS.get_or_init(|| elevation_type() == TOKEN_ELEVATION_TYPE_FULL)
}

/// What Windows says of this process's token: [`TOKEN_ELEVATION_TYPE_FULL`] for the one
/// with administrator rights of a pair. Where Windows does not say, that one is assumed.
fn elevation_type() -> u32 {
    let mut token: *mut c_void = std::ptr::null_mut();
    // SAFETY: a pseudo-handle that needs no closing, and a live out-parameter.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return TOKEN_ELEVATION_TYPE_FULL;
    }
    let mut kind = TOKEN_ELEVATION_TYPE_FULL;
    let mut length: u32 = 0;
    // SAFETY: a TOKEN_ELEVATION_TYPE is one DWORD, which is the room given; the token is
    // open, and closed once.
    unsafe {
        GetTokenInformation(
            token,
            TOKEN_ELEVATION_TYPE_CLASS,
            (&raw mut kind).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
            &mut length,
        );
        CloseHandle(token);
    }
    kind
}

/// The folders judged so far, each with why it is refused, if it is. Judged once: this
/// process keeps to what it found at its start.
static JUDGED: Mutex<Vec<(PathBuf, Option<String>)>> = Mutex::new(Vec::new());

fn judged() -> MutexGuard<'static, Vec<(PathBuf, Option<String>)>> {
    JUDGED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Note what `dir` was found to be, for [`is_usable_as`] and [`refused_folder`].
pub(super) fn note(dir: &Path, outcome: &io::Result<()>) {
    let why = match outcome {
        Ok(()) => None,
        // Nothing about a folder: there is none yet.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        // One that cannot be judged is refused as well.
        Err(e) => Some(e.to_string()),
    };
    let mut judged = judged();
    if judged.iter().all(|(known, _)| known != dir) {
        judged.push((dir.to_owned(), why));
    }
}

/// Whether what is in `dir` may be read and added to. One that is not there may be made.
pub(crate) fn is_usable(dir: &Path) -> bool {
    is_usable_as(dir, outranks_the_user())
}

fn is_usable_as(dir: &Path, elevated: bool) -> bool {
    if !elevated {
        return true;
    }
    let known = judged().iter().find(|(known, _)| known == dir).cloned();
    if let Some((_, why)) = known {
        return why.is_none();
    }
    let outcome = make_private(dir, true);
    note(dir, &outcome);
    outcome.map_or_else(|e| e.kind() == io::ErrorKind::NotFound, |()| true)
}

/// The first folder this process refused, and why.
pub(crate) fn refused_folder() -> Option<(PathBuf, String)> {
    judged()
        .iter()
        .find_map(|(dir, why)| Some((dir.clone(), why.clone()?)))
}

/// Have the folder at `dir` be private to the user, or say why it cannot be used.
pub(super) fn make_private(dir: &Path, elevated: bool) -> io::Result<()> {
    let access = READ_CONTROL | FILE_READ_ATTRIBUTES;
    let links = if elevated {
        FILE_FLAG_OPEN_REPARSE_POINT
    } else {
        0
    };
    let folder = OpenOptions::new()
        .access_mode(if elevated {
            access
        } else {
            // Its entries inherit the change, for which they have to be listed.
            access | WRITE_DAC | FILE_LIST_DIRECTORY
        })
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | links)
        .open(dir)?;
    let found = folder.metadata()?;
    if elevated && found.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(refused(dir, "it is a link to another place"));
    }
    // A file would take the permissions as well as a folder does.
    if !found.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    if !elevated {
        return tighten(&folder);
    }
    let user = current_user_sid().ok_or_else(|| io::Error::other("cannot tell who the user is"))?;
    match let_in(&folder, &user)? {
        None => Ok(()),
        Some(who) => Err(refused(
            dir,
            &format!("{who} may use it, and as administrator its permissions are left alone"),
        )),
    }
}

/// The folders called as `is_ours` says, where
/// [`create_administrators_directory`](super::create_administrators_directory) makes them,
/// that nobody but administrators and the system can change, move or replace. Others can
/// make one of such a name there, or a link; those are not among them.
pub(crate) fn administrators_directories(
    is_ours: impl Fn(&str) -> bool,
) -> io::Result<Vec<PathBuf>> {
    kept_for(&administrators_place()?, ADMINISTRATORS, is_ours)
}

/// The folders in `place`, called as `is_ours` says, that nobody but `owner`,
/// administrators and the system owns or may use.
fn kept_for(place: &Path, owner: &str, is_ours: impl Fn(&str) -> bool) -> io::Result<Vec<PathBuf>> {
    let is_kept = |dir: &Path| -> io::Result<bool> {
        let folder = OpenOptions::new()
            .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(dir)?;
        // No link is a folder.
        Ok(folder.metadata()?.is_dir() && let_in(&folder, owner)?.is_none())
    };
    Ok(std::fs::read_dir(place)?
        .flatten()
        .filter(|entry| entry.file_name().to_str().is_some_and(&is_ours))
        .map(|entry| entry.path())
        .filter(|dir| is_kept(dir).unwrap_or(false))
        .collect())
}

fn refused(dir: &Path, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("refusing the folder {}: {why}", dir.display()),
    )
}

/// Leave `folder` to this user, the system and administrators.
fn tighten(folder: &File) -> io::Result<()> {
    let (descriptor, _) = private_descriptor().map_err(io::Error::other)?;
    let mut acl: *mut c_void = std::ptr::null_mut();
    let (mut present, mut defaulted) = (0, 0);
    // SAFETY: `descriptor` is valid until it is freed, once and last; `acl` points into
    // it; the handle is open for the call.
    let error = unsafe {
        let got = GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl, &mut defaulted);
        let error = if got == 0 || present == 0 || acl.is_null() {
            None
        } else {
            // `PROTECTED_DACL_SECURITY_INFORMATION` is what severs the inherited ACEs;
            // `DACL_SECURITY_INFORMATION` alone would put ours beside the permissive ones.
            Some(SetSecurityInfo(
                folder.as_raw_handle(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                acl,
                std::ptr::null_mut(),
            ))
        };
        LocalFree(descriptor);
        error
    };
    match error {
        Some(0) => Ok(()),
        Some(error) => Err(io::Error::from_raw_os_error(error as i32)),
        // A folder given no list at all would be everybody's.
        None => Err(io::Error::other("the built descriptor carries no DACL")),
    }
}

/// Somebody other than `user`, the system and administrators who owns `folder` or may
/// do anything with it or with what is made in it.
fn let_in(folder: &File, user: &str) -> io::Result<Option<String>> {
    let (mut owner, mut descriptor) = (std::ptr::null_mut(), std::ptr::null_mut());
    let mut acl: *mut c_void = std::ptr::null_mut();
    // SAFETY: the handle is open for the call, and the results wanted are live.
    let error = unsafe {
        GetSecurityInfo(
            folder.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut acl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    let trusted = |who: &str| who == user || who == SYSTEM || who == ADMINISTRATORS;
    // SAFETY: `owner` and `acl` point into `descriptor`, which is freed after both and once.
    let stranger = unsafe {
        let stranger = match sid_text(owner) {
            Some(owner) if trusted(&owner) => stranger_in(acl.cast::<Acl>(), |who| {
                trusted(who) || who == CREATOR_OWNER || who == OWNER_RIGHTS
            }),
            owner => Some(owner.unwrap_or_else(|| "an unknown owner".into())),
        };
        LocalFree(descriptor);
        stranger
    };
    Ok(stranger)
}

/// The first in `acl` who is given something and is not `trusted`. An entry of a kind not
/// known here counts as one; a folder with no list at all is everybody's.
///
/// # Safety
/// `acl` must be null or point at a valid ACL.
unsafe fn stranger_in(acl: *mut Acl, trusted: impl Fn(&str) -> bool) -> Option<String> {
    if acl.is_null() {
        return Some("everybody".into());
    }
    (0..u32::from((*acl).ace_count)).find_map(|index| {
        let mut ace: *mut c_void = std::ptr::null_mut();
        if GetAce(acl.cast::<c_void>(), index, &mut ace) == 0 {
            return Some("somebody unknown".into());
        }
        let ace = ace.cast::<AllowedAce>();
        match (*ace).kind {
            ACCESS_DENIED_ACE_TYPE => None,
            ACCESS_ALLOWED_ACE_TYPE => match sid_text((&raw mut (*ace).sid).cast::<c_void>()) {
                Some(who) if trusted(&who) => None,
                who => Some(who.unwrap_or_else(|| "somebody unknown".into())),
            },
            _ => Some("somebody unknown".into()),
        }
    })
}

#[cfg(test)]
mod tests;

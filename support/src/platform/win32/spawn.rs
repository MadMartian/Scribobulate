//! Starting a program that inherits no handle of ours.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use super::{wide, CloseHandle};

/// `STARTUPINFOW`, of which only the size is set.
#[repr(C)]
pub struct StartupInfo {
    size: u32,
    reserved: [*mut c_void; 3],
    geometry_and_flags: [u32; 8],
    show_and_reserved: [u16; 2],
    handles: [*mut c_void; 4],
}

#[repr(C)]
struct ProcessInformation {
    process: *mut c_void,
    thread: *mut c_void,
    process_id: u32,
    thread_id: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateProcessW(
        application: *const u16,
        command_line: *mut u16,
        process_security: *const c_void,
        thread_security: *const c_void,
        inherit_handles: i32,
        flags: u32,
        environment: *const c_void,
        directory: *const u16,
        startup: *const StartupInfo,
        information: *mut ProcessInformation,
    ) -> i32;
}

const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
const PROC_THREAD_ATTRIBUTE_PARENT_PROCESS: usize = 0x0002_0000;
const PROCESS_CREATE_PROCESS: u32 = 0x0080;

/// `STARTUPINFOEXW`.
#[repr(C)]
struct ExtendedStartupInfo {
    startup: StartupInfo,
    attributes: *mut c_void,
}

#[link(name = "user32")]
extern "system" {
    fn GetShellWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(window: *mut c_void, process_id: *mut u32) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, process_id: u32) -> *mut c_void;
    fn InitializeProcThreadAttributeList(
        list: *mut c_void,
        count: u32,
        flags: u32,
        size: *mut usize,
    ) -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut c_void,
        flags: u32,
        attribute: usize,
        value: *const c_void,
        size: usize,
        previous: *mut c_void,
        returned: *mut usize,
    ) -> i32;
    fn DeleteProcThreadAttributeList(list: *mut c_void);
}

/// [`start_with`] as a child of the desktop shell's process, which puts the program in
/// the shell's job and process tree rather than this process's. The environment is still
/// the one given.
pub(super) fn start_from_the_shell(
    program: &Path,
    args: &[String],
    flags: u32,
    environment: &[u16],
) -> io::Result<OwnedHandle> {
    let mut shell_id = 0;
    // SAFETY: the window may be null, and `shell_id` is valid for the write.
    unsafe { GetWindowThreadProcessId(GetShellWindow(), &mut shell_id) };
    if shell_id == 0 {
        return Err(io::ErrorKind::NotFound.into());
    }
    // SAFETY: takes plain integers.
    let shell = unsafe { OpenProcess(PROCESS_CREATE_PROCESS, 0, shell_id) };
    if shell.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a new handle that nothing else closes.
    let shell = unsafe { OwnedHandle::from_raw_handle(shell) };

    let mut size = 0;
    // SAFETY: a null list asks only for the size.
    unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
    // In words, for the alignment the list needs.
    let mut list = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
    let attributes: *mut c_void = list.as_mut_ptr().cast();
    // SAFETY: `attributes` has the size just asked for.
    if unsafe { InitializeProcThreadAttributeList(attributes, 1, 0, &mut size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let parent: *mut c_void = shell.as_raw_handle();
    // SAFETY: `parent` outlives the list, as the call requires.
    let updated = unsafe {
        UpdateProcThreadAttribute(
            attributes,
            0,
            PROC_THREAD_ATTRIBUTE_PARENT_PROCESS,
            std::ptr::addr_of!(parent).cast(),
            std::mem::size_of::<*mut c_void>(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    let started = if updated == 0 {
        Err(io::Error::last_os_error())
    } else {
        create(
            program,
            args,
            flags | EXTENDED_STARTUPINFO_PRESENT,
            Some(environment),
            attributes,
        )
    };
    // SAFETY: initialised above, and deleted once.
    unsafe { DeleteProcThreadAttributeList(attributes) };
    started
}

/// Start `program` in its own folder with `args`, joined as they are: each is spelled for the
/// command line already.
///
/// Not `std::process::Command`, which lets the child inherit handles. MEASURED: Setup then
/// held this process's connection to GLib's session bus, so the bus never saw its last
/// client go, kept running from the folder being replaced, and every update waited its
/// full time limit and swapped files nobody had open.
pub fn start_inheriting_nothing(program: &Path, args: &[String]) -> io::Result<OwnedHandle> {
    start_with(program, args, 0, None)
}

/// [`start_inheriting_nothing`] with creation flags, and an environment block in place of
/// this process's.
pub(super) fn start_with(
    program: &Path,
    args: &[String],
    flags: u32,
    environment: Option<&[u16]>,
) -> io::Result<OwnedHandle> {
    create(program, args, flags, environment, std::ptr::null_mut())
}

/// `attributes` is an attribute list, with [`EXTENDED_STARTUPINFO_PRESENT`], or null.
fn create(
    program: &Path,
    args: &[String],
    flags: u32,
    environment: Option<&[u16]>,
    attributes: *mut c_void,
) -> io::Result<OwnedHandle> {
    let text = |path: &Path| path.to_str().map(wide).ok_or(io::ErrorKind::InvalidInput);
    let application = text(program)?;
    let directory = text(program.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let mut line = wide(&format!("\"{}\" {}", program.display(), args.join(" ")));
    let size = if attributes.is_null() {
        std::mem::size_of::<StartupInfo>()
    } else {
        std::mem::size_of::<ExtendedStartupInfo>()
    };
    let startup = ExtendedStartupInfo {
        startup: StartupInfo {
            size: size as u32,
            reserved: [std::ptr::null_mut(); 3],
            geometry_and_flags: [0; 8],
            show_and_reserved: [0; 2],
            handles: [std::ptr::null_mut(); 4],
        },
        attributes,
    };
    let mut started = ProcessInformation {
        process: std::ptr::null_mut(),
        thread: std::ptr::null_mut(),
        process_id: 0,
        thread_id: 0,
    };
    // SAFETY: every string is NUL-terminated and outlives the call, `line` is writable as
    // the API requires, and `startup` states its own size.
    let ok = unsafe {
        CreateProcessW(
            application.as_ptr(),
            line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            flags,
            environment.map_or(std::ptr::null(), |block| block.as_ptr().cast()),
            directory.as_ptr(),
            &startup.startup,
            &mut started,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both are new handles that nothing else closes.
    unsafe {
        CloseHandle(started.thread);
        Ok(OwnedHandle::from_raw_handle(started.process))
    }
}

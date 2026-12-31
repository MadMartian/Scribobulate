//! Starting a program that inherits no handle of ours.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use super::environment::{self, CREATE_UNICODE_ENVIRONMENT};
use super::{wide, CloseHandle};

/// `STARTUPINFOW`, of which only the size and the show command are set.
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
    show: Option<u16>,
) -> io::Result<OwnedHandle> {
    let mut shell_id = 0;
    // SAFETY: the window may be null, and `shell_id` is valid for the write.
    unsafe { GetWindowThreadProcessId(GetShellWindow(), &mut shell_id) };
    if shell_id == 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "the desktop is not running",
        ));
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
            show,
            attributes,
        )
    };
    // SAFETY: initialised above, and deleted once.
    unsafe { DeleteProcThreadAttributeList(attributes) };
    started
}

/// Have the desktop shell open `address`, which is not a file's, as its own child and with
/// its rights, in the program the user has for it. Not by this process, which looks up that program where any
/// other of the user's could have put one, and would give it our rights.
pub fn open_from_the_shell(address: &str) -> io::Result<()> {
    run_from_the_shell("url.dll,FileProtocolHandler", escaped(address))
}

/// [`open_from_the_shell`] for the file at `path`: that way does not find every name again
/// in a `file:` address (MEASURED: not `Dir%20%C3%BC`).
pub fn open_file_from_the_shell(path: &Path) -> io::Result<()> {
    // No name on Windows holds a quote.
    let path = path.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    run_from_the_shell("shell32.dll,ShellExec_RunDLL", format!("\"{path}\""))
}

fn run_from_the_shell(entry: &str, with: String) -> io::Result<()> {
    let system = std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
    let opener = Path::new(&system).join("System32\\rundll32.exe");
    let environment = environment::of_the_user_with(std::env::vars_os().collect());
    let args = [entry.to_owned(), with];
    start_from_the_shell(
        &opener,
        &args,
        CREATE_UNICODE_ENVIRONMENT,
        &environment::block(&environment),
        None,
    )
    .map(drop)
    .map_err(|e| {
        io::Error::other(format!(
            "with administrator rights the Windows desktop has to open it, which failed: {e}"
        ))
    })
}

/// `address` with what a command line does not keep whole, or an address does not have,
/// written as an address writes it.
fn escaped(address: &str) -> String {
    let mut escaped = String::with_capacity(address.len());
    for byte in address.bytes() {
        if byte.is_ascii_graphic() && byte != b'"' {
            escaped.push(char::from(byte));
        } else {
            escaped.push_str(&format!("%{byte:02X}"));
        }
    }
    escaped
}

/// Start `program` in its own folder with `args`, joined as they are: each is spelled for the
/// command line already.
///
/// Not `std::process::Command`, which lets the child inherit handles. MEASURED: Setup then
/// held this process's connection to GLib's session bus, so the bus never saw its last
/// client go, kept running from the folder being replaced, and every update waited its
/// full time limit and swapped files nobody had open.
///
/// It has the user's own environment under this process's: the Manager starts Setup, which
/// starts the application, and has few of the user's variables itself.
pub fn start_inheriting_nothing(program: &Path, args: &[String]) -> io::Result<OwnedHandle> {
    let environment = environment::of_the_user_with(std::env::vars_os().collect());
    let block = environment::block(&environment);
    start_with(
        program,
        args,
        CREATE_UNICODE_ENVIRONMENT,
        Some(&block),
        None,
    )
}

/// [`start_inheriting_nothing`] with creation flags, an environment block in place of that
/// one, and `show` for how its first window is to open.
pub(super) fn start_with(
    program: &Path,
    args: &[String],
    flags: u32,
    environment: Option<&[u16]>,
    show: Option<u16>,
) -> io::Result<OwnedHandle> {
    create(
        program,
        args,
        flags,
        environment,
        show,
        std::ptr::null_mut(),
    )
}

fn flags_for(show: Option<u16>) -> u32 {
    const STARTF_USESHOWWINDOW: u32 = 1;
    show.map_or(0, |_| STARTF_USESHOWWINDOW)
}

/// `attributes` is an attribute list, with [`EXTENDED_STARTUPINFO_PRESENT`], or null.
fn create(
    program: &Path,
    args: &[String],
    flags: u32,
    environment: Option<&[u16]>,
    show: Option<u16>,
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
            geometry_and_flags: [0, 0, 0, 0, 0, 0, 0, flags_for(show)],
            show_and_reserved: [show.unwrap_or(0), 0],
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Mutations: a blank or a quote left as it is, which would end the address; a percent
    /// sign escaped again.
    #[test]
    fn an_address_is_one_word_on_the_command_line() {
        assert_eq!(
            escaped("https://e.com/a b\"c?q=1,2&r=%20#\u{fc}"),
            "https://e.com/a%20b%22c?q=1,2&r=%20#%C3%BC"
        );
    }

    /// Set where this test program was started by the test below.
    const AGAIN: &str = "SCRIB_TEST_STARTS_SETUP";

    /// TDD 32.34. As the Manager, which lacks `PUBLIC`, starts Setup. Mutations: this
    /// process's environment alone; the user's alone.
    #[test]
    fn what_is_started_has_the_users_variables_and_this_process_s() {
        #[link(name = "kernel32")]
        extern "system" {
            fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
            fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
        }
        if std::env::var_os(AGAIN).is_some() {
            assert!(std::env::var_os("PUBLIC").is_none());
            let root = std::env::var("SystemRoot").unwrap();
            let shell = Path::new(&root).join("System32\\cmd.exe");
            let asks = format!("if defined PUBLIC if defined {AGAIN} exit 7");
            let args = ["/d".to_owned(), "/c".to_owned(), asks];
            let process = start_inheriting_nothing(&shell, &args).unwrap();
            let mut code = 0;
            // SAFETY: a live process handle, and `code` is valid for the write.
            unsafe {
                assert_eq!(WaitForSingleObject(process.as_raw_handle(), 20_000), 0);
                GetExitCodeProcess(process.as_raw_handle(), &mut code);
            }
            assert_eq!(code, 7);
            return;
        }
        let name = "platform::win32::spawn::tests::what_is_started_has_the_users_variables_and_this_process_s";
        let again = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env_remove("PUBLIC")
            .env(AGAIN, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&again.stdout);
        assert!(
            again.status.success() && said.contains("1 passed"),
            "{said}"
        );
    }
}

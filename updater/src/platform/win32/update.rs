//! "Update and Restart" on Windows: what is installed, and starting its installer.
//!
//! The other half is `packaging/windows/update.iss`, which waits for this copy to quit,
//! installs, and starts Scribobulate again. This module owns everything the two must agree
//! on: the command line, and three named events.
//!
//! This is the Windows half of [`crate::platform::update`], whose header is the contract.
//! What it means here:
//!
//! 1. [`LockedInstaller::start`] starts Setup, which shows nothing yet.
//! 2. [`Pending::state`] turns [`State::Ready`] once Setup has found this process and holds
//!    its own file against replacement.
//! 3. After [`Pending::proceed`] this process must end **with exit code 0**. Setup installs
//!    after no other, so a crash or a kill meanwhile changes nothing.
//!
//! # What the lock holds, and what it does not
//!
//! The file is open without write or delete sharing, so no process can write, rename or
//! delete it, nor rename a folder above it, between the check and Setup reading it. It is
//! started by the path its handle resolves to, so a link in the path it was opened by cannot
//! be turned elsewhere either. Setup takes its own hold before it reports ready, and this
//! one is kept until the process exits.
//!
//! None of it stops a program already running as this user: that can change a per-user
//! installation directly. What it guards against is everything with fewer rights than that.
//!
//! # An installation for all users
//!
//! Setup is started as this user all the same, with `/ALLUSERS`. It asks for the
//! administrator's approval itself, before [`State::Ready`], and what it asks for is this
//! same locked file. The elevated Setup it then starts installs; the first one, still
//! running as this user, starts the new copy. A refusal ends it with [`NOT_APPROVED`].
//!
//! An elevated copy never updates itself, whoever it is installed for: Setup would have no
//! ordinary user to go back to, and refuses. So [`can_update_itself`] is false there.

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use super::{privacy, wide, CloseHandle};
use crate::platform::update::{Failure, State};
use crate::{Host, SessionName};

/// The uninstall entry Setup writes: `AppId` in `scribobulate.iss`, plus Inno's suffix.
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\\
                             {7C4B9F2E-3A61-4D58-9E17-6B0D2F8A5C43}_is1";
/// The program, inside the installation folder.
const PROGRAM: &str = "bin\\scribobulate.exe";
/// The two events are `<this>.<pid>.<creation time>.ready` and `….cancel`.
const EVENT_PREFIX: &str = "Local\\com.extollit.scribobulate.update";

const FILE_SHARE_READ: u32 = 1;
const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
const RRF_RT_REG_SZ: u32 = 0x0000_0002;
const ERROR_ALREADY_EXISTS: i32 = 183;
const WAIT_OBJECT_0: u32 = 0;
const ASFW_ANY: u32 = u32::MAX;
/// Setup's end code when the approval it asked for was refused or not answered.
const NOT_APPROVED: i32 = 2;
/// Instead of an end code: Setup ended because another update of this installation is under
/// way. It says so by an event, as it cannot choose its own end code. No code of Setup's.
const ANOTHER_UPDATE: i32 = 1000;

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn GetProcessTimes(
        process: *mut c_void,
        created: *mut FileTime,
        ended: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
    fn CreateEventW(
        security: *const privacy::SecurityAttributes,
        manual_reset: i32,
        initially_set: i32,
        name: *const u16,
    ) -> *mut c_void;
    fn SetEvent(event: *mut c_void) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    fn GetFinalPathNameByHandleW(file: *mut c_void, out: *mut u16, len: u32, flags: u32) -> u32;
}

/// `STARTUPINFOW`, of which only the size is set.
#[repr(C)]
struct StartupInfo {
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
    fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn AllowSetForegroundWindow(pid: u32) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(
        root: isize,
        key: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
}

/// A version as its numbers, so two compare by value.
type Version = [u32; 3];

#[link(name = "shell32")]
extern "system" {
    fn IsUserAnAdmin() -> i32;
}

/// One string of the uninstall entry under `root`.
fn uninstall_entry(root: isize, value: &str) -> Option<String> {
    let (key, value) = (wide(UNINSTALL_KEY), wide(value));
    let mut data = vec![0u16; 1024];
    let mut size = (data.len() * 2) as u32;
    // SAFETY: the names are NUL-terminated and `data` holds `size` bytes. With
    // RRF_RT_REG_SZ only a string is accepted, and the result is always terminated.
    let status = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return None;
    }
    let len = data.iter().position(|&unit| unit == 0)?;
    String::from_utf16(&data[..len]).ok()
}

/// `1.4.0` as its numbers.
fn parse_version(text: &str) -> Option<Version> {
    let mut parts = text.split('.').map(|part| part.parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

/// The installation this process runs from.
struct Installation {
    /// The hive its uninstall entry is in.
    root: isize,
}

impl Installation {
    /// The installation whose program this process was started from: what Setup would
    /// replace. `None` for a copy moved elsewhere and a build run from its tree.
    fn of_this_process() -> Option<Self> {
        // The path this process was started by, which is what stays true after another
        // copy's update has moved the file it runs from aside.
        let running = std::env::current_exe().ok()?.canonicalize().ok()?;
        [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
            .into_iter()
            .find_map(|root| {
                let dir = uninstall_entry(root, "InstallLocation").filter(|dir| !dir.is_empty())?;
                let program = PathBuf::from(dir).join(PROGRAM);
                let same = program.canonicalize().is_ok_and(|path| path == running);
                same.then_some(Self { root })
            })
    }

    fn is_for_all_users(&self) -> bool {
        self.root == HKEY_LOCAL_MACHINE
    }
}

/// The version completely installed where this copy runs from, whatever version is running.
///
/// The uninstall entry says it, because Setup writes that last: after an installation cut
/// short it still names the old version. The program file cannot say it. Asked about the
/// path this process was started by, `GetFileVersionInfoW` answers from the program already
/// loaded, so a copy left open across an update would read its own version.
pub fn installed_version() -> Option<String> {
    let installed = Installation::of_this_process()?;
    let [major, minor, patch] = parse_version(&uninstall_entry(installed.root, "DisplayVersion")?)?;
    Some(format!("{major}.{minor}.{patch}"))
}

/// Is this process a copy our Setup installed, and so one it can replace?
pub fn can_update_itself(_host: &Host) -> bool {
    // SAFETY: takes nothing and only reads this process's token.
    let elevated = unsafe { IsUserAnAdmin() } != 0;
    !elevated && Installation::of_this_process().is_some()
}

/// A kernel handle this module owns.
struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: only constructed from a non-null handle this module created.
        unsafe { CloseHandle(self.0) };
    }
}

impl Handle {
    /// Is the event set, or the process ended?
    fn is_set(&self) -> bool {
        // SAFETY: a live event handle; a zero timeout never blocks.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

/// Create a named event only this user (and the system) may open. An event of that name
/// that exists already is refused: whoever made it could answer in Setup's place.
fn create_event(name: &str) -> io::Result<Handle> {
    let name = wide(name);
    privacy::with_private_security(|security| {
        // SAFETY: `security` and `name` are valid for the call.
        let raw = unsafe { CreateEventW(security, 1, 0, name.as_ptr()) };
        let error = io::Error::last_os_error();
        if raw.is_null() {
            return Err(error);
        }
        let event = Handle(raw);
        if error.raw_os_error() == Some(ERROR_ALREADY_EXISTS) {
            return Err(error);
        }
        Ok(event)
    })?
}

/// When this process was created, as Windows' own number. With the pid it names one process
/// for good, where a pid alone is soon reused.
fn creation_time() -> io::Result<u64> {
    let mut times: [FileTime; 4] = Default::default();
    let [created, ended, kernel, user] = &mut times;
    // SAFETY: the pseudo-handle needs no closing and the four out-parameters are live.
    if unsafe { GetProcessTimes(GetCurrentProcess(), created, ended, kernel, user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(u64::from(times[0].high) << 32 | u64::from(times[0].low))
}

/// Setup's command line, each part spelled as it goes on the line: fixed words, numbers and a
/// validated name, quoted when it holds a space (it holds no quote or backslash).
fn arguments(
    pid: u32,
    created: u64,
    wait_secs: u32,
    for_all_users: bool,
    instance: Option<&SessionName>,
) -> Vec<String> {
    let mut args: Vec<String> = [
        "/SILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/NOCANCEL",
        // Never let Setup close a copy: it closes them without asking about unsaved text.
        "/NOCLOSEAPPLICATIONS",
        "/SP-",
        "/SCRIBUPDATE=1",
    ]
    .map(str::to_owned)
    .into();
    args.push(format!("/SCRIBPID={pid}"));
    args.push(format!("/SCRIBSTARTED={created}"));
    args.push(format!("/SCRIBWAIT={wait_secs}"));
    if for_all_users {
        // No log: an elevated Setup would write it where this user could have prepared a
        // link to somewhere else.
        args.push("/ALLUSERS".to_owned());
    } else {
        args.push("/CURRENTUSER".to_owned());
        // A log in the temporary folder: a silent Setup that fails leaves no other trace.
        args.push("/LOG".to_owned());
    }
    if let Some(instance) = instance {
        let name = instance.shown();
        args.push(if name.contains(' ') {
            format!("/SCRIBINSTANCE=\"{name}\"")
        } else {
            format!("/SCRIBINSTANCE={name}")
        });
    }
    args
}

/// Start `program` in its own folder with `args`, joined as they are: each is spelled for the
/// command line already.
///
/// Not `std::process::Command`, which lets the child inherit handles. MEASURED: Setup then
/// held this process's connection to GLib's session bus, so the bus never saw its last
/// client go, kept running from the folder being replaced, and every update waited its
/// full time limit and swapped files nobody had open.
fn start_inheriting_nothing(program: &Path, args: &[String]) -> io::Result<Handle> {
    let text = |path: &Path| path.to_str().map(wide).ok_or(io::ErrorKind::InvalidInput);
    let application = text(program)?;
    let directory = text(program.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let mut line = wide(&format!("\"{}\" {}", program.display(), args.join(" ")));
    let startup = StartupInfo {
        size: std::mem::size_of::<StartupInfo>() as u32,
        reserved: [std::ptr::null_mut(); 3],
        geometry_and_flags: [0; 8],
        show_and_reserved: [0; 2],
        handles: [std::ptr::null_mut(); 4],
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
            0,
            std::ptr::null(),
            directory.as_ptr(),
            &startup,
            &mut started,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    drop(Handle(started.thread));
    Ok(Handle(started.process))
}

/// Start the program this process runs, with `args`, none of which holds a quote or ends in
/// a backslash. One may hold a space: a session's name can.
pub fn start_this_program(args: &[String]) -> io::Result<()> {
    let quoted: Vec<String> = args.iter().map(|arg| format!("\"{arg}\"")).collect();
    start_inheriting_nothing(&std::env::current_exe()?, &quoted).map(drop)
}

/// A downloaded installer nothing can replace while this is held.
pub struct LockedInstaller {
    file: File,
    path: PathBuf,
    for_all_users: bool,
}

/// Open `path` so that no process can write, rename or delete it until this is dropped.
/// Fails if any process has it open for writing.
pub fn lock_installer(path: &Path, _host: &Host) -> io::Result<LockedInstaller> {
    let file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    let path = final_path(&file)?;
    Ok(LockedInstaller {
        file,
        path,
        for_all_users: Installation::of_this_process().is_some_and(|i| i.is_for_all_users()),
    })
}

/// The path `file` is at, with every link on the way resolved. Local drives only.
fn final_path(file: &File) -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    // SAFETY: a live file handle, and `buffer` holds the length given.
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle().cast(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            0,
        )
    } as usize;
    if len == 0 || len >= buffer.len() {
        return Err(io::Error::last_os_error());
    }
    String::from_utf16(&buffer[..len])
        .ok()
        .and_then(|path| Some(PathBuf::from(path.strip_prefix("\\\\?\\")?)))
        .filter(|path| path.is_absolute())
        .ok_or_else(|| io::Error::other("the installer is not on a local drive"))
}

impl LockedInstaller {
    /// Start Setup. It waits up to `wait_secs` (1 to 3600) for this process to quit, then
    /// installs and starts `instance` again.
    pub fn start(self, instance: Option<&SessionName>, wait_secs: u32) -> Pending {
        Pending(self.launch(instance, wait_secs).map_err(|error| {
            log::warn!("the update's installer did not start: {error}");
            // Negative, so that Windows' own number is never taken for one of Setup's.
            -error.raw_os_error().unwrap_or(1).abs()
        }))
    }

    fn launch(self, instance: Option<&SessionName>, wait_secs: u32) -> io::Result<Launched> {
        let (pid, created) = (std::process::id(), creation_time()?);
        let name = format!("{EVENT_PREFIX}.{pid}.{created}");
        let ready = create_event(&format!("{name}.ready"))?;
        let cancel = create_event(&format!("{name}.cancel"))?;
        let busy = create_event(&format!("{name}.busy"))?;
        let args = arguments(pid, created, wait_secs, self.for_all_users, instance);
        Ok(Launched {
            setup: start_inheriting_nothing(&self.path, &args)?,
            ready,
            cancel,
            busy,
            _installer: self,
        })
    }
}

impl Read for LockedInstaller {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read(buffer)
    }
}

/// What an end code means. Besides a refused approval, every code this process can still
/// see is Setup declining, out of time, or not starting, and none of those has a remedy of
/// its own. What goes wrong later, Setup tells the copy it starts (`--update-failed=`).
pub fn explain(code: i32) -> Failure {
    match code {
        NOT_APPROVED => Failure::Approval,
        ANOTHER_UPDATE => Failure::AnotherUpdate,
        _ => Failure::Failed,
    }
}

/// A Setup waiting for this process to quit, or the error it failed to start with.
/// **Dropping it cancels the update.**
pub struct Pending(Result<Launched, i32>);

struct Launched {
    setup: Handle,
    ready: Handle,
    cancel: Handle,
    busy: Handle,
    _installer: LockedInstaller,
}

impl Pending {
    pub fn state(&self) -> State {
        let launched = match &self.0 {
            Ok(launched) => launched,
            Err(code) => return State::Ended(*code),
        };
        if launched.setup.is_set() {
            if launched.busy.is_set() {
                return State::Ended(ANOTHER_UPDATE);
            }
            let mut code = 0;
            // SAFETY: a live process handle and out-parameter.
            let known = unsafe { GetExitCodeProcess(launched.setup.0, &mut code) } != 0;
            State::Ended(if known { code as i32 } else { -1 })
        } else if launched.ready.is_set() {
            State::Ready
        } else {
            State::Waiting
        }
    }

    pub fn cancel(self) {}

    /// Let Setup go on, and the new copy come to the front, which only the application in
    /// front can allow. If Setup is no longer waiting, cancels instead.
    pub fn proceed(self) -> Result<(), State> {
        let state = self.state();
        if state != State::Ready {
            return Err(state);
        }
        // Setup shows its progress window from a process of its own, whose pid is not known
        // here, and it starts the new copy: so any process may take the front once.
        // SAFETY: no pointers; a refusal costs only the window order.
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        // Not dropped, which would cancel. The process is ending, and Windows then closes
        // the handles; the installer stays locked until it does.
        std::mem::forget(self);
        Ok(())
    }
}

impl Drop for Launched {
    fn drop(&mut self) {
        // SAFETY: a live event handle this struct owns.
        unsafe { SetEvent(self.cancel.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scrib-update-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch folder");
        dir
    }

    #[test]
    fn a_locked_installer_cannot_be_written_renamed_or_deleted() {
        let dir = scratch("lock");
        let file = dir.join("setup.exe");
        std::fs::write(&file, b"checked").expect("write");
        let other = dir.join("other.exe");
        std::fs::write(&other, b"planted").expect("write");
        let lock = lock_installer(&file, &crate::testing::host()).expect("lock");

        assert!(File::options().write(true).open(&file).is_err(), "written");
        assert!(std::fs::remove_file(&file).is_err(), "deleted");
        assert!(
            std::fs::rename(&file, dir.join("away.exe")).is_err(),
            "renamed"
        );
        assert!(std::fs::rename(&other, &file).is_err(), "replaced");
        let moved = dir.with_extension("moved");
        assert!(std::fs::rename(&dir, &moved).is_err(), "folder renamed");
        assert_eq!(std::fs::read(&file).expect("read"), b"checked");

        drop(lock);
        // The control: the same acts succeed once it is let go.
        std::fs::rename(&other, &file).expect("replace after release");
        std::fs::remove_dir_all(&dir).expect("tidy");
    }

    #[test]
    fn a_file_someone_is_writing_is_not_locked() {
        let dir = scratch("writer");
        let file = dir.join("setup.exe");
        let writer = File::create(&file).expect("create");
        assert!(lock_installer(&file, &crate::testing::host()).is_err());
        drop(writer);
        assert!(lock_installer(&file, &crate::testing::host()).is_ok());
        std::fs::remove_dir_all(&dir).expect("tidy");
    }

    #[test]
    fn an_event_name_already_taken_is_refused() {
        let name = format!("{EVENT_PREFIX}.test.{}.taken", std::process::id());
        let first = create_event(&name).expect("first");
        assert!(create_event(&name).is_err(), "a second maker was accepted");
        drop(first);
        assert!(create_event(&name).is_ok(), "the name was not released");
    }

    #[test]
    fn the_command_line_is_the_one_setup_reads() {
        let args = arguments(12, 34, 3600, false, None);
        assert!(args.contains(&"/NOCLOSEAPPLICATIONS".to_owned()));
        assert_eq!(
            args[6..],
            [
                "/SCRIBUPDATE=1",
                "/SCRIBPID=12",
                "/SCRIBSTARTED=34",
                "/SCRIBWAIT=3600",
                "/CURRENTUSER",
                "/LOG",
            ]
        );
        let work = crate::testing::host().session("Work").expect("valid");
        let named = arguments(12, 34, 3600, true, Some(&work));
        assert_eq!(named[10..], ["/ALLUSERS", "/SCRIBINSTANCE=Work"]);
        // Unquoted, Setup would take only the first word for the name.
        let spaced = crate::testing::host().session("Vet notes").expect("valid");
        assert_eq!(
            arguments(12, 34, 3600, true, Some(&spaced))[11],
            "/SCRIBINSTANCE=\"Vet notes\""
        );

        // The switches, and the names both sides derive, are spelled the same in Setup.
        let setup = include_str!("../../../../packaging/windows/update.iss");
        for word in [
            "SCRIBUPDATE",
            "SCRIBPID",
            "SCRIBSTARTED",
            "SCRIBWAIT",
            "SCRIBINSTANCE",
        ] {
            assert!(
                setup.contains(&format!("'{word}")) || setup.contains(&format!("param:{word}|")),
                "{word}"
            );
        }
        assert!(setup.contains(&format!("'{EVENT_PREFIX}.'")));
        // Bare, the word would be found in a session's name too, and the update refused.
        assert_eq!(setup.matches("'SPAWNWND'").count(), 0, "searched for bare");
        assert_eq!(setup.matches("Pos('/SPAWNWND=',").count(), 2);
        // Quoted anywhere, a second switch is still counted.
        let unquoted = setup.find("StringChangeEx(Switches, '\"', '', True);");
        assert!(unquoted.is_some() && unquoted < setup.find("Pos('/SPAWNWND=',"));
        for event in [".ready", ".cancel", ".busy"] {
            assert!(setup.contains(&format!("Names + '{event}'")), "{event}");
        }
        let id = UNINSTALL_KEY.rsplit('\\').next().expect("a key");
        assert!(setup.contains(id), "{id}");
    }

    /// Where the copy started below leaves the arguments it was given.
    const TOLD: &str = "UPDATER_TEST_ARGUMENTS";
    /// The argument with a space in it, which the harness takes as a test to skip.
    const SPACED_SKIP: &str = "--skip=Vet notes";

    /// Not a test of its own: what the copy started below does.
    #[test]
    fn the_copy_that_is_started_again() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        // Only the copy started below has this: the variable is set in the test program
        // too, where this runs as a test like any other.
        if !args.iter().any(|arg| arg == SPACED_SKIP) {
            return;
        }
        if let Some(told) = std::env::var_os(TOLD) {
            let whole = Path::new(&told).with_extension("part");
            std::fs::write(&whole, args.join("\n")).expect("written");
            std::fs::rename(whole, told).expect("renamed");
        }
    }

    /// TDD 32.18, for a session whose name holds a space. Mutation: join them unquoted.
    #[test]
    fn a_copy_started_again_gets_each_argument_whole() {
        let folder = tempfile::tempdir().expect("a folder");
        let told = folder.path().join("told");
        // The test harness takes a name to skip as the application takes a session's.
        let args = [
            "--exact",
            "platform::win32::update::tests::the_copy_that_is_started_again",
            SPACED_SKIP,
        ]
        .map(str::to_owned);
        std::env::set_var(TOLD, &told);
        let started = start_this_program(&args);
        std::env::remove_var(TOLD);
        started.expect("start");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !told.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let got = std::fs::read_to_string(&told).expect("the copy ran");
        assert_eq!(got.lines().collect::<Vec<_>>(), args);
    }

    #[test]
    fn a_started_program_reports_its_exit_code() {
        let root = std::env::var("SystemRoot").expect("SystemRoot");
        let shell = Path::new(&root).join("System32\\cmd.exe");
        let args = ["/d", "/c", "exit", "7"].map(str::to_owned);
        let process = start_inheriting_nothing(&shell, &args).expect("start");
        // SAFETY: a live process handle.
        assert_eq!(
            unsafe { WaitForSingleObject(process.0, 20_000) },
            WAIT_OBJECT_0
        );
        let mut code = 0;
        // SAFETY: as above.
        unsafe { GetExitCodeProcess(process.0, &mut code) };
        assert_eq!(code, 7);
        let size = std::mem::size_of::<StartupInfo>();
        assert_eq!(size, 104, "STARTUPINFOW on x64");
    }

    #[test]
    fn what_setup_ends_with_is_told_apart() {
        assert_eq!(explain(2), Failure::Approval);
        assert_eq!(explain(ANOTHER_UPDATE), Failure::AnotherUpdate);
        for other in [-1, 0, 1, 5, 7] {
            assert_eq!(explain(other), Failure::Failed, "{other}");
        }
    }

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(parse_version("1.4.0"), Some([1, 4, 0]));
        assert!(parse_version("1.10.0") > parse_version("1.9.9"));
        for bad in ["", "1.4", "1.4.0.1", "1.4.x", "1.4.0-rc1"] {
            assert_eq!(parse_version(bad), None, "{bad:?}");
        }
    }

    /// A build run from its tree is never replaced by Setup.
    #[test]
    fn a_test_binary_cannot_update_itself() {
        assert!(!can_update_itself(&crate::testing::host()));
    }
}

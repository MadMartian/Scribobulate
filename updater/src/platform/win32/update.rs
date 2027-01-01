//! "Update and Restart" on Windows: what is installed, and starting its installer.
//!
//! The other half is `packaging/windows/update.iss`, which waits for the program that
//! started it, the session manager, to end, installs, and starts Scribobulate again. This
//! module owns everything the two must agree on: the command line, and three named events.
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
//! # A copy that runs as administrator
//!
//! Its Setup is elevated from the beginning, whoever the copy is installed for, so nobody is
//! asked for approval, and there is no ordinary user for whom a new copy could be started.
//! Setup is told so with `/SCRIBNOSTART=1`: it starts nothing, and says in a message how the
//! update ended. Without that switch an elevated Setup refuses.

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, IntoRawHandle};
use std::path::{Path, PathBuf};

use super::{privacy, wide, CloseHandle};
use crate::platform::update::{Failure, State};
use crate::{Host, SessionName};
use support::platform::win32::spawn;
#[cfg(test)]
use support::platform::win32::spawn::StartupInfo;

/// The uninstall entry Setup writes: `AppId` in `scribobulate.iss`, plus Inno's suffix.
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\\
                             {7C4B9F2E-3A61-4D58-9E17-6B0D2F8A5C43}_is1";
/// The programs of an installation that start its updates, inside its folder: the session
/// Manager, and the application.
const PROGRAMS: [&str; 2] = ["bin\\scrib-manager.exe", "bin\\scribobulate.exe"];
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

#[link(name = "kernel32")]
extern "system" {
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
        Self::of(&running, |root| uninstall_entry(root, "InstallLocation"))
    }

    /// The one `running` belongs to, of those whose folders `folder` gives. An entry that
    /// only an administrator can write comes first: any program can write the user's own, and
    /// by one that names a folder of all users have an elevated Setup go by it.
    fn of(running: &Path, folder: impl Fn(isize) -> Option<String>) -> Option<Self> {
        [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
            .into_iter()
            .find_map(|root| {
                let dir = folder(root).filter(|dir| !dir.is_empty())?;
                let same = PROGRAMS.iter().any(|program| {
                    PathBuf::from(&dir)
                        .join(program)
                        .canonicalize()
                        .is_ok_and(|path| path == running)
                });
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
    Installation::of_this_process().is_some()
}

/// Does this process run as administrator? So does the Setup it starts, whose own question
/// this is.
///
/// Not the same as `support::privatedir::outranks_the_user`: with User Account Control off
/// this is true of every program of an administrator's. Setup sees no more than this either,
/// and refuses an update where it is elevated and was not told to start nothing.
pub fn is_elevated() -> bool {
    // SAFETY: takes nothing and only reads this process's token.
    unsafe { IsUserAnAdmin() != 0 }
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

/// Create a named event only this user (and the system) may open, or for an `elevated`
/// process only administrators. An event of that name that exists already is refused:
/// whoever made it could answer in Setup's place.
fn create_event(name: &str, elevated: bool) -> io::Result<Handle> {
    let name = wide(name);
    let create = |security: &privacy::SecurityAttributes| {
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
    };
    // Setup is elevated then too, and an ordinary program that said `ready` for it would
    // have every session closed for nothing.
    if elevated {
        privacy::with_administrators_security(create)?
    } else {
        privacy::with_private_security(create)?
    }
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
    elevated: bool,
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
    let whose = if for_all_users {
        "/ALLUSERS"
    } else {
        "/CURRENTUSER"
    };
    args.push(whose.to_owned());
    if elevated {
        args.push("/SCRIBNOSTART=1".to_owned());
    }
    // A log in the temporary folder: a silent Setup that fails leaves no other trace. But
    // none from an elevated one, which would write it where an ordinary program could have
    // prepared a link to somewhere else.
    if !for_all_users && !elevated {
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

/// [`spawn::start_inheriting_nothing`], holding the process as this module does.
fn start_inheriting_nothing(program: &Path, args: &[String]) -> io::Result<Handle> {
    let process = spawn::start_inheriting_nothing(program, args)?;
    Ok(Handle(process.into_raw_handle()))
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

    fn arguments(
        &self,
        pid: u32,
        created: u64,
        wait_secs: u32,
        instance: Option<&SessionName>,
    ) -> Vec<String> {
        let (all, elevated) = (self.for_all_users, is_elevated());
        arguments(pid, created, wait_secs, all, elevated, instance)
    }

    fn launch(self, instance: Option<&SessionName>, wait_secs: u32) -> io::Result<Launched> {
        let (pid, created) = (std::process::id(), creation_time()?);
        let name = format!("{EVENT_PREFIX}.{pid}.{created}");
        let event = |what| create_event(&format!("{name}.{what}"), is_elevated());
        let (ready, cancel, busy) = (event("ready")?, event("cancel")?, event("busy")?);
        let args = self.arguments(pid, created, wait_secs, instance);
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

/// Let Setup's progress window, and the copy it starts, come to the front.
pub fn pass_front() {
    // Setup shows its window from a process of its own, whose pid is not known here, and it
    // starts the new copy: so any process may take the front once.
    // SAFETY: no pointers; a refusal costs only the window order.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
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

    /// Let Setup go on. If it is no longer waiting, cancels instead.
    pub fn proceed(self) -> Result<(), State> {
        let state = self.state();
        if state != State::Ready {
            return Err(state);
        }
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
        let first = create_event(&name, false).expect("first");
        assert!(create_event(&name, false).is_err(), "a second maker taken");
        drop(first);
        assert!(create_event(&name, false).is_ok(), "the name was not freed");
    }

    /// TDD 33.22. Only an elevated process may give an event the label, so in an ordinary one
    /// this is the ordinary half. Mutations: the user let at the events of an elevated update;
    /// kept from those of an ordinary one, whose Setup could not answer.
    #[test]
    fn an_ordinary_program_cannot_answer_in_an_elevated_setups_place() {
        use std::os::windows::io::BorrowedHandle;
        let allowed = |elevated| {
            let name = format!("{EVENT_PREFIX}.test.{}.whose", std::process::id());
            let event = create_event(&name, elevated).expect("the event");
            // SAFETY: open until `event` is dropped, after the call.
            let handle = unsafe { BorrowedHandle::borrow_raw(event.0) };
            support::platform::win32::owner::testing::permissions(handle)
        };
        assert!(allowed(false).contains(";;;USER)"));
        if is_elevated() {
            assert!(!allowed(true).contains(";;;USER)"), "{}", allowed(true));
        } else {
            let limb = "33.22, the events of an elevated update";
            support::testsymlink::skipped(limb, "this process is not elevated");
        }
    }

    /// TDD 33.22. Mutation: the user's own entry asked first, which any program can write.
    #[test]
    fn a_folder_of_all_users_is_no_single_users_whatever_their_entry_says() {
        let dir = scratch("whose");
        std::fs::create_dir(dir.join("bin")).expect("bin");
        let program = dir.join(PROGRAMS[0]);
        std::fs::write(&program, b"").expect("write");
        let running = program.canonicalize().expect("it is there");
        let shown = dir.to_str().map(str::to_owned);
        let both = Installation::of(&running, |_| shown.clone()).expect("found");
        assert!(both.is_for_all_users());
        let users = |root| shown.clone().filter(|_| root == HKEY_CURRENT_USER);
        let one = Installation::of(&running, users).expect("found");
        assert!(!one.is_for_all_users());
        assert!(Installation::of(&running, |_| None).is_none());
        std::fs::remove_dir_all(&dir).expect("tidy");
    }

    /// TDD 33.22, 33.23. Asked of another program, so that neither answer is ours. It finds
    /// "never" in an elevated process alone and "always" in an ordinary one. Mutations:
    /// `is_elevated` turned round; the switch always given, or never.
    #[test]
    fn setup_is_told_to_start_nothing_where_windows_calls_this_process_elevated() {
        let root = std::env::var("SystemRoot").expect("SystemRoot");
        let whoami = Path::new(&root).join("System32\\whoami.exe");
        let told = std::process::Command::new(whoami)
            .args(["/groups", "/fo", "csv"])
            .output()
            .expect("whoami");
        let groups = String::from_utf8_lossy(&told.stdout).into_owned();
        assert!(groups.contains("S-1-16-"), "the control: {groups}");
        // The integrity levels High and System.
        let own = ["S-1-16-12288", "S-1-16-16384"]
            .iter()
            .any(|level| groups.contains(level));
        assert_eq!(is_elevated(), own);
        let dir = scratch("nostart");
        let file = dir.join("setup.exe");
        std::fs::write(&file, b"checked").expect("write");
        let mut lock = lock_installer(&file, &crate::testing::host()).expect("lock");
        for all in [false, true] {
            lock.for_all_users = all;
            let args = lock.arguments(12, 34, 3600, None);
            assert_eq!(args.contains(&"/SCRIBNOSTART=1".to_owned()), own);
        }
        drop(lock);
        std::fs::remove_dir_all(&dir).expect("tidy");
    }

    #[test]
    fn the_command_line_is_the_one_setup_reads() {
        let args = arguments(12, 34, 3600, false, false, None);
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
        let named = arguments(12, 34, 3600, true, false, Some(&work));
        assert_eq!(named[10..], ["/ALLUSERS", "/SCRIBINSTANCE=Work"]);
        // Unquoted, Setup would take only the first word for the name.
        let spaced = crate::testing::host().session("Vet notes").expect("valid");
        assert_eq!(
            arguments(12, 34, 3600, true, false, Some(&spaced))[11],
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
            "SCRIBNOSTART",
        ] {
            assert!(
                setup.contains(&format!("'{word}")) || setup.contains(&format!("param:{word}|")),
                "{word}"
            );
        }
        assert!(setup.contains(&format!("'{EVENT_PREFIX}.'")));
        // Bare, the word would be found in a session's name too, and the update refused.
        assert_eq!(setup.matches("'SPAWNWND'").count(), 0, "searched for bare");
        assert_eq!(setup.matches("Pos('/SPAWNWND=',").count(), 3);
        // Quoted anywhere, a second switch is still counted.
        let unquoted = setup.find("StringChangeEx(Result, '\"', '', True);");
        assert!(unquoted.is_some() && unquoted < setup.find("Pos('/SPAWNWND=',"));
        for event in [".ready", ".cancel", ".busy"] {
            assert!(setup.contains(&format!("Names + '{event}'")), "{event}");
        }
        let id = UNINSTALL_KEY.rsplit('\\').next().expect("a key");
        assert!(setup.contains(id), "{id}");
    }

    /// An elevated Setup is told to start nothing, and writes no log, whoever the copy is
    /// for. An ordinary one is never told so: it would refuse. Mutations: the switch or the
    /// log decided by whom the copy is for alone.
    #[test]
    fn only_an_elevated_setup_is_told_to_start_nothing() {
        for (all, whose) in [(false, "/CURRENTUSER"), (true, "/ALLUSERS")] {
            let args = arguments(12, 34, 3600, all, true, None);
            assert_eq!(args[10..], [whose, "/SCRIBNOSTART=1"]);
            let args = arguments(12, 34, 3600, all, false, None);
            assert!(!args.iter().any(|arg| arg.contains("NOSTART")), "{args:?}");
        }
    }

    /// Setup says how it ended wherever it starts nothing, although the command line has
    /// `/SUPPRESSMSGBOXES`. Mutation: a message that switch silences.
    #[test]
    fn a_setup_that_starts_nothing_says_how_it_ended() {
        let setup = include_str!("../../../../packaging/windows/update.iss");
        let body = |name: &str| {
            let from = setup.split(name).nth(1).expect("the procedure");
            from.split("\nend;").next().unwrap_or_default().to_owned()
        };
        let tell = body("procedure UpdTell(");
        assert_eq!(tell.matches("MsgBox(").count(), 2);
        assert!(!tell.contains("SuppressibleMsgBox("));
        // What it says is left is true where the old files could not be kept.
        assert!(tell.contains("if UndoUnkept then"));
        // Ahead of what starts the copy.
        let start = body("procedure UpdStart(");
        let told = start.find("UpdTell(Reason);").expect("the message");
        assert!(told < start.find("ExecAsOriginalUser(").expect("the start"));
    }

    /// The session manager starts Setup and is the process it waits for. Mutation: the
    /// comparison gone from `UpdIsOurProgram`, or its name for the program another.
    #[test]
    fn setup_waits_for_the_session_manager_as_it_does_for_an_editor() {
        let setup = include_str!("../../../../packaging/windows/update.iss");
        let names = include_str!("../../../../packaging/windows/scribobulate.iss");
        let body = setup
            .split("function UpdIsOurProgram(")
            .nth(1)
            .and_then(|rest| rest.split("\nend;").next())
            .expect("the check of the process");
        for program in [
            r"Dir + '\bin\{#AppExeName}')",
            r"Dir + '\bin\{#ManagerExeName}')",
        ] {
            let compared = format!("(CompareText(Image, {program} = 0)");
            assert!(body.contains(&compared), "{compared}");
        }
        assert!(setup.contains("Result := UpdIsOurProgram(UpdImageOf(H), UpdDir);"));
        let program = PROGRAMS[0].rsplit('\\').next().expect("a name");
        assert!(names.contains(&format!("#define ManagerExeName \"{program}\"")));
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

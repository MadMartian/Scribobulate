//! What the tests of the Manager need of Windows, and what is true there alone.

use super::*;
use std::ffi::c_void;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;

use support::platform::win32::wide;

pub(super) const EDITOR: &str = "editor.exe";

const PROCESS_TERMINATE: u32 = 0x0001;
const PROCESS_SUSPEND_RESUME: u32 = 0x0800;
const SYNCHRONIZE: u32 = 0x0010_0000;
const WAIT_TIMEOUT: u32 = 258;
const CREATE_SUSPENDED: u32 = 0x0000_0004;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DELETE: u32 = 0x0001_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const EVENT_MODIFY_STATE: u32 = 0x0002;
const JOB_EXTENDED_LIMITS: i32 = 9;
const JOB_KILL_ON_CLOSE: u32 = 0x2000;

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
    fn SetInformationJobObject(
        job: *mut c_void,
        class: i32,
        information: *const c_void,
        size: u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn SetEvent(event: *mut c_void) -> i32;
}

#[link(name = "ntdll")]
extern "system" {
    fn NtSuspendProcess(process: *mut c_void) -> i32;
    fn NtResumeProcess(process: *mut c_void) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn GetShellWindow() -> *mut c_void;
}

/// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, of which only the flags are set.
#[repr(C)]
#[derive(Default)]
struct JobLimits {
    times: [i64; 2],
    flags: u32,
    working_set: [usize; 2],
    active_processes: u32,
    affinity: usize,
    classes: [u32; 2],
    io: [u64; 6],
    memory: [usize; 4],
}

/// The folder is under the user's own temporary one, which is private.
pub(super) fn create_private(folder: &std::path::Path) {
    std::fs::create_dir(folder).unwrap();
}

fn open(pid: u32, access: u32) -> Option<OwnedHandle> {
    // SAFETY: takes plain numbers, and gives a new handle or null.
    unsafe {
        let process = OpenProcess(access, 0, pid);
        (!process.is_null()).then(|| OwnedHandle::from_raw_handle(process))
    }
}

pub(super) fn kill(pid: u32) {
    if let Some(process) = open(pid, PROCESS_TERMINATE) {
        // SAFETY: the handle is open for the call.
        unsafe { TerminateProcess(process.as_raw_handle(), 1) };
    }
}

pub(super) fn freeze(pid: u32) {
    let process = open(pid, PROCESS_SUSPEND_RESUME).expect("the process to freeze");
    // SAFETY: the handle is open for the call.
    assert_eq!(unsafe { NtSuspendProcess(process.as_raw_handle()) }, 0);
}

pub(super) fn thaw(pid: u32) {
    let process = open(pid, PROCESS_SUSPEND_RESUME).expect("the process to thaw");
    // SAFETY: the handle is open for the call.
    assert_eq!(unsafe { NtResumeProcess(process.as_raw_handle()) }, 0);
}

pub(super) fn alive(pid: u32) -> bool {
    open(pid, SYNCHRONIZE).is_some_and(|process| {
        // SAFETY: the handle is open for the call.
        unsafe { WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT }
    })
}

/// TDD 33.17.
#[test]
fn the_manager_keeps_nothing_of_the_editor_that_started_it() {
    let rig = Rig::new();
    let folder = tempfile::tempdir().unwrap();
    let mut command = rig.stand_in("work");
    command.current_dir(folder.path());
    let mut editor = ready(command.spawn().unwrap());
    let manager = rig.manager_of(&["work"]);
    let other = rig.open("-");
    rig.manager_of(&["work", "(everyday)"]);

    // The output ends only when everybody holding its other end has let go of it: a
    // script that reads what a launch printed waits for exactly that.
    drop(editor.input.take());
    assert!(editor.child.wait().unwrap().success());
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = editor.output.read_to_end(&mut Vec::new());
        let _ = done.send(());
    });
    assert!(ended.recv_timeout(Duration::from_secs(10)).is_ok());
    // Windows refuses to remove a folder some process is in.
    std::fs::remove_dir(folder.path()).expect("the launch's folder is let go of");
    // Asked for the right to remove it, which a process whose folder it is refuses.
    std::fs::File::options()
        .access_mode(DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(rig.install.path())
        .expect("the installation's folder is let go of");
    assert!(alive(manager));
    other.quit();
    wait_for("the Manager to end", || !alive(manager));
}

/// A job that ends every process in it when its last handle closes, as a terminal, an IDE
/// or a build runner makes.
fn job() -> OwnedHandle {
    let limits = JobLimits {
        flags: JOB_KILL_ON_CLOSE,
        ..JobLimits::default()
    };
    // SAFETY: a new handle, and `limits` states its own size and outlives the call.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        assert!(!job.is_null());
        let job = OwnedHandle::from_raw_handle(job);
        let set = SetInformationJobObject(
            job.as_raw_handle(),
            JOB_EXTENDED_LIMITS,
            std::ptr::addr_of!(limits).cast(),
            std::mem::size_of::<JobLimits>() as u32,
        );
        assert_ne!(set, 0, "{}", std::io::Error::last_os_error());
        job
    }
}

/// Start `command` as a process that is in `job` before it runs its first instruction.
fn spawn_in(job: &OwnedHandle, command: &mut Command) -> Child {
    let child = command.creation_flags(CREATE_SUSPENDED).spawn().unwrap();
    // SAFETY: both handles are open for the call.
    let assigned = unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) };
    assert_ne!(assigned, 0, "{}", std::io::Error::last_os_error());
    thaw(child.id());
    child
}

/// TDD 33.19a.
#[test]
fn whatever_ends_the_editor_that_started_it_the_manager_goes_on() {
    type End = fn(u32, OwnedHandle);
    let mut ends: Vec<(&str, bool, End)> = vec![
        ("killed", false, |pid, _| kill(pid)),
        ("its process tree ended", false, |pid, _| {
            let ended = Command::new("taskkill")
                .args(["/F", "/T", "/PID", &pid.to_string()])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .unwrap();
            assert!(ended.status.success(), "{ended:?}");
        }),
        ("its job closed", true, |_, job| drop(job)),
    ];
    // SAFETY: takes nothing.
    if unsafe { GetShellWindow() }.is_null() {
        // Nothing here can take a process out of a job that keeps its own.
        support::testsymlink::skipped("TDD 33.19a", "no desktop shell runs: the job is not tried");
        ends.pop();
    }
    for (how, in_job, end) in ends {
        let rig = Rig::new();
        let job = job();
        let mut command = rig.stand_in("work");
        let mut first = ready(if in_job {
            spawn_in(&job, &mut command)
        } else {
            command.spawn().unwrap()
        });
        let manager = rig.manager_of(&["work"]);
        let other = rig.open("-");
        rig.manager_of(&["work", "(everyday)"]);
        end(first.pid(), job);
        // A job that closes ends its processes with the code of a success.
        first.child.wait().unwrap();
        wait_for("that session to end", || {
            rig.said("session work: ended") == 1
        });
        stays(manager);
        assert_eq!(rig.managers(), [manager], "{how}");
        other.quit();
        wait_for("the Manager to end", || rig.endings() == 1);
    }
}

/// The event reaches every Manager of the logon session, so no other test runs beside this
/// one ([`Rig::alone`]). TDD 33.18.
#[test]
fn an_installers_event_ends_the_manager_and_the_next_editor_starts_another() {
    let rig = Rig::alone();
    let work = rig.open("work");
    let old = rig.manager_of(&["work"]);
    let name = wide(sessions::manager::LEAVE_EVENT);
    // SAFETY: the name is NUL-terminated and outlives the call, and the handle is new.
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        assert!(!event.is_null(), "{}", std::io::Error::last_os_error());
        let event = OwnedHandle::from_raw_handle(event);
        assert_ne!(SetEvent(event.as_raw_handle()), 0);
    }
    wait_for("it to go", || !alive(old));
    assert_eq!(rig.said("ending: asked to by an installer's event"), 1);

    let everyday = rig.open("-");
    wait_for("another to see both", || {
        rig.said("session work: open") == 2 && rig.said("session (everyday): open") == 1
    });
    work.quit();
    everyday.quit();
    wait_for("the Manager to end", || rig.endings() == 1);
}

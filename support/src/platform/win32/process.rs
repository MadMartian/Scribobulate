//! A running pid's executable identity — the probe crash recovery needs and Windows
//! does not otherwise offer.
//!
//! Linux answers "what is this pid running" by reading `/proc/<pid>/comm`; macOS by
//! `libproc`'s `proc_pidpath`. Windows has neither, and the recovery scan's fallback
//! there deliberately answered "not live" — safe, but it meant two instances started at
//! once could each recover the other's in-progress snapshot into a tab of its own. This
//! module is the missing arm.
//!
//! [`is_another_copy`] is the one answer to whether a pid is a copy of ours that goes on
//! running, for crash recovery (`window::swaprecovery::owner_is_live`) and for a launch that
//! reads a published pid (`sessions::platform::win32` says whose those are).
//!
//! # Why this is not a transcription of the macOS probe
//!
//! **A handle to a dead process is still a valid handle.** This is the one place where
//! the Windows shape genuinely inverts the unix one, and getting it wrong produces a
//! false *"live"* — the single outcome the whole recovery feature exists to prevent,
//! because an instance that believes an owner is alive skips the recovery and silently
//! abandons the user's work. On Linux `/proc/<pid>` disappears when the process is
//! reaped. On Windows the *process object* outlives termination for as long as anyone
//! holds a handle to it, and `OpenProcess` on that pid **succeeds**. Measured here:
//!
//! | after the process was killed, with a handle still held | result |
//! |---|---|
//! | `OpenProcess(…)` | **succeeds**, `GetLastError() == 0` |
//! | `WaitForSingleObject(h, 0)` | `WAIT_OBJECT_0` — signalled, i.e. exited |
//! | `QueryFullProcessImageNameW(h, …)` | fails, `ERROR_GEN_FAILURE` (31) |
//! | `OpenProcess(…)` once every handle is released | fails, error 87 |
//!
//! That is not a contrived state for *this* feature in particular: recovery runs after a
//! crash, and Windows Error Reporting holds a handle to a just-crashed process while its
//! report is collected. The modal case is a live handle to a dead process.
//!
//! So existence is never taken as liveness. Note the third row means the name query
//! alone would in fact have discriminated — but that behaviour is **undocumented**, and
//! "does the user lose their unsaved work" is not a question to answer from an
//! observation that Microsoft never promised. [`WaitForSingleObject`] is documented,
//! costs one call, and makes correctness independent of that row.
//!
//! **`GetExitCodeProcess` is the wrong tool and was rejected on measurement.** It
//! reports `STILL_ACTIVE` (259) for a running process — so a process that genuinely
//! exits with code 259 is indistinguishable from one that is still running. Confirmed
//! observable here rather than taken from the documentation's warning.
//!
//! **`PROCESS_QUERY_LIMITED_INFORMATION`, not `PROCESS_QUERY_INFORMATION`.** The limited
//! right is the one that succeeds across integrity levels and for processes owned by
//! another user; the full right is refused there. Both fold to "cannot tell" and so to
//! "not live", which is safe — but the wrong constant would make the probe useless in
//! exactly the elevated and second-user cases it exists to cover.
//!
//! **Pid reuse is a residual, and it is worse here than on unix.** Windows recycles pids
//! from a small pool far more eagerly than Linux's near-monotonic allocator, so "this
//! pid is a different process now" is a likelier event. The name check absorbs the
//! ordinary case (the pid is now `notepad.exe`, so: not live). What it cannot absorb is
//! a reused pid that happens to be running *another* Scribobulate — that reads as live
//! and the snapshot is skipped. The hole is not introduced here: `/proc/<pid>/comm` and
//! `proc_pidpath` have exactly the same one, since a name is not an identity. Closing it
//! would mean recording the owner's process start time in the recovery copy's header
//! alongside `owner_pid` and comparing both — a schema change affecting all three
//! platforms, not a Windows patch.

use std::ffi::c_void;

use super::CloseHandle;

/// `PROCESS_QUERY_LIMITED_INFORMATION` — see the module doc for why not the full right.
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x0000_1000;
/// `SYNCHRONIZE`, required to wait on the handle at all. Without it the liveness gate
/// below cannot run and a dead process reads as live.
const SYNCHRONIZE: u32 = 0x0010_0000;
/// `WAIT_TIMEOUT` — the wait expired, i.e. the process object is **not** signalled, i.e.
/// it is still running. Any other answer means exited or unknowable.
const WAIT_TIMEOUT: u32 = 258;

/// Windows' long-path ceiling in UTF-16 code units. `MAX_PATH` is deliberately not used:
/// the state directory can sit well past 260 characters, and a truncating read would
/// answer `None` for a genuinely live instance.
const MAX_IMAGE_PATH: usize = 32768;

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit_handle: i32, pid: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(
        process: *mut c_void,
        flags: u32,
        buffer: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
}

/// `GetExitCodeProcess`'s answer for a process that has not begun to end.
const STILL_ACTIVE: u32 = 259;
/// `OpenProcess`'s error for a pid no process has.
const ERROR_INVALID_PARAMETER: u32 = 87;

/// Whether `pid` has ended or begun to. Windows gives a process its exit code first and
/// signals it only once its last thread is gone, which can take many seconds
/// (`platform::win32::handoff`); [`executable_name`] still answers for it meanwhile.
///
/// `false` where it cannot be told, and for a process that ends with the code 259: its end
/// is then not noticed before it is over.
pub fn is_ending(pid: u32) -> bool {
    // SAFETY: no pointers in; the handle is closed below. The error is read straight after
    // the call that sets it.
    let (handle, error) = unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid);
        (handle, super::GetLastError())
    };
    if handle.is_null() {
        return error == ERROR_INVALID_PARAMETER;
    }
    let mut code = STILL_ACTIVE;
    // SAFETY: a live handle with the right the call needs, and `code` outlives it.
    let known = unsafe { GetExitCodeProcess(handle, &mut code) } != 0;
    // SAFETY: the handle opened above, not used again.
    unsafe { CloseHandle(handle) };
    known && code != STILL_ACTIVE
}

/// Whether `pid` is a copy of this application, other than this process, that goes on
/// running: it looks after its session and its unsaved text.
///
/// Conservative as `window::swaprecovery::owner_is_live` has to be: `false` wherever it
/// cannot be told. A copy that is ending is none, for up to a minute (TDD 8.7a).
pub fn is_another_copy(pid: u32) -> bool {
    runs_beside_us(
        pid == std::process::id(),
        is_ending(pid),
        runs_our_program(pid),
    )
}

/// The application's program as it is installed.
const EDITOR: &str = "scribobulate.exe";

fn runs_beside_us(is_us: bool, is_ending: bool, is_ours: bool) -> bool {
    is_ours && !is_us && !is_ending
}

/// Whether `pid` runs our program, even while it is ending; not once it has ended.
pub fn runs_our_program(pid: u32) -> bool {
    executable_name(pid).is_some_and(|name| is_our_program(&name))
}

/// Whether a program of this name is ours: the name it is installed under, or that of the
/// file this process runs from, which the user may have renamed.
///
/// Without case: a stock `ping` calls itself `PING.EXE` (MEASURED). Setup's `UpdSwap`
/// (`packaging/windows/update.iss`) sets a running copy's program aside under the same name,
/// so that it still matches here.
fn is_our_program(image: &str) -> bool {
    let this = std::env::current_exe().ok();
    let this = this.as_deref().and_then(|path| path.file_name()?.to_str());
    image.eq_ignore_ascii_case(EDITOR) || this.is_some_and(|this| image.eq_ignore_ascii_case(this))
}

/// The **running** `pid`'s executable basename, or `None` if `pid` is not running, or
/// this process cannot inspect it. Both fold into "unknown" at every call site.
///
/// The basename carries its extension, so this answers `scribobulate.exe` where the
/// macOS twin answers `scribobulate`. Comparison is the caller's business and must be
/// case-insensitive — measured, a stock `ping` reports
/// `C:\Windows\System32\PING.EXE`, so casing follows the filesystem rather than any
/// convention we could rely on.
pub fn executable_name(pid: u32) -> Option<String> {
    // SAFETY: no pointers in; the returned handle is either null or owned by us, and is
    // released on every path below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        // Nonexistent pid, or access denied. Both are "cannot tell", which the caller
        // reads as not live.
        return None;
    }
    let name = running_image_name(handle);
    // SAFETY: `handle` came from the successful `OpenProcess` above and nothing reads it
    // after this. Split from the body precisely so there is one release on one path.
    unsafe { CloseHandle(handle) };
    name
}

/// The image basename behind an already-open process handle, gated on the process still
/// running. Separated from [`executable_name`] so the handle has exactly one owner and
/// exactly one release, rather than a `CloseHandle` on each early return.
fn running_image_name(handle: *mut c_void) -> Option<String> {
    // The liveness gate, and it comes FIRST — a terminated process can still answer an
    // `OpenProcess`, so anything after this point would otherwise be describing a
    // process that no longer exists.
    // SAFETY: `handle` is a live process handle opened with SYNCHRONIZE; a zero timeout
    // never blocks.
    if unsafe { WaitForSingleObject(handle, 0) } != WAIT_TIMEOUT {
        return None;
    }

    let mut buffer = vec![0u16; MAX_IMAGE_PATH];
    let mut size = buffer.len() as u32;
    // SAFETY: `buffer` holds `size` UTF-16 units and outlives the call; the API writes at
    // most that many and updates `size` with how many it actually wrote.
    let ok = unsafe {
        QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), std::ptr::addr_of_mut!(size))
    };
    if ok == 0 {
        return None;
    }
    // `size` is the length written, excluding the terminator — so this never reads past
    // what the call itself just initialised.
    let path = String::from_utf16_lossy(&buffer[..size as usize]);
    std::path::Path::new(&path)
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use std::ffi::c_void;
    use std::process::Child;

    const INFINITE: u32 = u32::MAX;
    const DBG_CONTINUE: u32 = 0x0001_0002;
    const EXIT_PROCESS_DEBUG_EVENT: u32 = 5;

    /// `DEBUG_EVENT`: what happened, to which process and thread, and 160 bytes about it.
    #[repr(C, align(8))]
    struct DebugEvent {
        what: u32,
        pid: u32,
        thread: u32,
        about: [u64; 20],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn DebugActiveProcess(pid: u32) -> i32;
        fn DebugActiveProcessStop(pid: u32) -> i32;
        fn WaitForDebugEvent(event: *mut c_void, milliseconds: u32) -> i32;
        fn ContinueDebugEvent(pid: u32, thread: u32, status: u32) -> i32;
    }

    /// A process that has been killed and is still ending, kept so until this is dropped:
    /// it has its exit code and its program's name. Windows waits for a debugger there, and has
    /// closed what it held (MEASURED: its bus name is free), which a slow end does not.
    /// Not `Send`: the thread that debugs it has to let it go.
    pub struct Ending(DebugEvent, std::marker::PhantomData<*const ()>);

    impl Ending {
        pub fn of(child: &mut Child) -> Self {
            // SAFETY: a plain integer.
            assert_ne!(unsafe { DebugActiveProcess(child.id()) }, 0);
            child.kill().unwrap();
            loop {
                let mut event = DebugEvent {
                    what: 0,
                    pid: 0,
                    thread: 0,
                    about: [0; 20],
                };
                // SAFETY: `event` has the size and alignment of a `DEBUG_EVENT`.
                let came = unsafe { WaitForDebugEvent((&raw mut event).cast(), INFINITE) };
                assert_ne!(came, 0);
                if event.what == EXIT_PROCESS_DEBUG_EVENT {
                    return Self(event, std::marker::PhantomData);
                }
                // SAFETY: plain integers, of the event just received.
                unsafe { ContinueDebugEvent(event.pid, event.thread, DBG_CONTINUE) };
            }
        }
    }

    impl Drop for Ending {
        fn drop(&mut self) {
            // SAFETY: plain integers, of the event this thread received last.
            unsafe {
                ContinueDebugEvent(self.0.pid, self.0.thread, DBG_CONTINUE);
                DebugActiveProcessStop(self.0.pid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        executable_name, is_another_copy, is_ending, is_our_program, runs_beside_us,
        runs_our_program, testing::Ending, OpenProcess, WaitForSingleObject,
        PROCESS_QUERY_LIMITED_INFORMATION, SYNCHRONIZE, WAIT_TIMEOUT,
    };

    // A DISCLOSURE ABOUT WHAT THESE TESTS DO NOT COVER, recorded because a passing suite
    // would otherwise imply the opposite.
    //
    // Deleting the `WaitForSingleObject` gate from `running_image_name` leaves every test
    // in this crate green. That was mutation-tested, not assumed. The reason is the third
    // row of the module doc's table: `QueryFullProcessImageNameW` *also* refuses for a
    // terminated process, so on this Windows build it independently produces the same
    // `None` and masks the gate's removal.
    //
    // The gate stays anyway, and the survival is not an argument for dropping it — it is
    // the argument FOR it. That row is undocumented behaviour, the gate's row is
    // documented, and what rests on the answer is whether a user's unsaved work is
    // silently discarded. What cannot be done is write a test that distinguishes them,
    // because doing so would require a dead process whose image name still resolves, and
    // no such state is reachable here.
    //
    // `waiting_on_the_handle_discriminates_a_running_process_from_a_dead_one` below is
    // the reachable half: it pins the primitive the gate rests on, so if a future Windows
    // stops signalling terminated process objects the failure is loud and local rather
    // than a silent false "live" in recovery.

    /// Something stock, short-lived and quiet. `/bin/sleep` has no drop-in here:
    /// `timeout.exe` refuses outright when stdin is redirected, which is exactly what
    /// `Command` does to it, so the classic `ping -n` idiom is used instead and its
    /// output discarded.
    fn spawn_ping(seconds: u32) -> std::process::Child {
        let ping = std::path::Path::new(&std::env::var("SystemRoot").unwrap_or_default())
            .join("System32")
            .join("ping.exe");
        std::process::Command::new(ping)
            .args(["-n", &seconds.to_string(), "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn ping.exe")
    }

    /// TDD 8.7a, 22.14. Mutations: any of the three answers left out.
    #[test]
    fn a_copy_beside_us_is_ours_not_us_and_not_ending() {
        for (is_us, is_ending, is_ours) in (0..8).map(|n| (n & 1 != 0, n & 2 != 0, n & 4 != 0)) {
            assert_eq!(
                runs_beside_us(is_us, is_ending, is_ours),
                (is_us, is_ending, is_ours) == (false, false, true)
            );
        }
    }

    /// TDD 8.7a. Mutation: `false` handed on for `is_ending`.
    #[test]
    fn a_copy_of_ours_that_is_ending_is_no_copy_beside_us() {
        assert!(runs_our_program(std::process::id()));
        assert!(!is_another_copy(std::process::id()), "this process");
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("Scribobulate.exe");
        let system = std::env::var_os("SystemRoot").unwrap();
        let ping = std::path::Path::new(&system).join("System32\\ping.exe");
        std::fs::copy(ping, &program).unwrap();
        let mut copy = std::process::Command::new(&program)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert!(!is_ending(copy.id()));
        assert!(is_another_copy(copy.id()));

        let ending = Ending::of(&mut copy);
        assert!(is_ending(copy.id()));
        assert!(runs_our_program(copy.id()), "precondition: not over yet");
        assert!(!is_another_copy(copy.id()));

        drop(ending);
        copy.wait().unwrap();
        assert!(is_ending(copy.id()));
        assert!(!runs_our_program(copy.id()), "over");

        let mut other = spawn_ping(30);
        let known = is_another_copy(other.id());
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(!known, "another program");
    }

    /// Mutations: the name without its extension; the case asked; either name left out.
    #[test]
    fn our_program_goes_by_its_installed_name_or_this_files() {
        assert!(is_our_program("scribobulate.exe"));
        assert!(is_our_program("SCRIBOBULATE.EXE"));
        let this = std::env::current_exe().unwrap();
        assert!(is_our_program(this.file_name().unwrap().to_str().unwrap()));
        for other in ["scribobulate", "notepad.exe", "scribobulate-helper.exe"] {
            assert!(!is_our_program(other), "{other}");
        }
    }

    #[test]
    fn a_live_process_resolves_to_its_own_executable_basename() {
        let mut child = spawn_ping(30);
        let name = executable_name(child.id());
        let _ = child.kill();
        let _ = child.wait();

        let name = name.expect("a running process must resolve to a name");
        assert!(
            name.eq_ignore_ascii_case("ping.exe"),
            "expected ping.exe (any casing), got {name:?}",
        );
    }

    /// **The test no other platform can write.** `Child` owns the process handle on
    /// Windows and — unlike a unix `wait()`, which reaps the pid out of existence —
    /// holds it open past `wait()` until it is dropped. So at the assertion below the
    /// pid is dead *and still openable*, which is the precise state that would make a
    /// naive existence check report a false "live" and abandon the user's work.
    ///
    /// The first assertion is not decoration: it pins that this test is exercising the
    /// dead-but-openable path rather than trivially passing because the pid was already
    /// gone. If a future std release closes the handle in `wait()`, this fails loudly
    /// instead of quietly becoming vacuous.
    #[test]
    fn a_terminated_process_is_not_live_even_though_its_pid_still_opens() {
        let mut child = spawn_ping(30);
        let pid = child.id();
        child.kill().expect("kill the child");
        child.wait().expect("collect the child's status");

        // SAFETY: no pointers in; the handle, if any, is closed immediately below.
        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
        assert!(
            !handle.is_null(),
            "precondition: `child` still holds a handle, so the dead pid must still open \
             — without that this test proves nothing",
        );
        // SAFETY: valid handle from the call above; nothing reads it afterwards.
        unsafe { super::CloseHandle(handle) };

        assert_eq!(
            executable_name(pid),
            None,
            "a terminated process must not resolve to a name, however openable its pid is",
        );
    }

    /// Pins the primitive the liveness gate rests on, across the transition, on **one**
    /// handle: the same `HANDLE` must answer `WAIT_TIMEOUT` while its process runs and
    /// something else once it does not. Two separate handles would not prove it, since a
    /// second `OpenProcess` could plausibly be the thing that changed.
    ///
    /// See the disclosure above for why this exists as its own test rather than being
    /// covered by the recovery-facing ones.
    #[test]
    fn waiting_on_the_handle_discriminates_a_running_process_from_a_dead_one() {
        let mut child = spawn_ping(30);
        // SAFETY: no pointers in; the handle is closed at the end of this test.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE,
                0,
                child.id(),
            )
        };
        assert!(!handle.is_null(), "a running pid must open");

        // SAFETY: live handle opened with SYNCHRONIZE; a zero timeout never blocks.
        assert_eq!(
            unsafe { WaitForSingleObject(handle, 0) },
            WAIT_TIMEOUT,
            "a running process object must NOT be signalled",
        );

        child.kill().expect("kill the child");
        child.wait().expect("collect the child's status");

        // SAFETY: as above — the handle outlives the process it refers to, which is the
        // whole point.
        assert_ne!(
            unsafe { WaitForSingleObject(handle, 0) },
            WAIT_TIMEOUT,
            "a terminated process object must be signalled — the gate is inert without it",
        );

        // SAFETY: valid handle from the call above; nothing reads it afterwards.
        unsafe { super::CloseHandle(handle) };
    }

    /// And once every handle is gone the pid is simply absent — the ordinary case, kept
    /// so the two failure routes (`OpenProcess` refuses / the liveness gate refuses) are
    /// both covered rather than only whichever one happens to fire first.
    #[test]
    fn a_fully_released_pid_resolves_to_nothing() {
        let mut child = spawn_ping(30);
        let pid = child.id();
        child.kill().expect("kill the child");
        child.wait().expect("collect the child's status");
        drop(child);

        assert_eq!(executable_name(pid), None);
    }
}

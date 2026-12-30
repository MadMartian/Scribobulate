//! The Manager's mutex and pipe. The mutex elects one Manager in the logon session and the
//! pipe is how a launch reaches it. Both admit only the user, the system and
//! administrators, and the pipe no other machine.
//!
//! Pipes have one set of names for the whole computer, so the pipe's holds the number of
//! the logon session, which the mutex's `Local\` means; and a launch says nothing to a pipe
//! that another user made under it.

use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};

use support::platform::win32::privacy::{with_private_security, SecurityAttributes};
use support::platform::win32::{owner, wide, GetLastError};

use crate::messages::{Request, MANAGER_ID, MAX_MESSAGE_BYTES, TAKEN};
use crate::platform::answering;

const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;
const PIPE_UNLIMITED_INSTANCES: u32 = 255;
const PIPE_NOWAIT: u32 = 0x0000_0001;
const ERROR_ALREADY_EXISTS: u32 = 183;
const ERROR_PIPE_BUSY: i32 = 231;
const ERROR_PIPE_CONNECTED: u32 = 535;
const ERROR_NO_DATA: u32 = 232;
/// How long an answer is waited for. A frozen Manager gives none, and a pipe opened for
/// blocking use has no time limit of its own.
const PATIENCE: Duration = Duration::from_millis(500);
/// The client may be named and not impersonated, so a pipe squatted under the Manager's
/// name can do nothing as the user.
const SECURITY_ANONYMOUS: u32 = 0;
/// The pause between two looks at whether the other end has said something, or has gone.
const LOOK_PAUSE: Duration = Duration::from_millis(5);
/// The pause after a pipe could not be made, or not be waited on.
const FAILED_PAUSE: Duration = Duration::from_millis(500);

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(
        security: *const SecurityAttributes,
        owned: i32,
        name: *const u16,
    ) -> *mut c_void;
    fn CreateNamedPipeW(
        name: *const u16,
        open_mode: u32,
        pipe_mode: u32,
        max_instances: u32,
        out_buffer: u32,
        in_buffer: u32,
        default_timeout: u32,
        security: *const SecurityAttributes,
    ) -> *mut c_void;
    fn ConnectNamedPipe(pipe: *mut c_void, overlapped: *mut c_void) -> i32;
    fn PeekNamedPipe(
        pipe: *mut c_void,
        buffer: *mut c_void,
        size: u32,
        read: *mut u32,
        available: *mut u32,
        left: *mut u32,
    ) -> i32;
    fn SetNamedPipeHandleState(
        pipe: *mut c_void,
        mode: *const u32,
        max_collected: *const u32,
        collect_timeout: *const u32,
    ) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
}

/// The two names one Manager is found by.
#[derive(Debug)]
pub struct Address {
    mutex: String,
    pipe: String,
}

impl Address {
    pub(crate) fn new(tag: &str) -> Option<Self> {
        let mut session = 0;
        // SAFETY: `session` is valid for the write.
        if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } == 0 {
            return None;
        }
        Some(Self {
            mutex: format!("Local\\{MANAGER_ID}-{tag}"),
            pipe: format!("\\\\.\\pipe\\{MANAGER_ID}-{session}-{tag}"),
        })
    }

    pub(crate) fn elect(&self) -> io::Result<Option<Listener>> {
        let name = wide(&self.mutex);
        let (mutex, error) = with_private_security(|security| {
            // SAFETY: the name is NUL-terminated and outlives the call, as `security` does;
            // the error is read before anything else can change it.
            unsafe { (CreateMutexW(security, 0, name.as_ptr()), GetLastError()) }
        })?;
        if mutex.is_null() {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        let taken = error == ERROR_ALREADY_EXISTS;
        // SAFETY: a new handle that nothing else closes.
        let mutex = unsafe { OwnedHandle::from_raw_handle(mutex) };
        if taken {
            return Ok(None);
        }
        let first = create_pipe(&self.pipe, FILE_FLAG_FIRST_PIPE_INSTANCE)?;
        Ok(Some(Listener {
            pipe: self.pipe.clone(),
            first,
            mutex,
        }))
    }

    /// Say `line` and wait for the answer, [`PATIENCE`] at most for all of it.
    pub(crate) fn send(&self, line: &str) -> io::Result<()> {
        ask(&self.pipe, line, Instant::now() + PATIENCE)
    }
}

/// Nothing here waits in the system, which has no limit: to open a pipe never does, and what
/// is written or read is what there is room for or is there.
fn ask(name: &str, line: &str, deadline: Instant) -> io::Result<()> {
    let mut options = File::options();
    options
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_ANONYMOUS);
    let mut pipe = loop {
        match options.open(name) {
            // Every instance is taken for the moment.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(LOOK_PAUSE);
            }
            opened => break opened?,
        }
    };
    if !owner::is_trusted(pipe.as_handle()) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    // A write to a pipe with no room for it waits until its other end has read.
    let mode = PIPE_NOWAIT;
    let unchanged = std::ptr::null();
    // SAFETY: the handle is the pipe's, and `mode` outlives the call.
    let set = unsafe { SetNamedPipeHandleState(pipe.as_raw_handle(), &mode, unchanged, unchanged) };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    pipe.write_all(line.as_bytes())?;
    if line_of(&pipe, deadline)? == TAKEN {
        Ok(())
    } else {
        Err(io::ErrorKind::UnexpectedEof.into())
    }
}

fn create_pipe(name: &str, extra: u32) -> io::Result<File> {
    let name = wide(name);
    let size = MAX_MESSAGE_BYTES as u32;
    let (pipe, error) = with_private_security(|security| {
        // SAFETY: the name and `security` outlive the call; the error is read before
        // anything else can change it.
        unsafe {
            let pipe = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | extra,
                PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                size,
                size,
                0,
                security,
            );
            (pipe, GetLastError())
        }
    })?;
    if pipe as isize == -1 {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    // SAFETY: a new handle that nothing else closes.
    Ok(unsafe { File::from_raw_handle(pipe) })
}

/// The Manager's end. Held for as long as the process is the Manager.
#[derive(Debug)]
pub struct Listener {
    pipe: String,
    first: File,
    mutex: OwnedHandle,
}

impl Listener {
    /// Answer from here on, on threads of its own, for as long as the process lives.
    /// `take` says whether a message was taken; it is called from those threads.
    pub fn serve(self, take: impl Fn(Request) -> bool + Send + Sync + 'static) -> io::Result<()> {
        // A handle does not cross threads by itself; the number does.
        let mutex = File::from(self.mutex);
        let name = self.pipe;
        let mut waiting = Some(self.first);
        answering::serve(
            move || {
                // Moved in so that the mutex lasts as long as the pipe is served.
                let _mutex = &mutex;
                next_caller(&name, &mut waiting)
            },
            move |pipe| answer(pipe, &take),
        )
    }
}

/// A caller of the pipe `name`, or `None` when there is none for now. `waiting` is the
/// instance the next one connects to.
fn next_caller(name: &str, waiting: &mut Option<File>) -> Option<File> {
    let Some(pipe) = waiting.take().or_else(|| create_pipe(name, 0).ok()) else {
        std::thread::sleep(FAILED_PAUSE);
        return None;
    };
    // A client that came first is there already, or has gone again and left its line to
    // be read.
    // SAFETY: the handle is the pipe's, open for the whole call.
    let connected = unsafe {
        ConnectNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut()) != 0
            || matches!(GetLastError(), ERROR_PIPE_CONNECTED | ERROR_NO_DATA)
    };
    // The next instance exists before this one is answered, so the name never goes away
    // between two launches.
    *waiting = create_pipe(name, 0).ok();
    if !connected {
        std::thread::sleep(FAILED_PAUSE);
    }
    connected.then_some(pipe)
}

/// How much of what the other end of `pipe` said is there to be read; an error once it has
/// gone and all of it has been read.
fn available(pipe: &File) -> io::Result<u32> {
    let mut available = 0;
    let none: *mut u32 = std::ptr::null_mut();
    // SAFETY: the handle is the pipe's, open for the call, which only fills `available`.
    let looked = unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            none,
            &mut available,
            none,
        )
    };
    if looked == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(available)
}

/// The line the other end of `pipe` says, if it has by `deadline`: a read has no limit of its
/// own, and a caller that says nothing would keep one of the few places for good.
fn line_of(mut pipe: &File, deadline: Instant) -> io::Result<String> {
    let mut line = Vec::new();
    while line.last() != Some(&b'\n') && (line.len() as u64) < MAX_MESSAGE_BYTES {
        if available(pipe)? == 0 {
            if Instant::now() >= deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(LOOK_PAUSE);
            continue;
        }
        let mut byte = [0];
        pipe.read_exact(&mut byte)?;
        line.extend(byte);
    }
    String::from_utf8(line).map_err(|_| io::ErrorKind::InvalidData.into())
}

fn answer(mut pipe: File, take: &dyn Fn(Request) -> bool) -> io::Result<()> {
    if Request::parse(&line_of(&pipe, Instant::now() + PATIENCE)?).is_some_and(take) {
        pipe.write_all(TAKEN.as_bytes())?;
        // Closing the pipe discards what the caller has not read, so it is let go first,
        // but not waited for without a limit (`FlushFileBuffers` has none).
        let deadline = Instant::now() + PATIENCE;
        while available(&pipe).is_ok() && Instant::now() < deadline {
            std::thread::sleep(LOOK_PAUSE);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::platform::answering::MAX_CONNECTIONS;
    use support::platform::win32::owner::testing::permissions;

    fn address(what: &str) -> Address {
        Address::new(&format!("test-{what}-{}", std::process::id())).unwrap()
    }

    #[test]
    fn nobody_else_may_use_the_pipe_or_the_mutex() {
        let address = address("rights");
        let elected = address.elect().unwrap().unwrap();
        // Every instance has it, not the first alone.
        for pipe in [&elected.first, &create_pipe(&address.pipe, 0).unwrap()] {
            only_ours(&permissions(pipe.as_handle()));
            assert!(owner::is_trusted(pipe.as_handle()));
        }
        only_ours(&permissions(elected.mutex.as_handle()));
    }

    /// Nothing inherited, and an entry each for the user, the system and administrators.
    fn only_ours(permissions: &str) {
        let whose: Vec<_> = permissions.split(";;;").skip(1).collect();
        assert!(permissions.starts_with("D:P"), "{permissions}");
        assert_eq!(whose.len(), 3, "{permissions}");
        for (entry, who) in whose.iter().zip(["USER)", "SY)", "BA)"]) {
            assert!(entry.starts_with(who), "{permissions}");
        }
    }

    /// Mutation: the pipe's name without the number of the logon session.
    #[test]
    fn the_pipe_is_named_after_the_logon_session() {
        let mut session = 0;
        // SAFETY: `session` is valid for the write.
        unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
        let address = Address::new("tag").unwrap();
        assert!(
            address.pipe.ends_with(&format!("-{session}-tag")),
            "{address:?}"
        );
    }

    /// Callers that connect and say nothing, or never read the answer, hold their places
    /// for a moment and not for good. Mutations: a read, or the wait for the caller to go,
    /// without a limit.
    #[test]
    fn callers_that_say_nothing_do_not_keep_the_others_out() {
        for (what, says) in [("mute", ""), ("deaf", Request::Look.line())] {
            // One of its own each: a place not free again yet would refuse a caller here,
            // and that one keeps none.
            let address = address(what);
            let listener = address.elect().unwrap().unwrap();
            listener.serve(|_| true).unwrap();
            let mut held = Vec::new();
            while held.len() < MAX_CONNECTIONS {
                match File::options().read(true).write(true).open(&address.pipe) {
                    Ok(mut caller) => {
                        caller.write_all(says.as_bytes()).unwrap();
                        held.push(caller);
                    }
                    Err(e) => assert_eq!(e.raw_os_error(), Some(ERROR_PIPE_BUSY)),
                }
            }
            let started = Instant::now();
            while address.send(Request::Look.line()).is_err() {
                assert!(
                    started.elapsed() < Duration::from_secs(10),
                    "{what}: kept out"
                );
            }
        }
    }

    #[test]
    fn one_is_elected_until_it_goes() {
        let address = address("election");
        let elected = address.elect().unwrap();
        assert!(elected.is_some());
        assert!(address.elect().unwrap().is_none());
        drop(elected);
        assert!(address.elect().unwrap().is_some());
    }

    /// A program that took the name first is not mistaken for a Manager's own pipe.
    #[test]
    fn a_pipe_somebody_else_made_first_is_not_joined() {
        let address = address("squatted");
        let _theirs = create_pipe(&address.pipe, 0).unwrap();
        assert!(address.elect().is_err());
    }

    #[test]
    fn asking_one_that_never_answers_is_given_up() {
        let address = address("silent");
        let _silent = address.elect().unwrap().unwrap();
        for _ in 0..2 {
            let started = Instant::now();
            let error = address.send(Request::Leave.line()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
            assert!(started.elapsed() < PATIENCE * 4);
        }
    }

    /// Nor does a pipe with no room for what is said, or no place free, hold a caller up.
    /// Mutations: a write that waits; a busy pipe asked again without a limit.
    #[test]
    fn a_pipe_that_takes_nothing_is_given_up() {
        let address = address("full");
        let pipe = create_pipe(&address.pipe, 0).unwrap();
        let started = Instant::now();
        let much = "x".repeat(1 << 20);
        assert!(ask(&address.pipe, &much, started + PATIENCE).is_err());
        // Its one place is taken from here on: it is not made ready for another caller.
        let error = ask(&address.pipe, "", started + PATIENCE * 2).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < PATIENCE * 5);
        drop(pipe);
    }
}

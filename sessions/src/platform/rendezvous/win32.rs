//! The Manager's lock and pipe. The lock, on a file in the state folder, elects one
//! Manager in the logon session and the pipe is how a launch reaches it. The pipe admits
//! only the user, the system and administrators, and no other machine; the folder is the
//! user's own.
//!
//! Pipes have one set of names for the whole computer, so a Manager makes its pipe under a
//! name nobody can have taken first, random at each start, and writes it into a file in
//! the private state folder, which launches read; the Manager writes it again if it is
//! changed. The names of that file and of the lock's hold the number of the logon session.
//! The two are apart because a lock here keeps others from reading. A launch says nothing
//! to a pipe that another user made under a name left there.
//!
//! An editor's connection lasts. The Manager waits for what an editor says on a thread for
//! each, and the editor for what the Manager says in its main loop; neither wakes while
//! nothing is said (`waiting`). A line there is no room for ends the connection.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use support::platform::win32::privacy::{with_private_security, SecurityAttributes};
use support::platform::win32::{owner, wide, GetLastError};

use crate::messages::{
    Editor, FromEditor, FromManager, Hearer, Opening, Request, Say, Tell, Who, MANAGER_ID, TAKEN,
};
use crate::platform::answering::{self, Places};

#[path = "win32_waiting.rs"]
mod waiting;

#[path = "win32_caller.rs"]
mod caller;

use waiting::{source_of, Pipe, Reader, FILE_FLAG_OVERLAPPED};

const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;
const PIPE_UNLIMITED_INSTANCES: u32 = 255;
/// Others may open the lock's file to try for it, and nobody may delete it while it is
/// held: a second file of that name would elect a second Manager.
const FILE_SHARE_READ_WRITE: u32 = 0x0000_0003;
const ERROR_PIPE_BUSY: i32 = 231;
/// How long an answer is waited for. A frozen Manager gives none.
const PATIENCE: Duration = Duration::from_millis(500);
/// The pause before a pipe whose every instance is taken is tried again.
const BUSY_PAUSE: Duration = Duration::from_millis(5);
/// Room for what is said and not yet read, each way: several messages, since one there is
/// no room for ends the connection.
const PIPE_ROOM: u32 = 4096;
/// An editor's thread only reads lines and passes them on.
const EDITOR_STACK: usize = 128 * 1024;
/// How often a Manager that nobody calls looks at its record.
const RECORD_LOOK: Duration = Duration::from_secs(1);
/// The pause after a pipe could not be made, or not be waited on.
const FAILED_PAUSE: Duration = Duration::from_millis(500);

#[link(name = "kernel32")]
extern "system" {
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
    fn GetCurrentProcessId() -> u32;
    fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
}

/// What one Manager is found by.
#[derive(Debug)]
pub struct Address {
    /// Locked by the elected Manager for as long as it is one.
    lock: PathBuf,
    /// What every name of this address's pipe starts with.
    prefix: String,
    /// Where the elected Manager writes its pipe's name.
    record: PathBuf,
}

impl Address {
    pub(crate) fn new(app_state: &Path, tag: &str) -> Option<Self> {
        let mut session = 0;
        // SAFETY: `session` is valid for the write.
        if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } == 0 {
            return None;
        }
        Some(Self {
            // One for each logon session, and for each spelling of the folder, as the
            // pipes' names are.
            lock: app_state.join(format!("manager-{session}-{tag}.lock")),
            prefix: format!("\\\\.\\pipe\\{MANAGER_ID}-{session}-{tag}-"),
            // One for each lock, so that each has one writer.
            record: app_state.join(format!("manager-{session}-{tag}.pipe")),
        })
    }

    pub(crate) fn elect(&self) -> io::Result<Option<Listener>> {
        self.elect_as(self.new_name())
    }

    /// A name from the system's random source, by way of GLib's.
    fn new_name(&self) -> String {
        format!("{}{}", self.prefix, glib::uuid_string_random())
    }

    fn elect_as(&self, pipe: String) -> io::Result<Option<Listener>> {
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(FILE_SHARE_READ_WRITE)
            .open(&self.lock)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
        let lock = Elected(lock);
        let first = create_pipe(&pipe, FILE_FLAG_FIRST_PIPE_INSTANCE)?;
        // After the pipe, so that whoever reads the name finds it.
        write_record(&self.record, &pipe)?;
        Ok(Some(Listener {
            pipe,
            first,
            record: self.record.clone(),
            lock,
        }))
    }

    /// The elected Manager's pipe. Only a pipe of this computer, named as ours are, is
    /// ever opened.
    fn recorded(&self) -> io::Result<String> {
        let name = std::fs::read_to_string(&self.record)?;
        if name.starts_with(&self.prefix) {
            Ok(name)
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    }

    /// Say `line` and wait for the answer, [`PATIENCE`] at most for all of it.
    pub(crate) fn send(&self, line: &str) -> io::Result<()> {
        ask(&self.recorded()?, line, Instant::now() + PATIENCE)
    }

    pub(crate) fn join(
        &self,
        line: &str,
        hear: impl FnMut(FromManager) + Send + 'static,
    ) -> io::Result<Link> {
        // No instance free is a failure at once: the editor's main loop is not held up.
        let pipe = Arc::new(open(&self.recorded()?, Instant::now())?);
        pipe.send(line)?;
        Link::watch(pipe, hear)
    }
}

/// Write `pipe` whole into `record`. Windows refuses to replace a file while a caller
/// reads it, so it is tried again: for the election, which has no later look.
fn write_record(record: &Path, pipe: &str) -> io::Result<()> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        match support::atomic_io::write_atomic(record, pipe) {
            Err(_) if Instant::now() < deadline => std::thread::sleep(BUSY_PAUSE),
            written => return written,
        }
    }
}

/// Write `pipe` into `record` again if it is gone or says otherwise: once, the next look
/// being the retry. A failure is said once until it works again, as `unkept` remembers.
fn keep_record(record: &Path, pipe: &str, unkept: &mut bool) {
    if std::fs::read_to_string(record).is_ok_and(|named| named == pipe) {
        return;
    }
    match support::atomic_io::write_atomic(record, pipe) {
        Ok(()) => *unkept = false,
        Err(e) if !std::mem::replace(unkept, true) => {
            log::warn!("cannot say again where the session manager listens: {e}");
        }
        Err(_) => {}
    }
}

/// The pipe `name`, once it is known to be ours.
fn open(name: &str, deadline: Instant) -> io::Result<Pipe> {
    let mut options = File::options();
    options
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_OVERLAPPED)
        // So a pipe squatted under the Manager's name can do nothing as the user.
        .security_qos_flags(caller::IDENTIFICATION);
    let pipe = loop {
        match options.open(name) {
            // Every instance is taken for the moment.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(BUSY_PAUSE);
            }
            opened => break opened?,
        }
    };
    if !owner::is_trusted(pipe.as_handle()) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(pipe.into())
}

/// No longer than until `deadline`: to open a pipe never waits, nor does a write.
fn ask(name: &str, line: &str, deadline: Instant) -> io::Result<()> {
    let pipe = Arc::new(open(name, deadline)?);
    pipe.send(line)?;
    match Reader::new(pipe)?.line(Some(deadline))? {
        Some(line) if line == TAKEN => Ok(()),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

fn create_pipe(name: &str, extra: u32) -> io::Result<Pipe> {
    let name = wide(name);
    let (pipe, error) = with_private_security(|security| {
        // SAFETY: the name and `security` outlive the call; the error is read before
        // anything else can change it.
        unsafe {
            let pipe = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | extra,
                PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                PIPE_ROOM,
                PIPE_ROOM,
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
    Ok(unsafe { File::from_raw_handle(pipe) }.into())
}

/// What a Unix Manager does as it ends. Here its pipe goes with its process, and the name
/// left in the record is replaced by the next one.
#[derive(Debug)]
pub struct Leaving;

/// The Manager's end. Held for as long as the process is the Manager.
#[derive(Debug)]
pub struct Listener {
    pipe: String,
    first: Pipe,
    record: PathBuf,
    lock: Elected,
}

/// The lock of the elected one, held for as long as this is.
#[derive(Debug)]
struct Elected(File);

impl Drop for Elected {
    fn drop(&mut self) {
        // Closing alone lets it go in the system's own time.
        let _ = self.0.unlock();
    }
}

impl Listener {
    /// Answer from here on, on threads of its own, for as long as the process lives.
    /// `take` says whether a request was taken. `join` is given each editor that joins,
    /// and returns what hears it. Both are called from those threads.
    pub fn serve(
        self,
        take: impl Fn(Request) -> bool + Send + Sync + 'static,
        join: impl Fn(Who, Editor) -> Hearer + Send + Sync + 'static,
    ) -> io::Result<Leaving> {
        let join = Arc::new(join);
        let places = Places::default();
        let Self {
            pipe: name,
            first,
            record,
            lock,
        } = self;
        let mut unkept = false;
        let mut waiting = Some(first);
        answering::serve(
            move || {
                // Moved in so that the lock lasts as long as the pipe is served.
                let _lock = &lock;
                next_caller(&name, &mut waiting, || {
                    keep_record(&record, &name, &mut unkept)
                })
            },
            move |pipe| {
                let mut reader = Reader::new(Arc::new(pipe))?;
                match answer(&mut reader, &take)? {
                    Some(who) => keep(reader, who, &join, &places),
                    None => Ok(()),
                }
            },
        )?;
        Ok(Leaving)
    }
}

/// A caller of the pipe `name`, or `None` when there is none for now. `waiting` is the
/// instance the next one connects to. `meanwhile` is called now and then while nobody does.
fn next_caller(name: &str, waiting: &mut Option<Pipe>, meanwhile: impl FnMut()) -> Option<Pipe> {
    let Some(pipe) = waiting.take().or_else(|| create_pipe(name, 0).ok()) else {
        std::thread::sleep(FAILED_PAUSE);
        return None;
    };
    let connected = pipe.wait_for_a_caller(RECORD_LOOK, meanwhile).is_ok();
    // The next instance exists before this one is answered, so the name never goes away
    // between two launches.
    *waiting = create_pipe(name, 0).ok();
    if !connected {
        std::thread::sleep(FAILED_PAUSE);
    }
    connected.then_some(pipe)
}

/// Answer a caller's first line, which it has [`PATIENCE`] to say: one that says nothing
/// would keep one of the few places for good. An editor that joins is returned, and
/// `reader` then has no read under way.
fn answer(reader: &mut Reader, take: &dyn Fn(Request) -> bool) -> io::Result<Option<Who>> {
    let Some(line) = reader.line(Some(Instant::now() + PATIENCE))? else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    match Opening::parse(&line) {
        Some(Opening::Request(request)) if take(request) => {
            reader.pipe().send(TAKEN)?;
            // Closing the pipe discards what the caller has not read, so it is let go
            // first, but not waited for without a limit (`FlushFileBuffers` has none).
            let deadline = Instant::now() + PATIENCE;
            while Instant::now() < deadline && reader.line(Some(deadline)).is_ok() {}
        }
        Some(Opening::Join(who)) => return Ok(Some(who)),
        _ => {}
    }
    Ok(None)
}

/// Keep an editor's connection, on a thread of its own.
fn keep(
    mut reader: Reader,
    who: Who,
    join: &Arc<impl Fn(Who, Editor) -> Hearer + Send + Sync + 'static>,
    places: &Places,
) -> io::Result<()> {
    let Some(place) = places.take() else {
        log::warn!("too many editors are connected");
        return Ok(());
    };
    let join = Arc::clone(join);
    std::thread::Builder::new()
        .name("editor".into())
        .stack_size(EDITOR_STACK)
        .spawn(move || {
            let _place = place;
            let elevated = match caller::is_elevated(reader.pipe().as_handle()) {
                Ok(elevated) => elevated,
                Err(e) => {
                    log::error!("an editor is let go, its rights could not be put off: {e}");
                    return;
                }
            };
            // Ahead of `join`, so that nothing is told before the editor knows it is in.
            if let Err(e) = reader.pipe().send(TAKEN) {
                log::debug!("an editor left as it joined: {e}");
                return;
            }
            let peer = Peer {
                pipe: Arc::clone(reader.pipe()),
                elevated,
            };
            let mut hear = join(who, Editor(peer));
            while let Ok(line) = reader.line(None) {
                let said = line.as_deref().and_then(Say::parse);
                hear(said.map_or(FromEditor::Refused, FromEditor::Said));
            }
            hear(FromEditor::Gone);
        })
        .map(drop)
}

/// The Manager's end of one editor's connection. The pipe closes once this and the thread
/// that reads it have both let go.
#[derive(Debug)]
pub(crate) struct Peer {
    pipe: Arc<Pipe>,
    elevated: bool,
}

impl Peer {
    pub(crate) fn send(&self, line: &str) -> io::Result<()> {
        self.pipe.send(line)
    }

    /// Whether the editor ran as administrator when it joined, as Windows has it.
    pub(crate) fn is_elevated(&self) -> bool {
        self.elevated
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.pipe.end();
    }
}

/// An editor's end: the pipe, and the source that reads it.
#[derive(Debug)]
pub(crate) struct Link {
    pipe: Arc<Pipe>,
    source: glib::Source,
}

impl Link {
    fn watch(
        pipe: Arc<Pipe>,
        mut hear: impl FnMut(FromManager) + Send + 'static,
    ) -> io::Result<Self> {
        let mut reader = Reader::new(Arc::clone(&pipe))?;
        reader.start()?;
        let mut joined = false;
        // Below drawing and input, whatever is sent.
        let priority = glib::Priority::DEFAULT_IDLE;
        let source = source_of(reader, c"session-manager", priority, move |reader| {
            let open = reader.finish().is_ok();
            while let Some(line) = reader.held() {
                hear(match line {
                    Some(line) if !joined && line == TAKEN => {
                        joined = true;
                        FromManager::Joined
                    }
                    line => line
                        .as_deref()
                        .and_then(Tell::parse)
                        .map_or(FromManager::Refused, FromManager::Told),
                });
            }
            if open && reader.start().is_ok() {
                return glib::ControlFlow::Continue;
            }
            hear(FromManager::Gone);
            glib::ControlFlow::Break
        });
        source.attach(Some(&glib::MainContext::ref_thread_default()));
        Ok(Self { pipe, source })
    }

    pub(crate) fn send(&self, line: &str) -> io::Result<()> {
        self.pipe.send(line)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.source.destroy();
        // Dropped by what the source calls, the source holds the pipe a moment longer.
        self.pipe.end();
    }
}

#[cfg(test)]
#[path = "win32_lasting_tests.rs"]
mod lasting_tests;

#[cfg(test)]
mod tests {
    use super::*;

    use std::io::Write;

    use crate::platform::answering::MAX_CONNECTIONS;
    use support::platform::win32::owner::testing::permissions;

    fn nobody_joins(_: Who, _: Editor) -> Hearer {
        Box::new(|_| {})
    }

    /// An address, with the state folder that holds its record.
    pub(super) struct Scratch {
        _folder: tempfile::TempDir,
        address: Address,
    }

    impl std::ops::Deref for Scratch {
        type Target = Address;

        fn deref(&self) -> &Address {
            &self.address
        }
    }

    pub(super) fn scratch(what: &str) -> Scratch {
        let folder = tempfile::tempdir().unwrap();
        let tag = format!("test-{what}-{}", std::process::id());
        let address = Address::new(folder.path(), &tag).unwrap();
        Scratch {
            _folder: folder,
            address,
        }
    }

    /// A pipe under a recorded name that nothing serves, as a frozen Manager's.
    pub(super) fn listening(address: &Address) -> (String, Pipe) {
        let name = address.new_name();
        let pipe = create_pipe(&name, 0).unwrap();
        write_record(&address.record, &name).unwrap();
        (name, pipe)
    }

    #[test]
    fn nobody_else_may_use_the_pipe() {
        let address = scratch("rights");
        let elected = address.elect().unwrap().unwrap();
        // Every instance has it, not the first alone.
        for pipe in [&elected.first, &create_pipe(&elected.pipe, 0).unwrap()] {
            only_ours(&permissions(pipe.as_handle()));
            assert!(owner::is_trusted(pipe.as_handle()));
        }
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

    /// Mutations: the pipe's name or the record's without the number of the logon session.
    #[test]
    fn the_pipe_and_its_record_are_the_logon_session_s() {
        let mut session = 0;
        // SAFETY: `session` is valid for the write.
        unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
        let address = Address::new(Path::new("state"), "tag").unwrap();
        assert!(
            address.prefix.ends_with(&format!("-{session}-tag-")),
            "{address:?}"
        );
        assert_eq!(
            address.record,
            Path::new("state").join(format!("manager-{session}-tag.pipe"))
        );
    }

    /// Mutations: a name that is the same at every start; the record not written, or not
    /// read; a first instance not required.
    #[test]
    fn a_pipe_made_first_under_the_previous_name_does_not_stop_the_next_manager() {
        let address = scratch("previous");
        let first = address.elect().unwrap().unwrap();
        let previous = address.recorded().unwrap();
        assert_eq!(previous, first.pipe);
        drop(first);
        let _theirs = create_pipe(&previous, 0).unwrap();
        let next = address.elect().unwrap().unwrap();
        assert_ne!(address.recorded().unwrap(), previous);
        let _leaving = next.serve(|_| true, nobody_joins).unwrap();
        address.send(Request::Look.line()).unwrap();
    }

    /// Mutation: whatever the record holds opened.
    #[test]
    fn a_record_that_names_no_pipe_of_ours_is_not_followed() {
        let address = scratch("foreign");
        for name in ["", "C:\\somewhere", "\\\\elsewhere\\pipe\\theirs"] {
            std::fs::write(&address.record, name).unwrap();
            let error = address.send(Request::Look.line()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{name:?}");
        }
    }

    /// Callers that connect and say nothing, or never read the answer, hold their places
    /// for a moment and not for good. Mutations: a read, or the wait for the caller to go,
    /// without a limit.
    #[test]
    fn callers_that_say_nothing_do_not_keep_the_others_out() {
        for (what, says) in [("mute", ""), ("deaf", Request::Look.line())] {
            // One of its own each: a place not free again yet would refuse a caller here,
            // and that one keeps none.
            let address = scratch(what);
            let listener = address.elect().unwrap().unwrap();
            listener.serve(|_| true, nobody_joins).unwrap();
            let name = address.recorded().unwrap();
            let mut held = Vec::new();
            let started = Instant::now();
            while held.len() < MAX_CONNECTIONS {
                assert!(started.elapsed() < Duration::from_secs(10), "{what}");
                match File::options().read(true).write(true).open(&name) {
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

    /// Mutations: an election by anything another account could take first; the lock's
    /// file deletable while it is held.
    #[test]
    fn the_election_is_by_a_lock_in_the_state_folder() {
        let address = scratch("lock");
        let held = File::create(&address.lock).unwrap();
        held.try_lock().unwrap();
        assert!(address.elect().unwrap().is_none());
        held.unlock().unwrap();
        let _elected = address.elect().unwrap().unwrap();
        assert!(std::fs::remove_file(&address.lock).is_err());
    }

    /// Mutations: the record written only at the election, or only when it is gone.
    #[test]
    fn a_record_that_is_changed_is_written_again() {
        let address = scratch("rewritten");
        let listener = address.elect().unwrap().unwrap();
        let name = listener.pipe.clone();
        let _leaving = listener.serve(|_| true, nobody_joins).unwrap();
        for wrong in [None, Some("another")] {
            match wrong {
                None => std::fs::remove_file(&address.record).unwrap(),
                Some(wrong) => std::fs::write(&address.record, wrong).unwrap(),
            }
            let started = Instant::now();
            while !address.recorded().is_ok_and(|named| named == name) {
                assert!(started.elapsed() < Duration::from_secs(10), "{wrong:?}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        address.send(Request::Look.line()).unwrap();
    }

    #[test]
    fn one_is_elected_until_it_goes() {
        let address = scratch("election");
        let elected = address.elect().unwrap();
        assert!(elected.is_some());
        assert!(address.elect().unwrap().is_none());
        drop(elected);
        assert!(address.elect().unwrap().is_some());
    }

    /// A program that took the name first is not mistaken for a Manager's own pipe.
    #[test]
    fn a_pipe_somebody_else_made_first_is_not_joined() {
        let address = scratch("squatted");
        let name = address.new_name();
        let _theirs = create_pipe(&name, 0).unwrap();
        assert!(address.elect_as(name).is_err());
        assert!(address.recorded().is_err(), "nobody was sent to it");
    }

    #[test]
    fn asking_one_that_never_answers_is_given_up() {
        let address = scratch("silent");
        let _silent = address.elect().unwrap().unwrap();
        for _ in 0..2 {
            let started = Instant::now();
            let error = address.send(Request::Look.line()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
            assert!(started.elapsed() < PATIENCE * 4);
        }
    }

    /// Nor does a pipe with no room for what is said, or no place free, hold a caller up.
    /// Mutations: a write that waits; a busy pipe asked again without a limit.
    #[test]
    fn a_pipe_that_takes_nothing_is_given_up() {
        let address = scratch("full");
        let (name, pipe) = listening(&address);
        let started = Instant::now();
        let much = "x".repeat(1 << 20);
        assert!(ask(&name, &much, started + PATIENCE).is_err());
        // Its one place is taken from here on: it is not made ready for another caller.
        let error = ask(&name, "", started + PATIENCE * 2).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < PATIENCE * 5);
        drop(pipe);
    }
}

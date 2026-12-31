//! Reading and writing a pipe without a pause between looks and without a wait that
//! cannot be ended. The system does what is asked of it behind the caller's back
//! (overlapped I/O) and sets an event when it is done; a thread, or GLib's main loop
//! ([`source_of`]), waits for that event.
//!
//! **What the system writes to stays where it is until it says it is done**, so a
//! [`Reader`] that is dropped first takes its read back. And a read ends with the thread
//! that asked for it: none may be under way when a [`Reader`] changes threads.

use std::ffi::{c_void, CStr};
use std::fs::File;
use std::io;
use std::os::windows::io::{
    AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle, RawHandle,
};
use std::ptr::{null, null_mut, NonNull};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glib::ffi::{gboolean, gpointer, GPollFD, GSource, GSourceFunc, GSourceFuncs};
use glib::translate::{from_glib_full, IntoGlib};
use support::platform::win32::GetLastError;

use super::PIPE_ROOM;
use crate::messages::Lines;

pub(super) const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const ERROR_NO_DATA: u32 = 232;
const ERROR_PIPE_CONNECTED: u32 = 535;
const ERROR_OPERATION_ABORTED: u32 = 995;
const ERROR_IO_INCOMPLETE: u32 = 996;
const ERROR_IO_PENDING: u32 = 997;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 258;
const INFINITE: u32 = u32::MAX;

/// `OVERLAPPED`.
#[repr(C)]
struct Overlapped {
    internal: [usize; 2],
    offset: [u32; 2],
    event: RawHandle,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateEventW(
        security: *const c_void,
        manual_reset: i32,
        signalled: i32,
        name: *const u16,
    ) -> *mut c_void;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    fn ConnectNamedPipe(pipe: *mut c_void, overlapped: *mut Overlapped) -> i32;
    fn ReadFile(
        file: *mut c_void,
        buffer: *mut u8,
        size: u32,
        read: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WriteFile(
        file: *mut c_void,
        buffer: *const u8,
        size: u32,
        written: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn CancelIoEx(file: *mut c_void, overlapped: *mut Overlapped) -> i32;
    fn GetOverlappedResult(
        file: *mut c_void,
        overlapped: *mut Overlapped,
        transferred: *mut u32,
        wait: i32,
    ) -> i32;
}

/// An event that stays set until the next read or write it is given to begins.
#[derive(Debug)]
struct Event(OwnedHandle);

impl Event {
    fn new() -> io::Result<Self> {
        // SAFETY: takes no pointer that is not null, and gives a new handle or null.
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new handle that nothing else closes.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(event) }))
    }

    fn overlapped(&self) -> Overlapped {
        Overlapped {
            internal: [0; 2],
            offset: [0; 2],
            event: self.0.as_raw_handle(),
        }
    }

    /// Whether it was set by `deadline`; without one, wait for as long as it takes.
    fn wait(&self, deadline: Option<Instant>) -> io::Result<bool> {
        let limit = deadline.map_or(INFINITE, |deadline| {
            let left = deadline.saturating_duration_since(Instant::now());
            // Rounded up, or the last part of a millisecond is spent asking.
            (left + Duration::from_micros(999)).as_millis() as u32
        });
        // SAFETY: the handle is open for the call.
        match unsafe { WaitForSingleObject(self.0.as_raw_handle(), limit) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

/// One end of a pipe that was opened with [`FILE_FLAG_OVERLAPPED`].
#[derive(Debug)]
pub(super) struct Pipe {
    file: File,
    ended: AtomicBool,
}

impl From<File> for Pipe {
    fn from(file: File) -> Self {
        Self {
            file,
            ended: AtomicBool::new(false),
        }
    }
}

impl AsHandle for Pipe {
    fn as_handle(&self) -> BorrowedHandle<'_> {
        self.file.as_handle()
    }
}

impl Pipe {
    fn raw(&self) -> RawHandle {
        self.file.as_raw_handle()
    }

    /// Have no more said or heard over it: whoever waits to read is woken. It closes, and
    /// the other end learns of it, once everybody here has let go of it.
    pub(super) fn end(&self) {
        // Before the read is taken back: one that begins meanwhile sees this, or is seen.
        self.ended.store(true, Ordering::SeqCst);
        // SAFETY: the handle is open for the call, which takes back all that is under way.
        unsafe { CancelIoEx(self.raw(), null_mut()) };
    }

    fn has_ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }

    /// Write `line` whole and at once, or end the connection: a peer that has stopped
    /// reading is never waited for.
    pub(super) fn send(&self, line: &str) -> io::Result<()> {
        let sent = self.write(line.as_bytes());
        if sent.is_err() {
            self.end();
        }
        sent
    }

    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        if self.has_ended() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let event = Event::new()?;
        let mut overlapped = event.overlapped();
        let overlapped = std::ptr::addr_of_mut!(overlapped);
        let mut written = 0;
        // SAFETY: the handle, `bytes`, the event and `overlapped` outlive the write, since
        // it is over when `GetOverlappedResult` returns. That waits for the pipe's own
        // word that the write was taken back, never for the other end.
        let done = unsafe {
            if WriteFile(
                self.raw(),
                bytes.as_ptr(),
                bytes.len() as u32,
                null_mut(),
                overlapped,
            ) == 0
            {
                match GetLastError() {
                    // There is no room for it.
                    ERROR_IO_PENDING => CancelIoEx(self.raw(), overlapped),
                    error => return Err(io::Error::from_raw_os_error(error as i32)),
                };
            }
            GetOverlappedResult(self.raw(), overlapped, &mut written, 1)
        };
        if done == 0 {
            // SAFETY: takes nothing.
            return Err(match unsafe { GetLastError() } {
                ERROR_OPERATION_ABORTED => io::ErrorKind::WouldBlock.into(),
                error => io::Error::from_raw_os_error(error as i32),
            });
        }
        if written as usize == bytes.len() {
            Ok(())
        } else {
            Err(io::ErrorKind::WouldBlock.into())
        }
    }

    /// Wait, for as long as it takes, for somebody to open the other end, calling
    /// `meanwhile` each time `every` passes.
    pub(super) fn wait_for_a_caller(
        &self,
        every: Duration,
        mut meanwhile: impl FnMut(),
    ) -> io::Result<()> {
        let event = Event::new()?;
        let mut overlapped = event.overlapped();
        let overlapped = std::ptr::addr_of_mut!(overlapped);
        let mut nothing = 0;
        // SAFETY: the handle, the event and `overlapped` outlive the call, and the wait
        // that follows it when it has not ended yet.
        unsafe {
            if ConnectNamedPipe(self.raw(), overlapped) != 0 {
                return Ok(());
            }
            match GetLastError() {
                // It came first and is there already, or has gone again and left its line
                // to be read.
                ERROR_PIPE_CONNECTED | ERROR_NO_DATA => Ok(()),
                ERROR_IO_PENDING => {
                    while matches!(event.wait(Some(Instant::now() + every)), Ok(false)) {
                        meanwhile();
                    }
                    // Waits too, should the wait above have failed: nothing may be left
                    // under way.
                    if GetOverlappedResult(self.raw(), overlapped, &mut nothing, 1) != 0 {
                        Ok(())
                    } else {
                        Err(io::Error::last_os_error())
                    }
                }
                error => Err(io::Error::from_raw_os_error(error as i32)),
            }
        }
    }
}

/// What the system fills while a read is under way.
struct Read {
    overlapped: Overlapped,
    buffer: [u8; PIPE_ROOM as usize],
}

/// Reads the lines the other end of a pipe says.
pub(super) struct Reader {
    pipe: Arc<Pipe>,
    event: Event,
    /// From a `Box`, and freed as one. No reference to it is made while a read is under way.
    read: NonNull<Read>,
    under_way: bool,
    lines: Lines,
}

// SAFETY: what it points to is its own, and any thread may take a read back. One under way
// would end with the thread that asked for it, which loses the connection and no memory.
unsafe impl Send for Reader {}

impl Reader {
    pub(super) fn new(pipe: Arc<Pipe>) -> io::Result<Self> {
        let event = Event::new()?;
        let read = Box::new(Read {
            overlapped: event.overlapped(),
            buffer: [0; PIPE_ROOM as usize],
        });
        Ok(Self {
            pipe,
            event,
            read: NonNull::from(Box::leak(read)),
            under_way: false,
            lines: Lines::default(),
        })
    }

    pub(super) fn pipe(&self) -> &Arc<Pipe> {
        &self.pipe
    }

    fn overlapped(&self) -> *mut Overlapped {
        // SAFETY: a place inside what `read` points to, which lives as long as this does.
        unsafe { std::ptr::addr_of_mut!((*self.read.as_ptr()).overlapped) }
    }

    /// Have the system read, unless it is at it. It sets the event when there is something
    /// or the connection is over. An error means that it is over.
    pub(super) fn start(&mut self) -> io::Result<()> {
        if self.under_way {
            return Ok(());
        }
        if self.pipe.has_ended() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        // SAFETY: no read is under way, so nothing else uses what `read` points to; from
        // here on the system does, until `finish` or `drop` has seen it end.
        let failed = unsafe {
            self.overlapped().write(self.event.overlapped());
            let buffer = std::ptr::addr_of_mut!((*self.read.as_ptr()).buffer);
            ReadFile(
                self.pipe.raw(),
                buffer.cast(),
                PIPE_ROOM,
                null_mut(),
                self.overlapped(),
            ) == 0
                && GetLastError() != ERROR_IO_PENDING
        };
        if failed {
            return Err(io::Error::last_os_error());
        }
        self.under_way = true;
        if self.pipe.has_ended() {
            // SAFETY: the handle is open for the call, and the read is this one's.
            unsafe { CancelIoEx(self.pipe.raw(), self.overlapped()) };
        }
        Ok(())
    }

    /// Take what the read brought, if it has ended, without waiting for it. An error means
    /// that the connection is over.
    pub(super) fn finish(&mut self) -> io::Result<()> {
        if !self.under_way {
            return Ok(());
        }
        let mut count = 0;
        // SAFETY: the handle and what `overlapped` points to are those the read was begun
        // with, and `count` is valid for the write.
        if unsafe { GetOverlappedResult(self.pipe.raw(), self.overlapped(), &mut count, 0) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_IO_INCOMPLETE as i32) {
                return Ok(());
            }
            self.under_way = false;
            return Err(error);
        }
        self.under_way = false;
        // SAFETY: the read has ended, so nothing else uses the buffer.
        let buffer = unsafe { &(*self.read.as_ptr()).buffer };
        self.lines.push(&buffer[..count as usize]);
        Ok(())
    }

    /// The next whole line of what [`Reader::finish`] took; the inner `None` is one that is
    /// too long, or not text.
    pub(super) fn held(&mut self) -> Option<Option<String>> {
        self.lines.next().map(Result::ok)
    }

    /// Wait for the next line, until `deadline` if there is one.
    pub(super) fn line(&mut self, deadline: Option<Instant>) -> io::Result<Option<String>> {
        loop {
            if let Some(line) = self.held() {
                return Ok(line);
            }
            self.start()?;
            if !self.event.wait(deadline)? {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.finish()?;
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut count = 0;
        // SAFETY: as in `finish`. The wait is for the pipe's own word that the read was
        // taken back, never for the other end; after it nothing else uses what `read`
        // points to, which came from a `Box`.
        unsafe {
            if self.under_way {
                CancelIoEx(self.pipe.raw(), self.overlapped());
                GetOverlappedResult(self.pipe.raw(), self.overlapped(), &mut count, 1);
            }
            drop(Box::from_raw(self.read.as_ptr()));
        }
    }
}

/// A source with the event it waits for behind it, as GLib allocates it.
#[repr(C)]
struct EventSource {
    source: GSource,
    event: GPollFD,
}

static EVENT_SOURCE: GSourceFuncs = GSourceFuncs {
    // Without one it is not ready by itself and sets no limit to the main loop's wait.
    prepare: None,
    check: Some(is_set),
    dispatch: Some(call_back),
    finalize: None,
    closure_callback: None,
    closure_marshal: None,
};

unsafe extern "C" fn is_set(source: *mut GSource) -> gboolean {
    // SAFETY: GLib gives a source of `EVENT_SOURCE`, which is an `EventSource`.
    unsafe { gboolean::from((*source.cast::<EventSource>()).event.revents != 0) }
}

unsafe extern "C" fn call_back(_: *mut GSource, call: GSourceFunc, data: gpointer) -> gboolean {
    // SAFETY: GLib gives the callback `source_of` set, and its data.
    call.map_or(glib::ffi::G_SOURCE_REMOVE, |call| unsafe { call(data) })
}

unsafe extern "C" fn called<F: FnMut(&mut Reader) -> glib::ControlFlow>(
    data: gpointer,
) -> gboolean {
    // SAFETY: the data `source_of` set; GLib does not call it again from inside itself.
    let (reader, call) = unsafe { &mut *data.cast::<(Reader, F)>() };
    call(reader).into_glib()
}

unsafe extern "C" fn freed<F>(data: gpointer) {
    // SAFETY: the data `source_of` set, which GLib lets go of once.
    drop(unsafe { Box::from_raw(data.cast::<(Reader, F)>()) });
}

/// A source for the main loop of the thread that began `reader`'s read, which calls `call`
/// whenever a read has ended, until that says to stop. GLib waits for the event itself:
/// `glib`'s own sources of this kind are for Unix alone.
pub(super) fn source_of<F>(
    reader: Reader,
    name: &CStr,
    priority: glib::Priority,
    call: F,
) -> glib::Source
where
    F: FnMut(&mut Reader) -> glib::ControlFlow + Send + 'static,
{
    let event = GPollFD {
        fd: reader.event.0.as_raw_handle() as _,
        events: glib::ffi::G_IO_IN as _,
        revents: 0,
    };
    let data = Box::into_raw(Box::new((reader, call)));
    // SAFETY: GLib allocates and zeroes an `EventSource`, whose `event` stays where it is
    // for as long as the source lives; it does not write to the functions. The data is
    // GLib's to give to `called` and, once, to `freed`. The event is open for as long as it
    // is polled: `freed` closes it, when the source is destroyed or has said to stop.
    unsafe {
        let functions = std::ptr::addr_of!(EVENT_SOURCE).cast_mut();
        let source = glib::ffi::g_source_new(functions, std::mem::size_of::<EventSource>() as u32);
        let polled = std::ptr::addr_of_mut!((*source.cast::<EventSource>()).event);
        polled.write(event);
        glib::ffi::g_source_add_poll(source, polled);
        glib::ffi::g_source_set_name(source, name.as_ptr());
        glib::ffi::g_source_set_priority(source, priority.into_glib());
        glib::ffi::g_source_set_callback(source, Some(called::<F>), data.cast(), Some(freed::<F>));
        from_glib_full(source)
    }
}

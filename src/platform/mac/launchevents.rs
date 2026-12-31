//! What macOS asks of this process by Apple event rather than by argument: the documents
//! it was started with, and those it is handed while it runs.
//!
//! ## The documents of its own start
//!
//! Finder and `open` start an application and then send it the documents, or the news that
//! there are none, as its first Apple event. GTK reads that event only once the application
//! runs. A launch that hands over to a running copy never gets there, and the document was
//! lost: the running copy was asked for an empty window instead (measured). So
//! [`documents_of_this_start`] waits for that event before anything is decided, and the
//! documents become arguments like those of any other launch.
//!
//! AppKit does the receiving: an event is dispatched from inside `nextEventMatchingMask:`,
//! to whoever is installed for it. GTK later uses the same `NSApplication`. The event is
//! consumed here, and AppKit announces the launch as finished without it
//! (`tests/MANUAL-TEST.md` 33.j).
//!
//! macOS itself can lose the document: `open` of an application just copied to the disk
//! sometimes sends the event of a start without any (`oapp`), and nothing afterwards
//! (macOS 27.3.1, about 1 start in 20, and also of a program with none of our code).
//! Such a start cannot be told from a plain one, so the log names the event.
//!
//! ## The documents it is handed while running
//!
//! macOS gives a document opened from Finder to whichever copy of the application has run
//! longest, whatever its session. One that belongs to a named session passes it on
//! ([`belongs_to_the_everyday_session`], TDD 33.16).

use std::ffi::{c_char, c_double, c_long, c_ulong, c_void, OsString};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

type Id = *mut c_void;
type Sel = *const c_void;
type OsErr = i16;
type OsStatus = i32;
type FourCharCode = u32;
type CfIndex = isize;

/// `AEDesc`, which the header packs to two bytes: `data` is at 4.
#[repr(C, packed(2))]
struct AeDesc {
    kind: FourCharCode,
    data: *mut c_void,
}

type Handler = extern "C" fn(*const AeDesc, *mut AeDesc, *mut c_void) -> OsErr;

const CORE_EVENT_CLASS: FourCharCode = u32::from_be_bytes(*b"aevt");
const OPEN_APPLICATION: FourCharCode = u32::from_be_bytes(*b"oapp");
const OPEN_DOCUMENTS: FourCharCode = u32::from_be_bytes(*b"odoc");
const DIRECT_OBJECT: FourCharCode = u32::from_be_bytes(*b"----");
const LIST: FourCharCode = u32::from_be_bytes(*b"list");
const FILE_URL: FourCharCode = u32::from_be_bytes(*b"furl");
const EVENT_ID: FourCharCode = u32::from_be_bytes(*b"evid");
const TYPE_TYPE: FourCharCode = u32::from_be_bytes(*b"type");

const UTF8: u32 = 0x0800_0100;
const POSIX: CfIndex = 0;
const PATH_BYTES: usize = 4096;

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn AEGetEventHandler(
        class: FourCharCode,
        id: FourCharCode,
        handler: *mut Option<Handler>,
        refcon: *mut *mut c_void,
        system: u8,
    ) -> OsErr;
    fn AEInstallEventHandler(
        class: FourCharCode,
        id: FourCharCode,
        handler: Option<Handler>,
        refcon: *mut c_void,
        system: u8,
    ) -> OsErr;
    fn AERemoveEventHandler(
        class: FourCharCode,
        id: FourCharCode,
        handler: Option<Handler>,
        system: u8,
    ) -> OsErr;
    fn AEGetParamDesc(
        event: *const AeDesc,
        key: FourCharCode,
        wanted: FourCharCode,
        result: *mut AeDesc,
    ) -> OsErr;
    fn AECountItems(list: *const AeDesc, count: *mut c_long) -> OsErr;
    fn AEGetNthDesc(
        list: *const AeDesc,
        index: c_long,
        wanted: FourCharCode,
        key: *mut FourCharCode,
        result: *mut AeDesc,
    ) -> OsErr;
    fn AEGetDescDataSize(desc: *const AeDesc) -> c_long;
    fn AEGetDescData(desc: *const AeDesc, data: *mut c_void, size: c_long) -> OsStatus;
    fn AEGetAttributePtr(
        event: *const AeDesc,
        key: FourCharCode,
        wanted: FourCharCode,
        kind: *mut FourCharCode,
        data: *mut c_void,
        size: c_long,
        actual: *mut c_long,
    ) -> OsErr;
    fn AEDisposeDesc(desc: *mut AeDesc) -> OsErr;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFURLCreateWithBytes(
        allocator: *const c_void,
        bytes: *const u8,
        length: CfIndex,
        encoding: u32,
        base: *const c_void,
    ) -> *const c_void;
    fn CFURLCreateFilePathURL(
        allocator: *const c_void,
        url: *const c_void,
        error: *mut *const c_void,
    ) -> *const c_void;
    /// Unlike `CFURLGetFileSystemRepresentation`, keeps an accented name as it is spelled.
    fn CFURLCopyFileSystemPath(url: *const c_void, style: CfIndex) -> *const c_void;
    fn CFStringGetCString(
        string: *const c_void,
        buffer: *mut u8,
        size: CfIndex,
        encoding: u32,
    ) -> u8;
    fn CFRelease(object: *const c_void);
    static kCFRunLoopDefaultMode: Id;
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    /// Untyped on purpose; see `fullscreen.rs`. Each use transmutes it to the exact
    /// signature of the selector it sends, which aarch64 requires.
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// How long the first event may take. It has always come, within 25 ms (measured); without
/// it the launch goes on, and GTK takes the event whenever it does come.
const PATIENCE: Duration = Duration::from_secs(2);

/// One turn of waiting for it: AppKit does not return from its wait when it has dispatched
/// one.
const TURN_SECS: c_double = 0.004;

/// `NSEventTypeAppKitDefined`, which AppKit has to be sent to go on starting. An Apple
/// event is received only by a wait for events of every kind (measured: one for a single
/// kind never got it). Any other kind is for a window, and there is none yet.
const APPKIT_DEFINED: c_ulong = 13;

/// What the first event brought.
struct Arrived {
    id: Option<FourCharCode>,
    documents: Vec<PathBuf>,
}

/// It, from the handler to the one waiting for it.
static ARRIVED: Mutex<Option<Arrived>> = Mutex::new(None);

/// Whether this process's start event is still to come, not having come in time.
static START: StartEvent = StartEvent::new();

/// What AppKit had in place for the start event that names no document.
static APPKIT_ON_START: OnceLock<(Handler, usize)> = OnceLock::new();

/// The start event that did not come in time. Until it has come, the documents handed to
/// this process are those of its own start; from then on they are Finder's.
struct StartEvent {
    due: AtomicBool,
}

impl StartEvent {
    const fn new() -> Self {
        Self {
            due: AtomicBool::new(false),
        }
    }

    fn is_late(&self) {
        self.due.store(true, Ordering::Relaxed);
    }

    /// Whether it was still due.
    fn has_come(&self) -> bool {
        self.due.swap(false, Ordering::Relaxed)
    }

    /// Whether what is being opened is the everyday session's: this process has a `named`
    /// session, and the documents come by Apple event (`from_finder`) but not with its own
    /// start, which they are otherwise the late event of.
    fn passes_on(&self, named: bool, from_finder: bool) -> bool {
        named && from_finder && !self.has_come()
    }
}

/// The documents this process was started with by Finder, `open` or anything else that asks
/// Launch Services; none for a launch from a terminal, whose documents are arguments. Call
/// once, before GTK is initialised, on the main thread.
pub(crate) fn documents_of_this_start() -> Vec<PathBuf> {
    if !is_started_by_launch_services() {
        return Vec::new();
    }
    let events = [OPEN_APPLICATION, OPEN_DOCUMENTS];
    let previous = events.map(|id| install(id, Some(first_event), std::ptr::null_mut()));
    let since = Instant::now();
    let arrived = loop {
        let arrived = arrived_so_far();
        if arrived.is_some() || since.elapsed() > PATIENCE {
            break arrived;
        }
        receive_for_a_moment();
    };
    for (id, (handler, refcon)) in events.into_iter().zip(previous) {
        install(id, handler, refcon);
    }
    match arrived {
        Some(Arrived { id, documents }) => {
            log::info!(
                "macOS started this copy with {} document(s) (event {}), known after {} ms",
                documents.len(),
                name_of(id),
                since.elapsed().as_millis()
            );
            documents
        }
        None => {
            log::warn!("macOS did not say what this copy was started for");
            START.is_late();
            Vec::new()
        }
    }
}

fn arrived_so_far() -> Option<Arrived> {
    ARRIVED.lock().ok().and_then(|mut arrived| arrived.take())
}

/// An event's id as Apple writes it, such as `odoc`.
fn name_of(id: Option<FourCharCode>) -> String {
    id.map_or_else(
        || "unknown".to_owned(),
        |id| id.to_be_bytes().escape_ascii().to_string(),
    )
}

/// Whether what the application is being asked to open just now came to a named session
/// from Finder while it ran, and is therefore the everyday session's. To be asked from
/// the application's `open` handler, which GTK runs while the event is being handled.
pub(crate) fn belongs_to_the_everyday_session() -> bool {
    START.passes_on(sessions::current().is_some(), handling_documents())
}

/// Hear a late start event that names no document, after which every document is Finder's.
/// To be called at the application's `startup`: AppKit has put its own handler in place by
/// then, which this one goes before, and has not received the event yet (measured).
///
/// The application's `activate` says nothing about it. Started without arguments it
/// activates itself, and only then receives its start event. Measured from its start, with
/// nobody waiting for the event before: `activate` at 238 ms and the event at 250 ms when
/// that names nothing, 99 and 109 ms when it names a document.
pub(crate) fn hear_a_late_start() {
    if !START.due.load(Ordering::Relaxed) {
        return;
    }
    let (appkit, refcon) = install(OPEN_APPLICATION, Some(late_start), std::ptr::null_mut());
    if let Some(appkit) = appkit {
        let _ = APPKIT_ON_START.set((appkit, refcon as usize));
    }
}

extern "C" fn late_start(event: *const AeDesc, reply: *mut AeDesc, _: *mut c_void) -> OsErr {
    if START.has_come() {
        log::info!("macOS started this copy with no document, known late");
    }
    match APPKIT_ON_START.get() {
        Some((appkit, refcon)) => appkit(event, reply, *refcon as *mut c_void),
        None => 0,
    }
}

/// `launchd` is the parent of what it starts, and tells each its service's name.
fn is_started_by_launch_services() -> bool {
    std::os::unix::process::parent_id() == 1
        && std::env::var_os("XPC_SERVICE_NAME")
            .is_some_and(|name| name.to_string_lossy().starts_with("application."))
}

/// Put `handler` in place for the event `id`, or none, and return what was there.
fn install(
    id: FourCharCode,
    handler: Option<Handler>,
    refcon: *mut c_void,
) -> (Option<Handler>, *mut c_void) {
    let (mut before, mut refcon_before) = (None, std::ptr::null_mut());
    // SAFETY: both results are valid for the write, and are left as they are when nothing
    // is installed. A handler is a function of this program, or what was read here before.
    unsafe {
        AEGetEventHandler(CORE_EVENT_CLASS, id, &mut before, &mut refcon_before, 0);
        match handler {
            Some(_) => AEInstallEventHandler(CORE_EVENT_CLASS, id, handler, refcon, 0),
            None => AERemoveEventHandler(CORE_EVENT_CLASS, id, before, 0),
        };
    }
    (before, refcon_before)
}

extern "C" fn first_event(event: *const AeDesc, _: *mut AeDesc, _: *mut c_void) -> OsErr {
    // SAFETY: the Apple Event Manager gives a valid event for the length of the call.
    let (id, documents) = unsafe { (event_id(event), documents(event)) };
    if let Ok(mut arrived) = ARRIVED.lock() {
        let empty = Arrived {
            id,
            documents: Vec::new(),
        };
        arrived.get_or_insert(empty).documents.extend(documents);
    }
    0
}

/// The files `event` names; none for one that names none.
///
/// # Safety
/// `event` must be a valid Apple event.
unsafe fn documents(event: *const AeDesc) -> Vec<PathBuf> {
    let mut found = Vec::new();
    // SAFETY: every descriptor is one the call before it filled in, and is disposed of once.
    unsafe {
        let mut list = AeDesc::empty();
        if AEGetParamDesc(event, DIRECT_OBJECT, LIST, &mut list) != 0 {
            return found;
        }
        let mut count = 0;
        AECountItems(&list, &mut count);
        for index in 1..=count {
            let (mut key, mut item) = (0, AeDesc::empty());
            if AEGetNthDesc(&list, index, FILE_URL, &mut key, &mut item) != 0 {
                log::warn!("macOS named a document that is no file");
                continue;
            }
            let size = AEGetDescDataSize(&item);
            let mut url = vec![0_u8; usize::try_from(size).unwrap_or(0)];
            if AEGetDescData(&item, url.as_mut_ptr().cast(), size) == 0 {
                found.extend(path_of(&url));
            }
            AEDisposeDesc(&mut item);
        }
        AEDisposeDesc(&mut list);
    }
    found
}

impl AeDesc {
    fn empty() -> Self {
        Self {
            kind: u32::from_be_bytes(*b"null"),
            data: std::ptr::null_mut(),
        }
    }
}

/// The path a `file:` URL names, one that refers to a file by number included.
fn path_of(url: &[u8]) -> Option<PathBuf> {
    let mut path = vec![0_u8; PATH_BYTES];
    // SAFETY: `url` and `path` are given with their own lengths. What a `Create` or
    // `Copy` function returns is released once; a path is NUL-terminated within the buffer or refused.
    let named = unsafe {
        let nowhere = std::ptr::null();
        let given =
            CFURLCreateWithBytes(nowhere, url.as_ptr(), url.len() as CfIndex, UTF8, nowhere);
        if given.is_null() {
            return None;
        }
        let by_path = CFURLCreateFilePathURL(nowhere, given, std::ptr::null_mut());
        let best = if by_path.is_null() { given } else { by_path };
        let text = CFURLCopyFileSystemPath(best, POSIX);
        let named = if text.is_null() {
            0
        } else {
            let named = CFStringGetCString(text, path.as_mut_ptr(), PATH_BYTES as CfIndex, UTF8);
            CFRelease(text);
            named
        };
        if !by_path.is_null() {
            CFRelease(by_path);
        }
        CFRelease(given);
        named
    };
    if named == 0 {
        return None;
    }
    path.truncate(path.iter().position(|byte| *byte == 0)?);
    Some(PathBuf::from(OsString::from_vec(path)))
}

/// Let AppKit receive what has come, for [`TURN_SECS`] at most.
fn receive_for_a_moment() {
    // SAFETY: the class and selector names are NUL-terminated literals. Each `objc_msgSend`
    // is called through a pointer with the exact signature of the selector it sends, on the
    // main thread; the pool frees what AppKit autoreleases.
    unsafe {
        let msg_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let date: extern "C" fn(Id, Sel, c_double) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let next: extern "C" fn(Id, Sel, c_ulong, Id, Id, bool) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let kind: extern "C" fn(Id, Sel) -> c_ulong =
            std::mem::transmute(objc_msgSend as *const ());
        let send: extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
        let pool = objc_autoreleasePoolPush();
        let app = msg_id(
            objc_getClass(c"NSApplication".as_ptr()),
            sel_registerName(c"sharedApplication".as_ptr()),
        );
        let until = date(
            objc_getClass(c"NSDate".as_ptr()),
            sel_registerName(c"dateWithTimeIntervalSinceNow:".as_ptr()),
            TURN_SECS,
        );
        let event = next(
            app,
            sel_registerName(c"nextEventMatchingMask:untilDate:inMode:dequeue:".as_ptr()),
            c_ulong::MAX,
            until,
            kCFRunLoopDefaultMode,
            true,
        );
        if !event.is_null() && kind(event, sel_registerName(c"type".as_ptr())) == APPKIT_DEFINED {
            send(app, sel_registerName(c"sendEvent:".as_ptr()), event);
        }
        objc_autoreleasePoolPop(pool);
    }
}

/// Whether AppKit is handling a request to open documents at this moment.
fn handling_documents() -> bool {
    // SAFETY: as in `receive_for_a_moment`; `aeDesc` returns the descriptor the event
    // object owns, which lives as long as the event is being handled, which it is while
    // the manager calls it current.
    unsafe {
        let msg_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let desc: extern "C" fn(Id, Sel) -> *const AeDesc =
            std::mem::transmute(objc_msgSend as *const ());
        let pool = objc_autoreleasePoolPush();
        let manager = msg_id(
            objc_getClass(c"NSAppleEventManager".as_ptr()),
            sel_registerName(c"sharedAppleEventManager".as_ptr()),
        );
        let event = msg_id(manager, sel_registerName(c"currentAppleEvent".as_ptr()));
        let asked = !event.is_null()
            && event_id(desc(event, sel_registerName(c"aeDesc".as_ptr()))) == Some(OPEN_DOCUMENTS);
        objc_autoreleasePoolPop(pool);
        asked
    }
}

/// # Safety
/// `event` must be null or a valid Apple event.
unsafe fn event_id(event: *const AeDesc) -> Option<FourCharCode> {
    if event.is_null() {
        return None;
    }
    let (mut id, mut kind, mut actual) = (0_u32, 0, 0);
    // SAFETY: four bytes are asked for and `id` has them.
    let got = unsafe {
        AEGetAttributePtr(
            event,
            EVENT_ID,
            TYPE_TYPE,
            &mut kind,
            std::ptr::addr_of_mut!(id).cast(),
            4,
            &mut actual,
        )
    };
    (got == 0).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_url_names_its_path() {
        for (url, path) in [
            ("file:///tmp/a%20b%2A.md", Some("/tmp/a b*.md")),
            ("file:///tmp/caf%C3%A9.md", Some("/tmp/café.md")),
            ("", None),
        ] {
            assert_eq!(path_of(url.as_bytes()), path.map(PathBuf::from), "{url}");
        }
    }

    /// Mutations: without `!` in `passes_on` the start's own documents go away; without
    /// the swap Finder's stay for good.
    #[test]
    fn only_documents_from_finder_after_the_start_leave_a_named_session() {
        let start = StartEvent::new();
        assert!(start.passes_on(true, true), "handed over while running");
        assert!(!start.passes_on(false, true), "the everyday session's own");
        assert!(!start.passes_on(true, false), "named on a command line");

        start.is_late();
        assert!(!start.passes_on(true, false), "says nothing of the start");
        assert!(!start.passes_on(true, true), "the late start's own");
        assert!(start.passes_on(true, true), "and those after it");
    }

    /// Mutation: without `has_come` in `late_start` the document stays.
    #[test]
    fn a_late_start_that_named_nothing_leaves_later_documents_to_finder() {
        START.is_late();
        let event = Event::new(OPEN_APPLICATION, None);
        assert_eq!(
            late_start(&event.0, &mut AeDesc::empty(), std::ptr::null_mut()),
            0
        );
        assert!(START.passes_on(true, true));
    }

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn AECreateAppleEvent(
            class: FourCharCode,
            id: FourCharCode,
            target: *const AeDesc,
            return_id: i16,
            transaction: i32,
            result: *mut AeDesc,
        ) -> OsErr;
        fn AECreateList(
            factoring: *const c_void,
            size: c_long,
            is_record: u8,
            result: *mut AeDesc,
        ) -> OsErr;
        fn AEPutPtr(
            list: *mut AeDesc,
            index: c_long,
            kind: FourCharCode,
            data: *const c_void,
            size: c_long,
        ) -> OsErr;
        fn AEPutParamDesc(event: *mut AeDesc, key: FourCharCode, value: *const AeDesc) -> OsErr;
    }

    const ANY_RETURN_ID: i16 = -1;
    const TRUE_OR_FALSE: FourCharCode = u32::from_be_bytes(*b"bool");

    /// An event as macOS sends it, naming a list of `(type, data)`.
    struct Event(AeDesc);

    impl Event {
        fn new(id: FourCharCode, named: Option<&[(FourCharCode, &[u8])]>) -> Self {
            let (mut event, nobody) = (AeDesc::empty(), AeDesc::empty());
            // SAFETY: every descriptor is valid for the write, every length is its data's
            // own, and the list is disposed of once the event has its copy.
            unsafe {
                let made =
                    AECreateAppleEvent(CORE_EVENT_CLASS, id, &nobody, ANY_RETURN_ID, 0, &mut event);
                assert_eq!(made, 0);
                if let Some(named) = named {
                    let mut list = AeDesc::empty();
                    assert_eq!(AECreateList(std::ptr::null(), 0, 0, &mut list), 0);
                    for (kind, data) in named {
                        let size = data.len() as c_long;
                        assert_eq!(AEPutPtr(&mut list, 0, *kind, data.as_ptr().cast(), size), 0);
                    }
                    assert_eq!(AEPutParamDesc(&mut event, DIRECT_OBJECT, &list), 0);
                    AEDisposeDesc(&mut list);
                }
            }
            Self(event)
        }

        fn documents(&self) -> Vec<PathBuf> {
            // SAFETY: `new` made a valid event, which lives as long as `self`.
            unsafe { documents(&self.0) }
        }
    }

    impl Drop for Event {
        fn drop(&mut self) {
            // SAFETY: made by `new`, and disposed of here only.
            unsafe { AEDisposeDesc(&mut self.0) };
        }
    }

    /// Mutations: a list read from 0 or short of its last; an item that is no file ending
    /// the list instead of being passed over.
    #[test]
    fn an_event_names_its_documents_in_order_and_nothing_else() {
        let event = Event::new(
            OPEN_DOCUMENTS,
            Some(&[
                (FILE_URL, b"file:///tmp/one%20a.md"),
                (TRUE_OR_FALSE, &[1]),
                (FILE_URL, "file:///tmp/caf%C3%A9.md".as_bytes()),
            ]),
        );
        let named = ["/tmp/one a.md", "/tmp/café.md"].map(PathBuf::from);
        assert_eq!(event.documents(), named);
        // SAFETY: a valid event, alive for the call.
        assert_eq!(unsafe { event_id(&event.0) }, Some(OPEN_DOCUMENTS));

        assert!(Event::new(OPEN_DOCUMENTS, Some(&[])).documents().is_empty());
        assert!(Event::new(OPEN_APPLICATION, None).documents().is_empty());
    }

    /// The log tells a start macOS sent no document with from one whose document could not be
    /// read. Mutation: the id not asked of the event.
    #[test]
    fn the_first_event_is_known_by_its_id_whatever_it_names() {
        for (id, named, name, count) in [
            (OPEN_APPLICATION, None, "oapp", 0),
            (OPEN_DOCUMENTS, None, "odoc", 0),
            (
                OPEN_DOCUMENTS,
                Some(&[(FILE_URL, &b"file:///tmp/a.md"[..])][..]),
                "odoc",
                1,
            ),
        ] {
            let event = Event::new(id, named);
            first_event(&event.0, &mut AeDesc::empty(), std::ptr::null_mut());
            let arrived = arrived_so_far().unwrap();
            assert_eq!(name_of(arrived.id), name);
            assert_eq!(arrived.documents.len(), count);
        }
        assert_eq!(name_of(None), "unknown");
    }

    #[test]
    fn a_test_program_was_started_with_no_documents_and_is_handling_none() {
        assert!(documents_of_this_start().is_empty());
        assert!(!handling_documents());
    }
}

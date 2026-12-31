//! Which application is frontmost, via `-[NSWorkspace frontmostApplication]`.
//!
//! A copy asks it before it takes the front (`giveway.rs`). The process is asked for by tests
//! alone: a GTK test whose window never becomes active must tell "another
//! application holds the front" (the suite running behind a developer's other work)
//! from "this window failed to activate" (a regression). Only the first is a reason
//! to skip.

use std::ffi::{c_char, c_void, CStr};

// Declared by hand rather than by taking `objc2`, as `pasteboard.rs` does: three
// public, ABI-stable symbols.
type Id = *mut c_void;
type Sel = *const c_void;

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

/// The pid of the frontmost application, or `None` if the runtime does not answer
/// (no `NSWorkspace`, or no frontmost application at all).
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn frontmost_pid() -> Option<i32> {
    // SAFETY: `-[NSRunningApplication processIdentifier]` returns pid_t, an `i32`, and
    // `msg_pid` carries exactly that signature.
    with_frontmost(|app| unsafe {
        let pid_of = sel_registerName(c"processIdentifier".as_ptr());
        let msg_pid: extern "C" fn(Id, Sel) -> i32 = std::mem::transmute(objc_msgSend as *const ());
        Some(msg_pid(app, pid_of))
    })
}

/// The bundle identifier of the frontmost application (`com.apple.Terminal`), or `None`
/// when there is none or it has none.
pub(crate) fn frontmost_bundle_id() -> Option<String> {
    with_frontmost(bundle_id_of)
}

/// The bundle identifier of this process, or `None` outside a bundle.
pub(crate) fn own_bundle_id() -> Option<String> {
    with(
        c"NSRunningApplication",
        &[c"currentApplication"],
        bundle_id_of,
    )
}

/// The bundle identifier of `app`, an `NSRunningApplication`.
fn bundle_id_of(app: Id) -> Option<String> {
    // SAFETY: `-[NSRunningApplication bundleIdentifier]` returns an NSString (or nil) and
    // `-[NSString UTF8String]` a NUL-terminated buffer the string owns, valid until the
    // pool in `with` pops; it is copied out before then.
    unsafe {
        let bundle_id = sel_registerName(c"bundleIdentifier".as_ptr());
        let utf8 = sel_registerName(c"UTF8String".as_ptr());
        let msg_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let msg_str: extern "C" fn(Id, Sel) -> *const c_char =
            std::mem::transmute(objc_msgSend as *const ());
        let name = msg_id(app, bundle_id);
        if name.is_null() {
            return None;
        }
        let chars = msg_str(name, utf8);
        (!chars.is_null()).then(|| CStr::from_ptr(chars).to_string_lossy().into_owned())
    }
}

/// `read` applied to the frontmost `NSRunningApplication`, or `None` if the runtime does not
/// answer.
fn with_frontmost<T>(read: impl FnOnce(Id) -> Option<T>) -> Option<T> {
    with(
        c"NSWorkspace",
        &[c"sharedWorkspace", c"frontmostApplication"],
        read,
    )
}

/// `read` applied to what `class` answers to the messages `path`, each sent to the answer to
/// the one before, inside an autorelease pool; `None` if one is nil. Each must take nothing
/// and return an object.
fn with<T>(class: &CStr, path: &[&CStr], read: impl FnOnce(Id) -> Option<T>) -> Option<T> {
    // SAFETY: the names are NUL-terminated, and the runtime interns what it returns. Each
    // `objc_msgSend` is called through a pointer carrying the exact signature of the selectors
    // the callers above pass (→ id); a message to nil answers nil. Every object is +0 and only
    // read; the pool around the exchange frees anything AppKit autoreleases.
    unsafe {
        let msg_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let pool = objc_autoreleasePoolPush();
        let object = path
            .iter()
            .fold(objc_getClass(class.as_ptr()), |object, name| {
                msg_id(object, sel_registerName(name.as_ptr()))
            });
        let answer = if object.is_null() { None } else { read(object) };
        objc_autoreleasePoolPop(pool);
        answer
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
/// Whether `pid` is this process's parent, or the parent's parent, and so on up to
/// `launchd`. Bounded, so a cycle in a racing process table cannot hang a test.
pub(crate) fn is_ancestor(pid: i32) -> bool {
    let Ok(mut current) = i32::try_from(std::os::unix::process::parent_id()) else {
        return false;
    };
    for _ in 0..64 {
        if current == pid {
            return true;
        }
        if current <= 1 {
            return false;
        }
        match parent_of(current) {
            Some(parent) => current = parent,
            None => return false,
        }
    }
    false
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
/// The parent pid of `pid`, from `proc_pidinfo(PROC_PIDTBSDINFO)`, or `None` when the
/// process is gone or not ours to read.
fn parent_of(pid: i32) -> Option<i32> {
    // SAFETY: `proc_bsdinfo` is plain data, so all-zero is a valid value to overwrite.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = libc::c_int::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: `info` is a writable `proc_bsdinfo` of exactly `size` bytes, the buffer
    // PROC_PIDTBSDINFO fills; the call writes no more than `size`.
    let written =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    (written == size)
        .then(|| i32::try_from(info.pbi_ppid).ok())
        .flatten()
}

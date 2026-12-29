//! macOS only. Tells a quit that ends the session from one the reader asked for (TDD 22.21).
//!
//! ## What the platform does, and why it is a problem here
//!
//! Signing out, shutting down and restarting send each application the same `quit` Apple event
//! as the Dock's Quit. GTK (4.24.1, `gtkapplication-quartz.c`) turns every one into the
//! application's `quit` action, and answers "cancelled" whatever the action does; it never
//! emits `query-end` here. So the reader's question about unsaved changes held the sign-out up,
//! and even an application that closed had told the system that it refused.
//!
//! ## What this supplies
//!
//! The reason the event carries (`kAEQuitReason`), which AppKit keeps only while the event is
//! being handled, and a way to hold GTK's answer back. The application then ends without having
//! given one, and the sender gets a reply that carries no error. MEASURED (macOS 27.3, arm64)
//! with events sent by a program of our own, not with a real sign-out.

use std::ffi::{c_char, c_void};

type Id = *mut c_void;
type Sel = *const c_void;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    /// Untyped on purpose; see `fullscreen.rs`.
    fn objc_msgSend();
}

/// `kAEQuitReason`, `AERegistry.h`.
const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");

/// Whether the quit being handled comes from the system ending the session. Its answer is then
/// held back, so the caller has to end the application.
pub(crate) fn take() -> bool {
    let manager = manager();
    // SAFETY: AppKit's shared manager, on the main thread; NULL when no event is handled.
    let event = unsafe { object(manager, c"currentAppleEvent") };
    let ends = reason_of(event).is_some_and(ends_the_session);
    if ends {
        // SAFETY: as above. The suspension's id is needed only to answer later.
        unsafe { object(manager, c"suspendCurrentAppleEvent") };
    }
    ends
}

/// `kAEShutDown`, `kAERestart` and `kAEReallyLogOut`. The fourth reason of `AERegistry.h`,
/// `kAEQuitAll`, leaves the session running.
fn ends_the_session(reason: u32) -> bool {
    matches!(&reason.to_be_bytes(), b"shut" | b"rest" | b"rlgo")
}

/// The reason in a `quit` event, an attribute of it. NULL and an event without one have none.
fn reason_of(event: Id) -> Option<u32> {
    if event.is_null() {
        return None;
    }
    // SAFETY: a live `NSAppleEventDescriptor`, messaged through pointers of the selectors'
    // exact signatures; what it returns is borrowed from the autorelease pool and read at once.
    unsafe {
        let by_keyword: extern "C" fn(Id, Sel, u32) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let code: extern "C" fn(Id, Sel) -> u32 = std::mem::transmute(objc_msgSend as *const ());
        let sel = sel_registerName(c"attributeDescriptorForKeyword:".as_ptr());
        let reason = by_keyword(event, sel, QUIT_REASON);
        if reason.is_null() {
            return None;
        }
        // Zero for a descriptor of the other type.
        [c"enumCodeValue", c"typeCodeValue"]
            .iter()
            .map(|name| code(reason, sel_registerName(name.as_ptr())))
            .find(|code| *code != 0)
    }
}

fn manager() -> Id {
    // SAFETY: AppKit is linked, so the class exists.
    unsafe {
        object(
            objc_getClass(c"NSAppleEventManager".as_ptr()),
            c"sharedAppleEventManager",
        )
    }
}

/// Send `receiver` a message without arguments that returns an object or a pointer.
///
/// # Safety
/// `receiver` is NULL or live, and `name` such a selector of it.
unsafe fn object(receiver: Id, name: &std::ffi::CStr) -> Id {
    // SAFETY: the signature the caller promises.
    unsafe {
        let send: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        send(receiver, sel_registerName(name.as_ptr()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `quit` event with `reason`, made as the system makes one.
    fn quit_event(reason: Option<(&std::ffi::CStr, &[u8; 4])>) -> Id {
        // SAFETY: class methods and one setter, through pointers of their exact signatures.
        unsafe {
            let class = objc_getClass(c"NSAppleEventDescriptor".as_ptr());
            let event: extern "C" fn(Id, Sel, u32, u32, Id, i16, i32) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let coded: extern "C" fn(Id, Sel, u32) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let set: extern "C" fn(Id, Sel, Id, u32) =
                std::mem::transmute(objc_msgSend as *const ());
            let name = c"appleEventWithEventClass:eventID:targetDescriptor:returnID:transactionID:";
            let event = event(
                class,
                sel_registerName(name.as_ptr()),
                u32::from_be_bytes(*b"aevt"),
                u32::from_be_bytes(*b"quit"),
                std::ptr::null_mut(),
                -1,
                0,
            );
            if let Some((make, code)) = reason {
                set(
                    event,
                    sel_registerName(c"setAttributeDescriptor:forKeyword:".as_ptr()),
                    coded(
                        class,
                        sel_registerName(make.as_ptr()),
                        u32::from_be_bytes(*code),
                    ),
                    QUIT_REASON,
                );
            }
            event
        }
    }

    /// TDD 22.21, and Cmd+Q and the Dock's Quit, which go on asking. Mutation: any reason in
    /// `ends_the_session` left out or `quia` added.
    #[test]
    fn only_a_quit_that_ends_the_session_is_the_systems() {
        let ends = |event| reason_of(event).is_some_and(ends_the_session);
        for make in [c"descriptorWithEnumCode:", c"descriptorWithTypeCode:"] {
            for reason in [b"shut", b"rest", b"rlgo"] {
                assert!(ends(quit_event(Some((make, reason)))), "{reason:?}");
            }
            assert!(!ends(quit_event(Some((make, b"quia")))));
        }
        assert!(!ends(quit_event(None)), "the Dock's Quit");
        assert!(!ends(std::ptr::null_mut()), "Cmd+Q is no Apple event");
        assert!(!take(), "none is being handled");
    }
}

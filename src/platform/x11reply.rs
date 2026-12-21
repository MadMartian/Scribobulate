//! Keeping an empty clipboard reply from another program from crashing the app.
//!
//! **The GTK defect** (before GTK 4.7.2; upstream commit "x11: Don't assume valid type").
//! When a program takes the clipboard, GDK asks it which formats it offers (`TARGETS`).
//! The reply is a `SelectionNotify` event naming a property on GDK's window that should
//! hold the answer. If that property does not exist, GDK's type name for it is null, and
//! `gdkclipboard-x11.c` `gdk_x11_clipboard_request_targets_got_stream` passes the null to
//! `g_str_equal`. The process dies with nothing of the app's on the stack.
//!
//! **What this does.** An emission hook on `GdkX11Display::xevent` runs before every one of
//! GDK's own handlers. A reply that names a property which is not there is given the
//! protocol's own spelling of "no answer", a property of `None`, which GDK handles in every
//! version by reporting that the format is not available.
//!
//! One reply is left alone: a clipboard manager's to `SAVE_TARGETS`, which carries no data
//! by design, so an absent property there is still a success.
//!
//! Installed on every GTK version, because it changes nothing where GTK checks for itself.
//! Retire it when the oldest supported GTK is 4.8.

use gtk::glib;
use gtk::glib::gobject_ffi;
use gtk::glib::translate::{FromGlib, IntoGlib, ToGlibPtr};
use gtk::prelude::*;
use gtk::{gdk, glib::ffi::gpointer};
use std::cell::Cell;
use std::ffi::{c_char, c_int, c_long, c_uchar, c_ulong, c_void};

type Atom = c_ulong;

const SELECTION_NOTIFY: c_int = 31;
const NONE: Atom = 0;
const ANY_PROPERTY_TYPE: Atom = 0;
const SUCCESS: c_int = 0;

/// Xlib's `XSelectionEvent` (`X11/Xlib.h`), which an `XEvent` of that type starts with.
#[repr(C)]
struct XSelectionEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    requestor: c_ulong,
    selection: Atom,
    target: Atom,
    property: Atom,
    time: c_ulong,
}

extern "C" {
    fn gdk_x11_display_get_type() -> glib::ffi::GType;
    fn gdk_x11_get_xatom_by_name_for_display(
        display: *mut gdk::ffi::GdkDisplay,
        atom_name: *const c_char,
    ) -> Atom;
    fn gdk_x11_display_error_trap_push(display: *mut gdk::ffi::GdkDisplay);
    fn gdk_x11_display_error_trap_pop(display: *mut gdk::ffi::GdkDisplay) -> c_int;
}

#[link(name = "X11")]
extern "C" {
    fn XGetWindowProperty(
        display: *mut c_void,
        window: c_ulong,
        property: Atom,
        long_offset: c_long,
        long_length: c_long,
        delete: c_int,
        req_type: Atom,
        actual_type: *mut Atom,
        actual_format: *mut c_int,
        nitems: *mut c_ulong,
        bytes_after: *mut c_ulong,
        prop: *mut *mut c_uchar,
    ) -> c_int;
    fn XFree(data: *mut c_void) -> c_int;
}

thread_local! {
    /// Whether the emission hook is installed. Once per process, never removed.
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Install the hook, once, when the display is X11. Main thread only, after GTK has
/// initialised and before the main loop has read any event.
pub(crate) fn install() {
    // SAFETY: a GType getter with no preconditions.
    let ty = unsafe { glib::Type::from_glib(gdk_x11_display_get_type()) };
    if !gdk::Display::default().is_some_and(|d| d.type_().is_a(ty)) {
        return;
    }
    if INSTALLED.with(|i| i.replace(true)) {
        return;
    }
    // The live display keeps its class initialised, which the lookup needs.
    let Some(signal) = glib::subclass::signal::SignalId::lookup("xevent", ty) else {
        log::warn!("clipboard: GDK's X11 display has no `xevent` signal to guard");
        return;
    };
    // SAFETY: `on_xevent` matches `GSignalEmissionHook`, the signal id is valid for
    // GdkX11Display, and no user data is passed, so there is nothing to destroy.
    unsafe {
        gobject_ffi::g_signal_add_emission_hook(
            signal.into_glib(),
            0,
            Some(on_xevent),
            std::ptr::null_mut(),
            None,
        );
    }
}

/// The `GSignalEmissionHook` for `xevent`. Runs for every X event, so anything but a
/// selection reply leaves at the first test. Returns `TRUE` to stay installed.
unsafe extern "C" fn on_xevent(
    _hint: *mut gobject_ffi::GSignalInvocationHint,
    n_values: u32,
    values: *const gobject_ffi::GValue,
    _data: gpointer,
) -> glib::ffi::gboolean {
    if n_values < 2 || values.is_null() {
        return glib::ffi::GTRUE;
    }
    // SAFETY: the signal's one argument is a pointer to the `XEvent` GDK is dispatching: a
    // local of its event source, valid and writable for the whole emission. Every `XEvent`
    // starts with its type, and one of type `SelectionNotify` is an `XSelectionEvent`.
    let event = unsafe {
        let event = gobject_ffi::g_value_get_pointer(values.add(1)).cast::<XSelectionEvent>();
        if event.is_null() || (*event.cast::<c_int>()) != SELECTION_NOTIFY {
            return glib::ffi::GTRUE;
        }
        &mut *event
    };
    // A panic must not unwind into GLib's C frames.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `values[0]` is the emitting instance, and `glib::Value` is a transparent
        // wrapper over `GValue`. It is borrowed for this call only.
        let instance = unsafe { &*values.cast::<glib::Value>() };
        if let Ok(display) = instance.get::<gdk::Display>() {
            if names_an_absent_property(&display, event) {
                log::info!("clipboard: another program sent an empty reply; ignoring it");
                event.property = NONE;
            }
        }
    }));
    glib::ffi::GTRUE
}

/// Whether `event` says its answer is in a property that does not exist.
fn names_an_absent_property(display: &gdk::Display, event: &XSelectionEvent) -> bool {
    if event.property == NONE {
        return false;
    }
    let display: *mut gdk::ffi::GdkDisplay = display.to_glib_none().0;
    // SAFETY: a live GdkX11Display (only that type emits the signal) and a NUL-terminated
    // name.
    let save_targets =
        unsafe { gdk_x11_get_xatom_by_name_for_display(display, c"SAVE_TARGETS".as_ptr()) };
    if event.target == save_targets {
        return false;
    }
    let (mut type_, mut format): (Atom, c_int) = (NONE, 0);
    let (mut items, mut after): (c_ulong, c_ulong) = (0, 0);
    let mut data: *mut c_uchar = std::ptr::null_mut();
    // SAFETY: `event.display` is GDK's own live connection, the out-parameters are locals,
    // and nothing is deleted or read (zero length). The trap covers a window or atom that
    // another program made up.
    unsafe {
        gdk_x11_display_error_trap_push(display);
        let status = XGetWindowProperty(
            event.display,
            event.requestor,
            event.property,
            0,
            0,
            0,
            ANY_PROPERTY_TYPE,
            &mut type_,
            &mut format,
            &mut items,
            &mut after,
            &mut data,
        );
        if !data.is_null() {
            XFree(data.cast());
        }
        let error = gdk_x11_display_error_trap_pop(display);
        error != 0 || status != SUCCESS || type_ == NONE
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[link(name = "X11")]
    extern "C" {
        fn XOpenDisplay(name: *const c_char) -> *mut c_void;
        fn XCloseDisplay(display: *mut c_void) -> c_int;
        fn XDefaultRootWindow(display: *mut c_void) -> c_ulong;
        #[allow(clippy::too_many_arguments)]
        fn XCreateSimpleWindow(
            display: *mut c_void,
            parent: c_ulong,
            x: c_int,
            y: c_int,
            width: u32,
            height: u32,
            border: u32,
            border_colour: c_ulong,
            background: c_ulong,
        ) -> c_ulong;
        fn XInternAtom(display: *mut c_void, name: *const c_char, only_if_exists: c_int) -> Atom;
        fn XSetSelectionOwner(d: *mut c_void, sel: Atom, owner: c_ulong, time: c_ulong) -> c_int;
        fn XPending(display: *mut c_void) -> c_int;
        fn XNextEvent(display: *mut c_void, event: *mut XEvent) -> c_int;
        fn XSendEvent(
            display: *mut c_void,
            window: c_ulong,
            propagate: c_int,
            mask: c_long,
            event: *mut XEvent,
        ) -> c_int;
        fn XFlush(display: *mut c_void) -> c_int;
    }

    const SELECTION_REQUEST: c_int = 30;

    /// Xlib's `XSelectionRequestEvent`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct XSelectionRequestEvent {
        type_: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut c_void,
        owner: c_ulong,
        requestor: c_ulong,
        selection: Atom,
        target: Atom,
        property: Atom,
        time: c_ulong,
    }

    #[repr(C)]
    union XEvent {
        type_: c_int,
        request: XSelectionRequestEvent,
        reply: std::mem::ManuallyDrop<XSelectionEvent>,
        pad: [c_long; 24],
    }

    /// Another program: takes the clipboard, and answers every request by naming a property
    /// it never wrote. On a connection and a thread of its own.
    fn answer_with_nothing(answered: &AtomicU32) {
        // SAFETY: plain Xlib on a private connection used by this thread alone; every
        // event buffer is a full-size local.
        unsafe {
            let d = XOpenDisplay(std::ptr::null());
            assert!(!d.is_null(), "a second connection to the test display");
            let w = XCreateSimpleWindow(d, XDefaultRootWindow(d), 0, 0, 1, 1, 0, 0, 0);
            XSetSelectionOwner(d, XInternAtom(d, c"CLIPBOARD".as_ptr(), 0), w, 0);
            XFlush(d);
            let end = Instant::now() + Duration::from_secs(5);
            while Instant::now() < end && answered.load(Ordering::SeqCst) == 0 {
                if XPending(d) == 0 {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                let mut event = XEvent { pad: [0; 24] };
                XNextEvent(d, &mut event);
                if event.type_ != SELECTION_REQUEST {
                    continue;
                }
                let request = event.request;
                let mut reply = XEvent { pad: [0; 24] };
                reply.reply = std::mem::ManuallyDrop::new(XSelectionEvent {
                    type_: SELECTION_NOTIFY,
                    serial: 0,
                    send_event: 1,
                    display: d,
                    requestor: request.requestor,
                    selection: request.selection,
                    target: request.target,
                    property: request.property,
                    time: request.time,
                });
                XSendEvent(d, request.requestor, 0, 0, &mut reply);
                XFlush(d);
                answered.fetch_add(1, Ordering::SeqCst);
            }
            XCloseDisplay(d);
        }
    }

    /// TDD 9.45. Mutation: without the hook, GTK 4.6 kills this whole process with SIGSEGV
    /// here, which is the failure a reader met.
    #[gtktest::test]
    fn an_empty_clipboard_reply_from_another_program_is_survived() {
        // SAFETY: a GType getter with no preconditions.
        let x11 = unsafe { glib::Type::from_glib(gdk_x11_display_get_type()) };
        let display = gdk::Display::default().expect("a display");
        if !display.type_().is_a(x11) {
            return;
        }
        install();
        let answered = Arc::new(AtomicU32::new(0));
        let other = {
            let answered = answered.clone();
            std::thread::spawn(move || answer_with_nothing(&answered))
        };
        crate::testpump::until_for(
            crate::testpump::Clock::Frame,
            Duration::from_secs(5),
            "GTK to ask the other program for its formats",
            || answered.load(Ordering::SeqCst) > 0,
        );
        // The reply is on its way; reading it is where GTK 4.6 dies.
        crate::testpump::drain_for(crate::testpump::Clock::Frame, Duration::from_millis(300));
        other.join().expect("the other program ends");
        assert!(
            display.clipboard().formats().types().is_empty(),
            "a clipboard that offers nothing"
        );
    }
}

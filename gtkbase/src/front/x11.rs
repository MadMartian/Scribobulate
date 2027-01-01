//! The X calls of [`super::ask_for_the_front`]. A few GDK getters exported from `libgtk-4`
//! and a handful of Xlib calls, rather than a crate of bindings.

use super::{is_still_wanted, Active, Parties};
use gtk::gdk;
use gtk::glib;
use gtk::glib::translate::{FromGlib, ToGlibPtr};
use gtk::prelude::*;
use std::ffi::{c_char, c_int, c_long, c_uchar, c_ulong, c_void};

type XDisplay = c_void;
type XWindow = c_ulong;
type Atom = c_ulong;

extern "C" {
    fn gdk_x11_surface_get_type() -> glib::ffi::GType;
    fn gdk_x11_surface_get_xid(surface: *mut gdk::ffi::GdkSurface) -> XWindow;
    fn gdk_x11_display_get_xdisplay(display: *mut gdk::ffi::GdkDisplay) -> *mut XDisplay;
    fn gdk_x11_display_get_xrootwindow(display: *mut gdk::ffi::GdkDisplay) -> XWindow;
    fn gdk_x11_get_xatom_by_name_for_display(
        display: *mut gdk::ffi::GdkDisplay,
        name: *const c_char,
    ) -> Atom;
    fn gdk_x11_display_error_trap_push(display: *mut gdk::ffi::GdkDisplay);
    fn gdk_x11_display_error_trap_pop_ignored(display: *mut gdk::ffi::GdkDisplay);
}

/// `XClientMessageEvent`, padded to the size of `XEvent`, which `XSendEvent` reads.
#[repr(C)]
struct XClientMessageEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut XDisplay,
    window: XWindow,
    message_type: Atom,
    format: c_int,
    data: [c_long; 5],
    _pad: [c_long; 12],
}

const CLIENT_MESSAGE: c_int = 33;
const SUBSTRUCTURE_NOTIFY_MASK: c_long = 1 << 19;
const SUBSTRUCTURE_REDIRECT_MASK: c_long = 1 << 20;
/// EWMH's source indication of a request made for the reader's direct action.
const SOURCE_THE_READER: c_long = 2;
const ANY_TYPE: Atom = 0;

#[link(name = "X11")]
extern "C" {
    fn XFree(data: *mut c_void) -> c_int;
    fn XFlush(display: *mut XDisplay) -> c_int;
    fn XSendEvent(
        display: *mut XDisplay,
        w: XWindow,
        propagate: c_int,
        event_mask: c_long,
        event: *mut XClientMessageEvent,
    ) -> c_int;
    fn XGetWindowProperty(
        display: *mut XDisplay,
        w: XWindow,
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
}

/// GDK's connection, for as long as `display` is held.
struct Connection {
    display: *mut gdk::ffi::GdkDisplay,
    xdisplay: *mut XDisplay,
}

impl Connection {
    fn atom(&self, name: &std::ffi::CStr) -> Atom {
        // SAFETY: a live X11 display and a terminated name.
        unsafe { gdk_x11_get_xatom_by_name_for_display(self.display, name.as_ptr()) }
    }

    /// The first value of a property of 32-bit items.
    fn first(&self, window: XWindow, property: &std::ffi::CStr) -> Option<c_ulong> {
        let (mut type_, mut format, mut items, mut after) = (0, 0, 0, 0);
        let mut data: *mut c_uchar = std::ptr::null_mut();
        // SAFETY: GDK's live connection and locals to write to. The caller traps the error
        // of a window that has gone.
        let status = unsafe {
            XGetWindowProperty(
                self.xdisplay,
                window,
                self.atom(property),
                0,
                1,
                0,
                ANY_TYPE,
                &mut type_,
                &mut format,
                &mut items,
                &mut after,
                &mut data,
            )
        };
        if status != 0 || data.is_null() {
            return None;
        }
        let value = (format == 32)
            // SAFETY: Xlib gives 32-bit items as an array of `long`, `items` of them.
            .then(|| unsafe { std::slice::from_raw_parts(data.cast::<c_ulong>(), items as usize) })
            .and_then(|items| items.first().copied());
        // SAFETY: allocated by Xlib, freed once.
        unsafe { XFree(data.cast()) };
        value
    }

    /// The window that is active, and the id the request names it by.
    fn active(&self, root: XWindow) -> (Active, XWindow) {
        match self.first(root, c"_NET_ACTIVE_WINDOW") {
            None | Some(0) => (Active::None, 0),
            Some(window) => {
                // A toolkit may keep the time on a window of its own; GTK 4 names one and,
                // where the window manager does not list that property, writes the time on
                // the window itself.
                let used = self
                    .first(window, c"_NET_WM_USER_TIME_WINDOW")
                    .and_then(|holder| self.first(holder, c"_NET_WM_USER_TIME"))
                    .or_else(|| self.first(window, c"_NET_WM_USER_TIME"));
                let of = self.first(window, c"_NET_WM_PID").map(|pid| pid as u32);
                let used = used.map(|time| time as u32);
                (Active::Window { of, used }, window)
            }
        }
    }
}

pub(super) fn ask(window: &gtk::Window, right: &str, chosen: u32) {
    let Some(surface) = window.surface() else {
        return;
    };
    // SAFETY: a GType getter with no preconditions.
    let x11 = unsafe { glib::Type::from_glib(gdk_x11_surface_get_type()) };
    if !surface.type_().is_a(x11) {
        return;
    }
    let display = surface.display();
    let surface_ptr: *mut gdk::ffi::GdkSurface = surface.to_glib_none().0;
    let display_ptr: *mut gdk::ffi::GdkDisplay = display.to_glib_none().0;
    // SAFETY: borrowed from GObjects held for these calls; the surface was just checked to
    // be an X11 one, so its display is too.
    let (xid, xdisplay, root) = unsafe {
        (
            gdk_x11_surface_get_xid(surface_ptr),
            gdk_x11_display_get_xdisplay(display_ptr),
            gdk_x11_display_get_xrootwindow(display_ptr),
        )
    };
    let x = Connection {
        display: display_ptr,
        xdisplay,
    };
    // Another application's window may go while it is read.
    // SAFETY: a live X11 display; popped below.
    unsafe { gdk_x11_display_error_trap_push(x.display) };
    let (active, requestor) = x.active(root);
    let host = glib::host_name();
    let parties = Parties {
        right,
        own: std::process::id(),
        host: &host,
    };
    if is_still_wanted(active, chosen, &parties) {
        let mut event = XClientMessageEvent {
            type_: CLIENT_MESSAGE,
            serial: 0,
            send_event: 1,
            display: x.xdisplay,
            window: xid,
            message_type: x.atom(c"_NET_ACTIVE_WINDOW"),
            format: 32,
            data: [
                SOURCE_THE_READER,
                chosen as c_long,
                requestor as c_long,
                0,
                0,
            ],
            _pad: [0; 12],
        };
        // SAFETY: GDK's live connection; the event is a local of XEvent's size.
        unsafe {
            XSendEvent(
                x.xdisplay,
                root,
                0,
                SUBSTRUCTURE_REDIRECT_MASK | SUBSTRUCTURE_NOTIFY_MASK,
                &mut event,
            );
            XFlush(x.xdisplay);
        }
    }
    // SAFETY: pairs the push above.
    unsafe { gdk_x11_display_error_trap_pop_ignored(x.display) };
}

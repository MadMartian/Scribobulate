//! X11's two words for it: `WM_CLASS`, and the `_GTK_APPLICATION_ID` that Plasma and GNOME
//! match to a launcher first. A few calls exported from `libgtk-4` and Xlib, rather than a
//! crate of bindings.

use gtk::gdk;
use gtk::glib;
use gtk::glib::translate::{FromGlib, ToGlibPtr};
use gtk::prelude::*;
use std::ffi::{c_char, c_int, c_ulong, c_void, CStr, CString};

type XDisplay = c_void;
type XWindow = c_ulong;

const GTK_APPLICATION_ID: &CStr = c"_GTK_APPLICATION_ID";

/// Xlib's `XClassHint` (`X11/Xutil.h`).
#[repr(C)]
struct XClassHint {
    res_name: *mut c_char,
    res_class: *mut c_char,
}

extern "C" {
    fn gdk_x11_surface_get_type() -> glib::ffi::GType;
    fn gdk_x11_surface_get_xid(surface: *mut gdk::ffi::GdkSurface) -> XWindow;
    fn gdk_x11_surface_set_utf8_property(
        surface: *mut gdk::ffi::GdkSurface,
        name: *const c_char,
        value: *const c_char,
    );
    fn gdk_x11_display_get_xdisplay(display: *mut gdk::ffi::GdkDisplay) -> *mut XDisplay;
}

#[link(name = "X11")]
extern "C" {
    fn XSetClassHint(display: *mut XDisplay, w: XWindow, hint: *mut XClassHint) -> c_int;
}

/// GDK's connection and the window's ID, for as long as `surface` is held.
fn window_of(surface: &gdk::Surface) -> Option<(*mut XDisplay, XWindow)> {
    // SAFETY: a GType getter with no preconditions.
    let x11 = unsafe { glib::Type::from_glib(gdk_x11_surface_get_type()) };
    if !surface.type_().is_a(x11) {
        return None;
    }
    let display = surface.display();
    // SAFETY: borrowed from GObjects held for these calls; the surface was just checked to
    // be an X11 one, so its display is too.
    Some(unsafe {
        (
            gdk_x11_display_get_xdisplay(display.to_glib_none().0),
            gdk_x11_surface_get_xid(surface.to_glib_none().0),
        )
    })
}

/// The ID first: Plasma's taskbar reads both again when the class changes, and not when the
/// ID does (MEASURED, Plasma 5.27.11).
pub(super) fn count(surface: &gdk::Surface, program: &str, app_id: &str) {
    let (Some((display, window)), Ok(program)) = (window_of(surface), CString::new(program)) else {
        return;
    };
    let mut hint = XClassHint {
        res_name: program.as_ptr().cast_mut(),
        res_class: program.as_ptr().cast_mut(),
    };
    // SAFETY: GDK's live connection and this process's own window, which GDK writes the same
    // properties of without an error trap. Both calls copy the strings, and Xlib does not
    // write through the hint's pointers.
    unsafe {
        gdk_x11_surface_set_utf8_property(
            surface.to_glib_none().0,
            GTK_APPLICATION_ID.as_ptr(),
            app_id.to_glib_none().0,
        );
        XSetClassHint(display, window, &mut hint);
    }
}

#[cfg(feature = "test-support")]
pub(in crate::grouping) fn group_of(window: &gtk::Window) -> Option<(String, String)> {
    use std::ffi::{c_long, c_uchar};

    #[link(name = "X11")]
    extern "C" {
        fn XFree(data: *mut c_void) -> c_int;
        fn XGetClassHint(display: *mut XDisplay, w: XWindow, hint: *mut XClassHint) -> c_int;
        fn XInternAtom(
            display: *mut XDisplay,
            name: *const c_char,
            only_if_exists: c_int,
        ) -> c_ulong;
        fn XGetWindowProperty(
            display: *mut XDisplay,
            w: XWindow,
            property: c_ulong,
            long_offset: c_long,
            long_length: c_long,
            delete: c_int,
            req_type: c_ulong,
            actual_type: *mut c_ulong,
            actual_format: *mut c_int,
            nitems: *mut c_ulong,
            bytes_after: *mut c_ulong,
            prop: *mut *mut c_uchar,
        ) -> c_int;
    }
    /// More than any ID takes, in units of four bytes.
    const ENOUGH: c_long = 256;

    /// What Xlib gave, freed.
    fn take(given: *mut c_char) -> Option<String> {
        if given.is_null() {
            return None;
        }
        // SAFETY: a string Xlib allocated and terminated, freed once.
        unsafe {
            let text = CStr::from_ptr(given).to_string_lossy().into_owned();
            XFree(given.cast());
            Some(text)
        }
    }

    let surface = window.surface()?;
    let (display, window) = window_of(&surface)?;
    let mut hint = XClassHint {
        res_name: std::ptr::null_mut(),
        res_class: std::ptr::null_mut(),
    };
    let (mut type_, mut format, mut items, mut after) = (0, 0, 0, 0);
    let mut id: *mut c_uchar = std::ptr::null_mut();
    // SAFETY: GDK's live connection, this process's own window and locals to write to.
    unsafe {
        XGetClassHint(display, window, &mut hint);
        XGetWindowProperty(
            display,
            window,
            XInternAtom(display, GTK_APPLICATION_ID.as_ptr(), 0),
            0,
            ENOUGH,
            0,
            0,
            &mut type_,
            &mut format,
            &mut items,
            &mut after,
            &mut id,
        );
    }
    let (name, class, id) = (take(hint.res_name), take(hint.res_class), take(id.cast()));
    assert_eq!(
        name, class,
        "GTK gives both halves of a class the same name"
    );
    Some((class?, id?))
}

//! Wayland's word for it: the toplevel's application ID. One call exported from `libgtk-4`,
//! rather than a crate of bindings.

use gtk::gdk;
use gtk::glib;
use gtk::glib::translate::{FromGlib, ToGlibPtr};
use gtk::prelude::*;
use std::ffi::c_char;

extern "C" {
    fn gdk_wayland_toplevel_get_type() -> glib::ffi::GType;
    fn gdk_wayland_toplevel_set_application_id(
        toplevel: *mut gdk::ffi::GdkToplevel,
        application_id: *const c_char,
    );
}

/// GDK ignores it for a window that is not mapped.
pub(super) fn count(surface: &gdk::Surface, app_id: &str) {
    // SAFETY: a GType getter with no preconditions.
    let wayland = unsafe { glib::Type::from_glib(gdk_wayland_toplevel_get_type()) };
    if !surface.type_().is_a(wayland) {
        return;
    }
    let surface: *mut gdk::ffi::GdkSurface = surface.to_glib_none().0;
    // SAFETY: a live surface, just checked to be a Wayland toplevel, and a terminated string
    // that GDK copies into the request.
    unsafe { gdk_wayland_toplevel_set_application_id(surface.cast(), app_id.to_glib_none().0) };
}

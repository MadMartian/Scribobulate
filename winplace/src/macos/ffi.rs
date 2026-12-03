//! The Objective-C runtime and GDK-macOS entry points the macOS unit's parts share.

use std::ffi::{c_char, c_void};

pub(super) type Id = *mut c_void;
pub(super) type Sel = *const c_void;

#[link(name = "objc")]
unsafe extern "C" {
    pub(super) fn sel_registerName(name: *const c_char) -> Sel;
    /// Untyped on purpose: on `aarch64-apple-darwin` it must be called through a pointer
    /// of the selector's exact signature, never through a variadic declaration.
    pub(super) fn objc_msgSend();
    /// The struct-return variant x86-64 uses for a 32-byte `NSRect`; arm64 has none.
    #[cfg(target_arch = "x86_64")]
    pub(super) fn objc_msgSend_stret();
}

unsafe extern "C" {
    /// Public GDK API since 4.8 (`gdk/macos/gdkmacossurface.h`): the surface's
    /// `NSWindow*`. Resolved from the already-linked `libgtk-4`.
    pub(super) fn gdk_macos_surface_get_native_window(surface: *mut c_void) -> *mut c_void;
}

/// An interned selector; `None` only if the runtime returns none.
pub(super) fn selector(name: &std::ffi::CStr) -> Option<Sel> {
    // SAFETY: `name` is a live NUL-terminated C string for the call; the result is a
    // process-lifetime interned pointer.
    let sel = unsafe { sel_registerName(name.as_ptr()) };
    (!sel.is_null()).then_some(sel)
}

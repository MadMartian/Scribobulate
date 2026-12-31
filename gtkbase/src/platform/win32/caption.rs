//! A window's caption in light or dark: DWM paints it, and light unless it is asked
//! (`platform::win32::frame` in the editor says why the frame is the system's).

use std::ffi::c_void;

use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;

/// `DWMWA_USE_IMMERSIVE_DARK_MODE`. **20 is the only value needed here**: the
/// 19-vs-20 split exists for pre-20H1 Windows 10, which this port does not
/// target. On a build too old to know the attribute, `DwmSetWindowAttribute`
/// returns `E_INVALIDARG` and the caption simply stays light — the failure mode
/// is the status quo ante, not a crash, which is why there is no version probe.
pub const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;

// SetWindowPos flags: change nothing about the geometry, just make the frame
// recalculate.
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;

#[link(name = "gtk-4")]
extern "C" {
    /// The `HWND` of a **realized** surface.
    fn gdk_win32_surface_get_handle(surface: *mut gtk::gdk::ffi::GdkSurface) -> *mut c_void;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: *mut c_void,
        attribute: u32,
        value: *const c_void,
        value_size: u32,
    ) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn SetWindowPos(
        hwnd: *mut c_void,
        insert_after: *mut c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
}

/// Have the caption of `window` be `dark`, or light. Apart from the probe, so that the
/// editor's test can drive **both** states on demand. Testing only the ambient
/// one would prove nothing on a light-themed machine: the assertion would hold
/// with `DwmSetWindowAttribute` never called at all, since DWM's default is
/// already light.
pub fn set_dark(window: &impl IsA<gtk::Window>, dark: bool) {
    // Before realize there is no native surface and so no HWND. This is why the
    // call is wired to `realize` and not made at builder time.
    let Some(surface) = window.as_ref().surface() else {
        return;
    };

    // SAFETY: `surface` is a live, realized GdkSurface owned by the window we hold
    // a reference to, so the pointer is valid for the duration of the call. On a
    // GTK build without the Win32 backend the surface would not be a
    // GdkWin32Surface — unreachable here, since this module only compiles on
    // Windows, where that is the only backend GTK offers.
    let hwnd = unsafe { gdk_win32_surface_get_handle(surface.to_glib_none().0) };
    if hwnd.is_null() {
        return;
    }

    // BOOL is a 32-bit int, and DWM validates the size — passing a Rust `bool`
    // (1 byte) makes the call fail with E_INVALIDARG.
    let value: i32 = i32::from(dark);
    // SAFETY: `value` outlives the call, and `value_size` matches its real size.
    let hr = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::addr_of!(value).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        )
    };
    if hr != 0 {
        // Not an error worth bothering the user with: the caption keeps whatever
        // it had, which is exactly the behaviour before this module existed.
        log::debug!("DwmSetWindowAttribute(dark={dark}) failed: HRESULT 0x{hr:08x}");
        return;
    }

    // DWM applies the new value to the *next* non-client paint, so on a live theme
    // flip the caption would otherwise stay stale until the window is next
    // activated. A zero-delta SetWindowPos with SWP_FRAMECHANGED forces that paint
    // now without moving, resizing, restacking or focus-stealing the window.
    // SAFETY: `hwnd` is non-null and valid per the check above; a null
    // `insert_after` is ignored because SWP_NOZORDER is set.
    unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Have the caption of `window`, not shown yet, go with the desktop's light and dark for as
/// long as the window lives, where the program follows that ([`super::appearance`]).
pub fn follow(window: &impl IsA<gtk::Window>) {
    window.as_ref().connect_realize(|window| {
        let is_dark = |settings: &gtk::Settings| settings.is_gtk_application_prefer_dark_theme();
        let settings = window.settings();
        set_dark(window, is_dark(&settings));
        let weak = window.downgrade();
        let id = settings.connect_gtk_application_prefer_dark_theme_notify(move |settings| {
            if let Some(window) = weak.upgrade() {
                set_dark(&window, is_dark(settings));
            }
        });
        let id = std::cell::Cell::new(Some(id));
        window.connect_unrealize(move |_| {
            if let Some(id) = id.take() {
                settings.disconnect(id);
            }
        });
    });
}

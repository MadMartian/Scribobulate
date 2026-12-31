//! Native-frame repairs: the two things GTK stopped doing once the OS drew the frame.
//!
//! The app takes the **native Win32 frame** on Windows (`GTK_CSD=0`, POLICY
//! § Architecture rules), which buys real resize borders, the Alt+Space system menu and
//! Snap Layouts — but two things GTK used to do for itself become the OS's job, and GTK
//! does not step back into either:
//!
//! 1. **The caption bar belongs to DWM**, which paints it light unless the window
//!    explicitly asks for the dark one. GTK4 has no Windows theme and never makes that
//!    request. Under CSD this could not arise, because GTK painted the bar itself.
//!
//!    Beware the framing this arrived in — "a light title bar above a dark app" — which
//!    is the *smaller* half and describes a state the build could not produce: GTK
//!    4.22.4 does not read the Windows light/dark setting **at all**, so the app
//!    rendered light *everywhere* under a dark desktop, chrome and editor and caption
//!    alike. A caption-only fix would therefore have been inert. Supplying the missing
//!    source is [`super::appearance`]'s job, and it is a separate cause: it feeds the
//!    editor scheme and the sidebar too, not just this.
//! 2. **The maximize button belongs to the OS**, so maximizing no longer goes through
//!    `gtk_window_maximize()` — and GDK-Win32's toplevel sizing has a hole on exactly
//!    that path, which made a maximized window collapse to its pre-maximize size the
//!    moment any popover opened. See [`track_maximized_size`] for the full derivation.
//!
//! Both are consequences of the *same* decision (native frame instead of CSD), which is
//! why they are one module. Note the second needs no OS call at all and is pure gtk-rs:
//! the organising principle is the **cause**, not the mechanism, so it belongs here
//! anyway.

#[cfg(all(test, feature = "gtk-integration-tests"))]
use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use gtkbase::platform::win32::caption;
#[cfg(all(test, feature = "gtk-integration-tests"))]
use std::ffi::c_void;

// SetWindowPos flags, for [`set_client_size`].
#[cfg(all(test, feature = "gtk-integration-tests"))]
const SWP_NOMOVE: u32 = 0x0002;
#[cfg(all(test, feature = "gtk-integration-tests"))]
const SWP_NOZORDER: u32 = 0x0004;
#[cfg(all(test, feature = "gtk-integration-tests"))]
const SWP_NOACTIVATE: u32 = 0x0010;

#[cfg(all(test, feature = "gtk-integration-tests"))]
#[link(name = "gtk-4")]
extern "C" {
    /// Documented GDK-Win32 accessor. Returns the native `HWND` for a **realized**
    /// surface; calling it before the surface exists is what the realize gate in
    /// [`sync_caption_theme`] prevents.
    fn gdk_win32_surface_get_handle(surface: *mut gtk::gdk::ffi::GdkSurface) -> *mut c_void;
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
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

/// `RECT`, for the two reads [`set_client_size`] makes.
#[cfg(all(test, feature = "gtk-integration-tests"))]
#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
#[link(name = "user32")]
extern "system" {
    fn GetWindowRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
    fn GetClientRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
}

/// Resize a mapped `window`'s native window so its client area, which is the GTK
/// window under the native frame, is `width`×`height`. This is what a frame-edge drag
/// does, and GDK follows it as it follows a drag. The GTK suite uses it because
/// `set_default_size` does not resize a mapped toplevel on GDK-Win32; see
/// `window::testkit::resize_mapped_window`.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn set_client_size(window: &gtk::Window, width: i32, height: i32) {
    let surface = window
        .surface()
        .expect("only a mapped window can be resized like a drag");
    // SAFETY: `surface` is a live, realized GdkSurface owned by `window`, so the pointer
    // is valid for the call.
    let hwnd = unsafe { gdk_win32_surface_get_handle(surface.to_glib_none().0) };
    assert!(
        !hwnd.is_null(),
        "a realized Win32 surface must yield an HWND"
    );
    let (mut outer, mut client) = (Rect::default(), Rect::default());
    // SAFETY: `hwnd` is valid per the check above, and both rects outlive the calls.
    let read =
        unsafe { GetWindowRect(hwnd, &mut outer) != 0 && GetClientRect(hwnd, &mut client) != 0 };
    assert!(read, "GetWindowRect/GetClientRect failed");
    let frame_width = (outer.right - outer.left) - (client.right - client.left);
    let frame_height = (outer.bottom - outer.top) - (client.bottom - client.top);
    let scale = surface.scale_factor();
    // SAFETY: as above; a null `insert_after` is ignored because SWP_NOZORDER is set.
    let moved = unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            width * scale + frame_width,
            height * scale + frame_height,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    assert!(moved != 0, "SetWindowPos failed");
}

/// Take the real Win32 window frame instead of GTK's client-side decorations, for every
/// window this process makes. Must precede GTK init.
///
/// GDK-Win32 defaults to CSD, so without this the app draws its own GNOME-style titlebar
/// and buttons — and gets no native resize borders, no Alt+Space system menu, and no
/// Snap Layouts. `GTK_CSD=0` restores all of those (all measured; Snap Layouts confirmed
/// by hand), and only works because this app has no custom titlebar — no `GtkHeaderBar`,
/// no `set_titlebar`. Adding one would silently put CSD back. (POLICY.md architecture
/// rule, which also records why the alternatives — an installer-set variable, restyled
/// CSD, a forked chrome tree — were rejected.)
///
/// One function because two entries need it: the application's own, and the main-thread
/// GTK suite's, whose windows would otherwise wear a frame the delivered app never has and
/// so skip or pass on the wrong one.
///
/// `GTK_CSD` is a GTK-wide variable, NOT a Windows one — this MUST stay `cfg(windows)`,
/// as this module is. On Linux it would reach a live code path: X11 already uses
/// server-side decorations, but Wayland negotiates them with the compositor, and forcing
/// them off there can leave a window with no decorations at all. For the same reason it
/// must NOT go in `.cargo/config.toml`'s `[env]` table the way `GSK_RENDERER` does — that
/// table is platform-unconditional and would leak this to every Linux
/// `cargo test`/`cargo run`.
pub(crate) fn take_native_frame() {
    gtkbase::take_the_native_frame();
}

/// Ask DWM to paint `window`'s caption to match the desktop's lightness.
///
/// Reads [`crate::palette::desktop_is_dark`] rather than taking a `dark` flag, so
/// the caption follows the **same** probe as the editor scheme, the toolbar and
/// the outline sidebar — the one-theme-key rule (POLICY). In particular it must
/// NOT follow the preview's reading theme: selecting Sepia makes the *page* light
/// on a dark desktop, and the caption is chrome, not page (TDD 18.7).
///
/// Safe to call on an unrealized window — it no-ops. Call it again on every
/// desktop theme flip: **DWM remembers the last value set for that `HWND` and
/// does not follow GtkSettings**, so nothing re-applies this for us.
pub(crate) fn sync_caption_theme(window: &impl IsA<gtk::Window>) {
    caption::set_dark(window, crate::palette::desktop_is_dark());
}

/// Wire `window` so its caption tracks the desktop theme for the window's whole
/// life: once when the native surface first exists, and again on every flip
/// thereafter (driven from `app::setup::re_render_all_windows`, the single
/// desktop-theme-change hook).
///
/// Connecting to `realize` rather than `map` is deliberate — realize is where the
/// `HWND` first exists, and it runs before the window is shown, so the window
/// never flashes a light caption on a dark desktop.
pub(crate) fn track_caption_theme(window: &gtk::ApplicationWindow) {
    window.connect_realize(sync_caption_theme);
}

pub(crate) use gtkbase::platform::win32::maximized::track_maximized_size;

/// Proves the caption request actually LANDS, by reading it back out of DWM.
///
/// This needs a real toplevel and a live `HWND`, so it cannot be a unit test — and
/// asserting on our own inputs would prove nothing anyway. `DwmGetWindowAttribute`
/// returns what the compositor stored, so a passing test rules out every link in
/// the chain independently: the GDK symbol resolves, the surface yields a non-null
/// handle, DWM accepts attribute 20 at that size, and the stored value matches the
/// desktop probe the rest of the app themes itself from.
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmGetWindowAttribute(
            hwnd: *mut c_void,
            attribute: u32,
            value: *mut c_void,
            value_size: u32,
        ) -> i32;
    }

    /// Read back what DWM is actually holding for `window`'s caption.
    fn stored_caption_dark(window: &gtk::Window) -> bool {
        // SAFETY: the caller realizes the window first, so the surface is live and
        // its pointer is valid for the duration of the call.
        let hwnd =
            unsafe { gdk_win32_surface_get_handle(window.surface().unwrap().to_glib_none().0) };
        assert!(
            !hwnd.is_null(),
            "a realized Win32 surface must yield an HWND"
        );

        let mut stored: i32 = -1;
        // SAFETY: `stored` is a live i32 and `value_size` matches its real size.
        let hr = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                caption::DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::addr_of_mut!(stored).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        assert_eq!(hr, 0, "DwmGetWindowAttribute failed: HRESULT 0x{hr:08x}");
        stored != 0
    }

    #[gtktest::test]
    fn the_caption_follows_the_desktop_theme_and_dwm_stores_it() {
        let window = gtk::Window::new();
        // Disambiguated: `NativeExt` and `WidgetExt` both offer `realize`, and only
        // the widget one creates the surface this test needs.
        gtk::prelude::WidgetExt::realize(&window);
        assert!(
            window.surface().is_some(),
            "a realized toplevel must have a surface for there to be an HWND at all"
        );

        // Both states, explicitly, dark FIRST. DWM's default is already light, so a
        // light-only assertion would pass on a light-themed machine even if the
        // call did nothing at all. Driving dark→light→dark also proves the
        // attribute is settable in both directions, which is what a live desktop
        // theme flip needs — a one-way latch would fail only for dark→light users.
        for expected in [true, false, true] {
            caption::set_dark(&window, expected);
            assert_eq!(
                stored_caption_dark(&window),
                expected,
                "DWM must store the caption lightness we asked for (dark={expected})",
            );
        }

        // And the entry point the app actually calls resolves to the desktop probe
        // — the same key the editor scheme, toolbar and sidebar follow.
        sync_caption_theme(&window);
        assert_eq!(
            stored_caption_dark(&window),
            crate::palette::desktop_is_dark(),
            "the caption DWM stored must match the desktop probe the app themes from",
        );

        window.destroy();
    }
}

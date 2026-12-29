//! Keeping a press that lands on a tooltip from leaving GTK with a freed widget.
//!
//! **The GTK defect** (read in GTK 4.6.9, and followed there with a debugger). GTK gives a
//! press to the widget under it as an implicit grab, `GtkPointerFocus::grab_widget`: a plain
//! pointer, neither a reference nor a weak one, taken back only when that widget is
//! UNMAPPED. A tooltip hides as soon as the pointer leaves the widget it describes, and
//! moving onto the tooltip is leaving it. A press already on its way still reaches the
//! hidden tooltip, whose surface goes on naming it, and so grabs a widget that is unmapped
//! already. Half a second later GTK frees the tooltip, and the next motion or release uses
//! the freed widget. MEASURED in a release build: a drag begun that way ended the app with
//! SIGSEGV, and holding the button still logged a run of criticals.
//!
//! Any tooltip in any GTK program will do, and a program of forty lines shows it. A quick
//! click is safe, because its release comes before the tooltip is freed.
//!
//! **What this does.** Gives every tooltip an empty input region, so the pointer is never
//! over one: a press there goes to whatever the tooltip covers, which is also what a reader
//! aiming at the text beneath wants. An emission hook on `GtkWidget::realize` reaches every
//! tooltip, GTK's own included, because the tooltip's widget is private to GTK and built on
//! demand. `realize` is `RUN_FIRST`, so the hook finds the surface made and not yet shown.
//!
//! **Only on X11 and Wayland**, where a surface with no input region passes the press on.
//! GTK's grab code is shared, but Windows' GDK would swallow such a press instead. macOS
//! does deliver one to the hidden tooltip's window, and 30 driven tries there on GTK 4.24.1
//! brought no crash and no critical; whether GTK takes the grab there is not known.
//!
//! **Which GTK.** MEASURED on X11 with `probes/tooltip-press-uaf.c`, pressed and dragged:
//! 4.6.9 logs criticals, 4.8.3, 4.14.5 and 4.20.4 die with SIGSEGV, and 4.22.5 and 4.24.0
//! show nothing in 8 tries each. What changed was not traced. Retire this when the oldest
//! supported GTK is 4.22.5.

use gtk::cairo;
use gtk::glib;
use gtk::glib::gobject_ffi;
use gtk::glib::translate::IntoGlib;
use gtk::prelude::*;
use std::cell::Cell;

/// GTK's private widget for a tooltip's window.
const TOOLTIP_WINDOW: &str = "GtkTooltipWindow";

thread_local! {
    /// Whether the emission hook is installed. Once per process, never removed.
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// Whether the hook acts. Only a test switches it off, to show it is what matters.
    static ENABLED: Cell<bool> = const { Cell::new(true) };
}

/// Install the `realize` emission hook on `GtkWidget`, once. Main thread only, after GTK has
/// initialised, and before the first tooltip.
pub(crate) fn install() {
    if INSTALLED.with(|i| i.replace(true)) {
        return;
    }
    let ty = gtk::Widget::static_type();
    // `g_signal_lookup` finds a signal only once its class is initialised. The class
    // reference is deliberately never dropped: the hook lives as long as the process.
    std::mem::forget(glib::Class::<glib::Object>::from_type(ty));
    let signal = glib::subclass::signal::SignalId::lookup("realize", ty)
        .expect("GtkWidget has a `realize` signal");
    // SAFETY: `on_realize_hook` matches `GSignalEmissionHook`, the signal id is valid for
    // GtkWidget, and no user data is passed, so there is nothing to destroy.
    unsafe {
        gobject_ffi::g_signal_add_emission_hook(
            signal.into_glib(),
            0,
            Some(on_realize_hook),
            std::ptr::null_mut(),
            None,
        );
    }
}

/// The `GSignalEmissionHook` for `GtkWidget::realize`. Returns `TRUE` to stay installed.
unsafe extern "C" fn on_realize_hook(
    _ihint: *mut gobject_ffi::GSignalInvocationHint,
    n_param_values: u32,
    param_values: *const gobject_ffi::GValue,
    _data: glib::ffi::gpointer,
) -> glib::ffi::gboolean {
    if n_param_values == 0 || param_values.is_null() || !ENABLED.with(Cell::get) {
        return glib::ffi::GTRUE;
    }
    // A panic must not unwind into GLib's C frames.
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: `param_values[0]` is the emitting instance, and `glib::Value` is a
        // transparent wrapper over `GValue`. It is borrowed for this call only.
        let instance = unsafe { &*(param_values as *const glib::Value) };
        if let Ok(widget) = instance.get::<gtk::Widget>() {
            let_input_through(&widget);
        }
    });
    glib::ffi::GTRUE
}

/// Give `widget` an empty input region if it is a tooltip's window.
fn let_input_through(widget: &gtk::Widget) {
    if widget.type_().name() != TOOLTIP_WINDOW {
        return;
    }
    if let Some(surface) = widget
        .dynamic_cast_ref::<gtk::Native>()
        .and_then(|n| n.surface())
    {
        surface.set_input_region(&cairo::Region::create());
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::platform::x11::surface_to_screen;
    use crate::testpump::{drain_for, until, Clock};
    use gtk::gdk;
    use gtk::glib::translate::ToGlibPtr;
    use std::os::raw::{c_int, c_uint, c_ulong, c_void};
    use std::time::Duration;

    extern "C" {
        fn gdk_x11_display_get_xdisplay(display: *mut gdk::ffi::GdkDisplay) -> *mut c_void;
        fn gdk_x11_display_get_xrootwindow(display: *mut gdk::ffi::GdkDisplay) -> c_ulong;
        fn gdk_x11_surface_get_xid(surface: *mut gdk::ffi::GdkSurface) -> c_ulong;
    }

    #[link(name = "X11")]
    extern "C" {
        #[allow(clippy::too_many_arguments)] // Xlib's own signature
        fn XWarpPointer(
            display: *mut c_void,
            src: c_ulong,
            dest: c_ulong,
            src_x: c_int,
            src_y: c_int,
            src_width: c_uint,
            src_height: c_uint,
            dest_x: c_int,
            dest_y: c_int,
        ) -> c_int;
        #[allow(clippy::too_many_arguments)] // Xlib's own signature
        fn XQueryPointer(
            display: *mut c_void,
            window: c_ulong,
            root: *mut c_ulong,
            child: *mut c_ulong,
            root_x: *mut c_int,
            root_y: *mut c_int,
            win_x: *mut c_int,
            win_y: *mut c_int,
            mask: *mut c_uint,
        ) -> c_int;
    }

    /// The hook switched off until dropped, so a failed assertion cannot leave every later
    /// case in this suite process unprotected.
    struct Disabled;

    impl Disabled {
        fn new() -> Self {
            ENABLED.with(|e| e.set(false));
            Self
        }
    }

    impl Drop for Disabled {
        fn drop(&mut self) {
            ENABLED.with(|e| e.set(true));
        }
    }

    /// The X server's pointer, on GDK's own connection.
    struct Pointer {
        xdisplay: *mut c_void,
        root: c_ulong,
    }

    impl Pointer {
        /// `display` must be an X11 one, which a surface with a screen position proves.
        fn on(display: &gdk::Display) -> Self {
            let ptr: *mut gdk::ffi::GdkDisplay = display.to_glib_none().0;
            // SAFETY: borrowed from a live GdkX11Display, both getters' one precondition.
            unsafe {
                Self {
                    xdisplay: gdk_x11_display_get_xdisplay(ptr),
                    root: gdk_x11_display_get_xrootwindow(ptr),
                }
            }
        }

        fn move_to(&self, x: i32, y: i32) {
            // SAFETY: GDK's live connection and its root window.
            unsafe { XWarpPointer(self.xdisplay, 0, self.root, 0, 0, 0, 0, x, y) };
        }

        /// Where the pointer is, and the top-level X window a press there would go to. It is
        /// the server's answer, so it takes input regions into account.
        fn state(&self) -> (i32, i32, c_ulong) {
            let (mut root, mut child, mut mask) = (0, 0, 0);
            let (mut x, mut y, mut win_x, mut win_y) = (0, 0, 0, 0);
            // SAFETY: GDK's live connection, its root window, and locals to write to.
            unsafe {
                XQueryPointer(
                    self.xdisplay,
                    self.root,
                    &mut root,
                    &mut child,
                    &mut x,
                    &mut y,
                    &mut win_x,
                    &mut win_y,
                    &mut mask,
                )
            };
            (x, y, child)
        }
    }

    /// The tooltip GTK is showing over `window`, which it parents to the window.
    fn tooltip_over(window: &gtk::Window) -> Option<gtk::Widget> {
        std::iter::successors(window.first_child(), |w| w.next_sibling())
            .find(|w| w.type_().name() == TOOLTIP_WINDOW && w.is_mapped())
    }

    /// Hover a widget until its tooltip shows, put the pointer on the tooltip, and say
    /// whether a press there would go to the tooltip. `None` when the display is not X11.
    ///
    /// The main loop does not turn between the move and the question, so GTK has had no
    /// chance to hide the tooltip: this is the moment the press that crashed GTK arrives.
    fn tooltip_takes_the_press() -> Option<bool> {
        let window = gtk::Window::new();
        let label = gtk::Label::new(Some("host"));
        crate::a11y::name_with_tooltip(&label, "host", "a tooltip of several words");
        window.set_child(Some(&label));
        window.set_default_size(500, 300);
        window.present();
        until(Clock::Frame, "the window to map", || window.is_mapped());
        // The host's allocation, and the X server's word on where its window went.
        drain_for(Clock::Frame, Duration::from_millis(200));
        let surface = window.surface().expect("a mapped window has a surface");
        let Some((x, y)) = surface_to_screen(&surface, 250, 100) else {
            window.destroy();
            return None;
        };
        let pointer = Pointer::on(&surface.display());
        let (was_x, was_y, _) = pointer.state();

        pointer.move_to(x, y);
        drain_for(Clock::Frame, Duration::from_millis(50));
        pointer.move_to(x + 2, y);
        until(Clock::Frame, "the tooltip to show", || {
            tooltip_over(&window).is_some()
        });
        // Past the present, so the server has put the tooltip where it belongs.
        drain_for(Clock::Frame, Duration::from_millis(200));
        let tooltip = tooltip_over(&window).expect("the tooltip stays while the pointer does");
        let tip = tooltip
            .dynamic_cast_ref::<gtk::Native>()
            .and_then(|n| n.surface())
            .expect("a mapped tooltip has a surface");
        let (tip_x, tip_y) =
            surface_to_screen(&tip, tip.width() / 2, tip.height() / 2).expect("still X11");
        pointer.move_to(tip_x, tip_y);
        let (_, _, under) = pointer.state();
        let ptr: *mut gdk::ffi::GdkSurface = tip.to_glib_none().0;
        // SAFETY: a live surface of the X11 display.
        let xid = unsafe { gdk_x11_surface_get_xid(ptr) };

        pointer.move_to(was_x, was_y);
        drop(tooltip);
        crate::testpump::destroy_after_tooltip_delay(&window, || {});
        // GTK keeps a hidden tooltip for half a second and reuses it, realized as it was.
        drain_for(Clock::Frame, Duration::from_millis(700));
        Some(under == xid)
    }

    /// **A press on a tooltip goes to what the tooltip covers.** The control is
    /// the same hover with the hook off, where the press goes to the tooltip: without that
    /// answer this case would not be asking about the hook.
    #[gtktest::test]
    fn a_press_on_a_tooltip_reaches_what_it_covers() {
        install();
        let control = {
            let _off = Disabled::new();
            tooltip_takes_the_press()
        };
        let Some(control) = control else {
            support::testsymlink::skipped(
                "tooltip input: press on a tooltip",
                "only X11 can say which window the pointer is over",
            );
            return;
        };
        assert!(
            control,
            "precondition: with the hook off a press on the tooltip goes to the tooltip"
        );
        assert_eq!(
            tooltip_takes_the_press(),
            Some(false),
            "a press on a tooltip must never reach it: GTK would keep a pointer to a widget \
             it is about to free"
        );
    }
}

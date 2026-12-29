//! Dropping the pointer motion GTK delivers to a menu that has already closed, so the next
//! click reaches what is under the pointer instead of a menu nobody can see.
//!
//! **The GTK defect** (GTK 4.6.9). GTK asks GDK for a made-up
//! motion event whenever the layout changes under the pointer, and GDK delivers it on the
//! next frame (`gdksurface.c` `gdk_surface_request_motion`, `gdk_surface_ensure_motion`).
//! Nothing cancels the request when the surface is hidden, and nothing checks for it on
//! delivery. A popover that closes with the pointer inside its old area therefore gets a
//! motion event one frame later. `gtkmain.c` `handle_pointing_event` picks the widget under
//! it, finds nothing in an unmapped popover, and falls back to the popover itself, which
//! becomes the window's pointer focus. A button press goes to the pointer focus, so the
//! closed popover takes it. It also feeds itself: while the focus is the hidden popover,
//! each layout of the window asks for the next motion on the popover's surface, so a real
//! pointer movement only sometimes ends it. Destroying the surface does.
//!
//! MEASURED on Linux (GTK 4.6.9, X11): a right-click within about 0.6 s of closing the
//! document's context menu was lost in close to half the attempts. Every lost press arrived
//! at the closed popover, which was marked as hovered; no press that worked did. Context
//! menus are unparented `TOOLTIP_HOVER_DRAIN` after they close, which is what ended it.
//!
//! **Not seen on newer GTK**, and why is not known: the suite's control does not reproduce it
//! on Linux with 4.22.4 or on Windows with 4.24.1, where the same clicks were also driven
//! in the running app and none was lost, yet the code named above still reads
//! the same at 4.24.1. So the hook is installed everywhere: no widget has a use for motion on
//! a surface that is not on screen. Retire this module when the oldest supported GTK no
//! longer needs it.
//!
//! **What it does.** An emission hook on `GdkSurface::event` runs before GTK's own handler.
//! For a motion event on a popup surface that is not mapped, it blocks that handler for the
//! one emission. Only motion is dropped: the leave event that follows a close is how GTK
//! lets go of the popover, and must get through.
//!
//! **One choke point for every popover**, whoever built it.

use gtk::gdk;
use gtk::glib;
use gtk::glib::gobject_ffi;
use gtk::glib::translate::{from_glib, IntoGlib, ToGlibPtr};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};

/// A surface whose event handler is blocked, and that handler's id.
type Blocked = (glib::WeakRef<gdk::Surface>, std::ffi::c_ulong);

thread_local! {
    /// Whether the emission hook is installed. Once per process, never removed.
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// Whether the hook acts. Only a test switches it off, to show it is what matters.
    static ENABLED: Cell<bool> = const { Cell::new(true) };
    /// The handler blocked for the last dropped motion. The next event on any surface
    /// unblocks it, before that event's own handlers run.
    static BLOCKED: RefCell<Option<Blocked>> = const { RefCell::new(None) };
}

/// Install the emission hook on `GdkSurface::event`, once. Main thread only, after GTK has
/// initialised, and before the first window is built.
pub(crate) fn install() {
    if INSTALLED.with(|i| i.replace(true)) {
        return;
    }
    // `g_signal_lookup` finds a signal only once its class is initialised. The class
    // reference is deliberately never dropped: the hook lives as long as the process.
    std::mem::forget(glib::Class::<glib::Object>::from_type(
        gdk::Surface::static_type(),
    ));
    // SAFETY: `on_event` matches `GSignalEmissionHook`, the signal id is valid for
    // GdkSurface, and no user data is passed, so there is nothing to destroy.
    unsafe {
        gobject_ffi::g_signal_add_emission_hook(
            event_signal(),
            0,
            Some(on_event),
            std::ptr::null_mut(),
            None,
        );
    }
}

/// The id of `GdkSurface::event`.
fn event_signal() -> u32 {
    glib::subclass::signal::SignalId::lookup("event", gdk::Surface::static_type())
        .expect("GdkSurface has an `event` signal")
        .into_glib()
}

/// The `GSignalEmissionHook` for `GdkSurface::event`. Returns `TRUE` to stay installed.
/// Runs for every event of the process, so a constant amount of work each time.
unsafe extern "C" fn on_event(
    _ihint: *mut gobject_ffi::GSignalInvocationHint,
    n_param_values: u32,
    param_values: *const gobject_ffi::GValue,
    _data: glib::ffi::gpointer,
) -> glib::ffi::gboolean {
    // A panic must not unwind into GLib's C frames.
    let _ = std::panic::catch_unwind(|| {
        unblock();
        if n_param_values < 2 || param_values.is_null() || !ENABLED.with(Cell::get) {
            return;
        }
        // SAFETY: GLib hands a hook the emission's own parameters: the surface, then the
        // event as a plain pointer. `glib::Value` is a transparent wrapper over `GValue`,
        // borrowed for this call only.
        let (surface, kind) = unsafe {
            let event = gobject_ffi::g_value_peek_pointer(param_values.add(1));
            if event.is_null() {
                return;
            }
            let kind: gdk::EventType =
                from_glib(gdk::ffi::gdk_event_get_event_type(event as *mut _));
            (&*(param_values as *const glib::Value), kind)
        };
        if kind != gdk::EventType::MotionNotify {
            return;
        }
        if let Ok(popup) = surface.get::<gdk::Popup>() {
            if !popup.is_mapped() {
                block(popup.upcast_ref());
            }
        }
    });
    glib::ffi::GTRUE
}

/// Block GTK's own handler on `surface`'s `event`. GDK connects one of its own before it,
/// so the signal alone does not find it: GTK's is the one whose user data is the widget the
/// surface belongs to.
fn block(surface: &gdk::Surface) {
    let Some(widget) = gtk::Native::for_surface(surface) else {
        return;
    };
    let widget: *mut gtk::ffi::GtkNative = widget.to_glib_none().0;
    let instance: *mut gdk::ffi::GdkSurface = surface.to_glib_none().0;
    // SAFETY: `instance` is a live GObject, and the user data is only compared, never read.
    let handler = unsafe {
        gobject_ffi::g_signal_handler_find(
            instance as *mut _,
            gobject_ffi::G_SIGNAL_MATCH_ID | gobject_ffi::G_SIGNAL_MATCH_DATA,
            event_signal(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            widget as *mut _,
        )
    };
    if handler == 0 {
        return;
    }
    // SAFETY: the handler was found on this instance just above.
    unsafe { gobject_ffi::g_signal_handler_block(instance as *mut _, handler) };
    BLOCKED.with(|b| *b.borrow_mut() = Some((surface.downgrade(), handler)));
}

/// Undo the last [`block`], unless the handler or its surface has gone since.
fn unblock() {
    let Some((surface, handler)) = BLOCKED.with(|b| b.borrow_mut().take()) else {
        return;
    };
    let Some(surface) = surface.upgrade() else {
        return;
    };
    let instance: *mut gdk::ffi::GdkSurface = surface.to_glib_none().0;
    // SAFETY: `instance` is a live GObject, and the id is checked before it is used.
    unsafe {
        if gobject_ffi::g_signal_handler_is_connected(instance as *mut _, handler) != 0 {
            gobject_ffi::g_signal_handler_unblock(instance as *mut _, handler);
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod tests {
    use super::*;
    use crate::testpump::{drain_for, until, Clock};
    use std::time::Duration;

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

    /// Where the pointer is, relative to `surface`. `None` if it is on another screen.
    fn pointer_on(surface: &gdk::Surface) -> Option<(f64, f64)> {
        let pointer = surface.display().default_seat()?.pointer()?;
        surface.device_position(&pointer).map(|(x, y, _)| (x, y))
    }

    /// A window covering the screen with a large popover opened under the pointer, wherever
    /// the test display keeps it: nothing here can move the pointer, but the popover can go
    /// to it. `None` when it did not end up there.
    fn popover_under_the_pointer() -> Option<(gtk::Window, gtk::Popover)> {
        const SIDE: i32 = 200;
        let window = gtk::Window::new();
        let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
        window.set_child(Some(&host));
        let screen = gdk::Display::default()
            .and_then(|d| d.monitors().item(0).and_downcast::<gdk::Monitor>())
            .expect("a monitor")
            .geometry();
        window.set_default_size(screen.width(), screen.height());
        window.present();
        until(Clock::Frame, "the window to map", || window.is_mapped());
        drain_for(Clock::Frame, Duration::from_millis(200));
        let popover = gtk::Popover::new();
        // A button: GTK 4.6 raises a critical opening a popover with nothing to focus.
        let content = gtk::Button::with_label("row");
        content.set_size_request(SIDE, SIDE);
        popover.set_child(Some(&content));
        popover.set_parent(&host);
        if let Some((x, y)) = pointer_on(&window.surface().expect("a mapped window's surface")) {
            // It opens below what it points to, so half its height above the pointer.
            popover.set_pointing_to(Some(&gdk::Rectangle::new(
                x as i32,
                y as i32 - SIDE / 2,
                1,
                1,
            )));
        }
        popover.popup();
        until(Clock::Frame, "the popover to map", || popover.is_mapped());
        drain_for(Clock::Frame, Duration::from_millis(200));
        if pointer_on(&popover.surface().expect("an open popover's surface")).is_some() {
            return Some((window, popover));
        }
        close(&window, &popover);
        None
    }

    /// Close `popover` and destroy `window`, past the tooltip timeout a popover under the
    /// pointer arms (GTK4Rs/AP-117).
    fn close(window: &gtk::Window, popover: &gtk::Popover) {
        popover.popdown();
        drain_for(
            Clock::Frame,
            crate::widgets::TOOLTIP_HOVER_DRAIN + Duration::from_millis(200),
        );
        popover.unparent();
        window.destroy();
    }

    /// Report that the case proved nothing, or fail if it `must` have: where the suite's own
    /// display and GTK are known to make the precondition reachable.
    fn unproven(must: bool, why: &str) {
        if must {
            panic!("precondition: {why}");
        }
        support::testsymlink::skipped("9.43: a closed popover takes the next click", why);
    }

    /// Close `popover` and lay it out as it goes, then say whether the closed popover ends
    /// up as the widget under the pointer: GTK marks exactly that one `PRELIGHT`, and a
    /// button press goes to it.
    fn hovered_after_closing(popover: &gtk::Popover) -> bool {
        popover.popup();
        until(Clock::Frame, "the popover to map", || popover.is_mapped());
        drain_for(Clock::Frame, Duration::from_millis(200));
        // A layout while the pointer is in the popover asks for a motion on its surface,
        // which is still waiting for the next frame when the popover closes.
        popover.queue_resize();
        let clock = popover.frame_clock().expect("an open popover has a clock");
        let laid_out = std::rc::Rc::new(Cell::new(false));
        let handler = clock.connect_layout({
            let laid_out = laid_out.clone();
            move |_| laid_out.set(true)
        });
        until(Clock::Frame, "a layout", || laid_out.get());
        clock.disconnect(handler);
        popover.popdown();
        assert!(!popover.is_mapped(), "precondition: the popover closed");
        let mut hovered = false;
        for _ in 0..20 {
            drain_for(Clock::Frame, Duration::from_millis(20));
            hovered |= popover.state_flags().contains(gtk::StateFlags::PRELIGHT);
        }
        hovered
    }

    /// **A closed popover does not stay under the pointer**, where it would take the next
    /// click (TDD 9.43). The control is the same popover with the hook off, which must end up
    /// there, or this case proves nothing.
    #[gtktest::test]
    fn a_closed_popover_is_not_what_the_pointer_is_on() {
        install();
        let Some((window, popover)) = popover_under_the_pointer() else {
            unproven(
                cfg!(target_os = "linux"),
                "the popover opens under the pointer",
            );
            return;
        };
        let control = {
            let _off = Disabled::new();
            hovered_after_closing(&popover)
        };
        let repaired = hovered_after_closing(&popover);
        // Opening again still works: the blocked handler came back.
        popover.popup();
        until(Clock::Frame, "the popover to map", || popover.is_mapped());
        drain_for(Clock::Frame, Duration::from_millis(200));
        let hovered_open = popover.state_flags().contains(gtk::StateFlags::PRELIGHT);

        close(&window, &popover);
        if !control {
            unproven(
                cfg!(target_os = "linux") && gtk::minor_version() == 6,
                "with the hook off, the closed popover keeps the pointer",
            );
            return;
        }
        assert!(
            !repaired,
            "a closed popover is still what the pointer is on: the next click goes to a menu \
             nobody can see"
        );
        assert!(
            hovered_open,
            "a reopened popover no longer sees the pointer"
        );
    }
}

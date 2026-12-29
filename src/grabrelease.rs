//! Releasing the input grab a closed menu would otherwise keep, so a menu nobody can see
//! does not swallow every click in the application.
//!
//! **The GTK defect.** Before GTK 4.10.3 a popover takes GTK's input grab at the end of
//! its `show` and gives it up in its `hide` (GTK 4.6.9 `gtkpopover.c`). Two ways out of
//! an open popover skip that release:
//!
//! 1. **Closed while opening.** `gtk_popover_show` presents the popover, maps it, moves the
//!    keyboard focus into it, and only then calls `gtk_grab_add`. Anything that hides it
//!    from a handler of the map or the focus move finds no grab to give up, and the show
//!    then takes one for a popover that is already hidden.
//! 2. **Unmapped without being hidden.** A window destroyed with a menu bar menu open takes
//!    the popover off the screen without a `hide`.
//!
//! Nothing releases the grab afterwards. GTK sends every press and key to the closed
//! popover, and since all this process's windows share GTK's default window group, all of
//! them stop answering, while hover effects, which do not go through the grab, keep working
//! and the main loop idles normally. MEASURED on a frozen session (Linux, GTK 4.6.9, read
//! with a debugger): the group's one grab was held by the menu bar's File menu, neither
//! visible nor mapped, which is the first way. The second needs no luck: closing one of two
//! windows from the window manager with its File menu open left the other deaf to clicks,
//! every time it was tried. **What closed that menu as it opened is not
//! known**, so this repairs the state rather than preventing it, and logs a warning naming
//! the popover.
//!
//! **Fixed upstream** by "gtkpopover: Move GTK grabs to map/unmap" (GNOME/gtk#5730, in
//! 4.10.3 and 4.11.2), so [`install`] does nothing on a GTK that has it. Retire this module
//! when the oldest supported GTK does.
//!
//! **What it does.** `show` and `unmap` are `RUN_FIRST` signals, so an emission hook on
//! either runs after GTK's own class handler has finished.
//!
//! - A popover already hidden when its `show` finishes was closed while it opened. On the
//!   next main-loop turn, if it is still hidden, its `hide` is emitted again: the class
//!   handler gives up the grab and is a no-op otherwise, except that `closed` is emitted a
//!   second time. Every `closed` handler must therefore tolerate a repeat. On a later turn,
//!   so the repeat arrives after every other observer of the opening (`widgets::menuveil`
//!   has a hook of its own) has finished with it; ahead of input, so no click is lost.
//! - A popover still marked visible when its `unmap` finishes was not hidden, so it is
//!   hidden there and then. At once, because its window may be going away and the menu
//!   bar's own `hide` handler needs the menu bar item, which goes with it.
//!
//! Both ask `get_visible`, the popover's own flag. `is_visible` also asks every ancestor,
//! and a closing window is hidden before its menus are unmapped.
//!
//! **One choke point for every popover**, whoever built it: the menu bar's menus are GTK's.
//!
//! A popover GDK refused to show, because another application held the pointer, also ends
//! up hidden after its `show`. It holds no grab, and the repeated `hide` does nothing to it.

use gtk::glib;
use gtk::glib::translate::IntoGlib;
use gtk::prelude::*;
use std::cell::Cell;

thread_local! {
    /// Whether the emission hook is installed. Once per process, never removed.
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// Whether the hook acts. Only a test switches it off, to show it is what matters.
    static ENABLED: Cell<bool> = const { Cell::new(true) };
}

/// Whether the running GTK has the defect: upstream's fix is in 4.10.3 and later.
fn gtk_strands_grabs() -> bool {
    gtk::check_version(4, 10, 3).is_some()
}

/// Install the `show` and `unmap` emission hooks on `GtkWidget`, once, on a GTK that needs
/// them. Main thread only, after GTK has initialised, and before the first window is built.
pub(crate) fn install() {
    if !gtk_strands_grabs() || INSTALLED.with(|i| i.replace(true)) {
        return;
    }
    hook("show", on_show_hook);
    hook("unmap", on_unmap_hook);
}

/// The C signature of an emission hook.
type EmissionHook = unsafe extern "C" fn(
    *mut glib::gobject_ffi::GSignalInvocationHint,
    u32,
    *const glib::gobject_ffi::GValue,
    glib::ffi::gpointer,
) -> glib::ffi::gboolean;

/// Add `f` as an emission hook on `GtkWidget`'s signal `name`.
fn hook(name: &str, f: EmissionHook) {
    let ty = gtk::Widget::static_type();
    // `g_signal_lookup` finds a signal only once its class is initialised. The class
    // reference is deliberately never dropped: the hooks live as long as the process.
    std::mem::forget(glib::Class::<glib::Object>::from_type(ty));
    let signal = glib::subclass::signal::SignalId::lookup(name, ty)
        .expect("GtkWidget has `show` and `unmap` signals");
    // SAFETY: `f` matches `GSignalEmissionHook`, the signal id is valid for GtkWidget, and
    // no user data is passed, so there is nothing to destroy.
    unsafe {
        glib::gobject_ffi::g_signal_add_emission_hook(
            signal.into_glib(),
            0,
            Some(f),
            std::ptr::null_mut(),
            None,
        );
    }
}

/// The `GSignalEmissionHook` for `GtkWidget::show`. Returns `TRUE` to stay installed.
unsafe extern "C" fn on_show_hook(
    _ihint: *mut glib::gobject_ffi::GSignalInvocationHint,
    n_param_values: u32,
    param_values: *const glib::gobject_ffi::GValue,
    _data: glib::ffi::gpointer,
) -> glib::ffi::gboolean {
    // SAFETY: GLib hands a hook the emission's own parameters.
    unsafe { with_popover(n_param_values, param_values, repair_if_closed_while_opening) };
    glib::ffi::GTRUE
}

/// The `GSignalEmissionHook` for `GtkWidget::unmap`. Returns `TRUE` to stay installed.
unsafe extern "C" fn on_unmap_hook(
    _ihint: *mut glib::gobject_ffi::GSignalInvocationHint,
    n_param_values: u32,
    param_values: *const glib::gobject_ffi::GValue,
    _data: glib::ffi::gpointer,
) -> glib::ffi::gboolean {
    // SAFETY: GLib hands a hook the emission's own parameters.
    unsafe { with_popover(n_param_values, param_values, hide_if_only_unmapped) };
    glib::ffi::GTRUE
}

/// Run `f` on the emitting instance if it is a popover that takes a grab (an autohide one)
/// and the hooks are acting.
///
/// # Safety
/// `param_values` must point at `n_param_values` valid `GValue`s, as GLib passes them.
unsafe fn with_popover(
    n_param_values: u32,
    param_values: *const glib::gobject_ffi::GValue,
    f: fn(&gtk::Popover),
) {
    if n_param_values == 0 || param_values.is_null() || !ENABLED.with(Cell::get) {
        return;
    }
    // A panic must not unwind into GLib's C frames.
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: `param_values[0]` is the emitting instance, and `glib::Value` is a
        // transparent wrapper over `GValue`. It is borrowed for this call only.
        let instance = unsafe { &*(param_values as *const glib::Value) };
        if let Ok(popover) = instance.get::<gtk::Popover>() {
            if popover.is_autohide() {
                f(&popover);
            }
        }
    });
}

/// `popover` has just been unmapped. If nothing hid it, hide it, which gives up its grab.
fn hide_if_only_unmapped(popover: &gtk::Popover) {
    if popover.get_visible() {
        log::debug!("popover unmapped while open: {}", describe(popover));
        popover.set_visible(false);
    }
}

/// `popover` has just finished its `show`. If it is already hidden again, schedule the
/// release of the grab it took after it was hidden.
fn repair_if_closed_while_opening(popover: &gtk::Popover) {
    if popover.get_visible() {
        return;
    }
    log::warn!(
        "popover closed while it was opening: {}; releasing any input grab it kept",
        describe(popover)
    );
    let weak = popover.downgrade();
    glib::idle_add_local_full(glib::Priority::HIGH, move || {
        // Reopened since: it is open, so its grab is its own and its next close ends it.
        if let Some(popover) = weak.upgrade().filter(|p| !p.get_visible()) {
            popover.emit_by_name::<()>("hide", &[]);
        }
        glib::ControlFlow::Break
    });
}

/// What identifies the popover and the moment in a log, by widget type and position only:
/// a label could be a document's name or text.
fn describe(popover: &gtk::Popover) -> String {
    let parent = popover.parent();
    let position = parent.as_ref().map_or(0, |p| {
        std::iter::successors(p.prev_sibling(), |s| s.prev_sibling()).count()
    });
    let focus = popover.root().and_then(|r| r.focus());
    let name = |w: Option<&gtk::Widget>| w.map_or("nothing", |w| w.type_().name());
    format!(
        "{} on {} (child {position}), keyboard focus on {}",
        popover.type_().name(),
        name(parent.as_ref()),
        name(focus.as_ref()),
    )
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod tests {
    use super::*;
    use crate::testpump::{drain_for, until, Clock};
    use std::rc::Rc;
    use std::time::Duration;

    /// Whether this GTK has upstream's fix, announced when it does: the hooks are then not
    /// installed and there is no defect to show.
    fn gtk_is_fixed(case: &str) -> bool {
        let fixed = !gtk_strands_grabs();
        if fixed {
            support::testsymlink::skipped(case, "this GTK releases a closed popover's grab itself");
        }
        fixed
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

    /// Open a popover that a handler closes while it is opening, take it off its window and
    /// drop every reference to it. Returns a weak reference to it and how many times it
    /// emitted `closed`.
    ///
    /// **The oracle is whether the popover is freed.** GTK exposes no way to ask who holds
    /// the grab, but `gtk_grab_add` takes a reference that only `gtk_grab_remove` gives
    /// back, so a popover that outlives its window and every other owner still holds it.
    fn close_while_opening(window: &gtk::Window) -> (glib::WeakRef<gtk::Popover>, u32) {
        let label = gtk::Label::new(Some("host"));
        window.set_child(Some(&label));
        let popover = gtk::Popover::new();
        popover.set_child(Some(&gtk::Button::with_label("row")));
        popover.set_parent(&label);
        let closed = Rc::new(Cell::new(0));
        popover.connect_closed({
            let closed = Rc::clone(&closed);
            move |_| closed.set(closed.get() + 1)
        });
        // Inside `gtk_popover_show`, after the map and before the grab.
        popover.connect_map(|p| p.popdown());
        popover.popup();
        assert!(!popover.is_visible(), "precondition: closed while opening");
        // Past the tooltip timeout a popover under the pointer arms (GTK4Rs/AP-117).
        drain_for(
            Clock::Frame,
            crate::widgets::TOOLTIP_HOVER_DRAIN + Duration::from_millis(200),
        );
        popover.unparent();
        (popover.downgrade(), closed.get())
    }

    /// **A popover closed while it was opening does not keep GTK's input grab.** The control
    /// is the same popover with the hook off, which must keep it, or this GTK no longer has
    /// the defect and the case proves nothing.
    #[gtktest::test]
    fn a_popover_closed_while_opening_gives_up_the_input_grab() {
        if gtk_is_fixed("§9: a popover closed while opening") {
            return;
        }
        install();
        let window = gtk::Window::new();
        window.set_default_size(300, 200);
        window.present();
        until(Clock::Frame, "the window to map", || window.is_mapped());

        let (control, closed) = {
            let _off = Disabled::new();
            close_while_opening(&window)
        };
        assert_eq!(closed, 1, "the control closes once");
        {
            let stranded = control
                .upgrade()
                .expect("precondition: with the hooks off the popover should still hold the grab");
            // Give it up, or every later case in this process runs under a dead grab.
            stranded.emit_by_name::<()>("hide", &[]);
        }
        assert!(
            control.upgrade().is_none(),
            "the grab was the only thing keeping the control alive"
        );

        let (repaired, closed) = close_while_opening(&window);
        assert!(
            repaired.upgrade().is_none(),
            "a popover closed while opening still holds GTK's input grab: every click in \
             the application goes to a menu nobody can see"
        );
        assert_eq!(closed, 2, "the repair repeats the close, once");
        window.destroy();
    }

    /// Destroy a window while its menu bar's menu is open. Returns a weak reference to the
    /// menu, whose survival is the oracle [`close_while_opening`] explains, and the menu bar
    /// item, which GTK's own `hide` handler for the menu uses without holding it.
    fn destroy_window_with_menu_open() -> (glib::WeakRef<gtk::Popover>, gtk::Widget) {
        let file = gtk::gio::Menu::new();
        file.append(Some("row"), Some("win.row"));
        let model = gtk::gio::Menu::new();
        model.append_submenu(Some("File"), &file);
        let bar = gtk::PopoverMenuBar::from_model(Some(&model));
        let window = gtk::Window::new();
        window.set_child(Some(&bar));
        window.present();
        until(Clock::Frame, "the window to map", || window.is_mapped());
        let item = bar.first_child().expect("the File item");
        let menu = std::iter::successors(item.first_child(), |w| w.next_sibling())
            .find_map(|w| w.downcast::<gtk::Popover>().ok())
            .expect("the File item's menu");
        menu.popup();
        until(Clock::Frame, "the menu to map", || menu.is_mapped());
        drain_for(
            Clock::Frame,
            crate::widgets::TOOLTIP_HOVER_DRAIN + Duration::from_millis(200),
        );
        window.destroy();
        (menu.downgrade(), item)
    }

    /// **Closing a window with a menu bar menu open does not leave that menu holding GTK's
    /// input grab**, which would stop every other window of the process from answering.
    #[gtktest::test]
    fn a_window_destroyed_with_its_menu_open_gives_up_the_input_grab() {
        if gtk_is_fixed("§9: a window destroyed with its menu open") {
            return;
        }
        install();
        let settle = || drain_for(Clock::Frame, Duration::from_millis(200));
        let (control, item) = {
            let _off = Disabled::new();
            destroy_window_with_menu_open()
        };
        settle();
        {
            let stranded = control
                .upgrade()
                .expect("precondition: with the hooks off the menu should still hold the grab");
            // Give it up, or every later case in this process runs under a dead grab.
            stranded.emit_by_name::<()>("hide", &[]);
        }
        drop(item);
        assert!(
            control.upgrade().is_none(),
            "the grab was the only thing keeping the control alive"
        );

        let (repaired, _) = destroy_window_with_menu_open();
        settle();
        assert!(
            repaired.upgrade().is_none(),
            "the closed window's menu still holds GTK's input grab: no other window answers"
        );
    }

    /// A popover opened and closed normally is left alone: it closes once.
    #[gtktest::test]
    fn a_popover_closed_after_opening_is_not_touched() {
        install();
        let window = gtk::Window::new();
        let label = gtk::Label::new(Some("host"));
        window.set_child(Some(&label));
        window.present();
        until(Clock::Frame, "the window to map", || window.is_mapped());
        let popover = gtk::Popover::new();
        popover.set_child(Some(&gtk::Button::with_label("row")));
        popover.set_parent(&label);
        let closed = Rc::new(Cell::new(0));
        popover.connect_closed({
            let closed = Rc::clone(&closed);
            move |_| closed.set(closed.get() + 1)
        });
        popover.popup();
        until(Clock::Frame, "the popover to map", || popover.is_mapped());
        drain_for(Clock::Frame, Duration::from_millis(100));
        assert!(popover.is_visible(), "an open popover stays open");
        popover.popdown();
        drain_for(
            Clock::Frame,
            crate::widgets::TOOLTIP_HOVER_DRAIN + Duration::from_millis(200),
        );
        assert_eq!(closed.get(), 1);
        popover.unparent();
        window.destroy();
    }
}

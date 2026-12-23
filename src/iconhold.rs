//! Keeping GTK's icons from being finalized on an icon-loader thread, where a window being
//! shown at that moment can crash on one.
//!
//! **The GTK defect** (GNOME/gtk#8286, open; read in 4.6.9 `gtkicontheme.c`). The icon theme
//! caches its icons in a weak hash, whose entries leave only when the icon finalizes, and a
//! ring of 100 slots that each hold a reference. A loader thread that takes a slot drops the
//! reference the slot held, and where that was the last one the icon finalizes there. A
//! main-thread lookup of the same icon in that moment refs an object whose count is already
//! 0 and then reads NULL in `real_choose_icon`.
//!
//! **What this does.** Every icon is given one more reference as it is made, so a loader
//! thread never drops the last. The main thread gives that reference back once it is the
//! only one left. Lookups are main-thread too, so an icon can no longer be looked up while
//! it finalizes.
//!
//! **Why a count of 1 is safe to act on.** Every other holder (the ring, a widget, a load
//! in flight) counts for one, and a thread can only add a reference to an icon it already
//! has one to. The exception is the weak hash, which only a lookup reads, on this same
//! thread. So once the count is 1 it stays 1 until the main thread acts.
//!
//! **Why it does not grow.** Making an icon schedules one sweep of all of them. What is
//! held is what GTK itself was keeping at the last sweep, plus what was made since.
//!
//! GTK has no signal for a new icon, so the class's `constructed`, a public GObject vfunc, is
//! wrapped. That covers icons GTK looks up for itself. An icon made before [`install`] is
//! not covered.

use gtk::glib;
use gtk::glib::gobject_ffi::{g_type_class_ref, GObject, GObjectClass};
use gtk::glib::translate::{from_glib_none, IntoGlib};
use gtk::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

type Constructed = unsafe extern "C" fn(*mut GObject);

/// GTK's own `constructed`, which the wrapper runs first. Set once, by [`install`].
static GTKS: OnceLock<Option<Constructed>> = OnceLock::new();
static HELD: Mutex<Vec<HeldIcon>> = Mutex::new(Vec::new());
/// Whether a sweep is already scheduled, so a burst of new icons schedules one.
static SWEEP_DUE: AtomicBool = AtomicBool::new(false);

/// One reference to an icon.
struct HeldIcon(glib::Object);

// SAFETY: an icon may be made on any thread, so the list is shared. A holder is only ever
// moved into the list and, on the main thread, counted and dropped; reference counts are
// atomic, and nothing else of the object is touched.
unsafe impl Send for HeldIcon {}

fn held() -> MutexGuard<'static, Vec<HeldIcon>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Hold every icon made from now on. Main thread only, before the first window is built.
/// Further calls do nothing.
pub(crate) fn install() {
    // SAFETY: the class reference is never given back, so the class outlives every use. An
    // icon's class is a `GObjectClass` first, and no icon exists yet to be reading it.
    unsafe {
        let class =
            g_type_class_ref(gtk::IconPaintable::static_type().into_glib()).cast::<GObjectClass>();
        if GTKS.set((*class).constructed).is_ok() {
            (*class).constructed = Some(constructed);
        }
    }
}

/// The class's `constructed`: GTK's own, then one more reference.
///
/// The sweep waits for the main loop because GTK's icon-theme lock is held here.
unsafe extern "C" fn constructed(icon: *mut GObject) {
    // SAFETY: GObject passes the live object it is constructing, and `GTKS` is the
    // implementation this one replaced.
    let icon = unsafe {
        if let Some(Some(gtks)) = GTKS.get() {
            gtks(icon);
        }
        HeldIcon(from_glib_none(icon))
    };
    held().push(icon);
    if !SWEEP_DUE.swap(true, Ordering::AcqRel) {
        glib::idle_add_once(sweep);
    }
}

/// Let go of every icon nothing else refers to. Main thread only.
fn sweep() {
    SWEEP_DUE.store(false, Ordering::Release);
    let unused: Vec<HeldIcon> = {
        let mut held = held();
        let (unused, used) = std::mem::take(&mut *held)
            .into_iter()
            .partition(|HeldIcon(icon)| icon.ref_count() == 1);
        *held = used;
        unused
    };
    // Finalized here, with the list unlocked.
    drop(unused);
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod tests;

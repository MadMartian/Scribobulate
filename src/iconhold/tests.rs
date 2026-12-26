//! Icons are made, loaded and dropped as a window does it, and each one's last reference is
//! caught where it goes. Every key is used once, so no lookup can meet an icon that is
//! finalizing: a run without the hold fails here and does not crash.

use super::{install, HeldIcon};
use crate::testpump::{until, Clock};
use gtk::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The slots in GTK's own ring (`LRU_CACHE_SIZE`), each of which keeps one icon alive.
const RING: usize = 100;
/// Enough icons to turn the ring over many times.
const ICONS: usize = 20 * RING;
/// Icons looked up per turn of the loop, so that loads end while others are being looked up.
const BURST: usize = 20;

/// A size GTK's ring does not keep (`MAX_LRU_TEXTURE_SIZE` is 128), so the test alone
/// decides which references such an icon has.
const OUTSIDE_THE_RING: i32 = 200;

/// An icon every GTK carries, asked for as the fallback of a name nothing has. GTK's cache
/// key is the whole list of names, so each made-up name gets an icon of its own. Without the
/// fallback, newer GTKs (read in 4.22.4 and 4.24.1) answer every unknown name with one shared
/// "missing" icon, and these tests would count a single icon that never goes.
const FOUND: &str = "image-missing";

/// How many icons went, by the thread that dropped the last reference.
#[derive(Default)]
struct Finalized {
    here: AtomicUsize,
    elsewhere: AtomicUsize,
}

/// Look up an icon nothing has asked for yet, and count it when it goes. With `PRELOAD` it
/// loads on a loader thread, as a `GtkImage`'s does.
fn look_up(
    theme: &gtk::IconTheme,
    name: &str,
    size: i32,
    flags: gtk::IconLookupFlags,
    finalized: &Arc<Finalized>,
) -> gtk::IconPaintable {
    let icon = theme.lookup_icon(name, &[FOUND], size, 1, gtk::TextDirection::None, flags);
    let main = std::thread::current().id();
    let finalized = Arc::clone(finalized);
    icon.add_weak_ref_notify(move || {
        let count = if std::thread::current().id() == main {
            &finalized.here
        } else {
            &finalized.elsewhere
        };
        count.fetch_add(1, Ordering::Relaxed);
    });
    icon
}

fn theme() -> gtk::IconTheme {
    let display = gtk::gdk::Display::default().expect("the test needs a display");
    gtk::IconTheme::for_display(&display)
}

/// A sweep passes over an icon still in use, so another thread dropping the use does not
/// finalize it; the next sweep does.
#[gtktest::test]
fn an_icon_in_use_outlasts_a_sweep_and_the_thread_that_drops_it() {
    install();
    let theme = theme();
    let none = gtk::IconLookupFlags::empty();
    let finalized = Arc::new(Finalized::default());
    let gone = |n| {
        until(Clock::Idle, "a sweep to let the unused icons go", || {
            finalized.here.load(Ordering::Relaxed) == n
        });
    };
    let used = look_up(
        &theme,
        "scribobulate-used",
        OUTSIDE_THE_RING,
        none,
        &finalized,
    );
    let first = look_up(
        &theme,
        "scribobulate-first",
        OUTSIDE_THE_RING,
        none,
        &finalized,
    );
    assert_ne!(used, first, "precondition: each name has its own icon");
    drop(first);
    gone(1);

    let used = HeldIcon(used.upcast());
    std::thread::spawn(move || drop(used))
        .join()
        .expect("the other thread only drops a reference");
    assert_eq!(finalized.elsewhere.load(Ordering::Relaxed), 0);

    drop(look_up(
        &theme,
        "scribobulate-second",
        OUTSIDE_THE_RING,
        none,
        &finalized,
    ));
    gone(3);
}

/// No icon is finalized off the main thread, and those nothing uses are let go.
#[gtktest::test]
fn an_unused_icon_goes_on_the_main_thread_and_goes() {
    install();
    // GTK makes its default style with the first widget or SVG icon, without a lock. Every
    // window has widgets before icons; without one here two loader threads make it at once,
    // and one frees what the other uses (`gtk_css_static_style_get_default`,
    // read in GTK 4.24.1; GTK4Rs/AP-429).
    let _widget = gtk::Label::new(None);
    let theme = theme();
    let finalized = Arc::new(Finalized::default());
    for n in 0..ICONS {
        let name = format!("scribobulate-loaded-{n}");
        drop(look_up(
            &theme,
            &name,
            16,
            gtk::IconLookupFlags::PRELOAD,
            &finalized,
        ));
        if n % BURST == 0 {
            gtk::glib::MainContext::default().iteration(false);
        }
    }
    // Each further icon turns the ring by one and runs a sweep, and none of these load, so
    // the loads still queued run out.
    let mut made = ICONS;
    until(Clock::Worker, "all but a ringful of icons to go", || {
        let name = format!("scribobulate-unloaded-{made}");
        drop(look_up(
            &theme,
            &name,
            16,
            gtk::IconLookupFlags::empty(),
            &finalized,
        ));
        made += 1;
        let here = finalized.here.load(Ordering::Relaxed);
        let elsewhere = finalized.elsewhere.load(Ordering::Relaxed);
        made - here - elsewhere <= 2 * RING
    });
    let elsewhere = finalized.elsewhere.load(Ordering::Relaxed);
    assert_eq!(
        elsewhere, 0,
        "of {made} icons, finalized on a loader thread"
    );
}

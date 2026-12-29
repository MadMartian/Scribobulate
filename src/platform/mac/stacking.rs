//! macOS only. Puts the windows of a cold start in the order they are meant to be in, once
//! every one of them has been drawn.
//!
//! ## What the platform does, and why it is a problem here
//!
//! `gtk_window_present` orders a new window front at once, and GDK does it AGAIN when the
//! window's first frame is drawn (`_gdk_macos_surface_do_delayed_show`). Several windows
//! presented in one turn of the main loop therefore end in the order of their first frames,
//! which is mostly the order they were built in, whatever was presented last. MEASURED (GTK
//! 4.24.1, macOS 27.3, arm64): a file opened with the application arrives while the saved session is
//! read, so its window is built first; it ended in front in 8 of 20 starts.
//!
//! The window server then applies such a burst late, some 25 ms after the last of those calls
//! and with no further one. In a build slowed by logging, the window ordered before last was
//! then at times on top of the key window. GTK's own order (`gtk_application_get_windows`,
//! `is-active`) does not show it; `-[NSApplication orderedWindows]` does.
//!
//! ## What this supplies
//!
//! One ordering after the last first frame: the front window presented, and each of the others
//! placed directly behind the one before it, which makes no other window key and leaves other
//! applications' windows where they are.
//!
//! Then a look at what came of it, as long as a full-screen window of ours has the screen:
//! ordered while macOS still changes Spaces, the front window does not get it.

use gtk::prelude::*;
use gtk::{glib, Application, ApplicationWindow};
use std::cell::RefCell;
use std::ffi::{c_char, c_void};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Past this the reader may have chosen a window, which is not to be taken from in front. Long
/// enough for a slow machine to draw them all: until then there is little to choose from.
const WITHIN: Duration = Duration::from_secs(10);
/// How long macOS is given to show what was ordered before it is ordered again.
const SHOWN_WITHIN: Duration = Duration::from_millis(500);

type Id = *mut c_void;
type Sel = *const c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn sel_registerName(name: *const c_char) -> Sel;
    /// Untyped on purpose; see `fullscreen.rs`.
    fn objc_msgSend();
}

unsafe extern "C" {
    fn gdk_macos_surface_get_native_window(surface: *mut c_void) -> Id;
}

struct Settling {
    app: Application,
    front_first: fn(&Application) -> Vec<ApplicationWindow>,
    drawn: RefCell<Vec<ApplicationWindow>>,
    until: Instant,
}

/// Order `app`'s windows as `front_first` has them by the time each has drawn a frame. A
/// full-screen window takes the screen as its transition ends, so that is waited for first.
pub(crate) fn once_drawn(
    app: &Application,
    front_first: fn(&Application) -> Vec<ApplicationWindow>,
) {
    let app = app.clone();
    winplace::after_full_screen(move || {
        next(&Rc::new(Settling {
            app,
            front_first,
            drawn: RefCell::default(),
            until: Instant::now() + WITHIN,
        }));
    });
}

/// Wait for a window that has not drawn since, or finish.
fn next(settling: &Rc<Settling>) {
    if Instant::now() > settling.until {
        return;
    }
    let windows = (settling.front_first)(&settling.app);
    let waits = |w: &&ApplicationWindow| w.is_mapped() && !settling.drawn.borrow().contains(w);
    let Some(window) = windows.iter().find(waits) else {
        order(&windows);
        see_to_it(settling);
        return;
    };
    let Some(clock) = window.frame_clock() else {
        return;
    };
    settling.drawn.borrow_mut().push(window.clone());
    // `after-paint` also ends a frame that painted nothing.
    window.queue_draw();
    let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
    let settling = Rc::clone(settling);
    let id = clock.connect_after_paint({
        let handler = Rc::clone(&handler);
        move |clock| {
            if let Some(id) = handler.take() {
                clock.disconnect(id);
                next(&settling);
            }
        }
    });
    handler.replace(Some(id));
}

/// Order the windows again for as long as the front one is kept off the screen by a
/// full-screen window of ours. Not by anything else: the reader may be in another application.
fn see_to_it(settling: &Rc<Settling>) {
    let settling = Rc::clone(settling);
    glib::timeout_add_local_once(SHOWN_WITHIN, move || {
        if Instant::now() > settling.until {
            return;
        }
        let windows = (settling.front_first)(&settling.app);
        let on_screen = numbers_on_screen();
        let is_shown = |w: &ApplicationWindow| {
            native(w).is_some_and(|native| on_screen.contains(&number(native)))
        };
        let mut shown = windows.iter().filter(|w| w.is_mapped());
        let Some(front) = shown.next() else { return };
        if !is_shown(front) && shown.any(|w| w.is_fullscreen() && is_shown(w)) {
            log::debug!("macOS: the front window is not on the screen; ordering again");
            order(&windows);
            see_to_it(&settling);
        }
    });
}

fn order(front_first: &[ApplicationWindow]) {
    let mut shown = front_first.iter().filter(|w| w.is_mapped());
    let Some(front) = shown.next() else { return };
    front.present();
    let mut before = native(front);
    for window in shown {
        let ns = native(window);
        if let (Some(ns), Some(before)) = (ns, before) {
            place_behind(ns, before);
        }
        before = ns.or(before);
    }
}

/// `window`'s `NSWindow`, borrowed: it lives as long as the surface.
fn native(window: &ApplicationWindow) -> Option<Id> {
    let surface = window.surface()?;
    if surface.type_().name() != "GdkMacosToplevelSurface" {
        return None;
    }
    // SAFETY: a live `GdkMacosSurface`, as its type name says.
    let ns = unsafe { gdk_macos_surface_get_native_window(surface.as_ptr().cast()) };
    (!ns.is_null()).then_some(ns)
}

/// `-[NSWindow windowNumber]`.
fn number(window: Id) -> isize {
    // SAFETY: a live `NSWindow`, on the main thread, messaged through a pointer of the
    // selector's exact signature.
    unsafe {
        let number: extern "C" fn(Id, Sel) -> isize =
            std::mem::transmute(objc_msgSend as *const ());
        number(window, sel_registerName(c"windowNumber".as_ptr()))
    }
}

/// `-[NSWindow orderWindow:NSWindowBelow relativeTo:]`, `before`'s window number.
fn place_behind(window: Id, before: Id) {
    const NS_WINDOW_BELOW: isize = -1;
    let before = number(before);
    // SAFETY: as in `number`.
    unsafe {
        let order: extern "C" fn(Id, Sel, isize, isize) =
            std::mem::transmute(objc_msgSend as *const ());
        order(
            window,
            sel_registerName(c"orderWindow:relativeTo:".as_ptr()),
            NS_WINDOW_BELOW,
            before,
        );
    }
}

/// The numbers of the windows on screen, any application's, front first: the window server's
/// list, because `-[NSWindow isOnActiveSpace]` also said so of a window on the desktop while
/// another one's full-screen Space was showing.
fn numbers_on_screen() -> Vec<isize> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        /// The window numbers themselves are the array's values.
        fn CGWindowListCreate(option: u32, relative_to: u32) -> *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(array: *const c_void) -> isize;
        fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
        fn CFRelease(object: *const c_void);
    }
    const ON_SCREEN_ONLY: u32 = 1;
    // SAFETY: the array is ours to release, and is read within its count before that. It is
    // null without a window server session.
    unsafe {
        let list = CGWindowListCreate(ON_SCREEN_ONLY, 0);
        if list.is_null() {
            return Vec::new();
        }
        let numbers = (0..CFArrayGetCount(list))
            .map(|i| CFArrayGetValueAtIndex(list, i) as isize)
            .collect();
        CFRelease(list);
        numbers
    }
}

/// The titles of this application's windows that are on screen, front first.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn titles_on_screen() -> Vec<String> {
    let ours: Vec<(isize, String)> = gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<ApplicationWindow>().ok())
        .filter_map(|w| Some((number(native(&w)?), w.title()?.to_string())))
        .collect();
    numbers_on_screen()
        .iter()
        .filter_map(|n| ours.iter().find(|(ours, _)| ours == n))
        .map(|(_, title)| title.clone())
        .collect()
}

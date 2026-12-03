//! Keep the toolbar clickable in native full screen, where an invisible AppKit window
//! sits over it (GTK4Rs/AP-406).
//!
//! # The fault
//!
//! In native full screen, toolbar clicks were lost, or hit the button next to the one
//! aimed at, and a second click worked. Hover tooltips stopped following the pointer
//! too. Windowed, everything worked. MEASURED, GTK 4.24.1 / macOS 26, with a
//! capture-phase event probe on the window: after the first tooltip showed, no further
//! pointer motion reached the window, while presses and releases still arrived at the
//! right coordinates and the button did not fire. Driven: hover New Document until its
//! tooltip shows, move away, hover Search, click once. The first click was lost 5/5 and
//! the second opened the find bar 5/5. The operator also triggers it by touching the
//! top edge of the screen, which reveals the menu bar.
//!
//! # The cause
//!
//! In full screen AppKit moves the window's title bar into a window of its own, an
//! `NSToolbarFullScreenWindow`: a borderless child of the document window, the full
//! width of the screen and 32pt tall, placed over the top of the content. That is
//! exactly the toolbar row, because GDK keeps the content the full height of the screen
//! (`window:willUseFullScreenContentSize:`, `gdk/macos/GdkMacosWindow.c:674` at 4.24.1).
//! It stays there, invisible, while the title bar is hidden. MEASURED by listing
//! `[NSApp windows]` in full screen: one such window, frame `(0,1052,1728,32)`, a child
//! of the document window and visible. Once it has taken the pointer (after a tooltip
//! maps, or after the menu bar is revealed), the document window gets no motion at all,
//! measured even over the document body, so GTK keeps the pointer where it last saw it.
//! How AppKit hands it the pointer, and why that stops motion everywhere rather than
//! only over the strip, is NOT established: the evidence is the probe above and the
//! correction below, which changes that one window and nothing else.
//!
//! # The correction
//!
//! Let the pointer through that window only while it is invisible
//! (`setIgnoresMouseEvents:YES` while its `alphaValue` is 0), and give it the pointer
//! while the title bar is revealed (alpha 1), so the three window buttons stay visible
//! and work there. A click into the revealed title bar belongs to the title bar, as in
//! any Mac app; once it hides, the toolbar under it takes clicks again.
//!
//! MEASURED, GTK 4.24.1 / macOS 26, one instance: tooltip path, first click opens the
//! find bar 5/5; reveal, let it hide, then hover Search: tooltip shows and the first
//! click lands 3/3, and 3/3 again with the buttons hovered during the reveal; close and
//! the green button each work 3/3 in the reveal; New Document, which sits under the
//! buttons, opens a document with one click 3/3 while the bar is hidden. Control, with
//! the window always taking the pointer (the original fault): first click 0/3. The
//! yellow button is greyed by AppKit in full screen, as in every Mac app.
//!
//! The reveal is read from `alphaValue` by key-value observation. Its frame is no
//! signal: revealing and hiding are the same 8pt bounce (y 1052 → 1060 → 1052), and at
//! the last `NSWindowDidMoveNotification` of a hide the alpha had reached 0 in only 2 of
//! 5 cycles. Polling would keep the process waking while idle (GTK4Rs/AP-359).
//!
//! No automated test can reach this: it needs a native full-screen Space. The guard is
//! `tests/MANUAL-TEST.md` 7.29m; the unit test below pins only the deferred edit's
//! state check.
//!
//! The window is found as the one that holds the window's own close button, not by its
//! private class name. Observed from `NSWindowDidEnterFullScreenNotification`, posted to
//! the main queue so GDK's own handler for that notification has already run, on every
//! enter, and released at `NSWindowDidExitFullScreenNotification`.

use std::ffi::{c_char, c_void, CString};

type Id = *mut c_void;
type Sel = *const c_void;
type CFStringRef = *const c_void;
type CFNotificationCenterRef = *const c_void;
type CFIndex = isize;

#[link(name = "objc")]
unsafe extern "C" {
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_getClass(name: *const c_char) -> Id;
    fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
    fn objc_registerClassPair(class: Id);
    fn class_addMethod(class: Id, name: Sel, imp: *const c_void, types: *const c_char) -> bool;
    /// Untyped on purpose; see `src/platform/mac/fullscreen.rs`: on aarch64 it must be called through
    /// a pointer carrying the exact signature of the selector being sent.
    fn objc_msgSend();
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: CFIndex,
        encoding: u32,
        is_external_representation: u8,
    ) -> CFStringRef;
    /// The same centre as `+[NSNotificationCenter defaultCenter]`, so it carries
    /// `NSWindow`'s notifications, reachable with a plain C callback.
    fn CFNotificationCenterGetLocalCenter() -> CFNotificationCenterRef;
    fn CFNotificationCenterAddObserver(
        center: CFNotificationCenterRef,
        observer: *const c_void,
        callback: NotificationCallback,
        name: CFStringRef,
        object: *const c_void,
        suspension_behavior: CFIndex,
    );
}

unsafe extern "C" {
    /// `dispatch_get_main_queue()` is a macro over this symbol (libSystem).
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

type NotificationCallback = extern "C" fn(
    center: CFNotificationCenterRef,
    observer: *mut c_void,
    name: CFStringRef,
    object: *const c_void,
    user_info: *const c_void,
);

const UTF8: u32 = 0x0800_0100;
/// Ignored by the local centre; named for the reader.
const DELIVER_IMMEDIATELY: CFIndex = 4;

const DID_ENTER: &str = "NSWindowDidEnterFullScreenNotification";
const DID_EXIT: &str = "NSWindowDidExitFullScreenNotification";
/// A window closed while in full screen gets no `DID_EXIT`; this releases it instead.
const WILL_CLOSE: &str = "NSWindowWillCloseNotification";

/// `NSWindowStyleMaskFullScreen`, `AppKit.framework/Headers/NSWindow.h`.
const STYLE_FULLSCREEN: usize = 1 << 14;
/// `NSWindowCloseButton`.
const CLOSE_BUTTON: isize = 0;

/// Which way a window is going.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Transition {
    Entered,
    Exited,
}

/// Watch every window entering and leaving native full screen. Call once, from
/// `startup`. Never removed: it lives as long as the process.
pub(crate) fn keep_toolbar_clear_of_title_bar_reveal() {
    for (name, callback) in [
        (DID_ENTER, on_did_enter as NotificationCallback),
        (DID_EXIT, on_did_exit as NotificationCallback),
        (WILL_CLOSE, on_will_close as NotificationCallback),
    ] {
        // SAFETY: `name` is a live Rust string of its true byte length.
        let cf_name = unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                name.as_ptr(),
                name.len() as CFIndex,
                UTF8,
                0,
            )
        };
        if cf_name.is_null() {
            log::warn!("macOS full screen: cannot build {name}; toolbar reveal fix disabled");
            continue;
        }
        // SAFETY: the centre is a process singleton, the callback has the signature
        // CF expects, and a null observer/object means "no context, any window".
        // `cf_name` is deliberately never released, matching an observer that is
        // never removed (the reasoning in `appearance.rs`, `track_system_dark_mode`).
        unsafe {
            CFNotificationCenterAddObserver(
                CFNotificationCenterGetLocalCenter(),
                std::ptr::null(),
                callback,
                cf_name,
                std::ptr::null(),
                DELIVER_IMMEDIATELY,
            );
        }
    }
}

extern "C" fn on_did_enter(
    _c: CFNotificationCenterRef,
    _o: *mut c_void,
    _n: CFStringRef,
    object: *const c_void,
    _u: *const c_void,
) {
    post(object, Transition::Entered);
}

extern "C" fn on_did_exit(
    _c: CFNotificationCenterRef,
    _o: *mut c_void,
    _n: CFStringRef,
    object: *const c_void,
    _u: *const c_void,
) {
    post(object, Transition::Exited);
}

/// Synchronously, while the closing window is still whole: a window closed in full
/// screen never posts `DID_EXIT`, and its observation would outlive it.
extern "C" fn on_will_close(
    _c: CFNotificationCenterRef,
    _o: *mut c_void,
    _n: CFStringRef,
    object: *const c_void,
    _u: *const c_void,
) {
    let _ = std::panic::catch_unwind(|| {
        if !object.is_null() {
            // SAFETY: the notification's object is the live closing `NSWindow`.
            unsafe { stop_following(object as Id, "closed") };
        }
    });
}

/// A window and what happened to it, carried across the main-queue hop.
struct Pending {
    window: Id,
    transition: Transition,
}

/// Defer the edit to the next main-queue turn, after every observer of this
/// notification (GDK's delegate among them) has run.
fn post(window: *const c_void, transition: Transition) {
    let _ = std::panic::catch_unwind(|| {
        let window = window as Id;
        if window.is_null() {
            return;
        }
        // Retained for the hop, released in `run`, so a window closed in between is
        // still a valid object when the edit reaches it.
        // SAFETY: `window` is the notification's object, a live `NSWindow`.
        unsafe { send_id(window, "retain") };
        let pending = Box::into_raw(Box::new(Pending { window, transition }));
        // SAFETY: the main queue is a process singleton, and `run` takes back the
        // box it is given exactly once.
        unsafe { dispatch_async_f(&raw const _dispatch_main_q, pending.cast(), run) };
    });
}

extern "C" fn run(context: *mut c_void) {
    // SAFETY: `context` is the box `post` leaked, handed over exactly once.
    let pending = unsafe { Box::from_raw(context.cast::<Pending>()) };
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: retained by `post`, so still a live `NSWindow`.
        unsafe { apply(pending.window, pending.transition) };
    });
    // SAFETY: balances the `retain` in `post`.
    unsafe { send_id(pending.window, "release") };
}

/// What to do to a window, given where it is going and where it now is. `None` when
/// the state moved on before the deferred edit ran (out of full screen before the
/// enter edit, or back in before the exit edit).
fn decide(transition: Transition, style_mask: usize) -> Option<bool> {
    let in_fullscreen = style_mask & STYLE_FULLSCREEN != 0;
    match transition {
        Transition::Entered if in_fullscreen => Some(true),
        Transition::Exited if !in_fullscreen => Some(false),
        _ => None,
    }
}

thread_local! {
    /// Each full-screen document window with the title bar window being observed for it,
    /// both retained until the window leaves full screen.
    static OBSERVED: std::cell::RefCell<Vec<(usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The one observer object, built on first use and never released.
    static OBSERVER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `NSKeyValueObservingOptionNew | NSKeyValueObservingOptionInitial`: the initial call
/// sets the state at once, before the title bar has ever been revealed.
const KVO_NEW_AND_INITIAL: usize = 0x1 | 0x4;
const ALPHA: &str = "alphaValue";

/// On enter, start following the title bar window's visibility; on exit, stop.
///
/// # Safety
/// `window` must be a live `NSWindow`.
unsafe fn apply(window: Id, transition: Transition) {
    // SAFETY (whole body): every send below goes through a pointer typed to the exact
    // signature of an `NSWindow`/`NSView`/`NSObject` selector, as aarch64 requires, and
    // `window` is live per the contract.
    unsafe {
        let style_mask: usize =
            typed::<extern "C" fn(Id, Sel) -> usize>()(window, sel("styleMask"));
        let Some(entered) = decide(transition, style_mask) else {
            return;
        };
        if !entered {
            stop_following(window, "left full screen");
            return;
        }
        if OBSERVED.with(|o| o.borrow().iter().any(|(w, _)| *w == window as usize)) {
            return;
        }
        let button_of = typed::<extern "C" fn(Id, Sel, isize) -> Id>();
        let close = button_of(window, sel("standardWindowButton:"), CLOSE_BUTTON);
        if close.is_null() {
            log::warn!(
                "macOS full screen: no close button found; toolbar clicks may need a second try"
            );
            return;
        }
        let title_bar_window = typed::<extern "C" fn(Id, Sel) -> Id>()(close, sel("window"));
        // Only a window other than the document window itself: windowed, the buttons
        // live in the document window, which must keep its mouse.
        if title_bar_window.is_null() || title_bar_window == window {
            log::warn!("macOS full screen: no separate title bar window; toolbar clicks may need a second try");
            return;
        }
        let (Some(observer), Some(key)) = (observer(), alpha_key()) else {
            log::warn!("macOS full screen: cannot observe the title bar; toolbar clicks may need a second try");
            return;
        };
        send_id(window, "retain");
        send_id(title_bar_window, "retain");
        OBSERVED.with(|o| {
            o.borrow_mut()
                .push((window as usize, title_bar_window as usize))
        });
        typed::<extern "C" fn(Id, Sel, Id, Id, usize, *mut c_void)>()(
            title_bar_window,
            sel("addObserver:forKeyPath:options:context:"),
            observer,
            key as Id,
            KVO_NEW_AND_INITIAL,
            std::ptr::null_mut(),
        );
        log::debug!("macOS full screen: following the title bar window's reveal");
    }
}

/// Stop following `window`'s title bar window and release both. Does nothing for a
/// window not being followed.
///
/// # Safety
/// `window` must be a live `NSWindow`.
unsafe fn stop_following(window: Id, why: &str) {
    let entry = OBSERVED.with(|o| {
        let mut o = o.borrow_mut();
        let i = o.iter().position(|(w, _)| *w == window as usize)?;
        Some(o.remove(i))
    });
    let Some((_, title_bar_window)) = entry else {
        return;
    };
    let title_bar_window = title_bar_window as Id;
    // SAFETY: both were retained in `apply`, so are live; the observer was registered
    // for exactly this key path on exactly this window.
    unsafe {
        if let (Some(observer), Some(key)) = (observer(), alpha_key()) {
            typed::<extern "C" fn(Id, Sel, Id, Id)>()(
                title_bar_window,
                sel("removeObserver:forKeyPath:"),
                observer,
                key as Id,
            );
        }
        send_id(title_bar_window, "release");
        send_id(window, "release");
    }
    log::debug!("macOS full screen: stopped following the title bar ({why})");
}

/// The observer object, an instance of a class built here with one method,
/// `observeValueForKeyPath:ofObject:change:context:`.
fn observer() -> Option<Id> {
    let existing = OBSERVER.with(|o| o.get());
    if existing != 0 {
        return Some(existing as Id);
    }
    // SAFETY: plain Objective-C runtime calls with live NUL-terminated names; the method
    // is added before the class is registered, with the type encoding of its signature
    // (`void`, self, _cmd, three objects, a pointer).
    let instance = unsafe {
        let superclass = objc_getClass(c"NSObject".as_ptr());
        let mut class = objc_allocateClassPair(
            superclass,
            c"ScribobulateTitleBarRevealObserver".as_ptr(),
            0,
        );
        if class.is_null() {
            // Already registered (cannot happen with `OBSERVER` unset, but harmless).
            class = objc_getClass(c"ScribobulateTitleBarRevealObserver".as_ptr());
        } else {
            let imp: extern "C" fn(Id, Sel, Id, Id, Id, *mut c_void) = alpha_changed;
            class_addMethod(
                class,
                sel("observeValueForKeyPath:ofObject:change:context:"),
                imp as *const c_void,
                c"v@:@@@^v".as_ptr(),
            );
            objc_registerClassPair(class);
        }
        if class.is_null() {
            return None;
        }
        let send = typed::<extern "C" fn(Id, Sel) -> Id>();
        send(send(class, sel("alloc")), sel("init"))
    };
    if instance.is_null() {
        return None;
    }
    OBSERVER.with(|o| o.set(instance as usize));
    Some(instance)
}

/// The title bar window's alpha changed: ignore the pointer while it is invisible.
extern "C" fn alpha_changed(
    _self: Id,
    _cmd: Sel,
    _key_path: Id,
    object: Id,
    _change: Id,
    _context: *mut c_void,
) {
    let _ = std::panic::catch_unwind(|| {
        if object.is_null() {
            return;
        }
        // SAFETY: `object` is the observed title bar window, retained while observed;
        // each send has its selector's exact signature.
        unsafe {
            let alpha = typed::<extern "C" fn(Id, Sel) -> f64>()(object, sel("alphaValue"));
            let ignore = pass_through(alpha);
            let now = typed::<extern "C" fn(Id, Sel) -> bool>()(object, sel("ignoresMouseEvents"));
            if now != ignore {
                typed::<extern "C" fn(Id, Sel, bool)>()(
                    object,
                    sel("setIgnoresMouseEvents:"),
                    ignore,
                );
                log::debug!(
                    "macOS full screen: title bar {}",
                    if ignore {
                        "hidden, pointer passes through"
                    } else {
                        "revealed, takes the pointer"
                    }
                );
            }
        }
    });
}

/// Whether the title bar window should let the pointer through at `alpha`.
fn pass_through(alpha: f64) -> bool {
    alpha < 0.5
}

/// The `alphaValue` key path as a `CFString` (toll-free an `NSString`), created once and
/// kept for the life of the process.
fn alpha_key() -> Option<CFStringRef> {
    thread_local!(static KEY: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
    let cached = KEY.with(|k| k.get());
    if cached != 0 {
        return Some(cached as CFStringRef);
    }
    // SAFETY: `ALPHA` is a live string of its true byte length.
    let key = unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            ALPHA.as_ptr(),
            ALPHA.len() as CFIndex,
            UTF8,
            0,
        )
    };
    if key.is_null() {
        return None;
    }
    KEY.with(|k| k.set(key as usize));
    Some(key)
}

/// `objc_msgSend` as a pointer of type `F`.
///
/// # Safety
/// `F` must be an `extern "C" fn` type matching the selector it will be used with.
unsafe fn typed<F: Copy>() -> F {
    // SAFETY: per the contract; function pointers are all one size.
    unsafe { std::mem::transmute_copy(&(objc_msgSend as *const ())) }
}

/// Send a no-argument, object-returning message (`retain`, `release`).
///
/// # Safety
/// `receiver` must be a live object that answers `name`.
unsafe fn send_id(receiver: Id, name: &str) {
    // SAFETY: per the contract.
    unsafe { typed::<extern "C" fn(Id, Sel) -> Id>()(receiver, sel(name)) };
}

fn sel(name: &str) -> Sel {
    let name = CString::new(name).expect("selector literals carry no NUL");
    // SAFETY: a live NUL-terminated string; selectors are interned for the process.
    unsafe { sel_registerName(name.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::{decide, pass_through, Transition, STYLE_FULLSCREEN};

    /// The deferred edit must act only on the state it was posted for, or a fast
    /// enter-then-exit would leave a windowed window observed.
    #[test]
    fn the_deferred_edit_acts_only_if_the_window_is_still_where_it_went() {
        assert_eq!(decide(Transition::Entered, STYLE_FULLSCREEN), Some(true));
        assert_eq!(decide(Transition::Entered, 0), None);
        assert_eq!(decide(Transition::Exited, 0), Some(false));
        assert_eq!(decide(Transition::Exited, STYLE_FULLSCREEN), None);
    }

    /// Invisible lets the pointer through; revealed takes it.
    #[test]
    fn the_title_bar_takes_the_pointer_only_while_revealed() {
        assert!(pass_through(0.0));
        assert!(!pass_through(1.0));
    }
}

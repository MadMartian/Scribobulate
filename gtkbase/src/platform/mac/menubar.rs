//! The menu bar and the end of the start, for a program with windows that is no
//! `GtkApplication`: that is what gives an editor both.
//!
//! Without a menu bar of its own the menus of the program before it stay on the screen.
//! Without `-[NSApplication finishLaunching]` it answers no assistive program: every question
//! of the accessibility interface failed, with the menu bar there or not (macOS 27.3).
//!
//! The items name what AppKit's own windows do (`performClose:`), so they act on the window
//! that has the keyboard and are greyed without one. GDK takes the keys of its own windows
//! before the menu bar sees them: [`crate::close_by_the_usual_keys`] answers those.

use std::ffi::{c_char, c_void, CStr};

type Id = *mut c_void;
type Sel = *const c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    /// Untyped on purpose; see `fullscreen.rs`.
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// Each menu by its title, with its one item and that item's key. macOS shows the program's
/// own name for the first title.
const MENUS: [(&CStr, &CStr, &CStr); 2] = [
    (c"Scribobulate", c"Quit Scribobulate", c"q"),
    (c"File", c"Close", c"w"),
];

/// Give the program a menu bar whose Quit and Close both close the window in front, and
/// nothing else. On the main thread, once, as soon as GTK has started.
pub fn finish_launching() {
    // SAFETY: on the main thread. Each message is sent through a pointer of exactly the
    // signature `NSApplication.h`, `NSMenu.h`, `NSMenuItem.h` and `NSString.h` give it, and
    // the strings are NUL-terminated. `new` and `init…` answer objects this owns: what holds
    // them after `addItem:`, `setSubmenu:` and `setMainMenu:` retains them, and the one
    // reference of ours is left, for menus that stay as long as the process.
    unsafe {
        let get: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let tell: extern "C" fn(Id, Sel) = std::mem::transmute(objc_msgSend as *const ());
        let give: extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
        let titled: extern "C" fn(Id, Sel, Id) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let spelled: extern "C" fn(Id, Sel, *const c_char) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let item: extern "C" fn(Id, Sel, Id, Sel, Id) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let selector = |name: &CStr| sel_registerName(name.as_ptr());
        let class = |name: &CStr| objc_getClass(name.as_ptr());
        let text = |of: &CStr| {
            spelled(
                class(c"NSString"),
                selector(c"stringWithUTF8String:"),
                of.as_ptr(),
            )
        };

        let pool = objc_autoreleasePoolPush();
        let bar = get(class(c"NSMenu"), selector(c"new"));
        for (title, does, key) in MENUS {
            let menu = titled(
                get(class(c"NSMenu"), selector(c"alloc")),
                selector(c"initWithTitle:"),
                text(title),
            );
            // Command is the modifier an item has by itself.
            let close = item(
                get(class(c"NSMenuItem"), selector(c"alloc")),
                selector(c"initWithTitle:action:keyEquivalent:"),
                text(does),
                selector(c"performClose:"),
                text(key),
            );
            give(menu, selector(c"addItem:"), close);
            let holder = get(class(c"NSMenuItem"), selector(c"new"));
            give(holder, selector(c"setSubmenu:"), menu);
            give(bar, selector(c"addItem:"), holder);
        }
        let application = get(class(c"NSApplication"), selector(c"sharedApplication"));
        give(application, selector(c"setMainMenu:"), bar);
        tell(application, selector(c"finishLaunching"));
        objc_autoreleasePoolPop(pool);
    }
}

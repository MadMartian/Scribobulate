//! macOS only. Keeps the menu bar's commands, and so every shortcut they carry, off the
//! document while a window that is not GTK's (a save, open or folder panel) has the
//! keyboard, and gives the standard editing keys to that window's text field.
//!
//! ## What the platform does, and why it is a problem here
//!
//! A key pressed in a native panel never becomes a GTK event: GDK leaves an event for a
//! foreign `NSWindow` alone (`_gdk_macos_display_translate`, `gdkmacosdisplay-translate.c`
//! :1210, GTK 4.24.1) and passes it to `-[NSApplication sendEvent:]`
//! (`gdkmacosdisplay.c:331`). AppKit offers a key equivalent to the key window and then to
//! the menu bar. This application's shortcuts are key equivalents there, one per menu item
//! (`menubar.rs`), and GTK's `GNSMenuItem` runs its action on
//! `gtk_application_get_active_window` (`gtkapplication-quartz-menu.c:302-350`): the last
//! GTK window that had the focus, never the panel. REPORTED (GTK 4.24.1, macOS 27.3): with
//! the Save As panel up, Cmd+Z undid the edit in the document behind it, Cmd+A selected
//! all of the document, and Cmd+X and Cmd+V did nothing to the name being typed.
//!
//! GTK has an answer for its own `text.*`, `clipboard.*` and `selection.*` actions: those
//! items carry AppKit's `undo:`, `cut:`… and no target, so they find the panel's field by
//! themselves (`gtkapplication-quartz-menu.c:114-125`). A menu whose items name the
//! application's own `win.*` actions gets none of that.
//!
//! ## What this supplies
//!
//! One rule in the two methods every such item goes through, `validateMenuItem:` (may it
//! run now) and `didSelectItem:` (run it), so it covers every item, whatever its shortcut
//! and however it is chosen. It asks which window is key **at that moment**
//! ([`command_for`]):
//!
//! * a GTK window, or none: GTK's own methods run, as if this module did not exist;
//! * any other window: the standard editing keys (⌘Z ⇧⌘Z ⌘X ⌘C ⌘V ⌘A) go to that window's
//!   text field as the AppKit actions a Mac application's Edit menu sends, ⌘Q still quits,
//!   and every other item is disabled.
//!
//! Nothing is remembered, so there is nothing to restore when a panel closes, and clicking
//! the document while the panel stays open gives the document its shortcuts back.
//!
//! The editing keys are recognised by the item's shortcut, not its action, which GTK does
//! not expose: a reader who moves Undo to another key loses ⌘Z in the panel, not in the
//! document.
//!
//! Method replacement, because both methods belong to a private class of GTK's and no
//! public call reaches them. If a GTK release renames either, or the class GDK's windows
//! have, nothing is replaced and a warning says so.

use std::ffi::{c_char, c_void, CStr};
use std::sync::OnceLock;

// Declared by hand rather than by taking `objc2`, as `fullscreenmenu.rs` does.
type Id = *mut c_void;
type Sel = *const c_void;
type Method = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn class_getInstanceMethod(class: Id, name: Sel) -> Method;
    fn method_getImplementation(method: Method) -> *const c_void;
    fn method_setImplementation(method: Method, imp: *const c_void) -> *const c_void;
    fn method_getNumberOfArguments(method: Method) -> u32;
    /// Untyped on purpose; see `fullscreen.rs`. Each use transmutes it to the exact
    /// signature of the selector it sends, which aarch64 requires.
    fn objc_msgSend();
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// `-[GNSMenuItem validateMenuItem:]`. `C-unwind` so that an Objective-C exception raised
/// under GTK's own method passes through to AppKit, as it did before the replacement.
type ValidateImp = extern "C-unwind" fn(Id, Sel, Id) -> bool;
/// `-[GNSMenuItem didSelectItem:]`.
type SelectImp = extern "C-unwind" fn(Id, Sel, Id);

/// GTK's own two methods, which run whenever a GTK window, or none, is key.
struct Originals {
    validate: ValidateImp,
    select: SelectImp,
}

static ORIGINALS: OnceLock<Originals> = OnceLock::new();

/// Whose window has the keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum KeyWindow {
    /// No window of this application is key.
    None,
    /// One of GDK's: a document window or a GTK dialog.
    Gtk,
    /// Anything else: a panel of AppKit's.
    Native,
}

/// What a menu item does when it is chosen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Command {
    /// What GTK has it do.
    App,
    /// This AppKit action, on the key window's text field.
    Field(&'static CStr),
    Nothing,
}

// `NSEventModifierFlags`, `AppKit.framework/Headers/NSEvent.h`.
const SHIFT: usize = 1 << 17;
const CONTROL: usize = 1 << 18;
const OPTION: usize = 1 << 19;
const COMMAND: usize = 1 << 20;

/// The rule: what the item with this key equivalent does while `key_window` is key.
fn command_for(key_window: KeyWindow, key: &str, modifiers: usize) -> Command {
    if key_window != KeyWindow::Native {
        return Command::App;
    }
    match (modifiers & (SHIFT | CONTROL | OPTION | COMMAND), key) {
        (COMMAND, "z") => Command::Field(c"undo:"),
        (m, "z") if m == COMMAND | SHIFT => Command::Field(c"redo:"),
        (COMMAND, "x") => Command::Field(c"cut:"),
        (COMMAND, "c") => Command::Field(c"copy:"),
        (COMMAND, "v") => Command::Field(c"paste:"),
        (COMMAND, "a") => Command::Field(c"selectAll:"),
        // The application's, not the document's: quitting asks about unsaved changes.
        (COMMAND, "q") => Command::App,
        _ => Command::Nothing,
    }
}

/// Put the rule in place. Call once GTK is loaded; later calls do nothing.
pub(crate) fn install() {
    if ORIGINALS.get().is_some() {
        return;
    }
    // SAFETY: the names are NUL-terminated literals, and the runtime returns null for a
    // class or method it does not have. Both methods take one object besides self and
    // _cmd, checked here, and have the return types `ValidateImp` and `SelectImp` declare
    // (`gtkapplication-quartz-menu.c:302,319`). `ORIGINALS` is set before either is
    // replaced, so the replacements always find it.
    let installed = unsafe {
        let item = objc_getClass(c"GNSMenuItem".as_ptr());
        let method = |name: &CStr| -> Option<Method> {
            let method = class_getInstanceMethod(item, sel(name));
            (!method.is_null() && method_getNumberOfArguments(method) == 3).then_some(method)
        };
        if item.is_null() || gdk_window_class().is_null() {
            false
        } else if let (Some(validate), Some(select)) =
            (method(c"validateMenuItem:"), method(c"didSelectItem:"))
        {
            let originals = Originals {
                validate: std::mem::transmute::<*const c_void, ValidateImp>(
                    method_getImplementation(validate),
                ),
                select: std::mem::transmute::<*const c_void, SelectImp>(method_getImplementation(
                    select,
                )),
            };
            if ORIGINALS.set(originals).is_ok() {
                method_setImplementation(validate, validate_item as ValidateImp as *const c_void);
                method_setImplementation(select, select_item as SelectImp as *const c_void);
            }
            true
        } else {
            false
        }
    };
    if !installed {
        log::warn!(
            "GTK's menu items are not as expected; a shortcut pressed in a save or open \
             panel may act on the document behind it"
        );
    }
}

/// Replaces `-[GNSMenuItem validateMenuItem:]`.
extern "C-unwind" fn validate_item(this: Id, cmd: Sel, item: Id) -> bool {
    // SAFETY: AppKit sends this to a live `GNSMenuItem`.
    match unsafe { command_of(this) } {
        Command::App => ORIGINALS
            .get()
            .is_some_and(|gtk| (gtk.validate)(this, cmd, item)),
        // SAFETY: called by AppKit on the main thread, as a menu item's validation is.
        Command::Field(action) => sealed(false, || unsafe {
            with_sender(action, |sender| field_for(action, sender).is_some())
        }),
        Command::Nothing => false,
    }
}

/// Replaces `-[GNSMenuItem didSelectItem:]`.
extern "C-unwind" fn select_item(this: Id, cmd: Sel, sender: Id) {
    // SAFETY: as in `validate_item`.
    match unsafe { command_of(this) } {
        Command::App => {
            if let Some(gtk) = ORIGINALS.get() {
                (gtk.select)(this, cmd, sender);
            }
        }
        // SAFETY: as in `validate_item`; the signature is that of
        // `-[NSApplication sendAction:to:from:]` (SEL, id, id → BOOL).
        Command::Field(action) => sealed((), || unsafe {
            with_sender(action, |sender| {
                if let Some(field) = field_for(action, sender) {
                    let send: extern "C" fn(Id, Sel, Sel, Id, Id) -> bool = typed();
                    send(
                        application(),
                        sel(c"sendAction:to:from:"),
                        sel(action),
                        field,
                        sender,
                    );
                }
            });
        }),
        Command::Nothing => {}
    }
}

/// Run `f`, keeping a panic from crossing into AppKit; `fallback` stands in for its answer.
fn sealed<R>(fallback: R, f: impl FnOnce() -> R) -> R {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(fallback)
}

/// What `item` does now. An item that opens a submenu is GTK's throughout: disabling it
/// would take the editing keys inside it away as well.
///
/// # Safety
/// `item` must be a live `NSMenuItem`, on the main thread.
unsafe fn command_of(item: Id) -> Command {
    sealed(Command::App, || {
        // SAFETY: per the contract; the signatures are those of `-[NSMenuItem hasSubmenu]`
        // (→ BOOL), `-keyEquivalent` (→ NSString*), `-keyEquivalentModifierMask`
        // (→ NSUInteger) and `-[NSString UTF8String]` (→ const char*, valid until the
        // autorelease pool drains, which is after this call).
        unsafe {
            let key_window = key_window();
            let has_submenu: extern "C" fn(Id, Sel) -> bool = typed();
            if key_window != KeyWindow::Native || has_submenu(item, sel(c"hasSubmenu")) {
                return Command::App;
            }
            let id: extern "C" fn(Id, Sel) -> Id = typed();
            let mask: extern "C" fn(Id, Sel) -> usize = typed();
            let utf8: extern "C" fn(Id, Sel) -> *const c_char = typed();
            let key = utf8(id(item, sel(c"keyEquivalent")), sel(c"UTF8String"));
            let key = if key.is_null() {
                c""
            } else {
                CStr::from_ptr(key)
            };
            command_for(
                key_window,
                &key.to_string_lossy(),
                mask(item, sel(c"keyEquivalentModifierMask")),
            )
        }
    })
}

/// Whose window is key now.
///
/// # Safety
/// Main thread only.
unsafe fn key_window() -> KeyWindow {
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    if let Some(window) = gtk_integration_tests::STAND_IN.with(std::cell::Cell::get) {
        // SAFETY: the test keeps it alive while it is set.
        return unsafe { owner_of(window) };
    }
    // SAFETY: `-[NSApplication keyWindow]` (→ id), on the process's singleton.
    unsafe {
        let id: extern "C" fn(Id, Sel) -> Id = typed();
        owner_of(id(application(), sel(c"keyWindow")))
    }
}

/// # Safety
/// `window` must be null or a live object.
unsafe fn owner_of(window: Id) -> KeyWindow {
    if window.is_null() {
        KeyWindow::None
    // SAFETY: per the contract. Every GDK surface, popups included, is a `GdkMacosWindow`.
    } else if unsafe { is_kind_of(window, gdk_window_class()) } {
        KeyWindow::Gtk
    } else {
        KeyWindow::Native
    }
}

/// The object that would answer `action` for the key window, by AppKit's own search. That
/// search goes on to the main window, which is the document, when the key window has no
/// taker, so an object of GDK's is refused.
///
/// # Safety
/// Main thread only; `sender` must be a live object.
unsafe fn field_for(action: &CStr, sender: Id) -> Option<Id> {
    // SAFETY: `-[NSApplication targetForAction:to:from:]` (SEL, id, id → id).
    unsafe {
        let find: extern "C" fn(Id, Sel, Sel, Id, Id) -> Id = typed();
        let target = find(
            application(),
            sel(c"targetForAction:to:from:"),
            sel(action),
            std::ptr::null_mut(),
            sender,
        );
        let gdk_view = objc_getClass(c"GdkMacosBaseView".as_ptr());
        (!target.is_null()
            && !is_kind_of(target, gdk_window_class())
            && !is_kind_of(target, gdk_view))
        .then_some(target)
    }
}

/// Run `f` with a menu item that carries `action` itself, as the Edit menu's item of any
/// Mac application does. GTK's item cannot be the sender: its action is `didSelectItem:`,
/// and a receiver may read the sender's.
///
/// # Safety
/// Main thread only.
unsafe fn with_sender<R>(action: &CStr, f: impl FnOnce(Id) -> R) -> R {
    // SAFETY: `+alloc`, `-init` and `-release` with their own signatures, and
    // `-[NSMenuItem setAction:]` (SEL → void). The item is +1 from alloc/init and is
    // released once; a receiver that keeps it retains it.
    unsafe {
        let id: extern "C" fn(Id, Sel) -> Id = typed();
        let set: extern "C" fn(Id, Sel, Sel) = typed();
        let release: extern "C" fn(Id, Sel) = typed();
        let class = objc_getClass(c"NSMenuItem".as_ptr());
        let item = id(id(class, sel(c"alloc")), sel(c"init"));
        set(item, sel(c"setAction:"), sel(action));
        let result = f(item);
        release(item, sel(c"release"));
        result
    }
}

/// # Safety
/// `object` must be a live object.
unsafe fn is_kind_of(object: Id, class: Id) -> bool {
    // SAFETY: `-[NSObject isKindOfClass:]` (Class → BOOL); a null class answers NO.
    unsafe {
        let is_kind: extern "C" fn(Id, Sel, Id) -> bool = typed();
        is_kind(object, sel(c"isKindOfClass:"), class)
    }
}

/// The class of every window GDK makes; null if this GTK has none by that name.
fn gdk_window_class() -> Id {
    // SAFETY: a NUL-terminated literal.
    unsafe { objc_getClass(c"GdkMacosWindow".as_ptr()) }
}

/// `NSApp`. Null-safe to message if there were none.
///
/// # Safety
/// Main thread only, once GTK has created the application object.
unsafe fn application() -> Id {
    // SAFETY: `+[NSApplication sharedApplication]` (→ id).
    unsafe {
        let id: extern "C" fn(Id, Sel) -> Id = typed();
        id(
            objc_getClass(c"NSApplication".as_ptr()),
            sel(c"sharedApplication"),
        )
    }
}

/// `objc_msgSend` as a pointer of type `F`.
///
/// # Safety
/// `F` must be an `extern "C" fn` type matching the selector it will be used with.
unsafe fn typed<F: Copy>() -> F {
    // SAFETY: per the contract; function pointers are all one size.
    unsafe { std::mem::transmute_copy(&(objc_msgSend as *const ())) }
}

fn sel(name: &CStr) -> Sel {
    // SAFETY: a live NUL-terminated string; selectors are interned for the process.
    unsafe { sel_registerName(name.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shortcuts of the application's of every shape: letters, a shifted letter that
    /// differs from an editing key only by ⇧ or ⌥, a function key, and an item with none.
    const APP_SHORTCUTS: [(&str, usize); 9] = [
        ("s", COMMAND),
        ("w", COMMAND),
        ("n", COMMAND),
        ("x", COMMAND | SHIFT),
        ("a", COMMAND | SHIFT),
        ("s", COMMAND | OPTION),
        ("g", CONTROL),
        ("\u{f70c}", 0),
        ("", 0),
    ];
    const EDITING: [(&str, usize, &CStr); 6] = [
        ("z", COMMAND, c"undo:"),
        ("z", COMMAND | SHIFT, c"redo:"),
        ("x", COMMAND, c"cut:"),
        ("c", COMMAND, c"copy:"),
        ("v", COMMAND, c"paste:"),
        ("a", COMMAND, c"selectAll:"),
    ];

    /// **While a native panel is key, no shortcut is the document's**: the editing keys are
    /// the panel's field's, and the rest do nothing. Mutation: answering `App` for the
    /// fall-through arm, or for `Native`, fails it.
    #[test]
    fn a_native_key_window_keeps_every_shortcut_from_the_document() {
        for (key, modifiers) in APP_SHORTCUTS {
            assert_eq!(
                command_for(KeyWindow::Native, key, modifiers),
                Command::Nothing,
                "{key:?} {modifiers:#x}"
            );
        }
        for (key, modifiers, action) in EDITING {
            assert_eq!(
                command_for(KeyWindow::Native, key, modifiers),
                Command::Field(action),
                "{key:?} {modifiers:#x}"
            );
        }
        assert_eq!(command_for(KeyWindow::Native, "q", COMMAND), Command::App);
    }

    /// **The GTK this is built with still has what the rule is put into**: both methods, with
    /// the signatures assumed, and GDK's window and view classes. Opens nothing: it asks
    /// the Objective-C runtime, and needs neither GTK nor AppKit started. Mutation: a
    /// misspelt method or class name fails it.
    #[test]
    fn the_rule_takes_the_place_of_gtks_own_two_methods() {
        #[link(name = "objc")]
        unsafe extern "C" {
            fn method_getTypeEncoding(method: Method) -> *const c_char;
        }
        install();
        assert!(ORIGINALS.get().is_some(), "the rule was not put in place");
        for (name, ours, returns) in [
            (
                c"validateMenuItem:",
                validate_item as ValidateImp as *const c_void,
                // BOOL: `bool` on arm64, `signed char` on x86_64.
                &["B", "c"][..],
            ),
            (
                c"didSelectItem:",
                select_item as SelectImp as *const c_void,
                &["v"][..],
            ),
        ] {
            // SAFETY: `install` found the class and both methods; the encoding is a live
            // NUL-terminated string the runtime owns.
            let (now, encoding) = unsafe {
                let method =
                    class_getInstanceMethod(objc_getClass(c"GNSMenuItem".as_ptr()), sel(name));
                (
                    method_getImplementation(method),
                    CStr::from_ptr(method_getTypeEncoding(method)).to_string_lossy(),
                )
            };
            assert_eq!(now, ours, "{name:?} is still GTK's");
            assert!(
                returns.iter().any(|r| encoding.starts_with(r)),
                "{name:?} is {encoding}"
            );
        }
        // SAFETY: a NUL-terminated literal.
        let view = unsafe { objc_getClass(c"GdkMacosBaseView".as_ptr()) };
        assert!(!view.is_null(), "GDK's view class has another name");
    }

    /// With one of GTK's windows key, or none, every item is GTK's.
    #[test]
    fn otherwise_every_shortcut_is_the_applications() {
        for key_window in [KeyWindow::Gtk, KeyWindow::None] {
            for (key, modifiers) in APP_SHORTCUTS
                .into_iter()
                .chain(EDITING.map(|(key, modifiers, _)| (key, modifiers)))
            {
                assert_eq!(command_for(key_window, key, modifiers), Command::App);
            }
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use gtk::prelude::*;
    use std::cell::Cell;
    use std::rc::Rc;

    thread_local! {
        /// Stands in for the key window, so the test neither shows a panel nor needs the
        /// keyboard focus.
        pub(super) static STAND_IN: Cell<Option<Id>> = const { Cell::new(None) };
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: f64,
        y: f64,
    }

    unsafe fn string(text: &CStr) -> Id {
        // SAFETY: `+[NSString stringWithUTF8String:]` (const char* → id).
        unsafe {
            let make: extern "C" fn(Id, Sel, *const c_char) -> Id = typed();
            make(
                objc_getClass(c"NSString".as_ptr()),
                sel(c"stringWithUTF8String:"),
                text.as_ptr(),
            )
        }
    }

    /// Offer Command and `key` to the menu bar, as AppKit does with a key the key window
    /// did not take.
    fn press(key: &CStr) {
        /// `NSEventTypeKeyDown`.
        const KEY_DOWN: usize = 10;
        type KeyEvent =
            extern "C" fn(Id, Sel, usize, Point, usize, f64, isize, Id, Id, Id, bool, u16) -> Id;
        // SAFETY: main thread (`gtktest`); the signatures are those of
        // `+[NSEvent keyEventWithType:location:modifierFlags:timestamp:windowNumber:
        // context:characters:charactersIgnoringModifiers:isARepeat:keyCode:]`,
        // `-[NSApplication mainMenu]` and `-[NSMenu performKeyEquivalent:]`.
        unsafe {
            let make: KeyEvent = typed();
            let event = make(
                objc_getClass(c"NSEvent".as_ptr()),
                sel(c"keyEventWithType:location:modifierFlags:timestamp:windowNumber:context:characters:charactersIgnoringModifiers:isARepeat:keyCode:"),
                KEY_DOWN,
                Point { x: 0.0, y: 0.0 },
                COMMAND,
                0.0,
                0,
                std::ptr::null_mut(),
                string(key),
                string(key),
                false,
                0,
            );
            let id: extern "C" fn(Id, Sel) -> Id = typed();
            let perform: extern "C" fn(Id, Sel, Id) -> bool = typed();
            let menu = id(application(), sel(c"mainMenu"));
            assert!(!menu.is_null(), "the menu bar must be installed");
            perform(menu, sel(c"performKeyEquivalent:"), event);
        }
    }

    /// **A shortcut pressed in a native panel does not reach the window behind it**, through
    /// the real menu bar and AppKit's own key-equivalent search, and does again as soon as
    /// the panel is not key. No window is shown. The first and last counts are the control:
    /// they fail if the key never reaches the menu at all. Mutation: without the call to
    /// `install` in `menubar::track_active_window`, the panel's half fails.
    #[gtktest::test]
    fn a_shortcut_in_a_native_panel_leaves_the_window_behind_alone() {
        let previous = gtk::gio::Application::default();
        let app = crate::window::testkit::test_app_suffixed("nativekeys");
        // Stated here, not read from a keymap: a reader's own file could move either.
        app.set_accels_for_action("win.undo", &["<Meta>z"]);
        app.set_accels_for_action("win.save", &["<Meta>s"]);
        crate::platform::mac::menubar::track_active_window(&app);
        // GTK's menu items act on the DEFAULT application's active window.
        app.set_default();

        let window = gtk::ApplicationWindow::new(&app);
        let runs = Rc::new(Cell::new(0));
        for name in ["undo", "save"] {
            let action = gtk::gio::SimpleAction::new(name, None);
            let runs = runs.clone();
            action.connect_activate(move |_, _| runs.set(runs.get() + 1));
            window.add_action(&action);
        }
        let press_both = || {
            runs.set(0);
            press(c"z");
            press(c"s");
            runs.get()
        };
        // SAFETY: `+alloc`/`-init`, main thread. The panel is never put on screen.
        let id: extern "C" fn(Id, Sel) -> Id = unsafe { typed() };
        let panel = unsafe {
            id(
                id(objc_getClass(c"NSPanel".as_ptr()), sel(c"alloc")),
                sel(c"init"),
            )
        };

        // A null stand-in is "no key window", whatever this process's real one is.
        STAND_IN.with(|s| s.set(Some(std::ptr::null_mut())));
        let before = press_both();
        STAND_IN.with(|s| s.set(Some(panel)));
        let during = press_both();
        STAND_IN.with(|s| s.set(Some(std::ptr::null_mut())));
        let after = press_both();

        STAND_IN.with(|s| s.set(None));
        id(panel, sel(c"release"));
        window.destroy();
        if let Some(previous) = previous {
            previous.set_default();
        }
        assert_eq!(
            (before, during, after),
            (2, 0, 2),
            "undo and save must run before and after a native panel is key, not during"
        );
    }
}

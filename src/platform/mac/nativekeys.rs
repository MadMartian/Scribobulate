//! macOS only. Keeps the menu bar's commands, and so every shortcut they carry, off the
//! document while a window that is not GTK's (a save, open or folder panel) has the
//! keyboard, and gives the standard editing keys to that window's text field.
//!
//! ## What the platform does, and why it is a problem here (GTK4Rs/AP-431)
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
//! * a GTK window: GTK's own methods run, as if this module did not exist;
//! * any other window: the standard editing keys (⌘Z ⇧⌘Z ⌘X ⌘C ⌘V ⌘A) go to that window's
//!   text field as the AppKit actions a Mac application's Edit menu sends, the items that
//!   quit still do, whatever their shortcut ([`quits`]), and every other item is disabled;
//! * none: as for a GTK window, unless a file panel is on screen, when it is as for a
//!   panel. When a sheet of the panel's own closes (Go to Folder, or the question about
//!   replacing a file) no window is key until `sheetkey.rs` sees to it, 0.26 s later, and
//!   MEASURED (macOS 27.3) ⌘Z then undid the edit in the document.
//!
//! Nothing is remembered, so there is nothing to restore when a panel closes, and clicking
//! the document while the panel stays open gives the document its shortcuts back.
//!
//! The menu alone cannot carry the editing keys: Cut and Paste have no shortcut in the
//! keymap, because the text widget has its own, so no item answers ⌘X or ⌘V. The third
//! method, the menu's `performKeyEquivalent:`, therefore takes the editing keys itself, by
//! the same rule and only while a panel has the keyboard. Giving the two items a shortcut
//! instead would change the document: GDK passes a key no widget took on to the menu bar
//! (`gdkmacoseventsource.c:744`), so ⌘V in the outline would paste into the editor.
//!
//! Method replacement, because the classes are private to GTK and no public call reaches
//! them. If a GTK release renames one, or a method, or the class GDK's windows have,
//! nothing is replaced and a warning says so.

use std::ffi::{c_char, c_void, CStr};
use std::sync::OnceLock;

// Declared by hand rather than by taking `objc2`, as `fullscreenmenu.rs` does.
pub(super) type Id = *mut c_void;
pub(super) type Sel = *const c_void;
type Method = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    pub(super) fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn class_getInstanceMethod(class: Id, name: Sel) -> Method;
    fn method_getImplementation(method: Method) -> *const c_void;
    fn method_setImplementation(method: Method, imp: *const c_void) -> *const c_void;
    fn method_getNumberOfArguments(method: Method) -> u32;
    fn method_getTypeEncoding(method: Method) -> *const c_char;
    fn class_replaceMethod(
        class: Id,
        name: Sel,
        imp: *const c_void,
        types: *const c_char,
    ) -> *const c_void;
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

/// `-[NSMenu performKeyEquivalent:]`.
type PerformImp = extern "C-unwind" fn(Id, Sel, Id) -> bool;

/// The methods as they were, which run whenever the document has the keyboard.
struct Originals {
    validate: ValidateImp,
    select: SelectImp,
    perform: PerformImp,
}

static ORIGINALS: OnceLock<Originals> = OnceLock::new();

/// Whose window has the keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum KeyWindow {
    /// No window of this application is key, and no file panel is on screen.
    None,
    /// One of GDK's: a document window or a GTK dialog.
    Gtk,
    /// Anything else: a panel of AppKit's. Also a file panel that is on screen while no
    /// window is key.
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

/// The rule: what the item with this key equivalent does while `key_window` is key. The
/// items that quit are not its concern ([`command_of`]): a keymap may give them any key, or
/// none, and give Cmd+Q to a command of the document's.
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
        _ => Command::Nothing,
    }
}

/// Put the rule in place. Call once GTK is loaded; later calls do nothing.
pub(crate) fn install() {
    if ORIGINALS.get().is_some() {
        return;
    }
    // SAFETY: the names are NUL-terminated literals, and the runtime returns null for a
    // class or method it does not have. Each method takes one object besides self and
    // _cmd, checked here, and has the return type `ValidateImp`, `SelectImp` or
    // `PerformImp` declares (`gtkapplication-quartz-menu.c:302,319`; `NSMenu.h`).
    // `ORIGINALS` is set before any is replaced, so the replacements always find it.
    // `class_replaceMethod` gives GTK's menu class a method of its own where it only
    // inherits one, so no other menu's changes.
    let installed = unsafe {
        let item = objc_getClass(c"GNSMenuItem".as_ptr());
        let menu = objc_getClass(c"GNSMenu".as_ptr());
        let method = |class: Id, name: &CStr| -> Option<Method> {
            let method = class_getInstanceMethod(class, sel(name));
            (!method.is_null() && method_getNumberOfArguments(method) == 3).then_some(method)
        };
        if item.is_null() || menu.is_null() || gdk_window_class().is_null() {
            false
        } else if let (Some(validate), Some(select), Some(perform)) = (
            method(item, c"validateMenuItem:"),
            method(item, c"didSelectItem:"),
            method(menu, c"performKeyEquivalent:"),
        ) {
            let originals = Originals {
                validate: std::mem::transmute::<*const c_void, ValidateImp>(
                    method_getImplementation(validate),
                ),
                select: std::mem::transmute::<*const c_void, SelectImp>(method_getImplementation(
                    select,
                )),
                perform: std::mem::transmute::<*const c_void, PerformImp>(
                    method_getImplementation(perform),
                ),
            };
            if ORIGINALS.set(originals).is_ok() {
                method_setImplementation(validate, validate_item as ValidateImp as *const c_void);
                method_setImplementation(select, select_item as SelectImp as *const c_void);
                class_replaceMethod(
                    menu,
                    sel(c"performKeyEquivalent:"),
                    perform_key as PerformImp as *const c_void,
                    method_getTypeEncoding(perform),
                );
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
        // SAFETY: as in `validate_item`.
        Command::Field(action) => sealed((), || unsafe {
            send_to_field(action);
        }),
        Command::Nothing => {}
    }
}

/// `-[GNSMenu performKeyEquivalent:]`: an editing key pressed in a panel goes to the
/// panel's text field, whether or not an item of the menu has that key.
extern "C-unwind" fn perform_key(this: Id, cmd: Sel, event: Id) -> bool {
    // SAFETY: AppKit sends this on the main thread with a live key event.
    let taken = sealed(false, || unsafe {
        let key_window = key_window();
        key_window == KeyWindow::Native
            && match command_of_event(key_window, event) {
                Command::Field(action) => send_to_field(action),
                Command::App | Command::Nothing => false,
            }
    });
    taken
        || ORIGINALS
            .get()
            .is_some_and(|appkit| (appkit.perform)(this, cmd, event))
}

/// What the key in `event` does while `key_window` is key.
///
/// # Safety
/// `event` must be a live key event.
unsafe fn command_of_event(key_window: KeyWindow, event: Id) -> Command {
    // SAFETY: per the contract; `-[NSEvent characters]` (→ NSString*) and `-modifierFlags`
    // (→ NSUInteger). `characters` has Command applied, so it is the Latin letter on a
    // keyboard layout of another script too.
    unsafe {
        let id: extern "C" fn(Id, Sel) -> Id = typed();
        let flags: extern "C" fn(Id, Sel) -> usize = typed();
        command_for(
            key_window,
            &text(id(event, sel(c"characters"))).to_lowercase(),
            flags(event, sel(c"modifierFlags")),
        )
    }
}

/// Have the key window's text field do `action`; false if nothing there would.
///
/// # Safety
/// Main thread only.
unsafe fn send_to_field(action: &CStr) -> bool {
    // SAFETY: per the contract; the signature is that of
    // `-[NSApplication sendAction:to:from:]` (SEL, id, id → BOOL).
    unsafe {
        with_sender(action, |sender| {
            field_for(action, sender).is_some_and(|field| {
                let send: extern "C" fn(Id, Sel, Sel, Id, Id) -> bool = typed();
                send(
                    application(),
                    sel(c"sendAction:to:from:"),
                    sel(action),
                    field,
                    sender,
                )
            })
        })
    }
}

/// Run `f`, keeping a panic from crossing into AppKit; `fallback` stands in for its answer.
fn sealed<R>(fallback: R, f: impl FnOnce() -> R) -> R {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(fallback)
}

/// What `item` does now. An item that opens a submenu is GTK's throughout: disabling it
/// would take the editing keys inside it away as well. So is one that quits, which is the
/// application's and not the document's: quitting asks about unsaved changes.
///
/// # Safety
/// `item` must be a live `NSMenuItem`, on the main thread.
unsafe fn command_of(item: Id) -> Command {
    sealed(Command::App, || {
        // SAFETY: per the contract; the signatures are those of `-[NSMenuItem hasSubmenu]`
        // (→ BOOL), `-keyEquivalent` (→ NSString*) and `-keyEquivalentModifierMask`
        // (→ NSUInteger).
        unsafe {
            let key_window = key_window();
            let has_submenu: extern "C" fn(Id, Sel) -> bool = typed();
            if key_window != KeyWindow::Native
                || has_submenu(item, sel(c"hasSubmenu"))
                || quits(item)
            {
                return Command::App;
            }
            let id: extern "C" fn(Id, Sel) -> Id = typed();
            let mask: extern "C" fn(Id, Sel) -> usize = typed();
            command_for(
                key_window,
                &text(id(item, sel(c"keyEquivalent"))),
                mask(item, sel(c"keyEquivalentModifierMask")),
            )
        }
    })
}

/// Whether `item` is one of the two that quit: the last of the application's own menu,
/// which GTK makes, and the last of File.
///
/// By where it stands, because an `NSMenuItem` of GTK's does not say which action it has,
/// and its shortcut is the reader's to change.
///
/// # Safety
/// `item` must be a live `NSMenuItem`, on the main thread.
unsafe fn quits(item: Id) -> bool {
    // SAFETY: per the contract; `-[NSMenuItem menu]`, `-[NSMenuItem submenu]`,
    // `-[NSApplication mainMenu]` and `-[NSMenu itemArray]` (→ id), `-[NSArray lastObject]`
    // (→ id) and `-[NSArray count]` (→ NSUInteger), `-objectAtIndex:` within that count.
    unsafe {
        let id: extern "C" fn(Id, Sel) -> Id = typed();
        let count: extern "C" fn(Id, Sel) -> usize = typed();
        let at: extern "C" fn(Id, Sel, usize) -> Id = typed();
        let items = |menu: Id| id(menu, sel(c"itemArray"));
        let menu = id(item, sel(c"menu"));
        let bar = items(id(application(), sel(c"mainMenu")));
        !menu.is_null()
            && id(items(menu), sel(c"lastObject")) == item
            && (0..count(bar, sel(c"count")).min(2))
                .any(|i| id(at(bar, sel(c"objectAtIndex:"), i), sel(c"submenu")) == menu)
    }
}

/// The text of an `NSString`; empty for null.
///
/// # Safety
/// `string` must be null or a live `NSString`.
unsafe fn text(string: Id) -> String {
    // SAFETY: per the contract; `-[NSString UTF8String]` (→ const char*, valid until the
    // autorelease pool drains, which is after this call). Messaging null answers null.
    unsafe {
        let utf8: extern "C" fn(Id, Sel) -> *const c_char = typed();
        let chars = utf8(string, sel(c"UTF8String"));
        if chars.is_null() {
            String::new()
        } else {
            CStr::from_ptr(chars).to_string_lossy().into_owned()
        }
    }
}

/// Whose window has the keyboard now.
///
/// # Safety
/// Main thread only.
unsafe fn key_window() -> KeyWindow {
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    if let Some((_, panel)) = gtk_integration_tests::STAND_IN.with(std::cell::Cell::get) {
        // SAFETY: per the contract.
        return holder(unsafe { key_window_owner() }, || panel);
    }
    // SAFETY: per the contract.
    unsafe { holder(key_window_owner(), || file_panel_on_screen()) }
}

/// Whose the key window is, whatever panel is on screen.
///
/// # Safety
/// Main thread only.
pub(super) unsafe fn key_window_owner() -> KeyWindow {
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    if let Some((window, _)) = gtk_integration_tests::STAND_IN.with(std::cell::Cell::get) {
        // SAFETY: the test keeps it alive while it is set.
        return unsafe { owner_of(window) };
    }
    // SAFETY: `-[NSApplication keyWindow]` (→ id), on the process's singleton.
    unsafe {
        let id: extern "C" fn(Id, Sel) -> Id = typed();
        owner_of(id(application(), sel(c"keyWindow")))
    }
}

/// Test-only: have `window` taken for the key window, null for none, until given `None`.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn stand_in_key_window(window: Option<Id>) {
    gtk_integration_tests::STAND_IN.with(|s| s.set(window.map(|window| (window, false))));
}

/// Whose the keyboard is, given the key window's owner: with no key window, a file panel
/// on screen counts as having it, since that is where the reader sees the focus.
fn holder(owner: KeyWindow, file_panel_on_screen: impl FnOnce() -> bool) -> KeyWindow {
    if owner == KeyWindow::None && file_panel_on_screen() {
        KeyWindow::Native
    } else {
        owner
    }
}

/// Whether a save, open or folder panel of this application is on screen.
///
/// # Safety
/// Main thread only.
unsafe fn file_panel_on_screen() -> bool {
    // SAFETY: `-[NSApplication windows]` (→ NSArray*), `-[NSArray count]` (→ NSUInteger),
    // `-objectAtIndex:` (NSUInteger → id) within that count, and `-[NSWindow isVisible]`
    // (→ BOOL). `NSOpenPanel` is a kind of `NSSavePanel`.
    unsafe {
        let id: extern "C" fn(Id, Sel) -> Id = typed();
        let count: extern "C" fn(Id, Sel) -> usize = typed();
        let at: extern "C" fn(Id, Sel, usize) -> Id = typed();
        let visible: extern "C" fn(Id, Sel) -> bool = typed();
        let panel = objc_getClass(c"NSSavePanel".as_ptr());
        let windows = id(application(), sel(c"windows"));
        (0..count(windows, sel(c"count"))).any(|i| {
            let window = at(windows, sel(c"objectAtIndex:"), i);
            is_kind_of(window, panel) && visible(window, sel(c"isVisible"))
        })
    }
}

/// # Safety
/// `window` must be null or a live object.
pub(super) unsafe fn owner_of(window: Id) -> KeyWindow {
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
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    if let Some(field) = gtk_integration_tests::stand_in_field() {
        return Some(field);
    }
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
pub(super) unsafe fn typed<F: Copy>() -> F {
    // SAFETY: per the contract; function pointers are all one size.
    unsafe { std::mem::transmute_copy(&(objc_msgSend as *const ())) }
}

pub(super) fn sel(name: &CStr) -> Sel {
    // SAFETY: a live NUL-terminated string; selectors are interned for the process.
    unsafe { sel_registerName(name.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shortcuts of the application's of every shape: letters, a shifted letter that
    /// differs from an editing key only by ⇧ or ⌥, a function key, and an item with none.
    const APP_SHORTCUTS: [(&str, usize); 10] = [
        ("s", COMMAND),
        ("w", COMMAND),
        ("n", COMMAND),
        ("q", COMMAND),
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
    }

    /// **The GTK this is built with still has what the rule is put into**: its methods, with
    /// the signatures assumed, and GDK's window and view classes. Opens nothing: it asks
    /// the Objective-C runtime, and needs neither GTK nor AppKit started. Mutation: a
    /// misspelt method or class name fails it.
    #[test]
    fn the_rule_takes_the_place_of_the_menus_own_methods() {
        install();
        assert!(ORIGINALS.get().is_some(), "the rule was not put in place");
        for (class, name, ours, returns) in [
            (
                c"GNSMenuItem",
                c"validateMenuItem:",
                validate_item as ValidateImp as *const c_void,
                // BOOL: `bool` on arm64, `signed char` on x86_64.
                &["B", "c"][..],
            ),
            (
                c"GNSMenuItem",
                c"didSelectItem:",
                select_item as SelectImp as *const c_void,
                &["v"][..],
            ),
            (
                c"GNSMenu",
                c"performKeyEquivalent:",
                perform_key as PerformImp as *const c_void,
                &["B", "c"][..],
            ),
        ] {
            // SAFETY: `install` found the classes and methods; the encoding is a live
            // NUL-terminated string the runtime owns.
            let (now, encoding) = unsafe {
                let method = class_getInstanceMethod(objc_getClass(class.as_ptr()), sel(name));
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
        // The rest of the process's menus keep AppKit's.
        // SAFETY: NUL-terminated literals; AppKit is linked, so the class is there.
        let others = unsafe {
            method_getImplementation(class_getInstanceMethod(
                objc_getClass(c"NSMenu".as_ptr()),
                sel(c"performKeyEquivalent:"),
            ))
        };
        assert_ne!(others, perform_key as PerformImp as *const c_void);
        // SAFETY: a NUL-terminated literal.
        let view = unsafe { objc_getClass(c"GdkMacosBaseView".as_ptr()) };
        assert!(!view.is_null(), "GDK's view class has another name");
    }

    /// **A file panel on screen has the keyboard when no window does**, which is how a panel
    /// is left when a sheet of its own is dismissed; a document window that is key keeps it,
    /// panel or not. Mutation: answering `owner` for the first case fails it.
    #[test]
    fn a_file_panel_has_the_keyboard_when_no_window_is_key() {
        for (owner, panel, expected) in [
            (KeyWindow::None, true, KeyWindow::Native),
            (KeyWindow::None, false, KeyWindow::None),
            (KeyWindow::Gtk, true, KeyWindow::Gtk),
            (KeyWindow::Native, false, KeyWindow::Native),
        ] {
            assert_eq!(holder(owner, || panel), expected, "{owner:?} {panel}");
        }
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
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    thread_local! {
        /// Every action the panel's text field was sent, in order.
        pub(super) static SENT: RefCell<Vec<std::ffi::CString>> =
            const { RefCell::new(Vec::new()) };
        /// Stands in for the key window and for whether a file panel is on screen, so the
        /// test neither shows a panel nor needs the keyboard focus.
        pub(super) static STAND_IN: Cell<Option<(Id, bool)>> = const { Cell::new(None) };
        /// Stands in for the panel's text field: a panel never shown has none to find.
        static FIELD: Cell<Option<Id>> = const { Cell::new(None) };
    }

    #[link(name = "objc")]
    extern "C" {
        fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
        fn objc_registerClassPair(class: Id);
        fn class_addMethod(class: Id, name: Sel, imp: *const c_void, types: *const c_char) -> bool;
        fn sel_getName(name: Sel) -> *const c_char;
    }

    pub(super) fn stand_in_field() -> Option<Id> {
        FIELD.with(Cell::get)
    }

    /// The field's method for each editing action: what arrives is what is recorded.
    extern "C" fn take(_this: Id, cmd: Sel, _sender: Id) {
        // SAFETY: the runtime's name of a registered selector is a C string that stays.
        let action = unsafe { CStr::from_ptr(sel_getName(cmd)) };
        SENT.with(|sent| sent.borrow_mut().push(action.to_owned()));
    }

    /// A new object that takes the editing actions, as a text field does.
    fn new_field() -> Id {
        const NAME: &CStr = c"ScribTestField";
        // SAFETY: main thread (`gtktest`). The class is registered once; `v@:@` is the
        // encoding of `-(void)action:(id)sender`, `take`'s signature; `+alloc`/`-init`.
        unsafe {
            let mut class = objc_getClass(NAME.as_ptr());
            if class.is_null() {
                let base = objc_getClass(c"NSObject".as_ptr());
                class = objc_allocateClassPair(base, NAME.as_ptr(), 0);
                for action in [
                    c"undo:",
                    c"redo:",
                    c"cut:",
                    c"copy:",
                    c"paste:",
                    c"selectAll:",
                ] {
                    let imp = take as extern "C" fn(Id, Sel, Id) as *const c_void;
                    assert!(class_addMethod(class, sel(action), imp, c"v@:@".as_ptr()));
                }
                objc_registerClassPair(class);
            }
            let id: extern "C" fn(Id, Sel) -> Id = typed();
            id(id(class, sel(c"alloc")), sel(c"init"))
        }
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
    /// they fail if the key never reaches the menu at all. The same holds with no window key
    /// and a file panel on screen. The panel's text field is sent each editing key, ⌘X
    /// and ⌘V included, which no menu item has. Mutation: without the call to `install`
    /// in `menubar::track_active_window`, the panel's half fails; without `perform_key`'s
    /// answer for a `Field`, the field is not sent ⌘X or ⌘V; without the `sendAction:to:from:`
    /// in `send_to_field`, it is sent nothing.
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

        let field = new_field();
        FIELD.with(|f| f.set(Some(field)));

        // A null stand-in is "no key window", whatever this process's real one is.
        let nothing = std::ptr::null_mut();
        STAND_IN.with(|s| s.set(Some((nothing, false))));
        let before = press_both();
        SENT.with(|sent| sent.borrow_mut().clear());
        STAND_IN.with(|s| s.set(Some((panel, true))));
        let during = press_both();
        press(c"x");
        press(c"v");
        let mut sent = SENT.with(|sent| sent.borrow_mut().split_off(0));
        sent.dedup();
        STAND_IN.with(|s| s.set(Some((nothing, true))));
        let sheet_dismissed = press_both();
        STAND_IN.with(|s| s.set(Some((nothing, false))));
        let after = press_both();

        STAND_IN.with(|s| s.set(None));
        FIELD.with(|f| f.set(None));
        id(field, sel(c"release"));
        id(panel, sel(c"release"));
        window.destroy();
        if let Some(previous) = previous {
            previous.set_default();
        }
        assert_eq!(
            (before, during, sheet_dismissed, after),
            (2, 0, 0, 2),
            "undo and save must run before and after a native panel has the keyboard, not \
             while it is key nor while it is on screen and no window is"
        );
        assert_eq!(sent, [c"undo:", c"cut:", c"paste:"].map(CStr::to_owned));
    }

    /// **Quit works while a panel has the keyboard whatever its shortcut, and no other
    /// command does with ⌘Q** (TDD 9.49): from the keyboard, and both items that quit from
    /// the menu, with a shortcut or none. Through the real menu bar, so it fails if either
    /// item is no longer where [`quits`] looks. Mutation: telling Quit by ⌘Q, as this module
    /// once did, fails every round but the first.
    #[gtktest::test]
    fn quit_works_in_a_native_panel_whatever_its_shortcut() {
        let previous = gtk::gio::Application::default();
        let app = crate::window::testkit::test_app_suffixed("nativequit");
        crate::platform::mac::menubar::track_active_window(&app);
        app.set_default();
        let window = gtk::ApplicationWindow::new(&app);
        let counter = |name: &str, on: &dyn Fn(&gtk::gio::SimpleAction)| {
            let runs = Rc::new(Cell::new(0));
            let action = gtk::gio::SimpleAction::new(name, None);
            let counted = runs.clone();
            action.connect_activate(move |_, _| counted.set(counted.get() + 1));
            on(&action);
            runs
        };
        let quits = counter("quit", &|action| app.add_action(action));
        let saves = counter("save", &|action| window.add_action(action));

        // SAFETY: main thread; `+alloc`/`-init`, and the signatures `super::quits` names.
        // The panel is never put on screen.
        let id: extern "C" fn(Id, Sel) -> Id = unsafe { typed() };
        let at: extern "C" fn(Id, Sel, usize) -> Id = unsafe { typed() };
        let panel = unsafe {
            id(
                id(objc_getClass(c"NSPanel".as_ptr()), sel(c"alloc")),
                sel(c"init"),
            )
        };
        let bar = id(
            id(unsafe { application() }, sel(c"mainMenu")),
            sel(c"itemArray"),
        );
        let choose_last_of = |menu: usize| {
            let items = id(
                id(at(bar, sel(c"objectAtIndex:"), menu), sel(c"submenu")),
                sel(c"itemArray"),
            );
            let item = id(items, sel(c"lastObject"));
            let nothing = std::ptr::null_mut();
            // As AppKit does: ask whether it may run, then run it.
            if validate_item(item, sel(c"validateMenuItem:"), item) {
                select_item(item, sel(c"didSelectItem:"), nothing);
            }
        };

        STAND_IN.with(|s| s.set(Some((panel, true))));
        let mut rounds = Vec::new();
        for (quit, save) in [
            (&["<Meta>q"][..], &["<Meta>s"][..]),
            (&["<Meta>e"], &["<Meta>q"]),
            (&[], &["<Meta>q"]),
        ] {
            app.set_accels_for_action("app.quit", quit);
            app.set_accels_for_action("win.save", save);
            quits.set(0);
            for key in [c"q", c"e", c"s"] {
                press(key);
            }
            let by_key = quits.replace(0);
            choose_last_of(0);
            let from_the_application_menu = quits.replace(0);
            choose_last_of(1);
            rounds.push((by_key, from_the_application_menu, quits.get(), saves.get()));
        }

        STAND_IN.with(|s| s.set(None));
        id(panel, sel(c"release"));
        window.destroy();
        if let Some(previous) = previous {
            previous.set_default();
        }
        assert_eq!(rounds, [(1, 1, 1, 0), (1, 1, 1, 0), (0, 1, 1, 0)]);
    }
}

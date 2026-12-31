//! Opening this copy's windows behind the one in front.
//!
//! An update opens every session again, and only the one it was chosen in belongs in front
//! (TDD 32.34). The session manager says so of the others with the show command it starts
//! them with, `SW_SHOWNOACTIVATE` (`support::detached::start_for_the_user`), which nothing
//! they start inherits. GTK does not look at it: MEASURED (4.24.1), such a copy's window came
//! to the front all the same, over the one the reader had clicked in and up to 25 s later.
//!
//! So until its windows are open, a hook on the main thread refuses each activation, puts
//! the window below the one in front, and gives the front back. All three are needed
//! (MEASURED): a refused window still opens on top, and Windows has taken the front from
//! the other program by then, so that no window at all would have the keyboard. The other
//! window is without it for about 40 ms.

use std::cell::Cell;
use std::ffi::c_void;

use gtk::glib;

const WH_CBT: i32 = 5;
const HCBT_CREATEWND: i32 = 3;
const HCBT_ACTIVATE: i32 = 5;
const STARTF_USESHOWWINDOW: u32 = 1;
const GWL_EXSTYLE: i32 = -20;
const WS_EX_TOPMOST: i32 = 8;
/// `SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE`.
const ORDER_ONLY: u32 = 0x13;

/// `STARTUPINFOW`.
#[repr(C)]
#[derive(Default)]
struct StartupInfo {
    size: u32,
    texts: [usize; 3],
    geometry: [u32; 7],
    flags: u32,
    show: u16,
    reserved_size: u16,
    reserved_and_handles: [usize; 4],
}

type Hook = unsafe extern "system" fn(i32, usize, isize) -> isize;

#[link(name = "kernel32")]
extern "system" {
    fn GetStartupInfoW(info: *mut StartupInfo);
    fn GetCurrentThreadId() -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn SetWindowsHookExW(kind: i32, hook: Hook, module: *mut c_void, thread: u32) -> *mut c_void;
    fn UnhookWindowsHookEx(hook: *mut c_void) -> i32;
    fn CallNextHookEx(hook: *mut c_void, code: i32, wparam: usize, lparam: isize) -> isize;
    fn GetForegroundWindow() -> *mut c_void;
    fn SetForegroundWindow(window: *mut c_void) -> i32;
    fn GetWindowLongW(window: *mut c_void, index: i32) -> i32;
    fn SetWindowPos(
        window: *mut c_void,
        after: *mut c_void,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
}

thread_local! {
    static HOOK: Cell<*mut c_void> = const { Cell::new(std::ptr::null_mut()) };
    /// The window that was in front when this copy last made one of its own. There is none
    /// any more by the time an activation is refused.
    static FRONT: Cell<*mut c_void> = const { Cell::new(std::ptr::null_mut()) };
}

/// Whether this process was started to stay behind.
fn is_told() -> bool {
    let mut info = StartupInfo::default();
    // SAFETY: fills the structure, which has the layout Windows defines.
    unsafe { GetStartupInfoW(&mut info) };
    info.flags & STARTF_USESHOWWINDOW != 0 && info.show == support::detached::SW_SHOWNOACTIVATE
}

/// Before the first window. Does nothing unless this copy was started to stay behind.
pub(crate) fn stay_if_told() {
    if is_told() {
        stay();
    }
}

fn stay() {
    // SAFETY: a hook on this thread alone, by a function that is there for good.
    let hook =
        unsafe { SetWindowsHookExW(WH_CBT, refuse, std::ptr::null_mut(), GetCurrentThreadId()) };
    if hook.is_null() {
        let error = std::io::Error::last_os_error();
        log::warn!("this copy's windows may open in front of another's: {error}");
    }
    HOOK.set(hook);
}

/// Windows calls this before it makes or activates a window of this thread.
unsafe extern "system" fn refuse(code: i32, wparam: usize, lparam: isize) -> isize {
    match code {
        HCBT_CREATEWND => {
            // SAFETY: takes nothing.
            let front = unsafe { GetForegroundWindow() };
            if !front.is_null() {
                FRONT.set(front);
            }
        }
        HCBT_ACTIVATE => {
            put_below(wparam as *mut c_void, FRONT.get());
            // Only once GTK's own call has returned, which would take it again.
            glib::idle_add_local_full(glib::Priority::HIGH, || {
                // SAFETY: Windows checks the handle, and refuses a window that has gone.
                unsafe { SetForegroundWindow(FRONT.get()) };
                glib::ControlFlow::Break
            });
            return 1;
        }
        _ => {}
    }
    // SAFETY: passes on what Windows handed to this hook.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Not below one that is always on top, which would make `window` one too.
fn put_below(window: *mut c_void, front: *mut c_void) {
    if front.is_null() {
        return;
    }
    // SAFETY: Windows checks both handles, and nothing is read through them.
    unsafe {
        if GetWindowLongW(front, GWL_EXSTYLE) & WS_EX_TOPMOST == 0 {
            SetWindowPos(window, front, 0, 0, 0, 0, ORDER_ONLY);
        }
    }
}

/// The windows this copy starts with are there: from now on they come to the front like any
/// other.
pub(crate) fn windows_are_open() {
    // After what showing them has left to do.
    glib::idle_add_local_full(glib::Priority::LOW, || {
        end();
        glib::ControlFlow::Break
    });
}

/// A window of this copy is wanted in front now.
pub(super) fn end() {
    let hook = HOOK.replace(std::ptr::null_mut());
    if !hook.is_null() {
        // SAFETY: from `SetWindowsHookExW`, and removed once.
        unsafe { UnhookWindowsHookEx(hook) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_the_one_windows_defines() {
        assert_eq!(std::mem::size_of::<StartupInfo>(), 104);
        assert_eq!(std::mem::offset_of!(StartupInfo, flags), 60);
        assert_eq!(std::mem::offset_of!(StartupInfo, show), 64);
    }

    /// TDD 32.34. A window of this thread's own, since a hook hears of no other's. Mutations:
    /// the hook passes the activation on; it refuses every one for good.
    #[test]
    fn a_window_shown_meanwhile_is_not_made_active_and_one_shown_later_is() {
        const WS_POPUP: u32 = 0x8000_0000;
        const SW_SHOW: i32 = 5;
        const SW_HIDE: i32 = 0;
        #[link(name = "user32")]
        extern "system" {
            fn CreateWindowExW(
                extended: u32,
                class: *const u16,
                name: *const u16,
                style: u32,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                parent: *mut c_void,
                menu: *mut c_void,
                module: *mut c_void,
                data: *mut c_void,
            ) -> *mut c_void;
            fn DestroyWindow(window: *mut c_void) -> i32;
            fn ShowWindow(window: *mut c_void, how: i32) -> i32;
            fn GetActiveWindow() -> *mut c_void;
        }
        let class = support::platform::win32::wide("STATIC");
        let none = std::ptr::null_mut();
        // The hook hands the front back from an idle of the default context, whatever this
        // thread's own is. One left there would panic in the next test that iterates it.
        let context = glib::MainContext::default();
        let held = loop {
            match context.acquire() {
                Ok(held) => break held,
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
        };
        let shown = {
            stay();
            // SAFETY: a class Windows has, its name ends in a NUL, and the window is used
            // and destroyed by the thread that made it.
            unsafe {
                let window = CreateWindowExW(
                    0,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    none,
                    none,
                    none,
                    none,
                );
                assert!(!window.is_null());
                ShowWindow(window, SW_SHOW);
                let meanwhile = GetActiveWindow() == window;
                ShowWindow(window, SW_HIDE);
                end();
                ShowWindow(window, SW_SHOW);
                let later = GetActiveWindow() == window;
                DestroyWindow(window);
                (meanwhile, later)
            }
        };
        while context.iteration(false) {}
        drop(held);
        assert_eq!(shown, (false, true));
    }

    /// Mutations: the hook left on the thread; put there without being told.
    #[test]
    fn the_hook_is_there_only_between_its_start_and_its_end() {
        assert!(HOOK.get().is_null());
        stay_if_told();
        assert!(HOOK.get().is_null(), "a test program is not told to");
        stay();
        assert!(!HOOK.get().is_null());
        end();
        assert!(HOOK.get().is_null());
    }
}

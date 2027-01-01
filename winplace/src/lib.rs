//! `winplace` — where a GTK4 window sits on the desktop, captured and put back.
//!
//! A [`Place`] is everything about where and how a window sits: its size, maximized and
//! full screen on every platform, and on X11 its virtual desktop, KDE activities,
//! monitor and position on that monitor, and the shaded / kept above / kept below /
//! no-titlebar-and-frame states. [`capture`] reads one off a live window; [`present`]
//! shows a window in one, placed from its first frame rather than moved after it
//! appears.
//!
//! GTK 4 has no API for any of the X11 parts, and GTK 4.6 deletes or overwrites some of
//! them on the first map, so [`present`] owns the order of the writes around
//! `gtk_window_present` — that order is the whole mechanism (`x11.rs`'s header).
//! Wayland, macOS and Windows get size, maximized and full screen only; the X11-only
//! fields of a place are ignored there without error.
//!
//! **Degrading.** Each part is applied on its own and a part that no longer exists falls
//! back to where a new window would go without affecting the rest: an unknown virtual
//! desktop is ignored by the window manager; activities that no longer exist are
//! dropped, and if none remain the window opens on the current activity; a monitor that
//! is gone means no position is written and the size is fitted to the largest monitor
//! still listed; a monitor that is smaller pulls the window back
//! until its title bar is reachable.
//!
//! **One unit per platform.** This file is the platform-neutral router: it holds the
//! parts every platform shares (the saved monitor's lookup, the restored size, and
//! `request_state`, the way most units put a window in its state) and hands
//! the rest to the unit for the platform it was built for, imported as `platform`:
//! `x11.rs` (Linux and the BSDs; X11, and Wayland with its X11 parts skipped),
//! `macos.rs` and `win32.rs`. Each unit provides the same functions, so nothing here
//! branches on the platform:
//!
//! - `capture(window, &mut Place)` corrects or completes a place read through GTK;
//! - `watch(window)` follows a window for `capture`'s sake, where the platform needs it;
//! - `present(window, place, monitor)` puts a sized window in its states and shows it;
//! - with `test-support`, `resize_behind_gtk`, `present_to_a_silent_manager`,
//!   `restore_natively`, `remembered_frame_is_current` and `full_screen_entries` for [`testing`].
//!
//! A fault one platform has is fixed in that platform's unit, never here.
//!
//! Knows nothing about the application that uses it.

mod geom;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
mod win32;
#[cfg(windows)]
use win32 as platform;
#[cfg(all(unix, not(target_os = "macos")))]
mod x11;
#[cfg(all(unix, not(target_os = "macos")))]
use x11 as platform;
#[cfg(any(test, all(unix, not(target_os = "macos"))))] // X11 only; tested everywhere.
mod x11decode;

use gtk::gdk;
use gtk::prelude::*;

/// Where and how a window sits on the desktop. Every field is optional in the sense
/// that its default means "not recorded": a place read from an older file, or one
/// captured off X11, simply lacks the parts it has no value for.
///
/// Serialises flat, scalars and one array only, so it can be a TOML sub-table.
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq, Clone, Debug, Default)]
#[serde(default)]
pub struct Place {
    /// The window's default size (`gtk_window_get_default_size`) in logical pixels: the
    /// size it returns to when it leaves maximized or full screen. `0` means unknown.
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub fullscreen: bool,
    /// The monitor's connector name (`gdk_monitor_get_connector`). Used for full screen
    /// on every platform and for the position on X11.
    pub monitor: Option<String>,
    /// X11: the frame's top-left, relative to `monitor`'s origin, in logical pixels.
    pub x: Option<i32>,
    pub y: Option<i32>,
    /// X11: the one virtual desktop the window is on (0-based). X11 cannot put a window
    /// on several desktops but not all; `all_desktops` covers the other case.
    pub desktop: Option<u32>,
    pub all_desktops: bool,
    /// X11/KDE: the activity UUIDs the window is on. Empty means not recorded; the nil
    /// UUID means every activity.
    pub activities: Vec<String>,
    pub shaded: bool,
    pub above: bool,
    pub below: bool,
    /// Shown without titlebar and frame (KWin's "No Titlebar and Frame").
    pub no_border: bool,
}

/// Read `window`'s place. The window must be realized for the X11 parts and the
/// monitor to be read; an unrealized window yields its size and states only.
pub fn capture(window: &impl IsA<gtk::Window>) -> Place {
    let window = window.upcast_ref::<gtk::Window>();
    let (dw, dh) = window.default_size();
    let mut place = Place {
        width: if dw > 0 { dw } else { window.width() },
        height: if dh > 0 { dh } else { window.height() },
        maximized: as_reported(window.is_maximized()),
        fullscreen: window.is_fullscreen(),
        monitor: window
            .surface()
            .and_then(|s| s.display().monitor_at_surface(&s))
            .and_then(|m| m.connector())
            .map(|c| c.to_string()),
        ..Place::default()
    };
    platform::capture(window, &mut place);
    place
}

/// Follow `window` for the rest of its life so [`capture`] can read its states where the
/// platform misreports them. Call once per window, restored or not — any window can be
/// maximized before it is captured. Does nothing where the platform reads every state
/// correctly.
pub fn watch(window: &impl IsA<gtk::Window>) {
    platform::watch(window.upcast_ref());
}

/// Show `window` in `place`, in place of `gtk_window_present`.
///
/// Size and the maximized and full screen states are set before the first map on every
/// platform. On X11 the window is realized first so the remaining parts can be written
/// onto its X window where they survive until the window manager reads them.
pub fn present(window: &impl IsA<gtk::Window>, place: &Place) {
    let window = window.upcast_ref::<gtk::Window>();
    let display = WidgetExt::display(window);
    let listed = monitors(&display);
    let monitor = place.monitor.as_deref().and_then(|name| {
        listed
            .iter()
            .find(|m| m.connector().as_deref() == Some(name))
            .cloned()
    });
    // The one place a restored window's size is decided; the application's builder
    // sizes only windows with no place.
    if place.width > 0 && place.height > 0 {
        let listed: Vec<geom::Rect> = listed.iter().map(rect_of).collect();
        let (w, h) = geom::fit_size(
            (place.width, place.height),
            monitor.as_ref().map(rect_of),
            &listed,
        );
        window.set_default_size(w, h);
    }
    platform::present(window, place, monitor.as_ref());
}

/// Run `then` once every window presented in full screen so far is there, at once if none is
/// on its way. Each takes the screen as its transition ends, whatever was presented since.
#[cfg(target_os = "macos")]
pub fn after_full_screen(then: impl FnOnce() + 'static) {
    platform::after_full_screen(Box::new(then));
}

/// Ask GTK for `place`'s full screen (on `monitor`, if it is still attached), else for
/// its maximized state: how a platform unit puts a window in its state before it is
/// presented, unless the platform needs another way.
fn request_state(window: &gtk::Window, place: &Place, monitor: Option<&gdk::Monitor>) {
    if place.fullscreen {
        match monitor {
            Some(m) => window.fullscreen_on_monitor(m),
            None => window.fullscreen(),
        }
    } else if place.maximized {
        window.maximize();
    }
}

/// What the platform says about a window being maximized, as [`capture`] takes it:
/// `said`, unless a test is having the platform misreport it as not maximized
/// (`testing::capture_misread_as_not_maximized`).
pub(crate) fn as_reported(said: bool) -> bool {
    #[cfg(feature = "test-support")]
    if testing::MISREPORT.get() {
        return false;
    }
    said
}

/// Hooks for an application's own tests. Not part of the placing API.
#[cfg(feature = "test-support")]
pub mod testing {
    use gtk::prelude::*;
    use std::cell::Cell;

    thread_local! {
        /// Set only inside [`capture_misread_as_not_maximized`].
        pub(crate) static MISREPORT: Cell<bool> = const { Cell::new(false) };
    }

    /// [`capture`](crate::capture) `window` as though the platform reported it not
    /// maximized: GTK's bit reads false and, on macOS, so does AppKit's `isZoomed` — what
    /// AppKit answers for a zoomed window while another window's full-screen Space is
    /// current. Whatever the result still says maximized, capture's own correction
    /// recovered. Lets a test drive that misreport rather than wait for AppKit's.
    pub fn capture_misread_as_not_maximized(window: &impl IsA<gtk::Window>) -> crate::Place {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                MISREPORT.set(false);
            }
        }
        MISREPORT.set(true);
        let _reset = Reset;
        crate::capture(window)
    }

    /// How many enter-full-screen transitions the platform has announced finished in
    /// this process (macOS: `NSWindowDidEnterFullScreenNotification`, counted once a
    /// window has been presented full screen). `None` where none is observed: everywhere
    /// but macOS. An event to wait on where `is_fullscreen` turns true too early.
    pub fn full_screen_entries() -> Option<u64> {
        crate::platform::full_screen_entries()
    }

    /// Whether the frame remembered for `window` the last time the platform called it
    /// zoomed is the frame it has now. `None` where no frame is remembered: everywhere
    /// but macOS, where the platform reads maximized correctly.
    pub fn remembered_frame_is_current(window: &impl IsA<gtk::Window>) -> Option<bool> {
        crate::platform::remembered_frame_is_current(window.upcast_ref())
    }

    /// Resize `window` behind GTK's back the way a window manager does when it
    /// maximizes or full-screens it, for a test display that runs no window manager.
    /// Returns `false` where this cannot be done (anything but X11), where the real
    /// window manager already does it.
    pub fn resize_behind_gtk(window: &impl IsA<gtk::Window>, width: i32, height: i32) -> bool {
        crate::platform::resize_behind_gtk(window.upcast_ref(), width, height)
    }

    /// Show `window` in `place` under a stand-in window manager that answers no request,
    /// and return where its window then is, in device pixels. `None` where that cannot be
    /// arranged: anything but X11, or a display that has a window manager.
    pub fn present_to_a_silent_manager(
        window: &impl IsA<gtk::Window>,
        place: &crate::Place,
    ) -> Option<(i32, i32)> {
        crate::platform::present_to_a_silent_manager(window.upcast_ref(), place)
    }

    /// Take a maximized `window` out of maximized the way its frame's restore button
    /// does. Returns `false` where the OS draws no such button for it: anything but
    /// Windows, and a client-decorated window there.
    pub fn restore_natively(window: &impl IsA<gtk::Window>) -> bool {
        crate::platform::restore_natively(window.upcast_ref())
    }
}

/// Every monitor `display` lists.
fn monitors(display: &gdk::Display) -> Vec<gdk::Monitor> {
    let list = display.monitors();
    (0..list.n_items())
        .filter_map(|i| list.item(i).and_then(|o| o.downcast::<gdk::Monitor>().ok()))
        .collect()
}

/// `monitor`'s geometry, in GDK logical pixels.
fn rect_of(monitor: &gdk::Monitor) -> geom::Rect {
    let g = monitor.geometry();
    geom::Rect {
        x: g.x(),
        y: g.y(),
        width: g.width(),
        height: g.height(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place written by this crate reads back identically, and an empty table reads as
    /// "nothing recorded" rather than failing.
    #[test]
    fn a_place_round_trips_through_toml_and_an_empty_one_is_the_default() {
        let place = Place {
            width: 1111,
            height: 777,
            maximized: true,
            monitor: Some("HDMI-0".into()),
            x: Some(-20),
            y: Some(40),
            desktop: Some(2),
            activities: vec!["a".into(), "b".into()],
            above: true,
            no_border: true,
            ..Place::default()
        };
        let text = toml::to_string(&place).expect("serialises");
        assert_eq!(toml::from_str::<Place>(&text).expect("parses"), place);
        assert_eq!(
            toml::from_str::<Place>("").expect("parses"),
            Place::default()
        );
    }
}

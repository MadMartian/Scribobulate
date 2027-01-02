//! macOS: the platform unit `lib.rs` routes to. GDK reads and sets size, maximized and
//! full screen here; two of them need help, each in a part of its own:
//!
//! - `zoom`: whether a window is still zoomed (maximized) while another window's
//!   full-screen Space is current, which GDK answers wrongly;
//! - `fullscreen`: windows restored in full screen, put there one at a time, because
//!   AppKit runs one full-screen transition at a time.
//!
//! `ffi` holds the Objective-C runtime and GDK-macOS entry points both parts use.

mod ffi;
mod fullscreen;
mod zoom;

use crate::Place;
use gtk::gdk;
use gtk::prelude::*;

/// While another window's full-screen Space is current, GDK reads a zoomed window as not
/// maximized (`zoom`). Not for a full-screen window: AppKit calls that one zoomed in its
/// own Space.
pub(crate) fn capture(window: &gtk::Window, place: &mut Place) {
    if !place.fullscreen && !place.maximized {
        place.maximized = zoom::still_zoomed(window);
        if place.maximized {
            log::debug!(
                "macOS: GDK read a zoomed window as not maximized; captured maximized by its \
                 unmoved frame"
            );
        }
    }
}

/// Keep `window`'s zoomed frame remembered for `capture` (`zoom`).
pub(crate) fn watch(window: &gtk::Window) {
    zoom::watch(window);
}

/// Put a sized `window` in `place`'s states and show it. A full-screen place waits its
/// turn behind any window whose transition is still running (`fullscreen`).
pub(crate) fn present(window: &gtk::Window, place: &Place, monitor: Option<&gdk::Monitor>) {
    if place.fullscreen {
        fullscreen::in_turn(window, monitor.cloned());
    } else {
        crate::request_state(window, place, monitor);
    }
    window.present();
}

/// Run `then` once every full-screen transition asked for has ended (`fullscreen`).
pub(crate) fn after_full_screen(then: Box<dyn FnOnce()>) {
    fullscreen::after_all(then);
}

/// No window manager to stand in for here.
#[cfg(feature = "test-support")]
pub(crate) fn resize_behind_gtk(_window: &gtk::Window, _width: i32, _height: i32) -> bool {
    false
}

/// Nor here.
#[cfg(feature = "test-support")]
pub(crate) fn present_to_a_silent_manager(
    _window: &gtk::Window,
    _place: &crate::Place,
) -> Option<(i32, i32)> {
    None
}

/// How many enter-full-screen transitions AppKit has finished (`fullscreen`).
#[cfg(feature = "test-support")]
pub(crate) fn full_screen_entries() -> Option<u64> {
    Some(fullscreen::entered())
}

/// Whether `window`'s remembered zoomed frame is its frame now (`zoom`).
#[cfg(feature = "test-support")]
pub(crate) fn remembered_frame_is_current(window: &gtk::Window) -> Option<bool> {
    Some(zoom::remembered_frame_is_current(window))
}

/// AppKit's zoom button is not a restore a test can press.
#[cfg(feature = "test-support")]
pub(crate) fn restore_natively(_window: &gtk::Window) -> bool {
    false
}

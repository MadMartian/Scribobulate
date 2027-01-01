//! What both of the application's programs need of GTK: the editor, and the session
//! manager's window. What only one of them needs stays with it.
//!
//! | Module | Holds |
//! |---|---|
//! | [`a11y`] | the accessible name and the tooltip of a control, set together |
//! | [`focusrelease`] | giving up a window's keyboard focus before what holds it is torn down |
//! | [`front`] | X11: a window the reader asked for, brought to them wherever it is |
//! | [`grouping`] | Linux: which session's windows the taskbar puts a window with |
//! | `workaround` | Linux and macOS: GTK 4.6's crash on a large `~/.XCompose` |
//! | `colorscheme` | Windows and macOS: telling GTK the desktop is light or dark |
//! | `platform` | Windows and macOS: following that setting, coming to the front, and macOS's Dock and menu bar |
//!
//! [`prepare`] comes before GTK starts, in both.

pub mod a11y;
#[cfg(any(windows, target_os = "macos"))]
pub mod colorscheme;
pub mod focusrelease;
pub mod front;
pub mod grouping;
#[cfg(any(windows, target_os = "macos"))]
pub mod platform;
#[cfg(unix)]
pub mod workaround;

/// Draw without the graphics card: GTK's Cairo renderer, so no GL context and no graphics
/// memory (POLICY § Architecture rules). Before GTK starts, and while there is one thread:
/// it is a variable of the environment.
pub fn draw_on_the_cpu() {
    std::env::set_var("GSK_RENDERER", "cairo");
}

/// Windows: take the system's window frame, for every window this process makes. Before GTK
/// starts, as [`draw_on_the_cpu`]. The reasons are the editor's
/// (`platform::win32::frame::take_native_frame`).
#[cfg(windows)]
pub fn take_the_native_frame() {
    std::env::set_var("GTK_CSD", "0");
}

/// All of a program's setup before GTK starts, for one that has nothing of its own to do in
/// between. The editor takes the steps one by one.
pub fn prepare() {
    draw_on_the_cpu();
    #[cfg(windows)]
    take_the_native_frame();
    #[cfg(unix)]
    workaround::workaround_gtk46_compose_crash();
}

/// macOS: whether this program has a Dock tile, a menu bar and a place in the application
/// switcher, once GTK has started. Elsewhere those follow the windows.
pub fn show_in_the_dock(is_shown: bool) {
    #[cfg(target_os = "macos")]
    platform::mac::dock::show_in_the_dock(is_shown);
    #[cfg(not(target_os = "macos"))]
    let _ = is_shown;
}

/// macOS: let Cmd+W and Cmd+Q close `window`, as the menu bar says they do
/// (`platform::mac::menubar`). For a program that is no `GtkApplication`.
pub fn close_by_the_usual_keys(window: &gtk::Window) {
    #[cfg(target_os = "macos")]
    {
        use gtk::prelude::*;
        let keys = gtk::ShortcutController::new();
        for key in ["<Meta>w", "<Meta>q"] {
            keys.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(key),
                Some(gtk::CallbackAction::new(|window, _| {
                    if let Some(window) = window.downcast_ref::<gtk::Window>() {
                        window.close();
                    }
                    gtk::glib::Propagation::Stop
                })),
            ));
        }
        window.add_controller(keys);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window;
}

/// Once GTK has started, before the first window: follow the desktop's light and dark, where
/// GTK does not do so by itself.
pub fn follow_the_desktop() {
    #[cfg(target_os = "macos")]
    platform::mac::appearance::track_system_dark_mode();
    #[cfg(windows)]
    platform::win32::appearance::track_system_dark_mode();
}

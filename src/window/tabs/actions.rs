//! Window-scoped tab-lifecycle `win.*` action registration: Close Tab, New
//! Window, Move Tab to New Window, Minimize, Full Screen,
//! Previous/Next Tab, and the View ▸ Documents fast-switch radio, plus the
//! wrap-around tab cycling those actions drive. Split out of the former
//! monolithic `window/tabs.rs`.

use super::super::*;
use super::*;

/// Register the window-scoped tab-lifecycle `win.*` actions: Close Tab, New
/// Window, Move Tab to New Window, Minimize, Full Screen, Previous/Next Tab.
/// `app.new` (File ▸ New Document) is registered at the `Application` level
/// (see `app.rs`) as the single `app.new` call site.
pub(crate) fn register_tab_actions(window: &ApplicationWindow) {
    let close_tab_action = SimpleAction::new("close-tab", None);
    close_tab_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            // macOS's menu bar fires this on the document while a dialog is in front
            // of it, and the dialog is then what is being closed (TDD 15.2).
            if !crate::window::dialogs::close_dialog_over(&w) {
                close_active_tab(&w);
            }
        }
    ));
    window.add_action(&close_tab_action);

    let new_window_action = SimpleAction::new("new-window", None);
    new_window_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            let Some(app) = w.application() else { return };
            // Inherit this (the active) window's zoom and chrome (the `winstate`
            // state-scope rule) rather than resetting to
            // 100%/all-shown — see `new_window_from_source`.
            new_window_from_source(&app, "Scribobulate", crate::app::WELCOME, None, Some(&w));
        }
    ));
    window.add_action(&new_window_action);

    let move_tab_action = SimpleAction::new("move-tab-new-window", None);
    move_tab_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            move_tab_to_new_window(&w);
        }
    ));
    window.add_action(&move_tab_action);

    // Minimize (TDD 15.23). One action on every platform; only macOS's keymap gives it
    // a key (Cmd+M, the system convention GTK's Quartz backend does not bind itself),
    // so the code holds no platform branch.
    let minimize_action = SimpleAction::new("minimize", None);
    minimize_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            w.minimize();
        }
    ));
    window.add_action(&minimize_action);
    window.add_action(&full_screen_action(window));

    let next_tab_action = SimpleAction::new("next-tab", None);
    next_tab_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            cycle_tab(&w, 1);
        }
    ));
    window.add_action(&next_tab_action);

    let previous_tab_action = SimpleAction::new("previous-tab", None);
    previous_tab_action.connect_activate(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, _| {
            cycle_tab(&w, -1);
        }
    ));
    window.add_action(&previous_tab_action);

    // View ▸ Documents fast-switch: one stateful RADIO action whose string target
    // is a tab id. Each Documents menu item is `win.select-tab::<id>`; GTK checks
    // whichever item's target matches the action's current state, so "which tab is
    // active" is modelled as ACTION STATE — a plain tab switch then mutates NOTHING
    // (no menu rebuild), exactly the cheap path the researcher recommended
    // (GTK4Rs/AP-76). Like the `win.view-mode` radio, the real work lives in
    // `change-state` (NOT `activate`: GSimpleAction routes a stateful action's
    // activate straight to change-state), and `on_active_tab_changed` resyncs the
    // check via `set_action_state` — which uses `set_state`, so it never re-enters
    // this handler.
    // View ▸ Documents is a NESTED submenu, so its `change-state` must route the
    // GTK4Rs/AP-108 stray-popover dismissal (and `set_state`) — both carried by the
    // `nested_submenu_stateful_action` choke point rather than hand-wired here, so
    // this action cannot silently re-trip the seam the way an opt-in dismiss call
    // would (GTK4Rs/AP-108).
    let select_tab_action = nested_submenu_stateful_action(
        window,
        "select-tab",
        Some(glib::VariantTy::STRING),
        &"".to_variant(),
        move |w, value| {
            let Some(id) = value
                .get::<String>()
                .and_then(|s| s.parse::<winstate::TabId>().ok())
            else {
                return;
            };
            // `focus_page` fires switch-page → `on_active_tab_changed`, which does
            // the full active-tab retarget AND resyncs this action's state. No tab
            // list is rebuilt here, so there is no mid-activation GMenu mutation.
            if let (Some(chrome), Some(tab)) = (winstate::chrome(w), winstate::tab_by_id(id)) {
                chrome.tabs.focus_page(&tab.content_box);
            }
        },
    );
    window.add_action(&select_tab_action);
}

/// `win.fullscreen` (TDD 7.30): one boolean action on every platform whose state IS the
/// window's `fullscreened` property, so the View menu's check mark is right however the
/// window got there — this command, a restored session, macOS's green button, the window
/// manager. Changing the state only ASKS: `change-state` calls `fullscreen()` or
/// `unfullscreen()` and leaves the state alone, and the `notify::fullscreened` handler
/// writes it once the window system answers, so a refused request leaves the check mark
/// telling the truth. Activating it with no parameter toggles (GSimpleAction's default
/// for a boolean state), which is what the menu item and the shortcut do. No platform
/// branch: each keymap gives it that platform's key.
fn full_screen_action(window: &ApplicationWindow) -> SimpleAction {
    let action =
        SimpleAction::new_stateful("fullscreen", None, &window.is_fullscreen().to_variant());
    action.connect_change_state(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_, value| {
            match value.and_then(|v| v.get::<bool>()) {
                Some(true) => w.fullscreen(),
                Some(false) => w.unfullscreen(),
                None => {}
            }
        }
    ));
    // Weak: the window's action map owns the action, so a strong capture here would
    // close window -> handler -> action -> window (GTK4Rs/AP-63).
    window.connect_fullscreened_notify(glib::clone!(
        #[weak]
        action,
        move |w| action.set_state(&w.is_fullscreen().to_variant())
    ));
    action
}

/// Move the active tab to the next (`delta = 1`) or previous (`delta = -1`)
/// page, wrapping around. A no-op with fewer than two tabs.
fn cycle_tab(window: &ApplicationWindow, delta: i32) {
    let Some(chrome) = winstate::chrome(window) else {
        return;
    };
    let n = chrome.tabs.n_pages();
    if n < 2 {
        return;
    }
    let Some(cur) = chrome.tabs.current_page() else {
        return;
    };
    let next = (cur as i32 + delta).rem_euclid(n as i32) as u32;
    chrome.tabs.set_current_page(Some(next));
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use gtk::prelude::*;

    /// `win.minimize` exists, is enabled, and asks the window system to minimize its own
    /// window (TDD 15.23). The request is read off the window's surface: GDK-X11 records
    /// it as the `MINIMIZED` state at once when the window is realized but unmapped
    /// (`gdk_x11_surface_minimize`, GTK 4.6.9 `gdksurface-x11.c:3321-3328`). On a mapped
    /// window it would only send the request to a window manager, which the test display
    /// does not run. `new_window` presents the window, so the test hides it first: hiding
    /// unmaps the surface and keeps it realized. Other backends answer that
    /// case their own way, so the effect half is X11-only and announced as skipped
    /// elsewhere; the existence half runs everywhere. Whether Cmd+M reaches it on macOS
    /// is MANUAL-TEST 15.23.
    /// MUTATION-CHECKED: a handler that does not call `minimize()` fails it.
    #[gtktest::test]
    fn minimize_asks_the_window_system_to_minimize_its_window() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = crate::window::testkit::test_app_suffixed("minimize");
        let window = crate::window::new_window(&app, "IT", "# Alpha", None);
        let action = window
            .lookup_action("minimize")
            .expect("win.minimize is registered on every window");
        assert!(action.is_enabled(), "win.minimize is disabled");

        let display = WidgetExt::display(&window);
        let backend = display.type_().name();
        if backend != "GdkX11Display" {
            println!(
                "SKIPPED [TDD 15.23]: the unmapped-minimize state is read on GDK-X11 only, \
                 this display is {backend}"
            );
            crate::window::testkit::teardown([window], ());
            return;
        }
        window.set_visible(false);
        let toplevel = window
            .surface()
            .and_downcast::<gtk::gdk::Toplevel>()
            .expect("a presented window keeps its toplevel surface once hidden");
        let minimized = || {
            toplevel
                .state()
                .contains(gtk::gdk::ToplevelState::MINIMIZED)
        };
        assert!(!minimized(), "the window is minimized before the command");
        WidgetExt::activate_action(&window, "win.minimize", None).expect("win.minimize runs");
        assert!(
            minimized(),
            "win.minimize did not ask for the window to be minimized"
        );
    }

    /// `win.fullscreen` exists, is enabled and carries a boolean state, and that state
    /// follows the window's `fullscreened` property in both directions: when the command
    /// changes it, and when something else does — a restored session, the window
    /// manager, macOS's green button (TDD 7.30). Driven on an unmapped window, where
    /// `gtk_window_fullscreen` and `gtk_window_unfullscreen` set the property and notify
    /// at once (GTK 4.6.9 `gtkwindow.c:5492-5512`, `:5582-5600`) on every backend; on a
    /// mapped one they only ask the window system, which the test display may not
    /// answer. So nothing here needs skipping. That a mapped window really enters and
    /// leaves full screen is MANUAL-TEST 7.30.
    /// MUTATION-CHECKED: a `change-state` handler that does not call `fullscreen()` /
    /// `unfullscreen()`, or dropping the `notify::fullscreened` handler, fails it.
    #[gtktest::test]
    fn full_screen_state_follows_the_window() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = crate::window::testkit::test_app_suffixed("fullscreen");
        let window = crate::window::new_window(&app, "IT", "# Alpha", None);
        let action = window
            .lookup_action("fullscreen")
            .expect("win.fullscreen is registered on every window");
        assert!(action.is_enabled(), "win.fullscreen is disabled");
        let state = || {
            action
                .state()
                .and_then(|v| v.get::<bool>())
                .expect("win.fullscreen has a boolean state")
        };
        window.set_visible(false);
        assert!(!window.is_fullscreen(), "the window starts full screen");
        assert!(!state(), "the state says full screen before the command");

        WidgetExt::activate_action(&window, "win.fullscreen", None).expect("win.fullscreen runs");
        assert!(
            window.is_fullscreen(),
            "the command did not ask for full screen"
        );
        assert!(
            state(),
            "the state did not follow the window into full screen"
        );

        WidgetExt::activate_action(&window, "win.fullscreen", None).expect("win.fullscreen runs");
        assert!(
            !window.is_fullscreen(),
            "the command did not leave full screen"
        );
        assert!(
            !state(),
            "the state did not follow the window out of full screen"
        );

        // Full screen entered and left by something other than the command.
        window.fullscreen();
        assert!(state(), "the state missed full screen entered elsewhere");
        window.unfullscreen();
        assert!(!state(), "the state missed full screen left elsewhere");
    }
}

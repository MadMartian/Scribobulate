//! Application wiring: the `GApplication` startup/activate/open handlers and the
//! app-level GActions (new / open / quit / about). Each handler is a free
//! function rather than an inline closure so the wiring reads top-down and the
//! individual pieces stay independently reviewable.

use super::appactions::{
    add_about_action, add_markdown_help_action, add_new_action, add_open_action,
    add_play_animations_action, add_preview_theme_action, add_quit_action,
};
use super::commands::WELCOME;
use crate::preview::{css, theme_css};
use crate::window::{connect_buf_to_copy_action, new_window, rerender_tab_preview_in_place};
use gtk::prelude::*;
use gtk::{Application, ApplicationWindow};

/// Re-render every open window's preview and editor after a desktop dark↔light
/// theme switch — keeps both the GtkSourceView scheme and the preview colours in
/// step for EVERY tab, not just the active one.
pub(crate) fn re_render_all_windows(app: &Application) {
    // The desktop theme just changed; keep the editor's GtkSourceView scheme in step too
    // (the preview re-render below already re-resolves its theme colours). The editor
    // follows the DESKTOP, not the preview's reading theme (TDD 18.7), so this is the
    // desktop probe — `Palette::is_dark` is the PAGE's lightness and would flip the
    // editor to a light scheme whenever a light reading theme is selected.
    let dark = crate::palette::desktop_is_dark();
    // The desktop probe feeds resolution link 3, so a desktop change moves every
    // colour the active theme leaves unstated — regenerate the theme sheet before
    // the previews below re-render against it.
    reload_theme_css();
    for win in app.windows() {
        let Some(app_win) = win.downcast_ref::<ApplicationWindow>() else {
            continue;
        };
        // On Windows the caption is DWM's, not GTK's, and DWM remembers the last
        // value set for that HWND rather than following GtkSettings — so unlike
        // every re-theme below, nothing re-applies it for us. Per WINDOW, not per
        // tab: there is one caption.
        #[cfg(windows)]
        crate::platform::win32::sync_caption_theme(app_win);
        // Sweep EVERY tab in the window, not just the
        // active one — a background tab must not keep showing the old theme's
        // colours until the user happens to switch to it.
        // Which tab is showing. Every OTHER tab is re-armed rather than trusted
        // (see below), so this is read once per window rather than per tab.
        let active = crate::winstate::state(app_win).map(|st| st.id);
        for st in crate::winstate::tabs_for_window(app_win) {
            crate::window::apply_editor_style_scheme(&st.editor_buf, dark);
            // Re-render each tab's preview IN PLACE (reusing the SplitView's
            // persistent preview scroller) rather than rebuilding + reparenting.
            // This never touches the editor — the reused GtkSourceView is never
            // reparented (ScrAP-58) — and, unlike the
            // old whole-child swap, correctly leaves edit/split tabs in their mode
            // (the swap used to collapse them to preview-only) while keeping their
            // scroll-spy / split-sync handlers valid (same preview widget, no
            // rewire). A no-op for edit-mode tabs (no preview to re-theme).
            let mode = st.view_mode.get();
            if !mode.is_preview_visible() {
                continue; // edit-mode tab: no preview to re-theme
            }
            if Some(st.id) == active {
                let zoom = st.chrome().zoom_level.get();
                let allow_unsafe = st.allow_unsafe_images.get();
                rerender_tab_preview_in_place(&st, mode, zoom, allow_unsafe);
                continue;
            }
            // A BACKGROUND tab is re-armed, not re-rendered in place: drop its
            // preview and mark it deferred, so it is rebuilt from scratch under
            // the new theme by the same path a never-yet-shown tab takes.
            //
            // Re-rendering it in place looks equivalent and is not. It is correct
            // headlessly — three separate driven shapes of the background-tab
            // scenario all come out with the right ink — and wrong on a real
            // compositor, where the tab takes the new page fill and keeps the
            // PREVIOUS theme's ink, leaving body text near-white on a light page.
            // Re-arming sidesteps the question of why: a tab that is rebuilt on
            // the way in cannot be showing a theme it was never rendered under,
            // whatever the cascade did to the widget it used to hold. It is also
            // cheaper — nothing is rendered for a tab the user may never open —
            // and the pump below restores the warmth that buys back.
            crate::window::drop_background_preview(&st);
        }
        connect_buf_to_copy_action(app_win);
        // The preview buffer (and its heading offsets) was just rebuilt — refresh
        // the outline so its scroll targets point into the new buffer.
        crate::window::refresh_outline(app_win);
        // The annotations list is rebuilt from the same source (theme re-render).
        crate::window::refresh_annotations(app_win);
        // Each preview's buffer was just rebuilt (rerender_tab_preview_in_place →
        // set_buffer), dropping the find-match highlights — re-apply them for the
        // active tab if the find bar is open, the same derived-state re-sync outline
        // and annotations get above (GTK4Rs/AP-47/GTK4Rs/AP-47; no-op when find is closed).
        crate::window::refresh_preview_find_highlight(app_win);
        // Keep the theme-button label in step with the (possibly just-switched) theme.
        crate::window::refresh_theme_button(app_win);
    }
    // Warm every tab just re-armed above, one per timer tick, so a background tab
    // is ready before the user reaches it. Idempotent and self-stopping.
    crate::window::start_deferred_prerender_pump(app);
}

// ── application wiring ────────────────────────────────────────────────────────

pub(crate) fn setup_app(app: &Application) {
    // Only the process that keeps the files starts up, and by then it knows whether the
    // session is its own (TDD 8.21). Ahead of the rest, which reads the session.
    app.connect_startup(|_| crate::session::hold_open_lock());
    app.connect_startup(on_startup);
    app.connect_activate(on_activate);
    app.connect_open(super::openbatch::on_open);
    crate::window::wire_system_close(app);
    super::managerlink::watch_windows(app);
    // Ends the main loop's wait after each of the two above. macOS delivers a file to open
    // from inside that wait, and without this the file appears only at the next input
    // event. After both handlers, so what they start is there to be run.
    #[cfg(target_os = "macos")]
    crate::platform::mac::openwake::install(app);
}

/// GApplication `startup`: register the bundled icon GResource + CSS, wire the
/// desktop-theme-change signals, add the app-level actions, and register the
/// keyboard accelerators. Runs once, before any window is built.
fn on_startup(app: &Application) {
    // Before the main loop, which is what receives the event it waits for.
    #[cfg(target_os = "macos")]
    crate::platform::mac::launchevents::hear_a_late_start();
    // GLib gives the name up only after this signal.
    #[cfg(windows)]
    app.connect_shutdown(|_| sessions::platform::win32::withdraw());

    // FIRST, and before any tab or editor exists. Loading a `.lang` validates it against
    // an RNG read from the compile-time prefix, which a bundled app does not have; the
    // resolved path is cached on first use, so this has to win the race with the first
    // `language()` call rather than merely happen during startup. Inert outside a bundle.
    #[cfg(target_os = "macos")]
    crate::platform::mac::bundle::configure_language_path();

    // GLib ends a process along with its session bus otherwise, whichever way the process
    // came to run by itself (TDD 33.19a). An editor on Linux ends with its bus.
    #[cfg(windows)]
    if let Some(bus) = app.dbus_connection() {
        bus.set_exit_on_close(false);
    }

    // Lets a second launch find this process, to pass it the right to come to the front.
    // `startup` runs only in the instance that keeps the files, and a `--new-instance`
    // process is never handed any.
    #[cfg(windows)]
    if !app.flags().contains(gtk::gio::ApplicationFlags::NON_UNIQUE) {
        if let Some(id) = app.application_id() {
            crate::platform::win32::handoff::take_or_leave_session(&id);
        }
    }

    init_resources_and_css();
    connect_theme_change(app);
    // Supplies the SOURCE for the channel just subscribed to: GTK never reads the
    // platform light/dark setting on macOS or Windows, so without this the app is
    // permanently light there — not merely stale until restart, as on KDE/X11. Must
    // run after `connect_theme_change` (so the initial write reaches the theme sheet)
    // and before the first window is built (so it opens in the right theme instead of
    // flashing light) — the same ordering constraint `add_preview_theme_action`
    // has below.
    #[cfg(target_os = "macos")]
    crate::platform::mac::appearance::track_system_dark_mode();
    // Classifies every secondary window as auxiliary as it is realized, so a dialog
    // raised over a natively-fullscreen window floats above it instead of seizing a
    // Space of its own (GDK tags every toplevel `FullScreenPrimary`). Subscribes to
    // GTK's toplevel list, so it must run before the first window is built — after
    // that, a window already constructed would never be seen.
    #[cfg(target_os = "macos")]
    crate::platform::mac::fullscreen::track_transient_windows();
    // Gives every toplevel a real NSTrackingArea, without which GDK's Quartz backend
    // never learns the pointer is over the surface and DISCARDS every cursor the app
    // sets — so the reader gets an arrow over links, over body text and over the
    // editor. Subscribes to the same toplevel list as the line above and for the same
    // reason: the defect is per GdkSurface, so each new window needs arming too.
    #[cfg(target_os = "macos")]
    crate::platform::mac::pointercrossing::track_pointer_crossing();
    // Lets the pointer through the invisible window AppKit keeps over the top of a
    // full-screen window to hold its title bar. That strip covers the toolbar row, and
    // once it takes the pointer, toolbar clicks are lost or hit the wrong button.
    #[cfg(target_os = "macos")]
    crate::platform::mac::fullscreenreveal::keep_toolbar_clear_of_title_bar_reveal();
    // Releases every popover's surface shortly after it closes. On macOS, GDK keeps
    // painting empty frames forever once any popover has been shown and hidden (~4.6%
    // of a core while idle); an unrealized popover does not. Linux and Windows idle at
    // 0% without it, so they keep their surfaces. Installed before any window, so the
    // preview's first-map popover pre-warm is covered too.
    #[cfg(target_os = "macos")]
    crate::popoverrelease::set_enabled(true);
    // Clears a window's focus before the widget holding it is unrealized, so GTK 4.24's
    // Win32 input method removes its message filter while it still can. Before any
    // window, so every teardown is covered.
    crate::focusrelease::install();
    // Gives up the input grab of a menu closed while it was opening, which would otherwise
    // swallow every click in the application. Before any window, so every menu is covered.
    crate::grabrelease::install();
    // Keeps a closed menu from taking the next click, as GTK otherwise lets it. Before any
    // window, so every menu is covered.
    crate::hiddenmotion::install();
    // Keeps an icon GTK has dropped from being finalized on a loader thread, which can crash
    // a window being shown. Before any window, so every icon a window asks for is covered.
    crate::iconhold::install();
    // Survives a clipboard owner that answers with nothing, which kills GTK 4.6. Here
    // because no X event has been read yet.
    #[cfg(all(unix, not(target_os = "macos")))]
    crate::platform::x11reply::install();
    // Lets a press on a tooltip through to the page, because GTK would keep a pointer to
    // the tooltip after freeing it. Before any window, so every tooltip is covered.
    #[cfg(all(unix, not(target_os = "macos")))]
    crate::platform::tooltipinput::install();
    #[cfg(windows)]
    crate::platform::win32::track_system_dark_mode();
    add_new_action(app);
    // The file dialogs' remembered folder, from the last run (TDD 1.12).
    super::open::restore_dialog_dir(crate::session::load().last_dialog_dir);
    add_open_action(app);
    add_quit_action(app);
    add_about_action(app);
    add_markdown_help_action(app);
    // Registers the reading-theme action AND applies the session's saved theme, so
    // the very first window builds against the right theme rather than flashing the
    // default and re-rendering (TDD 18.12).
    add_preview_theme_action(app);
    // No ordering constraint like `add_preview_theme_action` above: nothing renders
    // differently off this action's initial state (the action owns only the control
    // and the policy the paintables subscribe to — no picture exists yet that reads it).
    add_play_animations_action(app);
    super::spellmenu::add_actions(app);
    super::update::add_actions(app);
    super::updatefailed::add_action(app);
    super::sessionsmenu::add_actions(app);
    once_windows_exist(app, super::sessionsmenu::watch);
    super::sessionsaveas::add_action(app);
    // With the windows there, not on the way to them.
    once_windows_exist(app, crate::window::save_a_new_session);
    once_windows_exist(app, super::update::begin);
    install_keymap(app);
    tell_of_a_refused_state_folder(app);
    register_accelerators(app);

    // ── menu bar ─────────────────────────────────────────────────────────
    // The menubar model is built PER WINDOW (`build_menubar`) rather than set
    // once on the GApplication — because `View ▸ Documents` lists THAT window's
    // tabs, and a GMenuModel's content (labels + item count) can't vary per
    // window when the model is shared app-wide. `win.*` action state stays
    // per-window for free; only content had to be split out. Accelerators
    // (`set_accels_for_action`) remain app-level (see `register_accelerators`)
    // and are unaffected by the model split.
    //
    // WHERE that model is rendered is the platform's business, and there are two
    // answers. Linux and Windows pack a self-built `GtkPopoverMenuBar` into the
    // window (`window::build_chrome`); this file calls no `set_menubar` for them,
    // which is what keeps a global-menu shell from exporting a second copy of the
    // bar already on screen (GTK4Rs/AP-76).
    //
    // macOS is the opposite case, and reading that rule as universal is what left
    // it with TWO menu bars. GTK's Quartz backend installs a native `NSMenu`
    // unconditionally and falls back to a built-in stub when no model is set — so
    // withholding the model does not suppress the native bar, it only makes it
    // show GTK's placeholder next to our in-window one. There the model is
    // exported and no in-window bar is built at all; `platform::mac::menubar`
    // carries the full account. Subscribes to `notify::active-window`, so like
    // the fullscreen tracker above it must run before the first window is built.
    #[cfg(target_os = "macos")]
    crate::platform::mac::menubar::track_active_window(app);
}

/// Register the bundled-icon GResource (compiled by build.rs from
/// data/resources.gresource.xml) before any window is built, so
/// `Button::from_icon_name("copy-document-symbolic")` and friends resolve from
/// the very first toolbar, then install the application CSS. `add_resource_path`
/// makes GTK's icon-theme lookup treat the resource tree exactly like a
/// filesystem icon-theme directory, including automatic light/dark symbolic
/// recoloring.
fn init_resources_and_css() {
    gtk::gio::resources_register_include!("scribobulate.gresource")
        .expect("bundled icon GResource failed to register");
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::IconTheme::for_display(&display).add_resource_path("/com/extollit/scribobulate/icons");
    }

    let provider = gtk::CssProvider::new();
    provider.load_from_data(css());
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    // The reading theme's generated sheet goes in as a SECOND provider, at a
    // strictly higher priority than the static one above.
    //
    // The priority bump is load-bearing, not decoration. GTK's cascade is not web
    // CSS: providers are scanned highest-priority-first, the FIRST value found wins
    // permanently, and **specificity only breaks ties WITHIN one provider** — so two
    // providers writing the same property on the same node are arbitrated by
    // priority, and at EQUAL priority by ADD ORDER (`gtkstylecascade.c:314-319`;
    // GTK4Rs/AP-101). The theme sheet deliberately overrides a few of the static sheet's
    // card rules, so relying on its selectors being more specific would have made the
    // winner a construction-order accident. Priority makes it deterministic.
    //
    // Still below PRIORITY_USER (800), so a user's own gtk.css keeps the last word.
    reload_theme_css();
}

/// The app-wide provider carrying the reading theme's generated CSS. Installed on
/// the display once, on first use, then reloaded in place on every theme/desktop
/// change — reloading a provider re-cascades every widget already using it, so no
/// window needs to know it exists.
fn theme_provider() -> gtk::CssProvider {
    thread_local! {
        static PROVIDER: gtk::CssProvider = {
            let p = gtk::CssProvider::new();
            if let Some(display) = gtk::gdk::Display::default() {
                gtk::style_context_add_provider_for_display(
                    &display,
                    &p,
                    gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
                );
            }
            p
        };
    }
    PROVIDER.with(|p| p.clone())
}

/// Regenerate the reading theme's CSS for the ACTIVE theme and reload it into the
/// app-wide provider. Call after any change to the active theme or the desktop
/// theme; every preview re-cascades without being touched individually. The editor's face
/// ([`crate::window::editor_face_css`]) rides the same provider: it is no part of the
/// reading theme, but it too is read from the desktop and stale after a change to it.
pub(crate) fn reload_theme_css() {
    let theme = crate::theme::active();
    let palette = crate::palette::Palette::for_theme(&theme);
    let sheet = theme_css(&theme, &palette) + &crate::window::editor_face_css();
    theme_provider().load_from_data(&sheet);
}

/// Re-render all windows when the desktop switches dark↔light theme.
fn connect_theme_change(app: &Application) {
    if let Some(settings) = gtk::Settings::default() {
        settings.connect_gtk_application_prefer_dark_theme_notify(glib::clone!(
            #[weak(rename_to = a)]
            app,
            move |_| {
                re_render_all_windows(&a);
            }
        ));
        settings.connect_gtk_theme_name_notify(glib::clone!(
            #[weak(rename_to = a)]
            app,
            move |_| {
                re_render_all_windows(&a);
            }
        ));
    }
}

/// Bind every command's keystrokes from the keymap in force (`crate::keymap`), the
/// one table the menu hints, tooltips, context-menu hints and the Keyboard Shortcuts
/// window also read, so a binding and what is shown for it cannot drift.
///
/// One `set_accels_for_action` per command carrying ALL its keystrokes: the call
/// REPLACES an action's list rather than adding to it. A command the keymap leaves
/// with none is still called, with an empty list, so nothing earlier survives.
pub(crate) fn register_accelerators(app: &Application) {
    for (command, keys) in crate::keymap::active().entries() {
        let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
        app.set_accels_for_action(command, &keys);
    }
}

/// Read the reader's keymap and put the merged keymap in force, then queue its one
/// status-bar notice (if any) for the window in front once the launch's windows exist
/// (SCHEMA § Keymap file).
fn install_keymap(app: &Application) {
    let Some(notice) = crate::keymap::load::install_for_startup(&super::command_label) else {
        return;
    };
    show_notice_once_windows_exist(app, notice);
}

/// Say that nothing is kept, where the state folder is refused (Windows, as administrator).
/// Asked once the windows exist: a folder that was not there is made and judged by then.
fn tell_of_a_refused_state_folder(app: &Application) {
    once_windows_exist(app, |app| {
        let Some((folder, why)) = support::privatedir::refused() else {
            return;
        };
        log::error!("nothing is kept of this session: {why}");
        if let Some(window) = front_window(app) {
            let detail = format!(
                "Open tabs and unsaved text are not being kept: as administrator, \
                 Scribobulate cannot safely use the folder {}",
                folder.display()
            );
            let notice = "Open tabs and unsaved text are not being kept.";
            crate::window::show_startup_notice(&window, notice, &detail);
        }
    });
}

fn show_notice_once_windows_exist(app: &Application, notice: String) {
    once_windows_exist(app, move |app| {
        if let Some(window) = front_window(app) {
            crate::window::show_startup_notice(&window, &notice, &notice);
        }
    });
}

/// Run `then` as soon as the launch has built its windows, for something to say in the one
/// in front ([`front_window`]). The windows are built after startup, so this waits for the
/// first document window and then for idle. Every route a cold process starts by builds one.
///
/// Not on that first window: a session restore builds ALL its windows in one
/// synchronous pass, so by idle the first one built sits at the bottom of the stack and
/// the last one is in front. Telling the first one put the notice behind the reader
/// (measured on Linux with a window manager, and seen on macOS with eight windows).
fn once_windows_exist(app: &Application, then: impl FnOnce(&Application) + 'static) {
    let handler: std::rc::Rc<std::cell::Cell<Option<glib::SignalHandlerId>>> =
        std::rc::Rc::default();
    let slot = std::rc::Rc::clone(&handler);
    let then = std::cell::Cell::new(Some(then));
    let id = app.connect_window_added(move |app, window| {
        // A DOCUMENT window: anything else added first keeps the wait going.
        if !window.is::<ApplicationWindow>() {
            return;
        }
        if let Some(id) = slot.take() {
            app.disconnect(id);
        }
        let Some(then) = then.take() else { return };
        let app = app.downgrade();
        // After the launch's construction finishes, so every window and its status bar
        // exists.
        glib::idle_add_local_once(move || {
            if let Some(app) = app.upgrade() {
                then(&app);
            }
        });
    });
    handler.set(Some(id));
}

/// The window the reader is looking at, where a notice about the whole application
/// goes: GTK's active window — the most recently focused, or, before any window has
/// been focused, the most recently added — else any document window.
pub(super) fn front_window(app: &Application) -> Option<ApplicationWindow> {
    app.active_window()
        .and_downcast::<ApplicationWindow>()
        .or_else(|| {
            app.windows()
                .into_iter()
                .find_map(|w| w.downcast::<ApplicationWindow>().ok())
        })
}

/// GApplication `activate`: a bare launch/re-activation with no file arguments.
fn on_activate(app: &Application) {
    bare_launch(app, super::coldstart::claim(), |_| {});
}

/// What a launch naming no file does, given whether it is the process's cold start:
/// the saved session (or a blank window) cold, a blank document warm. `after` runs once
/// the windows exist — an open whose every name was a pattern that matched nothing
/// (TDD 8.18) is a bare launch that then says so.
pub(super) fn bare_launch(
    app: &Application,
    cold_start: bool,
    after: impl FnOnce(&Application) + 'static,
) {
    // A bare re-activation of an ALREADY-running instance (single-instance
    // hand-off with no file args) — just open a fresh blank document rather
    // than replaying the saved session again. `restore_session` is only for the
    // very first activation of a brand-new process, and the claim below is what
    // says so: see `coldstart::claim` for why counting windows answered a
    // different question during the interval restore itself occupies.
    if !cold_start {
        // A bare launch that lost the race to a file launch asked for the saved session
        // and is owed it (`coldstart::bare_launch_owed_restore`); any other re-activation
        // is a blank document.
        if super::coldstart::bare_launch_owed_restore() {
            let hold = app.hold();
            let app = app.clone();
            gtk::glib::MainContext::default().spawn_local(async move {
                let _hold = hold;
                if crate::window::restore_session(&app).await {
                    super::startfront::settle(&app);
                } else {
                    new_window(&app, "Scribobulate", WELCOME, None);
                }
                if let Some(window) = front_window(&app) {
                    crate::platform::raise_for_second_launch(&window);
                }
                after(&app);
            });
        } else {
            let window = new_window(app, "Scribobulate", WELCOME, None);
            crate::platform::raise_for_second_launch(&window);
            after(app);
        }
        return;
    }
    // The windows are restored below whether or not a separate copy had them.
    crate::session::lent::take_back();
    // Rebuild every window (and its tabs) from the
    // last saved session; fall back to today's single blank window when
    // there is no saved session yet (fresh install, or a corrupt file).
    // new_window/restore_window both self-register their TabState(s) (and
    // unregister on destroy).
    //
    // Restore reads every tab's document off the main thread, so the fallback
    // decision and the crash-recovery pass that follows it move into the same
    // async block — keeping them in exactly the order they have always run in,
    // which is load-bearing: recovery must see the restored tabs (it matches a
    // snapshot to the tab that owns it) and must run before the pre-render pump
    // warms them.
    //
    // The hold guard is not optional. A `GApplication` releases its own reference
    // the moment `activate` returns, and on a bare cold launch there is no window
    // yet at that point — so without it the use count hits zero and the process
    // quits before the session it is restoring ever appears.
    let hold = app.hold();
    let app = app.clone();
    super::startfront::forget();
    gtk::glib::MainContext::default().spawn_local(async move {
        let _hold = hold;
        let blank = if crate::window::restore_session(&app).await {
            super::startfront::settle(&app);
            None
        } else {
            let window = new_window(&app, "Scribobulate", WELCOME, None);
            crate::winstate::state(&window).map(|tab| tab.id)
        };
        // `cold_start`, not a literal: the two must not be able to drift, and this
        // path is reached only when the claim succeeded.
        recover_if_cold_start(&app, cold_start).await;
        if let Some(blank) = blank {
            crate::window::close_blank_beside_recovery(blank);
        }
        after(&app);
    });
}

/// Run the crash-recovery pass, if this launch is the process's first activation.
///
/// **Every GApplication entry point that can start a cold process must call this**, and
/// there are two: [`on_activate`] (a bare launch) and [`on_open`] (a launch carrying file
/// arguments). Missing one is not a partial failure, it is a total one *for that route* —
/// and it shipped exactly that way: recovery lived only in `on_activate`, so
/// `scribobulate notes.md`, an Explorer double-click, a `.desktop` association and
/// `xdg-open` — i.e. the ordinary ways a user reopens the document they just lost — all
/// silently skipped the offer. The work was never lost (the snapshot survives untouched
/// and a later bare launch still finds it), but the offer did not appear at the moment the
/// user expected it, which for a recovery feature is most of its value.
///
/// `cold_start` is [`super::coldstart::claim`]'s answer, taken **before** the caller
/// creates any window and before its first await. It is no longer "no windows existed
/// yet" — that predicate stayed true for the whole of the interval restore occupies,
/// which is the one interval it was being asked about.
///
/// Ordering: after the windows and tabs exist, because a recovered document usually
/// belongs in a tab that already does; and before the deferred pre-render pump, so
/// applying content never races a tab mid-render.
pub(super) async fn recover_if_cold_start(app: &Application, cold_start: bool) {
    if !cold_start {
        return;
    }
    // Here because both routes come by.
    crate::platform::windows_are_open();
    crate::window::recover_after_restore(app).await;
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::winstate;

    /// **TDD 18.3: a live theme change reaches a tab that has never been shown.**
    ///
    /// A background tab used to be re-rendered IN PLACE by the sweep, which is
    /// correct headlessly — three separately driven shapes of this scenario all
    /// produced the right ink — and wrong on a real compositor, where the tab took
    /// the new page fill and kept the PREVIOUS theme's ink, leaving body text
    /// near-white on a light page. Because the defect is invisible to this harness,
    /// asserting the *colour* here would pass on the broken code and guard nothing.
    ///
    /// So this asserts the MECHANISM the fix installs instead: after a theme
    /// change, a non-active preview tab holds no preview and is marked for a fresh
    /// render, so whatever it is later shown with was rendered under the new theme
    /// by construction. That is checkable headlessly and is exactly what the
    /// pre-fix code did not do.
    /// TDD 8.21: a process that starts up shows its session as open.
    #[gtktest::test]
    fn starting_up_marks_the_session_open() {
        let _teardown = crate::window::testkit::Teardown::new();
        let home = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(home.path(), || {
            let app = gtk::Application::new(
                Some("com.extollit.scribobulate.integrationtest.openlock"),
                gtk::gio::ApplicationFlags::NON_UNIQUE,
            );
            crate::app::setup_app(&app);
            app.register(gtk::gio::Cancellable::NONE).expect("register");
            let folder = crate::session::state_directory().expect("a state folder");
            let is_open = sessions::lock::is_open(&folder).unwrap();
            sessions::lock::release();
            assert!(is_open);
        });
    }

    /// TDD 33.19a: a copy the bus does not know has the session, so the one launches reach is
    /// its guest; and no copy ends with its bus, one that runs by itself included. Mutations:
    /// the pid published without asking; exit-on-close left on, or turned off only for a copy
    /// that launches reach.
    #[cfg(windows)]
    #[gtktest::test]
    fn a_start_leaves_the_session_to_a_copy_off_the_bus_and_outlives_its_own() {
        use gtk::gio::ApplicationFlags;
        use sessions::platform::win32::{owner_pid, primary_pid, testing::publish_as};
        use std::os::windows::process::CommandExt;
        const ID: &str = "com.extollit.scribobulate.integrationtest.offthebus";
        const CREATE_SUSPENDED: u32 = 0x4;
        /// A living process of our program that never runs a line of it.
        struct Other(std::process::Child);
        impl Drop for Other {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut other = std::process::Command::new(std::env::current_exe().unwrap());
        let other = Other(other.creation_flags(CREATE_SUSPENDED).spawn().unwrap());
        let _mark = publish_as(&format!("{ID}.off-the-bus"), other.0.id());

        let _teardown = crate::window::testkit::Teardown::new();
        let home = tempfile::tempdir().unwrap();
        let by_itself = format!("{ID}.byitself");
        for (id, flags) in [
            (ID, ApplicationFlags::HANDLES_OPEN),
            (&by_itself, ApplicationFlags::NON_UNIQUE),
        ] {
            let _held = crate::session::HeldElsewhereGuard;
            crate::session::with_state_home_for_test(home.path(), || {
                let bus =
                    gtk::gio::bus_get_sync(gtk::gio::BusType::Session, gtk::gio::Cancellable::NONE)
                        .expect("a session bus");
                bus.set_exit_on_close(true);
                let app = gtk::Application::new(Some(id), flags);
                crate::app::setup_app(&app);
                app.register(gtk::gio::Cancellable::NONE).expect("register");
                let left = crate::session::is_held_elsewhere();
                let published = (primary_pid(id), owner_pid(id));
                crate::window::testkit::keep_gtk_from_shutting_down(&app);
                app.emit_by_name::<()>("shutdown", &[]);
                sessions::lock::release();
                assert!(!bus.exits_on_close(), "{flags:?}");
                let reached = flags == ApplicationFlags::HANDLES_OPEN;
                assert_eq!(left, reached);
                let us = reached.then(std::process::id);
                assert_eq!(published, (None, us));
            });
        }
    }

    /// TDD 8.7a, 33.19a: the copy launches reach says which process it is from its start,
    /// and no longer once it ends, before it gives up its name. Mutations: either call left
    /// out of `on_startup`.
    #[cfg(windows)]
    #[gtktest::test]
    fn the_running_copy_is_known_from_its_start_to_its_end() {
        use sessions::platform::win32::primary_pid;
        const ID: &str = "com.extollit.scribobulate.integrationtest.published";
        let _teardown = crate::window::testkit::Teardown::new();
        let _held = crate::session::HeldElsewhereGuard;
        let home = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(home.path(), || {
            let app = gtk::Application::new(Some(ID), gtk::gio::ApplicationFlags::HANDLES_OPEN);
            crate::app::setup_app(&app);
            assert_eq!(primary_pid(ID), None);
            app.register(gtk::gio::Cancellable::NONE).expect("register");
            let known = primary_pid(ID);
            crate::window::testkit::keep_gtk_from_shutting_down(&app);
            app.emit_by_name::<()>("shutdown", &[]);
            sessions::lock::release();
            assert_eq!(known, Some(std::process::id()));
            assert_eq!(primary_pid(ID), None);
        });
    }

    #[gtktest::test]
    fn a_theme_change_re_arms_every_background_tab_rather_than_re_rendering_it() {
        let app = gtk::Application::new(
            Some("com.extollit.scribobulate.integrationtest.themerearm"),
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.register(gtk::gio::Cancellable::NONE)
            .expect("register (emits startup) before building any window");
        // Puts back the theme and its sheet, which this test changes for the whole process.
        let _system = crate::window::testkit::ThemeInForce::new(
            crate::theme::themes().resolve(crate::theme::SYSTEM_ID),
        );
        let window = crate::window::new_window(&app, "IT", "# A\n\nbody prose", None);
        let tab_a = winstate::state(&window).expect("tab A");
        let b_id =
            crate::window::create_tab_in_window(&window, "# B\n\nbody prose", None, false, false)
                .expect("tab B");
        let tab_b = winstate::tab_by_id(b_id).expect("tab B state");

        // Resolve which tab is ACTIVE rather than assuming: creating a tab also
        // shows it, so the newcomer is the foreground one and the FIRST tab is the
        // background one this test is about. Asserting the roles the wrong way
        // round passes for the wrong reason, which is how this test first failed.
        let active = winstate::state(&window).expect("some tab is active");
        let background = if active.id == tab_b.id { tab_a } else { tab_b };
        let tab_b = background;
        assert!(
            tab_b.split.preview_scroller().is_some(),
            "precondition: the background tab starts WITH a preview, or this test \
             is asserting against the deferred case it does not mean to cover"
        );
        assert!(
            !tab_b.needs_render.get(),
            "precondition: and is not already deferred"
        );

        crate::theme::set_active("sepia");
        re_render_all_windows(&app);

        assert!(
            tab_b.needs_render.get(),
            "the background tab must be re-armed by a theme change, so it is rebuilt \
             under the new theme on the way in rather than re-rendered in place"
        );
        assert!(
            tab_b.split.preview_scroller().is_none(),
            "and its stale preview must be released — a retained one is what kept \
             showing the previous theme's ink on a real compositor"
        );
        // The ACTIVE tab is still re-rendered eagerly: it is on screen, so deferring
        // it would show the user the old theme until they touched something.
        assert!(
            !active.needs_render.get() && active.split.preview_scroller().is_some(),
            "the active tab must be re-rendered in place, never re-armed"
        );
    }

    /// **A keymap's notice is shown in the window in front, not the first one built
    /// (TDD 28.5).** Three windows are built in one pass, as a session restore builds
    /// them; with no window focused yet, the one in front is the last built.
    /// Mutation: showing on the window `window-added` reported (the first built) puts
    /// the notice on `first` and fails both assertions.
    #[gtktest::test]
    fn a_keymap_notice_goes_to_the_window_in_front() {
        let _teardown = crate::window::testkit::Teardown::new();
        let notice = "Keymap moved 1 shortcut; see the log.";
        let app = crate::window::testkit::test_app_suffixed("keymapnotice");
        show_notice_once_windows_exist(&app, notice.to_string());
        let windows: Vec<ApplicationWindow> = ["first", "second", "last"]
            .into_iter()
            .map(|title| new_window(&app, title, "body\n", None))
            .collect();
        let front = front_window(&app).expect("a window in front");
        let shows = |w: &ApplicationWindow| {
            winstate::chrome(w)
                .is_some_and(|ch| ch.status.borrow().label_text().contains("Keymap moved"))
        };
        assert!(
            crate::docio::settle(|| windows.iter().any(shows)),
            "the notice is shown somewhere"
        );
        assert!(shows(&front), "the notice is in the window in front");
        assert_eq!(
            windows.iter().filter(|w| shows(w)).count(),
            1,
            "and only there"
        );
        if front != windows[2] {
            // A windowing system that focuses windows itself may have moved the front;
            // the routing rule above still held, but the restore shape was not tested.
            println!(
                "SKIPPED [28.5]: the windowing system put {front:?} in front, not the last built"
            );
        }
        crate::window::testkit::teardown(windows, front);
    }
}

//! Window lifecycle: the close-request handler that persists the session state and
//! guards unsaved changes with a Save / Discard / Cancel prompt.
use super::*;

/// Wire the window's close-request: persist session geometry / view state and, for a
/// dirty document, prompt before closing.
pub(super) fn wire_close_request(window: &ApplicationWindow) {
    let asking = winstate::chrome(window)
        .map(|chrome| Rc::clone(&chrome.asking_to_close))
        .unwrap_or_default();
    window.connect_close_request(move |win| {
        // A session waiting for an update takes no input, the title bar's close included.
        // Nor does a window close over text given up for an update that can still be
        // called off, which would give it back (TDD 32.15). A quit still closes it
        // (TDD 32.33).
        let is_held_for_an_update =
            super::freeze::is_held() || super::departure::holds_a_discard_of(win);
        if is_held_for_an_update && !crate::session::is_frozen() {
            return glib::Propagation::Stop;
        }
        // A close during a PDF export cancels the export and closes once it has
        // stopped, rather than destroying the window beneath it.
        let reclose = win.downgrade();
        if crate::window::defer_until_export_stops(win, move || {
            if let Some(win) = reclose.upgrade() {
                win.close();
            }
        }) {
            return glib::Propagation::Stop;
        }
        log::info!(
            "window close-request ({} tabs)",
            winstate::tabs_for_window(win).len()
        );
        // Persist EVERY currently-open window's geometry/zoom/tabs (TDD 7.2),
        // not just this closing one — otherwise closing
        // one window of several would overwrite the saved session with only
        // that window's state, losing every other still-open window entirely.
        // This handles a STANDALONE window close (WM close / Ctrl+W): the set is
        // this window plus whatever else is still open. A COORDINATED quit closes
        // windows sequentially, which would make each successive close persist a
        // shrinking set (the last one persisting only itself — TDD 15.10); that
        // path is handled by `quit_all_windows`, which snapshots all windows once
        // and FREEZES `session::save` for the duration, so this call no-ops then.
        persist_all_windows_session(win);

        // Already asking. A prompt is modal, but the Save As chooser one leads to is not, so
        // a second quit can arrive while it is up. A second round of questions would end the
        // first quit's hold on the session when cancelled, and the windows that quit had
        // closed would be missing from the next start (TDD 7.4d).
        if asking.get() {
            return glib::Propagation::Stop;
        }
        // Prompt when ANY of the window's tabs needs guarding — not just the
        // active one (a background at-risk tab must not be silently discarded
        // just because the tab the user happens to be looking at is clean).
        // `needs_close_prompt` covers both unsaved edits and a document whose
        // backing file was deleted on disk (TDD 15.22): an edited untitled doc
        // now confirms (Save As / Discard / Cancel) instead of silently
        // discarding the content, and a clean doc over a deleted file confirms
        // too — closing it without a Save would lose its only copy.
        // Not one the reader has discarded: the close that follows the last answer comes
        // here too. Nothing else says that a window was answered for, so a window that stays
        // open can never be closed on the strength of old answers.
        let needs_prompt = winstate::tabs_for_window(win)
            .iter()
            .any(|t| t.awaits_an_answer());
        if !needs_prompt {
            return glib::Propagation::Proceed;
        }
        confirm_close(win, &asking);
        glib::Propagation::Stop
    });
}

/// Whether `window` is being closed: its documents are being asked about, by its own close,
/// a quit or an update's departure, or it closes once an export has stopped. A document
/// put into such a window would close with it, so nothing that brings one in chooses it
/// (TDD 8.20b). A close that is called off ends this.
pub(crate) fn is_on_its_way_out(window: &ApplicationWindow) -> bool {
    winstate::chrome(window).is_some_and(|chrome| {
        chrome.asking_to_close.get() || !chrome.after_export.borrow().is_empty()
    }) || crate::app::is_being_cleared_by_new(window)
}

/// Coordinated app quit (File ▸ Exit / Ctrl+Q — `app.quit_action`): snapshot the
/// FULL multi-window session ONCE while every window is still alive, then close
/// each window so the per-window unsaved-changes prompt still fires. Freezing
/// session writes (`session::freeze_while`) after the upfront snapshot stops the
/// sequential per-window closes from re-persisting a SHRINKING window set — the
/// last window to close would otherwise overwrite the session with only itself,
/// losing every other window on restart (TDD 15.10). A cancelled close (the user
/// aborts quit) thaws again from `confirm_close`'s Cancel arm.
///
/// The freeze lasts only while a window this quit is closing is still open. A file opened
/// from outside while a prompt is up gets a window the quit knows nothing of, and that
/// window keeps the process running once the others are gone (TDD 8.20); it saves its
/// session like any other.
///
/// NOT `app.quit()`: that destroys windows without close-request, bypassing the
/// unsaved-changes prompt (the same reason the quit action already looped `close`).
pub(crate) fn quit_all_windows(app: &gtk::Application) {
    // Before the looks below. New first: given up once the quit has begun, it would count
    // as the quit called off. Then an update's answers and questions give way.
    crate::app::give_up_new_session();
    crate::app::reader_quits();
    // Already quitting, and asking. A window opened since is the one thing a second round
    // could still close, and it is not in the session the first round saved: closing it
    // would lose it from the next start (TDD 8.20a).
    if crate::session::is_frozen() {
        log::info!("quit ignored: an earlier one is still asking about unsaved changes");
        return;
    }
    let windows = app.windows();
    if let Some(anchor) = windows
        .iter()
        .find_map(|w| w.clone().downcast::<ApplicationWindow>().ok())
    {
        persist_all_windows_session(&anchor);
    }
    // Document windows only: any other toplevel need not go when it is closed.
    let closing: Vec<glib::WeakRef<ApplicationWindow>> = windows
        .iter()
        .filter_map(|w| w.downcast_ref::<ApplicationWindow>())
        .map(|w| w.downgrade())
        .collect();
    // A destroyed window has left its application, whoever still holds a reference to it.
    crate::session::freeze_while(move || {
        closing
            .iter()
            .any(|w| w.upgrade().is_some_and(|w| w.application().is_some()))
    });
    for w in &windows {
        w.close();
    }
}

/// Write down everything unsaved when the system closes the application by itself, without
/// asking and without touching a document's own file (TDD 22.21).
///
/// Two moments. `query-end` is the session's announcement, delivered while the system waits
/// for the answer. `shutdown` is for a system that sends the end without an announcement, as
/// Windows does when an installer closes the application: GTK then quits it at once, with
/// its windows still open. After an ordinary quit no window is left by then, and there is
/// nothing to do.
pub(crate) fn wire_system_close(app: &gtk::Application) {
    // A sign-out announced by `query-end` can still be called off, so only the write
    // happens there; one that goes through comes to `shutdown` with the windows open.
    app.connect_query_end(|app| {
        // What it was told to discard is unsaved work until its windows close.
        crate::app::give_up_new_session();
        commit_unsaved_work(app);
    });
    app.connect_shutdown(|app| {
        // At the end for an update the windows are open too: that one is not taken back
        // (`app::updateclose`), and what was written for it is only written again.
        if app.windows().iter().any(|w| w.is::<ApplicationWindow>()) {
            crate::app::system_is_closing();
        }
        crate::app::give_up_new_session();
        commit_unsaved_work(app);
    });
}

/// End the application with nothing asked: the system is ending the session, and tells it so
/// only by a quit (macOS) or a `SIGTERM` (unix). Written at once: nothing says how long the
/// process has left.
pub(crate) fn close_for_the_system(app: &gtk::Application) {
    log::info!("ending at once: unsaved work is kept, and nothing is asked");
    crate::app::system_is_closing();
    crate::app::give_up_new_session();
    commit_unsaved_work(app);
    quit_now(app);
}

/// Quit with the windows as they are, what is unsaved having been written down.
pub(crate) fn quit_now(app: &gtk::Application) {
    app.quit();
    // The quit is looked for between two turns of the main loop, and macOS delivers the event
    // inside a wait that it does not end: with a question open nothing else would (GTK4Rs/AP-185).
    glib::MainContext::default().wakeup();
}

/// Write every recovery copy and the session. False when a copy could not be written.
pub(crate) fn commit_unsaved_work(app: &gtk::Application) -> bool {
    let windows: Vec<ApplicationWindow> = app
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast().ok())
        .collect();
    let Some(anchor) = windows.first() else {
        return true;
    };
    // The copies first: writing one can give its document a new id, which the session names.
    let is_kept = super::swap::commit_window_swaps(&windows);
    // A half-restored session would replace the whole one it is being read from.
    if !super::restore::is_restoring_session() {
        persist_all_windows_session(anchor);
    }
    is_kept
}

/// Save a named session that has no session file yet, so that it is listed by its name
/// as typed from its first run and not only once it has closed (TDD 33.25). A file that
/// is there is left as it is.
pub(crate) fn save_a_new_session(app: &gtk::Application) {
    if sessions::current().is_none() || crate::session::is_saved() {
        return;
    }
    let window = app
        .windows()
        .into_iter()
        .find_map(|w| w.downcast::<ApplicationWindow>().ok());
    if let Some(window) = window {
        persist_all_windows_session(&window);
    }
}

/// Snapshot every currently-open, registered window (`closing` included — it is
/// still fully alive at this point in `close-request`, before `destroy`) into a
/// [`crate::session::Session`] and persist it (TDD 7.2).
///
/// Every window-scoped value — geometry, zoom, and chrome visibility — is read
/// from the window it belongs to, inside the loop below. `closing` is used ONLY
/// to reach the `GtkApplication` (and hence the full window set); it has no
/// privileged say over any value. It used to supply the chrome for the whole
/// session under a "last window to touch it wins" rule, which silently discarded
/// a toggle made in any OTHER window: hide the toolbar in one window, then close
/// a different window whose toolbar was showing, and the session recorded
/// "showing" for everyone.
pub(crate) fn persist_all_windows_session(closing: &ApplicationWindow) {
    if let Some(app) = closing.application() {
        crate::session::save(&open_session(&app));
    }
}

/// The session as it is open now: every window of `app` that shows documents, and the
/// application-wide settings.
pub(crate) fn open_session(app: &gtk::Application) -> crate::session::Session {
    let windows: Vec<crate::session::WindowSession> = app
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast::<ApplicationWindow>().ok())
        .filter_map(|w| {
            let chrome = winstate::chrome(&w)?;
            let tabs_state = tabs_in_strip_order(&w, &chrome);
            if tabs_state.is_empty() {
                return None;
            }
            let active_id = state(&w).map(|st| st.id);
            let active_tab = tabs_state
                .iter()
                .position(|t| Some(t.id) == active_id)
                .unwrap_or(0);
            Some(crate::session::WindowSession {
                place: window_place(&w),
                zoom_level: chrome.zoom_level.get(),
                active_tab,
                // THIS window's own chrome, off its own `win.*` toggles — the
                // same reader `window::inherit_from` seeds a new window with, so
                // the value that gets persisted and the value that gets
                // inherited can never drift apart.
                chrome: crate::window::read_window_chrome(&w),
                tabs: tabs_state
                    .iter()
                    .map(|t| crate::session::TabSession {
                        path: t.path.borrow().clone(),
                        // Persisted so a restored tab can be matched to the swap file
                        // holding its unsaved content. Advisory only: the swap file's
                        // own header is authoritative, so a session that loses this
                        // costs a recovered tab its placement, never its content
                        // (`swapfile`'s self-sufficiency principle).
                        doc_id: Some(t.doc_id().as_str().to_string()),
                        view_mode: t.view_mode.get(),
                        show_unsafe_images: t.allow_unsafe_images.get(),
                        find_history: t.find_history.borrow().clone(),
                        replace_history: t.replace_history.borrow().clone(),
                        find_options: t.find_options.get(),
                    })
                    .collect(),
            })
        })
        .collect();

    // App-wide, off the `app.split-*` actions' own state — one value, no "which
    // window's?" question (TDD 7.3).
    let crate::window::arrangement::SplitArrangement { swapped, vertical } =
        crate::window::arrangement::current(app);
    // App-wide for the same reason and on the same mechanism — off the
    // `app.show-toolbar` / `app.show-tbtn-<id>` states (TDD 9.22).
    let crate::window::toolbarchrome::ToolbarLayout {
        shown: toolbar_shown,
        sections: toolbar_sections,
    } = crate::window::toolbarchrome::current(app);
    // The saved values, not this process's: the choice is written when it is made
    // (`app::spellmenu`), and another process sharing this session may have made the last.
    let crate::session::Session {
        spell_check,
        spell_language,
        updates,
        ..
    } = crate::session::load();
    crate::session::Session {
        split_swap: swapped,
        split_vertical: vertical,
        show_toolbar: toolbar_shown,
        toolbar_sections,
        // Genuinely app-wide, and read straight off the live active theme rather
        // than off any window's action state: the theme is one app-wide CSS
        // provider, so there is exactly one value and no "which window's?"
        // question to answer (TDD 18.12).
        preview_theme: crate::theme::active().id.clone(),
        // The READER'S raw choice off `app.play-animations`'s own state — never the
        // effective (system "reduce animations"-adjusted) value, which is
        // recomputed live from `gtk-enable-animations` on every launch instead of
        // being persisted (TDD 27.7). `app` here is the same `GtkApplication` every
        // window shares, so — like `preview_theme` above — there is exactly one
        // value and no "which window's?" question to answer.
        play_animations: crate::animation::policy::reader_choice(app),
        spell_check,
        spell_language,
        // App-wide, like the theme: one memory for every window (TDD 1.12).
        last_dialog_dir: crate::app::last_dialog_dir(),
        updates,
        windows,
    }
}

/// `window`'s tabs in VISUAL strip order, which is what a session must record (TDD 15.10):
/// the registry's own order is insertion order and diverges from the strip the moment a
/// tab is dragged (GTK4Rs/AP-74), so persisting it restored the pre-drag order. A tab the
/// strip does not list (not expected) is kept after the listed ones rather than dropped,
/// so no document is lost from the session by an ordering disagreement.
fn tabs_in_strip_order(
    window: &ApplicationWindow,
    chrome: &winstate::WindowChrome,
) -> Vec<Rc<winstate::TabState>> {
    let mut remaining = winstate::tabs_for_window(window);
    let mut ordered = Vec::with_capacity(remaining.len());
    for content in chrome.tabs.ordered_contents() {
        if let Some(at) = remaining.iter().position(|t| t.content_box == content) {
            ordered.push(remaining.remove(at));
        }
    }
    ordered.extend(remaining);
    ordered
}

/// `window`'s place on the desktop as it is NOW, for the session (`winplace`): the
/// size it returns to rather than its allocation, its states, and on X11 where it is.
/// A window with no usable size yet (never mapped) records the configured default.
fn window_place(window: &ApplicationWindow) -> winplace::Place {
    let mut place = winplace::capture(window);
    if place.width <= 0 {
        place.width = config().window.width;
    }
    if place.height <= 0 {
        place.height = config().window.height;
    }
    place
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod tests {
    use super::*;
    use crate::animation::policy::EnableAnimationsGuard;

    /// TDD 33.25. Mutations: nothing saved; a file that is there written over; the
    /// everyday session saved too.
    #[gtktest::test]
    fn a_session_open_for_the_first_time_is_listed_under_the_name_as_typed() {
        let state = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(state.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app(
                "com.extollit.scribobulate.integrationtest.firstsave",
            );
            crate::window::new_window(&app, "IT-firstsave", "text\n", None);
            let folder = sessions::statehome::app_state_directory().unwrap();

            save_a_new_session(&app);
            assert!(!crate::session::is_saved(), "the everyday session");

            sessions::current::testing::as_session("Vet Notes", || {
                save_a_new_session(&app);
                let listed = sessions::store::list(&folder).unwrap();
                let names: Vec<_> = listed.iter().map(|s| s.name.shown()).collect();
                assert_eq!(names, ["Vet Notes"]);

                let file = sessions::store::folder(&folder, sessions::current().unwrap())
                    .join("session.toml");
                std::fs::write(&file, "not ours to change").unwrap();
                save_a_new_session(&app);
                assert_eq!(
                    std::fs::read_to_string(&file).unwrap(),
                    "not ours to change"
                );
            });
        });
    }

    /// TDD 8.20b: a window waiting for an export to stop before it closes is on its way
    /// out, as one being asked about is.
    #[gtktest::test]
    fn a_window_waiting_for_an_export_is_on_its_way_out() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = crate::window::testkit::test_app_suffixed("lifecycle.exportclosing");
        let window = crate::window::new_window(&app, "IT", "one", None);
        let chrome = winstate::chrome(&window).expect("chrome");
        assert!(!is_on_its_way_out(&window));
        chrome.after_export.borrow_mut().push(Box::new(|| {}));
        assert!(is_on_its_way_out(&window));
        chrome.after_export.take();
    }

    /// TDD 15.10: a tab dragged to a new place in the strip is saved in that place.
    /// The registry keeps insertion order, so persisting it restored the pre-drag
    /// order. Mutation-checked: reading `tabs_for_window` directly in
    /// `persist_all_windows_session` fails the order assertion.
    #[gtktest::test]
    fn a_dragged_tab_order_is_what_the_session_saves() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed("lifecycle.tabdragorder");
            let window = crate::window::new_window(&app, "IT", "one", None);
            crate::window::create_tab_in_window(&window, "two", None, false, false).expect("tab");
            crate::window::create_tab_in_window(&window, "three", None, false, false).expect("tab");
            let chrome = winstate::chrome(&window).expect("chrome");
            let ids = |w: &ApplicationWindow| -> Vec<String> {
                winstate::tabs_for_window(w)
                    .iter()
                    .map(|t| t.doc_id().as_str().to_string())
                    .collect()
            };
            let inserted = ids(&window);

            // Drag the first tab past the last one.
            let first = chrome.tabs.ordered_contents()[0].clone();
            chrome.tabs.set_dragging(&first, true);
            chrome.tabs.preview_reorder(&first, 100_000.0);
            chrome.tabs.settle_reorder();
            chrome.tabs.set_dragging(&first, false);
            let strip: Vec<String> = chrome
                .tabs
                .ordered_contents()
                .iter()
                .filter_map(winstate::tab_by_content_box)
                .map(|t| t.doc_id().as_str().to_string())
                .collect();
            assert_ne!(
                strip, inserted,
                "precondition: the drag reordered the strip"
            );

            persist_all_windows_session(&window);
            let saved: Vec<String> = crate::session::load().windows[0]
                .tabs
                .iter()
                .filter_map(|t| t.doc_id.clone())
                .collect();
            assert_eq!(saved, strip, "the session records the strip's order");
        });
    }

    /// TDD 27.7's persistence half, pinned at the actual write site: a close/quit
    /// must save the READER'S raw `app.play-animations` choice, never the effective
    /// (system "reduce animations"-adjusted) value. Forcing the two to genuinely
    /// disagree — reader ON, system setting forcing OFF — is the only condition
    /// that can catch a save site that persists the wrong one (a mutation that
    /// swaps `reader_choice` for `current` at the call site above passes every
    /// other test in this file, since they never diverge).
    #[gtktest::test]
    fn persisted_choice_is_the_readers_raw_choice_not_the_effective_state() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let _settings = EnableAnimationsGuard::set(false); // reduce-animations ON

            let app = gtk::Application::new(
                Some("com.extollit.scribobulate.integrationtest.lifecycle.persistchoice"),
                gtk::gio::ApplicationFlags::NON_UNIQUE,
            );
            app.register(gtk::gio::Cancellable::NONE)
                .expect("register before building a window");
            // The same shape `app::appactions::add_play_animations_action` registers
            // (that function is `pub(super)` to `app` and reads the real session — this
            // mirrors its shape without either dependency, matching `animation::policy`'s
            // own `add_bare_action` test helper).
            let action = gtk::gio::SimpleAction::new_stateful(
                crate::animation::policy::ACTION_NAME,
                None,
                &true.to_variant(), // the reader chose ON
            );
            action.connect_change_state(|act, value| {
                let Some(value) = value else { return };
                act.set_state(value);
            });
            app.add_action(&action);

            let window = crate::window::new_window(&app, "IT", "alpha", None);
            persist_all_windows_session(&window);

            assert!(
                crate::session::load().play_animations,
                "the saved field must be the reader's ON choice, not the effective OFF state \
                 the system setting is currently forcing"
            );
        });
    }

    /// TDD 7.3's persistence half, at the write site: a close saves the app-wide
    /// split arrangement once, at the top level, whichever window set it.
    #[gtktest::test]
    fn persisted_split_arrangement_is_the_app_wide_value() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed("persistarrangement");
            let setter = crate::window::new_window(&app, "setter", "# A\n", None);
            let closing = crate::window::new_window(&app, "closing", "# B\n", None);
            change_action_state(&setter, "split-swap", &true.to_variant());
            change_action_state(&setter, "split-orientation", &true.to_variant());

            persist_all_windows_session(&closing);

            let saved = crate::session::load();
            assert!(saved.split_swap && saved.split_vertical);
        });
    }

    /// A window restored into a place, for the place tests below: the shared
    /// construction every window takes, with a place as session restore passes one.
    ///
    /// The init's own size is deliberately one no place here uses, so a size the
    /// tests read back can only have come from the place (`winplace::present`).
    fn window_in_place(app: &gtk::Application, place: winplace::Place) -> ApplicationWindow {
        let init = WindowInit {
            width: 300,
            height: 200,
            place: Some(place),
            ..WindowInit::default()
        };
        build_window(app, "IT", "# A\n", None, &init)
    }

    /// What the session saved for its first window.
    fn saved_place() -> winplace::Place {
        crate::session::load().windows[0].place.clone()
    }

    /// TDD 15.10a: a restored window is at its place when it is first mapped, without
    /// waiting for the window manager to move it there. GTK from 4.19.1 on reads the position
    /// back while it presents and asks for it again, so a move still waiting on the window
    /// manager put the window at 0,0 (`winplace/src/x11.rs`'s header).
    #[gtktest::test]
    fn a_restored_window_is_at_its_position_before_the_window_manager_answers() {
        let _teardown = crate::window::testkit::Teardown::new();
        let monitor = gtk::gdk::Display::default()
            .and_then(|d| d.monitors().item(0))
            .and_downcast::<gtk::gdk::Monitor>()
            .expect("a monitor");
        let corner = monitor.geometry();
        let window = gtk::Window::new();
        let place = winplace::Place {
            width: 400,
            height: 300,
            monitor: monitor.connector().map(Into::into),
            x: Some(100),
            y: Some(80),
            ..winplace::Place::default()
        };
        let origin = winplace::testing::present_to_a_silent_manager(&window, &place);
        let scale = monitor.scale_factor();
        let Some(origin) = origin else {
            eprintln!("SKIPPED [TDD 15.10a position]: needs an X11 display with no window manager");
            return;
        };
        assert_eq!(
            origin,
            ((corner.x() + 100) * scale, (corner.y() + 80) * scale),
            "the X window is at the saved position"
        );
    }

    /// TDD 15.10b: a maximized window saves the size it returns to — its default size —
    /// never its maximized allocation; a save that reads `width()`/`height()` fails here.
    /// With no window manager on a test display nothing grows a maximized window, so the
    /// test grows it the way one would; elsewhere the real one does.
    #[gtktest::test]
    fn a_maximized_window_saves_the_size_it_returns_to_not_its_maximized_size() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed("placemaximized");
            let window = window_in_place(
                &app,
                winplace::Place {
                    width: 700,
                    height: 500,
                    maximized: true,
                    ..winplace::Place::default()
                },
            );
            crate::testpump::until(
                crate::testpump::Clock::Frame,
                "the window to maximize",
                || window.is_maximized(),
            );
            winplace::testing::resize_behind_gtk(&window, 1200, 900);
            crate::testpump::until(crate::testpump::Clock::Frame, "the maximized size", || {
                window.width() > 700 && window.height() > 500
            });

            persist_all_windows_session(&window);

            let saved = saved_place();
            assert!(saved.maximized, "the maximized state is saved");
            assert_eq!(
                (saved.width, saved.height),
                (700, 500),
                "the saved size is the one the window returns to, not its {}x{} allocation",
                window.width(),
                window.height()
            );
        });
    }

    /// TDD 15.10b: a window restored maximized goes back to its saved size when it leaves
    /// maximized through its frame's restore button. On the Windows native frame a window
    /// maximized by `gtk_window_maximize` grew to the work area instead, past the taskbar
    /// (`winplace/src/win32.rs`'s header).
    #[gtktest::test]
    fn a_window_restored_maximized_returns_to_its_saved_size_when_un_maximized() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed("placeunmaximize");
            let window = window_in_place(
                &app,
                winplace::Place {
                    width: 700,
                    height: 500,
                    maximized: true,
                    ..winplace::Place::default()
                },
            );
            assert!(
                settled_state(&window, |w| w.is_maximized()),
                "precondition: the window is restored maximized"
            );
            if !winplace::testing::restore_natively(&window) {
                eprintln!(
                    "SKIPPED [TDD 15.10b un-maximize]: needs the native Windows frame \
                     (GTK_CSD=0)"
                );
                crate::window::testkit::teardown([window], ());
                return;
            }
            let settled = crate::testpump::until_stable(
                crate::testpump::Clock::Frame,
                std::time::Duration::from_secs(3),
                std::time::Duration::from_millis(300),
                || (window.is_maximized(), window.width(), window.height()),
            );
            assert!(settled.converged, "the un-maximized size never settled");
            assert_eq!(
                settled.value,
                Some((false, 700, 500)),
                "leaving maximized returns to the saved size"
            );
        });
    }

    /// The settled reading of `state` for a restored `window`: after it is mapped, and
    /// once it has held still. Read any sooner and it reports what the window ASKED
    /// for — GTK sets the flag on an unmapped window directly — rather than what the
    /// platform did; on macOS that answer arrives up to ~1.6 s after map.
    fn settled_state(window: &ApplicationWindow, state: fn(&ApplicationWindow) -> bool) -> bool {
        crate::testpump::until(crate::testpump::Clock::Frame, "the window to map", || {
            window.is_mapped()
        });
        let settled = crate::testpump::until_stable(
            crate::testpump::Clock::Frame,
            std::time::Duration::from_secs(20),
            std::time::Duration::from_millis(2500),
            || state(window),
        );
        assert!(settled.converged, "the window state never settled");
        settled.value.unwrap_or(false)
    }

    /// Destroy `window`, taking it out of full screen first and waiting for that to
    /// settle. On macOS, AppKit runs its own exit-full-screen transition on a window
    /// closed while full screen and calls back into GDK's surface after GDK has
    /// destroyed it. In a running app the surface outlives that callback; in
    /// this suite the next case starts at once, and on CI the callback has landed on a
    /// FREED surface and crashed the suite. Waiting here keeps that callback inside the
    /// case that caused it, while the surface is still alive.
    fn destroy_settled(window: &ApplicationWindow) {
        if window.is_fullscreen() {
            window.unfullscreen();
            let settled = crate::testpump::until_stable(
                crate::testpump::Clock::Frame,
                std::time::Duration::from_secs(20),
                std::time::Duration::from_millis(2500),
                || window.is_fullscreen(),
            );
            assert!(settled.converged, "leaving full screen never settled");
        }
    }

    /// One restored window, in `place`, and its settled state. One window per test:
    /// on macOS a full-screen window's Space makes a maximized sibling read as not
    /// maximized, so restoring the two together measures that instead.
    fn restored_state(
        suffix: &str,
        place: winplace::Place,
        state: fn(&ApplicationWindow) -> bool,
    ) -> bool {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed(suffix);
            let window = window_in_place(&app, place);
            let on = settled_state(&window, state);
            destroy_settled(&window);
            on
        })
    }

    fn place_640x480() -> winplace::Place {
        winplace::Place {
            width: 640,
            height: 480,
            ..winplace::Place::default()
        }
    }

    /// TDD 15.10b: a window restored maximized comes back maximized.
    #[gtktest::test]
    fn a_window_restored_maximized_comes_back_maximized() {
        let place = winplace::Place {
            maximized: true,
            ..place_640x480()
        };
        assert!(restored_state("placemax", place, |w| w.is_maximized()));
    }

    /// TDD 15.10b: a window restored full screen comes back full screen.
    #[gtktest::test]
    fn a_window_restored_full_screen_comes_back_full_screen() {
        let place = winplace::Place {
            fullscreen: true,
            ..place_640x480()
        };
        assert!(restored_state("placefull", place, |w| w.is_fullscreen()));
    }

    /// TDD 15.10c: capture never makes a full-screen window maximized. AppKit calls a
    /// full-screen window zoomed in its own Space, so the zoom correction must not reach
    /// one (`winplace/src/macos.rs`, `capture`); that guard is pinned here.
    ///
    /// GTK itself reads this window as maximized once it is full screen (MEASURED, GTK
    /// 4.24.1), so a plain capture keeps GTK's bit and never reaches the guard; the
    /// guard is what keeps the misread seam's capture plain. There GTK's bit and
    /// `isZoomed` read false, but the frame remembered when GTK called the window
    /// maximized is still its frame, so without the guard it would be captured maximized.
    #[cfg(target_os = "macos")]
    #[gtktest::test]
    fn a_full_screen_window_is_not_captured_maximized() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed("placefullnotmax");
            let entered = winplace::testing::full_screen_entries().expect("observed on macOS");
            let window = window_in_place(
                &app,
                winplace::Place {
                    fullscreen: true,
                    ..place_640x480()
                },
            );
            // `is_fullscreen` turns true before the transition ends (GTK4Rs/AP-405), and a
            // full-screen window need not be its monitor's size (the notch's band is left
            // out); AppKit's own end-of-transition notification is the event.
            crate::testpump::until(
                crate::testpump::Clock::Frame,
                "AppKit to finish the enter-full-screen transition",
                || winplace::testing::full_screen_entries() > Some(entered),
            );
            assert!(
                window.is_fullscreen(),
                "precondition: the window is full screen"
            );
            let place = winplace::capture(&window);
            assert!(
                place.fullscreen && place.maximized == window.is_maximized(),
                "capture adds nothing to GTK's reading of a full-screen window \
                 (is_maximized = {}): {place:?}",
                window.is_maximized()
            );
            let misread = winplace::testing::capture_misread_as_not_maximized(&window);
            assert!(
                misread.fullscreen && !misread.maximized,
                "under the misread seam the zoom correction does not reach a full-screen window: {misread:?}"
            );
            destroy_settled(&window);
        });
    }

    /// TDD 15.10b: a window restored in neither state comes back in neither, at its
    /// size.
    #[gtktest::test]
    fn a_window_restored_plain_comes_back_plain_at_its_size() {
        assert!(!restored_state("placeplain", place_640x480(), |w| {
            w.is_maximized() || w.is_fullscreen()
        }));
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed("placeplainsize");
            let window = window_in_place(&app, place_640x480());
            assert_eq!(window.default_size(), (640, 480));
        });
    }

    /// TDD 15.10c: a window that is maximized at quit is saved maximized even while
    /// another window's full-screen Space is current, when GDK reads it as not maximized
    /// (`winplace/src/macos/zoom.rs`).
    ///
    /// The misread is driven, not waited for: capture runs with the platform's answer
    /// forced to "not maximized", so the verdict rests on the correction alone and on no
    /// AppKit timing. That AppKit really does misread a zoomed window there is a premise
    /// about the host, checked by hand at each GTK bump (MANUAL-TEST 15.10m). macOS only:
    /// no other platform remembers a frame, and the pure decision
    /// (`winplace/src/geom.rs`, `zoomed_at_capture`) is tested everywhere.
    #[cfg(target_os = "macos")]
    #[gtktest::test]
    fn a_maximized_window_is_saved_maximized_when_the_platform_misreports_it() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed("placemaxmisread");
            let window = window_in_place(&app, place_640x480());
            crate::testpump::until(crate::testpump::Clock::Frame, "the window to map", || {
                window.is_mapped()
            });
            let zoomed = std::rc::Rc::new(std::cell::Cell::new(false));
            window.connect_notify_local(Some("maximized"), {
                let zoomed = zoomed.clone();
                move |w, _| zoomed.set(w.is_maximized())
            });
            window.maximize();
            crate::testpump::until(
                crate::testpump::Clock::Frame,
                "notify::maximized to report the window zoomed",
                || zoomed.get(),
            );
            // AppKit already calls the window zoomed a few points short of its final
            // frame, so the frame remembered at that notify is not yet the final one; the
            // next layout of the surface replaces it (MEASURED: notify at 1718x1018, the
            // final 1728x1022 about 20 ms later, remembered at a layout about 0.75 s on).
            crate::testpump::until(
                crate::testpump::Clock::Frame,
                "the remembered zoomed frame to be the window's frame",
                || winplace::testing::remembered_frame_is_current(&window) == Some(true),
            );
            assert!(
                winplace::testing::capture_misread_as_not_maximized(&window).maximized,
                "a zoomed window AppKit misreports as not zoomed is captured maximized"
            );
            assert!(
                winplace::capture(&window).maximized,
                "and captured maximized when AppKit reads it correctly"
            );
        });
    }

    /// TDD 15.10c: a window maximized and then taken out of maximized is saved plain
    /// when a sibling's full-screen Space is current at quit. The correction above
    /// remembers the frame a window had while zoomed; this is the guard that a window
    /// which has since left that frame does not still read as zoomed. (It is taken out
    /// of maximized before the sibling goes full screen: on macOS a window in another
    /// Space cannot be unzoomed — GDK sends no unzoom for a window it already reads as
    /// unzoomed, and the window is not on screen for a person to unzoom.)
    #[gtktest::test]
    fn a_window_maximized_then_unmaximized_is_saved_plain_beside_a_full_screen_sibling() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed("placeunmaxbesidefull");
            let window = window_in_place(
                &app,
                winplace::Place {
                    maximized: true,
                    ..place_640x480()
                },
            );
            assert!(
                settled_state(&window, |w| w.is_maximized()),
                "precondition: the window is restored maximized"
            );
            window.unmaximize();
            if settled_state(&window, |w| w.is_maximized()) {
                eprintln!(
                    "SKIPPED [TDD 15.10c un-maximize]: nothing on this display takes a \
                     window out of maximized"
                );
                crate::window::testkit::teardown([window], ());
                return;
            }
            let sibling = window_in_place(
                &app,
                winplace::Place {
                    fullscreen: true,
                    ..place_640x480()
                },
            );
            assert!(
                settled_state(&sibling, |w| w.is_fullscreen()),
                "precondition: the sibling is full screen"
            );
            assert!(
                !winplace::capture(&window).maximized,
                "a window no longer maximized is captured plain ({}x{})",
                window.width(),
                window.height()
            );
            crate::window::testkit::teardown([window], ());
            destroy_settled(&sibling);
        });
    }

    /// TDD 15.10b: a size saved, restored and saved again is the same size — repeated
    /// quit-and-relaunch cycles do not drift it.
    #[gtktest::test]
    fn a_windows_size_does_not_drift_across_save_and_restore() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed("placedrift");
            let mut place = winplace::Place {
                width: 913,
                height: 577,
                ..winplace::Place::default()
            };
            for cycle in 0..3 {
                let window = window_in_place(&app, place.clone());
                crate::testpump::until(crate::testpump::Clock::Frame, "the window to map", || {
                    window.is_mapped()
                });
                persist_all_windows_session(&window);
                let saved = saved_place();
                assert_eq!(
                    (saved.width, saved.height),
                    (913, 577),
                    "cycle {cycle} drifted the size"
                );
                place = saved;
                crate::window::testkit::teardown([window], ());
            }
        });
    }

    /// TDD 15.10e: only session restore carries a place. Every other new window —
    /// File ▸ New Window, a tab moved out, an open batch — is built from
    /// `inherit_from`, and opens where the window manager puts it.
    #[gtktest::test]
    fn only_session_restore_carries_a_place() {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = crate::window::testkit::test_app_suffixed("placeonlyrestore");
        let source = crate::window::new_window(&app, "IT", "# A\n", None);
        assert!(WindowInit::default().place.is_none());
        assert!(inherit_from(None).place.is_none());
        assert!(inherit_from(Some(&source)).place.is_none());
    }
}

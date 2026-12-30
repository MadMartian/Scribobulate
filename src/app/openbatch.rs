//! The `GApplication` **open** handler: one invocation's worth of file arguments,
//! turned into at most one new window.
//!
//! Split out of `setup.rs` when the read moved off the main thread (POLICY.md
//! code-style file-size guidance): the handler grew a second half, and the two
//! halves are worth reading as a pair rather than buried among the app-level
//! action wiring.
//!
//! # Read first, then build — and why the split is exactly there
//!
//! [`on_open`] reads every file through [`crate::docio`], which runs the blocking
//! part on GLib's I/O thread pool, and only then calls [`build_opened_batch`] with
//! the results in hand.
//!
//! The alternative — awaiting inside the per-file loop — would have been fewer
//! lines and quietly wrong. The loop carries `target_window` across iterations
//! (every file after the first becomes a tab of the window the first one landed
//! in), and awaiting mid-loop lets the main loop run between iterations, so a
//! second `open` invocation — a second `scribobulate b.md` against the running
//! primary, which is an ordinary thing for a user to do — could interleave its own
//! window targeting with this one's. Files would land in the wrong windows, rarely
//! and unreproducibly.
//!
//! Gathering first keeps every decision that reads or writes `target_window` inside
//! one uninterrupted synchronous pass. Two overlapping batches then serialise
//! naturally: each builds atomically, and the only thing that can vary is which
//! finishes first. The build re-asks "is this file already open?" per document for
//! the same reason: a duplicate decided before the reads cannot see a tab the other
//! batch built while this one was reading.

use super::open::{
    attach_file_backing, find_open_tab_for_path, find_reusable_blank_tab, focus_tab,
    load_source_into_window,
};
use crate::docio::LoadedDoc;
use crate::window::{new_window_for_opened, start_deferred_prerender_pump};
use crate::winstate::state;
use gtk::prelude::*;
use gtk::{Application, ApplicationWindow};

/// GApplication `open`: one invocation (glob-expanded or explicit multiple paths
/// alike) opens AT MOST ONE new window, with every specified file that isn't
/// already open elsewhere landing as a tab in that one window.
pub(super) fn on_open(app: &Application, files: &[gtk::gio::File], hint: &str) {
    #[cfg(target_os = "macos")]
    if crate::platform::mac::launchevents::belongs_to_the_everyday_session() {
        pass_on(app, files, hint, |paths, not_opened| {
            sessions::manager::open_in_everyday_session(paths, not_opened);
        });
        return;
    }
    open_here(app, files, hint);
}

/// Give `files` to `pass`, which opens them in another session, and open them in this one
/// if it calls back that it could not: better in the wrong session than nowhere.
///
/// The application is held until that is known, in case its last window closes meanwhile.
#[cfg(target_os = "macos")]
fn pass_on(
    app: &Application,
    files: &[gtk::gio::File],
    hint: &str,
    pass: impl FnOnce(&[std::path::PathBuf], Box<dyn FnOnce()>),
) {
    let paths: Vec<_> = files.iter().filter_map(gtk::gio::File::path).collect();
    let (hold, app) = (app.hold(), app.clone());
    let (files, hint) = (files.to_vec(), hint.to_owned());
    let not_opened = move || {
        let _hold = hold;
        log::warn!(
            "opening {} document(s) in this session instead",
            files.len()
        );
        open_here(&app, &files, &hint);
    };
    pass(&paths, Box::new(not_opened));
}

/// Open `files` in this session.
fn open_here(app: &Application, files: &[gtk::gio::File], hint: &str) {
    // Claimed BEFORE any window is created, and before the first await — every line
    // below can create a window, and the reads further down hand the main loop back to
    // GTK, which is where a second launch arrives. Counting windows here used to answer
    // the question and no longer does; `coldstart::claim` carries why.
    //
    // Claimed even on the early return below (every named file is already open). That
    // path cannot be a genuine cold start — a file can only be already open if a window
    // exists — so the claim it consumes was not one recovery was owed.
    let cold_start = super::coldstart::claim();
    // Operator decision: one
    // `open` invocation — glob-expanded or explicit multiple paths alike —
    // opens AT MOST ONE new window, with every specified file that isn't
    // already open elsewhere landing as a tab in that one window. First
    // pass: split into "already open somewhere" (just focus that tab,
    // TDD 8.2/15.16 — scans every tab of every window, not just each
    // window's active one) and "needs opening".
    let mut to_open: Vec<gtk::gio::File> = Vec::new();
    // File patterns no shell expanded that matched nothing (TDD 8.18): not files to
    // create, but something the window says. Kept in argv by `argglob` for this.
    let mut unmatched: Vec<String> = Vec::new();
    let mut focused_any = false;
    for f in files {
        if let Some(p) = f.path() {
            if super::argglob::is_unmatched_pattern(&p) {
                unmatched.push(display_pattern(&p));
                continue;
            }
            if let Some((win, tab)) = find_open_tab_for_path(app, &p) {
                focus_tab(&win, &tab);
                raise_if_forwarded(&win, hint, cold_start);
                note_asked_for(&win, hint);
                focused_any = true;
                continue;
            }
            // ...and against the files THIS invocation has already accepted. The check
            // above answers "is it open?", which is a different question and leaves
            // one invocation naming a file twice opening it twice — two tabs on one
            // document, each with its own baseline, monitor and swapfile. It is not a
            // contrived input: this handler's own doc comment gives overlapping globs
            // as the ordinary case (`docs/*.md sdd/*.md` over a symlinked tree), and a
            // shell expands them without deduplicating.
            //
            // Same predicate as the open-tab scan, so two spellings of one path are
            // one file here exactly as they are there.
            if to_open
                .iter()
                .filter_map(gtk::gio::File::path)
                .any(|seen| super::open::paths_refer_to_same_file(&seen, &p))
            {
                continue;
            }
        }
        to_open.push(f.clone());
    }
    if to_open.is_empty() {
        if !unmatched.is_empty() {
            if focused_any {
                report_unmatched(app, &unmatched);
            } else {
                // Every name was a pattern that matched nothing: what a launch naming
                // nothing does, and then the notice.
                super::setup::bare_launch(app, cold_start, move |app| {
                    report_unmatched(app, &unmatched)
                });
            }
        }
        return;
    }

    // A `GApplication` holds itself alive for the duration of the `open` emission and
    // releases immediately afterwards; with the build deferred past that point, a
    // launch that creates the process's FIRST window would drop the use count to zero
    // and quit before the window existed. The guard is the sanctioned way to say "not
    // finished yet" and is dropped when the block completes.
    let hold = app.hold();
    let app = app.clone();
    let hint = hint.to_owned();
    // A separate copy that had the saved windows stops remembering them now (TDD 8.5), so
    // they come back beside the files, and no bare launch is owed them as well.
    let owes_windows = cold_start && crate::session::lent::take_back();
    if cold_start && !owes_windows {
        super::coldstart::note_open_cold_start();
    }
    // File ▸ Open is a gesture the user made FROM the active window, so a slow mount must
    // say so there (TDD 1.4e); a CLI or D-Bus batch has no window to speak in. Captured
    // against that window's own stack and retracted by `Drop` once the reads end, on every
    // path (Status-notice CAM row 6).
    let busy = busy_notice_for(&app, &hint);
    // Whose consent to unsafe images a file opened from File ▸ Open carries on (TDD 14.11).
    // Asked now, unlike where the tabs go: by the time a slow read lands another document can
    // be in front, whose consent was never given for this one.
    let allow_unsafe = app
        .active_window()
        .and_then(|w| w.downcast::<ApplicationWindow>().ok())
        .and_then(|w| state(&w))
        .is_some_and(|st| st.allow_unsafe_images.get());
    gtk::glib::MainContext::default().spawn_local(async move {
        let _hold = hold;
        let mut docs = Vec::with_capacity(to_open.len());
        for f in &to_open {
            docs.push(crate::docio::read_document(f.path().as_deref()).await);
        }
        drop(busy);
        let batch = Batch {
            hint: &hint,
            cold_start,
            owes_windows,
            allow_unsafe,
        };
        build_opened_batch(&app, docs, batch).await;
        report_unmatched(&app, &unmatched);
        #[cfg(test)]
        BATCHES_BUILT.with(|n| n.set(n.get() + 1));
    });
}

/// File ▸ Open, from the answer its chooser gives.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn open_interactively_for_test(app: &Application, file: gtk::gio::File) {
    on_open(app, &[file], INTERACTIVE_HINT);
}

/// Say, in the window in front, which file patterns matched nothing (TDD 8.18).
fn report_unmatched(app: &Application, patterns: &[String]) {
    if patterns.is_empty() {
        return;
    }
    if let Some(window) = super::setup::front_window(app) {
        crate::window::show_unmatched_patterns_notice(&window, patterns);
    }
}

/// A pattern as the notice names it: home spelled `~`, the rest as resolved.
fn display_pattern(path: &std::path::Path) -> String {
    match path.strip_prefix(gtk::glib::home_dir()) {
        Ok(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// The `open` hint File ▸ Open passes, which marks a batch as the user acting from a window.
pub(super) const INTERACTIVE_HINT: &str = "interactive";

/// Bring `window` to the front when its file came from a second launch (TDD 8.2).
fn raise_if_forwarded(window: &ApplicationWindow, hint: &str, cold_start: bool) {
    if is_forwarded(hint, cold_start) {
        crate::platform::raise_for_second_launch(window);
    }
}

/// Say where a launch's file was answered, for a restore that is still under way. File ▸ Open
/// is no launch.
fn note_asked_for(window: &ApplicationWindow, hint: &str) {
    if hint != INTERACTIVE_HINT {
        super::startfront::asked_for(window);
    }
}

/// Did a second launch hand this batch over? Not File ▸ Open, made from a window already
/// in front, nor the launch that started this process, whose own first window the platform
/// puts there.
fn is_forwarded(hint: &str, cold_start: bool) -> bool {
    hint != INTERACTIVE_HINT && !cold_start
}

/// The "Opening…" notice for an interactive open, armed on the active window's footer;
/// `None` for any other hint, or when no document window is active.
fn busy_notice_for(app: &Application, hint: &str) -> Option<crate::winstate::BusyNotice> {
    if hint != INTERACTIVE_HINT {
        return None;
    }
    let window = app.active_window()?.downcast::<ApplicationWindow>().ok()?;
    let chrome = crate::winstate::chrome(&window)?;
    Some(crate::winstate::BusyNotice::arm(&chrome, "Opening…"))
}

#[cfg(test)]
thread_local! {
    /// How many open batches have finished building on this thread, so a test can wait
    /// for the event that ends a race between two batches rather than for a time.
    pub(crate) static BATCHES_BUILT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// What an `open` was, as decided when it arrived.
struct Batch<'a> {
    hint: &'a str,
    cold_start: bool,
    /// The saved windows are still to be brought back, beside these files (TDD 8.5).
    owes_windows: bool,
    /// The consent to unsafe images that a file opened from File ▸ Open carries on.
    allow_unsafe: bool,
}

/// Turn already-read documents into windows and tabs. Runs to completion without
/// yielding to the main loop — see this module's doc comment for why that is the
/// load-bearing property rather than an implementation detail.
async fn build_opened_batch(app: &Application, docs: Vec<LoadedDoc>, batch: Batch<'_>) {
    let Batch {
        hint,
        cold_start,
        owes_windows,
        allow_unsafe,
    } = batch;
    // Interactive File ▸ Open (the dialog's response handler passes the
    // "interactive" hint) always targets whichever window is currently
    // active — the user explicitly invoked Open FROM that window, so the
    // file always lands as a tab of it (reusing a blank tab in place if
    // one exists, else added as a genuinely new tab below); it never
    // spawns a separate window merely because no tab happened to be
    // blank (TDD 1.2). A CLI/D-Bus batch launch has no such "the user
    // is working in window W" context, so it keeps the narrower
    // TDD 1.5/1.6/15.15 rule: reuse the active window ONLY if one of its
    // tabs is blank, otherwise group the whole batch into one brand-new
    // window instead of barging into whatever happens to be focused.
    // Neither takes a window that is being closed (TDD 8.20b).
    //
    // Both are resolved HERE, after the reads, deliberately: "which window is
    // active" and "does it still have a blank tab" are questions about the moment
    // the tabs are actually built, and a value captured before the read could name a
    // window the user has since closed or a tab they have since typed into.
    let interactive = hint == INTERACTIVE_HINT;
    let active_window = app
        .active_window()
        .and_then(|w| w.downcast::<ApplicationWindow>().ok());
    let reuse_target = active_window
        .clone()
        .filter(|win| !crate::window::is_on_its_way_out(win))
        .filter(|win| interactive || find_reusable_blank_tab(win).is_some());

    // Every file after the first becomes an additional tab of the SAME
    // window the first file landed in (`target_window`), rather than each
    // getting its own window.
    let mut target_window: Option<ApplicationWindow> = None;

    for doc in docs {
        let LoadedDoc {
            title,
            source,
            backing,
            never_on_disk,
        } = doc;

        // **Already open? Asked again here, after the reads.** `on_open` asks before
        // it reads, but a second `open` naming the same file can arrive while this
        // batch is awaiting its reads, pass that check (nothing is open yet) and read
        // the file too. Whichever batch builds second finds the first one's tab here
        // and focuses it, so one document never gets two tabs, each with its own
        // baseline, monitor and swapfile. Nothing below yields, so the answer stays
        // true for the rest of this pass.
        if let Some((win, tab)) = backing
            .as_deref()
            .and_then(|p| find_open_tab_for_path(app, p))
        {
            focus_tab(&win, &tab);
            raise_if_forwarded(&win, hint, cold_start);
            note_asked_for(&win, hint);
            continue;
        }

        // Each branch yields both the target window AND the specific tab
        // this iteration produced. The tab is resolved explicitly (by id
        // for a deferred background tab) rather than via `state(&window)`
        // afterwards, because a deferred tab is intentionally NOT the active
        // one — the old "whichever tab is active" shortcut would attach this
        // file's monitor to the wrong (still-active first) tab.
        let (window, tab) = if let Some(win) = target_window.clone() {
            let allow_unsafe = state(&win)
                .map(|st| st.allow_unsafe_images.get())
                .unwrap_or(false);
            // Every file after the first is added in the BACKGROUND
            // (`defer = true`): its preview is rendered lazily on first
            // activation and it is NOT switched to, so opening a large glob
            // (`docs/*.md sdd/*.md`) renders only the first, visible tab up
            // front instead of all N. The first file's tab stays active.
            let tab = crate::window::create_tab_in_window(
                &win,
                &source,
                backing.as_deref(),
                allow_unsafe,
                true,
            )
            .and_then(crate::winstate::tab_by_id);
            (win, tab)
        } else if let Some(win) = reuse_target.clone() {
            // Every tab of the window is considered, not just whichever
            // one is active — if a background tab is the
            // blank one, switch to it now so `load_source_into_window`'s
            // `state(window)` (the active-tab lookup) resolves to it.
            if let Some(blank_tab) = find_reusable_blank_tab(&win) {
                if let Some(chrome) = crate::winstate::chrome(&win) {
                    chrome.tabs.focus_page(&blank_tab.content_box);
                }
                // The window's backing path must be set BEFORE the first
                // preview re-render so `st.doc_dir()` resolves image
                // `src` paths against the document's folder.
                if let Some(p) = backing.clone() {
                    if let Some(st) = state(&win) {
                        *st.path.borrow_mut() = Some(p);
                    }
                }
                load_source_into_window(&win, &source);
            } else {
                // Interactive-only path (a non-interactive reuse_target
                // is always blank, by the filter above): no blank tab to
                // reuse, so add a genuinely new tab instead of spawning a
                // separate window (TDD 1.2). Rendered and switched to
                // eagerly (`defer = false`) — the user explicitly opened it.
                crate::window::create_tab_in_window(
                    &win,
                    &source,
                    backing.as_deref(),
                    allow_unsafe,
                    false,
                );
            }
            // Both reuse sub-branches make their tab the active one, so it
            // is `state(&win)`.
            let tab = state(&win);
            (win, tab)
        } else {
            // Inherit the active window's zoom and chrome (the `winstate`
            // state-scope rule) rather than resetting to
            // 100%/all-shown — see `new_window_from_source`. `active_window` is
            // `None` when there is no window at all (fresh launch), in which case
            // the fresh defaults are correct.
            // Consent goes with a File ▸ Open whose window is being closed; another
            // launch's file was opened from no document.
            let win = new_window_for_opened(
                app,
                &title,
                &source,
                backing.as_deref(),
                active_window.as_ref(),
                interactive && allow_unsafe,
            );
            let tab = state(&win);
            (win, tab)
        };

        // Store the path and start the live-reload monitor for the tab this
        // iteration produced (resolved above) — only for readable / new
        // files. Safe for a background (non-active) tab: `attach_file_backing`
        // only touches window-level actions when the tab IS active, and the
        // monitor's own change handler drives the background badge otherwise.
        if let (Some(p), Some(tab)) = (backing, tab) {
            tab.never_on_disk.set(never_on_disk);
            attach_file_backing(&window, &tab, p);
        }
        target_window = Some(window);
    }
    if let Some(window) = &target_window {
        raise_if_forwarded(window, hint, cold_start);
        note_asked_for(window, hint);
    }
    if owes_windows {
        crate::window::restore_session(app).await;
        // The file that was asked for stays in front of them.
        super::startfront::settle(app);
    }

    // Crash recovery before the pump, exactly as the bare-launch path does — a launch
    // carrying a file argument is the MOST likely way a user reopens the document they
    // just lost, so this is the route that can least afford to skip it.
    super::setup::recover_if_cold_start(app, cold_start).await;

    // Background pre-render: with the window now interactive, warm the deferred
    // (background) tabs' previews one-per-tick so they are ready before the user
    // switches to them — without the eager path's startup freeze. The identical
    // pump session restore uses (`window::restore_session`), so a multi-file
    // `open` and a session restore share one deferral + warming path.
    start_deferred_prerender_pump(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 8.2: only a second launch's files may bring a window to the front.
    #[test]
    fn only_a_second_launch_counts_as_forwarded() {
        assert!(is_forwarded("", false), "a file from Explorer, app running");
        assert!(
            !is_forwarded("", true),
            "the launch that started the process"
        );
        assert!(!is_forwarded(INTERACTIVE_HINT, false), "File > Open");
        assert!(!is_forwarded(INTERACTIVE_HINT, true));
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    /// **File ▸ Open from a slow mount says "Opening…" (TDD 1.4e), and a batch with no
    /// window of its own to speak in stays silent.** The filesystem is made slow in-process
    /// (`docio::slow_io`), which parks the latency on the pool thread where a mount's lands.
    /// Mutation: removing `busy_notice_for`'s call from `on_open` leaves the footer blank.
    #[gtktest::test]
    fn an_interactive_open_from_a_slow_mount_shows_opening() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let doc = dir.path().join("slow.md");
            std::fs::write(&doc, "slow\n").unwrap();
            let app = crate::window::testkit::test_app_suffixed("openbatchbusy");
            let window = crate::window::new_window(&app, "IT", "start\n", None);
            window.present();
            assert!(
                crate::docio::settle(|| app.active_window().is_some()),
                "the window must become the application's active window"
            );
            let ch = crate::winstate::chrome(&window).expect("chrome");
            let file = gtk::gio::File::for_path(&doc);

            let _slow = crate::docio::slow_io(std::time::Duration::from_millis(1500));
            on_open(&app, std::slice::from_ref(&file), INTERACTIVE_HINT);
            assert!(
                crate::docio::settle(|| ch.status.borrow().label_text().contains("Opening")),
                "an Open outstanding past the busy delay must say so"
            );
            assert!(
                crate::docio::settle(|| !ch.status.borrow().label_text().contains("Opening")),
                "and retract when the read ends"
            );
            window.destroy();
        });
    }

    /// **A file launch that takes the session back from a separate copy brings its windows
    /// back too (TDD 8.5)**, because that copy no longer remembers them. Their tabs do not
    /// share the ids that copy files its unsaved work under. Mutations: without
    /// `owes_windows` only the file opens; without `restore_session`'s `is_lent` branch the
    /// tab carries the saved id.
    #[gtktest::test]
    fn a_file_launch_beside_a_separate_copy_brings_back_the_windows_it_borrowed() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let (saved, asked) = (dir.path().join("saved.md"), dir.path().join("asked.md"));
            std::fs::write(&saved, "saved\n").unwrap();
            std::fs::write(&asked, "asked\n").unwrap();
            let borrowed_id = crate::swapfile::DocId::generate();
            crate::session::save(&crate::session::Session {
                windows: vec![crate::session::WindowSession {
                    tabs: vec![crate::session::TabSession {
                        path: Some(saved.clone()),
                        doc_id: Some(borrowed_id.as_str().to_owned()),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            });
            let state_dir = crate::session::state_directory().unwrap();
            let separate_copy = std::fs::File::create(state_dir.join("lent.lock")).unwrap();
            separate_copy.try_lock().unwrap();

            let app = crate::window::testkit::test_app_suffixed("openbatchlent");
            let _cold = crate::app::coldstart::force_for_test(true);
            let built = BATCHES_BUILT.with(std::cell::Cell::get);
            on_open(&app, &[gtk::gio::File::for_path(&asked)], "");
            assert!(crate::docio::settle(|| BATCHES_BUILT
                .with(std::cell::Cell::get)
                > built));
            assert!(find_open_tab_for_path(&app, &asked).is_some());
            let (_, tab) = find_open_tab_for_path(&app, &saved).expect("the saved window");
            assert_ne!(tab.doc_id(), borrowed_id);
        });
    }

    /// **A file pattern that matched nothing is reported in the window, never opened as
    /// a document (TDD 8.18)**, beside a real file that opens as usual. Mutation: without
    /// `is_unmatched_pattern`'s branch the pattern opens as an empty tab and no notice shows.
    #[gtktest::test]
    fn an_unmatched_pattern_is_reported_and_the_real_file_beside_it_opens() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let real = dir.path().join("INTERVIEW.md");
            std::fs::write(&real, "real\n").unwrap();
            let pattern = dir.path().join("sdd").join("*.md");
            let app = crate::window::testkit::test_app_suffixed("openbatchglob");
            let window = crate::window::new_window(&app, "IT", "start\n", None);
            window.present();
            assert!(crate::docio::settle(|| app.active_window().is_some()));
            let files = [
                gtk::gio::File::for_path(&real),
                gtk::gio::File::for_path(&pattern),
            ];
            on_open(&app, &files, "");
            assert!(
                crate::docio::settle(|| find_open_tab_for_path(&app, &real).is_some()),
                "the real file opens"
            );
            assert!(
                crate::docio::settle(|| app.windows().iter().any(|w| {
                    w.downcast_ref::<gtk::ApplicationWindow>()
                        .and_then(crate::winstate::chrome)
                        .is_some_and(|ch| {
                            ch.status.borrow().label_text().contains("No files match")
                        })
                })),
                "the unmatched pattern is reported"
            );
            assert!(
                find_open_tab_for_path(&app, &pattern).is_none(),
                "the pattern is never a tab"
            );
            for w in app.windows() {
                w.destroy();
            }
        });
    }

    /// A launch whose only name was an unmatched pattern still opens a window — the one a
    /// bare launch would — and reports it there.
    #[gtktest::test]
    fn a_launch_naming_only_an_unmatched_pattern_opens_a_window_that_says_so() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let pattern = dir.path().join("*.zz");
            let app = crate::window::testkit::test_app_suffixed("openbatchglobonly");
            let before = app.windows().len();
            on_open(&app, &[gtk::gio::File::for_path(&pattern)], "");
            assert!(
                crate::docio::settle(|| app.windows().len() > before
                    && app.windows().iter().any(|w| {
                        w.downcast_ref::<gtk::ApplicationWindow>()
                            .and_then(crate::winstate::chrome)
                            .is_some_and(|ch| {
                                ch.status.borrow().label_text().contains("No files match")
                            })
                    })),
                "a window opens and reports the pattern"
            );
            assert!(find_open_tab_for_path(&app, &pattern).is_none());
            for w in app.windows() {
                w.destroy();
            }
        });
    }

    /// **A document the everyday session cannot be given opens here, and only then (TDD
    /// 33.16).** Mutations: without `open_here` in `pass_on` the refused one opens nowhere;
    /// with it called outright the accepted one opens twice; without the hold the
    /// application ends with its last window, before the refusal is heard.
    #[cfg(target_os = "macos")]
    #[gtktest::test]
    fn a_document_that_cannot_be_passed_on_opens_in_this_session() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let (kept, passed) = (dir.path().join("kept.md"), dir.path().join("passed.md"));
            for file in [&kept, &passed] {
                std::fs::write(file, "text\n").unwrap();
            }
            let app = crate::window::testkit::test_app_suffixed("openbatchpasson");
            let window = crate::window::new_window(&app, "IT", "start\n", None);
            window.present();
            assert!(crate::docio::settle(|| app.active_window().is_some()));
            let built = BATCHES_BUILT.with(std::cell::Cell::get);

            let file = gtk::gio::File::for_path(&passed);
            pass_on(&app, &[file], "", |paths, _| {
                assert_eq!(paths, std::slice::from_ref(&passed));
            });
            // Refused only later, as when `open` has run and ended.
            let refuse = std::rc::Rc::new(std::cell::RefCell::new(None));
            let keep = refuse.clone();
            let file = gtk::gio::File::for_path(&kept);
            pass_on(&app, &[file], "", move |_, not_opened| {
                keep.replace(Some(not_opened));
            });
            assert_eq!(BATCHES_BUILT.with(std::cell::Cell::get), built);
            let not_opened = refuse.take().expect("what to do when refused");
            // The last window is closed before the refusal comes, as the reader may.
            app.connect_activate(|_| {});
            // Whether the one passed on is open here too, once the refused one is. Said
            // after the run: a test that fails inside a callback ends the whole process.
            let heard = std::rc::Rc::new(std::cell::Cell::new(None));
            let (told, running, file) = (heard.clone(), app.clone(), kept.clone());
            gtk::glib::idle_add_local_once(move || {
                window.destroy();
                let later = std::time::Duration::from_millis(200);
                gtk::glib::timeout_add_local_once(later, move || {
                    not_opened();
                    gtk::glib::timeout_add_local(later, move || {
                        if find_open_tab_for_path(&running, &file).is_none() {
                            return gtk::glib::ControlFlow::Continue;
                        }
                        told.set(Some(find_open_tab_for_path(&running, &passed).is_some()));
                        for w in running.windows() {
                            w.destroy();
                        }
                        gtk::glib::ControlFlow::Break
                    });
                });
            });
            app.run_with_args::<&str>(&[]);
            assert_eq!(heard.get(), Some(false), "the refused document opens here");
            assert_eq!(BATCHES_BUILT.with(std::cell::Cell::get), built + 1);
        });
    }

    #[gtktest::test]
    fn a_non_interactive_open_arms_no_notice() {
        let app = crate::window::testkit::test_app_suffixed("openbatchquiet");
        let window = crate::window::new_window(&app, "IT", "start\n", None);
        window.present();
        assert!(crate::docio::settle(|| app.active_window().is_some()));
        assert!(busy_notice_for(&app, "").is_none());
        assert!(busy_notice_for(&app, INTERACTIVE_HINT).is_some());
        window.destroy();
    }

    /// A window with an untitled document holding text and an untouched empty tab, asked to
    /// quit: the question about the text is up.
    fn quitting_with_an_empty_tab(app: &Application) -> ApplicationWindow {
        let window = crate::window::new_window(app, "IT", "", None);
        state(&window)
            .expect("state")
            .editor_buf
            .set_text("typed\n");
        crate::window::create_tab_in_window(&window, crate::app::WELCOME, None, false, false)
            .expect("the empty tab");
        window.present();
        assert!(crate::docio::settle(
            || app.active_window().as_ref() == Some(window.upcast_ref())
        ));
        crate::window::quit_all_windows(app);
        window
    }

    fn answer_question(window: &ApplicationWindow, answer: gtk::ResponseType) {
        let toplevels = gtk::Window::toplevels();
        (0..toplevels.n_items())
            .filter_map(|i| toplevels.item(i))
            .filter_map(|o| o.downcast::<gtk::MessageDialog>().ok())
            .find(|d| d.transient_for().as_ref() == Some(window.upcast_ref()))
            .expect("a question is up")
            .response(answer);
    }

    fn open_and_wait(app: &Application, path: &std::path::Path, hint: &str) -> ApplicationWindow {
        let built = BATCHES_BUILT.with(std::cell::Cell::get);
        on_open(app, &[gtk::gio::File::for_path(path)], hint);
        assert!(crate::docio::settle(|| BATCHES_BUILT
            .with(std::cell::Cell::get)
            > built));
        find_open_tab_for_path(app, path)
            .expect("the file is open")
            .0
    }

    /// **A document opened while the application is quitting does not go into a window on
    /// its way out (TDD 8.20, 8.20b)**, not into its empty tab (a second launch) nor as a
    /// new tab (File ▸ Open). Mutation: without `is_on_its_way_out` in `build_opened_batch`
    /// the file closes with the quitting window.
    #[gtktest::test]
    fn a_quitting_window_is_not_given_an_opened_file() {
        for (suffix, hint) in [("openquitlaunch", ""), ("openquitdialog", INTERACTIVE_HINT)] {
            let dir = tempfile::tempdir().unwrap();
            crate::session::with_state_home_for_test(dir.path(), || {
                let _teardown = crate::window::testkit::Teardown::new();
                let file = dir.path().join("outside.md");
                std::fs::write(&file, "outside\n").unwrap();
                let app = crate::window::testkit::test_app_suffixed(suffix);
                let _cold = crate::app::coldstart::force_for_test(false);
                let quitting = quitting_with_an_empty_tab(&app);
                crate::window::change_action_state(
                    &quitting,
                    "show-unsafe-images",
                    &true.to_variant(),
                );

                let opened = open_and_wait(&app, &file, hint);
                assert_ne!(opened, quitting, "{suffix}");
                // TDD 14.11: File ▸ Open carries the consent, a second launch has none.
                let consent = find_open_tab_for_path(&app, &file)
                    .map(|(_, tab)| tab.allow_unsafe_images.get());
                assert_eq!(consent, Some(hint == INTERACTIVE_HINT), "{suffix}");

                answer_question(&quitting, gtk::ResponseType::Reject);
                assert!(quitting.application().is_none(), "the quit goes on");
                assert!(find_open_tab_for_path(&app, &file).is_some(), "{suffix}");
            });
        }
    }

    /// TDD 8.20b: a quit that was called off leaves the empty tab as usable as before.
    #[gtktest::test]
    fn after_a_cancelled_quit_the_empty_tab_takes_the_file_again() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let file = dir.path().join("outside.md");
            std::fs::write(&file, "outside\n").unwrap();
            let app = crate::window::testkit::test_app_suffixed("openquitcancel");
            let _cold = crate::app::coldstart::force_for_test(false);
            let window = quitting_with_an_empty_tab(&app);
            let during = dir.path().join("during.md");
            std::fs::write(&during, "during\n").unwrap();
            let other = open_and_wait(&app, &during, "");
            assert_ne!(other, window, "while quitting");
            answer_question(&window, gtk::ResponseType::Cancel);
            // The only window left is the active one. Which of two is, the desktop
            // decides, and a Mac nobody sits at may never give it back.
            other.destroy();
            assert_eq!(app.active_window().as_ref(), Some(window.upcast_ref()));

            assert_eq!(open_and_wait(&app, &file, ""), window);
            assert_eq!(crate::winstate::tab_count(&window), 2, "no tab added");
        });
    }
}

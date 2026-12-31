//! Cross-session persistence of window/tab layout (TDD 7.2).
//!
//! Stored as a tiny TOML file under `$XDG_STATE_HOME/scribobulate/` (state, not
//! config — this is machine-generated UI state, not user configuration). A
//! STANDALONE window close rewrites the whole file from the current set of live
//! windows (`window::lifecycle::persist_all_windows_session`), so the file always
//! reflects "every window still open right before this one closed" — not just the
//! closing window's own state. A COORDINATED quit (`window::quit_all_windows`)
//! instead snapshots all windows ONCE and FREEZES [`save`] (see [`FROZEN`]) while
//! it closes each window in turn, because `app.windows()` shrinks across that
//! sequence and per-close writes would otherwise leave only the last window
//! (GTK4Rs/AP-113, TDD 15.10).
//!
//! ## Schema (v6)
//!
//! One [`Session`] holds the app-wide values — `preview_theme` (one CSS provider),
//! `play_animations`, the split-pane ARRANGEMENT (`split_swap`, `split_vertical`:
//! one app-wide preference since v5, TDD 7.3) and, since v6, the TOOLBAR LAYOUT
//! (`show_toolbar`, `toolbar_sections`: TDD 9.22) — plus a
//! `Vec<WindowSession>`, one per open window:
//! its geometry, its **one shared zoom level** (zoom is a window-level
//! accessibility setting, not a per-tab one — operator
//! decision), its own [`ChromeSession`] (status bar / sidebar visibility — per
//! window, not app-wide), and a `Vec<TabSession>` (path,
//! view mode, unsafe-images toggle) plus which tab was active. No tab content is persisted
//! (only its `path`, if any) — an unsaved untitled tab restores blank, matching
//! `create_tab_in_window`'s own blank-tab convention (`window::restore`).
//!
//! ## Layout of this module
//!
//! | Submodule | Owns |
//! |---|---|
//! | [`schema`] | the structs the file serialises to and from, and the SCOPE each value is held at |
//! | [`migrate`] | reading files written by superseded schema versions |
//! | [`lent`] | the session while a separate copy holds it, and its return to the everyday copy |
//! | [`statedir`] | where the state directory is and how it is created, privately |
//!
//! What stays HERE is the traffic between them: the read/write entry points, the
//! parse that decides which shape a file is, and the save freeze.

mod hold;
pub(crate) mod lent;
mod migrate;
mod schema;
mod statedir;

pub(crate) use hold::{hold_open_lock, may_write};
pub(crate) use schema::{
    sidebar_divider_position, sidebar_split_fraction, ChromeSession, Session, TabSession,
    ToolbarSections, WindowSession,
};
pub(crate) use statedir::state_directory;
#[cfg(test)]
pub(crate) use statedir::with_state_home_for_test;
pub(crate) use support::privatedir::create_state_dir;

use statedir::{session_path, SESSION_FILE};
use std::cell::{Cell, RefCell};

thread_local! {
    /// While the condition it holds is true, [`save`] is a no-op. A coordinated app quit
    /// (`window::quit_all_windows`) snapshots the FULL multi-window session ONCE
    /// while every window is alive, then closes each window in turn — but each
    /// close fires its close-request, whose `persist_all_windows_session` would
    /// otherwise re-`save` a SHRINKING window set (the last window to close would
    /// persist only itself, wiping every other window — TDD 15.10). Freezing after
    /// the upfront snapshot keeps that snapshot intact through the close sequence;
    /// a cancelled close (the user aborts quit) un-freezes so normal per-close
    /// persistence resumes. GTK is single-threaded, so a `thread_local` is app-global.
    ///
    /// INVARIANT (QA L-2) — why the thaw is safe with several dirty windows: a
    /// coordinated quit of N windows, ≥2 of them dirty, leaves several Save/Discard/
    /// Cancel dialogs pending at once while `FROZEN == true`. Only an **abort** thaws
    /// — a Cancel/dismiss, or a Save the user backed out of (`window::save`'s confirm
    /// arms: Accept-but-unsaved and the Cancel branch call [`thaw`]); a
    /// successful Save or a Discard proceeds through the close sequence WITHOUT
    /// thawing, so the freeze holds until the quit either completes (all ITS windows
    /// gone) or is aborted. Completing need not end the process: a file opened from
    /// outside while a prompt was up has a window the quit is not closing (TDD 8.20). The
    /// freeze therefore holds the condition it ends on, rather than a flag that only an
    /// abort clears, which left that process saving nothing for the rest of its life.
    ///
    /// When an abort does thaw, correctness rests on the fact
    /// that `window::lifecycle::persist_all_windows_session` always re-snapshots ALL
    /// still-live windows from `app.windows()` — never just the closing one — so the
    /// resumed per-window `save` re-persists the whole current set, not a shrunk one.
    /// Do NOT change persistence to a single-window write, or thaw on a Save/Discard
    /// while another window of the same quit is still open — either would
    /// reintroduce the TDD-15.10 / GTK4Rs/AP-113 data-loss class this guard exists to
    /// prevent. (Worst case under the current design is bounded: a stale phantom
    /// window restored next launch, never lost edits.)
    static FROZEN: RefCell<Option<Box<dyn Fn() -> bool>>> = const { RefCell::new(None) };

    /// Set in a process started beside a running instance (TDD 8.5, 8.7) —
    /// see [`leave_to_running_instance`].
    static HELD_ELSEWHERE: Cell<bool> = const { Cell::new(false) };
}

/// Leave the saved session to the running instance, which holds its windows, even while
/// frozen: from here on this process does not start from it ([`is_held_elsewhere`]) and
/// [`save`] writes nothing. Otherwise closing this process's one window would replace every
/// window of the other's. Not undone by thawing [`FROZEN`], and [`amend`] still works.
pub(crate) fn leave_to_running_instance() {
    HELD_ELSEWHERE.with(|h| h.set(true));
}

/// Whether another instance holds the saved session — see [`leave_to_running_instance`].
pub(crate) fn is_held_elsewhere() -> bool {
    HELD_ELSEWHERE.with(|h| h.get())
}

/// Undoes [`leave_to_running_instance`], which production never does, when a test ends.
#[cfg(test)]
pub(crate) struct HeldElsewhereGuard;

#[cfg(test)]
impl HeldElsewhereGuard {
    pub(crate) fn set() -> Self {
        leave_to_running_instance();
        Self
    }
}

#[cfg(test)]
impl Drop for HeldElsewhereGuard {
    fn drop(&mut self) {
        HELD_ELSEWHERE.with(|h| h.set(false));
    }
}

/// Freeze session persistence for as long as `quitting` answers true — see [`FROZEN`].
pub(crate) fn freeze_while(quitting: impl Fn() -> bool + 'static) {
    FROZEN.with(|f| *f.borrow_mut() = Some(Box::new(quitting)));
}

/// End a freeze early, because the quit it belongs to was called off — see [`FROZEN`].
pub(crate) fn thaw() {
    FROZEN.with(|f| *f.borrow_mut() = None);
}

/// Whether a coordinated quit is still under way — see [`FROZEN`].
pub(crate) fn is_frozen() -> bool {
    FROZEN.with(|f| f.borrow().as_ref().is_some_and(|quitting| quitting()))
}

/// Parse on-disk TOML text into a [`Session`], transparently migrating older
/// shapes. Split out from [`load`] so the whole decision is unit-testable without
/// touching the filesystem.
///
/// The two arms are the two KINDS of migration, and the split is the only thing
/// this function decides. A v1 file is a wholly different shape and is REPLACED by
/// its migration; every later shape is the current one plus keys that have since
/// moved, so it is parsed normally and then ADDED to. Which superseded versions
/// exist, and what each one relocated, is [`migrate`]'s business alone — a new
/// schema version is added there without touching this.
fn parse(text: &str) -> Session {
    if let Some(session) = migrate::from_v1(text) {
        return session;
    }
    // serde ignores unknown fields, so an older file's now-relocated keys drop here
    // rather than failing the parse (which would discard every window). Recovering
    // them is the next line's job.
    let mut session: Session = toml::from_str(text).unwrap_or_default();
    migrate::apply_superseded(text, &mut session);
    session
}

/// Drop, from windows about to be restored, every tab whose file `is_open` already
/// names, keeping each window's per-tab payload `D` in step with its tabs.
///
/// Reached when a session is restored into a process that already holds documents (a
/// file launch that won the race against a bare one — TDD 8.2a): restoring such a tab
/// would give one document two tabs, each with its own baseline, monitor and swap file.
/// A window left with no tab is dropped, except one that never had any (it restores as
/// one blank window). The active tab keeps pointing at the tab it named, or at the
/// nearest survivor when it was itself dropped.
pub(crate) fn prune_open_tabs<D>(
    windows: Vec<(WindowSession, Vec<D>)>,
    is_open: impl Fn(&std::path::Path) -> bool,
) -> Vec<(WindowSession, Vec<D>)> {
    windows
        .into_iter()
        .filter_map(|(mut ws, docs)| {
            if ws.tabs.is_empty() {
                return Some((ws, docs));
            }
            let keep: Vec<bool> = ws
                .tabs
                .iter()
                .map(|t| !t.path.as_deref().is_some_and(&is_open))
                .collect();
            let kept = keep.iter().filter(|k| **k).count();
            if kept == 0 {
                return None;
            }
            let before_active = keep.iter().take(ws.active_tab).filter(|k| **k).count();
            ws.active_tab = before_active.min(kept - 1);
            let mut flags = keep.iter();
            ws.tabs.retain(|_| *flags.next().unwrap_or(&true));
            let mut flags = keep.iter();
            let docs = docs
                .into_iter()
                .filter(|_| *flags.next().unwrap_or(&true))
                .collect();
            Some((ws, docs))
        })
        .collect()
}

/// Whether there is a session file, of any kind or content. One that cannot be looked
/// for is taken to be there.
pub(crate) fn is_saved() -> bool {
    session_path().is_some_and(|path| {
        !matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    })
}

/// Load the saved session, falling back to defaults when missing or unparseable.
pub(crate) fn load() -> Session {
    let Some(path) = session_path() else {
        return Session::default();
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text),
        Err(_) => Session::default(),
    }
}

/// Change one app-wide setting in the saved session now, leaving the rest as it is on
/// disk. For a choice that must outlive a crash, and that a second process sharing this
/// session must not undo when it quits. Not held back by [`FROZEN`]: it writes back the
/// windows it read, so it cannot shrink the set. A session that has been renamed or deleted
/// is not made anew by it.
pub(crate) fn amend(change: impl FnOnce(&mut Session)) {
    // One that has become another's is amended as any that is another's.
    if !(may_write() || is_held_elsewhere()) || is_gone() {
        return;
    }
    let mut session = load();
    change(&mut session);
    write(&session);
}

/// Whether the session this process was started beside is there no more.
fn is_gone() -> bool {
    is_held_elsewhere()
        && sessions::current().is_some()
        && state_directory().is_some_and(|folder| {
            !folder.join(SESSION_FILE).exists() && !sessions::lock::is_open(&folder).unwrap_or(true)
        })
}

/// Whether a separate copy works in the session this process keeps: one that had borrowed it
/// and still runs, or one with unsaved work there.
pub(crate) fn is_worked_in_elsewhere() -> bool {
    lent::is_lent()
        || state_directory().is_some_and(|folder| sessions::contents::is_shared(&folder))
}

/// A document was saved to `path`. Outside a quit there is nothing to do, because the
/// session is saved as each window closes; but a quit saved it before asking about unsaved
/// changes, when the untitled document it is now saving had no file (TDD 15.10g).
pub(crate) fn note_saved_as(doc_id: &str, path: &std::path::Path) {
    if !is_frozen() || is_held_elsewhere() {
        return;
    }
    amend(|session| {
        let mut tabs = session.windows.iter_mut().flat_map(|w| &mut w.tabs);
        if let Some(tab) = tabs.find(|t| t.doc_id.as_deref() == Some(doc_id)) {
            tab.path = Some(path.to_path_buf());
        }
    });
}

/// Persist the session (best effort — a write failure is non-fatal, but is
/// now logged rather than silently swallowed, QA round-1 L1: a permissions or
/// full-disk problem used to fail invisibly, leaving no trace for a future bug
/// report to grep). Written via `atomic_io::write_atomic` (QA round-1 M4):
/// `fs::write` truncates then streams, so a crash mid-write left a truncated
/// file that `parse` then reads as a legacy v1 file and migrates to a single
/// default window — every other window's saved layout silently gone.
/// write-temp-then-rename makes that torn-write window impossible.
pub(crate) fn save(session: &Session) {
    // Suppressed during a coordinated quit's window-close sequence so the upfront
    // full-session snapshot is not overwritten by a shrinking set (see [`FROZEN`]).
    if is_frozen() {
        return;
    }
    lent::notice_return();
    if is_held_elsewhere() {
        log::info!("session not saved: another instance holds it");
        return;
    }
    if may_write() {
        write(session);
    }
}

/// Whether `[updates]` is to be left out of what is written: the session manager has its
/// record. Kept past that, an answer since withdrawn would be obeyed by an older version.
/// The Manager takes over the everyday session's alone; a named session's goes the same
/// way.
fn is_recorded_elsewhere(session: &Session) -> bool {
    session.updates.is_some()
        && sessions::statehome::app_state_directory()
            .is_some_and(|folder| folder.join(sessions::statehome::UPDATE_RECORD).is_file())
}

fn write(session: &Session) {
    let Some(folder) = state_directory() else {
        return;
    };
    if let Err(e) = write_to(&folder, sessions::current(), session) {
        log::warn!(
            "session::save: could not write in {}: {e}",
            folder.display()
        );
        return;
    }
    hold::note_written();
}

/// Write `session` as that of `name`, whose state folder is `folder`: this process's own, or
/// the one it is about to become or has just left.
pub(crate) fn write_to(
    folder: &std::path::Path,
    name: Option<&sessions::SessionName>,
    session: &Session,
) -> std::io::Result<()> {
    let without;
    let session = if is_recorded_elsewhere(session) {
        without = Session {
            updates: None,
            ..session.clone()
        };
        &without
    } else {
        session
    };
    // TEST BUILDS ONLY — never compiled into the shipped app.
    //
    // A test must never write the *real* state directory. The integration tests
    // close real windows, which runs `window::lifecycle::persist_all_windows_session`
    // → here, and the path below resolves `XDG_STATE_HOME` live from the environment
    // — so with no override this overwrites the tester's own `session.toml` (their
    // open tabs, window geometry, theme) with whatever the test happened to build.
    // Measured, not theorised.
    //
    // `.cargo/config.toml`'s `[env]` supplies a scratch directory and is the primary
    // defence, but it only covers what Cargo launches. This assertion is the backstop
    // for what it cannot reach: the test binary run directly, an IDE/rust-analyzer
    // runner that bypasses Cargo's config, a CI step that scrubs the environment, or
    // a future edit to that config by someone who does not know what the line guards.
    // Hence the guard lives in the function that does the damage rather than in the
    // callers — there is no test seam on the production path, so a per-test override
    // would have to be remembered by every future window test, and forgetting it
    // fails silently AND destructively (the GTK4Rs/AP-108 shape).
    //
    // It converts that failure into a loud, harmless one. It cannot fire under the
    // normal `cargo test` route, where `[env]` always sets the variable. Scope note:
    // `#[cfg(test)]` covers the in-crate suite (unit + the `gtk-integration-tests`
    // modules), which is where the leak was; a `harness = false` target that does not
    // re-declare the module tree compiles `src/` without `cfg(test)` and so is not
    // covered — such a target must set `XDG_STATE_HOME` itself.
    #[cfg(test)]
    assert!(
        std::env::var_os("XDG_STATE_HOME").is_some(),
        "session::save reached in a test with no XDG_STATE_HOME override — this \
         would overwrite the developer's real session.toml. Run the suite through \
         Cargo so .cargo/config.toml's [env] applies, or set XDG_STATE_HOME to a \
         scratch directory (see session::with_state_home_for_test)."
    );

    // Through the one seam, so `session.toml` lands inside a private directory —
    // it records the paths of every open document.
    create_state_dir(folder)?;
    let text = toml::to_string(session).map_err(std::io::Error::other)?;
    support::atomic_io::write_atomic(&folder.join(SESSION_FILE), &named(text, name))
        .map_err(std::io::Error::other)
}

/// `text`, a session serialized, with a named session's name as typed ahead of it, for
/// whoever lists the sessions on disk (`sessions::store`). A top-level key, so it must
/// come before the first table; [`parse`] ignores it, as an older version does.
fn named(text: String, name: Option<&sessions::SessionName>) -> String {
    match name {
        Some(name) => sessions::store::name_line(name) + &text,
        None => text,
    }
}

/// Once this process holds its session's lock, see that a Manager runs and looks at it, and
/// join it: at startup.
/// A guest and a separate copy hold no session of their own, and start none.
pub(crate) fn tell_the_manager() {
    if is_held_elsewhere() || lent::is_ours() {
        return;
    }
    // Starting it waits for no answer; at idle, so that no window or file waits on it.
    crate::app::managerlink::await_the_lock();
    sessions::lock::once_held(crate::app::managerlink::start_manager_and_join);
}

// Serialize tests (in THIS module and any other, e.g. a `gtk-integration-tests`
// module elsewhere) that mutate the process-global `XDG_STATE_HOME`: Rust runs
// tests on parallel (and, for the same worker pool, potentially reused) threads
// and the environment is shared, so concurrent set/remove would flake. Crate-
// visible so every test that needs a scratch session directory shares this ONE
// lock rather than each introducing its own (which would not actually
// serialize against each other).

#[cfg(test)]
mod tests {
    use super::*;
    use schema::sample_session;
    use statedir::with_state_home_for_test as with_state_home;

    /// TDD 33.7: a start puts back a session that a crash left half replaced, before it reads
    /// anything, but only once the session is its own. Mutations: not settled at a start;
    /// settled whoever holds the lock.
    #[test]
    fn a_start_settles_what_a_crash_left_of_a_save_as() {
        let dir = tempfile::tempdir().unwrap();
        with_state_home(dir.path(), || {
            let folder = state_directory().unwrap();
            let aside = folder.join("save-as.undo");
            std::fs::create_dir_all(&aside).unwrap();
            let themed = |name: &str| Session {
                preview_theme: name.to_owned(),
                ..Session::default()
            };
            write_to(&aside, None, &themed("closed")).unwrap();
            write_to(&folder, None, &themed("new")).unwrap();
            let other = sessions::lock::SessionLock::claim(&folder).unwrap();
            hold_open_lock();
            assert_eq!(load().preview_theme, "new", "another process has it");
            std::mem::drop(other);
            hold_open_lock();
            assert_eq!(load().preview_theme, "closed");
            assert!(!aside.exists());
            sessions::lock::release();
        });
    }

    /// Every file and folder under `root`, with each file's bytes, in a stable order.
    fn tree(root: &std::path::Path) -> Vec<(std::path::PathBuf, Option<Vec<u8>>)> {
        let mut out = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                let rel = path.strip_prefix(root).unwrap().to_path_buf();
                if path.is_dir() {
                    out.push((rel, None));
                    pending.push(path);
                } else {
                    out.push((rel, Some(std::fs::read(&path).unwrap())));
                }
            }
        }
        out.sort();
        out
    }

    /// TDD 8.13: the default instance's state work never reaches into `instances/`.
    /// Each file planted there has the name of one the default instance itself reads,
    /// writes, rotates or prunes at its own level, so a lookup that strayed one folder
    /// down would find a target.
    #[test]
    fn the_default_instance_leaves_the_named_instances_folder_alone() {
        let dir = tempfile::tempdir().unwrap();
        with_state_home(dir.path(), || {
            // Spelled out, not asked of `state_directory`: the lookup is part of what
            // is under test, and a test that took its paths from it would follow it
            // anywhere (mutation-tested: with the default instance's folder moved into
            // `instances/`, a version reading the paths back stayed green).
            let state = dir.path().join("scribobulate");
            assert_eq!(state_directory(), Some(state.clone()), "TDD 8.15");
            let instances = state.join("instances");
            let named = instances.join("work");
            let swap = crate::swapfile::swap_directory().unwrap();
            std::fs::create_dir_all(named.join(swap.file_name().unwrap())).unwrap();
            for name in [
                "session.toml",
                "scribobulate.log",
                "crash-20260101T000000Z-1.log",
                "crash-last-seen",
            ] {
                std::fs::write(named.join(name), format!("named {name}")).unwrap();
            }
            let before = tree(&instances);

            save(&sample_session());
            save(&Session::default());
            assert_eq!(load(), Session::default());
            support::forensics::report::announce_unread_report(&state);

            assert_eq!(tree(&instances), before);
            assert!(
                state.join("session.toml").is_file(),
                "the default instance saves at its own level"
            );
        });
    }

    fn tab(path: Option<&str>) -> TabSession {
        TabSession {
            path: path.map(std::path::PathBuf::from),
            ..TabSession::default()
        }
    }

    fn window(paths: &[Option<&str>], active: usize) -> (WindowSession, Vec<usize>) {
        (
            WindowSession {
                active_tab: active,
                tabs: paths.iter().map(|p| tab(*p)).collect(),
                ..WindowSession::default()
            },
            (0..paths.len()).collect(),
        )
    }

    #[test]
    fn restoring_into_a_process_that_holds_a_file_skips_that_tab_only() {
        let out = prune_open_tabs(
            vec![window(&[Some("/a"), Some("/b"), None, Some("/c")], 3)],
            |p| p == std::path::Path::new("/b"),
        );
        let (ws, docs) = &out[0];
        let paths: Vec<_> = ws.tabs.iter().map(|t| t.path.clone()).collect();
        assert_eq!(
            paths,
            [Some("/a".into()), None, Some("/c".into())],
            "only the open file's tab goes; the untitled one stays"
        );
        assert_eq!(docs, &[0, 2, 3], "each tab keeps its own payload");
        assert_eq!(ws.active_tab, 2, "the active tab still names /c");
    }

    #[test]
    fn a_window_whose_every_tab_is_open_is_dropped_but_a_tabless_one_is_kept() {
        let out = prune_open_tabs(vec![window(&[Some("/a")], 0), window(&[], 0)], |p| {
            p == std::path::Path::new("/a")
        });
        assert_eq!(out.len(), 1);
        assert!(out[0].0.tabs.is_empty());
    }

    #[test]
    fn a_dropped_active_tab_falls_back_to_a_survivor() {
        let out = prune_open_tabs(vec![window(&[Some("/a"), Some("/b")], 1)], |p| {
            p == std::path::Path::new("/b")
        });
        assert_eq!(out[0].0.active_tab, 0);
        let out = prune_open_tabs(vec![window(&[Some("/a"), Some("/b")], 0)], |p| {
            p == std::path::Path::new("/a")
        });
        assert_eq!(out[0].0.active_tab, 0, "index re-based onto the survivor");
        let out = prune_open_tabs(
            vec![window(&[Some("/x"), Some("/a"), Some("/b"), Some("/c")], 1)],
            |p| p == std::path::Path::new("/x"),
        );
        assert_eq!(
            out[0].0.active_tab, 0,
            "an earlier tab going shifts the index of the one that stays active"
        );
    }

    #[test]
    fn save_then_load_round_trips_through_the_filesystem() {
        let dir = tempfile::tempdir().unwrap();
        with_state_home(dir.path(), || {
            let s = sample_session();
            save(&s);
            assert!(
                session_path().unwrap().exists(),
                "save() should create <state>/scribobulate/session.toml"
            );
            assert_eq!(load(), s);
        });
    }

    /// TDD 8.7: a process started beside a frozen instance leaves that one's windows saved.
    #[test]
    fn a_session_another_instance_holds_is_never_saved_over() {
        let dir = tempfile::tempdir().unwrap();
        with_state_home(dir.path(), || {
            let theirs = sample_session();
            save(&theirs);
            let held = super::HeldElsewhereGuard::set();
            save(&Session::default());
            super::freeze_while(|| true);
            super::thaw();
            save(&Session::default());
            assert_eq!(load(), theirs, "thawing does not take the session over");

            super::amend(|session| session.spell_check = !theirs.spell_check);
            assert_eq!(load().spell_check, !theirs.spell_check);
            assert_eq!(load().windows, theirs.windows);

            drop(held);
            save(&Session::default());
            assert_eq!(load(), Session::default());
        });
    }

    #[test]
    fn frozen_save_is_suppressed_and_thaw_restores_it() {
        // TDD 15.10 regression: `quit_all_windows` snapshots all windows once and
        // freezes, so the per-window close sequence's `save`s must NOT overwrite the
        // snapshot with a shrinking set. A frozen save is a no-op; thawing resumes.
        let dir = tempfile::tempdir().unwrap();
        with_state_home(dir.path(), || {
            let full = sample_session();
            save(&full); // the upfront multi-window snapshot
            assert_eq!(load(), full);

            super::freeze_while(|| true);
            // A shrinking single-window write, as the last closing window would attempt.
            let shrunk = Session {
                preview_theme: full.preview_theme.clone(),
                play_animations: full.play_animations,
                split_swap: full.split_swap,
                split_vertical: full.split_vertical,
                show_toolbar: full.show_toolbar,
                spell_check: full.spell_check,
                spell_language: full.spell_language.clone(),
                last_dialog_dir: full.last_dialog_dir.clone(),
                toolbar_sections: full.toolbar_sections,
                updates: full.updates.clone(),
                windows: vec![full.windows[0].clone()],
            };
            save(&shrunk);
            assert_eq!(
                load(),
                full,
                "a frozen save must not overwrite the snapshot"
            );

            super::thaw();
            save(&shrunk);
            assert_eq!(load(), shrunk, "a thawed save persists normally");
        });
    }

    #[test]
    fn load_falls_back_to_default_when_file_missing() {
        let dir = tempfile::tempdir().unwrap();
        with_state_home(dir.path(), || {
            // Nothing written under the fresh state dir → defaults: no windows,
            // so the caller falls back to a single blank welcome window.
            assert!(load().windows.is_empty());
        });
    }

    #[test]
    fn outline_visible_round_trips_through_the_filesystem() {
        // Save/load round-trip, modeled on
        // `save_then_load_round_trips_through_the_filesystem`.
        let dir = tempfile::tempdir().unwrap();
        with_state_home(dir.path(), || {
            let mut s = sample_session();
            s.windows[0].chrome.outline_visible = false;
            save(&s);
            assert!(!load().windows[0].chrome.outline_visible);

            s.windows[0].chrome.outline_visible = true;
            save(&s);
            assert!(load().windows[0].chrome.outline_visible);
        });
    }

    #[test]
    fn two_windows_persist_independent_chrome() {
        // The scope change itself: two windows with different chrome survive a
        // save/load round trip as two different answers, which the app-wide
        // schema could not represent at all.
        let dir = tempfile::tempdir().unwrap();
        with_state_home(dir.path(), || {
            let s = sample_session();
            save(&s);
            let back = load();
            assert!(back.windows[0].chrome.show_statusbar);
            assert!(!back.windows[1].chrome.show_statusbar);
            assert!(!back.windows[0].chrome.outline_visible);
            assert!(back.windows[1].chrome.outline_visible);
        });
    }
}
#[cfg(test)]
mod typed_name_tests {
    use super::*;

    /// TDD 8.21: what is saved for a named session tells whoever lists the sessions its
    /// name as typed, and reads back whole. Mutation: `write` without `named`.
    #[test]
    fn a_saved_named_session_is_listed_under_the_name_as_typed() {
        let home = tempfile::tempdir().unwrap();
        with_state_home_for_test(home.path(), || {
            let app_state = state_directory().expect("a state folder");
            sessions::current::testing::as_session("Vet Notes", || {
                save(&Session {
                    windows: vec![WindowSession {
                        zoom_level: 1.5,
                        ..WindowSession::default()
                    }],
                    ..Session::default()
                });
                assert_eq!(load().windows.first().map(|w| w.zoom_level), Some(1.5));
            });
            let listed: Vec<String> = sessions::store::list(&app_state)
                .expect("listed")
                .into_iter()
                .map(|session| session.name.shown().to_owned())
                .collect();
            assert_eq!(listed, ["Vet Notes"]);
        });
    }
}

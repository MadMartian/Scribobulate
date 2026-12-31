use super::*;
use crate::window::new_window;

/// Pump the main loop until `done` or a 2s bound elapses; reports whether it
/// converged. The snapshot write is genuinely async — GIO dispatches it to a
/// thread pool — so the completion arrives on a later main-context turn and
/// cannot be asserted synchronously. `crate::testpump::until_or_for` under
/// `Clock::Worker` (M31); `2_000 * 1ms` matches this function's old ceiling.
fn pump_until(done: impl FnMut() -> bool) -> bool {
    crate::testpump::until_or_for(
        crate::testpump::Clock::Worker,
        std::time::Duration::from_millis(2_000),
        done,
    )
}

fn swap_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let swap_dir = dir.join("scribobulate").join("swap");
    let Ok(entries) = std::fs::read_dir(swap_dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "swap"))
        .collect()
}

/// The invariant's positive half, end to end through the real widget: editing a
/// buffer must actually put a recoverable snapshot on disk.
///
/// A unit test on `sync_action` proves the decision; only this proves the decision is
/// wired to a live `GtkTextBuffer`, reaches the filesystem, and produces a file the
/// codec can read back. Those are different failure modes and POLICY requires both.
#[gtktest::test]
fn a_dirty_buffer_produces_a_readable_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapwrite");
        let win = new_window(&app, "IT", "original", None);
        let tab = winstate::state(&win).expect("the window has a tab");

        tab.editor_buf.set_text("original plus unsaved work");
        // Do not wait out the 3 s debounce in a test: the focus-loss flush is a
        // production path, so driving it here exercises real code rather than
        // reaching past it.
        flush_now(&tab);
        // Synchronise on the production in-flight gate, NOT on the file appearing.
        // Those are different moments — see the atomicity test below — and a test
        // that waits for the wrong one reads a half-written file.
        assert!(
            pump_until(|| !tab.swap.in_flight.get()),
            "the snapshot write must complete"
        );

        let files = swap_files(dir.path());
        assert_eq!(files.len(), 1, "one document, one snapshot: {files:?}");
        let bytes = std::fs::read(&files[0]).expect("readable");
        let (header, body) = crate::swapfile::decode(&bytes).expect("decodes");
        assert_eq!(body, "original plus unsaved work", "the buffer's own text");
        assert_eq!(
            header.doc_id,
            tab.doc_id(),
            "filed under this tab's identity"
        );
        assert!(
            header.untitled,
            "an unsaved document is flagged as untitled"
        );
    });
}

/// **Overwriting an existing snapshot never exposes a partial file** — the property
/// the whole mechanism leans on, measured rather than assumed.
///
/// GTK4Rs/AP-167 established from the GLib source that `replace_contents_async` is atomic
/// only under the right flags. This pins the behaviour we actually depend on, and it
/// also records the boundary that source read did not make obvious: the guarantee
/// covers **replacing**, not **creating**. A first-ever write streams into the
/// destination directly, so the file is observably 0 bytes for a moment; only once a
/// destination exists does GIO take the temp-and-rename path. A crash inside that
/// first window leaves a partial file, which the codec rejects as damaged rather than
/// mis-recovering — safe degradation, and the reason this asserts the replace case
/// specifically rather than pretending both are atomic.
#[gtktest::test]
fn overwriting_a_snapshot_never_exposes_a_partial_file() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapatomic");
        let win = new_window(&app, "IT", "original", None);
        let tab = winstate::state(&win).expect("the window has a tab");

        tab.editor_buf.set_text("first snapshot");
        flush_now(&tab);
        assert!(
            pump_until(|| !tab.swap.in_flight.get()),
            "first write lands"
        );
        let file = swap_files(dir.path()).pop().expect("a snapshot exists");
        let first_len = std::fs::read(&file).unwrap().len();
        assert!(
            first_len > 0,
            "precondition: the first snapshot has content"
        );

        // Overwrite with a longer payload, sampling the destination throughout.
        tab.editor_buf
            .set_text("a second snapshot, deliberately longer than the first one was");
        flush_now(&tab);
        let mut smallest = usize::MAX;
        for _ in 0..2_000 {
            if !tab.swap.in_flight.get() {
                break;
            }
            smallest = smallest.min(std::fs::read(&file).map(|b| b.len()).unwrap_or(0));
            glib::MainContext::default().iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        let settled = std::fs::read(&file).unwrap();
        assert!(
            settled.len() > first_len,
            "the new snapshot is the longer one"
        );
        if smallest != usize::MAX {
            assert!(
                smallest >= first_len,
                "the destination shrank to {smallest} bytes mid-write (previous \
                 snapshot was {first_len}) — an overwrite must never expose a \
                 truncated file, or a crash mid-snapshot destroys the recovery it \
                 was taken for (GTK4Rs/AP-167)"
            );
        }
        crate::swapfile::decode(&settled).expect("the settled file decodes");
    });
}

/// `flush_now` promises to take the snapshot **and cancel the debounce it
/// replaces**. A `SourceId` that is dropped rather than removed leaves the timeout
/// armed, and it then fires a second snapshot of text already on disk.
///
/// The debounce is 3 s at ordinary document sizes, far too long to sit and wait for.
/// `next_delay_ms` returns 0 once the maximum-latency deadline has passed and
/// `request_snapshot` leaves an already-set deadline alone, so pre-expiring the
/// deadline arms the timer for 0 ms and a leak shows itself on the next iteration
/// instead of three seconds later.
///
/// Mutation: put `cancel_pending(tab)` back after a `pending.take()` guard in
/// `flush_now` and this fails - which is how the defect was confirmed.
#[gtktest::test]
fn flushing_cancels_the_debounce_it_replaces() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapflush");
        let win = new_window(&app, "IT", "original", None);
        let tab = winstate::state(&win).expect("the window has a tab");

        tab.swap
            .deadline
            .set(Some(glib::monotonic_time() - 1_000_000));
        tab.editor_buf.set_text("dirty enough to want a snapshot");
        assert!(
            !tab.swap.coalesced.get(),
            "precondition: nothing is coalesced before the flush"
        );

        flush_now(&tab);
        assert!(
            tab.swap.in_flight.get(),
            "precondition: the flush started a write of its own, so a second one is \
             attributable to the leaked debounce and nothing else"
        );

        // A leaked 0 ms debounce dispatches somewhere in here. Landing DURING the
        // flush own write sets `coalesced`; landing after it raises `in_flight` a
        // second time. Both are the write this flush was supposed to have cancelled,
        // so watch for either rather than betting on the ordering.
        let mut settled = false;
        let mut second_write = None;
        for _ in 0..400 {
            if tab.swap.coalesced.get() {
                second_write = Some("coalesced during the flush own write");
                break;
            }
            if settled && tab.swap.in_flight.get() {
                second_write = Some("started after the flush own write settled");
                break;
            }
            settled |= !tab.swap.in_flight.get();
            glib::MainContext::default().iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(
            second_write.is_none(),
            "flush_now left its debounce armed: a second snapshot {} - the timeout \
             was dropped without being removed, so cancelling it did nothing",
            second_write.unwrap_or_default()
        );
    });
}

/// The invariant's negative half: editing *back* to the saved content removes the
/// snapshot, with nothing having been taught about undo specifically.
///
/// This is the case a two-rule design (delete on save, delete on discard) silently
/// gets wrong, which is why the invariant is expressed once rather than per path.
#[gtktest::test]
fn editing_back_to_the_baseline_removes_the_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapclean");
        let win = new_window(&app, "IT", "original", None);
        let tab = winstate::state(&win).expect("the window has a tab");

        tab.editor_buf.set_text("dirtied");
        flush_now(&tab);
        assert!(pump_until(|| !tab.swap.in_flight.get()), "the write lands");
        assert!(
            !swap_files(dir.path()).is_empty(),
            "precondition: the dirty document has a snapshot"
        );

        // Back to exactly the baseline — the document is clean again.
        tab.editor_buf.set_text("original");
        assert!(!tab.is_dirty(), "precondition: the document is clean again");
        // Drive the PRODUCTION path, not `sync_tab_swap` directly. Calling the
        // choke point by hand proves the function and says nothing about whether
        // anything calls it — the masking GTK4Rs/AP-78 warns about. Mutation-tested:
        // with the invariant unwired, the buffer-change path still deletes here (it
        // enforces the same rule from the other side), so the assertion that
        // actually pins the wiring is the discard-recovery test in `swaprecovery` —
        // recorded here because a mutation run going red is not by itself evidence
        // that THIS guard fired (GEP-11).
        refresh_dirty_status(&win);

        assert!(
            pump_until(|| swap_files(dir.path()).is_empty()),
            "a clean document may not have a snapshot: {:?}",
            swap_files(dir.path())
        );
    });
}

/// A snapshot is readable only by its owner.
///
/// It holds verbatim document text, including from documents the user has
/// deliberately made owner-only — so this asserts the mode rather than trusting that
/// the flag was passed, which is the assertion that would have caught the mode being
/// re-applied over ours on a later overwrite (GTK4Rs/AP-167).
#[gtktest::test]
fn a_snapshot_is_owner_only() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapmode");
        let win = new_window(&app, "IT", "original", None);
        let tab = winstate::state(&win).expect("the window has a tab");

        tab.editor_buf.set_text("secret");
        flush_now(&tab);
        assert!(pump_until(|| !swap_files(dir.path()).is_empty()), "written");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let files = swap_files(dir.path());
            let mode = std::fs::metadata(&files[0]).unwrap().permissions().mode();
            assert_eq!(
                mode & 0o077,
                0,
                "a swap file must not be group- or world-readable (mode {mode:o})"
            );
        }
        #[cfg(not(unix))]
        println!(
            "SKIPPED [TDD 22.13]: POSIX mode bits are not the privacy mechanism on \
             this platform; the state directory's ACL is (see session::create_state_dir)"
        );
    });
}

/// Discarding a dirty tab takes its snapshot with it, immediately.
///
/// The one deletion that cannot come through the dirtiness choke point — the tab is
/// still dirty as it is destroyed — so it is also the one a future refactor is most
/// likely to drop. Without it the next launch resurrects work the user explicitly
/// threw away.
#[gtktest::test]
fn discarding_a_dirty_tab_removes_its_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app =
            super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapdiscard");
        let win = new_window(&app, "IT", "original", None);
        let tab = winstate::state(&win).expect("the window has a tab");

        tab.editor_buf
            .set_text("work the user is about to throw away");
        flush_now(&tab);
        assert!(
            pump_until(|| !swap_files(dir.path()).is_empty()),
            "precondition: the dirty document has a snapshot"
        );

        discard_tab_swap(&tab);
        assert!(
            swap_files(dir.path()).is_empty(),
            "a discarded tab's snapshot must be gone immediately, not eventually: {:?}",
            swap_files(dir.path())
        );
        assert!(
            tab.is_dirty(),
            "and the tab is still dirty — which is exactly why the invariant cannot \
             be the mechanism here"
        );
    });
}

/// **A tab discarded in a close that is then called off is backed up again (TDD 22.2a)**,
/// with no edit in between. Mutation: without the resync in `CloseSweep::call_off` the tab
/// stays open and unsaved with no snapshot.
#[gtktest::test]
fn a_tab_discarded_in_a_cancelled_close_gets_its_snapshot_back() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app =
            super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapcalledoff");
        let win = new_window(&app, "IT", "original", None);
        let first = winstate::state(&win).expect("the window has a tab");
        let second = crate::window::create_tab_in_window(&win, "", None, false, true)
            .and_then(winstate::tab_by_id)
            .expect("tab");
        for tab in [&first, &second] {
            tab.editor_buf.set_text("unsaved work");
            flush_now(tab);
        }
        assert!(
            pump_until(|| swap_files(dir.path()).len() == 2),
            "precondition: both have a snapshot"
        );
        win.close();
        answer(&win, gtk::ResponseType::Reject);
        assert_eq!(swap_files(dir.path()).len(), 1, "precondition: discarded");
        answer(&win, gtk::ResponseType::Cancel);

        // After the ordinary pause, which is longer than `pump_until` waits.
        crate::testpump::until(
            crate::testpump::Clock::Worker,
            "the tab, still open and unsaved, to be backed up again",
            || swap_files(dir.path()).len() == 2,
        );
    });
}

/// **A Discard wins over a snapshot write already in flight** (TDD 22.18). The write
/// is handed to GIO and its completion can only arrive on a later main-context turn,
/// so discarding in the same turn as the flush puts the Discard deterministically
/// between the write's start and its promote, the window a human click can hit on a
/// slow volume.
///
/// Mutation: make `finish_snapshot` pass `still_wanted = true` and the discarded text
/// is renamed into place after the delete.
#[gtktest::test]
fn a_discard_during_an_in_flight_write_leaves_no_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app(
            "com.extollit.scribobulate.it.swapdiscardflight",
        );
        let win = new_window(&app, "IT", "original", None);
        let tab = winstate::state(&win).expect("the window has a tab");

        // A first write claims the document's id. Before that, a flush only starts the
        // header read, and no write is out to overtake.
        tab.editor_buf.set_text("an earlier snapshot");
        flush_now(&tab);
        assert!(pump_until(|| !tab.swap.in_flight.get()), "the first lands");

        tab.editor_buf
            .set_text("work the user is about to throw away");
        flush_now(&tab);
        assert!(
            tab.swap.id_claimed.get() && tab.swap.in_flight.get(),
            "precondition: the write is in flight"
        );
        discard_tab_swap(&tab);
        assert!(
            pump_until(|| !tab.swap.in_flight.get()),
            "the in-flight write must complete"
        );
        assert_eq!(
            swap_files(dir.path()),
            Vec::<std::path::PathBuf>::new(),
            "the write that was in flight across the Discard must not promote"
        );
    });
}

/// Answer the prompt that is up over `win`.
fn answer(win: &ApplicationWindow, response: gtk::ResponseType) {
    toplevels_for_test()
        .into_iter()
        .filter(|w| w.is_visible() && w.transient_for().as_ref() == Some(win.upcast_ref()))
        .find_map(|w| w.downcast::<gtk::MessageDialog>().ok())
        .expect("a prompt is up")
        .response(response);
}

/// A window closing with two unsaved tabs, both with a claimed id and a snapshot on disk.
/// The second tab is the one asked about first.
fn closing_two(win: &ApplicationWindow) -> (Rc<TabState>, Rc<TabState>) {
    let first = winstate::state(win).expect("the window has a tab");
    let second = crate::window::create_tab_in_window(win, "", None, false, true)
        .and_then(winstate::tab_by_id)
        .expect("tab");
    for tab in [&first, &second] {
        tab.editor_buf.set_text("unsaved work");
        flush_now(tab);
        assert!(
            pump_until(|| !tab.swap.in_flight.get()),
            "precondition: snapshot"
        );
    }
    (first, second)
}

/// Whether a debounce is armed, without disturbing it.
fn is_armed(tab: &TabState) -> bool {
    let id = tab.swap.pending.take();
    let armed = id.is_some();
    tab.swap.pending.set(id);
    armed
}

/// **A tab answered with Discard gets no new snapshot while the close asks about the other
/// tabs** (TDD 22.2), by any of three routes: brought to the front, its first write still
/// waiting on the header read, or a second write queued behind the one that was out.
///
/// Mutation: `sync_tab_swap` deciding on `needs_close_prompt` arms a debounce in all three.
#[gtktest::test]
fn a_discarded_tab_is_not_backed_up_again_while_the_close_goes_on() {
    #[derive(Clone, Copy, Debug)]
    enum Route {
        BroughtToFront,
        FirstWriteWaiting,
        SecondWriteQueued,
    }
    for route in [
        Route::BroughtToFront,
        Route::FirstWriteWaiting,
        Route::SecondWriteQueued,
    ] {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = super::gtk_integration_tests::test_app(&format!(
                "com.extollit.scribobulate.it.swapkeptout{route:?}"
            ));
            let win = new_window(&app, "IT", "original", None);
            let (first, second) = closing_two(&win);
            let tab = second;
            if matches!(route, Route::FirstWriteWaiting) {
                tab.swap.id_claimed.set(false);
            }
            win.close();
            match route {
                Route::BroughtToFront => {}
                Route::FirstWriteWaiting => {
                    flush_now(&tab);
                    assert!(tab.swap.in_flight.get() && !tab.swap.id_claimed.get());
                }
                Route::SecondWriteQueued => {
                    for text in ["one", "two"] {
                        tab.editor_buf.set_text(text);
                        flush_now(&tab);
                    }
                    assert!(tab.swap.in_flight.get() && tab.swap.coalesced.get());
                }
            }
            answer(&win, gtk::ResponseType::Reject);
            if matches!(route, Route::BroughtToFront) {
                winstate::chrome(&win)
                    .expect("chrome")
                    .tabs
                    .focus_page(&tab.content_box);
                refresh_dirty_status(&win);
            }
            assert!(
                pump_until(|| !tab.swap.in_flight.get()),
                "{route:?}: settles"
            );

            assert!(!is_armed(&tab), "{route:?}: a debounce is armed again");
            assert_eq!(
                swap_files(dir.path()).len(),
                1,
                "{route:?}: only the other tab's snapshot is left"
            );
            assert!(first.wants_recovery_copy(), "{route:?}: the other is kept");
            answer(&win, gtk::ResponseType::Cancel);
        });
    }
}

/// **A discarded tab moved out of the closing window is backed up again**: it is open and
/// unsaved where it lands. Moving is possible while a save of another tab is out.
///
/// Mutation: without the withdrawal at the tab's arrival it has no snapshot.
#[gtktest::test]
fn a_discarded_tab_moved_to_another_window_is_backed_up_again() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapmoved");
        let win = new_window(&app, "IT", "original", None);
        let (_first, second) = closing_two(&win);
        win.close();
        answer(&win, gtk::ResponseType::Reject);
        assert_eq!(swap_files(dir.path()).len(), 1, "precondition: discarded");

        winstate::chrome(&win)
            .expect("chrome")
            .tabs
            .focus_page(&second.content_box);
        gtk::prelude::ActionGroupExt::activate_action(&win, "move-tab-new-window", None);

        crate::testpump::until(
            crate::testpump::Clock::Worker,
            "the moved tab to be backed up where it landed",
            || swap_files(dir.path()).len() == 2,
        );
        answer(&win, gtk::ResponseType::Cancel);
    });
}

/// A window a test opens inside the state-home redirect is closed, with its dirty
/// tab's snapshot discarded, before the redirect lifts — so it cannot snapshot into
/// a later test's directory. On a failing test too, since the teardown is a `Drop`.
///
/// Mutation: make `close_windows_opened_since_for_test` return at once and the
/// window survives the redirect, holding its snapshot.
#[gtktest::test]
fn the_state_home_redirect_closes_what_the_test_opened() {
    let dir = tempfile::tempdir().unwrap();
    let before = super::toplevels_for_test().len();
    // Outside the redirect, not inside it: the redirect's own close-out is what this test
    // checks, so the barrier runs after it and finds whatever it left behind.
    let _teardown = crate::window::testkit::Teardown::new();
    crate::session::with_state_home_for_test(dir.path(), || {
        let app =
            super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapteardown");
        let win = new_window(&app, "IT", "original", None);
        let tab = winstate::state(&win).expect("the window has a tab");
        tab.editor_buf.set_text("unsaved work");
        flush_now(&tab);
        assert!(
            pump_until(|| !tab.swap.in_flight.get()),
            "the snapshot lands"
        );
        assert_eq!(
            swap_files(dir.path()).len(),
            1,
            "precondition: a snapshot exists"
        );
    });
    assert_eq!(
        super::toplevels_for_test().len(),
        before,
        "the window the test opened must be closed before the redirect lifts"
    );
    assert!(
        swap_files(dir.path()).is_empty(),
        "and its snapshot discarded rather than left for a later recovery"
    );
}

/// Run the production Save As write (`save::adopt_and_save`) to completion.
fn save_as(win: &ApplicationWindow, tab: &Rc<TabState>, path: std::path::PathBuf) -> bool {
    let outcome: Rc<std::cell::Cell<Option<bool>>> = Rc::default();
    let sink = Rc::clone(&outcome);
    let (win, tab) = (win.clone(), Rc::clone(tab));
    glib::MainContext::default().spawn_local(async move {
        sink.set(Some(
            super::super::save::adopt_and_save(&win, &tab, path).await,
        ));
    });
    assert!(
        crate::docio::settle(|| outcome.get().is_some()),
        "the Save As must complete"
    );
    outcome.get() == Some(true)
}

/// **A Save As retires the snapshot it was preceded by, though that snapshot carries the
/// OLD name** (TDD 22.3, "including under a new name"; Document-Identity CAM row 3,
/// columns A and B).
///
/// Opening the chooser deactivates the window, so the focus flush files a snapshot under
/// the name the document has *before* the save — `untitled-…` for column A. The save then
/// adopts the new path before the write, and a delete that recomputed the name from it
/// removed nothing, orphaning the snapshot; the next launch offered the pre-save text back
/// as a recovered document. MEASURED in the operator's own session before the fix.
/// Mutation: making `delete_snapshot` remove the recomputed name again fails both halves.
#[gtktest::test]
fn save_as_removes_the_snapshot_filed_under_the_previous_name() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapsaveas");
        let win = new_window(&app, "IT", "", None);
        let tab = winstate::state(&win).expect("the window has a tab");

        for (step, name) in [
            ("A: untitled adopts a path", "first.md"),
            ("B: re-point", "second.md"),
        ] {
            tab.editor_buf.set_text(&format!("unsaved before {name}"));
            flush_now(&tab);
            assert!(
                pump_until(|| !tab.swap.in_flight.get()),
                "{step}: the write lands"
            );
            assert_eq!(
                swap_files(dir.path()).len(),
                1,
                "{step}: precondition: one snapshot"
            );

            assert!(
                save_as(&win, &tab, dir.path().join(name)),
                "{step}: the save succeeds"
            );
            assert!(
                !tab.is_dirty(),
                "{step}: precondition: the saved document is clean"
            );
            assert!(
                pump_until(|| swap_files(dir.path()).is_empty()),
                "{step}: a saved document may leave no snapshot behind, under any name: {:?}",
                swap_files(dir.path())
            );
        }
    });
}

/// **A dirty document whose name changes keeps exactly one snapshot**: the next write,
/// filed under the new name, removes the one under the old name once it has landed
/// (Document-Identity CAM row 3, column B — a Rename permitted while dirty, or a failed
/// Save As handing its path back).
///
/// The path is changed by hand because no production path does this to a dirty document
/// today; the test pins `record_promoted`, which is what keeps that true the day one does.
/// Mutation: dropping the removal in `record_promoted` leaves both files.
#[gtktest::test]
fn a_snapshot_under_a_new_name_supersedes_the_one_under_the_old_name() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let doc = dir.path().join("before.md");
        std::fs::write(&doc, "original").unwrap();
        let app =
            super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swaprepoint");
        let win = new_window(&app, "IT", "original", Some(&doc));
        let tab = winstate::state(&win).expect("the window has a tab");

        tab.editor_buf.set_text("dirty under the old name");
        flush_now(&tab);
        assert!(
            pump_until(|| !tab.swap.in_flight.get()),
            "the first write lands"
        );
        let old = swap_files(dir.path());
        assert_eq!(old.len(), 1, "precondition: one snapshot");

        *tab.path.borrow_mut() = Some(dir.path().join("after.md"));
        tab.editor_buf.set_text("dirty under the new name");
        flush_now(&tab);
        assert!(
            pump_until(|| !tab.swap.in_flight.get()),
            "the second write lands"
        );

        let now = swap_files(dir.path());
        assert_eq!(now.len(), 1, "one dirty document, one snapshot: {now:?}");
        assert_ne!(now, old, "and it is the one under the new name");
        discard_tab_swap(&tab);
    });
}

/// What each snapshot on disk holds, sorted.
fn snapshot_texts(dir: &std::path::Path) -> Vec<String> {
    let mut texts: Vec<String> = swap_files(dir)
        .iter()
        .map(|f| {
            crate::swapfile::decode(&std::fs::read(f).unwrap())
                .unwrap()
                .1
        })
        .collect();
    texts.sort();
    texts
}

/// The system ends the session right after typing: every unsaved document of every window
/// is on disk when the signal returns, a document that is not changed or was discarded
/// leaves none, the session names them, and no file of the user's is written (TDD 22.21, 22.2).
///
/// No main loop turn may run between the edits and the assertions: the process is ended as
/// soon as the handler returns. Mutation: `flush_window_swaps` in its place writes nothing.
#[gtktest::test]
fn the_end_of_the_session_puts_every_unsaved_document_on_disk_at_once() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapend");
        super::super::wire_system_close(&app);
        let doc = dir.path().join("mine.md");
        std::fs::write(&doc, "as saved").unwrap();

        let win = new_window(&app, "IT", "as saved", Some(&doc));
        let (first, second) = closing_two(&win);
        let other = new_window(&app, "Untitled", "", None);
        let untitled = winstate::state(&other).expect("the window has a tab");
        let given_up = new_window(&app, "Untitled", "", None);
        let discarded = winstate::state(&given_up).expect("the window has a tab");
        let clean = new_window(&app, "Untitled", "", None);
        for tab in [&first, &second, &untitled, &discarded] {
            cancel_pending(tab);
            tab.swap.deadline.set(None);
        }
        first.editor_buf.set_text("first, just typed");
        second.editor_buf.set_text("second, just typed");
        untitled.editor_buf.set_text("untitled, just typed");
        discarded.editor_buf.set_text("thrown away");
        discarded.discard_text();

        app.emit_by_name::<()>("query-end", &[]);

        let expected = [
            "first, just typed",
            "second, just typed",
            "untitled, just typed",
        ];
        assert_eq!(snapshot_texts(dir.path()), expected);
        assert_eq!(
            std::fs::read(&doc).unwrap(),
            b"as saved",
            "the user's own file"
        );
        assert!(first.is_dirty() && second.is_dirty() && untitled.is_dirty());
        let named: Vec<String> = crate::session::load()
            .windows
            .iter()
            .flat_map(|w| w.tabs.iter().filter_map(|t| t.doc_id.clone()))
            .collect();
        for tab in [&first, &second, &untitled] {
            assert!(named.contains(&tab.doc_id().as_str().to_string()));
        }
        drop(clean);
    });
}

/// One copy that cannot be written costs only itself (TDD 22.21), and once no window is
/// left, as after an ordinary quit, nothing is written at all.
/// Mutation: returning at the first failure loses the longer document.
#[gtktest::test]
fn one_copy_that_fails_at_the_end_of_the_session_does_not_cost_the_others() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapone");
        super::super::wire_system_close(&app);
        let blocked = new_window(&app, "Untitled", "", None);
        let other = new_window(&app, "Untitled", "", None);
        let short = winstate::state(&blocked).expect("the window has a tab");
        let long = winstate::state(&other).expect("the window has a tab");
        short.editor_buf.set_text("short");
        long.editor_buf.set_text("the longer one, written second");
        // A folder where the copy belongs: the rename over it is refused on every platform.
        let in_the_way = swapfile::swap_path(None, &short.doc_id()).unwrap();
        std::fs::create_dir_all(in_the_way.join("not empty")).unwrap();

        app.emit_by_name::<()>("query-end", &[]);

        assert!(
            short.swap_fail_status.get().is_some(),
            "the failure is reported"
        );
        std::fs::remove_dir_all(&in_the_way).unwrap();
        assert_eq!(
            snapshot_texts(dir.path()),
            ["the longer one, written second"]
        );

        discard_tab_swap(&short);
        discard_tab_swap(&long);
        crate::window::testkit::teardown([blocked, other], (short, long));
        let session = dir.path().join("scribobulate").join("session.toml");
        std::fs::remove_file(&session).expect("the session was saved");
        app.emit_by_name::<()>("shutdown", &[]);
        assert!(!session.exists() && swap_files(dir.path()).is_empty());
    });
}

/// TDD 22.21, 32.15: an end that asks nothing goes by what this says. Mutations: yes though a
/// copy failed; only the last one looked at; the others not written after it; yes the second
/// time, for the older copy that is there.
#[gtktest::test]
fn a_copy_that_failed_is_said_each_time_and_costs_the_others_nothing() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapsaid");
        let windows = [(); 2].map(|()| new_window(&app, "Untitled", "", None));
        let [short, long] = [0, 1].map(|n: usize| winstate::state(&windows[n]).unwrap());
        short.editor_buf.set_text("a");
        assert!(commit_window_swaps(&windows), "the control");
        let copy = swapfile::swap_path(None, &short.doc_id()).unwrap();
        std::fs::remove_file(&copy).unwrap();
        // A folder where the copy belongs: the rename over it is refused on every platform.
        std::fs::create_dir_all(copy.join("not empty")).unwrap();
        short.editor_buf.set_text("ab");
        long.editor_buf.set_text("the longer one, written second");
        assert!(!commit_window_swaps(&windows));
        assert!(!commit_window_swaps(&windows), "the same again");
        std::fs::remove_dir_all(&copy).unwrap();
        assert_eq!(
            snapshot_texts(dir.path()),
            ["the longer one, written second"]
        );
        assert!(commit_window_swaps(&windows));
        for tab in [&short, &long] {
            discard_tab_swap(tab);
        }
    });
}

/// A write already out when the session ends holds older text. It neither keeps the newer
/// text from being written nor replaces it later, if the sign-out is called off (TDD 22.21).
/// Mutation: without the new generation in `commit_now`, the older text comes back.
#[gtktest::test]
fn a_write_still_out_does_not_replace_what_the_end_of_the_session_wrote() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swaplate");
        super::super::wire_system_close(&app);
        let win = new_window(&app, "Untitled", "", None);
        let tab = winstate::state(&win).expect("the window has a tab");
        // The first snapshot settles the document's id, so that the next is a write only.
        tab.editor_buf.set_text("earliest");
        flush_now(&tab);
        assert!(
            pump_until(|| !tab.swap.in_flight.get()),
            "first write lands"
        );
        tab.editor_buf.set_text("older");
        flush_now(&tab);
        assert!(tab.swap.in_flight.get(), "precondition: a write is out");
        // Added, as typing does: replacing the text empties the buffer first, which alone
        // withdraws the write that is out.
        tab.editor_buf
            .insert(&mut tab.editor_buf.end_iter(), " and newer");

        app.emit_by_name::<()>("query-end", &[]);

        assert_eq!(snapshot_texts(dir.path()), ["older and newer"]);
        assert!(
            pump_until(|| !tab.swap.in_flight.get()),
            "the older write ends"
        );
        assert_eq!(snapshot_texts(dir.path()), ["older and newer"]);
    });
}

/// An untitled tab with "earliest" on disk and "earliest older" handed to a worker.
fn with_a_write_out(app: &gtk::Application) -> (ApplicationWindow, Rc<TabState>) {
    let win = new_window(app, "Untitled", "", None);
    let tab = winstate::state(&win).expect("the window has a tab");
    // The first snapshot settles the document's id, so that the next is a write only.
    tab.editor_buf.set_text("earliest");
    flush_now(&tab);
    assert!(
        pump_until(|| !tab.swap.in_flight.get()),
        "first write lands"
    );
    tab.editor_buf
        .insert(&mut tab.editor_buf.end_iter(), " older");
    flush_now(&tab);
    assert!(tab.swap.in_flight.get(), "precondition: a write is out");
    (win, tab)
}

/// Where only the blocking write puts its temp; a folder there makes that write fail.
fn blocking_temp(tab: &TabState) -> std::ffi::OsString {
    let mut temp = swapfile::swap_path(None, &tab.doc_id())
        .unwrap()
        .into_os_string();
    temp.push(".last");
    temp.push(swapfile::TEMP_SUFFIX);
    temp
}

/// A copy handed to a worker is not on disk yet, though nothing was typed since and an
/// earlier copy is there (TDD 22.21).
/// Mutation: without `!in_flight` in `commit_now`, "earliest" is what stays on disk.
#[gtktest::test]
fn a_copy_still_with_a_worker_is_written_at_the_end_of_the_session() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapout");
        super::super::wire_system_close(&app);
        let (_win, _tab) = with_a_write_out(&app);

        app.emit_by_name::<()>("query-end", &[]);

        assert_eq!(snapshot_texts(dir.path()), ["earliest older"]);
    });
}

/// The last write fails while an older one is out, and the older one then lands. The newer
/// text is still owed, and the next chance writes it (TDD 22.21).
/// Mutation: without `coalesced` in `commit_now`'s failure arm, "newest" is never written.
#[gtktest::test]
fn an_older_write_that_lands_late_does_not_hide_a_failed_last_one() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swaphide");
        super::super::wire_system_close(&app);
        let (_win, tab) = with_a_write_out(&app);
        tab.editor_buf
            .insert(&mut tab.editor_buf.end_iter(), " newest");
        let in_the_way = blocking_temp(&tab);
        std::fs::create_dir(&in_the_way).unwrap();

        app.emit_by_name::<()>("query-end", &[]);
        assert!(tab.swap_fail_status.get().is_some(), "the last write fails");
        std::fs::remove_dir(&in_the_way).unwrap();
        assert!(pump_until(|| !tab.swap.in_flight.get()), "the older lands");
        assert_eq!(snapshot_texts(dir.path()), ["earliest older"]);

        app.emit_by_name::<()>("query-end", &[]);
        assert_eq!(snapshot_texts(dir.path()), ["earliest older newest"]);
    });
}

/// Windows closing the application for an installer sends no `query-end`: `shutdown` alone,
/// with the windows still open, writes the copies (TDD 22.21).
/// Mutation: without `connect_shutdown` nothing is on disk.
#[gtktest::test]
fn a_shutdown_without_an_announcement_writes_the_copies() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapshut");
        super::super::wire_system_close(&app);
        crate::window::testkit::keep_gtk_from_shutting_down(&app);
        let win = new_window(&app, "Untitled", "", None);
        let tab = winstate::state(&win).expect("the window has a tab");
        tab.editor_buf.set_text("just typed");

        app.emit_by_name::<()>("shutdown", &[]);

        assert_eq!(snapshot_texts(dir.path()), ["just typed"]);
    });
}

/// A copy that failed is owed until it is written, although an earlier one is on disk and
/// nothing is armed (TDD 22.21).
/// Mutation: without `swap_fail_status` in `commit_now`, "earliest" is what stays on disk.
#[gtktest::test]
fn a_failed_last_write_is_tried_again_at_the_next_signal() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapretry");
        super::super::wire_system_close(&app);
        let win = new_window(&app, "Untitled", "", None);
        let tab = winstate::state(&win).expect("the window has a tab");
        tab.editor_buf.set_text("earliest");
        app.emit_by_name::<()>("query-end", &[]);
        tab.editor_buf
            .insert(&mut tab.editor_buf.end_iter(), " newest");
        let in_the_way = blocking_temp(&tab);
        std::fs::create_dir(&in_the_way).unwrap();
        app.emit_by_name::<()>("query-end", &[]);
        std::fs::remove_dir(&in_the_way).unwrap();
        assert_eq!(snapshot_texts(dir.path()), ["earliest"], "precondition");

        app.emit_by_name::<()>("query-end", &[]);

        assert_eq!(snapshot_texts(dir.path()), ["earliest newest"]);
    });
}

/// While the last session is still being restored, the end of this one writes the copies
/// but not the session, which would keep only the windows restored so far (TDD 22.21).
/// Mutation: without the `is_restoring_session` check the file is replaced.
#[gtktest::test]
fn a_half_restored_session_is_not_saved_over_the_whole_one() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swaphalf");
        super::super::wire_system_close(&app);
        let win = new_window(&app, "Untitled", "", None);
        let tab = winstate::state(&win).expect("the window has a tab");
        app.emit_by_name::<()>("query-end", &[]);
        let session = dir.path().join("scribobulate").join("session.toml");
        let whole = std::fs::read(&session).expect("the session was saved");
        let _later = new_window(&app, "Untitled", "", None);
        tab.editor_buf.set_text("just typed");

        let restoring = crate::window::restore::Restoring::new();
        app.emit_by_name::<()>("query-end", &[]);
        assert_eq!(snapshot_texts(dir.path()), ["just typed"]);
        assert!(std::fs::read(&session).unwrap() == whole, "left alone");

        drop(restoring);
        app.emit_by_name::<()>("query-end", &[]);
        assert!(std::fs::read(&session).unwrap() != whole, "saved again");
    });
}

/// An end nobody is asked about loses no text to a copy that is only remembered (TDD 22.21).
/// Mutation: `commit_now` answering from `on_disk` without looking for the file, or the
/// folder not made again.
#[gtktest::test]
fn a_copy_removed_by_something_else_is_written_again_at_the_end() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapgone");
        let win = new_window(&app, "Untitled", "", None);
        let tab = winstate::state(&win).expect("the window has a tab");
        tab.editor_buf.set_text("only here");
        assert!(commit_window_swaps(std::slice::from_ref(&win)));
        std::fs::remove_dir_all(swapfile::swap_directory().unwrap()).unwrap();

        assert!(commit_window_swaps(std::slice::from_ref(&win)));

        assert_eq!(snapshot_texts(dir.path()), ["only here"]);
    });
}

/// A write that cannot begin is reported, so that the older copy does not pass for the
/// newer text (TDD 22.15). Mutation: the early return of `write_snapshot` only logged.
#[gtktest::test]
fn a_write_that_cannot_begin_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = crate::window::testkit::Teardown::new();
        let app = super::gtk_integration_tests::test_app("com.extollit.scribobulate.it.swapbegin");
        let win = new_window(&app, "Untitled", "", None);
        let tab = winstate::state(&win).expect("the window has a tab");
        tab.editor_buf.set_text("older");
        assert!(commit_window_swaps(std::slice::from_ref(&win)));
        let folder = swapfile::swap_directory().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::write(&folder, "").unwrap();
        // As another tab's failed write leaves it.
        SWAP_DIR_READY.with(|ready| *ready.borrow_mut() = None);
        tab.editor_buf.set_text("newer");

        flush_now(&tab);

        assert!(tab.swap_fail_status.get().is_some());
        assert!(!commit_window_swaps(std::slice::from_ref(&win)));
    });
}

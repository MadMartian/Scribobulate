use super::*;

/// `hold` and `release` act on one process-wide lock, so their tests take turns.
static ONE_OWNER: Mutex<()> = Mutex::new(());

/// Run `body` with a main context of this test's own as the thread's.
fn on_a_main_context(body: impl FnOnce(&glib::MainContext)) {
    let _turn = ONE_OWNER.lock().unwrap_or_else(PoisonError::into_inner);
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| body(&context))
        .expect("the context is this thread's");
    release();
}

/// Turn `context` until `done`, as a main loop would.
fn turn_until(context: &glib::MainContext, what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "never: {what}");
        if !context.iteration(false) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Another owner's hold, as another process has it: a lock belongs to the open file.
fn elsewhere(folder: &Path, file: &str) -> Held {
    std::fs::create_dir_all(folder).unwrap();
    let held = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join(file))
        .unwrap();
    held.lock().unwrap();
    Held(held)
}

/// Unlocks as [`SessionLock`] does: only closed, a child that another test is starting would
/// keep it held for an instant.
struct Held(File);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.unlock().unwrap();
    }
}

/// TDD 8.21: open while an owner holds it, and not once it has let go.
#[test]
fn a_session_is_open_while_it_is_locked() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("instances").join("work");
    assert!(!is_open(&folder).unwrap());
    assert!(!folder.exists(), "asking creates nothing");
    let lock = SessionLock::claim(&folder).unwrap().expect("free");
    assert!(is_open(&folder).unwrap());
    assert!(SessionLock::claim(&folder).unwrap().is_none(), "held once");
    assert!(
        is_open(&folder).unwrap(),
        "a refused claim takes nothing away"
    );
    drop(lock);
    assert!(!is_open(&folder).unwrap());
}

/// TDD 8.22: a claim abandoned leaves nothing behind, and takes nothing that holds
/// anything. Mutation: a drop that removes nothing, or one that empties the folder.
#[test]
fn an_abandoned_claim_takes_away_its_lock_and_an_empty_folder() {
    let root = tempfile::tempdir().unwrap();
    let claim = |folder: &Path| SessionLock::claim(folder).unwrap().expect("free");

    let new = root.path().join("new");
    drop(claim(&new));
    assert!(!new.exists());

    let used = root.path().join("used");
    std::fs::create_dir(&used).unwrap();
    std::fs::write(used.join("session.toml"), "").unwrap();
    drop(claim(&used));
    assert!(used.join("session.toml").exists());
    assert!(!used.join(OPEN_LOCK).exists());

    // Refused for a loan: the loan's lock and folder stay.
    let lent = root.path().join("lent");
    let loan = elsewhere(&lent, LENT_LOCK);
    assert!(SessionLock::claim(&lent).unwrap().is_none());
    assert!(lent.join(LENT_LOCK).exists() && !lent.join(OPEN_LOCK).exists());
    drop(loan);
}

/// A folder that is a link, or on Windows a junction, stays when a claim of it is
/// abandoned. Mutation (Windows): the folder removed whatever it is.
#[test]
fn an_abandoned_claim_leaves_a_linked_folder() {
    let root = tempfile::tempdir().unwrap();
    let (target, link) = (root.path().join("target"), root.path().join("work"));
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("session.toml"), "").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &link).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([&link, &target])
        .status()
        .unwrap()
        .success());
    match SessionLock::claim(&link) {
        // Windows: `support::platform::win32::privacy` has why.
        Err(e) if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied => {
            support::testsymlink::skipped("a linked session", "an elevated process refuses links");
        }
        claimed => drop(claimed.unwrap().expect("free")),
    }
    assert!(link.is_symlink());
}

/// Opening a lock file outlasts a removal, whether it is met while making the folder or
/// just after. Mutation: `open_in` giving up at the first error.
#[test]
fn a_lock_file_is_opened_again_after_a_removal() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("work");
    let mut tries = 0;
    let make = || {
        tries += 1;
        match tries {
            1 => Err(io::ErrorKind::AlreadyExists.into()),
            // Made, and gone again before the file is opened.
            2 => Ok(()),
            _ => std::fs::create_dir(&folder),
        }
    };
    open_in(&folder.join(OPEN_LOCK), make, patience()).unwrap();
    assert_eq!(tries, 3);
}

/// An owner's try at a folder that cannot be made, here a file, does not wait on the main
/// thread. Mutation: `try_hold` with `patience()`.
#[test]
fn an_owners_try_does_not_wait_out_a_lasting_error() {
    on_a_main_context(|_| {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("work");
        std::fs::write(&folder, "").unwrap();
        let started = Instant::now();
        hold(&folder);
        assert!(started.elapsed() < ASKER_PATIENCE / 2);
        assert!(own().lock.is_none());
    });
}

/// An adopted lock keeps its folder. Mutation: `adopt` without clearing `unused`.
#[test]
fn an_adopted_claim_leaves_its_folder() {
    on_a_main_context(|_| {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("work");
        adopt(SessionLock::claim(&folder).unwrap().expect("free"));
        release();
        assert!(folder.join(OPEN_LOCK).exists());
    });
}

/// Another process looking at any moment of an abandonment finds the file gone, or still
/// locked: never one it could lock and then lose. Mutation: unlock before removing.
#[test]
fn an_abandoned_lock_file_is_removed_before_it_is_unlocked() {
    if cfg!(not(unix)) {
        eprintln!("SKIPPED [TDD 8.22]: Windows removes the file once it is closed");
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("work");
    let mut lock = SessionLock::claim(&folder).unwrap().expect("free");
    let before = File::open(folder.join(OPEN_LOCK)).unwrap();
    let looked = std::cell::Cell::new(0);
    lock.let_go(|| {
        if looked.replace(looked.get() + 1) == 0 {
            assert!(before.try_lock_shared().is_err(), "unlocked first");
        }
        let path = folder.join(OPEN_LOCK);
        assert!(!path.exists() || is_held(&path).unwrap(), "free to take");
    });
    assert_eq!(looked.get(), 2);
}

/// Claims and abandonments racing over one folder never leave two holders: whoever opened
/// a lock file that was then removed does not take its lock for the session's.
/// Mutations: `try_take` without `is_still_at`; on Windows, a folder removed between two
/// looks at it, as it is made, taken for a file and not tried again.
#[cfg_attr(not(unix), allow(unused_variables))]
#[test]
fn a_lock_file_removed_under_its_taker_holds_nothing() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("work");
    let held = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..2000 {
                    let Some(lock) = SessionLock::claim(&folder).unwrap() else {
                        continue;
                    };
                    assert!(!held.swap(true, Ordering::SeqCst), "two hold it");
                    std::thread::yield_now();
                    held.store(false, Ordering::SeqCst);
                    drop(lock);
                }
            });
        }
    });
    // Windows leaves a file that another, about to be refused, still has open.
    assert!(!folder.exists() || cfg!(windows));
}

/// TDD 8.21: what cannot be asked about is not reported closed. Mutation: every error read
/// as `false`.
#[test]
fn a_lock_that_cannot_be_asked_about_is_an_error() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(OPEN_LOCK)).unwrap();
    assert!(is_open(root.path()).is_err());
    assert!(!is_open(&root.path().join("none")).unwrap());
}

/// TDD 8.21: the folder and the file are the user's alone.
#[test]
fn the_folder_and_the_file_are_private() {
    if cfg!(not(unix)) {
        eprintln!("SKIPPED [TDD 8.21]: Unix file modes");
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("work");
    let _lock = SessionLock::claim(&folder).unwrap().expect("free");
    #[cfg(unix)]
    let mode = |path: &Path| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    };
    #[cfg(not(unix))]
    let mode = |_: &Path| 0;
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(&folder.join(OPEN_LOCK)), 0o600);
}

/// TDD 8.21 with 8.5: a separate copy that borrowed the session counts, and so no other
/// session moves into its folder. Mutation: `is_open` without `LENT_LOCK`.
#[test]
fn a_borrowed_session_is_open_and_cannot_be_claimed() {
    let folder = tempfile::tempdir().unwrap();
    let loan = elsewhere(folder.path(), LENT_LOCK);
    assert!(is_open(folder.path()).unwrap());
    assert!(SessionLock::claim(folder.path()).unwrap().is_none());
    assert!(
        !is_held(&folder.path().join(OPEN_LOCK)).unwrap(),
        "the refused claim lets go of what it took"
    );
    drop(loan);
    assert!(!is_open(folder.path()).unwrap());
}

/// An owner that finds the lock held ends up holding it, without having waited for it, and
/// only the main loop makes the later tries. Mutation: `hold` gives up after its first try,
/// or `try_again` does not set the next timer.
#[test]
fn a_lock_held_for_the_moment_is_taken_once_it_is_free() {
    on_a_main_context(|context| {
        let folder = tempfile::tempdir().unwrap();
        let previous = elsewhere(folder.path(), OPEN_LOCK);
        hold(folder.path());
        assert!(own().lock.is_none(), "it did not wait");

        // Several tries find it held.
        let first = own().retry.clone().expect("a timer");
        turn_until(context, "it is tried for again", || first.is_destroyed());
        let second = own().retry.clone().expect("a second timer");
        turn_until(context, "and again", || second.is_destroyed());
        drop(previous);
        std::thread::sleep(Duration::from_millis(100));
        assert!(own().lock.is_none(), "nothing tries while no loop runs");

        turn_until(context, "the owner holds it", || own().lock.is_some());
        assert!(own().retry.is_none(), "no timer is left");
        assert!(is_open(folder.path()).unwrap());
        release();
        assert!(!is_open(folder.path()).unwrap());
    });
}

/// Once the patience is spent no further timer is set.
#[test]
fn the_tries_end_when_the_patience_is_spent() {
    on_a_main_context(|context| {
        let folder = tempfile::tempdir().unwrap();
        let _previous = elsewhere(folder.path(), OPEN_LOCK);
        {
            let mut own = own();
            let generation = own.supersede();
            let folder = folder.path().to_owned();
            wait(&mut own, generation, folder, FIRST_PAUSE, Instant::now());
        }
        turn_until(context, "the last try", || own().retry.is_none());
        assert!(own().lock.is_none());
    });
}

/// Taking another session gives up the one before, and stops the timer waiting for one.
/// Mutation: a `supersede` that leaves the timer.
#[test]
fn moving_to_another_session_exchanges_the_locks() {
    on_a_main_context(|_| {
        let root = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            root.path().join("a"),
            root.path().join("b"),
            root.path().join("c"),
        );
        hold(&a);
        let claimed = SessionLock::claim(&b).unwrap().expect("free");
        assert!(is_open(&a).unwrap() && is_open(&b).unwrap());
        adopt(claimed);
        assert!(!is_open(&a).unwrap() && is_open(&b).unwrap());

        let _previous = elsewhere(&c, OPEN_LOCK);
        let other = root.path().join("d");
        let claim = || SessionLock::claim(&other).unwrap().expect("free");
        let supersede: [&dyn Fn(); 2] = [&release, &|| adopt(claim())];
        for supersede in supersede {
            hold(&c);
            assert!(!is_open(&b).unwrap(), "given up at once");
            let waiting = own().retry.clone().expect("a timer for c");
            supersede();
            assert!(waiting.is_destroyed() && own().retry.is_none());
        }
        hold(&c);
        let waiting = own().retry.clone().expect("a timer for c");
        hold(&a);
        assert!(waiting.is_destroyed() && own().retry.is_none());
        assert!(is_open(&a).unwrap());
    });
}

/// Asking is no owner: two askers, or an asker and an owner's retry, leave nothing held.
#[test]
fn askers_do_not_take_each_other_for_owners() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join(OPEN_LOCK), "").unwrap();
    let asker = File::open(folder.path().join(OPEN_LOCK)).unwrap();
    asker.lock_shared().unwrap();
    assert!(!is_open(folder.path()).unwrap());
}

/// Somebody asking whether a session is open, or waiting for its owner to end, holds the
/// lock shared for an instant as it gets it: that is no owner, so a claim and an owner's
/// first try get the lock all the same. Mutation: `try_take` with a single `try_lock`.
#[test]
fn an_asker_holding_the_lock_is_waited_out() {
    on_a_main_context(|_| {
        let folder = tempfile::tempdir().unwrap();
        let asked = |take: &dyn Fn() -> bool| {
            std::fs::create_dir_all(folder.path()).unwrap();
            std::fs::write(folder.path().join(OPEN_LOCK), "").unwrap();
            let asker = File::open(folder.path().join(OPEN_LOCK)).unwrap();
            asker.lock_shared().unwrap();
            let asking = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                asker.unlock().unwrap();
            });
            let taken = take();
            asking.join().unwrap();
            taken
        };
        assert!(
            asked(&|| SessionLock::claim(folder.path()).unwrap().is_some()),
            "claimed"
        );
        assert!(
            asked(&|| {
                hold(folder.path());
                let held = own().lock.is_some();
                release();
                held
            }),
            "held at the first try"
        );
    });
}

/// The same, at the one instant it matters: the file opened is removed before it is
/// locked. Mutation: `is_still_at` not asked.
#[test]
fn a_file_removed_before_it_is_locked_is_opened_afresh() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("work");
    let mut removed = false;
    let lock = SessionLock::take_meanwhile(&folder, patience(), || {
        if cfg!(windows) {
            assert!(
                std::fs::remove_file(folder.join(OPEN_LOCK)).is_err(),
                "Windows removes no lock file that a taker has open"
            );
        } else if !std::mem::replace(&mut removed, true) {
            std::fs::remove_file(folder.join(OPEN_LOCK)).unwrap();
            std::fs::remove_dir(&folder).unwrap();
        }
    });
    let lock = lock.unwrap().expect("taken");
    assert!(
        is_open(&folder).unwrap(),
        "the lock is on the file at the path"
    );
    drop(lock);
}

/// What the Manager does with an open session: it waits on the lock, and its wait takes
/// nothing from the next owner.
#[test]
fn a_waiter_wakes_when_the_owner_lets_go_and_does_not_stand_in_the_next_ones_way() {
    let folder = tempfile::tempdir().unwrap();
    // Not `claim`, whose lock takes its file away with it.
    let take = || SessionLock::try_take(folder.path(), || false).unwrap();
    for round in 0..200 {
        let owner = take().expect("free");
        let held = held_locks(folder.path());
        assert_eq!(held, [folder.path().join(OPEN_LOCK)]);
        let (woke, woken) = std::sync::mpsc::channel();
        let path = held[0].clone();
        let waiter = std::thread::spawn(move || {
            wait_while_held(&path).unwrap();
            woke.send(()).unwrap();
        });
        assert!(
            woken.recv_timeout(Duration::from_millis(1)).is_err(),
            "round {round}: woke while the lock was held"
        );
        assert!(take().is_none());
        drop(owner);
        // At once, with the waiter waking.
        let next = take();
        assert!(next.is_some(), "round {round}: the waiter was in the way");
        drop(next);
        woken
            .recv_timeout(Duration::from_secs(10))
            .expect("the waiter wakes");
        waiter.join().unwrap();
        assert!(held_locks(folder.path()).is_empty());
    }
}

/// An abandoned claim removes its lock file, which may go before its waiter opens it.
/// Mutation: every error read as no holder.
#[test]
fn only_a_lock_file_that_is_gone_is_waited_out_at_once() {
    let folder = tempfile::tempdir().unwrap();
    wait_while_held(&folder.path().join(OPEN_LOCK)).expect("nobody holds no file");
    std::fs::create_dir(folder.path().join(OPEN_LOCK)).unwrap();
    assert!(wait_while_held(&folder.path().join(OPEN_LOCK)).is_err());
}

/// TDD 33.19: a session a separate copy borrowed is held. TDD 33.18: one that cannot be
/// told of counts as open. Mutations: `LENT_LOCK` left out; an error read as not held.
#[test]
fn both_locks_count_and_so_does_one_that_cannot_be_read() {
    let folder = tempfile::tempdir().unwrap();
    let loan = elsewhere(folder.path(), LENT_LOCK);
    assert_eq!(held_locks(folder.path()), [folder.path().join(LENT_LOCK)]);
    drop(loan);
    std::fs::create_dir(folder.path().join(OPEN_LOCK)).unwrap();
    assert_eq!(held_locks(folder.path()), [folder.path().join(OPEN_LOCK)]);
}

/// The editor starts the Manager once its session's lock is its own, and a previous
/// copy that is still ending holds that up.
#[test]
fn what_waits_for_the_lock_runs_once_it_is_held_and_no_sooner() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let folder = tempfile::tempdir().unwrap();
    let ran = Arc::new(AtomicUsize::new(0));
    let count = |ran: &Arc<AtomicUsize>| {
        let ran = Arc::clone(ran);
        move || {
            ran.fetch_add(1, Ordering::SeqCst);
        }
    };
    let previous = elsewhere(folder.path(), OPEN_LOCK);
    on_a_main_context(|context| {
        hold(folder.path());
        once_held(count(&ran));
        assert_eq!(ran.load(Ordering::SeqCst), 0);
        drop(previous);
        while ran.load(Ordering::SeqCst) == 0 {
            context.iteration(true);
        }
        once_held(count(&ran));
        assert_eq!(ran.load(Ordering::SeqCst), 2, "at once when already held");
    });
}

/// TDD 32.33: an update goes by this for which sessions are to agree. Mutations: a borrowed
/// session taken for one an editor owns; one that cannot be asked about taken for closed.
#[test]
fn a_session_is_owned_by_its_editor_alone_and_when_nobody_can_tell() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!is_owned(dir.path()), "never opened");
    let lent = open_lent_lock(dir.path()).unwrap();
    lent.lock().unwrap();
    assert!(is_open(dir.path()).unwrap() && !is_owned(dir.path()));
    let own = File::create(dir.path().join(OPEN_LOCK)).unwrap();
    assert!(!is_owned(dir.path()), "the file alone");
    own.lock().unwrap();
    assert!(is_owned(dir.path()));

    let unreadable = tempfile::tempdir().unwrap();
    std::fs::create_dir(unreadable.path().join(OPEN_LOCK)).unwrap();
    assert!(
        is_held(&unreadable.path().join(OPEN_LOCK)).is_err(),
        "the control"
    );
    assert!(is_owned(unreadable.path()));
}

/// TDD 8.21: a start waits for whoever holds the session, for a while and no longer, and
/// goes on trying after that. Mutations: tried once; waited for without end; given up.
#[test]
fn a_start_waits_for_an_owner_for_a_while() {
    let folder = tempfile::tempdir().unwrap();
    on_a_main_context(|context| {
        let owner = elsewhere(folder.path(), OPEN_LOCK);
        let begun = Instant::now();
        let short = Duration::from_millis(50);
        assert_eq!(hold_within(folder.path(), short), Found::Held);
        assert!(!is_free_within(folder.path(), short));
        assert!(begun.elapsed() >= 2 * short);
        drop(owner);
        turn_until(context, "the lock", is_had);

        release();
        let owner = elsewhere(folder.path(), OPEN_LOCK);
        std::thread::scope(|threads| {
            threads.spawn(move || {
                std::thread::sleep(short);
                drop(owner);
            });
            assert_eq!(
                hold_within(folder.path(), Duration::from_secs(60)),
                Found::Free
            );
        });
        assert!(is_had());
        assert_eq!(hold_within(folder.path(), short), Found::Free, "again");
    });
}

/// TDD 8.21: a lock that nobody can use holds no start up. Mutation: waited for as if held.
#[test]
fn a_lock_that_cannot_be_used_is_not_waited_for() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join(OPEN_LOCK)).unwrap();
    on_a_main_context(|_| {
        let begun = Instant::now();
        let found = hold_within(folder.path(), Duration::from_secs(60));
        assert_eq!(found, Found::Unusable);
        assert!(begun.elapsed() < Duration::from_secs(30));
    });
}

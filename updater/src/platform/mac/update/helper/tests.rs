use super::*;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|arg| (*arg).to_owned()).collect()
}

#[test]
fn orders_are_taken_whole_or_not_at_all() {
    for name in ["Work", "Vet notes"] {
        let orders = Orders::read(&args(&[PROTOCOL, "60", name]), &crate::testing::host())
            .expect("good orders");
        assert_eq!(orders.wait, Duration::from_secs(60));
        assert_eq!(orders.name.as_ref().map(SessionName::shown), Some(name));
    }
    assert!(
        Orders::read(&args(&[PROTOCOL, "60"]), &crate::testing::host())
            .is_some_and(|o| o.name.is_none())
    );
    for bad in [
        &[][..],
        &[PROTOCOL],
        &["0", "60"],
        &["2", "60"],
        &[PROTOCOL, "-1"],
        &[PROTOCOL, "soon"],
        &[PROTOCOL, "60", ""],
        &[PROTOCOL, "60", "--update-failed=x"],
        &[PROTOCOL, "60", "a\"b"],
        &[PROTOCOL, "60", "Vet", "notes"],
        &[PROTOCOL, "60", "../x"],
        &[PROTOCOL, "60", "Work", "more"],
    ] {
        assert_eq!(
            Orders::read(&args(bad), &crate::testing::host()),
            None,
            "{bad:?}"
        );
    }
}

/// The switch is a mode and not an option: a document may be called anything.
#[test]
fn only_the_first_argument_makes_a_helper() {
    assert!(run_if_asked(&args(&["scribobulate"]), crate::testing::host(), || false).is_none());
    assert!(run_if_asked(
        &args(&["scribobulate", "a.md", HELPER_SWITCH]),
        crate::testing::host(),
        || false
    )
    .is_none());
    assert!(run_if_asked(
        &args(&["scribobulate", "--", HELPER_SWITCH]),
        crate::testing::host(),
        || false
    )
    .is_none());
}

/// An application whose words the test speaks. It is not this process's parent, so it
/// counts as gone.
fn application() -> (UnixStream, Application) {
    let (theirs, socket) = UnixStream::pair().unwrap();
    theirs
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    (theirs, Application { socket, pid: -1 })
}

/// What the wait comes to when the application says `words` and closes its end.
fn after_words(words: &[u8]) -> Result<(), Ending> {
    let (mut theirs, mut application) = application();
    theirs.write_all(words).unwrap();
    theirs.shutdown(std::net::Shutdown::Write).unwrap();
    application.wait_for_its_end(Duration::from_secs(20))
}

/// TDD "A failed update leaves a working application". Mutation: taking a closed socket for
/// the last word lets a crash after `proceed` install the update.
#[test]
fn only_an_application_that_ends_normally_is_updated() {
    assert_eq!(after_words(b"PL"), Ok(()), "the control");
    for (words, what) in [
        (&b""[..], "called off, or crashed before quitting"),
        (b"P", "crashed after it had been told to proceed"),
        (b"L", "ended without a word to proceed"),
        (b"PP", "said something else"),
        (b"x", "said something else"),
    ] {
        assert_eq!(after_words(words), Err(Ending::CalledOff), "{what}");
    }
}

#[test]
fn a_wait_expires() {
    let (_theirs, mut application) = application();
    let waited = application.wait_for_its_end(Duration::from_millis(50));
    assert_eq!(waited, Err(Ending::Expired));
}

/// The one that is still there is this process's real parent.
#[test]
fn an_application_is_there_until_it_is_no_longer_the_parent() {
    let (_theirs, socket) = UnixStream::pair().unwrap();
    let mut application = Application::new(socket).unwrap();
    assert!(application.is_there());
    application.pid += 1;
    assert!(!application.is_there());
}

#[test]
fn a_step_ends_when_the_update_is_called_off() {
    let (theirs, mut application) = application();
    let mut quick = command("/usr/bin/true");
    quick.arg("x");
    assert_eq!(application.run(quick), Ok(true), "the control");
    assert_eq!(application.run(command("/usr/bin/false")), Ok(false));

    drop(theirs);
    let mut long = command("/bin/sleep");
    long.arg("30");
    let since = Instant::now();
    assert_eq!(application.run(long), Err(Ending::CalledOff));
    assert!(
        since.elapsed() < Duration::from_secs(20),
        "it ran to its end"
    );
}

/// What `watch` makes of a copy seen as `seen`, the last for ever after.
fn watched(seen: &[(bool, bool)]) -> Result<(), String> {
    let mut at = 0;
    let look = || {
        let (running, confirmed) = seen[at.min(seen.len() - 1)];
        at += 1;
        Seen { confirmed, running }
    };
    // Short only where it is to run out: a slow machine would reach it in the other cases.
    let runs_out = |does: bool, after| {
        if does {
            after
        } else {
            Duration::from_secs(3600)
        }
    };
    let never_appears = seen
        .iter()
        .all(|&(running, confirmed)| !running && !confirmed);
    let patience = Patience {
        appears: runs_out(never_appears, Duration::from_millis(200)),
        closely: Duration::from_millis(100),
        at_most: runs_out(seen.last() == Some(&(true, false)), Duration::from_secs(1)),
        seldom: Duration::from_millis(100),
    };
    watch(look, &patience)
}

/// TDD 32.22. Mutation: take one that still runs after `closely` for started.
#[test]
fn a_new_copy_is_judged_by_whether_it_runs() {
    let (absent, running, confirmed, gone) =
        ((false, false), (true, false), (true, true), (false, true));
    assert!(watched(&[absent, running, confirmed]).is_ok());
    assert!(watched(&[absent, running]).is_ok(), "not watched for ever");
    // Long past what is watched closely, and not yet at the end of all patience.
    let slow = [running; 8];
    assert!(watched(&[&slow[..], &[confirmed]].concat()).is_ok());
    assert!(
        watched(&[&slow[..], &[absent]].concat()).is_err(),
        "it crashed as it built its windows, late"
    );
    assert!(watched(&[absent, gone]).is_ok(), "it ran and has ended");
    assert!(
        watched(&[absent, running, absent, gone]).is_ok(),
        "it ended as it was looked at"
    );
    assert!(watched(&[absent, running, absent]).is_err(), "it crashed");
    assert!(watched(&[absent]).is_err(), "it never appeared");
}

#[test]
fn a_running_program_is_found_by_its_path() {
    let mut other = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    assert!(is_running(Path::new("/bin/sleep")));
    other.kill().unwrap();
    other.wait().unwrap();
    assert!(!is_running(Path::new("/none/such")));
}

/// TDD 32.33. Mutations: no wait at all; one without an end, which a separate copy would
/// make of it; the bundle replaced under a session that is still open.
#[test]
fn the_editors_are_waited_for_and_one_with_a_session_ends_the_update() {
    let mut looks = 0;
    let gone = editors_gone(
        || {
            looks += 1;
            looks < 4
        },
        || false,
        Duration::from_secs(3600),
    );
    assert_eq!((gone, looks), (Ok(()), 4));

    for (open, expected) in [(false, Ok(())), (true, Err(Ending::Expired))] {
        let since = Instant::now();
        assert_eq!(
            editors_gone(|| true, || open, Duration::from_millis(120)),
            expected
        );
        let waited = since.elapsed();
        assert!(waited >= Duration::from_millis(120), "{waited:?}");
        assert!(waited < Duration::from_secs(20), "{waited:?}");
    }
}

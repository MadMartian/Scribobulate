use super::*;
use crate::platform::update::testing::{Installer, StandIn, ANOTHER_UPDATE, REFUSED_APPROVAL};
use crate::platform::update::Failure as InstallerFailure;
use crate::testing::{downloads, host, with_state_directory, InForce, Signer};
use std::io::{Read, Write};
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const INSTALLER: &[u8] = b"the installer the project signed";
const NEW: &str = "9.9.9";

/// What the server sends, the first time and every time.
#[derive(Clone)]
struct Answer {
    body: Vec<u8>,
    /// Wait for a word before sending the last byte, and break off if none can come.
    held: Option<Arc<Mutex<Receiver<()>>>>,
}

/// A loopback server for one test, and how often it was asked.
struct Server {
    address: String,
    asked: Arc<Mutex<Vec<String>>>,
}

fn serve(answer: Answer) -> Server {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let address = format!("http://{}/m", listener.local_addr().expect("address"));
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let heard = Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            if Arc::strong_count(&heard) == 1 {
                return; // The test is over.
            }
            let mut request = [0u8; 2048];
            let read = stream.read(&mut request).unwrap_or(0);
            let line = String::from_utf8_lossy(&request[..read]);
            let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
            heard.lock().unwrap().push(path);
            let length = answer.body.len();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            let (start, last) = answer.body.split_at(length - 1);
            let _ = stream.write_all(start);
            if let Some(held) = &answer.held {
                if held.lock().unwrap().recv().is_err() {
                    continue;
                }
            }
            let _ = stream.write_all(last);
        }
    });
    Server { address, asked }
}

struct Rig {
    update: Update,
    stand_in: StandIn,
    server: Server,
    /// Lets a held download finish.
    release: Sender<()>,
}

/// An update to [`NEW`], whose server sends `body`, in a state directory of its own.
fn rig(body: &[u8], held: bool, installed: Option<&str>, test: impl FnOnce(Rig)) {
    rig_restarting(None, body, held, installed, test);
}

/// [`rig`], with an installer that starts the session `restart` again.
fn rig_restarting(
    restart: Option<&str>,
    body: &[u8],
    held: bool,
    installed: Option<&str>,
    test: impl FnOnce(Rig),
) {
    let dir = tempfile::tempdir().unwrap();
    with_state_directory(dir.path().join("state"), || {
        let (release, hold) = std::sync::mpsc::channel();
        let server = serve(Answer {
            body: body.to_vec(),
            held: held.then(|| Arc::new(Mutex::new(hold))),
        });
        let signer = Signer::new();
        let _in_force = InForce::new(&server.address, &signer.public_key());
        let stand_in = StandIn::new();
        if let Some(version) = installed {
            stand_in.install(version);
        }
        let update = Update::begin(
            signer.offer(NEW, INSTALLER),
            Source::current().unwrap(),
            stand_in.platform(),
            host(),
            restart.map(|name| host().session(name).expect("a session name")),
            |work| drop(std::thread::spawn(work)),
        );
        test(Rig {
            update,
            stand_in,
            server,
            release,
        });
    });
}

impl Rig {
    /// Poll until `done` says yes to what is said, and return that.
    fn until(&mut self, done: impl Fn(&Now) -> bool) -> Now {
        let started = Instant::now();
        loop {
            let now = self.update.poll();
            if done(&now) {
                return now;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "still {now:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn outcome(&mut self) -> Outcome {
        match self.until(|now| matches!(now, Now::Over(_))) {
            Now::Over(outcome) => outcome,
            other => unreachable!("{other:?}"),
        }
    }

    fn requests(&self) -> usize {
        self.server.asked.lock().unwrap().len()
    }
}

/// How many downloads are still on disk, wherever this process keeps them. There was one:
/// without it, nothing left would say nothing.
fn left() -> usize {
    let made = downloads();
    assert!(!made.is_empty(), "nothing was downloaded");
    made.iter().filter(|folder| folder.exists()).count()
}

fn wait_until_none_is_left() {
    let started = Instant::now();
    while left() > 0 {
        assert!(started.elapsed() < Duration::from_secs(20), "left behind");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// TDD 32.12, 32.15: the whole of it, and nothing before its time.
#[test]
fn a_checked_installer_is_started_and_goes_on_only_when_told() {
    rig(INSTALLER, true, Some("1.4.0"), |mut rig| {
        let now = rig.until(|now| matches!(now, Now::Downloading(n) if *n > 0));
        assert_eq!(now, Now::Downloading(INSTALLER.len() as u64 - 1));
        assert_eq!(rig.stand_in.installer(), Installer::NotStarted);
        rig.release.send(()).unwrap();
        rig.until(|now| *now == Now::Preparing);
        assert_eq!(rig.stand_in.started().unwrap().content, INSTALLER);
        assert_eq!(rig.update.poll(), Now::Preparing, "and it waits");
        rig.stand_in.set(State::Ready);
        assert_eq!(rig.update.poll(), Now::Ready);
        assert_eq!(rig.stand_in.installer(), Installer::Running(State::Ready));
        assert_eq!(
            *rig.server.asked.lock().unwrap(),
            ["/Scribobulate-9.9.9-x64-setup.exe"]
        );

        rig.update.proceed().expect("ready");
        assert_eq!(rig.stand_in.installer(), Installer::Proceeded);
        assert_eq!(left(), 1, "the installer still needs it");
        // TDD 32.13: among the user's own files only where their programs have its rights.
        let state = (host().state_directory)().unwrap();
        let is_the_users = downloads()[0].starts_with(state);
        assert_eq!(is_the_users, !support::privatedir::outranks_the_user());
    });
}

/// TDD 32.13. Mutation: starting what `prepare` could not verify.
#[test]
fn an_installer_that_is_not_the_signed_one_is_never_started() {
    let mut altered = INSTALLER.to_vec();
    altered[0] ^= 1;
    let longer = [INSTALLER, b"x"].concat();
    for (body, why) in [
        (&altered[..], NotUpdated::NotWhatWasSigned),
        (&longer, NotUpdated::NotWhatWasSigned),
        (&INSTALLER[..4], NotUpdated::CutShort),
    ] {
        rig(body, false, None, |mut rig| {
            assert_eq!(rig.outcome(), Outcome::Failed(why));
            assert_eq!(rig.stand_in.installer(), Installer::NotStarted);
            assert_eq!(left(), 0, "and nothing of it is kept");
        });
    }
}

/// TDD 32.17. The server was reached, so saying that it was not would send the reader
/// looking in the wrong place. Mutation: tell it as a check that failed.
#[test]
fn a_download_that_breaks_off_is_said_to_have_failed() {
    rig(INSTALLER, true, None, |rig| {
        let Rig {
            mut update,
            release,
            server: _server,
            ..
        } = rig;
        let started = Instant::now();
        let mut release = Some(release);
        let outcome = loop {
            assert!(started.elapsed() < Duration::from_secs(20), "never over");
            match update.poll() {
                Now::Downloading(received) if received > 0 => drop(release.take()),
                Now::Over(outcome) => break outcome,
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(outcome, Outcome::Failed(NotUpdated::ConnectionLost));
        assert_eq!(left(), 0);
    });
}

/// TDD 32.16.
#[test]
fn a_version_already_installed_is_not_even_downloaded() {
    for installed in [NEW, "10.0.0"] {
        rig(INSTALLER, false, Some(installed), |mut rig| {
            let version = installed.parse().unwrap();
            assert_eq!(rig.outcome(), Outcome::AlreadyInstalled(version));
            assert_eq!(rig.requests(), 0);
            assert_eq!(rig.stand_in.installer(), Installer::NotStarted);
        });
    }
}

/// TDD 32.16. Mutation: without the second look the installer is started.
#[test]
fn a_version_installed_during_the_download_is_not_installed_again() {
    rig(INSTALLER, true, Some("1.4.0"), |mut rig| {
        rig.until(|now| matches!(now, Now::Downloading(n) if *n > 0));
        rig.stand_in.install(NEW);
        rig.release.send(()).unwrap();
        assert_eq!(
            rig.outcome(),
            Outcome::AlreadyInstalled(NEW.parse().unwrap())
        );
        assert_eq!(rig.stand_in.installer(), Installer::NotStarted);
        wait_until_none_is_left();
    });
}

/// A version nobody can read is no reason not to update.
#[test]
fn an_unreadable_installed_version_does_not_stop_an_update() {
    rig(INSTALLER, false, Some("unknown"), |mut rig| {
        rig.until(|now| *now == Now::Preparing);
        assert!(rig.stand_in.started().is_some());
    });
}

/// TDD 32.14.
#[test]
fn an_update_cancelled_while_downloading_leaves_nothing() {
    rig(INSTALLER, true, None, |mut rig| {
        rig.until(|now| matches!(now, Now::Downloading(n) if *n > 0));
        assert_eq!(left(), 1, "the control");
        let Rig {
            update, stand_in, ..
        } = rig;
        drop(update);
        wait_until_none_is_left();
        assert_eq!(stand_in.installer(), Installer::NotStarted);
    });
}

/// TDD 32.14, 32.15. Mutation: an `Update` that lets go of its installer.
#[test]
fn an_update_dropped_after_the_start_cancels_the_installer() {
    for state in [State::Waiting, State::Ready] {
        rig(INSTALLER, false, None, |mut rig| {
            rig.until(|now| *now == Now::Preparing);
            rig.stand_in.set(state);
            drop(rig.update);
            assert_eq!(rig.stand_in.installer(), Installer::Cancelled);
            assert_eq!(left(), 0);
        });
    }
}

/// TDD 32.15. Mutation: `proceed` without its own look at the state.
#[test]
fn an_installer_that_is_not_ready_is_cancelled_instead_of_told_to_go_on() {
    rig(INSTALLER, false, None, |mut rig| {
        rig.until(|now| *now == Now::Preparing);
        assert_eq!(rig.update.proceed(), Err(State::Waiting));
        assert_eq!(rig.stand_in.installer(), Installer::Cancelled);
    });
    rig(INSTALLER, true, None, |rig| {
        assert!(rig.update.proceed().is_err(), "nor is a download");
        assert_eq!(rig.stand_in.installer(), Installer::NotStarted);
    });
}

/// TDD 32.15: the windows return, so the installer starts the instance that was updated.
/// Mutation: start it with no name.
#[test]
fn the_installer_is_told_which_instance_to_start_again() {
    for name in [None, Some("Work")] {
        rig_restarting(name, INSTALLER, false, None, |mut rig| {
            rig.until(|now| *now == Now::Preparing);
            let started = rig.stand_in.started().expect("it was started");
            assert_eq!(started.instance.as_deref(), name);
        });
    }
}

/// TDD 32.18: ready, and yet it does not take the word. Its failure is what starts the
/// application again. Mutation: drop what the installer's `proceed` returned.
#[test]
fn an_installer_that_does_not_take_the_word_is_a_failure() {
    rig(INSTALLER, false, None, |mut rig| {
        rig.until(|now| *now == Now::Preparing);
        rig.stand_in.be_deaf();
        rig.until(|now| *now == Now::Ready);
        assert_eq!(rig.update.proceed(), Err(State::Ended(1)));
        assert_eq!(rig.stand_in.installer(), Installer::Cancelled);
        assert_eq!(left(), 0, "it will never run");
    });
}

/// TDD 32.17.
#[test]
fn an_installer_that_ends_says_why_once_the_disk_was_asked() {
    for (code, why) in [
        (REFUSED_APPROVAL, InstallerFailure::Approval),
        (ANOTHER_UPDATE, InstallerFailure::AnotherUpdate),
        (5, InstallerFailure::Failed),
    ] {
        rig(INSTALLER, false, Some("1.4.0"), |mut rig| {
            rig.until(|now| *now == Now::Preparing);
            rig.stand_in.set(State::Ready);
            assert_eq!(rig.update.poll(), Now::Ready);
            rig.stand_in.set(State::Ended(code));
            assert_eq!(rig.outcome(), Outcome::Failed(NotUpdated::Installer(why)));
            wait_until_none_is_left();
            assert!(rig.update.proceed().is_err(), "and it cannot go on");
        });
    }
    // Another copy installed it at the same moment.
    rig(INSTALLER, false, Some("1.4.0"), |mut rig| {
        rig.until(|now| *now == Now::Preparing);
        rig.stand_in.install(NEW);
        rig.stand_in.set(State::Ended(5));
        assert_eq!(
            rig.outcome(),
            Outcome::AlreadyInstalled(NEW.parse().unwrap())
        );
    });
}

#[test]
fn work_that_never_answers_is_a_failure() {
    let signer = Signer::new();
    let _in_force = InForce::new("http://127.0.0.1:9/m", &signer.public_key());
    let mut update = Update::begin(
        signer.offer(NEW, INSTALLER),
        Source::current().unwrap(),
        StandIn::new().platform(),
        host(),
        None,
        drop,
    );
    assert!(matches!(update.poll(), Now::Over(Outcome::Failed(_))));
}

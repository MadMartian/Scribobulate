//! One update carried out by the real Manager for sessions that are processes of their own:
//! its loop, the installer it starts and the sessions it brings back. What it decides is
//! tested in its own crate (`updating/tests.rs`); what is held here is that its loop does it.
//!
//! Linux, which has a stand-in for the platform in every debug build: its installer is the
//! downloaded file, run by `/bin/sh` (`updater/src/platform/update/driven.rs`).

use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use sessions::messages::{Notice, Reason, Say, Tell, Version, Who};
use sessions::SessionName;
use updater::testing::Signer;

use super::updates::{join, on_a_main_loop, Heard};
use super::{alive, ready, wait_for, Editor, Rig};

const NEW: Version = Version {
    major: 98,
    minor: 0,
    patch: 0,
};

/// Long enough for some looks at the update, which is looked at ten times a second.
const SOME_LOOKS: Duration = Duration::from_millis(500);

fn named(name: &str) -> Who {
    Who::Named(SessionName::parse(name).unwrap())
}

/// A rig whose Manager can update to [`NEW`], and what became of it.
struct Updatable {
    rig: Rig,
    address: String,
    key: String,
    /// What the installer wrote once the Manager had ended: the session it is to start, and
    /// the list as it then was.
    installed: PathBuf,
    /// One line of arguments for each editor the Manager started.
    started: PathBuf,
}

impl Updatable {
    /// `None` where there is no platform to drive.
    fn new() -> Option<Self> {
        if !cfg!(all(target_os = "linux", debug_assertions)) {
            println!("SKIPPED [32.33 real processes]: only a Linux debug build has an installer to drive");
            return None;
        }
        let rig = Rig::new();
        let installed = rig.home.path().join("installed");
        let started = rig.home.path().join("started");
        let installer = format!(
            "while kill -0 \"$1\" 2>/dev/null; do sleep 0.02; done\n\
             {{ echo \"session=$2\"; cat '{}'; }} > '{}.part'\n\
             mv '{1}.part' '{1}'\n",
            rig.state().join("restart.toml").display(),
            installed.display(),
        );
        // The program beside the Manager that it starts as an editor.
        let editor = rig.install.path().join("scribobulate");
        let record = format!("#!/bin/sh\necho \"[$*]\" >> '{}'\n", started.display());
        std::fs::write(&editor, record).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let signer = Signer::new();
        let manifest = signer.manifest_with("98.0.0", installer.as_bytes());
        Some(Self {
            rig,
            address: serve(manifest, installer.into_bytes()),
            key: signer.public_key(),
            installed,
            started,
        })
    }

    fn open(&self, key: &str) -> Editor {
        ready(
            self.rig
                .stand_in(key)
                .env("SCRIB_UPDATE_TEST_ADDRESS", &self.address)
                .env("SCRIB_UPDATE_TEST_KEY", &self.key)
                .env("SCRIB_UPDATE_TEST_INSTALLER", "1")
                .spawn()
                .unwrap(),
        )
    }

    fn installed(&self) -> Option<String> {
        std::fs::read_to_string(&self.installed).ok()
    }

    fn started(&self) -> String {
        std::fs::read_to_string(&self.started).unwrap_or_default()
    }
}

/// The installer for an address that names one, and the manifest for any other.
fn serve(manifest: Vec<u8>, installer: Vec<u8>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/m", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = [0; 2048];
            let read = stream.read(&mut request).unwrap_or(0);
            let line = String::from_utf8_lossy(&request[..read]).into_owned();
            let is_installer = line.lines().next().is_some_and(|l| l.contains("setup"));
            let body = if is_installer { &installer } else { &manifest };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
        }
    });
    address
}

fn has(heard: &Heard, tell: &Tell) -> bool {
    heard.lock().unwrap().contains(tell)
}

fn is_offered(heard: &Heard) -> usize {
    let is_offer =
        |tell: &&Tell| matches!(tell, Tell::Notice(Notice::Updatable { version: NEW, .. }));
    heard.lock().unwrap().iter().filter(is_offer).count()
}

/// TDD 32.33, 32.34, 33.21. The Manager and three sessions, each a process. Mutations: the
/// loop not looking at the update without an event; an editor's answers not passed on; one
/// that joins during the questions not asked; the Manager ending once the last session has;
/// the installer told to go on before; the list not read by the next Manager, or its
/// sessions started without their names.
#[test]
fn an_update_closes_every_session_and_the_next_manager_starts_the_others_again() {
    let Some(updatable) = Updatable::new() else {
        return;
    };
    on_a_main_loop(|wait| {
        let rig = &updatable.rig;
        let (first, second) = (updatable.open("-"), updatable.open("work"));
        let manager = rig.manager_of(&["(everyday)", "work"]);
        let (every, every_heard) = join(rig, Who::Everyday);
        let (work, work_heard) = join(rig, named("work"));
        // This Manager has found nothing yet: it looks, and installs nothing unasked.
        every.say(&Say::Update(NEW)).unwrap();
        wait("the offer", &mut || is_offered(&every_heard) == 1);
        assert!(!has(&every_heard, &Tell::Notice(Notice::Preparing(NEW))));

        every.say(&Say::Update(NEW)).unwrap();
        wait("the first question", &mut || {
            has(&every_heard, &Tell::AskUnsaved)
        });
        let third = updatable.open("spare");
        let (spare, spare_heard) = join(rig, named("spare"));
        // Answered before the Manager's loop has it; an earlier answer would be the last.
        wait("the late one to be known", &mut || {
            rig.said("session spare: editor joined") == 1
        });
        for (one, heard) in [(&every, &every_heard), (&work, &work_heard)] {
            wait("its question", &mut || has(heard, &Tell::AskUnsaved));
            assert!(!has(&spare_heard, &Tell::AskUnsaved), "out of turn");
            one.say(&Say::Asking).unwrap();
            one.say(&Say::Ready).unwrap();
        }
        wait("the late one's question", &mut || {
            has(&spare_heard, &Tell::AskUnsaved)
        });
        spare.say(&Say::Asking).unwrap();
        std::thread::sleep(SOME_LOOKS);
        wait("nothing", &mut || true);
        for heard in [&every_heard, &work_heard, &spare_heard] {
            assert!(!has(heard, &Tell::Close), "one has not agreed");
        }
        spare.say(&Say::Ready).unwrap();
        wait("the word to close", &mut || {
            [&every_heard, &work_heard, &spare_heard]
                .iter()
                .all(|heard| has(heard, &Tell::Close))
        });

        // Each closes as told, and says nothing of it.
        for (link, editor) in [(every, first), (spare, third)] {
            drop(link);
            editor.quit();
        }
        std::thread::sleep(SOME_LOOKS);
        assert!(alive(manager) && updatable.installed().is_none());
        // No session is open now, and an editor is still to end.
        second.quit();
        std::thread::sleep(SOME_LOOKS);
        assert!(alive(manager), "it has the update to finish");
        assert!(updatable.installed().is_none());
        drop(work);
        wait_for("the Manager to end", || !alive(manager));
        wait_for("the installer to go on", || updatable.installed().is_some());
        let installed = updatable.installed().unwrap();
        assert!(installed.starts_with("session=\n"), "{installed}");
        for listed in ["everyday = true", "\"spare\"", "\"work\""] {
            assert!(installed.contains(listed), "{installed}");
        }
        assert_eq!(updatable.started(), "");

        // As the installer starts it.
        let _first = updatable.open("-");
        wait_for("the others", || updatable.started().lines().count() >= 2);
        std::thread::sleep(SOME_LOOKS);
        let mut started: Vec<String> = updatable.started().lines().map(str::to_owned).collect();
        started.sort();
        assert_eq!(started, ["[--instance spare]", "[--instance work]"]);
        assert!(!rig.state().join("restart.toml").exists());
    });
}

/// TDD 32.17, 32.33. Mutations: the closed session not started, or as another one; the
/// reason not told once it is back.
#[test]
fn a_session_that_refuses_at_the_close_brings_back_the_one_that_had_closed() {
    let Some(updatable) = Updatable::new() else {
        return;
    };
    on_a_main_loop(|wait| {
        let rig = &updatable.rig;
        let (first, _second) = (updatable.open("work"), updatable.open("-"));
        let manager = rig.manager_of(&["(everyday)"]);
        let (work, work_heard) = join(rig, named("work"));
        let (every, every_heard) = join(rig, Who::Everyday);
        work.say(&Say::Check).unwrap();
        wait("the offer", &mut || is_offered(&work_heard) == 1);
        work.say(&Say::Update(NEW)).unwrap();
        for (one, heard) in [(&work, &work_heard), (&every, &every_heard)] {
            wait("its question", &mut || has(heard, &Tell::AskUnsaved));
            one.say(&Say::Asking).unwrap();
            one.say(&Say::Ready).unwrap();
        }
        wait("the word to close", &mut || {
            has(&every_heard, &Tell::Close) && has(&work_heard, &Tell::Close)
        });
        drop(work);
        first.quit();
        every.say(&Say::NotClosing).unwrap();
        wait("it to be called off", &mut || {
            has(&every_heard, &Tell::GoOn)
        });
        wait_for("the closed one", || !updatable.started().is_empty());
        assert_eq!(updatable.started(), "[--instance work]\n");
        let (_back, heard) = join(rig, named("work"));
        let told = Tell::Notice(Notice::NotUpdated {
            version: Some(NEW),
            why: Reason::Refused,
        });
        wait("the reason", &mut || has(&heard, &told));
        assert!(alive(manager) && updatable.installed().is_none());
    });
}

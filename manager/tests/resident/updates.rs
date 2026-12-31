//! The update checks as the real Manager's loop makes them, for editors that join it,
//! against a release server of the test's own.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sessions::messages::{Address, FromManager, Link, Notice, Say, Tell, Who};
use updater::testing::Signer;

use super::{alive, ready, wait_for, Editor, Rig};

/// A server that answers every request with news of a version, after `delay`.
struct Releases {
    address: String,
    key: String,
    asked: Arc<AtomicUsize>,
}

fn releases(delay: Duration) -> Releases {
    let signer = Signer::new();
    let body = signer.manifest("98.0.0");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/m", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let _ = stream.read(&mut [0; 2048]);
            count.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(delay);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    Releases {
        address,
        key: signer.public_key(),
        asked,
    }
}

impl Releases {
    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    /// The everyday session's stand-in, whose Manager asks here.
    fn open(&self, rig: &Rig) -> Editor {
        ready(
            rig.stand_in("-")
                .env("SCRIB_UPDATE_TEST_ADDRESS", &self.address)
                .env("SCRIB_UPDATE_TEST_KEY", &self.key)
                .spawn()
                .unwrap(),
        )
    }
}

pub(super) type Heard = Arc<Mutex<Vec<Tell>>>;

pub(super) fn join(rig: &Rig, who: Who) -> (Link, Heard) {
    let heard: Heard = Arc::default();
    let hear = Arc::clone(&heard);
    let link = Address::of(&rig.state())
        .unwrap()
        .join(who, move |from| {
            if let FromManager::Told(tell) = from {
                hear.lock().unwrap().push(tell);
            }
        })
        .unwrap();
    (link, heard)
}

/// Run `body` with a main context of its own, which a connection is read from.
pub(super) fn on_a_main_loop(body: impl FnOnce(&dyn Fn(&str, &mut dyn FnMut() -> bool))) {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            body(&|what, held| {
                wait_for(what, || {
                    while context.iteration(false) {}
                    held()
                });
            });
        })
        .expect("the context is this test's");
}

fn has_news(heard: &Heard) -> bool {
    let heard = heard.lock().unwrap();
    let is_news = |tell: &Tell| matches!(tell, Tell::Notice(Notice::Available(_)));
    heard.iter().any(is_news)
}

pub(super) fn is_greeted(heard: &Heard) -> bool {
    !heard.lock().unwrap().is_empty()
}

/// TDD 32.4, 33.20. Mutations: no scheduled check; the loop not waking for its result; what
/// a gone editor showed left unshown.
#[test]
fn a_scheduled_check_is_made_and_its_news_moves() {
    on_a_main_loop(|wait| {
        let (rig, releases) = (Rig::new(), releases(Duration::from_millis(500)));
        std::fs::create_dir_all(rig.state()).unwrap();
        let record = "automatic = true\nasked = true\nlaunched = true\n";
        std::fs::write(rig.state().join("updates.toml"), record).unwrap();
        let session = releases.open(&rig);
        rig.manager_of(&["(everyday)"]);
        let (first, one) = join(&rig, Who::Everyday);
        wait("the first to join", &mut || is_greeted(&one));
        let (second, two) = join(&rig, Who::Everyday);
        wait("the second to join", &mut || is_greeted(&two));
        wait("the news", &mut || has_news(&one));
        assert!(!has_news(&two));
        drop(first);
        wait("it to move", &mut || has_news(&two));
        session.quit();
        // An editor still connected keeps the Manager, its lock or not.
        drop(second);
        wait_for("the end", || rig.endings() == 1);
    });
}

/// TDD 32.7. Mutations: a requested check never fetched; the Manager ending while a reader
/// waits; an editor's second line never heard.
#[test]
fn a_check_a_reader_waits_for_outlives_the_last_session() {
    on_a_main_loop(|wait| {
        let (rig, releases) = (Rig::new(), releases(Duration::from_secs(1)));
        let session = releases.open(&rig);
        let manager = rig.manager_of(&["(everyday)"]);
        let (link, heard) = join(&rig, Who::Separate);
        link.say(&Say::Front).unwrap();
        link.say(&Say::Check).unwrap();
        wait("the request", &mut || releases.asked() == 1);
        session.quit();
        wait("the answer", &mut || has_news(&heard));
        wait_for("the end", || !alive(manager));
    });
}

/// TDD 32.3. Mutation: a yes whose check waits for the next look.
#[test]
fn a_yes_checks_at_once() {
    on_a_main_loop(|wait| {
        let (rig, releases) = (Rig::new(), releases(Duration::ZERO));
        let _session = releases.open(&rig);
        rig.manager_of(&["(everyday)"]);
        let (link, heard) = join(&rig, Who::Everyday);
        wait("to join", &mut || is_greeted(&heard));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(releases.asked(), 0);
        link.say(&Say::Automatic(true)).unwrap();
        wait("the request", &mut || releases.asked() == 1);
        wait("the news", &mut || has_news(&heard));
    });
}

/// TDD 32.8. Mutation: the loop waiting for an event with no limit while a check is to
/// come.
#[test]
fn a_failed_check_is_tried_again_while_nothing_happens() {
    on_a_main_loop(|wait| {
        let rig = Rig::new();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/m", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        // Closed unanswered, which is a check that failed.
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                drop(stream);
                count.fetch_add(1, Ordering::SeqCst);
            }
        });
        std::fs::create_dir_all(rig.state()).unwrap();
        let record = "automatic = true\nasked = true\nlaunched = true\n";
        std::fs::write(rig.state().join("updates.toml"), record).unwrap();
        let session = ready(
            rig.stand_in("-")
                .env("SCRIB_UPDATE_TEST_ADDRESS", &address)
                .env("SCRIB_UPDATE_TEST_KEY", Signer::new().public_key())
                .env("SCRIB_UPDATE_TEST_INTERVAL_MS", "200")
                .spawn()
                .unwrap(),
        );
        rig.manager_of(&["(everyday)"]);
        let (_link, heard) = join(&rig, Who::Everyday);
        wait("to join", &mut || is_greeted(&heard));
        wait("it to be tried again", &mut || {
            asked.load(Ordering::SeqCst) >= 3
        });
        session.quit();
    });
}

/// Mutation: an answer that could not be written not tried again before the Manager ends.
#[test]
fn an_answer_that_could_not_be_written_is_written_before_it_ends() {
    on_a_main_loop(|wait| {
        let rig = Rig::new();
        let record = rig.state().join("updates.toml");
        // A folder in its place takes no write.
        std::fs::create_dir_all(&record).unwrap();
        let session = rig.open("work");
        rig.manager_of(&["work"]);
        let (link, heard) = join(&rig, Who::Separate);
        wait("to join", &mut || is_greeted(&heard));
        link.say(&Say::Automatic(false)).unwrap();
        wait("to be heard", &mut || heard.lock().unwrap().len() == 2);
        std::fs::remove_dir(&record).unwrap();
        session.quit();
        wait_for("the end", || rig.endings() == 1);
        wait_for("the answer", || {
            std::fs::read_to_string(&record).is_ok_and(|text| text.contains("asked = true"))
        });
    });
}

/// TDD 33.18, 33.19. The lock of a session may be one that cannot be waited for; its editor
/// would end with the Manager. Mutation: the locks alone looked at.
#[test]
fn a_connected_editor_keeps_the_manager_without_a_lock() {
    on_a_main_loop(|wait| {
        let rig = Rig::new();
        let session = rig.open("-");
        let manager = rig.manager_of(&["(everyday)"]);
        let (link, heard) = join(&rig, Who::Everyday);
        wait("to join", &mut || is_greeted(&heard));
        session.quit();
        wait_for("the lock to be let go", || {
            rig.said("session (everyday): ended") == 1
        });
        super::stays(manager);
        drop(link);
        wait_for("the end", || !alive(manager));
    });
}

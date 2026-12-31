//! What this editor does with what the session manager says, against a stand-in for the
//! Manager that listens where the real one would. What the Manager decides is tested in
//! its own crate.

use super::*;
use crate::app::sessionsaveas;
use crate::testpump::{drain_for, until, Clock};
use crate::window::testkit::{test_app_suffixed, ReaderBefore, Teardown};
use messages::{Address, Editor, FromEditor, Leaving, Notice as Told, Reason, Who};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use updater::platform::update::testing::StandIn;
use updater::testing::{InForce, Signer};

/// A loopback server that answers every request with nothing, and counts them.
pub(in crate::app) struct Server {
    address: String,
    requests: Arc<Mutex<usize>>,
}

impl Server {
    fn new() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let address = format!("http://{}/m", listener.local_addr().expect("address"));
        let requests: Arc<Mutex<usize>> = Arc::default();
        let counted = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                // Ends with the test: only this thread is left holding the count.
                if Arc::strong_count(&counted) == 1 {
                    return;
                }
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request);
                *counted.lock().unwrap() += 1;
                let _ = stream.write_all(
                    b"HTTP/1.1 200 Answer\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        Self { address, requests }
    }

    pub(in crate::app) fn requests(&self) -> usize {
        *self.requests.lock().unwrap()
    }
}

/// Who joined, each with the way to answer it.
type Joins = Arc<Mutex<Vec<(Who, Option<Editor>)>>>;

/// The session manager, stood in for: who joined, what each said, and a way to answer.
pub(in crate::app) struct Manager {
    joins: Joins,
    said: Arc<Mutex<Vec<Say>>>,
    _leaving: Leaving,
}

impl Manager {
    pub(in crate::app) fn listening() -> Self {
        let state = sessions::statehome::app_state_directory().expect("a state folder");
        std::fs::create_dir_all(&state).unwrap();
        let listener = Address::of(&state).unwrap().elect().unwrap().unwrap();
        let joins: Joins = Arc::default();
        let said: Arc<Mutex<Vec<Say>>> = Arc::default();
        let (joined, heard) = (Arc::clone(&joins), Arc::clone(&said));
        let leaving = listener
            .serve(
                |_| true,
                move |who, editor| {
                    joined.lock().unwrap().push((who, Some(editor)));
                    let heard = Arc::clone(&heard);
                    Box::new(move |from| {
                        if let FromEditor::Said(say) = from {
                            heard.lock().unwrap().push(say);
                        }
                    })
                },
            )
            .unwrap();
        Self {
            joins,
            said,
            _leaving: leaving,
        }
    }

    pub(in crate::app) fn joined(&self) -> Vec<Who> {
        let joins = self.joins.lock().unwrap();
        joins.iter().map(|(who, _)| who.clone()).collect()
    }

    /// To the editor that joined last.
    pub(in crate::app) fn tells(&self, tell: Tell) {
        until(Clock::Worker, "an editor to have joined", || {
            !self.joins.lock().unwrap().is_empty()
        });
        let joins = self.joins.lock().unwrap();
        joins
            .last()
            .unwrap()
            .1
            .as_ref()
            .unwrap()
            .tell(&tell)
            .unwrap();
    }

    pub(in crate::app) fn drops_the_connection(&self) {
        self.joins.lock().unwrap().last_mut().unwrap().1 = None;
    }

    pub(in crate::app) fn drops_the_first_connection(&self) {
        self.joins.lock().unwrap().first_mut().unwrap().1 = None;
    }

    /// What was said, less the news that a window came to the front, which the display
    /// decides.
    pub(in crate::app) fn heard(&self) -> Vec<Say> {
        let said = self.said.lock().unwrap();
        said.iter()
            .filter(|say| **say != Say::Front)
            .cloned()
            .collect()
    }

    pub(in crate::app) fn heard_front(&self) -> bool {
        self.said.lock().unwrap().contains(&Say::Front)
    }

    /// Wait until `say` has been said `times` times.
    pub(in crate::app) fn hears(&self, say: Say, times: usize) {
        until(Clock::Worker, &format!("{say:?}"), || {
            self.heard().iter().filter(|said| **said == say).count() >= times
        });
    }
}

/// Everything a test needs, in a state folder of its own.
pub(in crate::app) struct Rig {
    pub(in crate::app) app: Application,
    pub(in crate::app) window: gtk::ApplicationWindow,
    pub(in crate::app) server: Server,
    _source: InForce,
}

/// Run `body` as an editor with nothing yet said about updates. `flags` are what GLib has
/// it carry, which decide nothing here.
fn launched(name: &str, flags: gtk::gio::ApplicationFlags, body: impl FnOnce(&Rig)) {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = Teardown::new();
        // A notice in a rig's window counts as seen, whatever the desktop activates.
        let _reader = ReaderBefore::new(true);
        end_waiting();
        managerlink::reset_for_test();
        READY.set(false);
        HELD.take();
        updateclose::reset_for_test();
        BEHIND.take();
        FOUND.set(None);
        updateclose::over();
        GREETED.set(false);
        TEST_LIMIT.set(None);
        #[cfg(target_os = "macos")]
        {
            SERVED.set(false);
            UNTIL_SERVED.take();
        }
        let (server, signer) = (Server::new(), Signer::new());
        let source = InForce::new(&server.address, &signer.public_key());
        let id = format!("com.extollit.scribobulate.integrationtest.{name}");
        let app = if flags.is_empty() {
            let app = Application::new(Some(&id), flags);
            app.register(gtk::gio::Cancellable::NONE).unwrap();
            app
        } else {
            test_app_suffixed(name)
        };
        add_actions(&app);
        let window = crate::window::new_window(&app, "updates", "body\n", None);
        body(&Rig {
            app,
            window,
            server,
            _source: source,
        });
        // No timer of a try for a Manager outlives its test.
        managerlink::reset_for_test();
    });
}

/// [`launched`] as an editor that holds its session.
pub(in crate::app) fn rig(name: &str, body: impl FnOnce(&Rig)) {
    launched(name, gtk::gio::ApplicationFlags::empty(), body);
}

/// [`rig`], begun and joined to a stand-in Manager.
pub(in crate::app) fn joined(name: &str, body: impl FnOnce(&Rig, &Manager)) {
    rig(name, |rig| {
        let manager = Manager::listening();
        begin(&rig.app);
        managerlink::join_unless_joined();
        until(Clock::Worker, "the join", || rig.automatic().is_enabled());
        body(rig, &manager);
    });
}

impl Rig {
    pub(in crate::app) fn toast(&self) -> crate::window::UpdateToast {
        crate::winstate::chrome(&self.window)
            .unwrap()
            .update_toast
            .clone()
    }

    fn is_on(&self, name: &str) -> bool {
        self.app.is_action_enabled(name)
    }

    fn automatic(&self) -> SimpleAction {
        self.app
            .lookup_action(AUTOMATIC)
            .and_downcast::<SimpleAction>()
            .unwrap()
    }

    pub(in crate::app) fn check(&self) {
        self.app.activate_action(CHECK, None);
    }

    pub(in crate::app) fn notice(&self) -> Option<Notice> {
        self.toast().notice()
    }

    pub(in crate::app) fn shows(&self, what: &str, is_it: impl Fn(Option<Notice>) -> bool) {
        until(Clock::Worker, what, || is_it(self.notice()));
    }

    pub(in crate::app) fn status(&self) -> String {
        let chrome = crate::winstate::chrome(&self.window).unwrap();
        let text = chrome.status.borrow().label_text();
        text
    }

    /// Whether a status message with `words` is up, even beneath another.
    pub(in crate::app) fn status_holds(&self, words: &str) -> bool {
        holds(&self.window, words)
    }

    /// The reader's file is gone, as the status bar of the rig's window has it.
    fn loses_its_file(&self) -> &'static str {
        let lost = "The file was deleted";
        let tab = crate::winstate::state(&self.window).unwrap();
        tab.backing_loss
            .set(Some(crate::winstate::BackingLoss::Deleted));
        let chrome = crate::winstate::chrome(&self.window).unwrap();
        chrome.status.borrow_mut().set_base(lost);
        lost
    }

    fn says(&self, words: &str) {
        until(Clock::Worker, words, || self.status().contains(words));
    }

    /// Click the button for `label` in whichever window has the notice.
    pub(in crate::app) fn click_anywhere(&self, label: &str) {
        let button = self
            .app
            .windows()
            .iter()
            .filter_map(|window| crate::winstate::chrome(window.downcast_ref()?))
            .filter(|chrome| chrome.update_toast.notice().is_some())
            .find_map(|chrome| {
                find_button(chrome.update_toast.widget_for_test().upcast_ref(), label)
            })
            .unwrap_or_else(|| panic!("no {label:?} button"));
        button.emit_clicked();
    }
}

pub(in crate::app) fn find_button(root: &gtk::Widget, label: &str) -> Option<gtk::Button> {
    if let Some(button) = root.downcast_ref::<gtk::Button>() {
        if button.label().as_deref() == Some(label) {
            return Some(button.clone());
        }
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = find_button(&widget, label) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

/// This copy's version, as a message carries it.
fn own() -> messages::Version {
    let text = updater::running_version();
    let mut numbers = text.split('.').map(|number| number.parse().unwrap());
    let mut next = || numbers.next().unwrap();
    messages::Version {
        major: next(),
        minor: next(),
        patch: next(),
    }
}

pub(in crate::app) const NEW: messages::Version = messages::Version {
    major: 98,
    minor: 0,
    patch: 0,
};

fn is_available(notice: Option<Notice>) -> bool {
    matches!(notice, Some(Notice::Available { .. }))
}

/// TDD 32.1, 32.2: the question is shown once there is a window, and counts once it has
/// been on screen. Mutations: show it before [`begin`] or drop it; report it unseen.
#[gtktest::test]
fn the_question_is_shown_when_there_is_a_window_and_counted_once_seen() {
    rig("update.question", |rig| {
        let manager = Manager::listening();
        managerlink::join_unless_joined();
        until(Clock::Worker, "the join", || rig.automatic().is_enabled());
        manager.tells(Tell::Automatic(Consent::Unasked));
        manager.tells(Tell::Notice(Told::Question));
        until(Clock::Worker, "it to be heard", || {
            HELD.with_borrow(|held| held.len() == 2)
        });
        assert_eq!(rig.notice(), None, "held for a window");
        begin(&rig.app);
        assert_eq!(rig.notice(), Some(Notice::Question));
        manager.hears(Say::QuestionSeen, 1);
        rig.click_anywhere("No Thanks");
        assert_eq!(rig.notice(), None);
        manager.hears(Say::Automatic(false), 1);
        assert_eq!(rig.server.requests(), 0);
    });
}

/// TDD 32.2: a question nobody has seen has not been put. Mutation: report it when it is
/// put up.
#[gtktest::test]
fn a_question_waiting_for_the_corner_does_not_count_as_put() {
    joined("update.unseen", |rig, manager| {
        let chrome = crate::winstate::chrome(&rig.window).unwrap();
        chrome.recovery_toast.set_visible(true);
        manager.tells(Tell::Notice(Told::Question));
        rig.shows("the question, waiting", |n| n == Some(Notice::Question));
        // Free for an instant, as in a switch of tabs.
        chrome.recovery_toast.set_visible(false);
        chrome.recovery_toast.set_visible(true);
        crate::testpump::settle_idles();
        crate::testpump::drain_for(Clock::Worker, Duration::from_millis(200));
        assert_eq!(manager.heard(), [], "nobody has seen it");
        chrome.recovery_toast.set_visible(false);
        assert!(rig.toast().widget_for_test().get_visible());
        manager.hears(Say::QuestionSeen, 1);
    });
}

/// TDD 32.3, 33.14, 33.20: the menu follows the standing answer and changes it, and an
/// answer given elsewhere takes the question down here. Mutations: keep the tick of this
/// process's own; leave the question up; take it down for the answer given at joining.
#[gtktest::test]
fn the_menu_follows_the_standing_answer_and_changes_it() {
    joined("update.menu", |rig, manager| {
        let ticked = || is_automatic(&rig.app);
        manager.tells(Tell::Automatic(Consent::Off));
        manager.tells(Tell::Notice(Told::Question));
        rig.shows("the question, past a greeting of off", |n| {
            n == Some(Notice::Question)
        });
        manager.tells(Tell::Automatic(Consent::On));
        until(Clock::Worker, "the tick", ticked);
        assert_eq!(rig.notice(), None, "answered in another session");

        rig.app.activate_action(AUTOMATIC, None);
        assert!(!ticked());
        manager.hears(Say::Automatic(false), 1);
        manager.tells(Tell::Notice(Told::Question));
        rig.shows("a question", |n| n == Some(Notice::Question));
        rig.app.activate_action(AUTOMATIC, None);
        assert_eq!(rig.notice(), None, "answered on the menu");
        manager.hears(Say::Automatic(true), 1);
    });
}

/// TDD 32.4, 32.6, 33.20: one notice, naming the version, that leaves the keyboard alone;
/// what the reader does with it is said, and one answered elsewhere is taken down.
/// Mutations: say nothing of a dismissal or a skip; leave a withdrawn notice up.
#[gtktest::test]
fn a_newer_version_is_shown_and_what_becomes_of_it_is_said() {
    joined("update.news", |rig, manager| {
        let focus = || gtk::prelude::GtkWindowExt::focus(&rig.window);
        let before = focus();
        manager.tells(Tell::Notice(Told::Available(NEW)));
        rig.shows("the news", is_available);
        assert!(rig.status().contains("98.0.0"), "{}", rig.status());
        assert_eq!(focus(), before, "the keyboard stays where it was");
        rig.click_anywhere("Dismiss");
        manager.hears(Say::Dismiss(NEW), 1);

        manager.tells(Tell::Notice(Told::Available(NEW)));
        rig.shows("the news again", is_available);
        rig.click_anywhere("Skip This Version");
        manager.hears(Say::Skip(NEW), 1);
        assert_eq!(rig.notice(), None);

        manager.tells(Tell::Notice(Told::Available(NEW)));
        rig.shows("the news once more", is_available);
        let other = messages::Version { patch: 1, ..NEW };
        manager.tells(Tell::Withdraw(other));
        crate::testpump::drain_for(Clock::Worker, Duration::from_millis(200));
        assert!(is_available(rig.notice()), "another version's");
        manager.tells(Tell::Withdraw(NEW));
        rig.shows("it to be withdrawn", |n| n.is_none());
    });
}

/// TDD 32.16: found out before it is announced. Mutation: announce whatever is on disk.
#[gtktest::test]
fn a_version_already_on_disk_is_said_to_be_installed() {
    let stand_in = StandIn::new();
    stand_in.install("98.0.0");
    joined("update.ondisk", |rig, manager| {
        let _in_force = stand_in.in_force();
        manager.tells(Tell::Notice(Told::Available(NEW)));
        let version = "98.0.0".parse().unwrap();
        rig.shows("that it is installed", |n| {
            n == Some(Notice::AlreadyInstalled { version })
        });
    });
}

/// TDD 32.7: the reader is answered whatever the Manager found, and a second request joins
/// the first. Mutations: ask twice; show an answer nobody waits for; keep a failure up.
#[gtktest::test]
fn a_check_the_reader_asks_for_is_answered() {
    joined("update.reader", |rig, manager| {
        rig.check();
        rig.check();
        manager.hears(Say::Check, 1);
        manager.tells(Tell::Notice(Told::NoneKnown(None)));
        rig.says("No version newer");
        assert_eq!(manager.heard(), [Say::Check]);

        rig.check();
        manager.tells(Tell::Notice(Told::CheckFailed(Reason::GithubError(503))));
        rig.shows(
            "the failure",
            |n| matches!(n, Some(Notice::Failed { why }) if why.contains("503")),
        );

        rig.check();
        manager.tells(Tell::Notice(Told::UpToDate(own())));
        rig.says("latest version");
        assert_eq!(
            rig.notice(),
            None,
            "a failure since put right is taken down"
        );
        assert!(!is_automatic(&rig.app), "asking is not consenting");

        // Nobody waits: it is not shown.
        manager.tells(Tell::Notice(Told::CheckFailed(Reason::Unreachable)));
        manager.tells(Tell::Automatic(Consent::On));
        until(Clock::Worker, "the later message", || {
            is_automatic(&rig.app)
        });
        assert_eq!(rig.notice(), None);
    });
}

/// TDD 33.20, plan § Security: no answer is a failed check that offers the release page,
/// and never reads as having the latest version. Mutations: no time limit; say nothing at
/// its end; keep the check pending for ever.
#[gtktest::test]
fn a_check_the_manager_never_answers_has_failed() {
    joined("update.unanswered", |rig, manager| {
        TEST_LIMIT.set(Some(Duration::from_millis(300)));
        let status = rig.status();
        rig.check();
        manager.hears(Say::Check, 1);
        rig.shows("the failure", |n| {
            n == Some(Notice::Unanswered {
                why: "the session manager did not answer",
            })
        });
        assert!(!rig.status().contains("latest"), "{}", rig.status());
        assert_ne!(rig.status(), status);
        rig.check();
        manager.hears(Say::Check, 2);
    });
}

/// TDD 33.18: a Manager that goes before it has said anything may be one that was ending,
/// and another is joined. Mutation: updates turned off by it.
#[gtktest::test]
fn a_manager_that_goes_before_it_has_spoken_is_joined_again() {
    joined("update.unspoken", |rig, manager| {
        manager.drops_the_connection();
        until(Clock::Worker, "the next join", || {
            manager.joined().len() == 2 && rig.automatic().is_enabled()
        });
        assert!(rig.is_on(CHECK));
        assert_eq!(managerlink::starts_for_test(), 0, "one was there to join");
    });
}

/// TDD 33.18: with no Manager to be had the editor goes on, updates off and nothing said but
/// the log, and joins none that comes later. A check the reader waits for is answered.
/// Mutations: the window closed or a dialog shown; an action left on; the check left to its
/// time limit; joined all the same.
#[gtktest::test]
fn an_editor_with_no_manager_to_be_had_goes_on_without_updates() {
    rig("update.unreachable", |rig| {
        let log = support::testlog::capture();
        begin(&rig.app);
        sessionsaveas::add_action(&rig.app);
        rig.check();
        assert!(is_waiting() && rig.is_on(CHECK), "the control");
        assert!(rig.is_on(sessionsaveas::SAVE_AS), "the control");
        managerlink::give_up_for_test();
        rig.shows("the check answered", |notice| {
            matches!(notice, Some(Notice::Unanswered { .. }))
        });
        assert!(!rig.is_on(CHECK) && !rig.is_on(AUTOMATIC));
        assert!(!rig.is_on(sessionsaveas::SAVE_AS));
        assert!(rig.status_holds("The session manager could not be started. Updates are off"));
        assert!(!rig.status_holds("stopped unexpectedly"));
        assert!(log
            .records()
            .iter()
            .any(|r| r.level == log::Level::Warn && r.message.contains("updates are off")));
        let is_dialog = |window: gtk::Widget| window.is::<gtk::MessageDialog>();
        assert!(!gtk::Window::list_toplevels().into_iter().any(is_dialog));
        assert_eq!(
            rig.app.windows(),
            [rig.window.clone().upcast::<gtk::Window>()]
        );

        let manager = Manager::listening();
        let starts = managerlink::starts_for_test();
        managerlink::join_unless_joined();
        drain_for(Clock::Worker, Duration::from_secs(1));
        assert!(manager.joined().is_empty());
        assert_eq!(managerlink::starts_for_test(), starts);
        assert!(!rig.is_on(CHECK) && !rig.is_on(AUTOMATIC));
    });
}

/// [`joined`], the Manager having spoken, so that its loss is one for good.
fn taken_on(name: &str, body: impl FnOnce(&Rig, &Manager)) {
    joined(name, |rig, manager| {
        manager.tells(Tell::Automatic(Consent::On));
        until(Clock::Worker, "the tick", || is_automatic(&rig.app));
        body(rig, manager);
    });
}

fn holds(window: &gtk::ApplicationWindow, words: &str) -> bool {
    let chrome = crate::winstate::chrome(window).unwrap();
    let is_held = chrome.status.borrow().holds(words);
    is_held
}

const STOPPED: &str =
    "The session manager stopped unexpectedly. Updates are off until Scribobulate is started again";

fn loses(rig: &Rig, manager: &Manager) {
    manager.drops_the_connection();
    until(Clock::Worker, "updates off", || !rig.is_on(CHECK));
}

/// TDD 33.18: the question and news of a version are withdrawn with the Manager that was to
/// hear the answer, and none is joined again though one listens. Mutations: an action left
/// on; a notice left up; joined again.
#[gtktest::test]
fn a_manager_lost_turns_updates_off_for_good() {
    let notices = [
        Told::Question,
        Told::Available(NEW),
        Told::Updatable {
            version: NEW,
            size: 1,
        },
    ];
    for (index, told) in notices.into_iter().enumerate() {
        taken_on(&format!("update.lost{index}"), |rig, manager| {
            manager.tells(Tell::Notice(told));
            rig.shows("the notice", |notice| notice.is_some());
            assert!(rig.is_on(CHECK) && rig.is_on(AUTOMATIC), "the control");
            loses(rig, manager);
            assert!(!rig.is_on(AUTOMATIC));
            assert_eq!(rig.notice(), None, "{told:?}");
            drain_for(Clock::Worker, Duration::from_secs(1));
            assert_eq!(manager.joined().len(), 1);
            assert_eq!(managerlink::starts_for_test(), 0);
        });
    }
}

/// TDD 33.18: each window says so in its status bar, and not for good. Mutations: nothing
/// said; in one window only; the line left up; put beneath a message already there.
#[gtktest::test]
fn a_lost_manager_is_said_in_every_window_for_a_while() {
    taken_on("update.lostsaid", |rig, manager| {
        let other = crate::window::new_window(&rig.app, "more", "text\n", None);
        assert!(!holds(&rig.window, STOPPED) && !holds(&other, STOPPED));
        let chrome = crate::winstate::chrome(&rig.window).unwrap();
        chrome.push_timed_notice("another message", Duration::from_secs(60));
        loses(rig, manager);
        assert!(rig.status().contains(STOPPED), "{}", rig.status());
        assert!(holds(&rig.window, STOPPED) && holds(&other, STOPPED));
        rig.says(STOPPED);
        until(Clock::Worker, "the line to go", || {
            !holds(&rig.window, STOPPED) && !holds(&other, STOPPED)
        });
    });
}

/// TDD 32.22: a new version has started once its Manager is given up, too. Mutation: only
/// a Manager's word counts.
#[cfg(target_os = "macos")]
#[gtktest::test]
fn what_waits_for_a_manager_goes_on_once_none_is_to_be_had() {
    rig("update.servedbynone", |rig| {
        begin(&rig.app);
        let ran = std::rc::Rc::new(std::cell::Cell::new(false));
        let done = std::rc::Rc::clone(&ran);
        once_a_manager_serves(move || done.set(true));
        managerlink::join_unless_joined();
        assert!(!ran.get(), "the control");
        managerlink::give_up_for_test();
        until(Clock::Worker, "it to go on", || ran.get());
    });
}

/// TDD 33.18, 16.16. Mutation: said over a lost file.
#[gtktest::test]
fn a_lost_manager_does_not_cover_a_lost_file() {
    taken_on("update.lostfile", |rig, manager| {
        let lost = rig.loses_its_file();
        loses(rig, manager);
        assert!(!rig.status_holds(STOPPED));
        assert_eq!(rig.status(), lost);
    });
}

/// TDD 32.18: the status bar says what the notice does, for a while, and not over a lost
/// file. Mutations: nothing said there; the line left up; said over a lost file.
#[gtktest::test]
fn a_failed_update_is_said_in_the_status_bar_too() {
    rig("update.toldstatus", |rig| {
        let line = "Scribobulate was not updated: ";
        crate::app::remember_failed_update(Some(updater::platform::update::Failure::InUse));
        begin(&rig.app);
        rig.says(line);
        until(Clock::Worker, "the line to go", || !rig.status_holds(line));
        assert!(rig.notice().is_some(), "the notice stays");

        let lost = rig.loses_its_file();
        crate::app::updatefailed::add_action(&rig.app);
        rig.app
            .activate_action("update-failed", Some(&"in-use".to_variant()));
        assert!(rig.notice().is_some() && !rig.status_holds(line));
        assert_eq!(rig.status(), lost);
    });
}

/// TDD 33.18. Mutation: the check left to its time limit.
#[gtktest::test]
fn a_check_out_when_the_manager_goes_is_answered() {
    taken_on("update.lostcheck", |rig, manager| {
        rig.check();
        manager.hears(Say::Check, 1);
        loses(rig, manager);
        assert!(!is_waiting());
        assert!(matches!(rig.notice(), Some(Notice::Unanswered { .. })));
    });
}

/// TDD 33.18: word of a failure and of a version installed already needs no Manager.
/// Mutation: every update notice withdrawn.
#[gtktest::test]
fn word_of_a_failure_or_an_installed_version_outlasts_the_manager() {
    let notices = [
        Told::NotUpdated {
            version: Some(NEW),
            why: Reason::InstallerFailed,
        },
        Told::Installed(NEW),
    ];
    for (index, told) in notices.into_iter().enumerate() {
        taken_on(&format!("update.stays{index}"), |rig, manager| {
            manager.tells(Tell::Notice(told));
            rig.shows("the notice", |notice| notice.is_some());
            let shown = rig.notice();
            loses(rig, manager);
            assert_eq!(rig.notice(), shown);
        });
    }
}

/// TDD 33.18: what is held for later goes too: news behind a failure, and what came before
/// there was a window to say it in. Mutations: either kept.
#[gtktest::test]
fn what_was_held_back_for_later_goes_with_the_manager() {
    taken_on("update.lostbehind", |rig, manager| {
        manager.tells(Tell::Notice(Told::NotUpdated {
            version: Some(NEW),
            why: Reason::InstallerFailed,
        }));
        rig.shows("the failure", |notice| notice.is_some());
        manager.tells(Tell::Notice(Told::Question));
        manager.tells(Tell::Notice(Told::Available(NEW)));
        until(Clock::Worker, "the news to wait", || {
            BEHIND.with_borrow(|behind| behind.question && behind.news.is_some())
        });
        loses(rig, manager);
        BEHIND.with_borrow(|behind| assert!(!behind.question && behind.news.is_none()));
    });
    rig("update.lostheld", |rig| {
        let manager = Manager::listening();
        managerlink::join_unless_joined();
        until(Clock::Worker, "the join", || rig.is_on(AUTOMATIC));
        manager.tells(Tell::Notice(Told::Question));
        until(Clock::Worker, "it to be held", || {
            HELD.with_borrow(|held| !held.is_empty())
        });
        loses(rig, &manager);
        begin(&rig.app);
        assert_eq!(rig.notice(), None);
    });
}

/// An editor without its session's lock depends on no Manager: a check it asks for is made as
/// a separate copy's. Mutation: joined as a session, which the end of would end its updates.
#[gtktest::test]
fn an_editor_without_its_lock_checks_as_a_separate_copy() {
    rig("update.nolock", |rig| {
        let manager = Manager::listening();
        managerlink::await_the_lock();
        begin(&rig.app);
        rig.check();
        until(Clock::Worker, "the join", || !manager.joined().is_empty());
        assert_eq!(manager.joined(), [Who::Separate]);
    });
}

/// TDD 33.18: a main loop held past the limit is not taken for no Manager. Mutation: the
/// limit looked at before the try.
#[gtktest::test]
fn a_late_try_that_finds_a_manager_joins_it() {
    rig("update.late", |rig| {
        begin(&rig.app);
        managerlink::join_unless_joined();
        managerlink::give_up_for_test();
        let _manager = Manager::listening();
        until(Clock::Worker, "the join", || rig.automatic().is_enabled());
    });
}

/// TDD 32.9: with no Manager the menu item is unavailable. Mutation: leave it usable.
#[gtktest::test]
fn the_menu_item_waits_for_a_manager() {
    rig("update.nomanager", |rig| {
        begin(&rig.app);
        assert!(!rig.automatic().is_enabled());
        let _manager = Manager::listening();
        managerlink::join_unless_joined();
        until(Clock::Worker, "the item", || rig.automatic().is_enabled());
    });
}

/// TDD 32.8: the status bar alone says so, for a moment, and whatever it says already
/// matters more. Mutations: a notice; push the message on top; show one turned off.
#[gtktest::test]
fn a_scheduled_check_that_failed_says_so_in_the_status_bar_alone() {
    joined("update.quiet", |rig, manager| {
        let quiet = Tell::CheckFailedQuietly(Reason::GithubError(503));
        manager.tells(Tell::Automatic(Consent::On));
        until(Clock::Worker, "the tick", || is_automatic(&rig.app));
        let chrome = crate::winstate::chrome(&rig.window).unwrap();
        let status = rig.status();
        let other = chrome.status.borrow_mut().push("Not being backed up");
        manager.tells(quiet);
        crate::testpump::drain_for(Clock::Worker, Duration::from_millis(200));
        assert_eq!(rig.status(), "Not being backed up");
        chrome.status.borrow_mut().pop(other);
        assert!(rig.status().contains("503"), "beneath it: {}", rig.status());
        assert!(rig.status().starts_with("Could not check for updates"));
        assert_eq!(rig.notice(), None);
        chrome.retract_info_notices();
        assert_eq!(rig.status(), status);

        let tab = crate::winstate::state(&rig.window).unwrap();
        tab.backing_loss
            .set(Some(crate::winstate::BackingLoss::Deleted));
        let lost = "The file was deleted";
        chrome.status.borrow_mut().set_base(lost);
        manager.tells(quiet);
        crate::testpump::drain_for(Clock::Worker, Duration::from_millis(200));
        assert_eq!(rig.status(), lost, "a lost file stays reported");
        tab.backing_loss.set(None);
        chrome.status.borrow_mut().set_base(&status);

        manager.tells(Tell::Automatic(Consent::Off));
        manager.tells(quiet);
        crate::testpump::drain_for(Clock::Worker, Duration::from_millis(200));
        assert_eq!(rig.status(), status, "turned off, nothing is said");
    });
}

/// TDD 32.18: a failed update told by this launch is not replaced by what nobody asked
/// for. Mutation: put the question over it.
#[gtktest::test]
fn a_failed_update_is_told_by_the_copy_that_has_the_windows() {
    rig("update.told", |rig| {
        let manager = Manager::listening();
        let told = || match rig.notice() {
            Some(Notice::NotUpdated { version: None, why }) => why,
            other => panic!("expected a failed update, got {other:?}"),
        };
        let argv = ["scribobulate", "--update-failed=in-use"].map(str::to_owned);
        crate::app::remember_failed_update(crate::app::update_failed_argv(argv.into()).0);
        begin(&rig.app);
        assert!(told().contains("in use"));
        managerlink::join_unless_joined();
        manager.tells(Tell::Notice(Told::Question));
        manager.tells(Tell::Notice(Told::Available(NEW)));
        manager.tells(Tell::Automatic(Consent::On));
        // What is above a quiet message goes, so that one would show.
        let chrome = crate::winstate::chrome(&rig.window).unwrap();
        chrome.retract_info_notices();
        manager.tells(Tell::CheckFailedQuietly(Reason::GithubError(503)));
        until(Clock::Worker, "the consent", || is_automatic(&rig.app));
        // Long enough for news to have been shown, as it is at the end.
        crate::testpump::drain_for(Clock::Worker, Duration::from_millis(500));
        assert!(told().contains("in use"));
        assert!(!rig.status().contains("503"), "{}", rig.status());
        assert!(!manager.heard().contains(&Say::QuestionSeen));
        rig.click_anywhere("Dismiss");
        rig.shows("the news that waited", is_available);

        crate::app::updatefailed::add_action(&rig.app);
        let odd = "<b>odd</b>".to_variant();
        rig.app.activate_action("update-failed", Some(&odd));
        assert_eq!(told(), "the installer failed");
    });
}

/// An editor may run on while the Manager is upgraded, or start after. Mutations: take the
/// Manager's "latest" as this copy's; announce what this copy already is.
#[gtktest::test]
fn latest_is_judged_against_this_copy() {
    joined("update.versions", |rig, manager| {
        for tell in [Told::UpToDate(NEW), Told::NoneKnown(Some(NEW))] {
            rig.check();
            manager.tells(Tell::Notice(tell));
            rig.shows("that a newer one is out", is_available);
            rig.click_anywhere("Dismiss");
        }
        rig.check();
        manager.tells(Tell::Notice(Told::Available(own())));
        rig.says("latest version");
        assert_eq!(rig.notice(), None);
        // A Manager that knows of nothing as late as this copy.
        let older = messages::Version {
            major: 0,
            minor: 0,
            patch: 0,
        };
        for tell in [Told::UpToDate(older), Told::Available(older)] {
            let chrome = crate::winstate::chrome(&rig.window).unwrap();
            chrome.retract_info_notices();
            assert!(!rig.status().contains("announced"), "{}", rig.status());
            rig.check();
            manager.tells(Tell::Notice(tell));
            rig.says("No version newer");
            assert!(!rig.status().contains("latest"), "{}", rig.status());
        }
        // Unasked, it is not spoken of at all.
        manager.tells(Tell::Notice(Told::Available(own())));
        manager.tells(Tell::Automatic(Consent::On));
        until(Clock::Worker, "the later message", || {
            is_automatic(&rig.app)
        });
        crate::testpump::drain_for(Clock::Worker, Duration::from_millis(200));
        assert_eq!(rig.notice(), None);
    });
}

/// The plan: a skip from a copy that keeps no connection reaches a Manager that runs, on a
/// connection kept until the Manager says it back, and nothing else it says is kept.
/// Mutations: keep the skip for a connection that never comes; drop the connection at once;
/// keep a dismissal.
fn passes_on_its_skip(rig: &Rig) {
    begin(&rig.app);
    heed(&rig.app, Answer::Skip("98.0.0".parse().unwrap()));
    assert!(!managerlink::is_skipping_for_test(), "none runs");

    let manager = Manager::listening();
    rig.check();
    manager.hears(Say::Check, 1);
    manager.tells(Tell::Notice(Told::Available(NEW)));
    rig.shows("the news", is_available);
    rig.click_anywhere("Skip This Version");
    manager.hears(Say::Skip(NEW), 1);
    assert_eq!(manager.joined(), [Who::Separate, Who::Separate]);
    assert!(managerlink::is_skipping_for_test());
    manager.tells(Tell::Withdraw(NEW));
    until(Clock::Worker, "it to be heard", || {
        !managerlink::is_skipping_for_test()
    });
}

#[gtktest::test]
fn a_separate_copy_passes_on_the_version_it_skips() {
    launched(
        "update.separateskip",
        gtk::gio::ApplicationFlags::NON_UNIQUE,
        |rig| {
            managerlink::this_is_a_separate_copy();
            passes_on_its_skip(rig);
        },
    );
}

/// A guest of a session held elsewhere keeps no connection either.
#[gtktest::test]
fn a_guest_passes_on_the_version_it_skips() {
    rig("update.guestskip", |rig| {
        let _guest = crate::session::HeldElsewhereGuard::set();
        passes_on_its_skip(rig);
    });
}

/// Mutations: the timer of an answered check left to run; its busy message left up.
#[gtktest::test]
fn an_answered_check_leaves_no_time_limit_behind() {
    joined("update.answered", |rig, manager| {
        TEST_LIMIT.set(Some(Duration::from_secs(3)));
        rig.check();
        rig.says("Checking for updates");
        manager.tells(Tell::Notice(Told::UpToDate(own())));
        rig.says("latest version");
        crate::testpump::drain_for(Clock::Worker, Duration::from_millis(3500));
        assert_eq!(rig.notice(), None);
        // What is above the busy message goes, so that it would show.
        let chrome = crate::winstate::chrome(&rig.window).unwrap();
        chrome.retract_info_notices();
        assert!(!rig.status().contains("Checking"), "{}", rig.status());
    });
}

/// Mutation: a "latest" shown to a reader who asked nothing.
#[gtktest::test]
fn an_answer_nobody_asked_for_is_not_shown() {
    joined("update.order", |rig, manager| {
        let status = rig.status();
        manager.tells(Tell::Notice(Told::UpToDate(own())));
        manager.tells(Tell::Automatic(Consent::On));
        until(Clock::Worker, "the later message", || {
            is_automatic(&rig.app)
        });
        assert_eq!(rig.status(), status);
    });
}

/// TDD 32.3: what an older copy remembered stays in the session file until the Manager's
/// record is on disk. Mutations: write the session without it before then, or with it
/// after.
#[gtktest::test]
fn the_session_a_closing_window_writes_keeps_the_old_answers() {
    rig("update.close", |rig| {
        let old: toml::Table = toml::from_str("automatic = true\nskipped = \"9.0.0\"\n").unwrap();
        crate::session::amend(|s| s.updates = Some(old.clone()));
        assert!(crate::session::load().windows.is_empty(), "the control");
        rig.window.present();
        rig.window.close();
        until(Clock::Idle, "the session to be written", || {
            !crate::session::load().windows.is_empty()
        });
        assert_eq!(crate::session::load().updates, Some(old));

        let state = sessions::statehome::app_state_directory().unwrap();
        std::fs::write(state.join(sessions::statehome::UPDATE_RECORD), "").unwrap();
        crate::session::amend(|s| s.show_toolbar = false);
        assert_eq!(crate::session::load().updates, None);
    });
}

/// TDD 32.5: the document prompts and the passing notice have the corner first, and this
/// one comes back. Mutation: leave any of the four out of the list it is built with.
#[gtktest::test]
fn the_notice_gives_way_to_every_notice_about_a_document() {
    rig("update.corner", |rig| {
        let shown = || rig.toast().widget_for_test().get_visible();
        show(&rig.app, &rig.window, Notice::Question);
        assert!(shown());
        let chrome = crate::winstate::chrome(&rig.window).unwrap();
        for (what, other) in [
            ("conflict", &chrome.conflict_toast),
            ("recovery", &chrome.recovery_toast),
            ("backing loss", &chrome.backing_loss_toast),
            ("passing notice", chrome.info_toast.widget()),
        ] {
            other.set_visible(true);
            assert!(!shown(), "two in one corner cover each other: {what}");
            assert!(rig.notice().is_some(), "waiting: {what}");
            other.set_visible(false);
            assert!(shown(), "after the {what}");
        }
    });
}

/// TDD 32.9. A test sees no source unless it supplies one, as a build with no key.
/// Mutation: ask the Manager all the same.
#[gtktest::test]
fn a_build_with_no_key_offers_no_automatic_checks_and_asks_nothing() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = Teardown::new();
        end_waiting();
        managerlink::reset_for_test();
        assert!(Source::current().is_none(), "the control");
        let app = test_app_suffixed("update.keyless");
        add_actions(&app);
        let window = crate::window::new_window(&app, "updates", "body\n", None);
        let toast = crate::winstate::chrome(&window)
            .unwrap()
            .update_toast
            .clone();
        enable_automatic(&app, true);
        assert!(!app.lookup_action(AUTOMATIC).unwrap().is_enabled());
        app.activate_action(CHECK, None);
        assert!(!is_waiting());
        assert!(matches!(toast.notice(), Some(Notice::Failed { why }) if why.contains("key")));
    });
}

/// The plan: a separate copy starts no Manager and keeps no connection; its check joins
/// the one that runs for as long as it takes. Mutations: join as a session; stay joined;
/// wait out the limit where none runs.
#[gtktest::test]
fn a_separate_copy_joins_for_its_check_alone() {
    launched(
        "update.separate",
        gtk::gio::ApplicationFlags::NON_UNIQUE,
        |rig| {
            managerlink::this_is_a_separate_copy();
            begin(&rig.app);
            managerlink::start_manager_and_join();
            heed(&rig.app, Answer::NoAutomaticChecks);
            rig.check();
            assert!(!is_waiting(), "none runs: the answer is at once");
            assert!(matches!(rig.notice(), Some(Notice::Unanswered { .. })));

            let manager = Manager::listening();
            rig.check();
            manager.hears(Say::Check, 1);
            assert_eq!(manager.joined(), [Who::Separate]);
            manager.tells(Tell::Notice(Told::UpToDate(own())));
            rig.says("latest version");
            assert!(!managerlink::is_joined());
            assert!(!rig.automatic().is_enabled());

            rig.check();
            manager.hears(Say::Check, 2);
            manager.drops_the_connection();
            rig.shows("that no answer came", |n| {
                n == Some(Notice::Unanswered {
                    why: "the session manager stopped",
                })
            });
            assert!(!rig.status_holds("Updates are off"));
            assert_eq!(managerlink::starts_for_test(), 0, "it starts none");
        },
    );
}

/// An editor that could reach no session bus carries `NON_UNIQUE`, holds its session and
/// hears the news. Mutation: a separate copy told by that flag.
#[gtktest::test]
fn an_editor_with_no_session_bus_still_keeps_its_connection() {
    let flags = gtk::gio::ApplicationFlags::NON_UNIQUE;
    launched("update.nobus", flags, |rig| {
        let manager = Manager::listening();
        begin(&rig.app);
        managerlink::start_manager_and_join();
        until(Clock::Worker, "the join", || rig.automatic().is_enabled());
        assert_eq!(manager.joined(), [Who::Everyday]);
    });
}

/// TDD 32.19. Mutations: offered to a copy built from source; to a guest or a separate copy;
/// where the Manager says it cannot be installed.
#[gtktest::test]
fn the_update_is_offered_only_to_a_copy_the_next_start_brings_back() {
    let version: Version = "98.0.0".parse().unwrap();
    rig("update.offered", |_| {
        let offered = news(version, Install::AndRestart, Origin::Published);
        assert_eq!(offered, Notice::Updatable { version });
        let closing = news(version, Install::AndClose, Origin::Published);
        assert_eq!(closing, Notice::UpdatableToClose { version });
        for (install, origin) in [
            (Install::No, Origin::Published),
            (Install::AndRestart, Origin::FromSource),
            (Install::AndClose, Origin::FromSource),
        ] {
            assert_eq!(
                news(version, install, origin),
                Notice::Available { version, origin }
            );
        }
        managerlink::this_is_a_separate_copy();
        for install in [Install::AndRestart, Install::AndClose] {
            assert!(matches!(
                news(version, install, Origin::Published),
                Notice::Available { .. }
            ));
        }
    });
}

mod held_tests;

/// TDD 33.18: lost while the version is looked for on disk. Mutation: offered all the same.
#[gtktest::test]
fn a_check_whose_manager_goes_during_the_look_at_the_disk_has_failed() {
    taken_on("update.lostlook", |rig, manager| {
        rig.check();
        manager.hears(Say::Check, 1);
        manager.drops_the_connection();
        // Lost, and not yet acted on: that is queued behind this.
        until(Clock::Worker, "the loss", managerlink::is_over);
        assert!(is_waiting() && rig.is_on(CHECK), "the control");
        found(&rig.app, NEW, Install::AndRestart);
        let why = "the session manager is not running";
        rig.shows("that it failed", |notice| {
            notice == Some(Notice::Unanswered { why })
        });
    });
}

//! Updates at the GTK edge: the two Help commands, the first-time question, the checks and
//! what is said about them (TDD §32). Every decision is `updater`'s.
//!
//! **A check runs on GLib's pool, one at a time** ([`UNDERWAY`]), in one of `docio`'s
//! slots: owned text goes in and owned bytes come out, and the verdict is taken back here. A check asked for while one
//! is underway joins it rather than starting a second, and is answered by it.
//!
//! **Nothing is sent without consent.** An automatic check starts only in
//! [`check_if_due`], whose rule is `updater::check_is_due`; the other route is the reader's
//! own Check for Updates.

use crate::winstate::BusyNotice;
use gtk::gio::SimpleAction;
use gtk::glib;
use gtk::prelude::*;
use gtk::Application;
use std::cell::{Cell, RefCell};
use updater::{Answer, Failure, Finding, Notice, Offer, Opening, Origin, Source, Version};

/// Help ▸ Check for Updates.
pub(super) const CHECK: &str = "check-for-updates";
/// Help ▸ Check for Updates Automatically.
pub(super) const AUTOMATIC: &str = "automatic-updates";

/// Who a check is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For {
    /// The reader, who asked and is always answered.
    Reader,
    /// Nobody in particular: it speaks of a version worth announcing, and of a failure in
    /// the status bar alone.
    Schedule,
}

thread_local! {
    /// The check underway, if any.
    static UNDERWAY: Cell<Option<For>> = const { Cell::new(None) };
    /// "Checking for updates…", while a check the reader asked for takes a while.
    static BUSY: RefCell<Option<BusyNotice>> = const { RefCell::new(None) };
    /// The version last announced by a scheduled check, so that a copy left running for
    /// days announces it once.
    static ANNOUNCED: Cell<Option<Version>> = const { Cell::new(None) };
}

/// The check underway, held by the future that runs it. However that ends, the next check
/// can begin; one that ends without an answer, as when something in it panics, has failed,
/// and whoever it was for hears so (TDD 32.7).
struct Underway(glib::WeakRef<Application>);

impl Underway {
    /// It has its answer: who is it for?
    fn answered(self) -> Option<For> {
        UNDERWAY.take()
    }
}

impl Drop for Underway {
    fn drop(&mut self) {
        BUSY.take();
        let Some(whom) = UNDERWAY.take() else { return };
        // Later: this may be the middle of a panic.
        let app = self.0.clone();
        glib::idle_add_local_once(move || {
            if let Some(app) = app.upgrade() {
                answer(&app, whom, Finding::Failed(Failure::cut_short()));
            }
        });
    }
}

/// Register the two commands.
pub(super) fn add_actions(app: &Application) {
    let check = SimpleAction::new(CHECK, None);
    check.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| start_check(&app, For::Reader)
    ));
    app.add_action(&check);

    let can_check = Source::current().is_some();
    let on = can_check && crate::session::load().updates.automatic;
    let automatic = SimpleAction::new_stateful(AUTOMATIC, None, &on.to_variant());
    // A build that could believe no answer has nothing to turn on (TDD 32.9).
    automatic.set_enabled(can_check);
    automatic.connect_change_state(glib::clone!(
        #[weak]
        app,
        move |_, value| {
            if let Some(on) = value.and_then(|v| v.get::<bool>()) {
                choose(&app, on);
            }
        }
    ));
    app.add_action(&automatic);
}

/// What a launch does about updates, once it has a window to say anything in, and from
/// then on while the application runs.
///
/// Not in a process beside the one that holds the session: the question, the consent and
/// the time of the last check are that one's.
pub(super) fn begin(app: &Application) {
    log::info!("updates: this copy is {}", Origin::MARK);
    // What an update that was cut off left behind.
    super::updating::remove_downloads();
    // Ahead of the question and of any news, which would take its place.
    let has_told = super::updatefailed::tell(app);
    if Source::current().is_none() || crate::session::is_held_elsewhere() {
        return;
    }
    match updater::opening(&crate::session::load().updates) {
        Opening::Remember => crate::session::amend(|s| s.updates.launched = true),
        Opening::Ask if !has_told => ask(app),
        Opening::Ask | Opening::Nothing => {}
    }
    if !has_told {
        check_if_due(app);
    }
    glib::timeout_add_local(
        updater::RECHECK_INTERVAL,
        glib::clone!(
            #[weak]
            app,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                check_if_due(&app);
                glib::ControlFlow::Continue
            }
        ),
    );
}

/// Put the first-time question, once. Its being on screen is what counts as having asked: one
/// still waiting for the corner when the application closes is put at the next launch.
fn ask(app: &Application) {
    let Some(window) = super::setup::front_window(app) else {
        return;
    };
    show(app, &window, Notice::Question);
    if let Some(chrome) = crate::winstate::chrome(&window) {
        chrome
            .update_toast
            .when_seen(|| crate::session::amend(|s| s.updates.asked = true));
    }
}

/// The reader's answer about automatic checks, from the question or the menu: in force at
/// once, in every window, and saved now so that a crash keeps it.
fn choose(app: &Application, on: bool) {
    let Some(action) = app
        .lookup_action(AUTOMATIC)
        .and_downcast::<gtk::gio::SimpleAction>()
    else {
        return;
    };
    action.set_state(&on.to_variant());
    log::info!(
        "updates: automatic checks {}",
        if on { "on" } else { "off" }
    );
    crate::session::amend(|s| {
        s.updates.automatic = on;
        s.updates.asked = true;
    });
    crate::window::withdraw_update_notices(app, |n| matches!(n, Notice::Question));
    if on {
        check_if_due(app);
    }
}

/// Whether automatic checks are on in this process.
fn is_automatic(app: &Application) -> bool {
    app.action_state(AUTOMATIC)
        .and_then(|state| state.get::<bool>())
        .unwrap_or(false)
}

/// Check now if the schedule says so.
fn check_if_due(app: &Application) {
    let saved = crate::session::load().updates;
    if is_automatic(app) && updater::check_is_due(&saved, now()) {
        start_check(app, For::Schedule);
    }
}

/// Seconds since 1970.
fn now() -> i64 {
    glib::DateTime::now_utc().map_or(0, |now| now.to_unix())
}

/// Fetch and judge the manifest, or join the check already doing so.
fn start_check(app: &Application, whom: For) {
    let Some(source) = Source::current() else {
        if whom == For::Reader {
            let why = "this copy was built without the project's key".to_owned();
            say(app, Notice::Failed { why });
        }
        return;
    };
    // There is news enough, and the notice about it is not to be replaced.
    if super::updating::is_underway() {
        if whom == For::Reader {
            super::updating::show_again(app);
        }
        return;
    }
    let underway = UNDERWAY.get();
    if whom == For::Reader {
        // Whichever check answers, it now answers the reader.
        UNDERWAY.set(Some(For::Reader));
        let chrome = super::setup::front_window(app).and_then(|w| crate::winstate::chrome(&w));
        BUSY.set(chrome.map(|c| BusyNotice::arm(&c, "Checking for updates…")));
    }
    if underway.is_some() {
        return;
    }
    UNDERWAY.set(Some(whom));
    let app = app.downgrade();
    let check = Underway(app.clone());
    glib::MainContext::default().spawn_local(async move {
        let fetched = crate::docio::fetch_update(source.clone()).await;
        let newest = crate::session::load().updates.newest;
        let finding = updater::conclude(
            fetched,
            updater::running_version(),
            newest.as_deref(),
            Origin::current(),
            source.keys(),
            crate::limits::MAX_INSTALLER_BYTES,
        );
        if let Some(version) = finding.announced() {
            keep(|updates| updater::remember(updates, version));
        }
        let finding = for_this_copy(finding).await;
        let whom = check.answered();
        if let (Some(app), Some(whom)) = (app.upgrade(), whom) {
            answer(&app, whom, finding);
        }
    });
}

/// `finding` as it is for this copy: a version already on disk is not offered, and the
/// download is taken out of an offer this copy cannot install. Both are the platform's to
/// say, off the main thread, because it looks at the disk.
async fn for_this_copy(finding: Finding) -> Finding {
    let Finding::Newer(offer) = finding else {
        return finding;
    };
    if offer.download.is_none() {
        return finding;
    }
    let platform = crate::handin::platform();
    crate::docio::work_on_update(move || {
        if let Some(version) = updater::installed_at_least(&platform, offer.version) {
            return Finding::Installed(version);
        }
        Finding::Newer(Offer {
            download: offer.download.filter(|_| platform.can_update_itself()),
            ..offer
        })
    })
    .await
}

/// Save what came of a check, unless it was a rehearsal's: the published copy shares the
/// session and would go by it (TDD 32.10).
fn keep(change: impl FnOnce(&mut crate::session::UpdateSession)) {
    if Source::current().is_some_and(|source| source.is_genuine()) {
        crate::session::amend(|s| change(&mut s.updates));
    }
}

/// Act on what a check for `whom` found.
fn answer(app: &Application, whom: For, finding: Finding) {
    match &finding {
        Finding::Failed(failure) => log::warn!("updates: check failed: {}", failure.logged),
        found => {
            log::info!("updates: check found {found:?}");
            // Only an answer counts, so a check that failed is tried again within the hour.
            keep(|updates| updates.last_check = Some(now()));
        }
    }
    let running = updater::running_version();
    if super::updating::is_underway() {
        return; // Begun while the check was out, from an earlier notice.
    }
    match (whom, finding) {
        (For::Reader, Finding::Newer(offer)) => announce(app, offer),
        (For::Schedule, Finding::Newer(offer)) if is_news(app, offer.version) => {
            announce(app, offer);
        }
        (For::Reader, Finding::Installed(version)) => {
            say(app, Notice::AlreadyInstalled { version });
        }
        (For::Schedule, Finding::Installed(version)) if is_news(app, version) => {
            ANNOUNCED.set(Some(version));
            say(app, Notice::AlreadyInstalled { version });
        }
        (For::Schedule, Finding::Newer(_) | Finding::Installed(_)) => {}
        (For::Schedule, Finding::Failed(failure)) => {
            // Turned off while the check was out: the reader wants to hear nothing.
            if let Some(window) = super::setup::front_window(app).filter(|_| is_automatic(app)) {
                crate::window::mention_failed_check(&window, failure.told);
            }
        }
        (For::Schedule, Finding::UpToDate | Finding::NoneKnown) => {}
        (For::Reader, Finding::UpToDate) => up_to_date(
            app,
            &format!("Scribobulate {running} is the latest version."),
        ),
        (For::Reader, Finding::NoneKnown) => up_to_date(
            app,
            &format!("No version newer than {running} has been announced."),
        ),
        (For::Reader, Finding::Failed(failure)) => {
            say(app, Notice::Failed { why: failure.told });
        }
    }
}

/// Whether a check nobody asked for should speak of `version`.
fn is_news(app: &Application, version: updater::Version) -> bool {
    // Turned off while the check was out: the reader wants to hear nothing.
    is_automatic(app)
        && ANNOUNCED.get() != Some(version)
        && updater::is_worth_announcing(version, &crate::session::load().updates)
}

fn up_to_date(app: &Application, text: &str) {
    // An older notice, such as a failure, is no longer true.
    crate::window::withdraw_update_notices(app, |n| !matches!(n, Notice::Question));
    if let Some(window) = super::setup::front_window(app) {
        crate::window::show_up_to_date_notice(&window, text);
    }
}

/// Say that a newer version is out.
pub(super) fn announce(app: &Application, offer: Offer) {
    ANNOUNCED.set(Some(offer.version));
    let is_guest = crate::session::is_held_elsewhere();
    say(app, Notice::about(offer, Origin::current(), is_guest));
}

/// Show `notice` in the window in front.
pub(super) fn say(app: &Application, notice: Notice) {
    match super::setup::front_window(app) {
        Some(window) => show(app, &window, notice),
        None => log::info!("updates: no window to say so in"),
    }
}

fn show(app: &Application, window: &gtk::ApplicationWindow, notice: Notice) {
    let weak = app.downgrade();
    crate::window::show_update_notice(app, window, notice, move |answer| {
        if let Some(app) = weak.upgrade() {
            heed(&app, answer);
        }
    });
}

/// Do what the reader answered.
fn heed(app: &Application, answer: Answer) {
    match answer {
        Answer::CheckAutomatically => choose(app, true),
        Answer::NoAutomaticChecks => choose(app, false),
        Answer::ReadNotes(version) => crate::links::open_url(&updater::release_page(version)),
        Answer::OpenReleasePage(version) => {
            let page = version.map_or_else(updater::latest_release_page, updater::release_page);
            crate::links::open_url(&page);
        }
        Answer::UpdateAndRestart(offer) => super::updating::start(app, offer),
        Answer::Cancel => super::updating::cancel(app),
        Answer::Skip(version) => {
            log::info!("updates: {version} skipped");
            keep(|updates| updates.skipped = Some(version.to_string()));
        }
        Answer::Dismiss => {}
    }
}

/// The notices up in any window.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn notices_for_test(app: &Application) -> Vec<Notice> {
    app.windows()
        .iter()
        .filter_map(|window| crate::winstate::chrome(window.downcast_ref()?))
        .filter_map(|chrome| chrome.update_toast.notice())
        .collect()
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) mod gtk_integration_tests {
    use super::*;
    use crate::session::UpdateSession;
    use crate::testpump::{until, Clock};
    use crate::window::testkit::{test_app_suffixed, ReaderBefore, Teardown};
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};
    use updater::testing::{InForce, Signer};

    /// A loopback server that gives every request the answer last set, and counts them.
    pub(in crate::app) struct Server {
        address: String,
        state: Arc<Mutex<(u16, Vec<u8>, usize)>>,
        installer: Arc<Mutex<Vec<u8>>>,
    }

    impl Server {
        fn new() -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            let address = format!("http://{}/m", listener.local_addr().expect("address"));
            let state = Arc::new(Mutex::new((404, Vec::new(), 0)));
            let theirs = Arc::clone(&state);
            let installer: Arc<Mutex<Vec<u8>>> = Arc::default();
            let file = Arc::clone(&installer);
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { return };
                    // Ends with the test: only this thread is left holding the state.
                    if Arc::strong_count(&theirs) == 1 {
                        return;
                    }
                    let mut request = [0u8; 2048];
                    let read = stream.read(&mut request).unwrap_or(0);
                    let is_manifest = request[..read].starts_with(b"GET /m ");
                    let (status, body) = {
                        let mut state = theirs.lock().unwrap();
                        state.2 += 1;
                        if is_manifest {
                            (state.0, state.1.clone())
                        } else {
                            (200, file.lock().unwrap().clone())
                        }
                    };
                    let head = format!(
                        "HTTP/1.1 {status} Answer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                }
            });
            Self {
                address,
                state,
                installer,
            }
        }

        /// What any address but the manifest's gives.
        pub(in crate::app) fn has_installer(&self, content: &[u8]) {
            *self.installer.lock().unwrap() = content.to_vec();
        }

        pub(in crate::app) fn answers(&self, status: u16, body: Vec<u8>) {
            let mut state = self.state.lock().unwrap();
            (state.0, state.1) = (status, body);
        }

        pub(in crate::app) fn requests(&self) -> usize {
            self.state.lock().unwrap().2
        }
    }

    /// Everything a test of this module needs, in a session directory of its own.
    pub(in crate::app) struct Rig {
        pub(in crate::app) app: Application,
        pub(in crate::app) window: gtk::ApplicationWindow,
        pub(in crate::app) server: Server,
        pub(in crate::app) signer: Signer,
        _source: InForce,
    }

    pub(in crate::app) fn rig(name: &str, saved: UpdateSession, body: impl FnOnce(&Rig)) {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = Teardown::new();
            // A notice in a rig's window counts as seen, whatever the desktop activates.
            let _reader = ReaderBefore::new(true);
            UNDERWAY.set(None);
            ANNOUNCED.set(None);
            crate::session::amend(|s| s.updates = saved);
            let (server, signer) = (Server::new(), Signer::new());
            let source = InForce::new(&server.address, &signer.public_key());
            let app = test_app_suffixed(name);
            add_actions(&app);
            let window = crate::window::new_window(&app, "updates", "body\n", None);
            body(&Rig {
                app,
                window,
                server,
                signer,
                _source: source,
            });
        });
    }

    impl Rig {
        fn toast(&self) -> crate::window::UpdateToast {
            crate::winstate::chrome(&self.window)
                .unwrap()
                .update_toast
                .clone()
        }

        pub(in crate::app) fn notice(&self) -> Option<Notice> {
            self.toast().notice()
        }

        pub(in crate::app) fn status(&self) -> String {
            let chrome = crate::winstate::chrome(&self.window).unwrap();
            let text = chrome.status.borrow().label_text();
            text
        }

        /// Click the notice's button for `answer`.
        fn click(&self, label: &str) {
            let button = find_button(self.toast().widget_for_test().upcast_ref(), label)
                .unwrap_or_else(|| panic!("no {label:?} button"));
            button.emit_clicked();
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

        /// Run `start` and wait for the check it begins to be answered.
        pub(in crate::app) fn checked(&self, start: impl FnOnce()) {
            let before = self.server.requests();
            start();
            until(Clock::Worker, "the check to be answered", || {
                self.server.requests() > before && UNDERWAY.get().is_none()
            });
        }

        fn due_again(&self) {
            crate::session::amend(|s| s.updates.last_check = None);
        }
    }

    fn find_button(root: &gtk::Widget, label: &str) -> Option<gtk::Button> {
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

    fn saved() -> UpdateSession {
        crate::session::load().updates
    }

    pub(in crate::app) fn agreed() -> UpdateSession {
        UpdateSession {
            automatic: true,
            asked: true,
            launched: true,
            ..Default::default()
        }
    }

    /// TDD 32.1, 32.2: silent on the first launch, one question on the second, none after; and
    /// nothing sent through any of it, though a check would have been due.
    #[gtktest::test]
    fn the_question_is_put_once_and_nothing_is_sent_before_a_yes() {
        rig("update.question", UpdateSession::default(), |rig| {
            begin(&rig.app);
            assert_eq!(rig.notice(), None, "the first launch");
            assert!(saved().launched);
            begin(&rig.app);
            assert_eq!(rig.notice(), Some(Notice::Question), "the second");
            assert!(rig.toast().widget_for_test().get_visible());
            crate::testpump::settle_idles();
            assert!(saved().asked, "putting it is what counts");
            rig.click("No Thanks");
            assert_eq!(rig.notice(), None);
            assert!(!saved().automatic);
            begin(&rig.app);
            assert_eq!(rig.notice(), None, "never again");
            // A wrongly started check would be underway by now, whether or not the server
            // has heard of it.
            assert_eq!(UNDERWAY.get(), None);
            assert_eq!(rig.server.requests(), 0);
        });
    }

    /// TDD 32.3: a yes checks at once and is kept; the menu item shows it and
    /// changes it, and nothing is sent once it is off.
    #[gtktest::test]
    fn consent_is_one_setting_the_menu_changes() {
        let asked_before = UpdateSession {
            launched: true,
            ..Default::default()
        };
        rig("update.consent", asked_before, |rig| {
            begin(&rig.app);
            rig.checked(|| rig.click("Check Automatically"));
            assert!(saved().automatic);
            assert!(is_automatic(&rig.app), "the tick follows the question");
            assert!(saved().last_check.is_some(), "a 404 is an answer");
            assert_eq!(rig.notice(), None, "and says nothing");

            rig.app.activate_action(AUTOMATIC, None);
            assert!(!is_automatic(&rig.app));
            assert!(!saved().automatic, "kept as it is chosen");
            rig.due_again();
            check_if_due(&rig.app);
            assert_eq!(UNDERWAY.get(), None, "off means nothing is sent");

            let next = test_app_suffixed("update.consent.next");
            add_actions(&next);
            assert!(!is_automatic(&next), "after a restart");
        });
    }

    /// TDD 32.3: closing a window writes the whole session, and what the reader chose about
    /// updates is in it. Mutation: write that session with the default choices.
    #[gtktest::test]
    fn consent_survives_the_session_a_closing_window_writes() {
        rig("update.close", agreed(), |rig| {
            crate::session::amend(|s| {
                s.updates.skipped = Some("98.0.0".to_owned());
                s.updates.last_check = Some(now());
            });
            let chosen = saved();
            assert!(crate::session::load().windows.is_empty(), "the control");
            rig.window.present();
            rig.window.close();
            until(Clock::Idle, "the session to be written", || {
                !crate::session::load().windows.is_empty()
            });
            assert_eq!(saved(), chosen);
            let next = test_app_suffixed("update.close.next");
            add_actions(&next);
            assert!(is_automatic(&next), "after a restart");
        });
    }

    /// Answering on the menu while the question is up takes the question down.
    #[gtktest::test]
    fn the_menu_answers_the_question() {
        let asked_before = UpdateSession {
            launched: true,
            ..Default::default()
        };
        rig("update.menuanswer", asked_before, |rig| {
            begin(&rig.app);
            assert_eq!(rig.notice(), Some(Notice::Question));
            rig.checked(|| rig.app.activate_action(AUTOMATIC, None));
            assert_eq!(rig.notice(), None);
            assert!(saved().automatic && saved().asked);
        });
    }

    /// TDD 32.4, 32.6: one notice, naming the version, that leaves the keyboard alone; a
    /// skipped version is not mentioned again and a later one is.
    #[gtktest::test]
    fn a_newer_version_is_announced_once_and_a_skipped_one_not_again() {
        rig("update.newer", agreed(), |rig| {
            let focus = || gtk::prelude::GtkWindowExt::focus(&rig.window);
            let before = focus();
            rig.server.answers(200, rig.signer.manifest("98.0.0"));
            rig.checked(|| begin(&rig.app));
            let version: Version = "98.0.0".parse().unwrap();
            assert!(matches!(
                rig.notice(),
                Some(Notice::Available { version: v, .. }) if v == version
            ));
            assert!(rig.status().contains("98.0.0"), "{}", rig.status());
            assert_eq!(focus(), before, "the keyboard stays where it was");

            rig.click("Dismiss");
            rig.due_again();
            rig.checked(|| check_if_due(&rig.app));
            assert_eq!(rig.notice(), None, "announced once in one run");
            rig.checked(|| rig.app.activate_action(CHECK, None));
            assert!(rig.notice().is_some(), "but always when asked");

            rig.click("Skip This Version");
            assert_eq!(saved().skipped.as_deref(), Some("98.0.0"));
            ANNOUNCED.set(None); // As after a restart.
            rig.due_again();
            rig.checked(|| check_if_due(&rig.app));
            assert_eq!(rig.notice(), None, "skipped");
            rig.server.answers(200, rig.signer.manifest("98.0.1"));
            rig.due_again();
            rig.checked(|| check_if_due(&rig.app));
            assert!(rig.notice().is_some(), "still newer");
        });
    }

    /// TDD 32.7: the reader is answered whatever happens, with checks off throughout.
    #[gtktest::test]
    fn a_check_the_reader_asks_for_always_answers() {
        rig("update.reader", UpdateSession::default(), |rig| {
            let ask = || rig.checked(|| rig.app.activate_action(CHECK, None));
            let running = updater::running_version();
            ask();
            assert!(rig.status().contains(running), "404: {}", rig.status());
            assert_eq!(rig.notice(), None, "404 is no failure");

            rig.server.answers(200, rig.signer.manifest(running));
            ask();
            assert!(rig.status().contains("latest"), "{}", rig.status());

            for (status, body, why) in [
                (503, Vec::new(), "503"),
                (200, Signer::new().manifest("98.0.0"), "not signed by"),
            ] {
                rig.server.answers(status, body);
                ask();
                match rig.notice() {
                    Some(Notice::Failed { why: told }) => assert!(told.contains(why), "{told}"),
                    other => panic!("expected a failure, got {other:?}"),
                }
            }
            rig.server.answers(200, rig.signer.manifest(running));
            ask();
            assert_eq!(
                rig.notice(),
                None,
                "a failure since put right is taken down"
            );
            assert!(!saved().automatic, "asking is not consenting");
        });
    }

    /// TDD 32.10, through the saved session: what one check learnt the next one holds to,
    /// after a restart too, and a refused answer is not the day's. Mutation: do not save it.
    #[gtktest::test]
    fn a_version_once_announced_is_never_taken_back() {
        rig("update.newest", agreed(), |rig| {
            let ask = || rig.checked(|| rig.app.activate_action(CHECK, None));
            rig.server.answers(200, rig.signer.manifest("98.0.0"));
            ask();
            assert_eq!(saved().newest.as_deref(), Some("98.0.0"));
            for older in ["97.0.0", updater::running_version()] {
                rig.due_again();
                rig.server.answers(200, rig.signer.manifest(older));
                ask();
                match rig.notice() {
                    Some(Notice::Failed { why }) => assert!(why.contains("out of date"), "{why}"),
                    other => panic!("{older}: expected a failure, got {other:?}"),
                }
                assert_eq!(saved().last_check, None);
                assert_eq!(saved().newest.as_deref(), Some("98.0.0"));
            }
            rig.server.answers(200, rig.signer.manifest("98.0.0"));
            ask();
            assert!(matches!(rig.notice(), Some(Notice::Available { .. })));
        });
    }

    /// TDD 32.10. A rehearsal and the published copy share the session, and the version
    /// rehearsed is not one of the project's. Mutation: keep it, keep it
    /// once skipped, or note the time of the check.
    #[gtktest::test]
    fn a_rehearsal_leaves_nothing_a_published_copy_would_go_by() {
        rig("update.rehearsed", agreed(), |rig| {
            rig._source.rehearse();
            rig.server.answers(200, rig.signer.manifest("98.0.0"));
            rig.checked(|| rig.app.activate_action(CHECK, None));
            assert!(matches!(rig.notice(), Some(Notice::Available { .. })));
            assert_eq!(saved().newest, None);
            assert_eq!(saved().last_check, None, "its next check is not put off");
            rig.click("Skip This Version");
            assert_eq!(rig.notice(), None);
            assert_eq!(saved().skipped, None);
        });
    }

    /// TDD 32.7. A check that ends in a panic is a failed one, and the next goes ahead.
    /// Mutation: clear `UNDERWAY` and `BUSY` after the await, or say nothing.
    #[gtktest::test]
    fn a_check_that_ends_without_an_answer_leaves_the_next_one_free() {
        rig("update.panics", UpdateSession::default(), |rig| {
            let key = rig.signer.public_key();
            let broken = InForce::fetching(&rig.server.address, &key, |_| panic!("on purpose"));
            rig.app.activate_action(CHECK, None);
            assert!(UNDERWAY.get().is_some(), "the control");
            until(Clock::Worker, "the failure to be told", || {
                matches!(rig.notice(), Some(Notice::Failed { .. }))
            });
            assert_eq!(UNDERWAY.get(), None);
            assert!(BUSY.with_borrow(Option::is_none));
            drop(broken);

            let _source = InForce::new(&rig.server.address, &key);
            rig.checked(|| rig.app.activate_action(CHECK, None));
            assert_eq!(rig.notice(), None, "the next is answered");
        });
    }

    /// TDD 32.8: the status bar alone says so, for a moment, and the check is tried again
    /// rather than counted as the day's. No newer version known is no failure.
    #[gtktest::test]
    fn a_scheduled_check_that_fails_says_so_in_the_status_bar_alone() {
        rig("update.quiet", agreed(), |rig| {
            let focus = || gtk::prelude::GtkWindowExt::focus(&rig.window);
            let (before, status) = (focus(), rig.status());
            rig.checked(|| begin(&rig.app));
            assert_eq!(rig.status(), status, "a 404 is no failure");

            rig.server.answers(503, Vec::new());
            rig.due_again();
            rig.checked(|| check_if_due(&rig.app));
            let told = rig.status();
            assert!(told.starts_with("Could not check for updates"), "{told}");
            assert!(told.contains("503"), "{told}");
            assert_eq!(rig.notice(), None);
            let chrome = crate::winstate::chrome(&rig.window).unwrap();
            assert!(!chrome.info_toast.widget().get_visible());
            assert_eq!(focus(), before);
            assert_eq!(saved().last_check, None);
            until(Clock::Idle, "the message to pass", || {
                rig.status() == status
            });
        });
    }

    /// TDD 32.8: whatever the status bar is saying matters more. Mutation: push the message
    /// on top, or leave out the lost file.
    #[gtktest::test]
    fn a_failed_scheduled_check_covers_no_other_message() {
        rig("update.beneath", agreed(), |rig| {
            rig.server.answers(503, Vec::new());
            let fails = || {
                rig.due_again();
                rig.checked(|| check_if_due(&rig.app));
            };
            let chrome = crate::winstate::chrome(&rig.window).unwrap();
            let other = chrome.status.borrow_mut().push("Not being backed up");
            fails();
            assert_eq!(rig.status(), "Not being backed up");
            chrome.status.borrow_mut().pop(other);
            assert!(rig.status().contains("503"), "beneath it: {}", rig.status());
            chrome.retract_info_notices();
            assert!(!rig.status().contains("503"), "gives way to a condition");

            let tab = crate::winstate::state(&rig.window).unwrap();
            tab.backing_loss
                .set(Some(crate::winstate::BackingLoss::Deleted));
            let lost = "The file was deleted";
            chrome.status.borrow_mut().set_base(lost);
            fails();
            assert_eq!(rig.status(), lost, "a lost file stays reported");
        });
    }

    /// TDD 32.8: a check whose consent was withdrawn while it was out says nothing.
    #[gtktest::test]
    fn a_failure_nobody_wants_to_hear_of_is_not_told() {
        rig("update.withdrawn", agreed(), |rig| {
            rig.server.answers(503, Vec::new());
            let status = rig.status();
            rig.checked(|| {
                check_if_due(&rig.app);
                assert_eq!(UNDERWAY.get(), Some(For::Schedule), "the control");
                choose(&rig.app, false);
            });
            assert_eq!(rig.status(), status);
        });
    }

    /// A reader's request joins the check already out, and that check answers it.
    #[gtktest::test]
    fn a_check_asked_for_during_another_is_answered_by_it() {
        rig("update.join", agreed(), |rig| {
            rig.checked(|| {
                check_if_due(&rig.app);
                assert_eq!(UNDERWAY.get(), Some(For::Schedule), "the control");
                rig.app.activate_action(CHECK, None);
                rig.app.activate_action(CHECK, None);
            });
            assert!(
                rig.status().contains("No version newer"),
                "{}",
                rig.status()
            );
            assert_eq!(rig.server.requests(), 1);
        });
    }

    /// TDD 32.5: the document prompts and the passing notice have the corner first, and this
    /// one comes back. Mutation: leave any of the four out of the list it is built with.
    #[gtktest::test]
    fn the_notice_gives_way_to_every_notice_about_a_document() {
        rig("update.corner", UpdateSession::default(), |rig| {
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

    /// TDD 32.2: a question nobody has seen has not been put. Mutation: record it as asked
    /// when it is put up.
    #[gtktest::test]
    fn a_question_waiting_for_the_corner_does_not_count_as_put() {
        let second_launch = UpdateSession {
            launched: true,
            ..Default::default()
        };
        rig("update.unseen", second_launch, |rig| {
            let chrome = crate::winstate::chrome(&rig.window).unwrap();
            chrome.recovery_toast.set_visible(true);
            begin(&rig.app);
            assert_eq!(rig.notice(), Some(Notice::Question), "waiting");
            assert!(!saved().asked, "nobody has seen it");
            // Free for an instant, as in a switch of tabs.
            chrome.recovery_toast.set_visible(false);
            chrome.recovery_toast.set_visible(true);
            crate::testpump::settle_idles();
            assert!(!saved().asked, "nobody saw it then either");
            chrome.recovery_toast.set_visible(false);
            assert!(rig.toast().widget_for_test().get_visible());
            crate::testpump::settle_idles();
            assert!(saved().asked && !saved().automatic);
        });
    }

    /// TDD 32.9. A test sees no source unless it supplies one, as a build with no key. The
    /// launch is one that would put the question. Mutation: let `begin` go on with no source.
    #[gtktest::test]
    fn a_build_with_no_key_neither_asks_nor_checks() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = Teardown::new();
            crate::session::amend(|s| {
                s.updates = UpdateSession {
                    asked: false,
                    ..agreed()
                };
            });
            assert_eq!(updater::opening(&saved()), Opening::Ask, "the control");
            let app = test_app_suffixed("update.keyless");
            add_actions(&app);
            let window = crate::window::new_window(&app, "updates", "body\n", None);
            let toast = crate::winstate::chrome(&window)
                .unwrap()
                .update_toast
                .clone();
            assert!(!is_automatic(&app));
            assert!(!app.lookup_action(AUTOMATIC).unwrap().is_enabled());
            begin(&app);
            assert_eq!((toast.notice(), UNDERWAY.get()), (None, None));
            assert!(!saved().asked);
            app.activate_action(CHECK, None);
            assert!(matches!(toast.notice(), Some(Notice::Failed { .. })));
        });
    }
}

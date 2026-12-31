//! The notice about updates: the first-time question, a newer version, and why a check the
//! reader asked for failed (TDD §32). What it says is `app::Notice`'s; when it is
//! shown, and what an answer does, is `app::update`'s.
//!
//! It is about the application, not a document, so unlike the other prompts it survives a
//! tab switch, and it is in one window at a time. It takes no focus: it is an overlay, and
//! nothing here asks for any.
//!
//! It gives way to every prompt about a document and to the offer to open an exported file,
//! because each of those is about unsaved work or something the reader just did (`window::cornernotice`).

use super::cornernotice::{CornerNotice, Reply};
use super::toast::INFO_STATUS_TIME;
use super::*;
use crate::app::{Answer, Notice};
use crate::icons::Icon;
use crate::winstate::WindowChrome;

/// The notice and what it is showing. A cloneable handle.
#[derive(Clone)]
pub(crate) struct UpdateToast {
    corner: CornerNotice,
    /// What was last put up; [`notice`](Self::notice) says whether it still is.
    notice: Rc<RefCell<Option<Notice>>>,
}

impl UpdateToast {
    /// Build it, hidden, giving way to `others`.
    pub(super) fn new(others: &[&gtk::Box]) -> Self {
        Self {
            corner: CornerNotice::new(others),
            notice: Rc::default(),
        }
    }

    /// [`CornerNotice::settle`].
    pub(super) fn settle(&self) {
        self.corner.settle();
    }

    /// For mounting into the content overlay.
    pub(super) fn widget(&self) -> &gtk::Box {
        self.corner.widget()
    }

    /// Put up `notice`, in place of any other. `answered` hears each answer.
    fn show(&self, notice: Notice, answered: impl Fn(Answer) + 'static) {
        let answered = Rc::new(answered);
        let replies = notice
            .answers()
            .into_iter()
            .enumerate()
            .map(|(at, answer)| {
                let answered = Rc::clone(&answered);
                Reply {
                    label: answer.label(),
                    about: None,
                    suggested: at == 0 && !matches!(answer, Answer::Dismiss | Answer::Cancel),
                    ends_the_notice: answer.ends_the_notice(),
                    act: Box::new(move || answered(answer)),
                }
            })
            .collect();
        let icon = match notice {
            Notice::Failed { .. } | Notice::Unanswered { .. } | Notice::NotUpdated { .. } => {
                Icon::DialogWarning
            }
            Notice::Question
            | Notice::Available { .. }
            | Notice::Updatable { .. }
            | Notice::UpdatableToClose { .. }
            | Notice::Updating { .. }
            | Notice::AlreadyInstalled { .. } => Icon::ViewRefresh,
        };
        self.corner.show(icon, &notice.text(), replies);
        self.notice.replace(Some(notice));
    }

    /// Do `act` once the notice up is on screen ([`CornerNotice::when_seen`]).
    pub(crate) fn when_seen(&self, act: impl FnOnce() + 'static) {
        self.corner.when_seen(act);
    }

    /// Do `act` once the notice up is taken down, answered or not.
    pub(crate) fn when_gone(&self, act: impl FnOnce() + 'static) {
        self.corner.when_gone(act);
    }

    /// Take the notice down, if one is up or waiting.
    pub(crate) fn withdraw(&self) {
        self.corner.withdraw();
    }

    /// The notice up, or waiting for the corner.
    pub(crate) fn notice(&self) -> Option<Notice> {
        self.corner
            .is_up()
            .then(|| self.notice.borrow().clone())
            .flatten()
    }

    #[cfg(all(test, feature = "gtk-integration-tests"))]
    pub(crate) fn widget_for_test(&self) -> &gtk::Box {
        self.corner.widget()
    }
}

/// Put `notice` up in `window`, taking down any in another window, and announce it in the
/// status bar, which is what a screen reader reads (TDD 16.5).
///
/// The first-time question is one nobody asked for, so its line goes beneath every message
/// already up, such as the count of recovered documents (TDD 22.8), and is said only once
/// the question is on screen.
pub(crate) fn show_update_notice(
    app: &gtk::Application,
    window: &ApplicationWindow,
    notice: Notice,
    answered: impl Fn(Answer) + 'static,
) {
    withdraw_update_notices(app, |_| true);
    let Some(chrome) = winstate::chrome(window) else {
        return;
    };
    let line = notice.text().trim_end_matches('.').to_owned();
    let is_unasked = matches!(notice, Notice::Question);
    chrome.update_toast.show(notice, answered);
    if !is_unasked {
        if let Some(chrome) = chrome_for_a_passing_line(window) {
            chrome.push_info_notice(&line, INFO_STATUS_TIME);
        }
        return;
    }
    // Weak: the chrome owns the notice that keeps this until it is seen.
    let weak = Rc::downgrade(&chrome);
    chrome.update_toast.when_seen(move || {
        if let Some(chrome) = weak.upgrade() {
            chrome.push_quiet_notice(&line, INFO_STATUS_TIME);
        }
    });
}

/// Bring the notice about the update under way up to date where it stands, with its button
/// as it is, so that a click on it never lands on a new one. The status bar hears of each
/// new step, not of every megabyte. `false` when no window has that notice with those
/// buttons.
pub(crate) fn refresh_update_notice(app: &gtk::Application, notice: &Notice) -> bool {
    let step_of = |notice: &Notice| match notice {
        Notice::Updating { step, .. } => Some(std::mem::discriminant(step)),
        _ => None,
    };
    let shown = app.windows().into_iter().find_map(|window| {
        let chrome = winstate::chrome(window.downcast_ref::<ApplicationWindow>()?)?;
        let before = chrome.update_toast.notice()?;
        step_of(&before).map(|step| (chrome, before, step))
    });
    // Other buttons make another notice: no Cancel once the sessions close.
    let Some((chrome, before, step)) =
        shown.filter(|(_, before, _)| before.answers() == notice.answers())
    else {
        return false;
    };
    let text = notice.text();
    if before.text() != text {
        chrome.update_toast.corner.say(&text);
    }
    chrome.update_toast.notice.replace(Some(notice.clone()));
    if step_of(notice) != Some(step) {
        chrome.push_info_notice(text.trim_end_matches('.'), INFO_STATUS_TIME);
    }
    true
}

/// Say in `window`'s status bar, and nowhere else, that a check nobody asked for failed
/// (TDD 32.8). It covers nothing: neither a notice already up nor a lost file, which stays
/// reported for as long as it is lost (TDD 16.16).
pub(crate) fn mention_failed_check(window: &ApplicationWindow, why: String) {
    if let Some(chrome) = chrome_for_a_passing_line(window) {
        let text = Notice::Failed { why }.text();
        chrome.push_quiet_notice(text.trim_end_matches('.'), INFO_STATUS_TIME);
    }
}

/// Say `text` in the status bar of each window for a while, over other passing messages: the
/// failure of an update that ends with the Manager has its own notice on screen.
pub(crate) fn mention_in_every_window(app: &gtk::Application, text: &str) {
    for window in app.windows() {
        let chrome = window
            .downcast_ref::<ApplicationWindow>()
            .and_then(chrome_for_a_passing_line);
        if let Some(chrome) = chrome {
            chrome.push_info_notice(text, INFO_STATUS_TIME);
        }
    }
}

/// The chrome of `window`, unless it has a lost file to keep saying (TDD 16.16).
fn chrome_for_a_passing_line(window: &ApplicationWindow) -> Option<Rc<WindowChrome>> {
    let st = winstate::state(window)?;
    st.backing_loss.get().is_none().then(|| st.chrome())
}

/// Take down the notices `which` picks, in every window.
pub(crate) fn withdraw_update_notices(app: &gtk::Application, which: impl Fn(&Notice) -> bool) {
    for window in app.windows() {
        let Some(chrome) = window
            .downcast_ref::<ApplicationWindow>()
            .and_then(winstate::chrome)
        else {
            continue;
        };
        if chrome.update_toast.notice().is_some_and(|n| which(&n)) {
            chrome.update_toast.withdraw();
        }
    }
}

/// Say `text` as the passing notice a reload or a save uses: the answer to a check that
/// found nothing newer.
pub(crate) fn show_up_to_date_notice(window: &ApplicationWindow, text: &str) {
    super::toast::show_info_toast(
        window,
        Icon::ViewRefresh.name(),
        text,
        text.trim_end_matches('.'),
    );
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::window::testkit::{test_app_suffixed, ReaderBefore, Teardown};

    const RECOVERED: &str = "Recovered unsaved changes in 2 documents";

    /// TDD 22.8, 32.2: the first-time question covers no message already in the status bar,
    /// and is not announced there while it waits for the corner. Mutations: announce it as
    /// any other notice; announce it at once.
    #[gtktest::test]
    fn the_question_covers_no_status_message() {
        let _teardown = Teardown::new();
        let _reader = ReaderBefore::new(true);
        let app = test_app_suffixed("questionline");
        let window = crate::window::new_window(&app, "IT", "text\n", None);
        let chrome = winstate::chrome(&window).expect("chrome");
        let shown = || chrome.status.borrow().label_text();
        let question = Notice::Question.text();
        let question = question.trim_end_matches('.');

        // A prompt about a document has the corner, so the question waits behind it.
        let prompt = chrome.export_toast.widget();
        prompt.set_visible(true);
        let recovered = chrome.status.borrow_mut().push(RECOVERED);
        show_update_notice(&app, &window, Notice::Question, |_| {});
        assert_eq!(shown(), RECOVERED);
        chrome.status.borrow_mut().pop(recovered);
        assert_ne!(shown(), question, "it is not on screen yet");
        prompt.set_visible(false);
        crate::testpump::settle_idles();
        assert_eq!(shown(), question);

        // With the corner free it is on screen at once, and still covers nothing.
        withdraw_update_notices(&app, |_| true);
        chrome.retract_timed_notices();
        let recovered = chrome.status.borrow_mut().push(RECOVERED);
        show_update_notice(&app, &window, Notice::Question, |_| {});
        assert!(chrome.update_toast.widget().get_visible());
        assert_eq!(shown(), RECOVERED);
        chrome.status.borrow_mut().pop(recovered);
        crate::testpump::settle_idles();
        assert_eq!(shown(), question);
    }

    /// TDD 22.8, 32.2: a switch of tabs takes a tab's prompt down and puts the next one's up,
    /// and the question waiting behind them is not announced in between. Mutation: run what
    /// waits for a notice to be seen as soon as the notice is visible.
    #[gtktest::test]
    fn a_switch_of_tabs_does_not_announce_a_question_still_waiting() {
        let _teardown = Teardown::new();
        let _reader = ReaderBefore::new(true);
        let app = test_app_suffixed("questionswitch");
        let window = crate::window::new_window(&app, "IT", "one\n", None);
        let chrome = winstate::chrome(&window).expect("chrome");
        let first = winstate::state(&window).expect("state");
        crate::window::create_tab_in_window(&window, "two\n", None, false, false);
        let second = winstate::state(&window).expect("state");
        for tab in [&first, &second] {
            tab.editor_buf.set_text("recovered\n");
            tab.recovered_at.set(Some(1));
        }
        super::super::toast::sync_recovery_toast(&window);
        assert!(chrome.recovery_toast.get_visible(), "the control");

        show_update_notice(&app, &window, Notice::Question, |_| {});
        let question = Notice::Question.text();
        let question = question.trim_end_matches('.');
        chrome.tabs.focus_page(&first.content_box);
        crate::testpump::settle_idles();
        assert_eq!(winstate::state(&window).map(|st| st.id), Some(first.id));
        assert!(chrome.recovery_toast.get_visible());
        assert_ne!(chrome.status.borrow().label_text(), question);
    }
}

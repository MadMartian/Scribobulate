//! The notice about updates: the first-time question, a newer version, and why a check the
//! reader asked for failed (TDD §32). What it says is `crate::update::Notice`'s; when it is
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
use crate::icons::Icon;
use crate::update::{Answer, Notice};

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
            Notice::Failed { .. } | Notice::NotUpdated { .. } => Icon::DialogWarning,
            Notice::Question
            | Notice::Available { .. }
            | Notice::Updatable { .. }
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
    let text = notice.text();
    chrome.update_toast.show(notice, answered);
    chrome.push_info_notice(text.trim_end_matches('.'), INFO_STATUS_TIME);
}

/// Bring the notice about the update under way up to date where it stands, with its button
/// as it is, so that a click on it never lands on a new one. The status bar hears of each
/// new step, not of every megabyte. `false` when no window has that notice.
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
    let Some((chrome, before, step)) = shown else {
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
    let Some(st) = winstate::state(window) else {
        return;
    };
    if st.backing_loss.get().is_none() {
        let text = Notice::Failed { why }.text();
        st.chrome()
            .push_quiet_notice(text.trim_end_matches('.'), INFO_STATUS_TIME);
    }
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

//! Update and Restart at the GTK edge: the notices of an update under way, the quit it
//! needs, and the last thing the process does (TDD 32.12–32.19).
//!
//! The update itself is `updater::Update`, which knows no window. It is polled from
//! here, one at a time ([`JOB`]), and what it says decides what is shown. Only once it is
//! ready does the application begin to leave ([`Departure`]).
//!
//! **One function tells the installer to go on**: [`proceed_if_left`], which `run()` calls
//! after the application has ended. An application that ends any other way, a quit the
//! reader asked for included, drops the update there, and dropping it cancels it. Where the
//! installer does not go on after all, that function starts this copy again.

use crate::window::Departure;
use gtk::glib;
use gtk::Application;
use sessions::SessionName;
use std::cell::RefCell;
use std::time::Duration;
use updater::platform::update::Failure;
use updater::{Notice, Now, Offer, Outcome, Source, Step, Update};

/// How often an update is asked where it is.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// How long after an attempt to remove what an update left the next one is made. An
/// installer that was cancelled takes a moment to end, and Windows removes no open file. What
/// is left after the last is for the next start.
const REMOVAL_RETRIES: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
];

struct Job {
    update: Update,
    /// Present once the installer is ready.
    departure: Option<Departure>,
    /// Looks where the update is for as long as this job lives.
    _poll: Poll,
}

/// The timer that polls one job, for the application that started it. It goes with the
/// job: one left running would serve the next job's notices to its own application.
struct Poll(Option<glib::SourceId>);

impl Drop for Poll {
    fn drop(&mut self) {
        if let Some(timer) = self.0.take() {
            timer.remove();
        }
    }
}

thread_local! {
    static JOB: RefCell<Option<Job>> = const { RefCell::new(None) };
}

/// Remove what updates have left on disk, trying again for a while.
pub(super) fn remove_downloads() {
    glib::MainContext::default().spawn_local(async {
        let mut retries = REMOVAL_RETRIES.into_iter();
        while !crate::docio::work_on_update(|| updater::sweep(crate::handin::updater())).await {
            let Some(wait) = retries.next() else { return };
            glib::timeout_future(wait).await;
        }
    });
}

/// Whether an update is under way.
pub(super) fn is_underway() -> bool {
    JOB.with_borrow(Option::is_some)
}

/// Update to `offer`, unless an update is under way already.
pub(super) fn start(app: &Application, offer: Offer) {
    let Some(source) = Source::current().filter(|_| !is_underway()) else {
        return;
    };
    let update = Update::begin(
        offer,
        source,
        crate::handin::platform(),
        crate::handin::updater(),
        |work| {
            glib::MainContext::default().spawn_local(crate::docio::work_on_update(work));
        },
    );
    let timer = glib::timeout_add_local(
        POLL_INTERVAL,
        glib::clone!(
            #[weak]
            app,
            // Never `Break`: only the job removes this source, and removing one that
            // has ended panics.
            #[upgrade_or]
            glib::ControlFlow::Continue,
            move || {
                tick(&app);
                glib::ControlFlow::Continue
            }
        ),
    );
    JOB.set(Some(Job {
        update,
        departure: None,
        _poll: Poll(Some(timer)),
    }));
    tick(app);
}

/// The reader cancelled. The version is still there to be had, so its notice returns.
pub(super) fn cancel(app: &Application) {
    if let Some(job) = JOB.take() {
        give_up(app, job);
    }
}

fn give_up(app: &Application, job: Job) {
    let offer = job.update.offer();
    log::info!("updates: the update to {} was called off", offer.version);
    drop(job);
    remove_downloads();
    super::update::announce(app, offer);
}

/// Show where the update is in the window in front, for a reader who asked.
pub(super) fn show_again(app: &Application) {
    let notice = JOB.with_borrow_mut(|job| {
        let job = job.as_mut()?;
        let step = Step::of(&job.update.poll())?;
        Some(Notice::Updating {
            offer: job.update.offer(),
            step,
        })
    });
    if let Some(notice) = notice {
        super::update::say(app, notice);
    }
}

/// Look where the update is, and do what follows from it.
fn tick(app: &Application) {
    // Out of its place meanwhile: closing the windows runs code that may look here.
    let Some(mut job) = JOB.take() else { return };
    let now = job.update.poll();
    if let Now::Over(outcome) = now {
        let version = job.update.offer().version;
        // With its departure, if the reader is being asked: nothing to leave for.
        drop(job);
        remove_downloads();
        super::update::say(app, ended(outcome, version));
        return;
    }
    if now == Now::Ready {
        let departure = job.departure.get_or_insert_with(Departure::new);
        if !departure.poll(app) {
            give_up(app, job);
            return;
        }
    }
    let offer = job.update.offer();
    JOB.set(Some(job));
    let Some(step) = Step::of(&now) else { return };
    let notice = Notice::Updating { offer, step };
    if !crate::window::refresh_update_notice(app, &notice) {
        // Its window has closed.
        super::update::say(app, notice);
    }
}

/// What an update to `wanted` that ended with this process still running says.
fn ended(outcome: Outcome, wanted: updater::Version) -> Notice {
    match outcome {
        Outcome::AlreadyInstalled(version) => Notice::AlreadyInstalled { version },
        Outcome::Failed(why) => Notice::NotUpdated {
            version: Some(wanted),
            why,
        },
    }
}

/// Tell the installer to go on, if the application ended because of the update, and cancel
/// it if not. The last thing the process does: `run()` calls it once the application has
/// ended with `code`, and returns.
pub(crate) fn proceed_if_left(code: glib::ExitCode) {
    let Some(Job {
        update, departure, ..
    }) = JOB.take()
    else {
        return;
    };
    let version = update.offer().version;
    let has_left = departure.is_some_and(Departure::has_left);
    if !has_left || code != glib::ExitCode::SUCCESS {
        log::info!("updates: the application ended without the update to {version}");
        return;
    }
    log::info!("updates: leaving to be updated to {version}");
    // The session manager is replaced too, and no new editor is to meet the old one.
    sessions::manager::ask_to_leave();
    if let Err(state) = update.proceed() {
        log::error!("updates: the installer did not go on: {state:?}");
        start_again();
    }
}

/// The windows are gone and no installer is left to bring them back, so start this copy
/// again, to say that it was not updated (TDD 32.18).
///
/// The one started must not find this process and join it. What says that this one runs is
/// let go first: on macOS `run()` has done so already, by dropping its guard.
fn start_again() {
    #[cfg(any(windows, target_os = "linux"))]
    super::handoff::let_go(&sessions::name::app_id_for(
        crate::APP_ID,
        sessions::current(),
    ));
    let args = arguments_after_failure(sessions::current());
    if let Err(error) = crate::handin::platform().start_again(&args) {
        log::error!("updates: could not start this copy again: {error}");
    }
}

/// What this copy is started again with, as `instance`.
fn arguments_after_failure(instance: Option<&SessionName>) -> Vec<String> {
    let mut args = vec![format!("{}={}", Failure::SWITCH, Failure::Failed.word())];
    args.extend(instance.map(|name| format!("{}={}", crate::instance::SWITCH, name.shown())));
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 32.18. Read back by what reads them at the next start.
    #[test]
    fn a_copy_started_again_is_the_same_instance_and_is_told_of_the_failure() {
        for name in [None, SessionName::parse("Work").ok()] {
            let mut argv = vec!["scribobulate".to_owned()];
            argv.extend(arguments_after_failure(name.as_ref()));
            let (read, rest) = crate::instance::instance_argv(argv).ok().unwrap();
            assert_eq!(
                read.as_ref().map(SessionName::shown),
                name.as_ref().map(SessionName::shown)
            );
            let (failure, rest) = crate::app::update_failed_argv(rest);
            assert_eq!(failure, Some(Failure::Failed));
            assert_eq!(rest, ["scribobulate"]);
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests;

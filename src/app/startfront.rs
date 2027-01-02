//! Which window a cold start ends with in front (TDD 7.2, 8.2, 33.40).
//!
//! The saved session is read before its windows are built, so a launch naming a file can be
//! answered first, and its window would end up behind them. Where macOS opens a file with the
//! application, that is every such start: the file arrives as an `open` of its own, just
//! after the `activate` that began the restore.
//!
//! **A session the reader chose to open** ([`take_chosen`]) asks for the window that was in
//! front when it closed to be given to the reader, wherever it was saved, unless they have
//! gone on to another window since (`gtkbase::front`). That window alone decides which
//! desktop and activity is gone to.

use gtk::prelude::*;
use gtk::{glib, Application, ApplicationWindow};
use std::cell::RefCell;

thread_local! {
    /// Where the last launch that named a file was answered.
    static ASKED: RefCell<glib::WeakRef<ApplicationWindow>> = RefCell::default();
}

thread_local! {
    /// Set where this start is of a session the reader chose to open, to the right to the
    /// front it was given.
    static CHOSEN: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Take the word of that, with the right that is its value, out of the environment, so that
/// nothing started from here has it. On the main thread, while the process has one.
///
/// The starter gave the right under Wayland's name too, which GTK takes out itself only from
/// 4.10, so that goes here: a used token is not for what this session starts.
pub(crate) fn take_chosen() {
    let name = sessions::manager::CHOSEN;
    if let Some(right) = std::env::var_os(name) {
        std::env::remove_var(name);
        std::env::remove_var("XDG_ACTIVATION_TOKEN");
        CHOSEN.set(Some(right.to_string_lossy().into_owned()));
    }
}

/// A restore begins; what was asked for before it is its caller's to say.
pub(super) fn forget() {
    ASKED.take();
}

/// A launch that named a file was answered in `window`.
pub(super) fn asked_for(window: &ApplicationWindow) {
    ASKED.replace(window.downgrade());
}

/// The restore is over: bring the window that belongs there to the front.
pub(super) fn settle(app: &Application) {
    #[cfg(target_os = "macos")]
    crate::platform::mac::stacking::once_drawn(app, front_first);
    #[cfg(not(target_os = "macos"))]
    {
        let chosen = CHOSEN.take();
        let asked = ASKED.with_borrow(glib::WeakRef::upgrade);
        if let Some(window) = asked.or_else(|| chosen.as_ref().and_then(|_| latest_built(app))) {
            window.present();
            gtkbase::front::ask_for_the_front(&window, chosen.as_deref());
            crate::platform::raise_for_second_launch(&window);
        }
    }
}

/// The document window built last, which the restore makes the one that was in front.
#[cfg(not(target_os = "macos"))]
fn latest_built(app: &Application) -> Option<ApplicationWindow> {
    app.windows()
        .into_iter()
        .filter_map(|w| w.downcast::<ApplicationWindow>().ok())
        .max_by_key(ApplicationWindow::id)
}

/// The document windows from front to back: the one asked for, then the latest built first.
/// The restore builds the one that was in front last.
#[cfg(target_os = "macos")]
fn front_first(app: &Application) -> Vec<ApplicationWindow> {
    let asked = ASKED.with_borrow(glib::WeakRef::upgrade);
    let mut windows: Vec<ApplicationWindow> = app
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast().ok())
        .collect();
    windows.sort_by_key(|w| std::cmp::Reverse((Some(w) == asked.as_ref(), w.id())));
    windows
}

#[cfg(all(test, target_os = "macos", feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::platform::mac::stacking::titles_on_screen;
    use crate::session::{Session, TabSession, WindowSession};
    use crate::testpump::{drain_for, until, until_stable, Clock};
    use std::time::{Duration, Instant};

    /// A cold start with a saved session of `front.md` over `back.md`, those of them in full
    /// screen that `full` names, and `asked.md` opened just after it where `with_file`; the
    /// windows in the Space on screen once they have settled, for which `expected` is waited
    /// for, and the application that had the front by then if it was not this one.
    fn start(
        suffix: &str,
        full: &[&str],
        with_file: bool,
        expected: &[&str],
    ) -> (Vec<String>, Option<String>) {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, name).unwrap();
            path
        };
        let saved = |name: &str| WindowSession {
            tabs: vec![TabSession {
                path: Some(file(name)),
                ..Default::default()
            }],
            place: winplace::Place {
                width: 700,
                height: 500,
                fullscreen: full.contains(&name),
                ..Default::default()
            },
            ..Default::default()
        };
        let entered = || winplace::testing::full_screen_entries().expect("observed on macOS");
        crate::session::with_state_home_for_test(dir.path(), || {
            crate::session::save(&Session {
                windows: vec![saved("front.md"), saved("back.md")],
                ..Default::default()
            });
            let _teardown = crate::window::testkit::Teardown::new();
            let _cold = crate::app::coldstart::force_for_test(true);
            let app = crate::window::testkit::test_app_suffixed(suffix);
            let before = entered();
            super::super::setup::bare_launch(&app, crate::app::coldstart::claim(), |_| {});
            if with_file {
                let asked = gtk::gio::File::for_path(file("asked.md"));
                super::super::openbatch::on_open(&app, &[asked], "");
            }
            let built = 2 + usize::from(with_file);
            let drawn = || app.windows().iter().filter(|w| w.is_mapped()).count();
            until(Clock::Frame, "every window", || {
                drawn() == built && entered() == before + full.len() as u64
            });
            let on_screen = || -> Vec<String> {
                titles_on_screen()
                    .iter()
                    .filter_map(|title| title.split(".md").next().filter(|name| *name != title))
                    .map(str::to_owned)
                    .collect()
            };
            // However slow the machine is. Not asserted here: a window left in full screen
            // would take the cases after this one with it.
            let by = Instant::now() + Duration::from_secs(15);
            while on_screen() != expected && Instant::now() < by {
                drain_for(Clock::Frame, Duration::from_millis(100));
            }
            // The window server applies the last of a burst late, and a change of Space takes
            // its time; neither is announced.
            let settling = if full.is_empty() { 700 } else { 2500 };
            drain_for(Clock::Frame, Duration::from_millis(settling));
            let on_screen = on_screen();
            let in_front = (!app.windows().iter().any(|w| w.is_active()))
                .then(|| crate::platform::frontmost_bundle_id().unwrap_or_default());
            // AppKit calls back into a window that is closed in full screen; see
            // `destroy_settled` in `window/lifecycle.rs`.
            for window in app.windows().iter().filter(|w| w.is_fullscreen()) {
                window.unfullscreen();
                let left = until_stable(
                    Clock::Frame,
                    Duration::from_secs(20),
                    Duration::from_millis(2500),
                    || window.is_fullscreen(),
                );
                assert!(left.converged, "leaving full screen never settled");
            }
            (on_screen, in_front)
        })
    }

    /// Whoever takes the front while a full-screen window is restored takes the screen back to
    /// the desktop, and the restore leaves it to them, as it should (TDD 33.40): with Finder
    /// brought forward 0.7 s or more into `startbarefront`, `back` was on the screen in 4 of 4
    /// (macOS 27.3). Such a start says nothing about the order, so it is made again. One that
    /// ends wrong with this application in front, or with no window in full screen, fails at
    /// once: the order on the desktop is the same whoever has the front.
    fn ends_as(suffix: &str, full: &[&str], with_file: bool, expected: &[&str]) {
        const STARTS: usize = 4;
        let mut taken_by = Vec::new();
        for attempt in 0..STARTS {
            let (on_screen, in_front) =
                start(&format!("{suffix}{attempt}"), full, with_file, expected);
            if on_screen == expected {
                return;
            }
            let Some(other) = in_front.filter(|_| !full.is_empty()) else {
                panic!("{suffix}: {on_screen:?} on the screen, not {expected:?}");
            };
            println!("{suffix}: {on_screen:?} on the screen, but {other:?} took the front");
            taken_by.push(other);
        }
        panic!("{suffix}: another application took the front in every start: {taken_by:?}");
    }

    /// TDD 8.2: macOS hands the file over just after the launch, while the saved session is
    /// read. Mutations: `settle` does nothing; `front_first` does not look at `asked`.
    #[gtktest::test]
    fn a_file_opened_while_the_session_is_restored_ends_in_front_of_it() {
        ends_as("startfile", &[], true, &["asked", "front", "back"]);
    }

    /// A restored full-screen window takes the screen when its transition ends. Mutation:
    /// `once_drawn` without `after_full_screen` and `see_to_it`, each of which is enough here.
    #[gtktest::test]
    fn a_file_opened_beside_a_full_screen_window_ends_on_the_screen() {
        ends_as("startfilefull", &["front.md"], true, &["asked", "back"]);
    }

    /// TDD 7.2, by what is on screen, where the window behind is the full-screen one.
    /// Mutation: as above.
    #[gtktest::test]
    fn the_window_that_was_in_front_is_on_the_screen() {
        ends_as("startbare", &[], false, &["front", "back"]);
        ends_as("startbareback", &["back.md"], false, &["front"]);
        ends_as("startbarefront", &["front.md"], false, &["front"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 33.40. Mutations: the word left in the environment; not noted; noted with none
    /// given; the right it carries not kept; the used token left, or taken with no word.
    #[test]
    fn what_was_said_of_this_start_is_taken_out_of_the_environment() {
        const TOKEN: &str = "XDG_ACTIVATION_TOKEN";
        std::env::set_var(TOKEN, "a launcher's");
        take_chosen();
        assert_eq!(CHOSEN.take(), None);
        assert!(std::env::var_os(TOKEN).is_some());
        std::env::set_var(sessions::manager::CHOSEN, "right_TIME7");
        take_chosen();
        assert!(std::env::var_os(sessions::manager::CHOSEN).is_none());
        assert!(std::env::var_os(TOKEN).is_none());
        assert_eq!(CHOSEN.take().as_deref(), Some("right_TIME7"));
    }
}

#[cfg(all(test, not(target_os = "macos"), feature = "gtk-integration-tests"))]
mod chosen_start_tests {
    use super::*;
    use crate::window::testkit::{test_app_suffixed, Teardown};

    /// TDD 33.40, 7.2. Mutations: a chosen start brings nothing without a file; the first
    /// window built; a start that was not chosen brings one; the choice not spent.
    #[gtktest::test]
    fn a_session_the_reader_chose_presents_the_window_built_last() {
        let _teardown = Teardown::new();
        let app = test_app_suffixed("chosenstart");
        forget();
        let first = crate::window::new_window(&app, "first", "", None);
        let last = crate::window::new_window(&app, "last", "", None);
        let hidden = || {
            first.set_visible(false);
            last.set_visible(false);
        };
        hidden();
        settle(&app);
        assert!(!first.is_visible() && !last.is_visible(), "not chosen");
        CHOSEN.set(Some(String::new()));
        settle(&app);
        assert!(last.is_visible() && !first.is_visible());
        hidden();
        settle(&app);
        assert!(!last.is_visible(), "the choice is spent");
    }
}

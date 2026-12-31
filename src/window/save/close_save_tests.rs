use super::gtk_integration_tests::{a_prompt_is_up, answer_prompt, modal_transients_of};
use super::*;
use crate::saferizer::native_dialog::testkit::Withheld;
use crate::window::departure::{Departed, Departure};
use crate::window::testkit::{test_app_suffixed as test_app, Teardown};
use std::path::{Path, PathBuf};

/// Every way of closing a tab that asks about its unsaved changes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    Window,
    Quit,
    Tab,
    Others,
}

impl Route {
    const ALL: [Route; 4] = [Route::Window, Route::Quit, Route::Tab, Route::Others];

    /// Whether the tab in front is closing too, and so is asked about in its turn.
    fn closes_every_tab(self) -> bool {
        matches!(self, Route::Window | Route::Quit)
    }

    fn close(self, at: &Closing) {
        match self {
            Route::Window => at.window.close(),
            Route::Quit => crate::window::quit_all_windows(&at.app),
            Route::Tab => {
                crate::window::tabs::close_specific_tab(&at.window, Rc::clone(&at.closing))
            }
            Route::Others => {
                crate::window::tabs::close_other_tabs(&at.window, Rc::clone(&at.front))
            }
        }
    }
}

/// A window with two unsaved documents: `closing`, which is asked about first on every
/// route, and `front`, which is in front of it when the question is answered.
struct Closing {
    app: gtk::Application,
    window: ApplicationWindow,
    closing: Rc<TabState>,
    front: Rc<TabState>,
    front_file: PathBuf,
}

const TYPED: &str = "typed into the closing tab\n";
const FRONT_ON_DISK: &str = "front, as saved\n";
const FRONT_TYPED: &str = "front, typed since\n";

impl Closing {
    /// `file` is the closing document's own, or `None` for an untitled one.
    fn new(app: &str, dir: &Path, file: Option<&Path>) -> Self {
        let app = test_app(app);
        let front_file = dir.join("front.md");
        std::fs::write(&front_file, FRONT_ON_DISK).unwrap();
        let window = crate::window::new_window(&app, "IT", FRONT_ON_DISK, Some(&front_file));
        let front = state(&window).expect("state");
        let source = if file.is_some() { "before\n" } else { "" };
        let closing =
            crate::window::create_tab_in_window(&window, source, file, false, file.is_none())
                .and_then(winstate::tab_by_id)
                .expect("tab");
        let at = Closing {
            app,
            window,
            closing,
            front,
            front_file,
        };
        at.type_into(&at.closing, TYPED);
        at.type_into(&at.front, FRONT_TYPED);
        at
    }

    /// Type into `tab` as a person does: in front, and until its tab says it is unsaved.
    fn type_into(&self, tab: &TabState, text: &str) {
        self.bring_to_front(tab);
        tab.editor_buf.set_text(text);
        assert!(
            crate::docio::settle(|| self.is_marked_unsaved(tab)),
            "precondition: the tab is marked"
        );
    }

    fn is_marked_unsaved(&self, tab: &TabState) -> bool {
        winstate::chrome(&self.window)
            .expect("chrome")
            .tabs
            .tab_label_text(&tab.content_box)
            .is_some_and(|label| label.ends_with('•'))
    }

    /// Close by `route`, and answer Save with `front` in front, where a file opened from
    /// outside puts it even on the routes that bring the closing tab forward to ask.
    fn close_and_save(&self, route: Route) {
        self.bring_to_front(&self.front);
        route.close(self);
        self.bring_to_front(&self.front);
        assert_eq!(
            state(&self.window).map(|t| t.id),
            Some(self.front.id),
            "precondition: the closing tab is behind"
        );
        assert_eq!(
            self.asked_about(),
            super::super::tabs::tab_display_name(&self.closing),
            "precondition: the question is about the closing tab"
        );
        answer_prompt(&self.window, ResponseType::Accept);
    }

    fn bring_to_front(&self, tab: &TabState) {
        winstate::chrome(&self.window)
            .expect("chrome")
            .tabs
            .focus_page(&tab.content_box);
    }

    /// The document the question that is up names.
    fn asked_about(&self) -> String {
        let text = modal_transients_of(&self.window)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::MessageDialog>().ok())
            .and_then(|d| d.text())
            .expect("a question is up");
        text.split(['“', '”']).nth(1).unwrap_or(&text).to_owned()
    }

    /// `tab` is open in the window, holding `text`, and says it is unsaved.
    fn assert_open_and_unsaved(&self, tab: &TabState, text: &str, case: &str) {
        assert!(self.window.application().is_some(), "{case}: window open");
        assert!(winstate::tab_by_id(tab.id).is_some(), "{case}: tab open");
        assert_eq!(
            window_of_content_box(&tab.content_box).as_ref(),
            Some(&self.window),
            "{case}: and still in the strip"
        );
        assert_eq!(tab.editor_text(), text, "{case}: with its changes");
        assert!(tab.is_dirty(), "{case}: which are unsaved");
        assert!(self.is_marked_unsaved(tab), "{case}: and marked so");
    }

    /// The document in front was neither written nor changed.
    fn assert_front_left_alone(&self, case: &str) {
        assert_eq!(
            std::fs::read_to_string(&self.front_file).unwrap(),
            FRONT_ON_DISK,
            "{case}: no other document is written"
        );
        self.assert_open_and_unsaved(&self.front, FRONT_TYPED, &format!("{case}, front"));
    }

    /// The text the closing document's crash-recovery copy holds, if it has one.
    fn recovery_copy(&self) -> Option<String> {
        let path = self.closing.path.borrow().clone();
        let copy = crate::swapfile::swap_path(path.as_deref(), &self.closing.doc_id())?;
        let (_, text) = crate::swapfile::decode(&std::fs::read(copy).ok()?).ok()?;
        Some(text.to_string())
    }
}

/// **Save, asked about a closing document, writes that document and no other (TDD 7.4a).**
/// Closing a background tab by its `×` leaves another in front, and so can a file opened
/// from outside while the question is up; releases 1.0.0 to 1.3.2 wrote that one instead,
/// and closed the tab they had asked about with its changes lost.
///
/// Mutations: saving `state(window)` in `save_and_then`, in either of its branches, fails
/// the first file read; saving it as well fails `assert_front_left_alone`.
#[gtktest::test]
fn save_in_a_close_prompt_writes_the_prompts_own_tab() {
    for (route, titled) in Route::ALL.into_iter().flat_map(|r| [(r, true), (r, false)]) {
        let case = format!("{route:?}, titled: {titled}");
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = Teardown::new();
            let choosers = Withheld::new();
            let file = dir.path().join("closing.md");
            if titled {
                std::fs::write(&file, "before\n").unwrap();
            }
            let app = format!("closesaves{route:?}{titled}");
            let at = Closing::new(&app, dir.path(), titled.then_some(&*file));

            at.close_and_save(route);
            if !titled {
                choosers.answer(Some(&file));
            }
            assert!(
                crate::docio::settle(|| {
                    winstate::tab_by_id(at.closing.id).is_none() || a_prompt_is_up(&at.window)
                }),
                "{case}: the close goes on"
            );
            assert_eq!(
                std::fs::read_to_string(&file).ok().as_deref(),
                Some(TYPED),
                "{case}: the changes are on disk before their tab goes"
            );
            at.assert_front_left_alone(&case);

            if route.closes_every_tab() {
                assert_eq!(at.asked_about(), "front.md", "{case}: asked about in turn");
                answer_prompt(&at.window, ResponseType::Accept);
                assert!(
                    crate::docio::settle(|| at.window.application().is_none()),
                    "{case}: the window closes"
                );
                assert_eq!(
                    std::fs::read_to_string(&at.front_file).unwrap(),
                    FRONT_TYPED,
                    "{case}: its own Save writes it"
                );
                assert_eq!(std::fs::read_to_string(&file).unwrap(), TYPED, "{case}");
            } else {
                assert!(
                    winstate::tab_by_id(at.closing.id).is_none(),
                    "{case}: the tab closes"
                );
                assert!(!a_prompt_is_up(&at.window), "{case}: nothing else is asked");
            }
        });
    }
}

/// Close by every route, with a Save that does not happen: `refuse` answers whatever Save
/// leads to. The closing tab must be as it was, and the close over.
fn assert_an_unsaved_close_keeps_the_tab(
    app: &str,
    titled: &[bool],
    refuse: fn(&Closing, &Withheld, &Path),
) {
    for (route, titled) in Route::ALL
        .into_iter()
        .flat_map(|r| titled.iter().map(move |t| (r, *t)))
    {
        let case = format!("{route:?}, titled: {titled}");
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = Teardown::new();
            let choosers = Withheld::new();
            // A folder that is not there refuses the write on every platform, and to root.
            let file = titled.then(|| dir.path().join("gone").join("closing.md"));
            let app = format!("{app}{route:?}{titled}");
            let at = Closing::new(&app, dir.path(), file.as_deref());
            crate::window::swap::flush_now(&at.closing);
            assert!(
                crate::docio::settle(|| at.recovery_copy().as_deref() == Some(TYPED)),
                "{case}: precondition: a crash-recovery copy"
            );

            at.close_and_save(route);
            refuse(&at, &choosers, dir.path());

            assert!(!a_prompt_is_up(&at.window), "{case}: the close is over");
            at.assert_open_and_unsaved(&at.closing, TYPED, &case);
            assert_eq!(
                *at.closing.path.borrow(),
                file,
                "{case}: its file is its own"
            );
            at.assert_front_left_alone(&case);
            assert!(
                crate::docio::settle(|| at.recovery_copy().as_deref() == Some(TYPED)),
                "{case}: the crash-recovery copy is there"
            );

            route.close(&at);
            assert_eq!(
                at.asked_about(),
                super::super::tabs::tab_display_name(&at.closing),
                "{case}: closing it again asks again"
            );
            answer_prompt(&at.window, ResponseType::Cancel);
        });
    }
}

/// **A save that fails while closing leaves the tab open with its changes (TDD 7.4a)**, and
/// says why. Mutations: reporting the failure as saved in `save_and_then` or
/// `adopt_and_save` asks again over the error; adopting the text as saved in `save_window`'s
/// error arm fails the unsaved check; dropping the recovery copy at Save fails its check.
#[gtktest::test]
fn a_save_that_fails_while_closing_keeps_the_tab() {
    assert_an_unsaved_close_keeps_the_tab("closesavefails", &[true, false], |at, choosers, dir| {
        if !at.closing.has_path() {
            let file = dir.join("closing.md");
            // A folder of that name, with something in it, cannot be replaced by a file.
            std::fs::create_dir_all(file.join("taken")).unwrap();
            choosers.answer(Some(&file));
        }
        assert!(
            crate::docio::settle(|| a_prompt_is_up(&at.window)),
            "the failure is reported"
        );
        assert_eq!(at.asked_about(), "Could not save the file");
        answer_prompt(&at.window, ResponseType::Close);
    });
}

/// **Backing out of the Save As chooser while closing leaves the tab open with its changes
/// (TDD 7.4a).** Mutation: reporting the cancelled chooser as saved in `save_as_tab` asks
/// again.
#[gtktest::test]
fn a_save_as_cancelled_while_closing_keeps_the_tab() {
    assert_an_unsaved_close_keeps_the_tab("closesavecancel", &[false], |_, choosers, _| {
        choosers.answer(None);
    });
}

/// What a save is waiting on when the window close is answered with Discard.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Waiting {
    FileCheck,
    Chooser,
}

/// **Discard, answered while a window is closing, stops a save of that tab that is still
/// waiting (TDD 4.12a)**, while the close goes on to ask about the next tab.
///
/// Mutations: not recording the discard on the tab writes the file in both cases; without
/// the check after the chooser answers, the second is written.
#[gtktest::test]
fn discard_in_a_window_close_stops_a_save_that_is_waiting() {
    for waiting in [Waiting::FileCheck, Waiting::Chooser] {
        let case = format!("{waiting:?}");
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = Teardown::new();
            let choosers = Withheld::new();
            let file = dir.path().join("closing.md");
            let titled = waiting == Waiting::FileCheck;
            if titled {
                std::fs::write(&file, "before\n").unwrap();
            }
            let app = format!("closediscards{case}");
            let at = Closing::new(&app, dir.path(), titled.then_some(&*file));
            let done = Rc::new(std::cell::Cell::new(false));
            let slow = crate::docio::slow_io(std::time::Duration::from_millis(300));
            match waiting {
                Waiting::FileCheck => {
                    let done = Rc::clone(&done);
                    save_with_guard_tab(
                        &at.window,
                        Rc::clone(&at.closing),
                        Some(Box::new(move |_| done.set(true))),
                    );
                }
                Waiting::Chooser => {
                    at.bring_to_front(&at.closing);
                    let done = Rc::clone(&done);
                    save_as_tab(&at.window, Rc::clone(&at.closing), move |_, _| {
                        done.set(true)
                    });
                }
            }

            at.window.close();
            assert_eq!(
                at.asked_about(),
                super::super::tabs::tab_display_name(&at.closing),
                "{case}: precondition"
            );
            answer_prompt(&at.window, ResponseType::Reject);
            if waiting == Waiting::Chooser {
                choosers.answer(Some(&file));
            }
            assert!(crate::docio::settle(|| done.get()), "{case}: the save ends");

            assert_eq!(
                std::fs::read_to_string(&file).ok().as_deref(),
                titled.then_some("before\n"),
                "{case}: the discarded text is not written"
            );
            assert_eq!(at.asked_about(), "front.md", "{case}: the close goes on");
            drop(slow);
            answer_prompt(&at.window, ResponseType::Cancel);
            assert!(
                at.closing.may_still_be_saved(),
                "{case}: a close called off withdraws the Discard"
            );
        });
    }
}

/// **A save the reader asks for after Discard is not refused by it**, while the close is
/// still under way. Mutation: without the withdrawal in `save_with_guard` nothing is written.
#[gtktest::test]
fn a_save_asked_for_after_discard_writes() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = Teardown::new();
        let file = dir.path().join("closing.md");
        std::fs::write(&file, "before\n").unwrap();
        let at = Closing::new("closediscardresave", dir.path(), Some(&file));
        at.window.close();
        answer_prompt(&at.window, ResponseType::Reject);

        at.bring_to_front(&at.closing);
        save_with_guard(&at.window);

        assert!(
            crate::docio::settle(|| std::fs::read_to_string(&file).unwrap() == TYPED),
            "the save the reader asked for is made"
        );
        answer_prompt(&at.window, ResponseType::Cancel);
    });
}

/// **A window that stays open after its document was saved on the way out does not call it
/// unsaved (TDD 7.4e)**: an update asks about two windows, Save for the first and Cancel for
/// the second. An ordinary quit closes the first at once. Mutation: `save_window` without
/// its `refresh_dirty_status` leaves the titled one saying so.
#[gtktest::test]
fn a_window_kept_open_after_saving_on_the_way_out_does_not_say_unsaved() {
    for titled in [true, false] {
        let case = format!("titled: {titled}");
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = Teardown::new();
            let choosers = Withheld::new();
            let app = test_app(&format!("keptopen{titled}"));
            let windows = ["one.md", "two.md"].map(|name| {
                let file = dir.path().join(name);
                let text = if titled { "before\n" } else { "" };
                if titled {
                    std::fs::write(&file, text).unwrap();
                }
                let window = crate::window::new_window(&app, "IT", text, titled.then_some(&*file));
                let tab = state(&window).expect("state");
                tab.editor_buf.set_text(TYPED);
                assert!(
                    crate::docio::settle(|| signs_of_unsaved(&window) == [true; 3]),
                    "{case}: precondition: {name} shows its changes"
                );
                window
            });

            let leaving = Departure::new();
            assert_eq!(leaving.poll(&app), Departed::Asking, "{case}: it asks");
            let (saved, other) = match &windows {
                [one, two] if a_prompt_is_up(one) => (one, two),
                [one, two] => (two, one),
            };
            answer_prompt(saved, ResponseType::Accept);
            let new = dir.path().join("new.md");
            if !titled {
                choosers.answer(Some(&new));
            }
            assert!(
                crate::docio::settle(
                    || leaving.poll(&app) == Departed::Asking && a_prompt_is_up(other)
                ),
                "{case}: the other window is asked about"
            );
            answer_prompt(other, ResponseType::Cancel);
            assert_eq!(
                leaving.poll(&app),
                Departed::CalledOff,
                "{case}: called off"
            );

            assert!(saved.application().is_some(), "{case}: it stays open");
            let file = state(saved).expect("state").path.borrow().clone();
            assert_eq!(
                std::fs::read_to_string(file.expect("a file")).unwrap(),
                TYPED,
                "{case}: precondition: it was saved"
            );
            assert_eq!(
                signs_of_unsaved(saved),
                [false; 3],
                "{case}: status bar, Save, Save All"
            );
            assert_eq!(signs_of_unsaved(other), [true; 3], "{case}: the other");
        });
    }
}

/// Whether `window` says it has unsaved changes: in the status bar, once "File saved" has
/// passed; by Save; by Save All.
fn signs_of_unsaved(window: &ApplicationWindow) -> [bool; 3] {
    let tab = state(window).expect("state");
    let says = tab.chrome().status.borrow().base_text();
    let enabled = |name: &str| window.lookup_action(name).expect(name).is_enabled();
    [
        says.contains("Unsaved changes"),
        enabled("save"),
        enabled("save-all"),
    ]
}

/// **A chooser macOS does not show is one that was cancelled (TDD 7.4a, 7.4d)**: the quit is
/// over and another can be asked for. Nothing answers for such a chooser, so it was waited
/// for, and every later quit refused. Mutation: `show` without `cancel_if_missing`.
#[cfg(target_os = "macos")]
#[gtktest::test]
fn a_chooser_that_never_appears_ends_the_quit_that_asked_for_it() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = Teardown::new();
        let _failing = crate::saferizer::native_dialog::testkit::Failing::new();
        let at = Closing::new("closenochooser", dir.path(), None);
        at.close_and_save(Route::Quit);
        assert!(
            crate::docio::settle(|| a_prompt_is_up(&at.window)),
            "the reader is told"
        );
        assert_eq!(at.asked_about(), "The file dialog could not be opened");
        answer_prompt(&at.window, ResponseType::Close);
        at.assert_open_and_unsaved(&at.closing, TYPED, "after the failure");
        assert!(!crate::session::is_frozen(), "the quit is over");

        Route::Quit.close(&at);
        assert_eq!(
            at.asked_about(),
            super::super::tabs::tab_display_name(&at.closing)
        );
        answer_prompt(&at.window, ResponseType::Cancel);
    });
}

//! A command that waits — for a prompt, a form, a slow disk — finishes on the document it
//! was given for, whichever tab is in front by then (TDD 4.11, 4.12a, 5.8, 9.47, 14.11,
//! 24.12). Every test forces the difference: it puts another tab in front, or moves or closes
//! the command's own, while the command is waiting.

use super::*;
use crate::docio::{settle, slow_io};
use std::path::Path;
use std::time::Duration;

const SLOW: Duration = Duration::from_millis(300);

/// Two saved documents in one window, `one.md` in front.
struct Pair {
    window: ApplicationWindow,
    one: Rc<TabState>,
    two: Rc<TabState>,
}

impl Pair {
    fn open(name: &str, dir: &Path, source: &str) -> Pair {
        let app = testkit::test_app_suffixed(name);
        let (first, second) = (dir.join("one.md"), dir.join("two.md"));
        for path in [&first, &second] {
            std::fs::write(path, source).unwrap();
        }
        let window = new_window(&app, "IT", source, Some(&first));
        let one = state(&window).expect("state");
        let two = create_tab_in_window(&window, source, Some(&second), false, true)
            .and_then(winstate::tab_by_id)
            .expect("tab");
        assert_eq!(state(&window).expect("state").id, one.id, "precondition");
        Pair { window, one, two }
    }

    /// What opening `two.md` from outside does to this window.
    fn bring_two_forward(&self) {
        let chrome = winstate::chrome(&self.window).expect("chrome");
        chrome.tabs.focus_page(&self.two.content_box);
    }

    /// Put `tab` in a window of its own, and return it.
    fn move_out(&self, tab: &Rc<TabState>) -> ApplicationWindow {
        let chrome = winstate::chrome(&self.window).expect("chrome");
        chrome.tabs.focus_page(&tab.content_box);
        simple_action(&self.window, "move-tab-new-window")
            .expect("action")
            .activate(None);
        window_of_content_box(&tab.content_box)
            .filter(|w| *w != self.window)
            .expect("precondition: the tab has a window of its own")
    }

    fn is_in_front(&self, tab: &Rc<TabState>) -> bool {
        state(&self.window).is_some_and(|st| st.id == tab.id)
    }
}

/// The open dialog over `window` that `T` and `title` name.
pub(super) fn dialog<T: IsA<gtk::Window>>(window: &ApplicationWindow, title: &str) -> Option<T> {
    toplevels_for_test()
        .into_iter()
        .filter(|w| w.is_visible() && w.transient_for().as_ref() == Some(window.upcast_ref()))
        .filter(|w| w.title().is_some_and(|t| t == title))
        .find_map(|w| w.downcast::<T>().ok())
}

fn answer(window: &ApplicationWindow, response: gtk::ResponseType) {
    dialog::<gtk::MessageDialog>(window, winstate::APP_NAME)
        .expect("a prompt is up")
        .response(response);
}

/// Fill `form`'s fields in order and confirm it.
pub(super) fn confirm_form(form: &gtk::Window, values: &[&str]) {
    fn entries(root: &gtk::Widget, out: &mut Vec<gtk::Entry>) {
        out.extend(root.downcast_ref::<gtk::Entry>().cloned());
        let mut child = root.first_child();
        while let Some(c) = child {
            entries(&c, out);
            child = c.next_sibling();
        }
    }
    let mut found = Vec::new();
    entries(form.upcast_ref(), &mut found);
    for (entry, value) in found.iter().zip(values) {
        entry.set_text(value);
    }
    form.default_widget()
        .and_downcast::<gtk::Button>()
        .expect("the form's confirm button")
        .emit_clicked();
}

/// TDD 5.8. Mutation: reloading `state(window)` when the prompt is answered replaces
/// `two.md`'s text and keeps `one.md`'s.
#[gtktest::test]
fn a_reload_prompt_reloads_the_document_it_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        let pair = Pair::open("reloadprompt", dir.path(), "saved\n");
        pair.one.editor_buf.set_text("edited one\n");
        pair.two.editor_buf.set_text("edited two\n");

        reload::reload_command(&pair.window);
        let asked = dialog::<gtk::MessageDialog>(&pair.window, winstate::APP_NAME)
            .and_then(|prompt| prompt.text());
        assert_eq!(asked.as_deref(), Some("Reload “one.md” from disk?"));
        pair.bring_two_forward();
        answer(&pair.window, gtk::ResponseType::Accept);

        assert!(
            settle(|| !pair.one.is_dirty()),
            "the document the prompt asked about is reloaded"
        );
        assert_eq!(pair.one.editor_text(), "saved\n");
        assert_eq!(
            pair.two.editor_text(),
            "edited two\n",
            "nobody agreed to discard this one's edits"
        );
        assert!(pair.is_in_front(&pair.one), "and it is the one shown");
    });
}

/// TDD 9.47, for the three insertions and Go To Line. Mutation: `state(window)` when the
/// form is confirmed writes into, or moves the caret of, `two.md`.
#[gtktest::test]
fn a_form_acts_on_the_document_it_was_opened_over() {
    type Open = fn(&ApplicationWindow);
    let forms: [(&str, Open, &[&str], &str); 3] = [
        ("Insert Link", insert_link, &["CAP", "URL"], "[CAP](URL)"),
        ("Insert Image", insert_image, &["ALT", "URL"], "![ALT](URL)"),
        ("Insert Table", insert_table, &["1", "1", "CELL"], "CELL"),
    ];
    for (title, open, values, written) in forms {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = testkit::Teardown::new();
            let pair = Pair::open(&title.replace(' ', ""), dir.path(), "text\n");
            open(&pair.window);
            pair.bring_two_forward();
            confirm_form(&dialog(&pair.window, title).expect("the form"), values);
            assert!(pair.one.editor_text().contains(written), "{title}");
            assert_eq!(pair.two.editor_text(), "text\n", "{title}: left alone");
            assert!(pair.is_in_front(&pair.one), "{title}: the change is shown");
        });
    }

    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        let pair = Pair::open("gotolineform", dir.path(), "1\n2\n3\n4\n");
        let line = |tab: &Rc<TabState>| {
            let at = tab.editor_buf.property::<i32>("cursor-position");
            tab.editor_buf.iter_at_offset(at).line() + 1
        };
        for tab in [&pair.one, &pair.two] {
            tab.editor_buf.place_cursor(&tab.editor_buf.start_iter());
        }
        go_to_line(&pair.window);
        pair.bring_two_forward();
        confirm_form(
            &dialog(&pair.window, "Go To Line").expect("the form"),
            &["3"],
        );
        assert_eq!((line(&pair.one), line(&pair.two)), (3, 1));
    });
}

/// TDD 9.48, for a selection, a bare caret, a selection that is gone, and a line that the
/// document only has since. Mutation: splicing at the offsets the form opened with
/// overwrites the lines another process put above.
#[gtktest::test]
fn a_form_keeps_its_place_when_the_document_is_reloaded_under_it() {
    const OLD: &str = "alpha\n\nold TARGET é word\n\nomega\n";
    // What is selected, the file's new text, and the document after the insertion.
    let cases = [
        (
            "TARGET",
            format!("nëw\nnew\n\n{OLD}"),
            "nëw\nnew\n\nalpha\n\nold [CAP](URL) é word\n\nomega\n",
        ),
        (
            "",
            format!("nëw\nnew\n\n{OLD}"),
            "nëw\nnew\n\nalpha\n\nold [CAP](URL)TARGET é word\n\nomega\n",
        ),
        (
            "TARGET",
            "alpha\n\nchanged\n\nomega\n".to_string(),
            "alpha\n\nchanged[CAP](URL)\n\nomega\n",
        ),
    ];
    for (n, (selected, reloaded, expected)) in cases.into_iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = testkit::Teardown::new();
            let pair = Pair::open(&format!("reloadedform{n}"), dir.path(), OLD);
            apply_tab_layout(&pair.window, ViewMode::Edit);
            let buf = &pair.one.editor_buf;
            let from = buf.iter_at_offset("alpha\n\nold ".chars().count() as i32);
            let mut to = from;
            to.forward_chars(selected.chars().count() as i32);
            buf.select_range(&to, &from);

            insert_link(&pair.window);
            reload::apply_external_reload(&pair.window, &reloaded);
            confirm_form(
                &dialog(&pair.window, "Insert Link").expect("the form"),
                &["CAP", "URL"],
            );
            assert_eq!(pair.one.editor_text(), expected, "case {n}");
        });
    }

    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        let pair = Pair::open("reloadedgoto", dir.path(), "1\n2");
        apply_tab_layout(&pair.window, ViewMode::Edit);
        go_to_line(&pair.window);
        reload::apply_external_reload(&pair.window, "1\n2\n3\n4\n5");
        confirm_form(
            &dialog(&pair.window, "Go To Line").expect("the form"),
            &["4"],
        );
        let buf = &pair.one.editor_buf;
        let caret = buf.iter_at_offset(buf.property::<i32>("cursor-position"));
        assert_eq!(caret.line() + 1, 4, "a line the document has now");
    });
}

/// TDD 14.11, for a followed link and for File ▸ Open. Mutation: asking the tab in front once
/// the file has been read gives the new document `two.md`'s consent.
#[gtktest::test]
fn a_document_opened_slowly_takes_consent_from_the_one_it_was_opened_from() {
    for route in ["link", "open"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        crate::session::with_state_home_for_test(&root, || {
            let _teardown = testkit::Teardown::new();
            let pair = Pair::open(&format!("slowconsent{route}"), &root, "text\n");
            let target = root.join("target.md");
            std::fs::write(&target, "target\n").unwrap();
            pair.two.allow_unsafe_images.set(true);

            let _slow = slow_io(SLOW);
            if route == "link" {
                linknav::open_doc_link_target(&pair.window, &target, None);
            } else {
                pair.window.present();
                let app = pair.window.application().expect("application");
                let file = gtk::gio::File::for_path(&target);
                crate::app::open_interactively_for_test(&app, file);
            }
            pair.bring_two_forward();
            let opened = || {
                winstate::tabs_for_window(&pair.window)
                    .into_iter()
                    .find(|t| t.path.borrow().as_deref() == Some(&*target))
            };
            assert!(settle(|| opened().is_some()), "{route}: the file opens");
            assert!(
                !opened().unwrap().allow_unsafe_images.get(),
                "{route}: nobody allowed this document's images"
            );
        });
    }
}

/// TDD 8.2c. Mutation: asking whether the document is open only before the read gives it a
/// tab for every click.
#[gtktest::test]
fn two_clicks_on_a_slow_link_open_one_tab() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    crate::session::with_state_home_for_test(&root, || {
        let _teardown = testkit::Teardown::new();
        let pair = Pair::open("slowlinktwice", &root, "text\n");
        let target = root.join("target.md");
        std::fs::write(&target, "target\n").unwrap();

        let slow = slow_io(SLOW);
        for _ in 0..2 {
            linknav::open_doc_link_target(&pair.window, &target, None);
        }
        // A third document asked for after both, so that both have landed once it has.
        let last = root.join("last.md");
        std::fs::write(&last, "last\n").unwrap();
        let open = |path: &Path| {
            winstate::tabs_for_window(&pair.window)
                .iter()
                .filter(|t| t.path.borrow().as_deref() == Some(path))
                .count()
        };
        assert!(settle(|| open(&target) > 0), "the link opens");
        linknav::open_doc_link_target(&pair.window, &last, None);
        assert!(settle(|| open(&last) > 0), "the later one opens");
        drop(slow);
        assert_eq!(open(&target), 1);
    });
}

/// TDD 4.12a. Mutation: without the check, the batch writes the text the user discarded.
#[gtktest::test]
fn save_all_does_not_write_a_document_closed_while_it_ran() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        let pair = Pair::open("saveallclosed", dir.path(), "saved\n");
        // The batch goes in tab order, so once this one is written it is past `two.md`.
        let third = dir.path().join("three.md");
        std::fs::write(&third, "saved\n").unwrap();
        let three = create_tab_in_window(&pair.window, "saved\n", Some(&third), false, true)
            .and_then(winstate::tab_by_id)
            .expect("tab");
        for (tab, text) in [
            (&pair.one, "one\n"),
            (&pair.two, "gone\n"),
            (&three, "three\n"),
        ] {
            tab.editor_buf.set_text(text);
        }

        let _slow = slow_io(SLOW);
        save::save_all(&pair.window);
        tabs::close_specific_tab(&pair.window, Rc::clone(&pair.two));
        answer(&pair.window, gtk::ResponseType::Reject);
        assert!(settle(|| !three.is_dirty()), "the batch ends");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("two.md")).unwrap(),
            "saved\n"
        );
    });
}

/// TDD 4.11 and 24.12, for a tab moved to a window of its own while its save, Save As or
/// rename is out. Mutations: finishing in the window the command was given in leaves the new
/// one saying "Unsaved changes", or naming the old file.
#[gtktest::test]
fn a_command_on_a_moved_tab_finishes_in_the_tabs_own_window() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        for route in ["save", "saveas", "rename"] {
            let pair = Pair::open(&format!("movedtab{route}"), dir.path(), "saved\n");
            if route != "rename" {
                pair.one.editor_buf.set_text("edited\n");
            }
            // Longer than the new window takes to build, which is what must come first.
            let _slow = slow_io(5 * SLOW);
            match route {
                "save" => save_with_guard(&pair.window),
                "saveas" => {
                    let (window, one) = (pair.window.clone(), Rc::clone(&pair.one));
                    let to = dir.path().join("saveas.md");
                    gtk::glib::MainContext::default().spawn_local(async move {
                        save::adopt_and_save(&window, &one, to).await;
                    });
                }
                _ => rename::perform_rename(&pair.one, "renamed.md".to_string()),
            }
            assert!(settle(|| pair.one.write_gate.claim().is_none()));
            let moved_to = pair.move_out(&pair.one);
            let (chrome, waiting, finished) = match route {
                "rename" => (None, "one.md", "renamed.md"),
                _ => (Some(pair.one.chrome()), "Unsaved changes", ""),
            };
            let says = |text: &str| match &chrome {
                Some(chrome) => {
                    let unsaved = chrome
                        .status
                        .borrow()
                        .label_text()
                        .contains("Unsaved changes");
                    unsaved != text.is_empty()
                }
                None => moved_to.title().is_some_and(|t| t.starts_with(text)),
            };
            assert!(settle(|| says(waiting)), "{route}: precondition");
            assert!(
                pair.one.write_gate.claim().is_none(),
                "{route}: precondition: it is still out"
            );
            assert!(
                settle(|| says(finished)),
                "{route}: finishes where the tab is"
            );
        }
    });
}

/// TDD 4.12a, for a plain Save: the tab is closed with its changes discarded while the check
/// of the file before the write, or the overwrite prompt that check raised, is out. What was
/// discarded is not written. Mutation: checking the path alone writes it, on both routes.
#[gtktest::test]
fn a_save_does_not_write_a_document_closed_while_it_waited() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        for prompted in [false, true] {
            let pair = Pair::open(&format!("saveclosed{prompted}"), dir.path(), "saved\n");
            pair.one.editor_buf.set_text("discarded\n");
            let file = dir.path().join("one.md");
            let on_disk = if prompted { "newer\n" } else { "saved\n" };
            std::fs::write(&file, on_disk).unwrap();

            let after_ran = Rc::new(std::cell::Cell::new(false));
            let ran = Rc::clone(&after_ran);
            let slow = slow_io(SLOW);
            save::save_with_guard_tab(
                &pair.window,
                Rc::clone(&pair.one),
                Some(Box::new(move |_| ran.set(true))),
            );
            let overwrite = prompted.then(|| {
                let up = || dialog::<gtk::MessageDialog>(&pair.window, winstate::APP_NAME);
                assert!(settle(|| up().is_some()), "the overwrite prompt is up");
                up().expect("a prompt is up")
            });
            tabs::discard_tab(&pair.one);
            assert!(winstate::tab_by_id(pair.one.id).is_none(), "precondition");
            if let Some(prompt) = overwrite {
                prompt.response(gtk::ResponseType::Accept);
            }
            assert!(settle(|| after_ran.get()), "a batch behind it goes on");
            // A write, had one started, would be out for no longer than this read.
            let read = Rc::new(std::cell::Cell::new(false));
            let done = Rc::clone(&read);
            let path = file.clone();
            gtk::glib::MainContext::default().spawn_local(async move {
                let _ = crate::docio::read_document_bytes(path).await;
                done.set(true);
            });
            assert!(settle(|| read.get()));
            drop(slow);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), on_disk);
        }
    });
}

/// TDD 4.12a, while a PDF export holds the discarded tab's close back: the tab is still there
/// when the check of its file ends, and its text is still not to be written, by a Save or by
/// Save All. Mutation: asking only whether the tab is still open writes it.
#[gtktest::test]
fn a_save_does_not_write_a_discarded_document_an_export_keeps_open() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        for all in [false, true] {
            let pair = Pair::open(&format!("saveexport{all}"), dir.path(), "saved\n");
            pair.one.editor_buf.set_text("one\n");
            pair.two.editor_buf.set_text("discarded\n");
            let chrome = winstate::chrome(&pair.window).expect("chrome");
            let export =
                statusbar::ExportProgress::arm(&chrome, pair.two.id, &gtk::PrintOperation::new());
            let over = Rc::new(std::cell::Cell::new(false));

            let slow = slow_io(SLOW);
            if all {
                save::save_all(&pair.window);
            } else {
                let ran = Rc::clone(&over);
                let after = Box::new(move |_: &ApplicationWindow| ran.set(true));
                save::save_with_guard_tab(&pair.window, Rc::clone(&pair.two), Some(after));
            }
            tabs::close_specific_tab(&pair.window, Rc::clone(&pair.two));
            answer(&pair.window, gtk::ResponseType::Reject);
            assert!(winstate::tab_by_id(pair.two.id).is_some(), "precondition");
            assert!(settle(|| if all {
                !pair.one.is_dirty()
            } else {
                over.get()
            }));
            // Longer than a read and a write that were still to come would take.
            let until = std::time::Instant::now() + 4 * SLOW;
            assert!(settle(|| std::time::Instant::now() > until));
            drop(slow);
            assert_eq!(
                std::fs::read_to_string(dir.path().join("two.md")).unwrap(),
                "saved\n",
                "Save All: {all}"
            );
            export.finish();
            assert!(settle(|| winstate::tab_by_id(pair.two.id).is_none()));
        }
    });
}

/// TDD 7.4b: Discard in Close Other Tabs is the answer for that tab, also while a PDF export
/// holds its close back. Mutation: keeping it on the list asks about it again, and Save then
/// writes what was discarded.
#[gtktest::test]
fn close_other_tabs_asks_once_about_a_tab_an_export_keeps_open() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        let pair = Pair::open("othersexport", dir.path(), "saved\n");
        pair.two.editor_buf.set_text("discarded\n");
        let chrome = winstate::chrome(&pair.window).expect("chrome");
        let export =
            statusbar::ExportProgress::arm(&chrome, pair.two.id, &gtk::PrintOperation::new());

        tabs::close_other_tabs(&pair.window, Rc::clone(&pair.one));
        answer(&pair.window, gtk::ResponseType::Reject);
        assert!(
            winstate::tab_by_id(pair.two.id).is_some(),
            "precondition: the export holds the close back"
        );
        assert!(
            dialog::<gtk::MessageDialog>(&pair.window, winstate::APP_NAME).is_none(),
            "the question was answered"
        );

        export.finish();
        assert!(settle(|| winstate::tab_by_id(pair.two.id).is_none()));
        assert!(pair.is_in_front(&pair.one));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("two.md")).unwrap(),
            "saved\n"
        );
    });
}

/// TDD 25.23: closing another document leaves a running PDF export alone. Mutation: a close
/// that asks only whether the window is exporting cancels the export, and the tab waits.
#[gtktest::test]
fn closing_another_tab_leaves_a_running_export_alone() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        let pair = Pair::open("exportgoeson", dir.path(), "saved\n");
        let chrome = winstate::chrome(&pair.window).expect("chrome");
        let export =
            statusbar::ExportProgress::arm(&chrome, pair.one.id, &gtk::PrintOperation::new());

        tabs::close_other_tabs(&pair.window, Rc::clone(&pair.one));
        assert!(winstate::tab_by_id(pair.two.id).is_none(), "closed at once");
        assert!(chrome.export_op.borrow().is_some(), "still exporting");
        assert!(
            chrome.after_export.borrow().is_empty(),
            "nothing waits for the export, so nothing cancelled it"
        );

        tabs::close_specific_tab(&pair.window, Rc::clone(&pair.one));
        assert_eq!(
            chrome.after_export.borrow().len(),
            1,
            "its own document waits for it to stop"
        );
        export.finish();
    });
}

/// TDD 25.8: a tab moved to another window while its PDF is drawn. The window the export was
/// started from hears of it, not the tab's new one. Mutation: ask the tab for its window
/// after the run.
#[gtktest::test]
fn an_export_answers_in_the_window_it_was_started_from() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        let source = "A paragraph.\n\n".repeat(400);
        let pair = Rc::new(Pair::open("exportbegan", dir.path(), &source));
        pair.window.present();
        let chrome = winstate::chrome(&pair.window).expect("chrome");
        export::run_export(
            &pair.window,
            Rc::clone(&pair.one),
            crate::export::ExportTarget::Pdf,
            dir.path().join("one.pdf"),
        );
        let moved = Rc::new(RefCell::new(None));
        glib::timeout_add_local(Duration::from_millis(1), {
            let (pair, chrome, moved) = (Rc::clone(&pair), Rc::clone(&chrome), Rc::clone(&moved));
            move || {
                if chrome.export_op.borrow().is_none() {
                    return glib::ControlFlow::Continue;
                }
                moved.replace(Some(pair.move_out(&pair.one)));
                glib::ControlFlow::Break
            }
        });
        assert!(settle(|| chrome.export_toast.text().is_some()));
        let moved = moved.take().expect("moved while the export ran");
        let other = winstate::chrome(&moved).expect("chrome");
        assert_eq!(other.export_toast.text(), None);
    });
}

/// TDD 25.23: a close that waited for the export finds its tab the window's last one. The
/// window closes with it. Mutation: closing the tab as though others stood beside it
/// leaves a window with no tabs.
#[gtktest::test]
fn a_close_that_waited_and_finds_its_tab_alone_closes_the_window() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        for discard in [false, true] {
            let pair = Pair::open(&format!("waitedalone{discard}"), dir.path(), "saved\n");
            if discard {
                pair.two.editor_buf.set_text("discarded\n");
            }
            let chrome = winstate::chrome(&pair.window).expect("chrome");
            let export =
                statusbar::ExportProgress::arm(&chrome, pair.two.id, &gtk::PrintOperation::new());
            tabs::close_specific_tab(&pair.window, Rc::clone(&pair.two));
            if discard {
                answer(&pair.window, gtk::ResponseType::Reject);
            }
            assert!(winstate::tab_by_id(pair.two.id).is_some(), "precondition");
            pair.move_out(&pair.one);

            export.finish();
            // A window that closed has left its application; its tabs' state goes with
            // the last reference to it, which this test still holds.
            assert!(
                settle(|| pair.window.application().is_none()),
                "discard: {discard}: a window with no tabs was left open"
            );
            if discard {
                assert!(winstate::tab_by_id(pair.two.id).is_none());
            }
        }
    });
}

/// TDD 25.23: a tab moved to another window while its close waits is closed where it is,
/// and leaves nothing of itself in that window. Mutation: finishing against the window the
/// close was asked in drops the tab's state and leaves its tab in the other strip.
#[gtktest::test]
fn a_close_that_waited_follows_its_tab_to_another_window() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        let pair = Pair::open("waitedmoved", dir.path(), "saved\n");
        let chrome = winstate::chrome(&pair.window).expect("chrome");
        let export =
            statusbar::ExportProgress::arm(&chrome, pair.two.id, &gtk::PrintOperation::new());
        tabs::close_specific_tab(&pair.window, Rc::clone(&pair.two));
        let other = pair.move_out(&pair.two);
        let other_chrome = winstate::chrome(&other).expect("chrome");
        create_tab_in_window(&other, "three\n", None, false, true).expect("tab");

        export.finish();
        assert!(settle(|| winstate::tab_by_id(pair.two.id).is_none()));
        assert!(
            other_chrome.tabs.page_num(&pair.two.content_box).is_none(),
            "the tab stayed in the strip with no state behind it"
        );
        assert!(winstate::tab_by_id(pair.one.id).is_some());
    });
}

/// TDD 25.23: once the exported document has moved to another window, closing what is left
/// behind leaves the export running, and closing that document still stops it. Mutation: a
/// close that looks only at its own window's tabs cancels the export in the first half, and
/// lets the document go beneath it in the second.
#[gtktest::test]
fn an_export_whose_document_moved_is_stopped_only_by_closing_that_document() {
    let dir = tempfile::tempdir().unwrap();
    crate::session::with_state_home_for_test(dir.path(), || {
        let _teardown = testkit::Teardown::new();
        let pair = Pair::open("exportmoved", dir.path(), "saved\n");
        let third = create_tab_in_window(&pair.window, "three\n", None, false, true)
            .and_then(winstate::tab_by_id)
            .expect("tab");
        let chrome = winstate::chrome(&pair.window).expect("chrome");
        let export =
            statusbar::ExportProgress::arm(&chrome, pair.one.id, &gtk::PrintOperation::new());
        let other = pair.move_out(&pair.one);

        tabs::close_specific_tab(&pair.window, Rc::clone(&third));
        assert!(winstate::tab_by_id(third.id).is_none(), "closed at once");
        assert!(chrome.after_export.borrow().is_empty(), "nothing waited");

        let companion = create_tab_in_window(&other, "four\n", None, false, true);
        assert!(companion.is_some());
        tabs::close_specific_tab(&other, Rc::clone(&pair.one));
        assert_eq!(chrome.after_export.borrow().len(), 1, "it waits");
        export.finish();
        assert!(settle(|| winstate::tab_by_id(pair.one.id).is_none()));
    });
}

//! The notice an export that worked leaves behind: the file it wrote, and an offer to open
//! it in the system's default application (TDD 25.32).
//!
//! It is about a file rather than a document, so it survives a tab switch, and it stays
//! until it is answered or the window's next export starts. It gives way to the
//! prompts about a document and the passing notice, and the notice about updates gives way
//! to it (`window::cornernotice`). A failed export says so through the
//! passing notice instead (`toast::show_export_toast`).

use super::cornernotice::{CornerNotice, Reply};
use super::toast::INFO_STATUS_TIME;
use super::*;
use crate::icons::Icon;
use crate::launch::NotOpened;
use std::path::Path;

/// The notice. A cloneable handle.
#[derive(Clone)]
pub(crate) struct ExportToast {
    notice: CornerNotice,
    /// How many exports the window has started, which numbers them.
    started: Rc<Cell<u64>>,
}

/// One export, from its start to its outcome, and the window it reports to. Exports can
/// overlap, and one that finishes late must not put its offer in place of a newer one's.
pub(super) struct Started {
    chrome: Rc<winstate::WindowChrome>,
    number: u64,
}

impl Started {
    /// An export starts in the window `chrome` belongs to. The offer about the last one
    /// goes: it must not outlast this one's failure and read as its success.
    pub(super) fn new(chrome: Rc<winstate::WindowChrome>) -> Self {
        let toast = &chrome.export_toast;
        toast.notice.withdraw();
        let number = toast.started.get() + 1;
        toast.started.set(number);
        Self { chrome, number }
    }

    pub(super) fn chrome(&self) -> &Rc<winstate::WindowChrome> {
        &self.chrome
    }

    fn is_the_newest(&self) -> bool {
        self.chrome.export_toast.started.get() == self.number
    }
}

impl ExportToast {
    /// Build it, hidden, giving way to `others`.
    pub(super) fn new(others: &[&gtk::Box]) -> Self {
        Self {
            notice: CornerNotice::new(others),
            started: Rc::default(),
        }
    }

    /// For mounting into the content overlay.
    pub(super) fn widget(&self) -> &gtk::Box {
        self.notice.widget()
    }

    #[cfg(all(test, feature = "gtk-integration-tests"))]
    pub(super) fn withdraw(&self) {
        self.notice.withdraw();
    }

    #[cfg(all(test, feature = "gtk-integration-tests"))]
    pub(crate) fn text(&self) -> Option<String> {
        self.notice.is_up().then(|| self.notice.text())
    }
}

/// Say that `export` wrote `path` and offer to open it, in the window it was started from,
/// and announce it in the status bar, which is what a screen reader reads (TDD 25.14). When
/// a newer export has started, the corner is that one's: this one is announced in passing.
pub(super) fn offer_exported_file(export: &Started, path: &Path) {
    let chrome = &export.chrome;
    let name = file_name(path);
    let text = format!("Exported {name}");
    if !export.is_the_newest() {
        super::toast::show_export_toast(chrome, &text);
        return;
    }
    // Weak: the button belongs to the chrome's own notice.
    let weak = Rc::downgrade(chrome);
    let file = path.to_owned();
    let open = Reply {
        label: "Open",
        about: Some(path.display().to_string()),
        suggested: true,
        ends_the_notice: true,
        act: Box::new(move || {
            let weak = weak.clone();
            let shown = file.clone();
            crate::launch::open_file(file.clone(), move |why| {
                if let Some(chrome) = weak.upgrade() {
                    say_not_opened(&chrome, &shown, &why);
                }
            });
        }),
    };
    let notice = &chrome.export_toast.notice;
    notice.show(Icon::DocumentSaveAs, &text, vec![open, dismiss()]);
    chrome.push_timed_notice(&text, INFO_STATUS_TIME);
}

/// Say why the exported `path` was not opened. It stays until dismissed, like the offer it
/// answers; a newer export's offer already up is left alone, and the reason passes above it.
pub(super) fn say_not_opened(chrome: &Rc<winstate::WindowChrome>, path: &Path, why: &NotOpened) {
    let text = why.text(&file_name(path));
    let notice = &chrome.export_toast.notice;
    if notice.is_up() {
        super::toast::show_export_toast(chrome, &text);
        return;
    }
    notice.show(Icon::DialogWarning, &text, vec![dismiss()]);
    chrome.push_timed_notice(text.trim_end_matches('.'), INFO_STATUS_TIME);
}

fn dismiss() -> Reply {
    Reply {
        label: "Dismiss",
        about: None,
        suggested: false,
        ends_the_notice: true,
        act: Box::new(|| {}),
    }
}

/// What the reader calls the file at `path`.
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::export::ExportTarget;
    use crate::launch::desktop;
    use crate::window::export::run_export;
    use crate::window::export::testkit::{exporting_window, pump};
    use crate::window::testkit::Teardown;
    use gtk::gio::IOErrorEnum;
    use std::time::Duration;

    struct Rig {
        window: ApplicationWindow,
        st: Rc<TabState>,
        dir: tempfile::TempDir,
        _teardown: Teardown,
    }

    impl Rig {
        fn new(id: &str) -> Self {
            let _teardown = Teardown::new();
            let (window, st) = exporting_window(id, "# Title\n\ntext\n");
            Self {
                window,
                st,
                dir: tempfile::tempdir().expect("temp dir"),
                _teardown,
            }
        }

        fn chrome(&self) -> Rc<winstate::WindowChrome> {
            winstate::chrome(&self.window).expect("chrome")
        }

        fn text(&self) -> Option<String> {
            self.chrome().export_toast.text()
        }

        fn shown(&self) -> bool {
            self.chrome().export_toast.widget().get_visible()
        }

        fn status(&self) -> String {
            let text = self.chrome().status.borrow().label_text();
            text
        }

        /// Export to `name` and wait for its offer.
        fn export(&self, target: ExportTarget, name: &str) -> std::path::PathBuf {
            let path = self.dir.path().join(name);
            run_export(&self.window, Rc::clone(&self.st), target, path.clone());
            let expected = Some(format!("Exported {name}"));
            pump("the offer", &mut || self.text() == expected);
            path
        }

        fn button(&self, label: &str) -> Option<gtk::Button> {
            let row = crate::window::toast::answers_of(self.chrome().export_toast.widget());
            let mut child = row.first_child();
            while let Some(widget) = child {
                let button = widget.downcast_ref::<gtk::Button>()?;
                if button.label().as_deref() == Some(label) {
                    return Some(button.clone());
                }
                child = widget.next_sibling();
            }
            None
        }

        fn click(&self, label: &str) {
            self.button(label).expect(label).emit_clicked();
        }
    }

    /// TDD 25.14, 25.32: either export leaves the offer, and Open hands over exactly the
    /// file that was written, whatever it is called.
    #[gtktest::test]
    fn an_export_offers_the_file_it_wrote_and_open_opens_that_file() {
        let rig = Rig::new("exportoffer");
        for (target, name) in [
            (ExportTarget::Html, "C# notes, 100% – é #2.html"),
            (ExportTarget::Pdf, "two words.pdf"),
        ] {
            let path = rig.export(target, name);
            assert!(path.is_file() && rig.shown());
            assert!(rig.status().starts_with("Exported "), "{}", rig.status());
            let opened = desktop::answering(None, || {
                rig.click("Open");
                assert_eq!(rig.text(), None, "answered");
                pump("the file to be handed over", &mut || {
                    desktop::received() > 0
                });
            });
            let opened: Vec<_> = opened
                .iter()
                .map(|uri| gtk::gio::File::for_uri(uri).path())
                .collect();
            assert_eq!(opened, [Some(path)]);
            assert_eq!(rig.text(), None, "it opened: nothing more to say");
        }
    }

    /// TDD 25.33: the reader is told, until they dismiss it, and is not offered Open again.
    #[gtktest::test]
    fn a_file_that_cannot_be_opened_says_why() {
        let rig = Rig::new("exportnotopened");
        let said = |what: &str| {
            let text = rig.text().unwrap_or_default();
            text.starts_with("Could not open page.html") && text.contains(what)
        };
        rig.export(ExportTarget::Html, "page.html");
        desktop::answering(Some(IOErrorEnum::NotSupported), || {
            rig.click("Open");
            pump("the reason", &mut || said("no application"));
        });
        assert!(rig.shown() && rig.button("Open").is_none());
        assert!(
            rig.status().starts_with("Could not open"),
            "{}",
            rig.status()
        );
        rig.click("Dismiss");
        assert_eq!(rig.text(), None);

        let path = rig.export(ExportTarget::Html, "page.html");
        std::fs::remove_file(path).expect("remove");
        let opened = desktop::answering(None, || {
            rig.click("Open");
            pump("the reason", &mut || said("no longer there"));
        });
        assert!(opened.is_empty(), "nothing was handed over: {opened:?}");
    }

    /// TDD 25.32: one offer at a time, the newest; and a failure takes the last one down
    /// rather than leave it to be read as this one's.
    #[gtktest::test]
    fn the_next_export_replaces_the_offer_and_a_failed_one_leaves_none() {
        let rig = Rig::new("exportnewer");
        rig.export(ExportTarget::Html, "first.html");
        let second = rig.export(ExportTarget::Html, "second.html");
        let opened = desktop::answering(None, || {
            rig.click("Open");
            pump("the file to be handed over", &mut || {
                desktop::received() > 0
            });
        });
        let opened = gtk::gio::File::for_uri(&opened[0]).path();
        assert_eq!(opened, Some(second));

        for target in [ExportTarget::Html, ExportTarget::Pdf] {
            rig.export(ExportTarget::Html, "third.html");
            let nowhere = rig.dir.path().join("absent").join("out");
            run_export(&rig.window, Rc::clone(&rig.st), target, nowhere);
            pump("the failure", &mut || {
                rig.status().starts_with("Export failed")
            });
            assert_eq!(rig.text(), None, "{target:?}");
        }
    }

    /// Start exporting to `name`, to a disk that takes `delay` over it, and return once that
    /// write is under way.
    fn start_slowly(rig: &Rig, name: &str, delay: Duration) -> std::path::PathBuf {
        let _slow = crate::docio::slow_io(delay);
        let path = rig.dir.path().join(name);
        let st = Rc::clone(&rig.st);
        run_export(&rig.window, st, ExportTarget::Html, path.clone());
        pump("the write to be under way", &mut || {
            rig.status() == "Exporting…"
        });
        assert!(!path.exists(), "{name} is still being written");
        path
    }

    /// TDD 25.32: two exports out at once, and the older finishes last. Mutations: offer
    /// whichever finished last; number an export when it finishes, not when it starts.
    #[gtktest::test]
    fn an_older_export_that_finishes_late_leaves_the_newer_ones_offer() {
        let rig = Rig::new("exportoverlap");
        let passing = || rig.chrome().info_toast.widget().get_visible();

        let older = start_slowly(&rig, "a.html", Duration::from_secs(3));
        let newer = rig.export(ExportTarget::Html, "b.html");
        assert!(!older.exists(), "the control: the older one is still out");
        assert!(!passing());
        pump("the older one to be announced", &mut || {
            rig.status() == "Exported a.html"
        });
        assert!(older.is_file());
        assert!(passing(), "on screen too");
        assert_eq!(rig.text().as_deref(), Some("Exported b.html"));
        rig.chrome().info_toast.hide();
        assert!(rig.shown(), "the offer is back");
        let opened = desktop::answering(None, || {
            rig.click("Open");
            pump("the file to be handed over", &mut || {
                desktop::received() > 0
            });
        });
        let opened = gtk::gio::File::for_uri(&opened[0]).path();
        assert_eq!(opened, Some(newer));
    }

    /// TDD 25.32: the older one finishes first, while the newer is still out: the corner is
    /// not its own.
    #[gtktest::test]
    fn an_older_export_is_only_announced_while_a_newer_one_is_out() {
        let rig = Rig::new("exportoverlapfirst");
        start_slowly(&rig, "a.html", Duration::from_secs(2));
        let _slow = crate::docio::slow_io(Duration::from_secs(5));
        let newer = rig.dir.path().join("b.html");
        let st = Rc::clone(&rig.st);
        run_export(&rig.window, st, ExportTarget::Html, newer.clone());
        pump("the older one to be announced", &mut || {
            rig.status() == "Exported a.html"
        });
        assert!(!newer.exists(), "the control: the newer one is still out");
        assert_eq!(rig.text(), None);
        pump("the newer one's offer", &mut || {
            rig.text().as_deref() == Some("Exported b.html")
        });
    }

    /// TDD 25.34, one corner. Mutation: leave any of the four out of the list the notice is
    /// built with.
    #[gtktest::test]
    fn the_offer_waits_for_the_notices_about_a_document() {
        let rig = Rig::new("exportcorner");
        rig.export(ExportTarget::Html, "page.html");
        let chrome = rig.chrome();
        for (what, other) in [
            ("conflict", &chrome.conflict_toast),
            ("recovery", &chrome.recovery_toast),
            ("backing loss", &chrome.backing_loss_toast),
            ("passing notice", chrome.info_toast.widget()),
        ] {
            assert!(rig.shown(), "before the {what}");
            other.set_visible(true);
            assert!(!rig.shown(), "two in one corner cover each other: {what}");
            assert!(rig.text().is_some(), "waiting: {what}");
            other.set_visible(false);
        }
        assert!(rig.shown());
    }

    /// TDD 25.34, 32.5: whichever comes first, the export's notice is the one shown, and the
    /// question about updates is back when it goes. Mutation: build the offer to give way
    /// to the update notice.
    #[gtktest::test]
    fn the_export_notice_goes_ahead_of_the_one_about_updates() {
        use crate::update::Notice;
        let rig = Rig::new("exportupdates");
        let app = rig.window.application().expect("application");
        let update = rig.chrome().update_toast.clone();
        let ask = || super::show_update_notice(&app, &rig.window, Notice::Question, |_| {});
        let only_the_export = |when: &str| {
            assert!(rig.shown(), "{when}");
            assert!(!update.widget_for_test().get_visible(), "{when}: both");
            assert_eq!(update.notice(), Some(Notice::Question), "{when}: lost");
        };
        let question_is_back = |when: &str| {
            assert!(!rig.shown(), "{when}");
            assert!(update.widget_for_test().get_visible(), "{when}");
        };

        ask();
        question_is_back("before any export");
        rig.export(ExportTarget::Html, "page.html");
        only_the_export("the question was there first");
        rig.chrome().conflict_toast.set_visible(true);
        assert!(!rig.shown() && !update.widget_for_test().get_visible());
        rig.chrome().conflict_toast.set_visible(false);
        only_the_export("after a document's prompt");
        desktop::answering(Some(IOErrorEnum::NotSupported), || {
            rig.click("Open");
            pump("the reason", &mut || {
                rig.text()
                    .is_some_and(|text| text.contains("no application"))
            });
        });
        only_the_export("it could not be opened");
        rig.click("Dismiss");
        question_is_back("the reason dismissed");

        update.withdraw();
        rig.export(ExportTarget::Html, "page.html");
        ask();
        only_the_export("the offer was there first");
        rig.click("Dismiss");
        question_is_back("the offer dismissed");
    }

    /// TDD 25.32: the notice does not take the keyboard; a button that was given it by hand
    /// hands it to the document when the notice goes.
    #[gtktest::test]
    fn the_offer_leaves_the_keyboard_with_the_document() {
        let rig = Rig::new("exportfocus");
        let in_document = || {
            let pane = rig.st.split.preview_scroller().expect("a preview");
            crate::window::panefocus::focus_is_within(&rig.window, pane.upcast_ref())
        };
        pump("the document to have the keyboard", &mut || in_document());
        rig.export(ExportTarget::Html, "page.html");
        assert!(in_document(), "the notice took the keyboard");
        let open = rig.button("Open").expect("Open");
        assert!(open.grab_focus(), "reachable from the keyboard");
        assert!(!in_document());
        rig.click("Dismiss");
        assert!(in_document(), "and given back");
    }

    /// A name with no space in it wraps rather than push the notice off the window.
    #[gtktest::test]
    fn a_long_file_name_does_not_widen_the_notice() {
        let _teardown = Teardown::new();
        let toast = ExportToast::new(&[]);
        let natural = |chars: usize| {
            let text = format!("Exported {}.html", "x".repeat(chars));
            toast
                .notice
                .show(Icon::DocumentSaveAs, &text, vec![dismiss()]);
            let widths = toast.widget().measure(gtk::Orientation::Horizontal, -1);
            (widths.0, widths.1)
        };
        assert_eq!(natural(60), natural(240));
    }
}

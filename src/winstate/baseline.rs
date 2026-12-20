//! The text a tab was last loaded or saved with, and whether its editor still holds it.
//!
//! A dozen surfaces ask the second question on every key press — the status bar, the tab
//! label, Save, Save All, the crash-recovery snapshot — and answering it from scratch
//! copies the whole document out of GTK. So it is answered once and remembered:
//!
//! - **Texts of different lengths differ**, and both lengths are already known. This is
//!   nearly every key press of a document being edited, and it copies nothing.
//! - **At equal lengths the texts are compared**, once, whoever asks and however often.
//!
//! Staleness: the remembered answer is dropped by every edit, before the buffer changes,
//! and by every new baseline. Dropping it from `changed` would not do, since the surfaces
//! above hang off that signal too and may be called first. No `insert-text` or
//! `delete-range` handler may therefore ask: it would be remembered about the old text.

use std::cell::{Cell, Ref, RefCell};
use std::rc::Rc;

use gtk::prelude::*;

use crate::saferizer::BufferText;

pub(crate) struct Baseline {
    text: RefCell<String>,
    /// `text`'s length in characters, as the buffer counts its own.
    chars: Cell<usize>,
    /// Whether the editor's text differs from `text`; `None` until asked since either moved.
    differs: Rc<Cell<Option<bool>>>,
    #[cfg(test)]
    pub(crate) copies: Cell<usize>,
}

impl Baseline {
    /// `text` as the clean baseline of the document in `buffer`.
    pub(super) fn of(text: String, buffer: &sourceview::Buffer) -> Self {
        let differs = Rc::new(Cell::new(None));
        buffer.connect_insert_text({
            let differs = Rc::clone(&differs);
            move |_, _, _| differs.set(None)
        });
        buffer.connect_delete_range({
            let differs = Rc::clone(&differs);
            move |_, _, _| differs.set(None)
        });
        Self {
            chars: Cell::new(text.chars().count()),
            text: RefCell::new(text),
            differs,
            #[cfg(test)]
            copies: Cell::new(0),
        }
    }

    pub(super) fn text(&self) -> Ref<'_, String> {
        self.text.borrow()
    }

    pub(super) fn adopt(&self, text: String) {
        self.chars.set(text.chars().count());
        self.text.replace(text);
        self.differs.set(None);
    }

    /// Whether `buffer`, the one this was made for, holds anything but the baseline.
    pub(super) fn differs_from(&self, buffer: &sourceview::Buffer) -> bool {
        if let Some(known) = self.differs.get() {
            return known;
        }
        let differs = buffer.char_count() as usize != self.chars.get() || {
            #[cfg(test)]
            self.copies.set(self.copies.get() + 1);
            BufferText::of(buffer).as_str() != *self.text.borrow()
        };
        self.differs.set(Some(differs));
        differs
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod tests {
    use super::*;

    /// Every way the text or the baseline can move, each checked against a comparison made
    /// from scratch and asked twice, so an answer remembered too long shows.
    #[gtktest::test]
    fn the_remembered_answer_is_always_the_true_one() {
        let buffer = crate::lineendings::new_editor_buffer();
        buffer.set_enable_undo(true);
        buffer.begin_irreversible_action();
        buffer.set_text("näme one\n");
        buffer.end_irreversible_action();
        let baseline = Baseline::of("näme one\n".into(), &buffer);
        let check = |expected: bool, after: &str| {
            let fresh = BufferText::of(&buffer).as_str() != *baseline.text();
            assert_eq!(fresh, expected, "the fixture, after {after}");
            assert_eq!(baseline.differs_from(&buffer), expected, "after {after}");
            assert_eq!(baseline.differs_from(&buffer), expected, "again, {after}");
        };
        check(false, "loading");

        buffer.insert(&mut buffer.start_iter(), "x");
        check(true, "typing");
        buffer.undo();
        check(false, "undoing back to the saved text");
        buffer.redo();
        check(true, "redoing");
        buffer.delete(&mut buffer.start_iter(), &mut buffer.iter_at_offset(1));
        check(false, "deleting what was typed");

        // The same length throughout, seen from outside.
        buffer.delete(&mut buffer.start_iter(), &mut buffer.iter_at_offset(1));
        buffer.insert(&mut buffer.start_iter(), "N");
        check(true, "replacing a letter");
        baseline.adopt("Näme one\n".into());
        check(false, "saving");
        baseline.adopt("Näme two\n".into());
        check(true, "a baseline of the same length moving away");

        baseline.adopt("Näme one, longer\n".into());
        check(true, "a baseline of another length");
        buffer.set_text("Näme one, longer\n");
        check(false, "the text catching up with it");
        baseline.adopt("Näme two\n".into());

        buffer.set_text("Näme two\r");
        check(false, "a load whose lone CR is repaired on the way in");
    }

    /// Asked from inside `changed` by a handler connected before the baseline was, which is
    /// where the window's own surfaces ask.
    #[gtktest::test]
    fn a_handler_connected_first_is_not_told_the_old_answer() {
        let buffer = crate::lineendings::new_editor_buffer();
        buffer.set_text("ab");
        let slot: Rc<RefCell<Option<Baseline>>> = Rc::default();
        let seen: Rc<RefCell<Vec<bool>>> = Rc::default();
        buffer.connect_changed({
            let (slot, seen) = (Rc::clone(&slot), Rc::clone(&seen));
            move |b| {
                if let Some(baseline) = slot.borrow().as_ref() {
                    seen.borrow_mut().push(baseline.differs_from(b));
                }
            }
        });
        slot.replace(Some(Baseline::of("ab".into(), &buffer)));
        assert!(!slot.borrow().as_ref().unwrap().differs_from(&buffer));

        buffer.insert(&mut buffer.end_iter(), "c");
        buffer.delete(&mut buffer.iter_at_offset(2), &mut buffer.end_iter());
        assert_eq!(*seen.borrow(), [true, false]);
    }

    /// Typing copies nothing in any tab, and an edit that keeps the length copies the one
    /// document it is in, once, however many surfaces ask.
    #[gtktest::test]
    fn a_key_press_copies_the_edited_document_once_at_most() {
        use crate::window::{create_tab_in_window, new_window};
        let dir = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(dir.path(), || {
            let _teardown = crate::window::testkit::Teardown::new();
            let app = crate::window::testkit::test_app_suffixed("baselinecopies");
            let window = new_window(&app, "baseline", "first tab\n", None);
            create_tab_in_window(&window, "second tab\n", None, false, false);
            let tabs = crate::winstate::tabs_for_window(&window);
            let active = crate::winstate::state(&window).expect("a tab");
            assert_eq!(tabs.len(), 2);
            let copied = || {
                let of = |active_one: bool| {
                    tabs.iter()
                        .filter(|t| (t.id == active.id) == active_one)
                        .map(|t| t.baseline.copies.replace(0))
                        .sum::<usize>()
                };
                (of(true), of(false))
            };
            let buffer = &active.editor_buf;
            // Whatever opening them cost, and the other tab's one answer.
            assert!(!tabs.iter().any(|t| t.is_dirty()));
            copied();

            buffer.insert(&mut buffer.start_iter(), "x");
            assert!(active.is_dirty());
            assert_eq!(copied(), (0, 0), "typing");

            buffer.delete(&mut buffer.start_iter(), &mut buffer.iter_at_offset(1));
            assert!(!active.is_dirty());
            assert_eq!(copied(), (1, 0), "back to the saved length");
        });
    }
}

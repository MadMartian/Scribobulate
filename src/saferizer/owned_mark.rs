//! A `GtkTextMark` that deletes itself from its buffer when its owner goes away.

use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;

/// A `GtkTextMark` this program created, which deletes itself from its buffer when the
/// owner goes away. A region render's write mark and a find bar's captured passage both
/// hold one.
///
/// **Why the delete must be owned rather than called.** An anonymous mark belongs to the
/// BUFFER until `delete_mark` runs; dropping the Rust handle only unrefs the wrapper. The
/// create and the last use are in different functions, so a delete at each exit is the
/// rule the next exit forgets. The marks live in a LIVE buffer, which a tab keeps for its
/// whole life, so one left behind is never collected, and a `GtkTextMark` has no visible
/// effect until something enumerates them, which is why both accumulated silently, one
/// per splice and two per "Search in selection" capture.
///
/// **A wrapper rather than a `Drop` on the owner**, because an owner such as
/// [`crate::renderer::Renderer`] has fields moved out of it when a render finishes (`preview::build`),
/// and a type that implements `Drop` cannot be partially moved from.
#[derive(Debug)]
pub(crate) struct OwnedMark(gtk::TextMark);

impl OwnedMark {
    /// Take ownership of `mark`, which the caller has just created.
    pub(crate) fn new(mark: gtk::TextMark) -> Self {
        keep_in_place(&mark);
        Self(mark)
    }

    /// The mark, for resolving against its buffer.
    pub(crate) fn mark(&self) -> &gtk::TextMark {
        &self.0
    }
}

impl Drop for OwnedMark {
    fn drop(&mut self) {
        if self.0.is_deleted() {
            return;
        }
        if let Some(buffer) = self.0.buffer() {
            buffer.delete_mark(&self.0);
        }
    }
}

thread_local! {
    /// The marks of [`keep_in_place`].
    static HELD: RefCell<Vec<glib::WeakRef<gtk::TextMark>>> = const { RefCell::new(Vec::new()) };
}

/// Have an edit that rewrites text wholesale leave `mark` on its character. GTK would leave
/// it where the text was taken out, and has no way to ask what marks there are.
///
/// Every mark this program holds in an editor across an edit goes through here, an
/// [`OwnedMark`] by itself.
pub(crate) fn keep_in_place(mark: &gtk::TextMark) {
    HELD.with_borrow_mut(|held| {
        held.retain(|held| {
            (held.upgrade()).is_some_and(|held| !held.is_deleted() && held != *mark)
        });
        held.push(mark.downgrade());
    });
}

/// Where the marks of [`keep_in_place`] in `buffer` are.
pub(crate) fn places_held(buffer: &gtk::TextBuffer) -> Vec<i32> {
    HELD.with_borrow(|held| {
        (held.iter().filter_map(glib::WeakRef::upgrade))
            .filter(|mark| !mark.is_deleted() && mark.buffer().as_ref() == Some(buffer))
            .map(|mark| buffer.iter_at_mark(&mark).offset())
            .collect()
    })
}

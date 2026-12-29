//! Letting the page grow at a place in it after it was laid out: a remote image takes the
//! place of its smaller placeholder (TDD 14.14).
//!
//! What grows below the top edge moves nothing the reader is looking at, and goes in at
//! once. What grows above it goes in when the page is at rest, with the reader's place held
//! over it by the code that holds it over a reload (`window::panestay`): not while the
//! reader is scrolling, which putting the page back would stop, nor while a jump or another
//! restore is on its way.

use super::CodePreviewView;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

/// A change that makes the page grow.
pub(super) type Growth = Box<dyn FnOnce(&CodePreviewView)>;

impl CodePreviewView {
    /// Make `growth` at `anchor`, now or when that no longer moves the text being read.
    /// Dropped with the view. `growth` must check that what it changes is still there: the
    /// page may be rendered again first.
    pub(crate) fn grow_at(
        &self,
        anchor: &gtk::TextChildAnchor,
        growth: impl FnOnce(&CodePreviewView) + 'static,
    ) {
        if anchor.is_deleted() {
            return;
        }
        if self.moves_nothing_read(anchor) {
            growth(self);
            return;
        }
        self.imp().growths.borrow_mut().push(Box::new(growth));
        self.grow_when_at_rest();
    }

    /// Whether the page can grow at `anchor` without moving what the reader looks at. A
    /// page never laid out has no reader yet. In a split the panes follow each other, so a
    /// change of height anywhere can move one of them.
    fn moves_nothing_read(&self, anchor: &gtk::TextChildAnchor) -> bool {
        if !crate::saferizer::viewport::has_viewport(self.upcast_ref()) {
            return true;
        }
        let line = self.buffer().iter_at_child_anchor(anchor).line();
        let top = crate::saferizer::viewport::ViewportTopIter::of(self).line();
        line >= top && !self.is_travelling() && !crate::window::is_in_split(self)
    }

    /// Make the waiting growths once nothing moves the page, all in one go. A page that is
    /// not shown is not laid out either, so its growths wait until it is (`map`).
    pub(super) fn grow_when_at_rest(&self) {
        let imp = self.imp();
        if imp.growths.borrow().is_empty() || !self.is_mapped() || imp.growing.replace(true) {
            return;
        }
        // The wait is dropped unrun when the view leaves the window meanwhile; the next
        // `map` then begins another.
        let weak = self.downgrade();
        let over = crate::preview::OnSettled::new(move || {
            if let Some(view) = weak.upgrade() {
                view.imp().growing.set(false);
            }
        });
        crate::farscroll::after_scroll_settles(self.upcast_ref(), move |view| {
            drop(over);
            let Some(view) = view.downcast_ref::<CodePreviewView>() else {
                return;
            };
            if !view.is_mapped() {
                return;
            }
            let growths = view.imp().growths.take();
            crate::window::keep_place_over(view, || {
                for growth in growths {
                    growth(view);
                }
            });
        });
    }

    /// Register one more anchored image, `extent` in size, as
    /// [`set_image_bounded`](Self::set_image_bounded) does a render's.
    pub(crate) fn add_image_bounded(
        &self,
        picture: gtk::Widget,
        extent: crate::renderer::image::Extent,
    ) {
        let imp = self.imp();
        imp.image_bounded
            .borrow_mut()
            .push((picture, extent.w, extent.h));
        imp.last_content_width.set(-1); // force a re-apply on the next allocation
        self.queue_resize();
    }
}

//! The remote images that are alive, by address, held weakly: what a page goes on showing
//! after the cache has let it go.
//!
//! The cache has a budget and a page does not, so two photographs can push each other out of
//! it while both are on the page. A render then takes the texture from here. Nothing here
//! keeps one: the page does, through its pictures, which a refill keeps until the next
//! render's are installed (`preview::render::re_render`).

use gtk::gdk;
use gtk::glib::WeakRef;
use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static SHOWN: RefCell<HashMap<String, WeakRef<gdk::Texture>>> = RefCell::default();
}

/// Remember that `texture` is the image at `uri`, and forget those that are gone.
pub(super) fn note(uri: &str, texture: &gdk::Texture) {
    SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        shown.retain(|_, texture| texture.upgrade().is_some());
        shown.insert(uri.to_owned(), texture.downgrade());
    });
}

/// The texture of the image at `uri`, if anything still holds it.
pub(super) fn texture(uri: &str) -> Option<gdk::Texture> {
    SHOWN.with(|shown| shown.borrow().get(uri)?.upgrade())
}

#[cfg(test)]
pub(super) fn reset_for_test() {
    SHOWN.with(|shown| shown.borrow_mut().clear());
}

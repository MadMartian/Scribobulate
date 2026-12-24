//! The reader's wheel over a page that a reload has just put in place.
//!
//! A reload in Preview builds a new page, and the app can be busy for a while before that
//! has a size. GTK does not hand it a wheel until then; the holder around it hears that
//! instead.

use super::scroll;
use crate::codeview::CodePreviewView;
use gtk::prelude::*;
use gtk::{glib, ScrolledWindow};

/// Hand a wheel turned over `holder` on to the page in it, which `page` finds, where GTK
/// does not.
///
/// It does not while a new page has no size, nor for the first notch after that: until GTK
/// looks again at what is under the pointer, it takes that to be the holder, which had the
/// page before (MEASURED on GTK 4.6.9: 1 to 3 of 20 notches around a reload). Those are the
/// events whose target the holder itself is.
pub(crate) fn wire_wheel_beside_page(
    holder: &gtk::Box,
    page: impl Fn() -> Option<ScrolledWindow> + 'static,
) {
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    wheel.set_propagation_phase(gtk::PropagationPhase::Target);
    let around = holder.downgrade();
    wheel.connect_scroll(move |wheel, _, dy| {
        let (Some(sw), Some(holder)) = (page(), around.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        let page_size = f64::from(holder.height());
        let asked = crate::window::wheelcoalesce::distance_asked(page_size, wheel, dy);
        let view = sw.child().and_downcast::<CodePreviewView>();
        let (Some(view), Some(asked)) = (view, asked) else {
            return glib::Propagation::Proceed;
        };
        if sw.height() == 0 {
            scroll::add_to_place(&sw, &view, asked);
        } else {
            view.note_hand_scroll(scroll::HandScroll::Wheel(Some(asked)));
            let adj = sw.vadjustment();
            let max = (adj.upper() - adj.page_size()).max(0.0);
            crate::saferizer::scrollpos::jump(&adj, (adj.value() + asked).clamp(0.0, max));
        }
        glib::Propagation::Stop
    });
    holder.add_controller(wheel);
}

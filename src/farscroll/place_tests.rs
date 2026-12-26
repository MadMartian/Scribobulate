//! What [`super::place_before_paint`] leaves of the horizontal position.

use super::place_before_paint;
use crate::testpump::{until, until_for, Clock};
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Longer than GTK's scroll animation.
const GLIDE_OVER: Duration = Duration::from_millis(600);

/// The text that is measured starts this far in, as a themed heading's does.
const INSET: i32 = 40;

/// TDD 7.15d. Measuring around a place scrolls towards its x, and on a page briefly wider
/// than its pane (a re-render before its lines are wrapped) that glide outlived the wrap and
/// left the preview shifted sideways. A long unwrapped line keeps the page wide here.
#[gtktest::test]
fn measuring_a_place_does_not_move_the_page_sideways() {
    let buffer = gtk::TextBuffer::new(None);
    buffer.set_text(&format!("Heading\n{}\n", "lorem ipsum ".repeat(400)));
    let inset = gtk::TextTag::builder().left_margin(INSET).build();
    buffer.tag_table().add(&inset);
    buffer.apply_tag(
        &inset,
        &buffer.start_iter(),
        &buffer.iter_at_line(1).unwrap(),
    );
    let view = gtk::TextView::with_buffer(&buffer);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_child(Some(&view));
    let window = gtk::Window::new();
    window.set_default_size(600, 400);
    window.set_child(Some(&scroller));
    window.present();
    let across = scroller.hadjustment();
    {
        let across = across.clone();
        until(
            Clock::Frame,
            "the long line was never measured",
            move || {
                across.upper() > across.page_size() + f64::from(INSET) && across.page_size() > 0.0
            },
        );
    }
    assert_eq!(across.value(), 0.0, "precondition: not scrolled sideways");

    let placed = Rc::new(Cell::new(false));
    let done = Rc::clone(&placed);
    assert!(place_before_paint(
        view.upcast_ref(),
        |_| Some(0),
        move || done.set(true),
    ));
    let start = Instant::now();
    until_for(
        Clock::Frame,
        Duration::from_secs(20),
        "the place was never taken",
        move || placed.get() && start.elapsed() >= GLIDE_OVER,
    );

    assert_eq!(across.value(), 0.0, "the page moved sideways");
    window.destroy();
}

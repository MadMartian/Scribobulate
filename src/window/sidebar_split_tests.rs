//! TDD 20.21: a sidebar divider GTK moves at an UNCHANGED sidebar height is not the
//! reader's split, and a divider the reader moves at that same height is.
//!
//! The clamp that arrives WITH a height change is guarded beside the other sidebar tests
//! in `window/mod.rs`; these cover the two that do not. Their own module because that
//! file is past the size limit.

use super::*;
use crate::testpump::{drain_for, until, until_or_for, Clock};
use std::time::Duration;

/// Outline-heavy, so the annotations section's minimum is what a short window hits, and
/// not so heavy that it only just fits again at [`TALL`]. The room either way is measured
/// on GTK 4.6.9 and macOS 4.24.1: 0.785 needed a window about 730 px tall on macOS, which
/// a small CI screen does not give.
const CHOSEN: f64 = 0.7;
/// Leaves each section room to grow without the window having to.
const EVEN: f64 = 0.5;
const WIDTH: i32 = 800;
/// No taller than the sibling tests in `window/mod.rs` open, so a small CI screen holds it.
const TALL: i32 = 720;
/// Too short for [`CHOSEN`] to leave the annotations section its minimum, yet tall enough
/// that the two minimums leave the divider some travel for the keyboard test to use.
const SQUEEZED: i32 = 460;

fn settle() {
    drain_for(Clock::Frame, Duration::from_millis(300));
}

/// A window restored at `height` with both sidebar sections shown, split at `split`.
fn restored(id: &str, height: i32, split: f64) -> (ApplicationWindow, gtk::Paned) {
    let app = crate::window::testkit::test_app_suffixed(id);
    let window = build_window(
        &app,
        "IT-sidebarsplit",
        "# H\n\ntext {>>note<<}",
        None,
        &WindowInit {
            width: WIDTH,
            height,
            chrome: crate::session::ChromeSession {
                annotations_visible: true,
                sidebar_split: split,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    window.present();
    let sidebar = winstate::chrome(&window)
        .expect("chrome registered")
        .outline_scroller
        .ancestor(gtk::Paned::static_type())
        .and_downcast::<gtk::Paned>()
        .expect("the outline sits in the sidebar's paned");
    until(Clock::Frame, "the sidebar is allocated", || {
        sidebar.height() > 0
    });
    settle();
    (window, sidebar)
}

fn stored(window: &ApplicationWindow) -> f64 {
    read_window_chrome(window).sidebar_split
}

/// Where `split` puts the divider at the sidebar's present height, sections permitting.
fn wanted(sidebar: &gtk::Paned, split: f64) -> i32 {
    crate::session::sidebar_divider_position(split, sidebar.height()).expect("allocated")
}

/// `false`, with the skip announced, where the platform would not make the window short
/// enough for the annotations section to stand in the way of the chosen split.
fn squeezed(sidebar: &gtk::Paned) -> bool {
    let squeezed = sidebar.max_position() < wanted(sidebar, CHOSEN);
    if !squeezed {
        println!(
            "SKIPPED [TDD 20.21]: the sidebar opened {}px tall, where the chosen split still \
             fits (divider {}, travel ends at {}). The behaviour this test verifies is NOT \
             verified by this run.",
            sidebar.height(),
            wanted(sidebar, CHOSEN),
            sidebar.max_position()
        );
    }
    squeezed
}

/// The restart scenario: opened squeezed, laid out again at that same height, then grown.
///
/// The second layout is staged with `queue_resize` because in the running app it comes
/// from whatever next disturbs the sidebar. Restoring used to put the divider past the
/// end of its travel, so that layout moved it back with no height change beside it.
#[gtktest::test]
fn a_window_restored_squeezed_keeps_the_readers_split() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, sidebar) = restored("splitrestored", SQUEEZED, CHOSEN);
    if !squeezed(&sidebar) {
        return;
    }
    let height = sidebar.height();
    sidebar.queue_resize();
    settle();
    assert_eq!(
        sidebar.height(),
        height,
        "precondition: laid out again at an unchanged height"
    );
    assert_eq!(
        sidebar.position(),
        sidebar.max_position(),
        "precondition: the annotations section's minimum holds the divider"
    );
    assert_eq!(
        stored(&window),
        CHOSEN,
        "the squeezed position was stored as the reader's split"
    );

    crate::window::testkit::resize_mapped_window(&window, WIDTH, TALL);
    let fits = until_or_for(Clock::Frame, Duration::from_secs(10), || {
        wanted(&sidebar, CHOSEN) < sidebar.max_position()
    });
    assert!(
        fits,
        "precondition: the chosen split fits once the window has grown (window {}px, sidebar \
         {}px, was {height}px; divider wanted at {}, travel ends at {})",
        window.height(),
        sidebar.height(),
        wanted(&sidebar, CHOSEN),
        sidebar.max_position()
    );
    settle();
    assert_eq!(
        sidebar.position(),
        wanted(&sidebar, CHOSEN),
        "growing the window brings the reader's split back"
    );
    assert_eq!(stored(&window), CHOSEN, "and it is still the one saved");
}

/// A section whose minimum grows (its filter bar opening does this) pushes the divider
/// at an unchanged height. That is not the reader's move, and the split returns once the
/// section lets go.
#[gtktest::test]
fn a_section_that_grows_moves_the_divider_without_storing_it() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, sidebar) = restored("splitsection", TALL, EVEN);
    let height = sidebar.height();
    let chosen = wanted(&sidebar, EVEN);
    assert_eq!(
        sidebar.position(),
        chosen,
        "precondition: the chosen split fits"
    );
    let outline = sidebar.start_child().expect("outline section");
    let annotations = sidebar.end_child().expect("annotations section");
    let slack = 40;
    for (section, minimum) in [
        (&annotations, height - chosen + slack),
        (&outline, chosen + slack),
    ] {
        section.set_size_request(-1, minimum);
        settle();
        assert_eq!(
            sidebar.height(),
            height,
            "precondition: the height did not move"
        );
        assert_ne!(
            sidebar.position(),
            chosen,
            "precondition: the section pushed the divider"
        );
        assert_eq!(
            stored(&window),
            EVEN,
            "a section's growth was stored as the reader's split"
        );

        section.set_size_request(-1, -1);
        settle();
        assert_eq!(
            sidebar.position(),
            chosen,
            "the split returns once the section lets go"
        );
        assert_eq!(stored(&window), EVEN);
    }
}

/// The other direction: in the same squeezed window, a divider moved from the keyboard
/// IS the reader's, from the very position GTK had clamped it to.
#[gtktest::test]
fn a_keyboard_move_in_a_squeezed_window_is_stored() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, sidebar) = restored("splitkeyboard", SQUEEZED, CHOSEN);
    if !squeezed(&sidebar) {
        return;
    }
    sidebar.queue_resize();
    settle();
    let clamped = sidebar.position();
    assert!(
        sidebar.min_position() < clamped,
        "precondition: the divider has somewhere to go"
    );
    assert!(sidebar.grab_focus(), "the divider takes the focus");
    let handled = sidebar.emit_by_name::<bool>("move-handle", &[&gtk::ScrollType::StepUp]);
    assert!(handled, "precondition: GTK moved the focused divider");
    settle();
    assert_eq!(sidebar.position(), clamped - 1);
    assert_eq!(
        Some(stored(&window)),
        crate::session::sidebar_split_fraction(clamped - 1, sidebar.height()),
        "the reader's own move is stored"
    );
}

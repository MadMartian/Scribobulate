//! The empty space above a page's first line, where it is easily lost: a tab in the
//! background laid out anew (TDD 7.15d), and a navigation to that line.

use super::testkit::settle_panes;
use super::*;
use crate::testpump::{drain_for, until, Clock};
use std::time::Duration;

/// Scroll positions that leave a part of the first line's empty space showing, none of it,
/// all of it, and that cut the line itself.
const PLACES: [f64; 5] = [7.0, 3.0, 16.0, 0.0, 25.0];

fn doc() -> String {
    (1..=60).fold("# Guide\n\n".to_string(), |doc, n| {
        doc + &format!("## Part {n}\n\n{}\n\n", "Some words. ".repeat(40))
    })
}

struct Open {
    app: gtk::Application,
    window: ApplicationWindow,
    st: Rc<TabState>,
    other: Rc<TabState>,
}

/// A window with the document in front, in `mode`, and a second tab behind it.
fn open(id: &str, mode: &str) -> Open {
    let app = crate::window::testkit::test_app_suffixed(&format!("pagetop{id}{mode}"));
    let window = crate::window::new_window(&app, "IT-pagetop", &doc(), None);
    window.set_default_size(1000, 700);
    window.present();
    let st = state(&window).expect("a tab");
    window.change_action_state("view-mode", &mode.to_variant());
    settle_panes(&st);
    let other = crate::window::create_tab_in_window(&window, "# Other\n", None, true, false)
        .and_then(crate::winstate::tab_by_id)
        .expect("a second tab");
    show(&st);
    settle_panes(&st);
    Open {
        app,
        window,
        st,
        other,
    }
}

fn show(st: &TabState) {
    st.chrome().tabs.focus_page(&st.content_box);
}

fn page(st: &TabState) -> gtk::Adjustment {
    let sw = st.split.preview_scroller().expect("a preview");
    sw.vadjustment()
}

/// Scroll the page there as the reader does by hand.
fn scroll_to(st: &TabState, value: f64) {
    use gtk::subclass::prelude::*;
    let sw = st.split.preview_scroller().expect("a preview");
    let view = sw
        .child()
        .and_downcast::<crate::codeview::CodePreviewView>();
    st.scroll.driver.set(winstate::ScrollDriver::Preview);
    view.expect("a view").imp().user_scrolling.set(true);
    crate::saferizer::scrollpos::jump(&sw.vadjustment(), value);
    settle_panes(st);
    assert_eq!(page(st).value(), value, "precondition: scrolled there");
}

/// Go behind the other tab, do `change`, come back, and answer where the page is.
fn behind(o: &Open, change: impl FnOnce()) -> f64 {
    show(&o.other);
    settle_panes(&o.other);
    change();
    show(&o.st);
    until(Clock::Frame, "the preview to be rebuilt", || {
        !o.st.needs_render.get() && o.st.split.preview_scroller().is_some()
    });
    settle_panes(&o.st);
    page(&o.st).value()
}

/// Let the tabs in the background be rendered, as the pump does while the reader is away,
/// and everything that waits on that run out.
fn render_behind(o: &Open) {
    crate::window::start_deferred_prerender_pump(&o.app);
    until(Clock::Idle, "the page to be rendered", || {
        !o.st.needs_render.get()
    });
    drain_for(Clock::Frame, Duration::from_millis(600));
}

/// TDD 7.15d for a tab in the background, whose preview a theme change drops: built anew as
/// the reader comes back, or while they are away, and dropped again after that.
#[gtktest::test]
fn a_theme_change_behind_another_tab_keeps_the_space_above_the_first_line() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["preview", "split"] {
        let o = open("theme", mode);
        let retheme = || crate::app::re_render_all_windows(&o.app);
        for at in PLACES {
            scroll_to(&o.st, at);
            assert_eq!(behind(&o, retheme), at, "{mode}: built on coming back");
            // Side by Side is only ever built by coming back.
            if mode == "split" {
                continue;
            }
            let now = behind(&o, || {
                retheme();
                render_behind(&o);
            });
            assert_eq!(now, at, "{mode}: built in the background");
            let now = behind(&o, || {
                retheme();
                render_behind(&o);
                retheme();
                render_behind(&o);
            });
            assert_eq!(now, at, "{mode}: built in the background twice");
        }
        o.window.close();
    }
}

/// The same for zooms, which a background tab keeps its page through: fast ones, and ones
/// it settles between, ending on the size it began at. To the pixel: read back at each size
/// in turn, the space lost one to rounding.
#[gtktest::test]
fn zooms_behind_another_tab_keep_the_space_above_the_first_line() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("zoom", "preview");
    for at in PLACES {
        for pause in [0, 20, 110, 150, 190, 400] {
            scroll_to(&o.st, at);
            let now = behind(&o, || {
                for zoom in [1.1, 1.3, 0.9, 1.0] {
                    super::zoom::apply_zoom(&o.window, zoom);
                    drain_for(Clock::Frame, Duration::from_millis(pause));
                }
            });
            assert_eq!(now, at, "{pause} ms apart");
        }
    }
}

/// Going to the first heading, by the outline, by a link to it, by Back and by a match in
/// it, shows the empty space above it: it is part of the heading's band.
#[gtktest::test]
fn going_to_the_first_line_shows_the_space_above_it() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["preview", "split"] {
        let o = open("goto", mode);
        let routes: [(&str, &dyn Fn()); 4] = [
            ("outline", &|| {
                super::panescroll::preview_to_heading(&o.st, 0);
            }),
            ("link", &|| {
                assert!(super::panescroll::preview_to_fragment(&o.st, "guide"));
            }),
            ("Back", &|| {
                assert!(super::panescroll::preview_to_line(&o.st, 0));
            }),
            ("match", &|| {
                let view = o.st.split.preview_scroller().and_then(|sw| sw.child());
                let view = view.and_downcast::<crate::codeview::CodePreviewView>();
                super::panescroll::preview_to_offset(&o.st, &view.expect("a view"), 3);
            }),
        ];
        for (what, go) in routes {
            for from in [page(&o.st).upper() / 2.0, 7.0, 16.0, 40.0] {
                let from = from.round();
                scroll_to(&o.st, from);
                go();
                settle_panes(&o.st);
                assert_eq!(page(&o.st).value(), 0.0, "{mode}: {what} from {from}");
            }
        }
        // And over a page that is still being laid out, which another route takes.
        for (what, go) in routes {
            scroll_to(&o.st, 400.0);
            crate::app::re_render_all_windows(&o.app);
            go();
            settle_panes(&o.st);
            assert_eq!(page(&o.st).value(), 0.0, "{mode}: {what}, just rendered");
        }
        // Any other heading still goes to the edge.
        super::panescroll::preview_to_heading(&o.st, 5);
        settle_panes(&o.st);
        let sw = o.st.split.preview_scroller().expect("a preview");
        let view = sw.child().and_downcast::<gtk::TextView>().expect("a view");
        let edge = view.visible_rect().y();
        let (line, y) = view.line_at_y(edge);
        let mut end = line;
        end.forward_to_line_end();
        let text = view.buffer().slice(&line, &end, false);
        assert!(
            text == "Part 5" && y == edge,
            "{mode}: {text:?} at {y}, edge {edge}"
        );
        o.window.close();
    }
}

/// A theme with space above its first heading puts that row further down the page than the
/// margin alone, and going there still shows all of it.
#[gtktest::test]
fn going_to_a_first_heading_with_space_above_it_shows_all_of_that_space() {
    let _teardown = crate::window::testkit::Teardown::new();
    let mut themes = crate::theme::themes();
    themes.merge_over_for_test("[themes.spaced]\nheading_space_above_h1 = 40\n");
    let _theme = crate::theme::activate_for_test(themes.resolve("spaced"));
    let o = open("spaced", "preview");
    let view = o.st.split.preview_scroller().and_then(|sw| sw.child());
    let view = view.and_downcast::<gtk::TextView>().expect("a view");
    let row = view.iter_location(&view.buffer().start_iter()).y();
    assert!(row >= 40, "precondition: the theme's space is there, {row}");
    for from in [page(&o.st).upper() / 2.0, 0.0, 40.0] {
        scroll_to(&o.st, from.round());
        super::panescroll::preview_to_heading(&o.st, 0);
        settle_panes(&o.st);
        assert_eq!(page(&o.st).value(), 0.0, "from {from}");
    }
    o.window.close();
}

/// TDD 7.5: a tab left between a sync being queued for it and the next frame is not left
/// marked as having one queued, which would keep its panes from following each other for
/// good. Mutation: clearing the mark on the tab in front at the frame leaves it set.
#[gtktest::test]
fn a_tab_left_before_its_queued_sync_runs_can_queue_another() {
    let _teardown = crate::window::testkit::Teardown::new();
    let o = open("syncqueue", "split");
    crate::window::scrollsync::queue_scroll_sync(&o.window);
    assert!(o.st.scroll.tick.borrow().is_some(), "precondition: queued");
    show(&o.other);
    until(Clock::Frame, "the queued sync to be over", || {
        o.st.scroll.tick.borrow().is_none()
    });
}

//! TDD 3.2e: a scroll by the reader around a live reload. Once the page is back at their
//! place a scroll is theirs and nothing undoes it; before that it starts from wherever the
//! refilled page happens to stand, and must not end the restore that brings them back.
//!
//! The notches are given to every scroll controller of the pane, GTK's own among them, so
//! the pane scrolls as it does for a wheel.

use super::testkit::settle_panes;
use super::*;
use crate::testpump::{until, Clock};
use std::time::Duration;

/// Enough text that GTK measures for many turns of the loop after the place is back, in
/// paragraphs of many rows: over those the editor too stands short of the place at first.
/// No headings: GtkSourceView makes one taller when it has highlighted it, which is not at
/// the same time before a reload and after it, so the text would not stand at one height.
///
/// And no more than that: every wait here is as long as the measuring. A case that needs GTK
/// still at it when its input comes asserts that it is.
const SECTIONS: usize = 160;

fn document() -> String {
    let words = "Some words that wrap. ".repeat(100);
    (1..=SECTIONS).fold("A guide\n\n".to_string(), |doc, n| {
        doc + &format!("Section {n}\n\n{words}\n\n")
    })
}

fn pane(st: &TabState, mode: &str) -> gtk::ScrolledWindow {
    if mode == "preview" {
        st.split.preview_scroller().expect("a preview")
    } else {
        st.split.editor_scroller()
    }
}

fn view(st: &TabState, mode: &str) -> gtk::TextView {
    pane(st, mode).child().and_downcast().expect("a text view")
}

fn value(st: &TabState, mode: &str) -> f64 {
    pane(st, mode).vadjustment().value()
}

/// One notch of the wheel over the pane, which reaches the widgets that have a size. The
/// innermost of them is its target.
fn notch(st: &TabState, mode: &str) {
    let over = std::iter::successors(Some(view(st, mode).upcast::<gtk::Widget>()), |w| w.parent());
    for (n, widget) in over.filter(|w| w.height() > 0).enumerate() {
        notch_on(&widget, n == 0);
    }
}

fn notch_on(widget: &gtk::Widget, target: bool) {
    for c in widget.observe_controllers().iter::<glib::Object>() {
        let wheel = c.ok().and_downcast::<gtk::EventControllerScroll>();
        let hears = |c: &gtk::EventControllerScroll| {
            target || c.propagation_phase() != gtk::PropagationPhase::Target
        };
        if let Some(wheel) = wheel.filter(hears) {
            let _: bool = wheel.emit_by_name("scroll", &[&0.0f64, &1.0f64]);
        }
    }
}

/// The document open in `mode` and scrolled to its middle, and where that is.
fn open(id: &str, mode: &str) -> (ApplicationWindow, Rc<TabState>, f64) {
    open_tall(id, mode, 600)
}

fn open_tall(id: &str, mode: &str, height: i32) -> (ApplicationWindow, Rc<TabState>, f64) {
    let app = crate::window::testkit::test_app_suffixed(&format!("reloadscroll{id}{mode}"));
    let window = crate::window::new_window(&app, "IT-reloadscroll", &document(), None);
    window.set_default_size(900, height);
    window.present();
    until(Clock::Frame, "the window to map", || window.is_mapped());
    window.change_action_state("view-mode", &mode.to_variant());
    let st = state(&window).expect("a tab");
    settle_panes(&st);
    // The notch says that the jump is the reader's.
    notch(&st, mode);
    let adj = pane(&st, mode).vadjustment();
    crate::saferizer::scrollpos::jump(&adj, adj.upper() / 2.0);
    settle_panes(&st);
    let at = value(&st, mode);
    assert!(at > 3000.0, "precondition: {mode}: scrolled, to {at}");
    (window, st, at)
}

fn reload(window: &ApplicationWindow) {
    super::reload::apply_external_reload(window, &format!("{}A last line.\n", document()));
}

/// Reload, and turn the loop until the page stands as `stands` has it on its way back.
///
/// It may never do so: at times the page is measured and back in place within one turn, so
/// no input can come early, and another reload is made. MEASURED (macOS, GTK 4.24.1): that
/// is so for the first reload with the pointer resting on the text, and for one during
/// which the window loses the focus.
fn reload_until(
    window: &ApplicationWindow,
    st: &TabState,
    mode: &str,
    what: &str,
    stands: impl Fn(&gtk::Adjustment) -> bool,
) {
    const RELOADS: usize = 20;
    for _ in 0..RELOADS {
        reload(window);
        while crate::preview::is_place_being_measured(&view(st, mode)) {
            if stands(&pane(st, mode).vadjustment()) {
                return;
            }
            glib::MainContext::default().iteration(true);
        }
        settle_panes(st);
    }
    panic!("precondition: {mode}: in {RELOADS} reloads the page never stood {what}");
}

/// Turn the loop until the restore has put the pane back at its place.
fn until_back(st: &TabState, mode: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while crate::preview::place_still_to_come(&view(st, mode)).is_some() {
        let adj = pane(st, mode).vadjustment();
        assert!(
            std::time::Instant::now() < deadline,
            "{mode}: never back, at {} of {} for {:?}, mapped {}",
            adj.value(),
            adj.upper(),
            crate::preview::place_still_to_come(&view(st, mode)),
            view(st, mode).is_mapped()
        );
        glib::MainContext::default().iteration(true);
    }
}

#[gtktest::test]
fn a_scroll_begun_when_the_place_shows_again_moves_on_from_it() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "split", "preview"] {
        let (window, st, place) = open("after", mode);
        reload(&window);
        until_back(&st, mode);
        let back = value(&st, mode);
        assert!(
            crate::preview::is_place_being_measured(&view(&st, mode)),
            "precondition: {mode}: GTK is still measuring"
        );
        notch(&st, mode);
        let scrolled = value(&st, mode);
        assert!(scrolled > back + 10.0, "precondition: {mode}: it scrolled");
        settle_panes(&st);
        // Not against `scrolled`: the text above the place had no height yet then.
        let (now, due) = (value(&st, mode), place + scrolled - back);
        assert!(
            (now - due).abs() < 3.0,
            "{mode}: the place was {place}, due at {due}, now {now}"
        );
        window.close();
    }
}

#[gtktest::test]
fn a_scroll_under_way_when_a_reload_arrives_does_not_lose_the_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    // Not in Preview: it paints its new page at the place from the first frame.
    for mode in ["edit", "split"] {
        let (window, st, place) = open("during", mode);
        reload_until(&window, &st, mode, "short of the place", |adj| {
            adj.value() < place - 60.0
        });
        // Turning for as long as the page stands short of the place. One that lost its
        // place would not come back, hence the limit.
        let (mut early, mut low) = (0, place);
        while early < 200 && crate::preview::is_place_being_measured(&view(&st, mode)) {
            let at = value(&st, mode);
            low = low.min(at);
            // No wheel is over a view that has no size yet.
            if at < place - 60.0 && view(&st, mode).height() > 0 {
                notch(&st, mode);
                early += 1;
            }
            glib::MainContext::default().iteration(true);
        }
        assert!(
            early > 0,
            "precondition: {mode}: a notch before it was back"
        );
        settle_panes(&st);
        let step = crate::window::wheelcoalesce::wheel_step(
            pane(&st, mode).vadjustment().page_size(),
            false,
        );
        let (now, due) = (value(&st, mode), place + f64::from(early) * step);
        assert!(
            (now - due).abs() < 3.0,
            "{mode}: the place was {place}, due at {due}, now {now}, after {early} notches \
             from {low} up"
        );
        window.close();
    }
}

/// A reload of a long document keeps the app busy, and what the reader did meanwhile comes
/// all at once, before the restore's first step. It still counts, from their place.
#[gtktest::test]
fn a_scroll_that_comes_before_the_restore_has_begun_is_added_to_the_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "split"] {
        let (window, st, place) = open("burst", mode);
        reload(&window);
        for _ in 0..3 {
            notch(&st, mode);
        }
        let scrolled = value(&st, mode);
        assert!(
            scrolled > place + 10.0,
            "precondition: {mode}: from {place} to {scrolled}"
        );
        settle_panes(&st);
        // Not against `scrolled`: the text below the place may have had no height yet, and
        // the page then stopped where that began.
        let page_size = pane(&st, mode).vadjustment().page_size();
        let step = crate::window::wheelcoalesce::wheel_step(page_size, false);
        let (now, due) = (value(&st, mode), place + 3.0 * step);
        assert!(
            (now - due).abs() < 2.0,
            "{mode}: the place was {place}, due at {due}, now {now}"
        );
        window.close();
    }
}

/// A page that is not measured yet ends far too soon, and a notch there moves nothing.
#[gtktest::test]
fn a_scroll_the_unmeasured_page_has_no_room_for_is_added_to_the_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "split", "preview"] {
        let (window, st, place) = open("cut", mode);
        reload_until(&window, &st, mode, "at a false end", |adj| {
            adj.value() < place - 60.0 && adj.value() >= adj.upper() - adj.page_size() - 1.0
        });
        let adj = pane(&st, mode).vadjustment();
        let stood = adj.value();
        for _ in 0..3 {
            notch(&st, mode);
        }
        assert!(
            (adj.value() - stood).abs() < 1.0,
            "precondition: {mode}: no room to scroll"
        );
        settle_panes(&st);
        let page_size = pane(&st, mode).vadjustment().page_size();
        let step = crate::window::wheelcoalesce::wheel_step(page_size, false);
        let (now, due) = (value(&st, mode), place + 3.0 * step);
        assert!(
            (now - due).abs() < 3.0,
            "{mode}: the place was {place}, due at {due}, now {now}"
        );
        window.close();
    }
}

/// A flick on a touchpad coasts on GTK's own ticks, with no input to tell it by.
#[gtktest::test]
fn a_page_still_coasting_when_a_reload_arrives_does_not_lose_the_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "split", "preview"] {
        let (window, st, _) = open("coast", mode);
        let coast = || {
            let from = value(&st, mode);
            let wheels = || {
                let all = pane(&st, mode).observe_controllers();
                let all: Vec<_> = all.iter::<glib::Object>().flatten().collect();
                all.into_iter()
                    .filter_map(|c| c.downcast::<gtk::EventControllerScroll>().ok())
            };
            // Newer GTK lets only a scroll that was begun coast.
            for wheel in wheels() {
                wheel.emit_by_name::<()>("scroll-begin", &[]);
            }
            notch(&st, mode);
            for wheel in wheels() {
                wheel.emit_by_name::<()>("decelerate", &[&0.0f64, &20.0f64]);
            }
            until(Clock::Frame, "the page to coast", || {
                value(&st, mode) > from + 150.0
            });
            from
        };
        let from = coast();
        settle_panes(&st);
        let far = value(&st, mode) - from;
        assert!(far > 300.0, "precondition: {mode}: it coasted {far}");
        coast();
        let place = value(&st, mode);
        reload(&window);
        settle_panes(&st);
        let now = value(&st, mode);
        assert!(
            now >= place - 2.0 && now <= place + far + 2.0,
            "{mode}: coasting at {place}, now {now}; a coast goes {far}"
        );
        window.close();
    }
}

/// A program that writes several times in a row: a later reload finds the page still short
/// of the place, and must not take where it stands for where the reader had it. (Split has
/// its own test, beside the hold that keeps both its panes.)
#[gtktest::test]
fn a_second_reload_before_the_first_has_landed_keeps_the_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    for mode in ["edit", "preview"] {
        let (window, st, place) = open("twice", mode);
        let mut short = 0;
        for n in 0..20 {
            // Some reloads have the page back at once ([`reload_until`]).
            if n >= 4 && (short > 0 || mode == "preview") {
                break;
            }
            let text = format!("{}Line {n}.\n", document());
            super::reload::apply_external_reload(&window, &text);
            // Until the page stands somewhere short of it. In Preview it may never do so.
            let measured = || crate::preview::is_place_being_measured(&view(&st, mode));
            while value(&st, mode) > place - 60.0 && measured() {
                glib::MainContext::default().iteration(true);
            }
            short += usize::from(value(&st, mode) <= place - 60.0);
        }
        assert!(
            short > 0 || mode == "preview",
            "precondition: {mode}: a reload came before the last one had landed"
        );
        settle_panes(&st);
        let now = value(&st, mode);
        assert!(
            (now - place).abs() < 2.0,
            "{mode}: the place was {place}, now {now}"
        );
        window.close();
    }
}

/// A reload in Preview builds a new page, and no wheel is over that before it has a size.
#[gtktest::test]
fn a_scroll_over_a_preview_without_a_size_yet_is_added_to_the_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    for id in ["unsized", "unsizedtop"] {
        let (window, st, mut place) = open(id, "preview");
        if id == "unsizedtop" {
            notch(&st, "preview");
            crate::saferizer::scrollpos::jump(&pane(&st, "preview").vadjustment(), 0.0);
            settle_panes(&st);
            place = 0.0;
        }
        reload(&window);
        assert_eq!(
            view(&st, "preview").height(),
            0,
            "precondition: no size yet"
        );
        for _ in 0..3 {
            notch(&st, "preview");
        }
        settle_panes(&st);
        let page_size = pane(&st, "preview").vadjustment().page_size();
        let step = crate::window::wheelcoalesce::wheel_step(page_size, false);
        let (now, due) = (value(&st, "preview"), place + 3.0 * step);
        assert!(
            (now - due).abs() < 3.0,
            "{id}: the place was {place}, due at {due}, now {now}"
        );
        window.close();
    }
}

/// GTK takes the pointer to be over the holder until it looks again, and hands it the first
/// notch after the new page is there.
#[gtktest::test]
fn a_scroll_that_misses_the_new_page_still_scrolls_it() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (window, st, place) = open("missed", "preview");
    let holder = |st: &TabState| {
        let overlay = st.split.preview_overlay().expect("a preview");
        overlay.parent().expect("the holder")
    };
    reload(&window);
    until_back(&st, "preview");
    notch_on(&holder(&st), true);
    settle_panes(&st);
    let page_size = pane(&st, "preview").vadjustment().page_size();
    let step = crate::window::wheelcoalesce::wheel_step(page_size, false);
    let measuring = value(&st, "preview");
    assert!(
        (measuring - place - step).abs() < 3.0,
        "from {place} by {step}, now {measuring}"
    );
    notch_on(&holder(&st), true);
    settle_panes(&st);
    let measured = value(&st, "preview");
    assert!(
        (measured - measuring - step).abs() < 3.0,
        "measured: from {measuring} by {step}, now {measured}"
    );
    window.close();
}

/// Page Down in the pane.
fn page_down(st: &TabState, mode: &str) {
    page(st, mode, 1);
}

/// Page Down, or Page Up for -1, in the pane, which hears of the key before GTK's binding
/// acts on it.
fn page(st: &TabState, mode: &str, count: i32) {
    let key = if count < 0 {
        gdk::ffi::GDK_KEY_Page_Up
    } else {
        gdk::ffi::GDK_KEY_Page_Down
    };
    press(st, mode, key);
    let step = gtk::MovementStep::Pages;
    view(st, mode).emit_by_name::<()>("move-cursor", &[&step, &count, &false]);
}

/// A key where the app listens for keys: in the pane, and in the editor.
fn press(st: &TabState, mode: &str, key: std::ffi::c_int) {
    for c in pane(st, mode).observe_controllers().iter::<glib::Object>() {
        if let Some(keys) = c.ok().and_downcast::<gtk::EventControllerKey>() {
            let none = gdk::ModifierType::empty();
            let _: bool = keys.emit_by_name("key-pressed", &[&key.unsigned_abs(), &0u32, &none]);
        }
    }
    super::typingview::press_for_test(&view(st, mode), key);
}

/// The caret at the top of what the pane shows, as a reader has it who clicked there.
fn caret_in_view(st: &TabState, mode: &str) {
    let view = view(st, mode);
    let at = view.iter_at_location(20, view.visible_rect().y() + 100);
    view.buffer().place_cursor(&at.expect("text in view"));
    settle_panes(st);
}

/// How far down the document the caret is, in a pane that shows one.
fn caret_at(st: &TabState, mode: &str) -> Option<f64> {
    let view = view(st, mode);
    let caret = view.buffer().iter_at_mark(&view.buffer().get_insert());
    let at = f64::from(view.iter_location(&caret).y());
    view.is_cursor_visible().then_some(at)
}

/// Three pages lead out of the text that is measured before the place shows, in a window
/// this tall. The caret then went to the end of the document, and the page stopped short.
#[gtktest::test]
fn paging_in_edit_while_a_reload_is_measured_ends_where_the_keys_alone_do() {
    let _teardown = crate::window::testkit::Teardown::new();
    page_through_reloads("edit");
}

#[gtktest::test]
fn paging_in_split_while_a_reload_is_measured_ends_where_the_keys_alone_do() {
    let _teardown = crate::window::testkit::Teardown::new();
    page_through_reloads("split");
}

#[gtktest::test]
fn paging_in_preview_while_a_reload_is_measured_ends_where_the_keys_alone_do() {
    let _teardown = crate::window::testkit::Teardown::new();
    page_through_reloads("preview");
}

fn page_through_reloads(mode: &str) {
    let (window, st, _) = open_tall("page", mode, 720);
    caret_in_view(&st, mode);
    let page_by = |pages: i32| {
        for _ in 0..pages.abs() {
            page(&st, mode, pages.signum());
            settle_panes(&st);
        }
    };
    // Where the reader goes to first: nowhere, or near the start by the keys.
    for from_start in [false, true] {
        if from_start {
            let step = gtk::MovementStep::BufferEnds;
            view(&st, mode).emit_by_name::<()>("move-cursor", &[&step, &-1i32, &false]);
            settle_panes(&st);
            page_by(5);
        }
        for (when, pages) in [("coming", 1i32), ("shown", 3), ("shown", -3)] {
            let stands = || (value(&st, mode), caret_at(&st, mode));
            // GTK pages from the height the last page key left the caret at, which is
            // anywhere in its row, and forgets it when the caret is put somewhere, as a
            // reload does. Both ways start without one, so they end on the same line.
            let buffer = view(&st, mode).buffer();
            let caret = buffer.iter_at_mark(&buffer.get_insert()).offset();
            // Not `place_cursor`, which does nothing for a caret that is there already.
            let put_caret = || {
                let at = buffer.iter_at_offset(caret);
                buffer.move_mark(&buffer.selection_bound(), &at);
                buffer.move_mark(&buffer.get_insert(), &at);
            };
            // The keys alone, with nothing animated: only where they lead counts here.
            put_caret();
            let start = value(&st, mode);
            page_by(pages);
            let due = stands();
            put_caret();
            crate::saferizer::scrollpos::jump(&pane(&st, mode).vadjustment(), start);
            settle_panes(&st);
            let place = stands();
            let motion = crate::testmotion::AnimatedScrolls::pin();
            reload(&window);
            if when == "shown" {
                until_back(&st, mode);
            }
            for _ in 0..pages.abs() {
                assert!(
                    crate::preview::is_place_being_measured(&view(&st, mode)),
                    "precondition: {mode}: GTK is still measuring"
                );
                page(&st, mode, pages.signum());
                glib::MainContext::default().iteration(true);
            }
            settle_panes(&st);
            drop(motion);
            let now = stands();
            assert!(
                (now.0 - due.0).abs() < 4.0 && now.1 == due.1,
                "{mode}, {when}, {pages} pages from {place:?}: due at {due:?}, now {now:?}"
            );
        }
    }
    window.close();
}

/// A letter goes in at the caret, which is on the page: neither moves.
#[gtktest::test]
fn typing_while_a_reload_is_measured_keeps_the_place() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    for mode in ["edit", "split"] {
        let (window, st, place) = open_tall("letter", mode, 720);
        caret_in_view(&st, mode);
        let caret = caret_at(&st, mode);
        reload(&window);
        until_back(&st, mode);
        for _ in 0..3 {
            press(&st, mode, gdk::ffi::GDK_KEY_z);
            st.editor_buf.insert_at_cursor("z");
            view(&st, mode).scroll_mark_onscreen(&st.editor_buf.get_insert());
            glib::MainContext::default().iteration(true);
        }
        settle_panes(&st);
        let now = value(&st, mode);
        assert!(
            (now - place).abs() < 2.0 && caret_at(&st, mode) == caret,
            "{mode}: the place was {place}, now {now}; the caret was at {caret:?}, now {:?}",
            caret_at(&st, mode)
        );
    }
}

/// After an edit nothing restores the preview: it follows the editor, until the reader
/// scrolls it, and GTK has measured little of it by then.
#[gtktest::test]
fn a_scroll_of_the_preview_after_an_edit_goes_on_from_what_it_shows() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let (_window, st, _) = open("edited", "split");
    // The first edit lines the preview up with the editor.
    let edit = || {
        let mut end = st.editor_buf.end_iter();
        st.editor_buf.insert(&mut end, "A word.\n");
        until(Clock::Frame, "the preview to follow the edit", || {
            st.split_rendered_generation.get() == Some(st.text_generation.get())
        });
    };
    edit();
    settle_panes(&st);
    for (by, shown) in [
        ("wheel", false),
        ("wheel", true),
        ("key", false),
        ("key", true),
    ] {
        let place = value(&st, "preview");
        edit();
        if shown {
            until(Clock::Frame, "the first frame", || {
                !st.scroll.awaits_measuring.get()
            });
        }
        let adj = pane(&st, "preview").vadjustment();
        let far = if by == "wheel" {
            notch(&st, "preview");
            crate::window::wheelcoalesce::wheel_step(adj.page_size(), false)
        } else {
            page_down(&st, "preview");
            adj.page_increment()
        };
        assert!(
            crate::preview::is_place_being_measured(&view(&st, "preview")),
            "precondition: {by}: GTK is still measuring"
        );
        settle_panes(&st);
        let now = value(&st, "preview");
        assert!(
            (now - place - far).abs() < 4.0,
            "{by}, shown {shown}: from {place} due {far} further, now {now}"
        );
        // Back in step with the editor for the next round.
        edit();
        settle_panes(&st);
    }
}

/// GTK leaves the range of a page alone that is resized while a scroll is animated, so it
/// ended too low afterwards. A horizontal scrollbar does that to a document just opened.
#[gtktest::test]
fn a_page_resized_while_it_scrolls_ends_where_its_text_does() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let (window, st, _) = open("resized", "preview");
    let sw = pane(&st, "preview");
    let tall = view(&st, "preview").height();
    for policy in [gtk::PolicyType::Always, gtk::PolicyType::Never] {
        let (before, from) = (view(&st, "preview").height(), value(&st, "preview"));
        page_down(&st, "preview");
        until(Clock::Frame, "the scroll to begin", || {
            value(&st, "preview") > from
        });
        sw.set_hscrollbar_policy(policy);
        until(Clock::Frame, "the page to be resized", || {
            view(&st, "preview").height() != before
        });
        settle_panes(&st);
        let (page, height) = (sw.vadjustment().page_size(), view(&st, "preview").height());
        assert_eq!(
            page,
            f64::from(height),
            "{policy:?}: the range is for {page}"
        );
    }
    assert_eq!(view(&st, "preview").height(), tall, "precondition: no bar");
    window.close();
}

/// A turn of the wheel that the measured text has too little room for, over a page that GTK
/// measures more of in answer to that very turn: all of it counts, not only what fitted.
#[gtktest::test]
fn a_wheel_that_outruns_the_measuring_counts_in_full() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (open_in, mode) in [
        ("edit", "edit"),
        ("split", "preview"),
        ("preview", "preview"),
    ] {
        let (window, st, _) = open("outruns", open_in);
        notch(&st, mode);
        settle_panes(&st);
        let place = value(&st, mode);
        reload(&window);
        until_back(&st, mode);
        const TURNS: i32 = 30;
        for _ in 0..TURNS {
            notch(&st, mode);
        }
        settle_panes(&st);
        let page_size = pane(&st, mode).vadjustment().page_size();
        let step = crate::window::wheelcoalesce::wheel_step(page_size, false);
        let (now, due) = (value(&st, mode), place + f64::from(TURNS) * step);
        assert!(
            (now - due).abs() < 4.0,
            "{mode} of {open_in}: the place was {place}, due at {due}, now {now}"
        );
        window.close();
    }
}

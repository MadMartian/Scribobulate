//! TDD 7.5 — Side by Side stays aligned INSIDE a block taller than the pane.

use super::*;
use crate::preview::lineanchor::{put_on_top_row, viewport_anchor, LineAnchor};
use crate::testpump::{until_for, Clock};
use std::rc::Rc;

fn filler(tag: &str) -> String {
    (0..30)
        .map(|n| format!("Filler {tag} paragraph {n}.\n\n"))
        .collect()
}

fn marked(n: usize) -> String {
    format!("w{n:04} lorem ipsum dolor sit amet consectetur")
}

fn open(app_id: &str, block: &str) -> (ApplicationWindow, Rc<crate::winstate::TabState>) {
    let app = gtk::Application::new(Some(app_id), gtk::gio::ApplicationFlags::NON_UNIQUE);
    app.register(gtk::gio::Cancellable::NONE).expect("register");
    let md = format!("{}{block}\n\n{}", filler("before"), filler("after"));
    let window = crate::window::new_window(&app, "IT", &md, None);
    window.set_default_size(900, 600);
    window.present();
    crate::window::change_action_state(&window, "view-mode", &"split".to_variant());
    let st = state(&window).expect("tab state");
    until_for(
        Clock::Frame,
        std::time::Duration::from_secs(20),
        "both panes to have a range",
        || {
            st.split.preview_scroller().is_some_and(|sw| {
                let adj = sw.vadjustment();
                adj.page_size() > 0.0 && adj.upper() > adj.page_size()
            }) && st.editor.visible_rect().height() > 0
        },
    );
    crate::window::testkit::settle_panes(&st);
    (window, st)
}

fn preview_view(st: &crate::winstate::TabState) -> gtk::TextView {
    st.split
        .preview_scroller()
        .and_then(|sw| sw.child())
        .and_downcast()
        .expect("the preview's view")
}

/// The number of the first marker at or after the top of `view`.
fn top_marker(view: &gtk::TextView) -> Option<usize> {
    let buffer = view.buffer();
    let at = viewport_anchor(view).iter_in(&buffer);
    let mut from = at;
    from.backward_chars(8);
    let text = buffer.slice(&from, &buffer.end_iter(), true);
    let mut rest = text.as_str();
    while let Some(i) = rest.find('w') {
        rest = &rest[i + 1..];
        if let Some(n) = rest.get(..4).and_then(|d| d.parse().ok()) {
            return Some(n);
        }
    }
    None
}

/// Put marker `n` at the top of `view`, as the reader scrolling that pane does.
fn scroll_to_marker(
    st: &Rc<crate::winstate::TabState>,
    view: &gtk::TextView,
    driver: ScrollDriver,
    n: usize,
) {
    let buffer = view.buffer();
    let (hit, _) = buffer
        .start_iter()
        .forward_search(&format!("w{n:04}"), gtk::TextSearchFlags::empty(), None)
        .expect("the marker");
    st.scroll.driver.set(driver);
    put_on_top_row(view, LineAnchor::at(&hit));
    crate::window::testkit::settle_panes(st);
}

/// Scroll each pane to places through the block; the other must show the same ones.
/// Returns `(driver, asked, shown)` for every place further than `slack` markers out.
fn drift(
    app_id: &str,
    block: &str,
    count: usize,
    slack: usize,
) -> Vec<(&'static str, usize, usize)> {
    let _teardown = crate::window::testkit::Teardown::new();
    let (_window, st) = open(app_id, block);
    let editor: gtk::TextView = st.editor.clone().upcast();
    let preview = preview_view(&st);
    let mut off = Vec::new();
    for tenth in [2, 5, 8] {
        let n = count * tenth / 10;
        for (name, driver, from, to) in [
            ("editor", ScrollDriver::Editor, &editor, &preview),
            ("preview", ScrollDriver::Preview, &preview, &editor),
        ] {
            scroll_to_marker(&st, from, driver, n);
            // What the driving pane itself now shows at its top: a row can hold more
            // than one marker.
            let asked = top_marker(from).expect("a marker on the driver's top row");
            let shown = top_marker(to);
            let shown = shown.unwrap_or(9999);
            if shown.abs_diff(asked) > slack {
                off.push((name, asked, shown));
            }
        }
    }
    off
}

#[gtktest::test]
fn a_paragraph_of_soft_lines_stays_aligned_inside() {
    for count in [20, 100, 900] {
        let block: Vec<String> = (0..count).map(marked).collect();
        let id = format!("com.extollit.scribobulate.integrationtest.tallsoft{count}");
        assert_eq!(drift(&id, &block.join("\n"), count, 3), [], "{count} lines");
    }
}

#[gtktest::test]
fn one_very_long_line_stays_aligned_inside() {
    let block: Vec<String> = (0..900).map(marked).collect();
    let id = "com.extollit.scribobulate.integrationtest.talllong";
    assert_eq!(drift(id, &block.join(" "), 900, 3), []);
}

#[gtktest::test]
fn a_tall_code_block_stays_aligned_inside() {
    let block: Vec<String> = (0..200).map(marked).collect();
    let id = "com.extollit.scribobulate.integrationtest.tallcode";
    let block = format!("```text\n{}\n```", block.join("\n"));
    assert_eq!(drift(id, &block, 200, 3), []);
}

/// The table anchored on the line at the top of the preview.
fn top_table(preview: &gtk::TextView) -> crate::widgets::table::ScribTableWidget {
    viewport_anchor(preview)
        .iter_in(&preview.buffer())
        .child_anchor()
        .expect("the table's anchor at the top")
        .widgets()
        .into_iter()
        .find_map(|w| w.downcast().ok())
        .expect("the table")
}

/// The table's row at the top of the preview, counted as [`marked`] numbers them.
fn top_row(preview: &gtk::TextView) -> usize {
    let top = viewport_anchor(preview).iter_in(&preview.buffer());
    let table = top_table(preview);
    let into = preview.visible_rect().y() - preview.line_yrange(&top).0;
    // Row 0 is the header.
    table.row_at(into).saturating_sub(1)
}

/// A table is one character of the preview's buffer, so its rows are found by where they
/// are drawn.
#[gtktest::test]
fn a_tall_table_stays_aligned_inside() {
    let _teardown = crate::window::testkit::Teardown::new();
    let rows: String = (0..200)
        .map(|n| format!("| {} | x |\n", marked(n)))
        .collect();
    let id = "com.extollit.scribobulate.integrationtest.talltable";
    let (_window, st) = open(id, &format!("| a | b |\n|---|---|\n{rows}"));
    let editor: gtk::TextView = st.editor.clone().upcast();
    let preview = preview_view(&st);
    for n in [40, 100, 160] {
        scroll_to_marker(&st, &editor, ScrollDriver::Editor, n);
        let asked = top_marker(&editor).expect("a row on the editor's top line");
        let shown = top_row(&preview);
        assert!(
            shown.abs_diff(asked) <= 1,
            "editor at {asked}, preview at {shown}"
        );

        // Somewhere else first, so the sync has somewhere to come from.
        scroll_to_marker(&st, &editor, ScrollDriver::Editor, n - 30);
        let adj = st.split.preview_scroller().expect("preview").vadjustment();
        let table_top = {
            let top = viewport_anchor(&preview).iter_in(&preview.buffer());
            preview.line_yrange(&top).0
        };
        let table = top_table(&preview);
        let (below, _) = table.row_band(n + 1).expect("the row");
        st.scroll.driver.set(ScrollDriver::Preview);
        crate::saferizer::scrollpos::jump(
            &adj,
            crate::saferizer::viewport::ViewportTopIter::value_for_top_y(
                &preview,
                table_top + below + 1,
            ),
        );
        crate::window::testkit::settle_panes(&st);
        let shown = top_marker(&editor).expect("a row on the editor's top line");
        assert!(shown.abs_diff(n) <= 1, "preview at {n}, editor at {shown}");
    }
}

/// Sweep `from` through the whole document in small steps: the other pane only ever
/// goes forwards, across the edges of every block, and the pane swept stays where it
/// was put.
fn sweep(st: &Rc<crate::winstate::TabState>, driver: ScrollDriver) -> Vec<String> {
    let editor = st.split.editor_scroller().vadjustment();
    let preview = st.split.preview_scroller().expect("preview").vadjustment();
    let (from, to) = match driver {
        ScrollDriver::Editor => (editor, preview),
        ScrollDriver::Preview => (preview, editor),
    };
    let mut wrong = Vec::new();
    st.scroll.driver.set(driver);
    crate::saferizer::scrollpos::jump(&from, 0.0);
    crate::window::testkit::settle_panes(st);
    let mut last = to.value();
    let mut value = 0.0;
    while value < from.upper() - from.page_size() {
        value += 61.0;
        st.scroll.driver.set(driver);
        crate::saferizer::scrollpos::jump(&from, value);
        let asked = from.value();
        crate::window::testkit::settle_panes(st);
        if (from.value() - asked).abs() > 1.0 {
            wrong.push(format!("the swept pane moved {asked} -> {}", from.value()));
        }
        if to.value() < last - 1.0 {
            wrong.push(format!(
                "at {asked} the other went back {last} -> {}",
                to.value()
            ));
        }
        last = to.value();
    }
    wrong
}

#[gtktest::test]
fn crossing_a_tall_blocks_edges_goes_one_way_and_moves_only_the_other_pane() {
    let _teardown = crate::window::testkit::Teardown::new();
    let lines: Vec<String> = (0..30).map(marked).collect();
    let rows: String = (0..30)
        .map(|n| format!("| {} | x |\n", marked(n)))
        .collect();
    let block = format!(
        "## Soft\n\n{}\n\n## Long\n\n{}\n\n## Code\n\n```text\n{}\n```\n\n## Table\n\n| a | b |\n|---|---|\n{rows}",
        lines.join("\n"),
        lines.join(" "),
        lines.join("\n"),
    );
    let id = "com.extollit.scribobulate.integrationtest.tallsweep";
    let (_window, st) = open(id, &block);
    for driver in [ScrollDriver::Editor, ScrollDriver::Preview] {
        assert_eq!(
            sweep(&st, driver),
            Vec::<String>::new(),
            "{driver:?} drives"
        );
    }
}

/// Each pane's place inside a wrapped line is read from the line's display, which GTK
/// caches. A refill in the same turn must leave nothing stale in that cache: the run has
/// criticals fatal, and a freed line in it kills the process.
#[gtktest::test]
fn re_rendering_and_scrolling_in_one_turn_inside_a_tall_paragraph() {
    let _teardown = crate::window::testkit::Teardown::new();
    let lines: Vec<String> = (0..300).map(marked).collect();
    let id = "com.extollit.scribobulate.integrationtest.tallrerender";
    let (window, st) = open(id, &lines.join("\n"));
    let editor: gtk::TextView = st.editor.clone().upcast();
    let preview = preview_view(&st);
    let buffer = preview.buffer();
    for round in 0..40 {
        let n = 30 + round * 5;
        let (from, driver) = if round % 2 == 0 {
            (&editor, ScrollDriver::Editor)
        } else {
            (&preview, ScrollDriver::Preview)
        };
        scroll_to_marker(&st, from, driver, n);
        // The paragraph gets shorter, so lines and rows of the last render are gone.
        let md = format!(
            "{}{}\n\n{}",
            filler("before"),
            lines[..300 - round].join("\n"),
            filler("after")
        );
        st.scroll.driver.set(ScrollDriver::Editor);
        crate::window::scrollsync::rerender_split_preview_after_edit(&window, &md);
        // The reader takes the preview before GTK has measured the refill.
        crate::preview::hold_followed_place(&preview);
        crate::window::scrollsync::rerender_split_preview_after_edit(&window, &md);
        if round % 4 == 3 {
            crate::window::testkit::settle_panes(&st);
        }
    }
    crate::window::testkit::settle_panes(&st);
    assert_eq!(preview.buffer(), buffer, "refilled, never swapped");
}

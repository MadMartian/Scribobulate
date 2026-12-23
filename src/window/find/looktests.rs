//! What a match looks like, read off the drawn page: TDD 18.5, 18.6 and 11.24 in every
//! theme, light and dark, outside a selection and inside one.
//!
//! Pixels, because GTK decides the parts no stylesheet or attribute list shows: a text view
//! lays its selection over a tag's background, and a label lays a background over its
//! selection and draws it twice.

use super::super::testkit::{test_app, ThemeSheet};
use super::testkit::{search, until_readout};
use crate::codeview::painttest::framebuffer_of;
use crate::codeview::CodePreviewView;
use crate::palette::{contrast, difference, MATCH_FILL_FLOOR};
use crate::testpump::{until, Clock};
use crate::theme::{activate_for_test, ActiveThemeGuard, ChooserEntry, Theme, Themes};
use gtk::prelude::*;
use gtk::{gdk, pango, ApplicationWindow, Label};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// The block is a glyph that is all ink, so the ink is a colour many pixels hold rather than
/// the fringe of a letter (ScrAP-359).
const TERM: &str = "alpha█";
/// A match on every surface a theme gives its own fill. The table is last, because its
/// cells are read after the body.
const DOC: &str = "alpha█ and alpha█ then some words\n\n\
     # Heading alpha█ here\n\n\
     ## Heading alpha█ here\n\n\
     ### Heading alpha█ here\n\n\
     > Quoted alpha█ here\n\n\
     Some `code alpha█ here` in a line\n\n\
     Some ==marked alpha█ here== in a line\n\n\
     Some {==noted alpha█ here==}{>>why<<} in a line\n\n\
     ```\nfenced alpha█ here\n```\n\n\
     <details open>\n<summary>Fold alpha█ here</summary>\n\nfolded words\n\n</details>\n\n\
     | Note alpha█ here |\n| --- |\n| Cell alpha█ here |\n| [alpha█ link](https://a.invalid) |\n\n\
     closing words\n";
/// The matches in the order Find steps to them.
const PLACES: [&str; 14] = [
    "prose 1",
    "prose 2",
    "heading 1",
    "heading 2",
    "heading 3",
    "quote",
    "inline code",
    "mark",
    "annotation",
    "code block",
    "summary",
    "header cell",
    "cell",
    "link cell",
];
const PROSE: usize = 1;
const HEAD: usize = 11;
const CELL: usize = 12;
const LINK: usize = 13;

/// Text on a match under the selection's tint: WCAG's floor for large text, as
/// `preview::css` holds the prose beside it to more.
const TINTED_INK_FLOOR: f64 = 3.0;

/// A match as it is drawn, and the colour beside it. A band that runs from one colour to
/// another is judged here on one row of it; `palette::matchlook`'s tests judge the rest.
#[derive(Clone, Copy)]
struct Drawn {
    fill: gdk::RGBA,
    ink: gdk::RGBA,
    beside: gdk::RGBA,
}

struct PreferDark(gtk::Settings, bool);
impl PreferDark {
    fn set(dark: bool) -> Self {
        let settings = gtk::Settings::default().expect("a display");
        let was = settings.is_gtk_application_prefer_dark_theme();
        settings.set_gtk_application_prefer_dark_theme(dark);
        Self(settings, was)
    }
}
impl Drop for PreferDark {
    fn drop(&mut self) {
        self.0.set_gtk_application_prefer_dark_theme(self.1);
    }
}

/// A theme in force as the app puts it there, through its own sheet: another test in this
/// process may have left that sheet stating a theme, and System's says nothing over it.
struct InForce(Option<ActiveThemeGuard>);
impl InForce {
    fn new(theme: Theme) -> Self {
        let active = activate_for_test(theme);
        crate::app::reload_theme_css();
        Self(Some(active))
    }
}
impl Drop for InForce {
    fn drop(&mut self) {
        self.0 = None;
        crate::app::reload_theme_css();
    }
}

/// The colour most of `rect`'s pixels hold, `except` one.
fn commonest(
    frame: &[u8],
    width: usize,
    rect: gdk::Rectangle,
    except: Option<gdk::RGBA>,
) -> gdk::RGBA {
    let mut seen: HashMap<[u8; 3], usize> = HashMap::new();
    for y in rect.y()..rect.y() + rect.height() {
        for x in rect.x()..rect.x() + rect.width() {
            let at = (y as usize * width + x as usize) * 4;
            *seen
                .entry([frame[at + 2], frame[at + 1], frame[at]])
                .or_default() += 1;
        }
    }
    let mut seen: Vec<_> = seen.into_iter().collect();
    // The colour itself settles a tie, so a gradient answers the same on every run.
    seen.sort_unstable_by_key(|(rgb, count)| (std::cmp::Reverse(*count), *rgb));
    seen.into_iter()
        .map(|(rgb, _)| {
            let [r, g, b] = rgb.map(|c| f32::from(c) / 255.0);
            gdk::RGBA::new(r, g, b, 1.0)
        })
        .find(|c| except.is_none_or(|not| !same(*c, not)))
        .expect("an area on the page")
}

/// Wait for a frame drawn after this call: a test reads the last frame, and one from before
/// the step it just took is not evidence.
fn next_frame(view: &CodePreviewView) {
    let clock = view.frame_clock().expect("mapped");
    let painted = Rc::new(Cell::new(false));
    let seen = painted.clone();
    let hook = clock.connect_after_paint(move |_| seen.set(true));
    view.queue_draw();
    until(Clock::Frame, "the next frame", || painted.get());
    clock.disconnect(hook);
}

/// Where characters `[from, to)` of the body are drawn, on `view`.
fn body_rect(view: &CodePreviewView, from: i32, to: i32) -> gdk::Rectangle {
    let buf = view.buffer();
    let area = view.iter_location(&buf.iter_at_offset(from));
    let area = area.union(&view.iter_location(&buf.iter_at_offset(to - 1)));
    let (x, y) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, area.x(), area.y());
    gdk::Rectangle::new(x, y, area.width(), area.height())
}

/// Where bytes `[from, to)` of a cell are drawn, on `view`.
fn cell_rect(view: &CodePreviewView, cell: &Label, from: usize, to: usize) -> gdk::Rectangle {
    let layout = cell.layout();
    let at = |byte: usize| layout.index_to_pos(i32::try_from(byte).expect("short"));
    let px = |units: i32| f64::from(units) / f64::from(pango::SCALE);
    let (dx, dy) = cell.layout_offsets();
    let (left, right) = (at(from), at(to));
    let (x, y) = cell
        .translate_coordinates(
            view,
            px(left.x()) + f64::from(dx),
            px(left.y()) + f64::from(dy),
        )
        .expect("the cell is in the view");
    gdk::Rectangle::new(
        x.ceil() as i32,
        y.ceil() as i32,
        px(right.x() - left.x()).floor() as i32,
        px(left.height()).floor() as i32,
    )
}

/// The letters, the block and the space of one match, as they lie on `view` when called.
type Parts<'a> = Box<dyn Fn() -> [gdk::Rectangle; 3] + 'a>;

/// How often [`drawn`] scrolls to one match before it gives up.
const SCROLL_TRIES: usize = 60;

/// Whether all of `area` is on the part of the page `view` shows.
fn shown(view: &CodePreviewView, area: &gdk::Rectangle) -> bool {
    area.y() >= 0 && area.y() + area.height() <= view.height()
}

/// Every match in [`PLACES`] as it is drawn now. The page is taller than a small screen
/// lets the window be, so a match out of view is scrolled to and read off a new frame.
fn drawn(view: &CodePreviewView) -> Vec<Drawn> {
    next_frame(view);
    let width = usize::try_from(view.width()).expect("mapped");
    let taken = || {
        let (w, h) = (view.width(), view.height());
        let frame = framebuffer_of(view, f64::from(w), f64::from(h));
        assert_eq!(
            frame.len(),
            width * h as usize * 4,
            "the whole view is drawn"
        );
        frame
    };
    let buf = view.buffer();
    let text = buf.slice(&buf.start_iter(), &buf.end_iter(), true);
    let mut places: Vec<Parts> = Vec::new();
    for (byte, _) in text.match_indices(TERM) {
        let at = i32::try_from(text[..byte].chars().count()).expect("short");
        places.push(Box::new(move || {
            [(0, 5), (5, 6), (6, 7)].map(|(from, to)| body_rect(view, at + from, at + to))
        }));
    }
    for (_, cell) in crate::preview::cell_search_targets(view) {
        let text = cell.text();
        let Some(at) = text.find(TERM) else { continue };
        let (block, end) = (at + TERM.len() - '█'.len_utf8(), at + TERM.len());
        places.push(Box::new(move || {
            [(at, block), (block, end), (end, end + 1)]
                .map(|(from, to)| cell_rect(view, &cell, from, to))
        }));
    }
    assert_eq!(places.len(), PLACES.len(), "every match is on the page");

    let mut frame = taken();
    let mut out = Vec::new();
    for (place, (parts, name)) in places.iter().zip(PLACES).enumerate() {
        let mut areas = parts();
        // More than once, because Find's own scroll to the current match may still be on
        // its way. The picture comes before the places: taking it can turn the main loop.
        for _ in 0..SCROLL_TRIES {
            if areas.iter().all(|area| shown(view, area)) {
                break;
            }
            let adj = view.vadjustment().expect("a scrolled preview");
            // A cell out of view is nowhere in particular, but the table ends the page.
            let to = if place < HEAD {
                adj.value() + f64::from(areas[0].y() - view.height() / 2)
            } else {
                adj.upper()
            };
            crate::saferizer::scrollpos::jump(&adj, to);
            next_frame(view);
            frame = taken();
            areas = parts();
        }
        assert!(
            areas.iter().all(|area| shown(view, area)),
            "{name} is scrolled into view: {areas:?} in {}",
            view.height()
        );
        // The letters show the fill, the block after them the ink, the space after that the
        // page.
        let [letters, block, space] = areas;
        let at = |rect, except| commonest(&frame, width, rect, except);
        let ink = at(block, None);
        out.push(Drawn {
            // A bold heading's letters cover more of their rectangle than they leave.
            fill: at(letters, Some(ink)),
            ink,
            beside: at(space, None),
        });
    }
    out
}

fn cell(view: &CodePreviewView, place: usize) -> Label {
    crate::preview::cell_search_targets(view)[place - HEAD]
        .1
        .clone()
}

/// Every match as it is drawn with all of `cell` selected.
///
/// Selecting right after another selection was let go sometimes loses this one a turn
/// later, so the frame that counts is one it was still held in.
fn drawn_selected(view: &CodePreviewView, cell: &Label) -> Vec<Drawn> {
    for _ in 0..20 {
        cell.grab_focus();
        cell.select_region(0, -1);
        let looks = drawn(view);
        if cell.selection_bounds().is_some() {
            return looks;
        }
    }
    panic!("the cell never kept its selection");
}

/// The page in one theme with the find bar open on [`TERM`], and match `n` (from 1) current.
fn page(name: &str, n: usize) -> (ApplicationWindow, CodePreviewView) {
    let app = test_app(&format!(
        "com.extollit.scribobulate.integrationtest.look{name}{n}"
    ));
    let win = crate::window::new_window(&app, "IT-look", DOC, None);
    crate::window::change_action_state(&win, "view-mode", &"preview".to_variant());
    win.set_default_size(900, 1000);
    win.present();
    search(&win, TERM);
    until_readout(&win, &format!("{} matches", PLACES.len()), "the count");
    for at in 1..=n {
        crate::window::actions::simple_action(&win, "find-next")
            .expect("registered")
            .activate(None);
        until_readout(&win, &format!("{at} of {}", PLACES.len()), "the step");
    }
    let view = crate::window::zoom::get_preview_view(&win).expect("a preview");
    until(Clock::Frame, "the page to be laid out", || {
        view.width() > 400
    });
    (win, view)
}

/// Run `check` for each theme the app comes with, System's on a light and a dark desktop.
fn in_every_theme(mut check: impl FnMut(&str, &Theme)) {
    // Not `themes()`, which reads whatever copy is installed on this machine.
    let themes = Themes::builtin();
    for dark in [false, true] {
        let _desktop = PreferDark::set(dark);
        for ChooserEntry { id, .. } in themes.chooser_list() {
            let theme = themes.resolve(&id);
            if dark && theme.background.is_some() {
                continue;
            }
            let _app = ThemeSheet::of_the_app();
            let _theme = InForce::new(themes.resolve(&id));
            check(&format!("{id}{}", if dark { "-dark" } else { "" }), &theme);
        }
    }
}

fn hex(c: gdk::RGBA) -> String {
    crate::palette::to_hex_opaque(c)
}

fn same(a: gdk::RGBA, b: gdk::RGBA) -> bool {
    // The text view's own second drawing of selected text is 1% ink, so not exact.
    difference(a, b) <= 4.0 / 255.0
}

/// Every complaint in every theme at once, so one run shows the whole table.
fn verdict(faults: Vec<String>) {
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// TDD 18.5, 11.24: every match stands out from what is beside it and its text is readable,
/// on every surface in [`PLACES`], with and without a selection.
#[gtktest::test]
fn every_match_is_seen_and_read_in_every_theme() {
    let _teardown = crate::window::testkit::Teardown::new();
    let mut faults = Vec::new();
    in_every_theme(|theme, _| {
        // The first is current, so each kind of place shows an ordinary match.
        let (win, view) = page(&theme.replace('-', ""), 1);
        let buf = view.buffer();
        for selected in [false, true] {
            if selected {
                buf.select_range(&buf.start_iter(), &buf.end_iter());
            }
            let ink_floor = if selected {
                TINTED_INK_FLOOR
            } else {
                crate::palette::WCAG_AA_TEXT
            };
            for (place, d) in PLACES.iter().zip(drawn(&view)) {
                let (ink, fill) = (contrast(d.ink, d.fill), difference(d.fill, d.beside));
                let line = format!(
                    "{theme:12} selected={selected:5} {place:12} fill {} ink {} beside {}  ink {ink:5.2}  fill {:3.0}",
                    hex(d.fill), hex(d.ink), hex(d.beside), fill * 255.0
                );
                println!("{line}");
                if ink < ink_floor || fill < MATCH_FILL_FLOOR {
                    faults.push(line);
                }
            }
        }
        crate::window::testkit::teardown([win], view);
    });
    verdict(faults);
}

/// TDD 18.6: a match in a cell is drawn in the colours one in prose is, ordinary and
/// current, with no selection, under a selection of the page, and under one of the cell's.
#[gtktest::test]
fn a_match_in_a_cell_is_drawn_as_one_in_prose_is_inside_a_selection_too() {
    let _teardown = crate::window::testkit::Teardown::new();
    let mut faults = Vec::new();
    in_every_theme(|theme, stated| {
        let mut looks = Vec::new();
        for current in [PROSE + 1, HEAD + 1, CELL + 1, LINK + 1] {
            let (win, view) = page(&theme.replace('-', ""), current);
            let buf = view.buffer();
            let plain = drawn(&view);
            buf.select_range(&buf.start_iter(), &buf.end_iter());
            let page_selected = drawn(&view);
            buf.select_range(&buf.start_iter(), &buf.start_iter());
            let mut own_selected = page_selected.clone();
            for place in [HEAD, CELL, LINK] {
                own_selected[place] = drawn_selected(&view, &cell(&view, place))[place];
            }
            looks.push((current - 1, plain, page_selected, own_selected));
            crate::window::testkit::teardown([win], view);
        }
        let find = |state: usize, place: usize, is_current: bool| {
            let (_, a, b, c) = looks
                .iter()
                .find(|(at, ..)| (*at == place) == is_current)
                .expect("each is current once");
            [a, b, c][state][place]
        };
        for (state, name) in ["no selection", "page selected", "cell selected"]
            .iter()
            .enumerate()
        {
            for current in [false, true] {
                let prose = find(state, PROSE, current);
                for place in [HEAD, CELL, LINK] {
                    // A see-through fill shows the header's own band, as it should.
                    if place == HEAD && stated.find_hl_all_color.rgba().alpha() < 1.0 {
                        continue;
                    }
                    let cell = find(state, place, current);
                    let line = format!(
                        "{theme:12} {name:13} current={current:5} {:11} cell {}/{} prose {}/{}",
                        PLACES[place],
                        hex(cell.fill),
                        hex(cell.ink),
                        hex(prose.fill),
                        hex(prose.ink)
                    );
                    println!("{line}");
                    if !same(cell.fill, prose.fill) || !same(cell.ink, prose.ink) {
                        faults.push(line);
                    }
                }
            }
        }
    });
    verdict(faults);
}

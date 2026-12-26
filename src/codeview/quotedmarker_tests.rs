//! Where a quoted list's markers and a listed quote's bars are drawn, read off the painted
//! frame (TDD 2.4a, 2.11c).
//!
//! What is drawn has its column computed and the text is placed by its tags, so only a
//! frame can say that the two agree.

use super::painttest::{framebuffer_of, until_painted};
use super::CodePreviewView;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;

const WINDOW: (i32, i32) = (500, 700);

/// The bar's green.
fn is_bar((r, g, b): (u8, u8, u8)) -> bool {
    r < 64 && g > 192 && b < 64
}

/// The markers' magenta, or its blend with the white page at a glyph's edge.
fn is_marker((r, g, b): (u8, u8, u8)) -> bool {
    r > 192 && g < 160 && b > 192
}

/// Rounding and a glyph's soft edge, well under the 18 px one quote level steps in by.
const SLACK: i32 = 3;

/// A painted view, pixel for pixel: at any size but the view's own the paint is scaled.
struct Frame {
    data: Vec<u8>,
    width: usize,
    height: usize,
}

impl Frame {
    /// The red, green and blue at column `x` of row `y`.
    fn at(&self, x: usize, y: usize) -> (u8, u8, u8) {
        let i = (y * self.width + x) * 4;
        (self.data[i + 2], self.data[i + 1], self.data[i])
    }
}

/// The first and the last column of `rows` holding a pixel that `is` picks.
fn columns(
    frame: &Frame,
    rows: std::ops::Range<usize>,
    is: impl Fn((u8, u8, u8)) -> bool,
) -> Option<(i32, i32)> {
    let held: Vec<i32> = rows
        .flat_map(|y| (0..frame.width).map(move |x| (x, y)))
        .filter(|&(x, y)| is(frame.at(x, y)))
        .map(|(x, _)| x as i32)
        .collect();
    Some((*held.iter().min()?, *held.iter().max()?))
}

/// `md` painted at `zoom`, and what `read` makes of the view and its frame.
fn painted<R>(md: &str, zoom: f64, read: impl FnOnce(&CodePreviewView, &Frame) -> R) -> R {
    painted_as(md, zoom, |_| (), read)
}

/// The sections' controls in `view`.
fn arrows(view: &CodePreviewView) -> impl Iterator<Item = gtk::Widget> {
    std::iter::successors(view.first_child(), |child| child.next_sibling())
        .filter(|child| child.has_css_class(crate::widgets::disclosure::CSS_CLASS))
}

/// As [`painted`], with `prepare` run on the view before it is first laid out.
fn painted_as<R>(
    md: &str,
    zoom: f64,
    prepare: impl FnOnce(&CodePreviewView),
    read: impl FnOnce(&CodePreviewView, &Frame) -> R,
) -> R {
    let pane = crate::preview::render(
        None,
        md,
        None,
        zoom,
        false,
        &crate::fold::FoldState::default(),
    );
    let view = pane
        .downcast_ref::<gtk::Overlay>()
        .and_then(gtk::Overlay::child)
        .and_downcast::<gtk::ScrolledWindow>()
        .and_then(|scroller| scroller.child())
        .and_downcast::<CodePreviewView>()
        .expect("the pane is an overlay on a scroller on the preview");
    prepare(&view);
    let window = gtk::Window::new();
    window.set_default_size(WINDOW.0, WINDOW.1);
    window.set_child(Some(&pane));
    window.present();
    until_painted(&view);
    // The first paint comes before the view has placed what is anchored in its text.
    crate::testpump::until(
        crate::testpump::Clock::Frame,
        "the arrows are placed",
        || {
            arrows(&view).all(|arrow| {
                arrow
                    .first_child()
                    .is_some_and(|picture| picture.width() > 0)
            })
        },
    );
    let (w, h) = (view.width(), view.height());
    let frame = Frame {
        data: framebuffer_of(&view, f64::from(w), f64::from(h)),
        width: w as usize,
        height: h as usize,
    };
    let read = read(&view, &frame);
    window.destroy();
    read
}

/// Every marker of `md`, painted: how far its ink ends left of its item's text, and how far
/// it begins right of the nearest quote bar, where there is one.
fn gaps(md: &str) -> Vec<(i32, Option<i32>)> {
    painted(md, 1.0, |view, frame| {
        let markers = view.imp().list_markers.borrow();
        let gap_of = |marker: &crate::renderer::ListMarker| {
            let iter = view.buffer().iter_at_offset(marker.first_line);
            let text = view.iter_location(&iter);
            let (x, y) =
                view.buffer_to_window_coords(gtk::TextWindowType::Widget, text.x(), text.y());
            let rows = y as usize..(y + text.height()) as usize;
            let (left, right) =
                columns(frame, rows.clone(), is_marker).expect("the item's marker is painted");
            let bar = columns(frame, rows, is_bar).map(|(_, bar)| left - bar);
            (x - right, bar)
        };
        markers.iter().map(gap_of).collect()
    })
}

/// A plain white page with a green quote bar and magenta markers.
fn page(extra: impl FnOnce(&mut crate::theme::Theme)) -> crate::theme::ActiveThemeGuard {
    let mut themes = crate::theme::themes();
    themes.merge_over_for_test(
        "[themes.quoted]\nbackground = \"#ffffff\"\nforeground = \"#000000\"\n\
         blockquote_bar_color = \"#00ff00\"\nblockquote_bar_width = 8\n\
         list_marker_color = \"#ff00ff\"\nheading_band_color = \"#00ffff\"\n\
         disclosure_band_color = \"#00ffff\"\n",
    );
    let mut theme = themes.resolve("quoted");
    extra(&mut theme);
    crate::theme::activate_for_test(theme)
}

/// `md` inside `depth` quotes.
fn quoted(md: &str, depth: usize) -> String {
    md.lines()
        .map(|line| format!("{}{line}\n", "> ".repeat(depth)))
        .collect()
}

#[gtktest::test]
fn a_quoted_items_marker_stands_beside_its_text_at_every_depth() {
    let check = |list: &str| {
        let plain = gaps(list);
        let mut wrong = String::new();
        for depth in 1..=3 {
            for (i, (got, plain)) in gaps(&quoted(list, depth)).iter().zip(&plain).enumerate() {
                let beside_text = (got.0 - plain.0).abs() <= SLACK;
                let clear_of_bar = got.1.is_some_and(|gap| gap > 0);
                if !beside_text || !clear_of_bar {
                    wrong += &format!("item {i} in {depth} quotes: {got:?}, unquoted {plain:?}\n");
                }
            }
        }
        wrong
    };
    let list = "- bullet\n  - nested\n\n1. one\n\ntext\n\n100. hundred\n\ntext\n\n- [ ] open\n- [x] done\n";
    let mut wrong = {
        let _theme = page(|_| {});
        check(list)
    };
    {
        // A plate for the bullet, a picture rather than a drawn shape.
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("plate.png");
        super::painttest::write_half_clear_tile(&path, 0xff_00_ff_ff);
        let _theme = page(|theme| {
            theme.sprites.list_bullet[0] = Some(crate::sprite::SpriteRef::File(path.clone()));
        });
        crate::sprite::clear_cache();
        wrong += &check("- plate\n");
        crate::sprite::clear_cache();
    }
    {
        // Lists and quotes in turn: the number still stands beside its own text, and the
        // bullet of the item around the quote is left of the quote's bar.
        let _theme = page(|_| {});
        let alone = gaps("1. a\n")[0].0;
        for md in ["- > 1. a\n", "> - > 1. a\n", "> > - > 1. a\n"] {
            let got = gaps(md);
            let beside = got.iter().all(|gap| (gap.0 - alone).abs() <= SLACK);
            if !beside || !got.iter().all(|gap| gap.1.is_some_and(|gap| gap < 0)) {
                wrong += &format!("{md:?}: {got:?}, alone {alone}\n");
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The cyan of a heading's band and of a section's.
fn is_band((r, g, b): (u8, u8, u8)) -> bool {
    r < 64 && g > 192 && b > 192
}
/// The panel's blue and the code card's red.
fn is_panel((r, g, b): (u8, u8, u8)) -> bool {
    r < 64 && g < 64 && b > 192
}
fn is_card((r, g, b): (u8, u8, u8)) -> bool {
    r > 192 && g < 64 && b < 64
}

/// Each quote bar of `md`'s innermost quote stands at the column its text is set in from,
/// on every row of that quote, and the panel, a band and a code card's left edge agree with it.
///
/// A shape states, for each bar from the left, how many lists stand around its quote.
#[gtktest::test]
fn a_listed_quotes_bar_stands_beside_its_text() {
    let long = "word ".repeat(60);
    let shapes: Vec<(String, &[i32])> = vec![
        ("> q\n".into(), &[0]),
        ("- > q\n".into(), &[1]),
        ("- a\n\n  > q\n".into(), &[1]),
        ("1. a\n   - b\n\n     > q\n".into(), &[2]),
        ("- > > q\n".into(), &[1, 1]),
        ("> - > q\n".into(), &[0, 1]),
        ("- > - > q\n".into(), &[1, 2]),
        ("- > 1. q\n".into(), &[1]),
        // What a quote may hold.
        (format!("- a\n\n  > {long}\n"), &[1]),
        ("- a\n\n  > q\n  >\n  > ## h\n  >\n  > r\n".into(), &[1]),
        ("- a\n\n  > ```\n  > q\n  > ```\n".into(), &[1]),
        ("> - > ```\n>   > q\n>   > ```\n".into(), &[0, 1]),
        ("- a\n\n  > | h |\n  > |---|\n  > | q |\n".into(), &[1]),
        ("- a\n\n  > ![x](missing.png)\n".into(), &[1]),
        (
            "- a\n\n  > <details>\n  > <summary>S</summary>\n  >\n  > q\n  >\n  > </details>\n".into(),
            &[1],
        ),
        (
            "- a\n\n  > <details open>\n  > <summary>S</summary>\n  >\n  > q\n  >\n  > </details>\n"
                .into(),
            &[1],
        ),
        (
            "<details open>\n<summary>S</summary>\n\n- > q\n\n</details>\n".into(),
            &[1],
        ),
    ];
    let _theme = page(|theme| {
        theme.blockquote_bg = Some(gtk::gdk::RGBA::BLUE);
        theme.code_block_bg = Some(gtk::gdk::RGBA::RED);
    });
    let mut wrong = String::new();
    for zoom in [1.0, 1.5] {
        // The page's text margin as the frame has it: where a plain quote's bar begins.
        let margin = painted("> q\n", zoom, |_, frame| {
            columns(frame, 0..frame.height, is_bar)
                .expect("a quote draws its bar")
                .0
        });
        for (md, lists) in &shapes {
            let got = painted(md, zoom, |view, frame| {
                let theme = crate::theme::active();
                let m = &theme.metrics;
                let quotes = view.imp().blockquotes.borrow();
                let inner = quotes
                    .iter()
                    .max_by_key(|span| span.quote.depth)
                    .expect("the shape holds a quote")
                    .span;
                // Its first text, below any space that belongs above the item it begins.
                let top = view
                    .iter_location(&view.buffer().iter_at_offset(inner.start))
                    .y();
                let mut end = view.buffer().iter_at_offset(inner.end);
                if end.starts_line() {
                    end.backward_char();
                }
                let (last, height) = view.line_yrange(&end);
                let y = |y| {
                    view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y)
                        .1
                };
                let rows = y(top) as usize..y(last + height) as usize;
                let want: Vec<i32> = (0..)
                    .zip(*lists)
                    .map(|(outer, &lists)| {
                        margin
                            + crate::tags::list_indent_px(lists, zoom, m)
                            + crate::tags::quote_indent_px(outer, zoom, m)
                    })
                    .collect();
                let mut found = String::new();
                for row in rows.clone() {
                    let bar = |x: usize| is_bar(frame.at(x, row));
                    let starts: Vec<i32> = (1..frame.width)
                        .filter(|&x| bar(x) && !bar(x - 1))
                        .map(|x| x as i32)
                        .collect();
                    if starts != want {
                        found = format!("row {row} of {rows:?}: bars at {starts:?} for {want:?}");
                        break;
                    }
                }
                let band = columns(frame, rows.clone(), is_band).map(|(left, _)| left);
                let banded = md.contains("> ##") || md.contains("> <summary>");
                if band.is_some_and(|left| left < want[0]) || band.is_some() != banded {
                    found += &format!("; band from {band:?}");
                }
                // A closed section's band covers the whole panel of a quote holding nothing else.
                let panel = columns(frame, rows.clone(), is_panel).map(|(left, _)| left);
                if panel.is_some_and(|left| left < want[0]) || (panel.is_none() && !banded) {
                    found += &format!("; panel from {panel:?}");
                }
                let text = want[want.len() - 1] + crate::tags::quote_indent_px(1, zoom, m);
                if let Some((card, _)) = columns(frame, rows, is_card) {
                    if card != text {
                        found += &format!("; card from {card} for {text}");
                    }
                }
                found
            });
            if !got.is_empty() {
                wrong += &format!("{md:.40?} at {zoom}: {got}\n");
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// What an item may begin with other than a paragraph.
const LEADS: [&str; 17] = [
    "> q",
    "> > q",
    "> - q",
    "- q",
    "1. - q",
    "```\n  q\n  q\n  ```",
    "> ```\n  > q\n  > ```",
    "# q",
    "### q",
    "> ## q",
    "| q |\n  |---|\n  | r |",
    "> | q |\n  > |---|\n  > | r |",
    "![q](missing.png)",
    "> ![q](missing.png)",
    "<details>\n  <summary>q</summary>\n\n  r\n\n  </details>",
    "> <details open>\n  > <summary>q</summary>\n  >\n  > r\n  >\n  > </details>",
    "***",
];

/// An item's marker is level with the first line of the item, whatever the item begins with:
/// no empty line stands between them (TDD 2.4f).
#[gtktest::test]
fn an_items_marker_is_level_with_whatever_the_item_begins_with() {
    // A marker on a band is drawn in the band's text colour: here the markers' own.
    let _theme = page(|theme| {
        theme.heading_colors = [theme.list_marker_color; crate::theme::HEADING_LEVELS];
        theme.disclosure_fg = theme.list_marker_color;
    });
    let mut wrong = String::new();
    for zoom in [1.0, 1.5] {
        for lead in LEADS {
            let md = format!("- before\n- {lead}\n- after\n");
            let got = painted(&md, zoom, |view, frame| {
                let buffer = view.buffer();
                let y_of = |y| {
                    view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y)
                        .1
                };
                let mut found = String::new();
                for marker in view.imp().list_markers.borrow().iter() {
                    let first = buffer.iter_at_offset(marker.first_line);
                    if first.ends_line() {
                        found += &format!("; an empty line at {}", marker.first_line);
                        continue;
                    }
                    // A row's own text, clear of the space the row's tags put above it.
                    let row = view.iter_location(&first);
                    let (top, bottom) = (y_of(row.y()), y_of(row.y() + row.height()));
                    let text = view
                        .buffer_to_window_coords(gtk::TextWindowType::Widget, row.x(), row.y())
                        .0;
                    let (line, height) = view.line_yrange(&first);
                    let rows = y_of(line) as usize..y_of(line + height) as usize;
                    let ink: Vec<i32> = rows
                        .filter(|&y| {
                            columns(frame, y..y + 1, is_marker).is_some_and(|(left, _)| left < text)
                        })
                        .map(|y| y as i32)
                        .collect();
                    let ends = ink.first().zip(ink.last());
                    // Beside large type, on its baseline rather than at its top.
                    let high = lead.contains("# ")
                        && ends.is_some_and(|(from, to)| from + to < top + bottom - SLACK);
                    if high || ends.is_none_or(|(&from, &to)| from < top || to > bottom) {
                        found += &format!("; marker rows {ends:?} for text at {top}..{bottom}");
                    }
                }
                found
            });
            if !got.is_empty() {
                wrong += &format!("{lead:?} at {zoom}{got}\n");
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The space between two items is between them: two quotes that begin two items are two
/// bars and two panels, and a card that begins an item keeps its padding (TDD 2.4f, 18.62).
#[gtktest::test]
fn what_begins_an_item_leaves_the_space_above_the_item_clear() {
    let _theme = page(|theme| {
        theme.blockquote_bg = Some(gtk::gdk::RGBA::BLUE);
        theme.code_block_bg = Some(gtk::gdk::RGBA::RED);
    });
    // The rows `is` picks, as unbroken stretches of `(first, last)`.
    let stretches = |frame: &Frame, is: &dyn Fn((u8, u8, u8)) -> bool| {
        let mut found: Vec<(usize, usize)> = Vec::new();
        for y in (0..frame.height).filter(|&y| columns(frame, y..y + 1, is).is_some()) {
            match found.last_mut() {
                Some((_, last)) if *last + 1 == y => *last = y,
                _ => found.push((y, y)),
            }
        }
        found
    };
    for zoom in [1.0, 1.5] {
        let gap = crate::theme::px(crate::theme::active().metrics.list_item_gap, zoom) as usize;
        for is in [&is_bar as &dyn Fn(_) -> _, &is_panel] {
            let two = painted("- a\n- > q\n- > r\n", zoom, |_, frame| stretches(frame, is));
            assert_eq!(two.len(), 2, "two quotes at {zoom}: {two:?}");
            assert_eq!(two[1].0 - two[0].1 - 1, gap, "at {zoom}: {two:?}");
        }
        // The inner quotes are two and the outer one is one, its bar unbroken.
        let outer = painted("> - > q\n> - > r\n", zoom, |_, frame| {
            stretches(frame, &is_bar)
        });
        assert_eq!(outer.len(), 1, "one outer quote at {zoom}: {outer:?}");
        let height = |md| {
            painted(md, zoom, |_, frame| {
                let card = stretches(frame, &is_card);
                assert_eq!(card.len(), 1, "one card at {zoom}: {card:?}");
                card[0].1 - card[0].0
            })
        };
        let alone = height("a\n\n```\nq\n```\n");
        assert_eq!(height("- a\n- ```\n  q\n  ```\n"), alone, "at {zoom}");
        assert_eq!(height("- a\n- > ```\n  > q\n  > ```\n"), alone, "at {zoom}");
    }
}

/// A marker on a band is drawn in the band's text colour, and any other in its own.
#[gtktest::test]
fn a_marker_on_a_band_takes_the_bands_text_colour() {
    let section = "<details>\n  <summary>S</summary>\n\n  b\n\n  </details>";
    // The marker of `md`'s only item: whether it has the band's ink, and its own.
    let inks = |md: &str| {
        painted(md, 1.0, |view, frame| {
            let markers = view.imp().list_markers.borrow();
            let row = view.iter_location(&view.buffer().iter_at_offset(markers[0].first_line));
            let (x, y) =
                view.buffer_to_window_coords(gtk::TextWindowType::Widget, row.x(), row.y());
            let rows = y as usize..(y + row.height()) as usize;
            let left_of_text = |is: fn((u8, u8, u8)) -> bool| {
                columns(frame, rows.clone(), is).is_some_and(|(left, _)| left < x)
            };
            (left_of_text(is_card), left_of_text(is_panel))
        })
    };
    let _theme = page(|theme| {
        // Blue: a red glyph's soft edge on the cyan band can be near magenta.
        theme.list_bullet_colors = [Some(gtk::gdk::RGBA::BLUE); crate::theme::BULLET_TIERS];
        theme.list_marker_color = Some(gtk::gdk::RGBA::BLUE);
        theme.heading_colors[1] = Some(gtk::gdk::RGBA::RED);
        theme.disclosure_fg = Some(gtk::gdk::RGBA::RED);
    });
    for md in [
        "- ## h\n",
        "100. ## h\n",
        "> - ## h\n",
        &format!("- {section}\n"),
    ] {
        assert_eq!(inks(md), (true, false), "on a band: {md:?}");
    }
    // The band of a heading in a listed quote begins at the quote's bar, right of the marker.
    for md in ["- a\n", "- > ## h\n"] {
        assert_eq!(inks(md), (false, true), "beside no band: {md:?}");
    }
}

/// The first and the last of `rows` to hold ink that `is` picks within `cols`.
fn ink_rows(
    frame: &Frame,
    rows: std::ops::Range<i32>,
    cols: std::ops::Range<i32>,
    is: impl Fn((u8, u8, u8)) -> bool,
) -> Option<(i32, i32)> {
    let held: Vec<i32> = rows
        .filter(|&y| cols.clone().any(|x| is(frame.at(x as usize, y as usize))))
        .collect();
    Some((*held.first()?, *held.last()?))
}

/// What placed a section's indicator, for a failure on a machine that is not at hand.
fn placement(control: &gtk::Widget) -> String {
    let indicator = control.first_child().expect("a control has an indicator");
    let page = control.parent().expect("a control is on the page");
    let font = |of: &gtk::Widget| of.pango_context().font_description().map(|d| d.to_string());
    let metrics = indicator.pango_context().metrics(None, None);
    let row = match indicator.downcast_ref::<gtk::Label>() {
        Some(label) => label.layout(),
        None => indicator.create_pango_layout(Some("H")),
    };
    let px = |units: i32| f64::from(units) / f64::from(gtk::pango::SCALE);
    format!(
        "page font {:?}, arrow font {:?} on {:?}, metrics {:.2} above and {:.2} below the \
         baseline, row {:.2} and {:.2}, \
         control {} px, indicator {:?}",
        font(&page),
        font(&indicator),
        indicator
            .downcast_ref::<gtk::Label>()
            .map(gtk::Label::layout_offsets),
        px(metrics.ascent()),
        px(metrics.descent()),
        px(row.baseline()),
        px(row.size().1 - row.baseline()),
        control.height(),
        indicator
            .compute_bounds(control)
            .map(|b| (b.y(), b.height())),
    )
}

/// On a section's line the marker, the arrow and the caption are level (TDD 2.4f). The
/// marker against the caption is held to what it is beside plain text. The arrow is an `H`
/// where the theme states one, and so has the caption's own rows; a picture is centred.
///
/// Mutation: without `OnTextRow` every case fails, the arrow and the marker being too high;
/// without the control's height in `firstrow` the cases at 40 px do.
#[gtktest::test]
fn a_sections_marker_and_arrow_are_level_with_its_caption() {
    section_is_level(None);
}

/// The same where the font's metrics are not those of the row it draws, as wherever the
/// reader's language takes a second face. The arrow is given such a language.
///
/// Mutation: with `above_baseline` read off `PangoFontMetrics` every case fails.
#[gtktest::test]
fn an_arrow_is_level_whatever_the_fonts_metrics_say() {
    let probe = gtk::Label::new(Some("H"));
    let context = probe.pango_context();
    // How far the metrics put the middle of a row from where it is, in Pango units.
    let astray = |language: &str| {
        context.set_language(Some(&gtk::pango::Language::from_string(language)));
        let (metrics, row) = (
            context.metrics(None, None),
            probe.create_pango_layout(Some("H")),
        );
        ((metrics.ascent() - metrics.descent()) - (2 * row.baseline() - row.size().1)).abs() / 2
    };
    let languages = [
        "ja", "zh-cn", "ko", "th", "ar", "hi", "my", "km", "bo", "ur",
    ];
    let most = languages
        .into_iter()
        .max_by_key(|language| astray(language));
    let language = most.expect("there are languages");
    if astray(language) < 2 * gtk::pango::SCALE {
        println!(
            "SKIPPED [TDD 2.4f second face]: no installed face is far from the first's metrics"
        );
        return;
    }
    section_is_level(Some(language));
}

/// Hold a listed section's line level, with its arrow's text in `language`.
fn section_is_level(language: Option<&str>) {
    use crate::window::testkit::ThemeSheet;
    // Dark enough for the stems of an `H` that fall between two columns, not its bar alone.
    let is_black = |(r, g, b): (u8, u8, u8)| r < 200 && g < 200 && b < 200;
    let _app = ThemeSheet::of_the_app();
    let mut wrong = String::new();
    let mut themes = crate::theme::themes();
    themes.merge_over_for_test(
        "[themes.lettered]\nbackground = \"#ffffff\"\nforeground = \"#000000\"\n\
         disclosure_glyph = \"H\"\ndisclosure_expanded_glyph = \"H\"\n",
    );
    let letters = themes.resolve("lettered").disclosure_glyphs;
    let cases = [false, true]
        .into_iter()
        .flat_map(|lettered| [16, 40].map(|size| (lettered, size)))
        .flat_map(|case| ["-", "1."].map(|marker| (case, marker)))
        .flat_map(|case| ["", " open"].map(|open| (case, open)));
    for (((lettered, size), marker), open) in cases {
        let _theme = page(|theme| {
            theme.disclosure_band_color = None;
            theme.metrics.disclosure_marker_size = size;
            if lettered {
                theme.disclosure_glyphs = letters.clone();
            }
        });
        let _sheet = ThemeSheet::install(&crate::theme::active());
        let step = " ".repeat(marker.len() + 1);
        let md = format!(
            "{marker} H\n{marker} <details{open}>\n{step}<summary>H</summary>\n\n\
             {step}r\n\n{step}</details>\n"
        );
        let speak = |view: &CodePreviewView| {
            let language = language.map(gtk::pango::Language::from_string);
            for indicator in arrows(view).filter_map(|arrow| arrow.first_child()) {
                if let Some(language) = &language {
                    indicator.pango_context().set_language(Some(language));
                    indicator.queue_resize();
                }
            }
        };
        let mut measured = String::new();
        let rows: Vec<_> = painted_as(&md, 1.0, speak, |view, frame| {
            for control in arrows(view) {
                measured = placement(&control);
            }
            let x_of = |iter: &gtk::TextIter| {
                let at = view.iter_location(iter);
                let (left, _) =
                    view.buffer_to_window_coords(gtk::TextWindowType::Widget, at.x(), 0);
                left..left + at.width()
            };
            // Where the arrow is a picture: an icon theme is not there to draw it in every test
            // run, so its box is read and not its ink.
            let picture = |iter: &gtk::TextIter| {
                let control = iter.child_anchor()?.widgets().into_iter().next()?;
                control.first_child()
            };
            // A press on what hangs below the control is the line's, never lost on the child.
            for arrow in arrows(view) {
                let Some(b) = arrow.first_child().and_then(|p| p.compute_bounds(view)) else {
                    continue;
                };
                let (x, y) = (f64::from(b.x() + 1.0), f64::from(b.y() + b.height() - 1.0));
                let hit = view.pick(x, y, gtk::PickFlags::DEFAULT);
                assert!(hit.is_some_and(|w| w == arrow || w == *view.upcast_ref::<gtk::Widget>()));
            }
            let markers = view.imp().list_markers.borrow();
            let rows_of = |marker: &crate::renderer::ListMarker| {
                let first = view.buffer().iter_at_offset(marker.first_line);
                let mut caption = first;
                while caption.char() != 'H' {
                    assert!(caption.forward_char(), "the caption is on the page");
                }
                let (y, height) = view.line_yrange(&first);
                let (_, top) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y);
                let line = top..top + height;
                let start = x_of(&first);
                (
                    ink_rows(frame, line.clone(), 0..start.start, is_marker)
                        .expect("the item's marker is painted"),
                    match picture(&first).filter(|_| !lettered) {
                        Some(picture) => picture
                            .compute_bounds(view)
                            .map(|b| (b.y() as i32, (b.y() + b.height()) as i32 - 1)),
                        None => ink_rows(frame, line.clone(), start, is_black),
                    }
                    .expect("the line begins with an arrow or a letter"),
                    ink_rows(frame, line, x_of(&caption), is_black).expect("the caption is inked"),
                )
            };
            markers.iter().map(rows_of).collect()
        });
        let [(plain_marker, _, plain), (marker_rows, arrow, caption)] = rows[..] else {
            panic!("two items in {md:?}, not {}", rows.len());
        };
        // Twice the distance between two centres, so an odd pixel is not lost to a half.
        let apart = |a: (i32, i32), b: (i32, i32)| a.0 + a.1 - b.0 - b.1;
        let marker_off = apart(marker_rows, caption) - apart(plain_marker, plain);
        let arrow_off = apart(arrow, caption);
        if marker_off.abs() > 2 || arrow_off.abs() > 2 {
            wrong += &format!(
                "A letter {lettered}, {size} px, {marker:?}{open}: twice the marker's distance \
                 {marker_off}, the arrow's {arrow_off}; marker rows {marker_rows:?}, arrow \
                 {arrow:?}, caption {caption:?}; {measured}\n"
            );
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Texts whose first row stands on a baseline of its own: a script the page's first face does
/// not draw, a larger or a smaller size, and a picture.
const ROWS: [&str; 17] = [
    "H",
    "H 한국어",
    "H 日本語",
    "H हिन्दी",
    "H اردو نستعلیق",
    "H ภาษาไทย",
    "H မြန်မာ",
    "H བོད་ཡིག",
    "H ಕನ್ನಡ",
    "H 😀",
    "H `code`",
    "H **हिन्दी** *한국어*",
    "H <sup>2</sup>",
    "H <sub>2</sub>",
    "# H",
    "### H हिन्दी",
    "H ![q](missing.png)",
];

/// How far below the last row of the letter that begins the first item's text its marker is:
/// the last row of a number, and the middle of any other.
fn off_its_letter(view: &CodePreviewView, frame: &Frame, is_number: bool) -> Option<i32> {
    // Black or magenta, on the white page or a heading's cyan band: only the ink takes green
    // away, by as much as it covers. `is_marker` reads red as well, which the band has none of,
    // so on a band it can miss the thin stem of a `1` and see no more than the flag at its top.
    let is_ink = |(_, g, _): (u8, u8, u8)| g < 200;
    let first = view.imp().list_markers.borrow()[0].first_line;
    let row = view.iter_location(&view.buffer().iter_at_offset(first));
    let (x, y) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, row.x(), row.y());
    let (rows, cols) = (y..y + row.height(), x..x + row.width());
    let (top, bottom) = ink_rows(frame, rows.clone(), 0..x, is_ink)?;
    // Down to the letter's end: the next row's marks may reach up to it.
    let (from, _) = ink_rows(frame, rows.clone(), cols.clone(), is_ink)?;
    let end = (from..rows.end)
        .take_while(|&y| ink_rows(frame, y..y + 1, cols.clone(), is_ink).is_some())
        .last()?;
    Some(
        if is_number {
            bottom
        } else {
            (top + bottom) / 2
        } - end,
    )
}

/// A marker stands on the baseline of its item's first row, whatever that row is written in
/// and however many rows follow it (TDD 2.4a). Read off the `H` that begins each text.
///
/// Mutation: with the baseline taken from the page's font, the rows in a script drawn by
/// another face fail; with the whole line laid out and not its first row, those whose last
/// word alone is in one do.
#[gtktest::test]
fn a_marker_stands_on_its_first_rows_baseline_in_every_script() {
    let _theme = page(|theme| {
        theme.heading_colors = [theme.list_marker_color; crate::theme::HEADING_LEVELS];
    });
    let tails = [
        String::new(),
        " wrap".repeat(40),
        " मिश्रित".repeat(40),
        " wrap".repeat(40) + " བོད",
    ];
    let mut wrong = String::new();
    for marker in ["-", "1.", "- [ ]"] {
        let off = |text: &str| {
            painted(&format!("{marker} {text}\n"), 1.0, |view, frame| {
                off_its_letter(view, frame, marker == "1.")
            })
        };
        let plain = off("H").expect("a marker and its text are painted");
        if marker == "1." && plain.abs() > 1 {
            wrong += &format!("{marker} H: {plain} px off the baseline\n");
        }
        for (text, tail) in ROWS
            .iter()
            .flat_map(|text| tails.iter().map(move |tail| (text, tail)))
        {
            // A task's text begins a paragraph, where a heading's hashes are only text.
            if marker == "- [ ]" && text.starts_with('#') {
                continue;
            }
            let got = off(&format!("{text}{tail}"));
            if got.is_none_or(|got| (got - plain).abs() > 1) {
                wrong += &format!("{marker} {text}{tail:.10}: {got:?} and not {plain}\n");
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// The place found for a marker is found again when a view that is already painted wraps its
/// text elsewhere: narrowing puts the taller script on a later row, and widening puts it back
/// on the first.
///
/// Mutation: with a place kept whatever it was found for, this fails.
#[gtktest::test]
fn a_marker_follows_its_row_when_the_page_is_resized() {
    let _theme = page(|_| ());
    let md = format!("1. H{} བོད\n", " wrap".repeat(6));
    painted(&md, 1.0, |view, _| {
        let window = view.root().and_downcast::<gtk::Window>().expect("shown");
        let mut on_first_row = Vec::new();
        for wide in [700, 200, 700] {
            crate::window::testkit::resize_mapped_window(&window, wide, WINDOW.1);
            crate::testpump::until(crate::testpump::Clock::Frame, "the page is resized", || {
                (view.width() - wide).abs() < 60
            });
            until_painted(view);
            let (w, h) = (view.width(), view.height());
            let frame = Frame {
                data: framebuffer_of(view, f64::from(w), f64::from(h)),
                width: w as usize,
                height: h as usize,
            };
            let off = off_its_letter(view, &frame, true).expect("a number and its text");
            assert!(off.abs() <= 1, "{off} px off the baseline at {wide}");
            let (start, mut last) = view.buffer().bounds();
            last.backward_chars(3);
            // The two are in different faces, so their tops differ on one row as well.
            let (start, last) = (view.iter_location(&start), view.iter_location(&last));
            on_first_row.push(last.y() < start.y() + start.height());
        }
        assert_eq!(on_first_row, [true, false, true]);
    });
}

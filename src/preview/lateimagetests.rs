//! **A remote image is fetched while the window goes on answering** (TDD 14.13): a
//! placeholder stands in for it, and the image takes its place without moving the text
//! being read.
//!
//! The server these tests fetch from answers when it is told to, so what is asserted while
//! a fetch is outstanding holds however slow the machine is.

use crate::codeview::CodePreviewView;
use crate::testpump::{self, Clock};
use crate::window::testkit::settle_panes;
use crate::winstate::ScrollDriver;
use gtk::prelude::*;
use std::cell::Cell;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What the server says when it is told to.
enum Answer {
    Image(Vec<u8>),
    NotFound,
    /// Nothing: the connection is closed on the request.
    HangUp,
}

/// A loopback server that reports each request and holds it until told what to answer.
struct HeldServer {
    address: String,
    asked: mpsc::Receiver<String>,
    answers: mpsc::Sender<Answer>,
}

impl HeldServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let address = listener.local_addr().expect("local address").to_string();
        let (tell_asked, asked) = mpsc::channel();
        let (answers, told) = mpsc::channel::<Answer>();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let Some(path) = request_path(&mut stream) else {
                    continue;
                };
                // Either end closing means the test is over.
                if tell_asked.send(path).is_err() {
                    return;
                }
                let Ok(answer) = told.recv() else { return };
                let (status, body) = match answer {
                    Answer::Image(body) => ("200 OK", body),
                    Answer::NotFound => ("404 Not Found", Vec::new()),
                    Answer::HangUp => continue,
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        HeldServer {
            address,
            asked,
            answers,
        }
    }

    fn url(&self, name: &str) -> String {
        format!("http://{}/{name}", self.address)
    }

    /// Run the main loop until a request comes in, and say what for.
    fn next_request(&self) -> String {
        let mut path = None;
        testpump::until(Clock::Worker, "the server to be asked", || {
            path = path.take().or_else(|| self.asked.try_recv().ok());
            path.is_some()
        });
        path.expect("a request")
    }

    fn answer(&self, answer: Answer) {
        self.answers.send(answer).expect("the server is listening");
    }

    /// The requests that came in and were not looked at.
    fn unread_requests(&self) -> Vec<String> {
        self.asked.try_iter().collect()
    }
}

/// The path a request names, `None` for a connection closed without one.
fn request_path(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    head.split_whitespace().nth(1).map(str::to_owned)
}

fn png(width: i32, height: i32) -> Vec<u8> {
    let pixels =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, width, height)
            .expect("allocate pixbuf");
    pixels.fill(0x20_60_a0_ff);
    pixels.save_to_bufferv("png", &[]).expect("encode png")
}

/// A window showing `md` with "Show Unsafe Images" on.
struct Shown {
    window: gtk::ApplicationWindow,
    st: Rc<crate::winstate::TabState>,
    _app: gtk::Application,
}

impl Shown {
    fn new(name: &str, md: &str) -> Self {
        crate::imagecache::reset_for_test();
        let app = crate::window::testkit::test_app(&format!(
            "com.extollit.scribobulate.integrationtest.lateimage{name}"
        ));
        let window = crate::window::new_window(&app, "IT-LATE-IMAGE", md, None);
        window.set_default_size(700, 500);
        window.present();
        let st = crate::winstate::state(&window).expect("tab state");
        let shown = Shown {
            window,
            st,
            _app: app,
        };
        shown.set_unsafe_images(true);
        shown
    }

    fn set_unsafe_images(&self, on: bool) {
        crate::window::change_action_state(&self.window, "show-unsafe-images", &on.to_variant());
    }

    fn zoom_in(&self) {
        gtk::prelude::ActionGroupExt::activate_action(&self.window, "zoom-in", None);
    }

    fn view(&self) -> CodePreviewView {
        self.st
            .split
            .preview_scroller()
            .and_then(|sw| sw.child())
            .and_downcast()
            .expect("a preview")
    }
}

/// The images `view` shows, in document order: how each is named while it is a
/// placeholder, or its natural size.
#[derive(Debug, Clone, PartialEq)]
enum Pane {
    Placeholder(String),
    Picture(i32, i32),
}

fn images(view: &CodePreviewView) -> Vec<Pane> {
    let buffer = view.buffer();
    let mut at = buffer.start_iter();
    let mut found = Vec::new();
    loop {
        for widget in at.child_anchor().map(|a| a.widgets()).unwrap_or_default() {
            found.extend(image_in(&widget));
        }
        if !at.forward_char() {
            return found;
        }
    }
}

fn image_in(widget: &gtk::Widget) -> Option<Pane> {
    let shown = widget
        .downcast_ref::<gtk::Overlay>()
        .and_then(|overlay| overlay.child())
        .unwrap_or_else(|| widget.clone());
    if let Some(icon) = shown.downcast_ref::<gtk::Image>() {
        let name = icon.tooltip_text().unwrap_or_default();
        // The icon must not call an image broken that is still to come, nor the reverse.
        assert_eq!(
            icon.icon_name().as_deref() == Some("image-missing"),
            !name.starts_with("Loading image"),
            "the icon of {name:?}"
        );
        return Some(Pane::Placeholder(name.into()));
    }
    let paintable = shown.downcast_ref::<gtk::Picture>()?.paintable()?;
    Some(Pane::Picture(
        paintable.intrinsic_width(),
        paintable.intrinsic_height(),
    ))
}

fn until_images(view: &CodePreviewView, what: &str, expected: &[Pane]) {
    let arrived = testpump::until_or_for(Clock::Worker, Duration::from_secs(20), || {
        images(view) == expected
    });
    assert!(arrived, "{what}: {:?}, not {expected:?}", images(view));
}

/// The document is on screen, and the main loop runs, while the server has not answered.
#[gtktest::test]
fn the_window_answers_while_a_remote_image_is_fetched() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let url = server.url("slow.png");
    let began = Instant::now();
    let shown = Shown::new("answers", &format!("Before\n\n![a]({url})\n\nAfter\n"));
    println!("the page was rendered after {:?}", began.elapsed());
    let view = shown.view();
    let waiting = vec![Pane::Placeholder(format!("Loading image: {url}"))];
    assert_eq!(images(&view), waiting);

    assert_eq!(server.next_request(), "/slow.png");
    let ticks = Rc::new(Cell::new(0));
    let counted = Rc::clone(&ticks);
    gtk::glib::timeout_add_local(Duration::from_millis(5), move || {
        counted.set(counted.get() + 1);
        if counted.get() < 20 {
            gtk::glib::ControlFlow::Continue
        } else {
            gtk::glib::ControlFlow::Break
        }
    });
    testpump::until(Clock::Frame, "the main loop to run", || ticks.get() == 20);
    assert_eq!(images(&view), waiting, "nothing was answered yet");

    server.answer(Answer::Image(png(40, 30)));
    until_images(&view, "the image takes its place", &[Pane::Picture(40, 30)]);
}

/// Page Down straight after Ctrl+Home in a zoomed page, with an image far down the page
/// arriving meanwhile, still ends one page below the top.
#[gtktest::test]
fn a_page_down_after_ctrl_home_moves_a_whole_page_while_an_image_arrives() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let _motion = crate::testmotion::AnimatedScrolls::pin();
    let url = server.url("tall.png");
    let half = "A paragraph long enough to wrap in the pane.\n\n".repeat(750);
    let shown = Shown::new("paged", &format!("{half}![a]({url})\n\n{half}"));
    server.next_request();
    settle_panes(&shown.st);
    let adj = shown.view().vadjustment().expect("a scroller");
    crate::saferizer::scrollpos::jump(&adj, adj.upper() / 2.0);
    shown.zoom_in();
    let view = shown.view();
    view.emit_move_cursor(gtk::MovementStep::BufferEnds, -1, false);
    view.emit_move_cursor(gtk::MovementStep::Pages, 1, false);
    server.answer(Answer::Image(png(40, 300)));
    until_images(
        &view,
        "the image takes its place",
        &[Pane::Picture(40, 300)],
    );
    settle_panes(&shown.st);
    let (now, due) = (adj.value(), adj.page_increment());
    assert!((now - due).abs() < 2.0, "at {now}, due {due}");
}

/// Two images with one address share one request, and a later render asks for nothing.
#[gtktest::test]
fn images_with_one_address_share_one_fetch() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let url = server.url("shared.png");
    let shown = Shown::new("shared", &format!("![a]({url})\n\ntext\n\n![b]({url})\n"));
    assert_eq!(server.next_request(), "/shared.png");
    // Asked for once more while it is being fetched, by a render that replaces the first.
    shown.zoom_in();
    server.answer(Answer::Image(png(40, 30)));
    let both = [Pane::Picture(40, 30), Pane::Picture(40, 30)];
    until_images(&shown.view(), "both are shown", &both);
    shown.zoom_in();
    assert_eq!(images(&shown.view()), both, "shown at once, from the cache");
    settle_panes(&shown.st);
    assert_eq!(server.unread_requests(), Vec::<String>::new());
}

/// An image that cannot be had says so where it was awaited, and is not asked for again by
/// the next render.
#[gtktest::test]
fn an_image_that_cannot_be_had_says_so_and_is_not_asked_for_again() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let url = server.url("gone.png");
    let shown = Shown::new("gone", &format!("![a]({url})\n"));
    server.next_request();
    server.answer(Answer::NotFound);
    let gone = [Pane::Placeholder(format!("Could not load image: {url}"))];
    until_images(&shown.view(), "the failure is shown", &gone);
    shown.zoom_in();
    assert_eq!(images(&shown.view()), gone, "remembered, not awaited again");
    settle_panes(&shown.st);
    assert_eq!(server.unread_requests(), Vec::<String>::new());
}

/// A `<picture>` waits for its best image, and for the next one when that is not to be had.
#[gtktest::test]
fn a_picture_element_goes_on_to_its_next_source_when_one_is_not_to_be_had() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let (best, next) = (server.url("best.png"), server.url("next.png"));
    let shown = Shown::new(
        "picture",
        &format!("<picture><source srcset=\"{best}\"><img src=\"{next}\"></picture>\n"),
    );
    assert_eq!(server.next_request(), "/best.png");
    server.answer(Answer::NotFound);
    assert_eq!(server.next_request(), "/next.png");
    let waiting = [Pane::Placeholder(format!("Loading image: {next}"))];
    assert_eq!(images(&shown.view()), waiting);
    server.answer(Answer::Image(png(24, 12)));
    until_images(&shown.view(), "the next is shown", &[Pane::Picture(24, 12)]);
}

/// An image arriving after "Show Unsafe Images" was turned off is not shown, and one whose
/// turn had not come is not asked for.
#[gtktest::test]
fn nothing_is_put_in_or_asked_for_once_unsafe_images_are_off() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let (first, second) = (server.url("first.png"), server.url("second.png"));
    let shown = Shown::new("off", &format!("![a]({first})\n\n![b]({second})\n"));
    assert_eq!(server.next_request(), "/first.png");
    shown.set_unsafe_images(false);
    let blocked = images(&shown.view());
    assert!(
        blocked.iter().all(
            |image| matches!(image, Pane::Placeholder(name) if name.starts_with("Blocked image"))
        ),
        "{blocked:?}"
    );
    server.answer(Answer::Image(png(40, 30)));
    testpump::until(Clock::Worker, "the fetch to end", || {
        !crate::imagecache::is_awaited(&first)
    });
    settle_panes(&shown.st);
    assert_eq!(images(&shown.view()), blocked);
    assert_eq!(server.unread_requests(), Vec::<String>::new());
    // What came for nobody was dropped, so the image has to be asked for again.
    shown.set_unsafe_images(true);
    assert_eq!(server.next_request(), "/first.png");
}

/// The images of a server that hangs up are asked for after another server's.
#[gtktest::test]
fn a_server_that_does_not_answer_lets_the_others_go_first() {
    let (dead, good) = (HeldServer::start(), HeldServer::start());
    let _teardown = crate::window::testkit::Teardown::new();
    let shown = Shown::new(
        "silent",
        &format!(
            "![a]({})\n\n![b]({})\n\n![c]({})\n",
            dead.url("1.png"),
            dead.url("2.png"),
            good.url("3.png")
        ),
    );
    assert_eq!(dead.next_request(), "/1.png");
    dead.answer(Answer::HangUp);
    assert_eq!(good.next_request(), "/3.png");
    assert_eq!(dead.unread_requests(), Vec::<String>::new());
    good.answer(Answer::Image(png(40, 30)));
    assert_eq!(dead.next_request(), "/2.png");
    dead.answer(Answer::NotFound);
    let gone = |name| Pane::Placeholder(format!("Could not load image: {}", dead.url(name)));
    until_images(
        &shown.view(),
        "each is settled",
        &[gone("1.png"), gone("2.png"), Pane::Picture(40, 30)],
    );
}

/// An image put in leaves the page as it was: the same text, and the reader's selection.
#[gtktest::test]
fn an_arriving_image_leaves_the_page_and_the_selection_alone() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let url = server.url("beside.png");
    let shown = Shown::new("selection", &format!("before ![a]({url}) after\n\nmore\n"));
    server.next_request();
    settle_panes(&shown.st);
    let buffer = shown.view().buffer();
    let state = || {
        let selected = buffer
            .selection_bounds()
            .map(|(a, b)| (a.offset(), b.offset()));
        let all = buffer.slice(&buffer.start_iter(), &buffer.end_iter(), true);
        (selected, all.to_string())
    };
    buffer.select_range(&buffer.iter_at_offset(2), &buffer.iter_at_offset(11));
    let before = state();
    assert_eq!(before.0, Some((2, 11)), "precondition");
    server.answer(Answer::Image(png(40, 30)));
    until_images(
        &shown.view(),
        "the image is put in",
        &[Pane::Picture(40, 30)],
    );
    assert_eq!(shown.view().buffer(), buffer, "the page was rendered again");
    assert_eq!(state(), before);
}

/// A section folded away and opened again while its image is fetched goes on waiting for the
/// one request. One closed when the image comes asks again when it is opened.
#[gtktest::test]
fn a_section_folded_during_a_fetch_shows_its_image_when_opened_again() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let url = server.url("folded.png");
    let shown = Shown::new(
        "folded",
        &format!("<details open>\n<summary>S</summary>\n\n![a]({url})\n\n</details>\n\nend\n"),
    );
    server.next_request();
    settle_panes(&shown.st);
    let toggle = |open: bool| {
        fold_control(&shown.view()).set_active(open);
        testpump::until(Clock::Idle, "the section to change", || {
            images(&shown.view()).is_empty() != open
        });
        settle_panes(&shown.st);
    };
    toggle(false);
    toggle(true);
    let waiting = [Pane::Placeholder(format!("Loading image: {url}"))];
    assert_eq!(images(&shown.view()), waiting);
    toggle(false);
    server.answer(Answer::Image(png(40, 30)));
    testpump::until(Clock::Worker, "the fetch to end", || {
        !crate::imagecache::is_awaited(&url)
    });
    assert_eq!(server.unread_requests(), Vec::<String>::new());
    // It came while the section was closed, for nobody.
    toggle(true);
    server.next_request();
    server.answer(Answer::Image(png(40, 30)));
    until_images(
        &shown.view(),
        "the image is shown",
        &[Pane::Picture(40, 30)],
    );
}

/// The control of the first section in `view`.
fn fold_control(view: &CodePreviewView) -> gtk::ToggleButton {
    let buffer = view.buffer();
    let mut at = buffer.start_iter();
    loop {
        for widget in at.child_anchor().map(|a| a.widgets()).unwrap_or_default() {
            if let Ok(toggle) = widget.downcast::<gtk::ToggleButton>() {
                return toggle;
            }
        }
        assert!(at.forward_char(), "the page has no section");
    }
}

/// A window closed while its image is being fetched is gone at once, and the image that
/// comes in afterwards goes nowhere.
#[gtktest::test]
fn a_window_closed_during_a_fetch_is_not_kept_alive() {
    let server = HeldServer::start();
    let url = server.url("late.png");
    {
        let _teardown = crate::window::testkit::Teardown::new();
        let _shown = Shown::new("closed", &format!("![a]({url})\n"));
        server.next_request();
        // The barrier closes the window here and fails if anything keeps it.
    }
    assert!(crate::imagecache::is_awaited(&url), "still being fetched");
    server.answer(Answer::Image(png(40, 30)));
    testpump::until(Clock::Worker, "the fetch to end", || {
        !crate::imagecache::is_awaited(&url)
    });
}

/// The page with an image at its head and text enough to scroll far below it.
fn long_page(url: &str) -> String {
    let mut md = format!("![a]({url})\n\n");
    for n in 0..80 {
        md.push_str(&format!(
            "Paragraph {n}. {}\n\n",
            "Some words that go on for a while and wrap. ".repeat(6)
        ));
    }
    md
}

/// How far below the top of `view`'s page the text at `mark` stands.
fn height_on_page(view: &gtk::TextView, mark: &gtk::TextMark) -> i32 {
    let (y, _) = view.line_yrange(&view.buffer().iter_at_mark(mark));
    y - view.visible_rect().y()
}

/// A mark at the text in the middle of what `view` shows.
fn mark_being_read(view: &gtk::TextView) -> gtk::TextMark {
    let page = view.visible_rect();
    let (line, _) = view.line_at_y(page.y() + page.height() / 2);
    view.buffer().create_mark(None, &line, true)
}

/// Where `view`'s text at `mark` stood in each frame that was painted.
fn watch_frames(view: &gtk::TextView, mark: &gtk::TextMark) -> Rc<std::cell::RefCell<Vec<i32>>> {
    let painted = Rc::new(std::cell::RefCell::new(Vec::new()));
    let (weak, mark, seen) = (view.downgrade(), mark.clone(), Rc::clone(&painted));
    let clock = view.frame_clock().expect("a frame clock");
    clock.connect_after_paint(move |_| {
        if let Some(view) = weak.upgrade() {
            seen.borrow_mut().push(height_on_page(&view, &mark));
        }
    });
    painted
}

/// Rows are not whole pixels tall, and GTK rounds a position after it is set.
const UNMOVED_PX: i32 = 1;

/// **TDD 14.14.** An image above the page grows without moving the text being read, in any
/// frame that is painted.
#[gtktest::test]
fn an_image_arriving_above_the_reader_does_not_move_their_text() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let url = server.url("above.png");
    let shown = Shown::new("above", &long_page(&url));
    server.next_request();
    settle_panes(&shown.st);
    let view = shown.view();
    let adjustment = view.vadjustment().expect("an adjustment");
    crate::saferizer::scrollpos::jump(&adjustment, 2011.0);
    settle_panes(&shown.st);
    let view: gtk::TextView = view.upcast();
    let mark = mark_being_read(&view);
    let (before, upper) = (height_on_page(&view, &mark), adjustment.upper());
    assert!(adjustment.value() > 1900.0, "precondition: scrolled down");
    let painted = watch_frames(&view, &mark);

    server.answer(Answer::Image(png(300, 400)));
    until_images(
        &shown.view(),
        "the image is put in",
        &[Pane::Picture(300, 400)],
    );
    testpump::until(Clock::Frame, "the page to grow", || {
        adjustment.upper() > upper + 300.0
    });
    settle_panes(&shown.st);
    let after = height_on_page(&view, &mark);
    println!("text at {before} px, then {after} px; in between {painted:?}");
    assert!((after - before).abs() <= UNMOVED_PX);
    assert!(!painted.borrow().is_empty(), "no frame was painted");
    let moved: Vec<i32> = painted
        .borrow()
        .iter()
        .copied()
        .filter(|at| (at - before).abs() > UNMOVED_PX)
        .collect();
    assert_eq!(
        moved,
        Vec::<i32>::new(),
        "painted elsewhere than at {before}"
    );
}

/// The same in Side by Side, where the panes follow each other: neither moves, though they
/// are at different places, whichever of them was scrolled last.
#[gtktest::test]
fn in_a_split_neither_pane_moves_when_an_image_arrives_and_the_editor_leads() {
    check_a_split_keeps_both_places("editorleads", ScrollDriver::Editor);
}

/// See above.
#[gtktest::test]
fn in_a_split_neither_pane_moves_when_an_image_arrives_and_the_preview_leads() {
    check_a_split_keeps_both_places("previewleads", ScrollDriver::Preview);
}

fn check_a_split_keeps_both_places(name: &str, leader: ScrollDriver) {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let url = server.url("split.png");
    let shown = Shown::new(name, &long_page(&url));
    shown.window.set_default_size(1100, 500);
    crate::window::change_action_state(&shown.window, "view-mode", &"split".to_variant());
    server.next_request();
    settle_panes(&shown.st);
    shown.st.scroll.driver.set(ScrollDriver::Preview);
    let adjustment = shown.view().vadjustment().expect("an adjustment");
    crate::saferizer::scrollpos::jump(&adjustment, 2030.0);
    settle_panes(&shown.st);
    // Moved without the preview, as after a reload that put each pane back where it was.
    let sync = &shown.st.scroll;
    sync.held.set(Some(u64::MAX));
    let editor = shown.st.editor.vadjustment().expect("an adjustment");
    let apart = editor.value() + 200.0;
    crate::saferizer::scrollpos::jump(&editor, apart);
    testpump::until(Clock::Frame, "the jump to be seen by the sync", || {
        sync.tick.borrow().is_none()
    });
    sync.ed_last.set((editor.value(), editor.upper()));
    sync.pv_last.set((adjustment.value(), adjustment.upper()));
    sync.held.set(None);
    settle_panes(&shown.st);
    assert!(
        (editor.value() - apart).abs() < 2.0,
        "precondition: the panes are at different places"
    );
    let panes: [gtk::TextView; 2] = [shown.view().upcast(), shown.st.editor.clone().upcast()];
    let marks = panes.each_ref().map(mark_being_read);
    let stand = || [0, 1].map(|pane: usize| height_on_page(&panes[pane], &marks[pane]));
    let (before, upper) = (stand(), adjustment.upper());

    shown.st.scroll.driver.set(leader);
    server.answer(Answer::Image(png(300, 400)));
    until_images(
        &shown.view(),
        "the image is put in",
        &[Pane::Picture(300, 400)],
    );
    testpump::until(Clock::Frame, "the page to grow", || {
        adjustment.upper() > upper + 300.0
    });
    settle_panes(&shown.st);
    let after = stand();
    println!("preview and editor text at {before:?}, then {after:?}");
    for (before, after) in before.iter().zip(after) {
        assert!((after - before).abs() <= UNMOVED_PX, "{before} to {after}");
    }
}

/// An image arriving above a reader who is scrolling waits until they stop, and does not
/// take them back.
#[gtktest::test]
fn an_image_arriving_during_a_scroll_waits_for_it_to_end() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let url = server.url("scrolled.png");
    let shown = Shown::new("scrolled", &long_page(&url));
    server.next_request();
    settle_panes(&shown.st);
    let view = shown.view();
    let adjustment = view.vadjustment().expect("an adjustment");
    crate::saferizer::scrollpos::jump(&adjustment, 1000.0);
    settle_panes(&shown.st);

    let (scrolling, steps) = (Rc::new(Cell::new(true)), Rc::new(Cell::new(0)));
    let (on, taken, moved) = (Rc::clone(&scrolling), Rc::clone(&steps), adjustment.clone());
    gtk::glib::timeout_add_local(Duration::from_millis(10), move || {
        if !on.get() {
            return gtk::glib::ControlFlow::Break;
        }
        taken.set(taken.get() + 1);
        crate::saferizer::scrollpos::jump(&moved, moved.value() + 2.0);
        gtk::glib::ControlFlow::Continue
    });
    server.answer(Answer::Image(png(300, 400)));
    testpump::until(Clock::Worker, "the fetch to end", || {
        !crate::imagecache::is_awaited(&url)
    });
    let arrived_at = steps.get();
    testpump::until(Clock::Frame, "the scroll to go on", || {
        steps.get() > arrived_at + 60
    });
    assert!(
        matches!(images(&view)[..], [Pane::Placeholder(_)]),
        "put in while the page was moving"
    );
    scrolling.set(false);
    let text: gtk::TextView = view.clone().upcast();
    let mark = mark_being_read(&text);
    let before = height_on_page(&text, &mark);
    until_images(&view, "the image is put in", &[Pane::Picture(300, 400)]);
    settle_panes(&shown.st);
    let after = height_on_page(&text, &mark);
    assert!((after - before).abs() <= UNMOVED_PX, "{before} to {after}");
}

/// An image arriving in a tab behind another is there when the reader comes back, with
/// their place kept.
#[gtktest::test]
fn an_image_arriving_in_a_background_tab_keeps_the_place_there() {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    let url = server.url("behind.png");
    let shown = Shown::new("behind", &long_page(&url));
    server.next_request();
    settle_panes(&shown.st);
    let view = shown.view();
    let adjustment = view.vadjustment().expect("an adjustment");
    crate::saferizer::scrollpos::jump(&adjustment, 2011.0);
    settle_panes(&shown.st);
    let text: gtk::TextView = view.clone().upcast();
    let mark = mark_being_read(&text);
    let before = height_on_page(&text, &mark);

    let other = crate::window::create_tab_in_window(&shown.window, "# Other\n", None, true, false)
        .expect("a second tab");
    let other = crate::winstate::tab_by_id(other).expect("the second tab");
    let tabs = shown.st.chrome().tabs.clone();
    tabs.focus_page(&other.content_box);
    settle_panes(&other);
    server.answer(Answer::Image(png(300, 400)));
    testpump::until(Clock::Worker, "the fetch to end", || {
        !crate::imagecache::is_awaited(&url)
    });
    tabs.focus_page(&shown.st.content_box);
    until_images(&view, "the image is put in", &[Pane::Picture(300, 400)]);
    settle_panes(&shown.st);
    let after = height_on_page(&text, &mark);
    assert!((after - before).abs() <= UNMOVED_PX, "{before} to {after}");
}

/// **TDD 14.15.** Two photographs that do not fit the cache together.
#[gtktest::test]
fn images_too_large_to_cache_together_are_fetched_once() {
    check_edits_fetch_nothing("pair", [png(3000, 1500), png(3000, 1501)]);
}

/// One that does not fit the cache alone, beside one that pushes it out.
#[gtktest::test]
fn an_image_too_large_for_the_cache_is_fetched_once() {
    check_edits_fetch_nothing("huge", [png(3200, 3000), png(40, 30)]);
}

/// An animation pushed out of the cache, whose page keeps its encoded bytes.
#[gtktest::test]
fn an_animation_pushed_out_of_the_cache_is_fetched_once() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/anim.webp");
    let animation = std::fs::read(path).expect("the fixture");
    check_edits_fetch_nothing("animation", [animation, png(3200, 3000)]);
}

/// Edit a document showing `files` in Side by Side: each is requested once, and no painted
/// frame has a placeholder or a page of another height. Then take them out: their memory
/// goes.
fn check_edits_fetch_nothing(name: &str, files: [Vec<u8>; 2]) {
    let server = HeldServer::start();
    let _teardown = crate::window::testkit::Teardown::new();
    crate::animation::source::reset_for_test();
    let urls = [server.url("1"), server.url("2")];
    let shown = Shown::new(
        name,
        &format!("![a]({})\n\n![b]({})\n\nend", urls[0], urls[1]),
    );
    shown.window.set_default_size(1100, 700);
    crate::window::change_action_state(&shown.window, "view-mode", &"split".to_variant());
    for file in files {
        server.next_request();
        server.answer(Answer::Image(file));
    }
    let view = shown.view();
    testpump::until(Clock::Worker, "both images", || {
        images(&view).iter().all(|i| matches!(i, Pane::Picture(..)))
    });
    settle_panes(&shown.st);
    let page = {
        let view = view.clone();
        move || {
            let height = view.vadjustment().map_or(0.0, |adj| adj.upper());
            (images(&view), height as i32)
        }
    };
    let before = page();
    assert_eq!(before.0.len(), 2);

    let painted = Rc::new(std::cell::RefCell::new(Vec::new()));
    let (seen, look) = (Rc::clone(&painted), page.clone());
    let clock = view.frame_clock().expect("a frame clock");
    let watching = clock.connect_after_paint(move |_| seen.borrow_mut().push(look()));
    let text = |view: &CodePreviewView| {
        let buffer = view.buffer();
        buffer.slice(&buffer.start_iter(), &buffer.end_iter(), true)
    };
    let editor = shown.st.editor.buffer();
    for edit in 1..=4 {
        editor.insert(&mut editor.end_iter(), "x");
        let typed = format!("end{}", "x".repeat(edit));
        testpump::until(Clock::Worker, "the edit to be rendered", || {
            text(&view).trim_end().ends_with(&typed)
        });
        settle_panes(&shown.st);
    }
    clock.disconnect(watching);
    assert!(!painted.borrow().is_empty(), "no frame was painted");
    for frame in painted.borrow().iter() {
        assert_eq!(*frame, before);
    }
    assert_eq!(server.unread_requests(), Vec::<String>::new());

    drop(page);
    editor.set_text("no images");
    testpump::until(Clock::Worker, "the images to go", || {
        images(&view).is_empty()
    });
    settle_panes(&shown.st);
    // Whatever is left is the cache's own.
    crate::imagecache::empty_the_cache();
    for url in &urls {
        assert!(
            !crate::imagecache::is_alive(url),
            "{url} is still in memory"
        );
    }
}

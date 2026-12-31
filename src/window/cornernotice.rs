//! A notice in the bottom-right corner that stays until it is answered: an icon, some
//! wrapping text and a row of buttons, placed as a prompt's are
//! ([`message_with_answers`]). `window::updatetoast` and `window::exporttoast` are
//! the two; what each says and does is its own.
//!
//! One gives way to every other notice in the corner it was told of. It watches their
//! visibility rather than being told, so no route that shows one of them can forget it,
//! and it comes back when the corner is free. One switch of tabs can hide a notice and
//! put it back up within one turn of the main loop, so the corner is free for an instant
//! that nobody sees: a notice counts as seen only if it is still up once the turn is over.
//!
//! It also counts only in the active window: a minimised or hidden window keeps its widgets
//! visible. Under KWin on X11 it stays mapped and is not reported minimised either, so only
//! `is_active` tells. A window in view that never becomes the active one does not count,
//! which at worst puts the question again at the next launch.
//!
//! It takes no keyboard focus, and gives back any it holds when it goes: a hidden widget's
//! focus otherwise lands on a toolbar button (`window::panefocus`).

use super::toast::{message_with_answers, TOAST_MARGIN_BOTTOM, TOAST_MARGIN_END};
use super::*;
use crate::icons::Icon;
use crate::widgets::wrapbox::ToolbarWrapBox;
use std::cell::Cell;

/// The most characters a line of the notice holds before it wraps.
const LINE_CHARS: i32 = 44;
/// The narrowest a longer text gets, in pixels. Beside an open sidebar in the narrowest window
/// the document has room for about one word a line, and a notice that thin can be taller
/// than the window; at this width it covers part of the sidebar instead, until answered.
const TEXT_MIN_WIDTH: i32 = 150;
/// Space between the notice's parts.
const SPACING: i32 = 10;

/// One button on a notice.
pub(super) struct Reply {
    pub(super) label: &'static str,
    /// What it acts on, where the label alone does not say: its tooltip, and what a
    /// screen reader adds to its label.
    pub(super) about: Option<String>,
    /// Whether this is the answer most readers want.
    pub(super) suggested: bool,
    /// Whether the notice goes away with it.
    pub(super) ends_the_notice: bool,
    pub(super) act: Box<dyn Fn()>,
}

/// The notice's widgets. A cloneable handle: every field is reference-counted.
#[derive(Clone)]
pub(super) struct CornerNotice {
    root: gtk::Box,
    icon: gtk::Image,
    label: Label,
    buttons: ToolbarWrapBox,
    corner: Rc<Corner>,
}

/// Whether a notice may be on screen.
struct Corner {
    root: glib::WeakRef<gtk::Box>,
    /// The notice is up, or waiting for the corner.
    up: Cell<bool>,
    /// What to do once the notice up has been on screen, in the order asked.
    seen: RefCell<Vec<Box<dyn FnOnce()>>>,
    /// What to do once the notice up is taken down.
    gone: RefCell<Vec<Box<dyn FnOnce()>>>,
    /// The notices this one gives way to. Weak: their overlay owns them.
    others: Vec<glib::WeakRef<gtk::Widget>>,
    /// The window watched for becoming the active one, while the notice is in one.
    watched: RefCell<Option<(glib::WeakRef<gtk::Window>, glib::SignalHandlerId)>>,
}

impl CornerNotice {
    /// Build it, hidden, giving way to `others`.
    pub(super) fn new(others: &[&gtk::Box]) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, SPACING);
        // The class every toast has, which is what the reading theme colours.
        root.add_css_class("conflict-toast");
        root.set_halign(gtk::Align::End);
        root.set_valign(gtk::Align::End);
        root.set_margin_end(TOAST_MARGIN_END);
        root.set_margin_bottom(TOAST_MARGIN_BOTTOM);
        // Felt only where the notice would otherwise reach the left edge.
        root.set_margin_start(SPACING);
        root.set_visible(false);

        let icon = gtk::Image::new();
        icon.set_valign(gtk::Align::Start);
        let label = Label::new(None);
        label.set_xalign(0.0);
        label.set_wrap(true);
        // A file name can be longer than a line without a space in it.
        label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        label.set_max_width_chars(LINE_CHARS);
        let message = gtk::Box::new(gtk::Orientation::Horizontal, SPACING);
        message.append(&icon);
        message.append(&label);
        let buttons = message_with_answers(&root, &message, &label, SPACING);

        let corner = Rc::new(Corner {
            root: root.downgrade(),
            up: Cell::new(false),
            seen: RefCell::default(),
            gone: RefCell::default(),
            others: others
                .iter()
                .map(|other| other.upcast_ref::<gtk::Widget>().downgrade())
                .collect(),
            watched: RefCell::default(),
        });
        // Built before it is in a window.
        let weak = Rc::downgrade(&corner);
        root.connect_root_notify(move |root| {
            if let Some(corner) = weak.upgrade() {
                corner.watch(root);
            }
        });
        for other in others {
            let corner = Rc::clone(&corner);
            other.connect_visible_notify(move |_| corner.settle());
        }
        Self {
            root,
            icon,
            label,
            buttons,
            corner,
        }
    }

    /// Look at the corner again, where what is in it changed without a notification.
    pub(super) fn settle(&self) {
        self.corner.settle();
    }

    /// For mounting into the content overlay.
    pub(super) fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Say `text` and offer `replies`, in place of whatever was up.
    pub(super) fn show(&self, icon: Icon, text: &str, replies: Vec<Reply>) {
        self.corner.give_back_focus();
        self.corner.seen.take();
        while let Some(button) = self.buttons.first_child() {
            button.unparent();
        }
        for reply in replies {
            self.buttons.append(&self.button(reply));
        }
        self.icon.set_icon_name(Some(icon.name()));
        self.say(text);
        super::chrome_fit::apply_visible_area_inset(&self.root, TOAST_MARGIN_END);
        self.corner.put_up(true);
    }

    /// Say `text` instead, leaving everything else as it is.
    pub(super) fn say(&self, text: &str) {
        self.label.set_text(text);
        // A shorter text keeps its own width.
        self.label.set_size_request(-1, -1);
        let (_, one_line, _, _) = self.label.measure(gtk::Orientation::Horizontal, -1);
        self.label
            .set_size_request(one_line.min(TEXT_MIN_WIDTH), -1);
    }

    fn button(&self, reply: Reply) -> gtk::Button {
        let button = gtk::Button::with_label(reply.label);
        // In very large text one answer can be wider than the window by itself.
        if let Some(label) = button.child().and_downcast::<Label>() {
            label.set_wrap(true);
            label.set_justify(gtk::Justification::Center);
        }
        // A click leaves the keyboard where the reader was typing.
        button.set_focus_on_click(false);
        if reply.suggested {
            button.add_css_class("suggested-action");
        }
        if let Some(about) = &reply.about {
            crate::a11y::describe(&button, Some(about));
        }
        let corner = Rc::clone(&self.corner);
        button.connect_clicked(move |_| {
            if reply.ends_the_notice {
                corner.put_up(false);
            }
            (reply.act)();
        });
        button
    }

    /// Do `act` once the notice up has been seen: it is on screen, in the active window, when
    /// a turn of the main loop is over. Never, if it is taken down or replaced before that.
    pub(super) fn when_seen(&self, act: impl FnOnce() + 'static) {
        if self.is_up() {
            self.corner.seen.borrow_mut().push(Box::new(act));
            self.corner.tell_once_settled();
        }
    }

    /// Do `act` once the notice up is taken down, by an answer or otherwise.
    pub(super) fn when_gone(&self, act: impl FnOnce() + 'static) {
        if self.is_up() {
            self.corner.gone.borrow_mut().push(Box::new(act));
        }
    }

    /// Take the notice down, if one is up or waiting.
    pub(super) fn withdraw(&self) {
        self.corner.seen.take();
        self.corner.put_up(false);
    }

    /// Whether a notice is up, or waiting for the corner.
    pub(super) fn is_up(&self) -> bool {
        self.corner.up.get()
    }

    #[cfg(all(test, feature = "gtk-integration-tests"))]
    pub(super) fn text(&self) -> String {
        self.label.text().into()
    }
}

impl Corner {
    fn put_up(self: &Rc<Self>, up: bool) {
        self.up.set(up);
        self.settle();
        if !up {
            for act in self.gone.take() {
                act();
            }
        }
    }

    /// Show the notice exactly while it has something to say and the corner is free.
    fn settle(self: &Rc<Self>) {
        let Some(root) = self.root.upgrade() else {
            return;
        };
        let taken = self
            .others
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            // Not one a frozen window keeps off the screen (`window::freeze`).
            .any(|other| other.get_visible() && other.is_child_visible());
        let shown = self.up.get() && !taken;
        if !shown {
            self.give_back_focus();
        }
        root.set_visible(shown);
        if shown {
            self.tell_once_settled();
        }
    }

    /// Look again whenever the window the notice is in becomes the active one.
    fn watch(self: &Rc<Self>, root: &gtk::Box) {
        if let Some((window, handler)) = self.watched.take() {
            if let Some(window) = window.upgrade() {
                window.disconnect(handler);
            }
        }
        let Some(window) = root.root().and_downcast::<gtk::Window>() else {
            return;
        };
        // Weak: the window keeps this handler for as long as the notice is in it.
        let corner = Rc::downgrade(self);
        let handler = window.connect_is_active_notify(move |_| {
            if let Some(corner) = corner.upgrade() {
                corner.tell_once_settled();
            }
        });
        self.watched.replace(Some((window.downgrade(), handler)));
    }

    /// Run what waits for the notice to be seen, if it is on screen before the reader when
    /// this turn of the main loop is over. Ahead of the default idle priority, which a long document
    /// still being laid out holds up.
    fn tell_once_settled(self: &Rc<Self>) {
        if self.seen.borrow().is_empty() {
            return;
        }
        let corner = Rc::clone(self);
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            let seen = |root: gtk::Box| root.get_visible() && is_before_the_reader(&root);
            if corner.root.upgrade().is_some_and(seen) {
                for act in corner.seen.take() {
                    act();
                }
            }
            glib::ControlFlow::Break
        });
    }

    /// Hand the keyboard to the document if a button here has it.
    fn give_back_focus(&self) {
        let Some(root) = self.root.upgrade() else {
            return;
        };
        let Some(window) = root.root().and_downcast::<ApplicationWindow>() else {
            return;
        };
        if super::panefocus::focus_is_within(&window, root.upcast_ref()) {
            if let Some(st) = state(&window) {
                super::panefocus::focus_shown_pane(&window, &st);
            }
        }
    }
}

/// Whether the window `root` is in is the one the reader is at.
fn is_before_the_reader(root: &gtk::Box) -> bool {
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    if let Some(said) = READER_SAID.get() {
        return said;
    }
    root.root()
        .and_downcast::<gtk::Window>()
        .is_some_and(|window| window.is_active())
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
thread_local! {
    static READER_SAID: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Says for a test whether a notice's window is before the reader, until dropped: which
/// window is active is the desktop's to decide, and on a Mac nobody sits at it may be none.
/// Saying so wakes nothing; the window's `notify::is-active` does.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) struct ReaderBefore(Option<bool>);

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl ReaderBefore {
    pub(crate) fn new(before: bool) -> Self {
        Self(READER_SAID.replace(Some(before)))
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl Drop for ReaderBefore {
    fn drop(&mut self) {
        READER_SAID.set(self.0);
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use crate::app::Notice;
    use crate::launch::NotOpened;
    use crate::testpump::{until, Clock};
    use crate::window::testkit::{new_window_sized, test_app_suffixed, Teardown, ThemeSheet};
    use updater::Origin;

    const HEIGHT: i32 = 700;
    /// The largest text, in percent, whose notices are also held to the window's height.
    const LARGE: u32 = 125;

    /// Text `percent` of its size in every notice, for as long as it lives.
    struct TextSize(gtk::CssProvider);

    impl TextSize {
        fn new(percent: u32) -> Self {
            let provider = gtk::CssProvider::new();
            let css = format!(".conflict-toast {{ font-size: {percent}%; }}");
            provider.load_from_data(&css);
            let display = gtk::gdk::Display::default().expect("a display");
            let priority = gtk::STYLE_PROVIDER_PRIORITY_USER;
            gtk::style_context_add_provider_for_display(&display, &provider, priority);
            Self(provider)
        }
    }

    impl Drop for TextSize {
        fn drop(&mut self) {
            let display = gtk::gdk::Display::default().expect("a display");
            gtk::style_context_remove_provider_for_display(&display, &self.0);
        }
    }

    /// Every icon, text and button under `root`.
    fn parts(root: &gtk::Widget, out: &mut Vec<gtk::Widget>) {
        if root.is::<gtk::Button>() || root.is::<Label>() || root.is::<gtk::Image>() {
            out.push(root.clone());
        }
        let mut child = root.first_child();
        while let Some(widget) = child {
            parts(&widget, out);
            child = widget.next_sibling();
        }
    }

    /// What was to be done once a notice was seen goes with that notice, whether it is taken
    /// down or replaced before anybody saw it. Mutations: keep it in either case.
    #[gtktest::test]
    fn what_waits_for_a_notice_to_be_seen_goes_with_it() {
        let _teardown = Teardown::new();
        let _reader = ReaderBefore::new(true);
        let other = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let notice = CornerNotice::new(&[&other]);
        let seen = Rc::new(Cell::new(0));
        // Put up behind the other, to count itself once it is seen.
        let wait = || {
            other.set_visible(true);
            notice.show(Icon::ViewRefresh, "first", Vec::new());
            let seen = Rc::clone(&seen);
            notice.when_seen(move || seen.set(seen.get() + 1));
        };
        let waiting = || Rc::strong_count(&seen) - 1;

        wait();
        crate::testpump::settle_idles();
        assert_eq!((seen.get(), waiting()), (0, 1), "nobody has seen it");
        other.set_visible(false);
        other.set_visible(true);
        crate::testpump::settle_idles();
        assert_eq!((seen.get(), waiting()), (0, 1), "free for an instant only");
        other.set_visible(false);
        crate::testpump::settle_idles();
        assert_eq!((seen.get(), waiting()), (1, 0), "the control");

        wait();
        notice.show(Icon::ViewRefresh, "second", Vec::new());
        assert_eq!(waiting(), 0, "replaced");
        other.set_visible(false);
        crate::testpump::settle_idles();
        assert_eq!(seen.get(), 1, "the second one was seen, not the first");

        wait();
        notice.withdraw();
        assert_eq!(waiting(), 0, "taken down");
        other.set_visible(false);
        crate::testpump::settle_idles();
        assert_eq!(seen.get(), 1);
    }

    /// TDD 32.5: a notice up in a window the reader is not at waits, and is looked at again
    /// when the window becomes the active one. Mutations: leave the window out of what counts
    /// as seen; do not look again.
    #[gtktest::test]
    fn a_notice_in_a_window_nobody_is_at_waits_for_the_reader() {
        let _teardown = Teardown::new();
        let _away = ReaderBefore::new(false);
        let app = test_app_suffixed("cornerunseen");
        let window = new_window_sized(&app, "IT", "text\n", WIDE, HEIGHT);
        window.present();
        let chrome = winstate::chrome(&window).expect("chrome");
        let seen = Rc::new(Cell::new(0));
        let wait = || {
            let why = "GitHub could not be reached".to_owned();
            super::super::show_update_notice(&app, &window, Notice::Failed { why }, |_| {});
            let seen = Rc::clone(&seen);
            chrome
                .update_toast
                .when_seen(move || seen.set(seen.get() + 1));
            crate::testpump::settle_idles();
        };
        let waiting = || Rc::strong_count(&seen) - 1;
        let arrives = || {
            let _here = ReaderBefore::new(true);
            window.notify("is-active");
            crate::testpump::settle_idles();
        };

        wait();
        assert!(chrome.update_toast.widget().get_visible(), "the control");
        window.notify("is-active");
        crate::testpump::settle_idles();
        assert_eq!((seen.get(), waiting()), (0, 1), "nobody is there to see it");
        arrives();
        assert_eq!((seen.get(), waiting()), (1, 0), "seen");
        arrives();
        assert_eq!(seen.get(), 1, "once");

        wait();
        chrome.update_toast.withdraw();
        arrives();
        assert_eq!((seen.get(), waiting()), (1, 0), "taken down");

        wait();
        super::super::show_update_notice(&app, &window, Notice::Question, |_| {});
        assert_eq!(waiting(), 0, "replaced");
        arrives();
        assert_eq!(seen.get(), 1);
    }

    /// Whether `notice` and everything in it is inside the window, with the text it needs
    /// room for given that room and no button over another.
    fn check(what: &str, percent: u32, notice: &gtk::Box, window: &ApplicationWindow) {
        let bounds = |widget: &gtk::Widget| {
            let bounds = widget.compute_bounds(window).expect("in the window");
            (
                bounds.x(),
                bounds.y(),
                bounds.x() + bounds.width(),
                bounds.y() + bounds.height(),
            )
        };
        let (width, height) = (window.width() as f32, window.height() as f32);
        // Text this large needs a taller window than a CI screen has room for.
        let highest = if percent > LARGE { f32::MIN } else { 0.0 };
        let mut all = vec![notice.clone().upcast()];
        parts(notice.upcast_ref(), &mut all);
        let mut buttons: Vec<(f32, f32, f32, f32)> = Vec::new();
        for part in &all {
            let (left, top, right, bottom) = bounds(part);
            assert!(
                left >= 0.0 && top >= highest && right <= width && bottom <= height,
                "{what}: {} at {left},{top} to {right},{bottom} in {width}x{height}",
                part.type_()
            );
            if let Some(label) = part.downcast_ref::<Label>() {
                let (_, text) = label.layout().pixel_size();
                assert!(text <= label.height(), "{what}: {:?} is cut", label.text());
            }
            if part.is::<gtk::Button>() {
                // Every corner of it takes a click, over the sidebar too.
                for (x, y) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
                    let inwards = |at: f32, middle: f32| f64::from(at + (middle - at) / 4.0);
                    let hit = window.pick(
                        inwards(x, (left + right) / 2.0),
                        inwards(y, (top + bottom) / 2.0),
                        gtk::PickFlags::DEFAULT,
                    );
                    assert!(
                        hit.is_some_and(|hit| hit == *part || hit.is_ancestor(part)),
                        "{what}: a click at {x},{y} misses the button"
                    );
                }
                for other in &buttons {
                    let apart =
                        right <= other.0 || left >= other.2 || bottom <= other.1 || top >= other.3;
                    assert!(apart, "{what}: one button over another");
                }
                buttons.push((left, top, right, bottom));
            }
        }
        assert!(!buttons.is_empty(), "{what}: nothing to answer with");
    }

    /// Whether the buttons of `notice` are beside its message, which is checked to be what
    /// its text (`one_line`: of one line at its widest) and the room call for, with the
    /// buttons at the card's right edge.
    fn is_beside(what: &str, notice: &gtk::Box, one_line: bool) -> bool {
        let (flow, message, answers) = parts_of(notice);
        let bounds = |widget: &gtk::Widget| widget.compute_bounds(&flow).expect("in the notice");
        let (said, row) = (bounds(&message), bounds(&answers));
        let beside = row.y() < said.y() + said.height();
        let fits = natural(&message) + SPACING + natural(&answers) <= flow.width();
        assert_eq!(
            beside,
            one_line && fits,
            "{what}: {} and {} in {}",
            natural(&message),
            natural(&answers),
            flow.width()
        );
        assert!(
            !beside || row.x() >= said.x() + said.width(),
            "{what}: the buttons are over the message"
        );
        assert!(
            (row.x() + row.width() - flow.width() as f32).abs() <= 1.0,
            "{what}: the buttons are not at the right edge"
        );
        beside
    }

    fn parts_of(notice: &gtk::Box) -> (gtk::Widget, gtk::Widget, gtk::Widget) {
        let flow = notice.first_child().expect("the message and its buttons");
        let message = flow.first_child().expect("the message");
        let answers = flow.last_child().expect("the buttons");
        (flow, message, answers)
    }

    fn natural(widget: &gtk::Widget) -> i32 {
        widget.measure(gtk::Orientation::Horizontal, -1).1
    }

    /// Wide enough for the widest one-line notice and its buttons, sidebar shut, and no wider
    /// than the CI runners' 1024 px screens allow.
    const WIDE: i32 = 1000;
    /// How far apart the widths looked at between the narrowest and [`WIDE`] are.
    const STEP: usize = 40;

    const SHORT: Option<bool> = Some(true);
    const LONG: Option<bool> = Some(false);

    /// Whether the text of the notice up stands on one line where it has all the width it
    /// asks for, as its own layout has it.
    fn on_one_line(window: &ApplicationWindow, app: &gtk::Application, put: &Put) -> bool {
        resize(window, WIDE);
        let shown = put_up(app, window, put);
        let message = parts_of(&shown).1;
        let label = message
            .last_child()
            .and_downcast::<Label>()
            .expect("a text");
        label.layout().line_count() == 1
    }

    /// Every notice there is, each with whether its text is of one line, where that does not
    /// turn on the font.
    fn every_notice() -> Vec<(Put, Option<bool>)> {
        let version = "1.4.0".parse().unwrap();
        let step = crate::app::Step::Downloading { received: 0 };
        let update = |notice| Put::Update(notice);
        vec![
            (update(Notice::Question), LONG),
            (
                update(Notice::Available {
                    version,
                    origin: Origin::Published,
                }),
                None,
            ),
            (
                update(Notice::Available {
                    version,
                    origin: Origin::FromSource,
                }),
                LONG,
            ),
            (update(Notice::Updatable { version }), SHORT),
            (update(Notice::UpdatableToClose { version }), None),
            (
                update(Notice::Updating {
                    version,
                    size: 1,
                    step,
                }),
                None,
            ),
            (
                update(Notice::Updating {
                    version,
                    size: 1,
                    step: crate::app::Step::Preparing,
                }),
                LONG,
            ),
            (update(Notice::AlreadyInstalled { version }), LONG),
            (
                update(Notice::NotUpdated {
                    version: Some(version),
                    why: "a component the new version needs could not be installed".to_owned(),
                }),
                LONG,
            ),
            (
                update(Notice::Failed {
                    why: "GitHub could not be reached".to_owned(),
                }),
                None,
            ),
            (Put::Exported("notes.html".to_owned()), SHORT),
            (Put::Exported(format!("{}.html", "long".repeat(20))), LONG),
            (Put::NotOpened("notes.html".to_owned()), None),
        ]
    }

    #[derive(Debug)]
    enum Put {
        Update(Notice),
        Exported(String),
        NotOpened(String),
    }

    /// Put one up, in place of any other, and wait for it to be laid out.
    fn put_up(app: &gtk::Application, window: &ApplicationWindow, put: &Put) -> gtk::Box {
        let chrome = winstate::chrome(window).expect("chrome");
        chrome.update_toast.withdraw();
        chrome.export_toast.withdraw();
        let shown = match put {
            Put::Update(notice) => {
                super::super::show_update_notice(app, window, notice.clone(), |_| {});
                chrome.update_toast.widget_for_test().clone()
            }
            Put::Exported(name) => {
                super::super::exporttoast::offer_exported_file(
                    &super::super::exporttoast::Started::new(Rc::clone(&chrome)),
                    std::path::Path::new(name),
                );
                chrome.export_toast.widget().clone()
            }
            Put::NotOpened(name) => {
                super::super::exporttoast::say_not_opened(
                    &chrome,
                    std::path::Path::new(name),
                    &NotOpened::NoApplication,
                );
                chrome.export_toast.widget().clone()
            }
        };
        until_laid_out(&shown);
        shown
    }

    /// Wait until `notice` is up and what changed before this call is laid out and drawn: two
    /// whole frames, as a change made while one is under way is only in the next. Never a
    /// span of time, which a slow screen outlasts.
    fn until_laid_out(notice: &gtk::Box) {
        until(Clock::Frame, "the notice to be up", || {
            notice.is_mapped() && notice.width() > 0
        });
        let clock = notice.frame_clock().expect("a mapped notice has a clock");
        for _ in 0..2 {
            let drawn = Rc::new(std::cell::Cell::new(false));
            let seen = Rc::clone(&drawn);
            let hook = clock.connect_after_paint(move |_| seen.set(true));
            notice.queue_draw();
            until(Clock::Frame, "the notice to be drawn", || drawn.get());
            clock.disconnect(hook);
        }
    }

    fn resize(window: &ApplicationWindow, width: i32) {
        crate::window::testkit::resize_until_reached(window, width, HEIGHT);
    }

    /// TDD 9.38: a notice's buttons are to the right of its text where the text is of one
    /// line and all of it fits, and under it in every other case, at every width. One case
    /// per text size and sidebar: all in one outlast the runner's time for a case on a Mac.
    fn beside_only_on_one_line(percent: u32, sidebar: bool) {
        let _teardown = Teardown::new();
        let _sheet = ThemeSheet::of_the_app();
        let app = test_app_suffixed(&format!("cornerbeside{percent}{sidebar}"));
        let window = new_window_sized(&app, "IT", "text\n", WIDE, HEIGHT);
        window.present();
        let _size = TextSize::new(percent);
        change_action_state(&window, "outline", &false.to_variant());
        let mut notices: Vec<(Put, bool, bool)> = every_notice()
            .into_iter()
            .map(|(put, known)| {
                let found = on_one_line(&window, &app, &put);
                assert_eq!(known.unwrap_or(found), found, "{percent}%: {put:?}");
                (put, found, false)
            })
            .collect();
        change_action_state(&window, "outline", &sidebar.to_variant());
        for width in (MIN_WINDOW_WIDTH..WIDE).step_by(STEP).chain([WIDE]) {
            resize(&window, width);
            for (put, one_line, was_beside) in &mut notices {
                let shown = put_up(&app, &window, put);
                let what = format!("{percent}%, sidebar {sidebar}, {width} px: {put:?}");
                *was_beside |= is_beside(&what, &shown, *one_line);
            }
        }
        // Where there is most room for it, every line known to be short has been beside.
        if (percent, sidebar) == (100, false) {
            for ((put, known), (_, _, was)) in every_notice().iter().zip(&notices) {
                assert!(
                    known.is_none_or(|one_line| *was == one_line),
                    "{put:?}: beside at some width is {was}"
                );
            }
        }
    }

    #[gtktest::test]
    fn a_notices_buttons_are_beside_its_text_only_on_one_line() {
        beside_only_on_one_line(100, false);
    }

    #[gtktest::test]
    fn a_notices_buttons_are_beside_its_text_only_on_one_line_in_larger_text() {
        beside_only_on_one_line(125, false);
    }

    #[gtktest::test]
    fn a_notices_buttons_are_beside_its_text_only_on_one_line_next_to_the_sidebar() {
        beside_only_on_one_line(100, true);
    }

    #[gtktest::test]
    fn a_notices_buttons_are_beside_its_text_only_on_one_line_in_larger_text_next_to_the_sidebar() {
        beside_only_on_one_line(125, true);
    }

    /// TDD 9.38: the change is at the very width where the one line fits, one pixel apart.
    #[gtktest::test]
    fn a_notices_buttons_move_at_the_width_where_they_fit() {
        let _teardown = Teardown::new();
        let app = test_app_suffixed("cornerboundary");
        let _sheet = ThemeSheet::of_the_app();
        let window = new_window_sized(&app, "IT", "text\n", WIDE, HEIGHT);
        window.present();
        for percent in [100, 125] {
            let _size = TextSize::new(percent);
            let mut looked_at = 0;
            for (put, _) in every_notice().iter().filter(|(_, known)| *known == SHORT) {
                // With the sidebar open where the line fits a narrower window than there is.
                let fits_at = [false, true].into_iter().find_map(|sidebar| {
                    change_action_state(&window, "outline", &sidebar.to_variant());
                    resize(&window, WIDE);
                    let shown = put_up(&app, &window, put);
                    let (flow, message, answers) = parts_of(&shown);
                    let room = shown.parent().expect("in the overlay").width();
                    // A measure takes in the card's margins, border and padding; `width`
                    // leaves out the last two.
                    let around =
                        window.width() - room + natural(shown.upcast_ref()) - natural(&flow);
                    let fits_at = natural(&message) + SPACING + natural(&answers) + around;
                    (fits_at > MIN_WINDOW_WIDTH && fits_at <= WIDE).then_some(fits_at)
                });
                // In a wide font the longer line may fit no window of [`WIDE`] or less.
                let Some(fits_at) = fits_at else { continue };
                looked_at += 1;
                for (width, beside) in [(fits_at, true), (fits_at - 1, false), (fits_at, true)] {
                    resize(&window, width);
                    let shown = put_up(&app, &window, put);
                    let what = format!("{percent}%, {width} px: {put:?}");
                    assert_eq!(is_beside(&what, &shown, true), beside, "{what}");
                }
            }
            assert!(looked_at > 0, "{percent}%: no notice has a boundary");
        }
    }

    /// TDD 9.38, 32.14: a text that changes while its notice is up is judged again, and the
    /// button is the one that was there.
    #[gtktest::test]
    fn a_notices_new_text_is_judged_again() {
        let _teardown = Teardown::new();
        let _sheet = ThemeSheet::of_the_app();
        let app = test_app_suffixed("cornertext");
        let window = new_window_sized(&app, "IT", "text\n", WIDE, HEIGHT);
        window.present();
        change_action_state(&window, "outline", &false.to_variant());
        let version = "1.4.0".parse().unwrap();
        let updating = |step| Notice::Updating {
            version,
            size: 1,
            step,
        };
        let downloading = updating(crate::app::Step::Downloading { received: 0 });
        let shown = put_up(&app, &window, &Put::Update(downloading.clone()));
        let button = parts_of(&shown).2.first_child().expect("Cancel");
        assert!(is_beside("downloading", &shown, true));
        for (notice, one_line) in [
            (updating(crate::app::Step::Preparing), false),
            (downloading, true),
        ] {
            assert!(super::super::refresh_update_notice(&app, &notice));
            until_laid_out(&shown);
            assert_eq!(is_beside(&notice.text(), &shown, one_line), one_line);
            assert_eq!(parts_of(&shown).2.first_child(), Some(button.clone()));
        }
    }

    /// TDD 9.38, 25.32, 32.4: at the window's least width, in this machine's font, in one a
    /// quarter wider (macOS's is wider than Linux's) and in that one at twice the size. Mutation:
    /// a plain `GtkBox` of buttons.
    #[gtktest::test]
    fn every_notice_is_whole_in_the_narrowest_window() {
        let _teardown = Teardown::new();
        let _sheet = ThemeSheet::of_the_app();
        let app = test_app_suffixed("cornernarrow");
        let window = new_window_sized(&app, "IT", "text\n", MIN_WINDOW_WIDTH, HEIGHT);
        window.present();
        until(Clock::Frame, "the window to be narrow", || {
            window.width() == MIN_WINDOW_WIDTH
        });
        let chrome = winstate::chrome(&window).expect("chrome");
        let version = "10.20.30".parse().unwrap();
        let updates = [
            Notice::Question,
            Notice::Available {
                version,
                origin: Origin::Published,
            },
            Notice::Available {
                version,
                origin: Origin::FromSource,
            },
            Notice::Failed {
                why: "GitHub could not be reached".to_owned(),
            },
            Notice::Updatable { version },
            Notice::UpdatableToClose { version },
            Notice::Updating {
                version,
                size: 1,
                step: crate::app::Step::Preparing,
            },
            Notice::AlreadyInstalled { version },
            Notice::NotUpdated {
                version: Some(version),
                why: "some of its files were in use".to_owned(),
            },
        ];
        let file = std::path::PathBuf::from(format!("{}.html", "long".repeat(20)));
        // With the sidebar open the notice has only the document's half of that width.
        for (percent, sidebar) in [(125, false), (250, false), (100, true), (125, true)] {
            change_action_state(&window, "outline", &sidebar.to_variant());
            let _size = TextSize::new(percent);
            let settle = |notice: &gtk::Box| {
                until_laid_out(notice);
                assert_eq!(
                    window.measure(gtk::Orientation::Horizontal, -1).0,
                    MIN_WINDOW_WIDTH,
                    "a notice sets the window's floor"
                );
            };
            for notice in &updates {
                super::super::show_update_notice(&app, &window, notice.clone(), |_| {});
                let shown = chrome.update_toast.widget_for_test();
                settle(shown);
                check(
                    &format!("{percent}%, sidebar {sidebar}: {notice:?}"),
                    percent,
                    shown,
                    &window,
                );
            }
            chrome.update_toast.withdraw();
            let shown = chrome.export_toast.widget();
            super::super::exporttoast::offer_exported_file(
                &super::super::exporttoast::Started::new(Rc::clone(&chrome)),
                &file,
            );
            settle(shown);
            check(
                &format!("{percent}%, sidebar {sidebar}: offer"),
                percent,
                shown,
                &window,
            );
            chrome.export_toast.withdraw();
            super::super::exporttoast::say_not_opened(&chrome, &file, &NotOpened::NoApplication);
            settle(shown);
            check(
                &format!("{percent}%, sidebar {sidebar}: not opened"),
                percent,
                shown,
                &window,
            );
            chrome.export_toast.withdraw();
        }
    }
}

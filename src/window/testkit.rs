//! Test scaffolding shared across `window`'s test modules.
//!
//! Exists because the same eight lines were written four times under four names
//! (`test_app` in `mod.rs`, `outline_nav.rs` and `save.rs`; `make_app` in
//! `navhistory::testkit`) plus a long tail of inline copies. Each copy registers a
//! `gtk::Application` before a window is built, and each one that drifts drifts silently:
//! a missing `register` does not fail loudly, it produces a window whose actions are
//! wired to an application that never joined the action map.
//!
//! It also holds the window-teardown barrier ([`Teardown`], [`teardown`]): every `window::`
//! GTK test ends there instead of destroying its own windows, and the barrier fails the
//! test that leaves a dialog open, or a closed window, its tabs' state or their views
//! alive. `cargo xtask
//! lint-references` check 27 refuses a `destroy()` in a window test anywhere else.

#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use super::cornernotice::ReaderBefore;
#[cfg(all(test, feature = "gtk-integration-tests"))]
use gtk::prelude::*;

/// A registered, non-unique `gtk::Application` for a test that needs to build a window.
///
/// `NON_UNIQUE` because several of these exist in one process and must not contend for a
/// bus name; `register` before returning because `ApplicationWindow::new` on an
/// unregistered application yields a window whose `app.*` actions resolve to nothing.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn test_app(id: &str) -> gtk::Application {
    let app = gtk::Application::new(Some(id), gtk::gio::ApplicationFlags::NON_UNIQUE);
    app.register(gtk::gio::Cancellable::NONE)
        .expect("register before building a window");
    app
}

/// The theme's generated sheet on the display, as `app::setup` installs it app-wide —
/// which a render alone does not, so a view in a test is otherwise styled in GTK's
/// default face, and a table's cells carry none of the theme's padding or borders.
/// Removed when dropped, even on a panic: a display provider is process-global and
/// libtest runs the suite in one process (POLICY § Unit tests).
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) struct ThemeSheet(gtk::CssProvider);

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl ThemeSheet {
    /// At the app's own rung, `APPLICATION + 1` (`app::setup::theme_provider`).
    pub(crate) fn install(theme: &crate::theme::Theme) -> Self {
        Self::add(
            &crate::preview::theme_css(theme, &crate::palette::Palette::for_theme(theme)),
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        )
    }

    /// The sheet every theme shares (`preview::css`), at the app's rung for it.
    pub(crate) fn of_the_app() -> Self {
        Self::add(
            crate::preview::css(),
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        )
    }

    fn add(css: &str, priority: u32) -> Self {
        let display = gtk::gdk::Display::default().expect("this test needs a display");
        let provider = gtk::CssProvider::new();
        provider.load_from_data(css);
        gtk::style_context_add_provider_for_display(&display, &provider, priority);
        Self(provider)
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl Drop for ThemeSheet {
    fn drop(&mut self) {
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_remove_provider_for_display(&display, &self.0);
        }
    }
}

/// A theme in force as the app puts it there, through its own sheet: another test in this
/// process may have left that sheet stating a theme, and System's says nothing over it.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) struct ThemeInForce(Option<crate::theme::ActiveThemeGuard>);

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl ThemeInForce {
    pub(crate) fn new(theme: crate::theme::Theme) -> Self {
        let active = crate::theme::activate_for_test(theme);
        crate::app::reload_theme_css();
        Self(Some(active))
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl Drop for ThemeInForce {
    fn drop(&mut self) {
        self.0 = None;
        crate::app::reload_theme_css();
    }
}

/// Let a test emit `shutdown` with windows open and have only the handlers connected before
/// this run: GTK's own tears the application down, and on Quartz keeps a window alive.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn keep_gtk_from_shutting_down(app: &gtk::Application) {
    app.connect_shutdown(|app| gtk::glib::signal::signal_stop_emission_by_name(app, "shutdown"));
}

/// As [`test_app`], applying this suite's application-id convention to `suffix`.
///
/// The convention was previously spelled out at one call site and implied at the others,
/// which is how two of them ended up with ids that shared a prefix by coincidence rather
/// than by rule.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn test_app_suffixed(suffix: &str) -> gtk::Application {
    test_app(&format!(
        "com.extollit.scribobulate.integrationtest.{suffix}"
    ))
}

/// A window built as [`super::new_window`] builds one, but opening at `width`×`height`
/// instead of the configured default. For a test that resizes the window, or needs to
/// know how wide it is.
///
/// The default is a product choice and is wider than the CI runners' 1024 px screens, so
/// a window built at it opens clamped to the whole screen width. MEASURED on macOS CI
/// (GTK 4.24.1): when the default rose past 1024, two tests that narrowed such a window
/// timed out with it still at full width, and a third that shrank one turned into a skip;
/// a `set_default_size` asked before `present` did not prevent it. INFERRED, not
/// measured: AppKit reads a frame that fills the screen as zoomed, GDK reports a zoomed
/// window maximized, and a maximized window ignores the sizes asked of it. Building at the
/// test's own size keeps the opening frame off the screen's edge on every platform.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn new_window_sized(
    app: &gtk::Application,
    title: &str,
    md: &str,
    width: i32,
    height: i32,
) -> gtk::ApplicationWindow {
    super::build_window(
        app,
        title,
        md,
        None,
        &super::WindowInit {
            width,
            height,
            ..Default::default()
        },
    )
}

/// Wait until the panes `st` shows are measured and at rest: every restore, hold, command and
/// sync over them has ended, and nothing has moved them since.
///
/// By what is still under way, not by a span of time (`sdd/PLAN.test-flakes.md`): a long
/// document takes as long as it takes, and a page already at rest costs only
/// `farscroll::after_scroll_settles`' own look at it.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn settle_panes(st: &crate::winstate::TabState) {
    use crate::testpump::{until_for, Clock};
    use std::{cell::Cell, rc::Rc, time::Duration};

    let shown = || {
        let mode = st.view_mode.get();
        let editor = mode
            .is_editor_visible()
            .then(|| st.editor.clone().upcast::<gtk::TextView>());
        let preview = st.split.preview_scroller().and_then(|sw| sw.child());
        let preview = preview
            .filter(|_| mode.is_preview_visible())
            .and_downcast::<gtk::TextView>();
        let panes: Vec<gtk::TextView> = editor.into_iter().chain(preview).collect();
        panes
    };
    let scroll = &st.scroll;
    let over = || {
        let panes = shown();
        !panes.is_empty()
            && panes.iter().all(|view| {
                crate::saferizer::viewport::has_viewport(view)
                    && !crate::preview::is_place_being_measured(view)
            })
            && scroll.held.get().is_none()
            && scroll.navigating.get().is_none()
            && scroll.following_render.get().is_none()
            && !scroll.tops_queued.get()
            && scroll.tick.borrow().is_none()
            && scroll.stay_check.borrow().is_none()
            && scroll.caret_check.borrow().is_none()
    };
    // A failure bound, for the longest document a slow runner measures.
    let limit = Duration::from_secs(60);
    loop {
        until_for(Clock::Frame, limit, "what moves the panes to end", over);
        let panes = shown();
        let moving = Rc::new(Cell::new(panes.len()));
        for view in &panes {
            let moving = Rc::clone(&moving);
            crate::farscroll::after_scroll_settles(view, move |_| moving.set(moving.get() - 1));
        }
        until_for(Clock::Frame, limit, "the panes to rest", || {
            moving.get() == 0
        });
        // Something may have begun meanwhile, as the sync of a split does when a hold ends.
        if over() && panes == shown() {
            return;
        }
    }
}

/// Resize a MAPPED window to `width`×`height`, as one step of a frame-edge drag does.
///
/// On X11 `set_default_size` is enough, because a mapped toplevel follows it. On
/// GDK-Win32 it is not: the window stayed 900 px wide through ten calls asking for 940
/// down to 400. Measured on Windows, GTK 4.24.1, the native frame. So on Windows the
/// native window is resized as well, which is what a real drag does, and GDK follows it.
/// The remembered size is set on every platform. Otherwise a later GDK-Win32 layout pass
/// that falls back to it (GTK4Rs/AP-158, see `platform::win32::frame`) would snap the
/// window back.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn resize_mapped_window(window: &impl IsA<gtk::Window>, width: i32, height: i32) {
    window.set_default_size(width, height);
    #[cfg(windows)]
    crate::platform::win32::frame::set_client_size(window.as_ref(), width, height);
}

/// Resize a MAPPED window to `width`×`height` and wait until it has that width.
///
/// It asks again while the window is wider or narrower than asked. On X11 asking is not
/// always enough. With no window manager a request can leave GDK waiting for a
/// `ConfigureNotify` that never comes: its frame clock stops, and asking again, for this
/// size or another, sends nothing (measured, GTK 4.6.9). So the X window is then resized
/// behind GTK, whose `ConfigureNotify` starts the frames again. A window manager answers
/// every request (ICCCM 4.1.5), so only a test rig without one stalls. On GDK-Win32 one large
/// step down stops at the least width of the content as it is laid out then: a toolbar that
/// has not wrapped yet held a step from 1200 px to 360 at 479 (measured, GTK 4.24.1). It
/// wraps at that width, and the next request goes through. A drag gets there by its many
/// steps.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn resize_until_reached(window: &impl IsA<gtk::Window>, width: i32, height: i32) {
    let window = window.as_ref();
    use crate::testpump::{drain_for, until, Clock};
    let settle = std::time::Duration::from_millis(50);
    until(Clock::Frame, "the window to be resized", || {
        if window.width() != width {
            resize_mapped_window(window, width, height);
            drain_for(Clock::Frame, settle);
        }
        if window.width() != width {
            winplace::testing::resize_behind_gtk(window, width, height);
            drain_for(Clock::Frame, settle);
        }
        window.width() == width
    });
    drain_for(Clock::Frame, settle);
}

/// Most main-loop turns [`teardown`] spends draining before it calls the loop wedged. A
/// FAILURE bound on a count of turns, never a quiet period: each turn dispatches every
/// source that is ready, and a teardown that is finishing needs a handful.
#[cfg(all(test, feature = "gtk-integration-tests"))]
const DRAIN_CAP: usize = 10_000;

/// How long the loop may go on being busy past [`DRAIN_CAP`]. GTK's X11 `startup_timeout`,
/// 30 s after a launch nobody confirmed (Sessions ▸ Open makes one), rounds what is left to
/// whole seconds: for the last half second it adds itself again with no delay, thousands of
/// turns in a few milliseconds, in whichever test is being torn down then. MEASURED on 4.6.9.
#[cfg(all(test, feature = "gtk-integration-tests"))]
const DRAIN_PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

/// Survivors a closed window leaves that GTK itself holds, each with why: a substring of
/// the survivor's description, and the holder. Keep it short, and justify each line.
#[cfg(all(test, feature = "gtk-integration-tests"))]
const GTK_HELD: &[(&str, &str)] = &[(
    "editor buffer (GtkSourceBuffer",
    "a GtkTextBuffer that has ever held a selection is never freed: its selection content \
     takes a ref on the buffer and has no finalize to drop it, and clearing the selection \
     nulls that pointer without the unref (GTK 4.6.9 `gtktextbuffer.c` \
     `gtk_text_buffer_content_new` :298 and `update_selection_clipboards` :3811; unchanged \
     on GTK main). The editor view itself must still die, and the buffer must be EMPTY: a \
     closed tab empties it (`winstate::tab`'s `empty_closed_buffer`), and one still holding \
     text or undo history is described in words this line does not match.",
)];

/// One thing a closed window must not outlive, and what to call it if it does.
#[cfg(all(test, feature = "gtk-integration-tests"))]
enum Watched {
    Object(String, gtk::glib::WeakRef<gtk::glib::Object>),
    Tab(String, std::rc::Weak<crate::winstate::TabState>),
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl Watched {
    fn object(label: String, object: &impl IsA<gtk::glib::Object>) -> Self {
        Watched::Object(label, object.upcast_ref::<gtk::glib::Object>().downgrade())
    }

    /// The survivor's description, or `None` once it is dead.
    fn survivor(&self) -> Option<String> {
        match self {
            Watched::Object(label, weak) => weak.upgrade().map(|object| {
                // A buffer GTK keeps (`GTK_HELD`) is allowed only once it is empty; one
                // still carrying the document or its undo history is the app's retention.
                if let Some(buffer) = object.downcast_ref::<gtk::TextBuffer>() {
                    if buffer.char_count() > 0 || buffer.can_undo() || buffer.can_redo() {
                        return format!(
                            "{label} NOT EMPTIED: {} chars, can-undo {}, can-redo {}",
                            buffer.char_count(),
                            buffer.can_undo(),
                            buffer.can_redo()
                        );
                    }
                }
                // Minus the one `upgrade` just took.
                format!(
                    "{label} ({}, {} refs)",
                    object.type_().name(),
                    object.ref_count() - 1
                )
            }),
            Watched::Tab(label, weak) => weak.upgrade().map(|tab| {
                format!(
                    "{label} ({} strong refs)",
                    std::rc::Rc::strong_count(&tab) - 1
                )
            }),
        }
    }
}

/// Everything `window` owns that the barrier checks: the window, and per tab its state,
/// its editor and buffer, its split and content box, and its preview view if one is mounted.
#[cfg(all(test, feature = "gtk-integration-tests"))]
fn watch(window: &gtk::Window, out: &mut Vec<Watched>) {
    let title = window.title().unwrap_or_default();
    out.push(Watched::object(format!("window {title:?}"), window));
    let Some(app_window) = window.downcast_ref::<gtk::ApplicationWindow>() else {
        return;
    };
    for tab in crate::winstate::tabs_for_window(app_window) {
        let id = tab.id.raw();
        out.push(Watched::Tab(
            format!("tab {id} state"),
            std::rc::Rc::downgrade(&tab),
        ));
        out.push(Watched::object(format!("tab {id} editor"), &tab.editor));
        out.push(Watched::object(
            format!("tab {id} editor buffer"),
            &tab.editor_buf,
        ));
        out.push(Watched::object(format!("tab {id} split"), &tab.split));
        out.push(Watched::object(
            format!("tab {id} content box"),
            &tab.content_box,
        ));
        if let Some(view) = tab.split.preview_scroller().and_then(|sw| sw.child()) {
            out.push(Watched::object(format!("tab {id} preview"), &view));
        }
    }
}

/// Run the main loop until no source is ready, and report whether that happened within
/// [`DRAIN_CAP`] turns or [`DRAIN_PATIENCE`], whichever is later. "Nothing pending" is a
/// COUNT of ready sources reaching zero, not a value holding still for a while: a starved
/// runner reaches it later, never falsely.
#[cfg(all(test, feature = "gtk-integration-tests"))]
fn drain() -> bool {
    let ctx = gtk::glib::MainContext::default();
    let start = std::time::Instant::now();
    let mut turns = 0;
    while turns < DRAIN_CAP || start.elapsed() < DRAIN_PATIENCE {
        if !ctx.pending() {
            return true;
        }
        ctx.iteration(false);
        turns += 1;
    }
    !ctx.pending()
}

/// The dialogs on screen: every visible toplevel among `windows` that belongs to another.
///
/// By the parent and not by the type, because a dialog here is a `GtkMessageDialog`, a
/// `GtkDialog`, a file chooser or a plain window, and the one thing they share is the
/// window they are over. Visible, because every document window keeps a hidden Keyboard
/// Shortcuts window transient for it.
#[cfg(all(test, feature = "gtk-integration-tests"))]
fn dialogs_among(windows: &[gtk::Window]) -> Vec<gtk::Window> {
    windows
        .iter()
        .filter(|w| w.is_visible() && w.transient_for().is_some())
        .cloned()
        .collect()
}

/// The dialogs on screen over `window`, for a test to answer or close the ones it opened.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn dialogs_over(window: &gtk::ApplicationWindow) -> Vec<gtk::Window> {
    let parent: &gtk::Window = window.upcast_ref();
    dialogs_among(&crate::window::toplevels_for_test())
        .into_iter()
        .filter(|w| w.transient_for().as_ref() == Some(parent))
        .collect()
}

/// What to call `dialog` in the barrier's verdict: a message dialog by what it says,
/// since they all share one title.
#[cfg(all(test, feature = "gtk-integration-tests"))]
fn describe_dialog(dialog: &gtk::Window) -> String {
    let says = dialog
        .downcast_ref::<gtk::MessageDialog>()
        .and_then(|message| message.text())
        .or_else(|| dialog.title())
        .unwrap_or_default();
    format!("{} {says:?}", dialog.type_().name())
}

/// The window-teardown barrier as a scope guard, and the way a `window::` GTK test adopts
/// it: `let _teardown = Teardown::new();` as the test's FIRST statement (inside its
/// `with_state_home_for_test` closure, where it has one, so the barrier runs before that
/// helper's own close-out). When the test returns it runs [`teardown`] over every window
/// opened since. Rust drops locals in reverse order of declaration, so by then everything
/// the test holds — windows, tab state, views, helpers' fixtures — is already gone; a holder
/// declared before the guard outlives it, and the barrier names it.
///
/// It also fails the test that leaves a dialog open. One left up outlives the window it was
/// over (GTK does not destroy it with its parent), and a later test that looks at every
/// dialog in the process meets it. The dialogs are destroyed before the verdict, so the
/// test that left them is the only one that fails.
///
/// A test that is already panicking skips the barrier: its failure is the verdict, and a
/// second panic in a drop would abort the process.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) struct Teardown(Vec<gtk::Window>);

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl Teardown {
    pub(crate) fn new() -> Self {
        Teardown(crate::window::toplevels_for_test())
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl Drop for Teardown {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let opened: Vec<gtk::Window> = crate::window::toplevels_for_test()
            .into_iter()
            .filter(|window| !self.0.contains(window))
            .collect();
        self.0.clear();
        let left_open = dialogs_among(&opened).iter().map(describe_dialog).collect();
        close_out(opened, (), left_open);
    }
}

/// The window-teardown barrier: the one way a `window::` GTK test ends.
///
/// Destroys `windows`, drops `held` (the test's other strong refs: tab state, views,
/// adjustments), drains the main loop until no source is ready, then asserts that each
/// window, each of its tabs' state and each tab's views are dead (GEP-105). It names every
/// survivor with its type and its remaining refs.
///
/// WHY. Something that outlives its window's teardown — an idle, a timeout, a signal closure
/// or a raw pointer — and later refs what the teardown finalized crashes whichever test
/// happens to be running when it fires, intermittently, on a platform the allocator decides.
/// Here the case that leaves the holder fails, every time, naming what it kept.
///
/// What it cannot see: a source that holds only a WEAK ref, or a raw pointer, and fires
/// later than the drain. Those keep nothing alive, so no weak ref can witness them.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn teardown<W: IsA<gtk::Window>, H>(windows: impl IntoIterator<Item = W>, held: H) {
    close_out(windows, held, Vec::new());
}

/// [`teardown`], failing also for each dialog in `left_open`, which the caller found on
/// screen. Not looked for here: a test may close a dialog mid-test by passing it to
/// [`teardown`].
#[cfg(all(test, feature = "gtk-integration-tests"))]
fn close_out<W: IsA<gtk::Window>, H>(
    windows: impl IntoIterator<Item = W>,
    held: H,
    left_open: Vec<String>,
) {
    let mut targets: Vec<gtk::Window> = windows.into_iter().map(|w| w.upcast()).collect();
    let mut watched = Vec::new();
    for window in &targets {
        watch(window, &mut watched);
    }
    drop(held);
    for window in targets.drain(..) {
        window.destroy();
    }
    let quiesced = drain();
    let survivors: Vec<String> = watched
        .iter()
        .filter_map(Watched::survivor)
        .filter(|s| !GTK_HELD.iter().any(|(pattern, _)| s.contains(pattern)))
        .collect();
    assert!(
        quiesced && survivors.is_empty() && left_open.is_empty(),
        "window-teardown barrier: {}; dialogs left open, which the test must close: \
         {left_open:#?}; still alive after the windows were destroyed: {survivors:#?}",
        if quiesced {
            "the main loop drained".to_string()
        } else {
            format!(
                "the main loop still had a ready source after {DRAIN_CAP} turns and {DRAIN_PATIENCE:?}"
            )
        }
    );
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    /// The barrier's verdict on `body`: what it panicked with, or `None` where it passed.
    fn verdict(body: impl FnOnce()) -> Option<String> {
        let failed = catch_unwind(AssertUnwindSafe(|| {
            let _teardown = Teardown::new();
            body();
        }));
        failed.err().map(|panic| {
            let said = panic.downcast_ref::<String>().cloned();
            said.expect("the barrier's own message")
        })
    }

    /// The barrier fails the test that leaves a dialog open, by name, and takes the dialog
    /// down, so the tests after it do not meet it. A dialog the test answered is no fault.
    ///
    /// Mutation check: with [`Teardown`]'s drop reporting no dialogs, the first half fails.
    #[gtktest::test]
    fn a_dialog_left_open_fails_the_test_that_left_it() {
        let ask = |window: &gtk::ApplicationWindow| {
            crate::window::save::confirm_dialog(
                window,
                gtk::MessageType::Error,
                "Left open",
                "",
                &[("OK", gtk::ResponseType::Close)],
                gtk::ResponseType::Close,
                |_, _| {},
            );
        };
        let before = crate::window::toplevels_for_test();
        let app = test_app_suffixed("teardowndialog");

        let left = verdict(|| ask(&crate::window::new_window(&app, "IT", "text\n", None)));
        assert!(
            left.as_deref()
                .is_some_and(|said| said.contains("Left open")),
            "a dialog left open must be named: {left:?}"
        );
        let still_there: Vec<gtk::Window> = crate::window::toplevels_for_test()
            .into_iter()
            .filter(|w| !before.contains(w))
            .collect();
        assert!(dialogs_among(&still_there).is_empty(), "{still_there:?}");

        let answered = verdict(|| {
            let window = crate::window::new_window(&app, "IT", "text\n", None);
            ask(&window);
            for dialog in dialogs_over(&window) {
                let dialog = dialog.downcast::<gtk::MessageDialog>().expect("the prompt");
                dialog.response(gtk::ResponseType::Close);
            }
        });
        assert_eq!(answered, None);
    }
}

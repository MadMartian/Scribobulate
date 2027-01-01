//! Per-platform seams, one module per target OS — a directory where the platform
//! needs more than one file, a single file where it does not.
//!
//! Each child is `#[cfg]`-gated **at its declaration** here and never internally,
//! so a build for another platform compiles none of it and the `-D warnings`
//! clippy gate stays satisfiable with no `#[allow]` (the same rule `workaround`
//! follows).
//!
//! Declaring them here rather than at the crate root is what makes that gating a
//! single fact: `lib.rs` and `gtk_suite.rs` are two crate roots that must otherwise
//! re-declare every module, and a platform module missing from the second silently
//! drops its whole test surface from the main-thread suite.
//!
//! The bar for putting something here is narrow: it must be work the toolkit does
//! for us elsewhere and does not do on this platform. Anything that changes what
//! the app *does* belongs in the shared code, behind a capability, so the
//! platforms cannot drift in behaviour — only in the plumbing underneath.

#[cfg(target_os = "macos")]
pub(crate) mod mac;

#[cfg(windows)]
pub(crate) mod win32;

#[cfg(target_os = "linux")]
pub(crate) mod linux;

// Answers a GTK defect on the two backends where a surface can let a press through.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) mod tooltipinput;

// X11 is a display backend rather than an OS, but it is gated here for the same reason:
// a platform whose GTK has no X11 backend must compile none of it.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) mod x11;

#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) mod x11reply;

#[cfg(unix)]
pub(crate) mod session_end;

// ── where a point on a surface is on the screen ─────────────────────────────────────

/// Where `(x, y)` on `surface` lies in screen coordinates — the space `gdk::Monitor`
/// geometry is in — or `None` where this app has no use for the answer.
///
/// Only X11 answers. GTK 4.6–4.12's X11 popup layout resolves a popover's monitor from
/// its anchor in these coordinates with no fallback (GTK4Rs/AP-26), so
/// `saferizer::popover_anchor` has to ask first. Wayland has no global coordinates, and
/// GTK's Windows and macOS backends fall back to a monitor themselves, so `None` there
/// leaves anchoring exactly as it was.
pub(crate) fn surface_to_screen(surface: &gtk::gdk::Surface, x: i32, y: i32) -> Option<(i32, i32)> {
    platform_surface_to_screen(surface, x, y)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_surface_to_screen(surface: &gtk::gdk::Surface, x: i32, y: i32) -> Option<(i32, i32)> {
    x11::surface_to_screen(surface, x, y)
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn platform_surface_to_screen(surface: &gtk::gdk::Surface, x: i32, y: i32) -> Option<(i32, i32)> {
    let _ = (surface, x, y);
    None
}

// ── the system's language ───────────────────────────────────────────────────────────

/// The language the system is set to, where GLib cannot say: `None` means ask GLib.
///
/// Only macOS answers. GLib reads the environment everywhere and the system's own setting
/// on Windows; an application opened from Finder is given no such environment
/// ([`mac::language`]).
pub(crate) fn system_language() -> Option<String> {
    platform_system_language()
}

#[cfg(target_os = "macos")]
fn platform_system_language() -> Option<String> {
    mac::language::preferred_language()
}

#[cfg(not(target_os = "macos"))]
fn platform_system_language() -> Option<String> {
    None
}

// ── a face for the scripts a requested stack cannot draw ────────────────────────────

/// The family to lay a run out in after the faces it asked for, so a character none of
/// them can draw still finds a face rather than Pango's hex box — or `None` where this
/// platform's font map already falls back over every installed face.
///
/// Only Windows answers: Pango's Win32 font map falls back only through its own alias
/// table, and the tables for the generic families name no Korean face a stock Windows
/// installs (see `win32::script_fallback`). fontconfig and Core Text supply fallback of
/// their own, so `None` there leaves every run described exactly as before.
/// `pangospan::family_with_fallback` is the one place this becomes a family.
pub(crate) fn script_fallback_family() -> Option<String> {
    platform_script_fallback_family()
}

#[cfg(windows)]
fn platform_script_fallback_family() -> Option<String> {
    win32::script_fallback_family()
}

#[cfg(not(windows))]
fn platform_script_fallback_family() -> Option<String> {
    None
}

/// The face to LEAD a short symbol string with where the page's own face cannot draw
/// it — or `None` where this platform's font map already finds a fitting face itself.
///
/// Only Windows answers, for the cause above with a worse landing: the alias table
/// reaches a face that covers the symbol and draws it as a speck (see
/// `win32::script_fallback`), so leading is the only placement that works. Linux and
/// macOS return `None` and their indicator is laid out exactly as before.
pub(crate) fn symbol_fallback_family() -> Option<&'static str> {
    platform_symbol_fallback_family()
}

#[cfg(windows)]
fn platform_symbol_fallback_family() -> Option<&'static str> {
    win32::symbol_fallback_family()
}

#[cfg(not(windows))]
fn platform_symbol_fallback_family() -> Option<&'static str> {
    None
}

/// Bring `window` to the front for a file, or a bare launch, that a second launch handed
/// to this process (TDD 8.2), or for a question an update has it ask (TDD 32.15).
///
/// Windows, because `present()` there never asks for the foreground and nothing passes this
/// process the right to it (see `win32::foreground`), and macOS, where a program that is not
/// in front gets its window on top but not the keyboard (`mac::giveway`). Linux
/// keep what `present()` already does.
#[cfg(windows)]
pub(crate) fn raise_for_second_launch(window: &gtk::ApplicationWindow) {
    win32::foreground::raise(window);
}

#[cfg(target_os = "macos")]
pub(crate) fn raise_for_second_launch(window: &gtk::ApplicationWindow) {
    use gtk::prelude::{Cast, GtkWindowExt};
    window.present();
    gtkbase::platform::mac::giveway::bring_back(window.upcast_ref());
    mac::giveway::take_the_front();
    // Chosen in the session manager's window, which lets the front go as it asks for this.
    mac::giveway::take_the_front_from(sessions::messages::MANAGER_ID.to_owned());
}
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn raise_for_second_launch(_window: &gtk::ApplicationWindow) {}

/// Pass the right to come to the front to the process `pid`, which was told to come
/// forward. Only macOS does that by process; elsewhere the request itself carries it.
pub(crate) fn give_the_front_to(pid: i32) {
    #[cfg(target_os = "macos")]
    mac::giveway::the_front_to(pid);
    #[cfg(not(target_os = "macos"))]
    let _ = pid;
}

/// Let the session manager's window come to the front in place of this copy's (TDD 33.10).
/// X11 and Wayland: the request for it carries that.
pub(crate) fn give_the_front_to_the_manager() {
    #[cfg(target_os = "macos")]
    if let Ok(manager) = std::ffi::CString::new(sessions::messages::MANAGER_ID) {
        mac::giveway::give_way_to(&manager);
    }
    #[cfg(windows)]
    crate::handin::platform().pass_front();
}

/// Called before the first window: stay behind if this copy was started to
/// (`win32::behind`, `mac::behind`).
pub(crate) fn stay_behind_if_told() {
    #[cfg(target_os = "macos")]
    mac::behind::stay_if_told();
    #[cfg(windows)]
    win32::behind::stay_if_told();
}

/// The windows this copy opens at its start are there.
pub(crate) fn windows_are_open() {
    #[cfg(windows)]
    win32::behind::windows_are_open();
}

/// The face to set a base letter AND its combining marks in, where the run's own face
/// has the letter but not every mark — or `None` where nothing is to be changed.
///
/// Only Windows answers, for the same cause with a third landing: the alias table takes
/// a mark the lead face lacks to another face in a run of its own, and HarfBuzz cannot
/// place a mark against a base in another run, so `n` + U+0303 drew its tilde detached
/// (see `win32::script_fallback`). Linux and macOS return `None`, and every run there
/// is laid out exactly as before. `pangospan::mark_cover` is the one place it is used.
pub(crate) fn mark_fallback_family() -> Option<&'static str> {
    platform_mark_fallback_family()
}

#[cfg(windows)]
fn platform_mark_fallback_family() -> Option<&'static str> {
    win32::mark_fallback_family()
}

#[cfg(not(windows))]
fn platform_mark_fallback_family() -> Option<&'static str> {
    None
}

// ── a quit that ends the session ─────────────────────────────────────────────────

/// Whether the `quit` action being handled is the system ending the session (TDD 22.21). The
/// caller then has to end the application without asking anything.
///
/// Only macOS delivers it as a quit. Elsewhere GTK emits `query-end`, or ends the application.
pub(crate) fn quit_ends_the_session() -> bool {
    #[cfg(test)]
    if ENDS_THE_SESSION.get() {
        return true;
    }
    #[cfg(target_os = "macos")]
    return mac::systemclose::take();
    #[cfg(not(target_os = "macos"))]
    false
}

#[cfg(test)]
thread_local! {
    /// Stands in for the system's quit in a test.
    pub(crate) static ENDS_THE_SESSION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// ── which process holds the front (tests only) ────────────────────────────────────

/// The pid of the frontmost application, for a GTK test that needs an active window and
/// must tell another application holding the front (a reason to skip) from its own window
/// failing to activate (a failure).
///
/// Only macOS answers, because only there was it seen (the suite running behind the
/// developer's other work). Elsewhere `None`: on the WM-less Xvfb gate a mapped window is
/// active at once (GTK4Rs/AP-119), so no other application can be in front, and a test
/// reading `None` treats an inactive window as the failure it is there.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn frontmost_pid() -> Option<i32> {
    platform_frontmost_pid()
}

/// Whether `pid` launched this process, directly or through its own children: the
/// terminal a test suite was started from, which a window that activates takes the
/// front from.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn is_ancestor_process(pid: i32) -> bool {
    platform_is_ancestor_process(pid)
}

/// The bundle identifier of the frontmost application, for a test's message: under
/// tmux, screen or ssh the terminal a suite was started from is not an ancestor of it, so
/// a skip that blames "an application that did not launch it" may be blaming that
/// terminal, and naming it lets the reader tell.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn frontmost_bundle_id() -> Option<String> {
    platform_frontmost_bundle_id()
}

#[cfg(all(test, feature = "gtk-integration-tests", target_os = "macos"))]
fn platform_frontmost_bundle_id() -> Option<String> {
    mac::frontmost::frontmost_bundle_id()
}

#[cfg(all(test, feature = "gtk-integration-tests", not(target_os = "macos")))]
fn platform_frontmost_bundle_id() -> Option<String> {
    None
}

#[cfg(all(test, feature = "gtk-integration-tests", target_os = "macos"))]
fn platform_frontmost_pid() -> Option<i32> {
    mac::frontmost::frontmost_pid()
}

#[cfg(all(test, feature = "gtk-integration-tests", target_os = "macos"))]
fn platform_is_ancestor_process(pid: i32) -> bool {
    mac::frontmost::is_ancestor(pid)
}

#[cfg(all(test, feature = "gtk-integration-tests", not(target_os = "macos")))]
fn platform_frontmost_pid() -> Option<i32> {
    None
}

#[cfg(all(test, feature = "gtk-integration-tests", not(target_os = "macos")))]
fn platform_is_ancestor_process(_pid: i32) -> bool {
    false
}

// ── the system "reduce animations" preference ───────────────────────────────────
//
// A second façade beside the per-platform modules above, living here rather than in
// either child, because it has THREE arms rather than two: Windows has a source
// (`win32::reduced_motion`), macOS has one too but wiring it is deliberately
// deferred (it shares the no-source arm below), and every other platform — Linux included,
// where `GtkSettings:gtk-enable-animations` already carries the desktop's answer —
// has none at all. `animation::policy` is the one caller and the one place that
// turns this into a decision (POLICY § Platform seams: a seam supplies a source and
// owns no behaviour).

/// A live subscription to [`system_reduced_motion`] changing. Dropping it
/// unsubscribes. Each platform supplies its own teardown — a GLib timeout source
/// removed on Windows, nothing to do where there is no source at all — behind one
/// droppable type so `animation::policy::watch` holds a single guard regardless of
/// platform, exactly as it already does for the reader's own choice and for
/// `gtk-enable-animations`.
pub(crate) struct ReducedMotionWatch(Option<Box<dyn FnOnce()>>);

impl ReducedMotionWatch {
    /// Build a guard whose `teardown` runs once, on drop.
    fn new(teardown: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(teardown)))
    }

    /// A subscription over nothing: never fires, nothing to unregister. The source
    /// half for every platform with no source of its own (Linux, and macOS while its
    /// module is deferred). `#[cfg]`-gated to exactly those platforms so the Windows
    /// build, which never calls it, has no dead-code warning under `-D warnings`.
    #[cfg(not(windows))]
    fn noop() -> Self {
        Self(None)
    }
}

impl Drop for ReducedMotionWatch {
    fn drop(&mut self) {
        if let Some(teardown) = self.0.take() {
            teardown();
        }
    }
}

/// Whether the OS is currently asking for reduced motion, or `None` if this
/// platform has no source of its own to ask. `Some(true)` means the system wants
/// LESS animation; `Some(false)` that it explicitly does not; `None` must never be
/// treated as either — a caller that cannot tell must leave its other inputs
/// standing rather than guess (mirrors how `animation::policy::enabled_of` treats a
/// missing `GtkSettings` as GTK's own default rather than as a guessed answer).
///
/// - **Windows**: `SPI_GETCLIENTAREAANIMATION` — see
///   `platform::win32::reduced_motion` for the exact API and why not its neighbour
///   `SPI_GETANIMATION`.
/// - **macOS**: a real source exists —
///   `[[NSWorkspace sharedWorkspace] accessibilityDisplayShouldReduceMotion]`, with
///   change notification `NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification`
///   posted on `[NSWorkspace sharedWorkspace].notificationCenter` — but wiring it is
///   deliberately DEFERRED: no seat can compile or verify Objective-C runtime FFI
///   for it right now. Until it lands, macOS answers `None` here exactly like a
///   platform with no source at all, so `gtk-enable-animations` stays hardcoded
///   `TRUE` there and nothing about this platform's behaviour changes yet.
/// - **Linux and everything else**: `None`, always — `GtkSettings` already carries
///   the desktop's answer, so there is nothing for this façade to add.
pub(crate) fn system_reduced_motion() -> Option<bool> {
    platform_reduced_motion()
}

/// Subscribe to [`system_reduced_motion`] changing. `f` is called with the NEW
/// value whenever the platform's source changes; dropping the returned guard
/// unsubscribes. On a platform with no source (Linux, and macOS until its module
/// lands — see [`system_reduced_motion`]), the source half never fires: `f` is
/// still accepted rather than refused, so a caller never needs a platform match of
/// its own.
///
/// On EVERY platform a subscription has two halves: the platform's own source, and
/// an entry in [`listeners`]. The entry lets a test signal a change without a real
/// OS setting to flip, through the same façade on Windows, macOS and Linux. That way
/// a test of a caller's subscription compiles and runs on every platform instead of
/// only one (POLICY: never `#[cfg(platform)]` a test). Dropping the guard tears down
/// both halves.
pub(crate) fn watch_reduced_motion(f: impl Fn(Option<bool>) + 'static) -> ReducedMotionWatch {
    let f: listeners::Listener = std::rc::Rc::new(f);
    listeners::add(&f);
    let source = platform_watch_reduced_motion({
        let f = f.clone();
        move |value| f(value)
    });
    ReducedMotionWatch::new(move || {
        drop(source);
        listeners::remove(&f);
    })
}

#[cfg(windows)]
fn platform_reduced_motion() -> Option<bool> {
    win32::system_reduced_motion()
}

#[cfg(windows)]
fn platform_watch_reduced_motion(f: impl Fn(Option<bool>) + 'static) -> ReducedMotionWatch {
    win32::watch_reduced_motion(f)
}

// Every platform with no source of its own: Linux, anything else that is not
// Windows, and macOS. macOS does have a real source, but wiring it is deliberately
// deferred (see `system_reduced_motion`'s doc comment above for the exact API and
// notification name) because no seat can compile or verify Objective-C runtime FFI
// for it right now. When the macOS module lands, macOS gets its own arm, as Windows
// already has.
#[cfg(not(windows))]
fn platform_reduced_motion() -> Option<bool> {
    None
}

#[cfg(not(windows))]
fn platform_watch_reduced_motion(f: impl Fn(Option<bool>) + 'static) -> ReducedMotionWatch {
    let _ = f;
    ReducedMotionWatch::noop()
}

/// Every live [`watch_reduced_motion`] subscriber, on every platform. Production code
/// only adds and removes entries; the one thing that fires them is
/// [`testing::inject_reduced_motion`]. No host can produce a real Windows poll tick or
/// macOS notification from inside a test, so a test drives this list instead. That
/// proves a caller really subscribed through the façade and re-fires when a change
/// arrives. It does not test any platform's OS mechanism; each platform seat verifies
/// that separately (POLICY: verification is per-platform).
mod listeners {
    use std::cell::RefCell;
    use std::rc::Rc;

    /// One registered subscriber. Named so `LISTENERS` below reads as a plain
    /// collection rather than tripping `clippy::type_complexity`.
    pub(super) type Listener = Rc<dyn Fn(Option<bool>)>;

    thread_local! {
        static LISTENERS: RefCell<Vec<Listener>> = RefCell::new(Vec::new());
    }

    pub(super) fn add(f: &Listener) {
        LISTENERS.with(|l| l.borrow_mut().push(f.clone()));
    }

    pub(super) fn remove(f: &Listener) {
        LISTENERS.with(|l| l.borrow_mut().retain(|other| !Rc::ptr_eq(other, f)));
    }

    /// TEST-ONLY: call every live subscriber with `value`, as a real Windows poll
    /// tick (or a future macOS notification callback) would when the OS setting
    /// changes. It deliberately does NOT change what [`super::system_reduced_motion`]
    /// returns. A test that uses this is testing the subscription plumbing, not a
    /// made-up value that the production build could never return.
    ///
    /// `pub(crate)`, not `pub(super)` like its neighbours: it is re-exported through
    /// [`super::testing`] for `animation::policy`'s tests, which live outside
    /// `platform` entirely. A re-export can never widen an item's own visibility.
    /// It uses the same cfg as its callers rather than a bare `#[cfg(test)]` (POLICY §
    /// GTK-object integration tests).
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    pub(crate) fn inject(value: Option<bool>) {
        let snapshot: Vec<_> = LISTENERS.with(|l| l.borrow().clone());
        for f in snapshot {
            f(value);
        }
    }
}

/// Test-only seam onto [`listeners::inject`], so `animation::policy`'s own tests can
/// signal a reduced-motion change without reaching into a private sibling module.
/// See [`listeners`]'s doc comment for why simulating the SUBSCRIPTION firing is the
/// honest test. Present on every platform, like its callers.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) mod testing {
    pub(crate) use super::listeners::inject as inject_reduced_motion;
}

// ── this process's memory footprint (the memory gates' instrument) ──────────────────

/// This process's memory footprint in bytes, by each platform's own measure (Linux
/// VmRSS, macOS physical footprint, Windows private committed bytes less the heaps' free
/// committed bytes), or `None` where there is no
/// reader. Test-only: the memory gates are its one caller.
#[cfg(test)]
pub(crate) fn process_footprint_bytes() -> Option<u64> {
    platform_process_footprint_bytes()
}

#[cfg(all(test, target_os = "linux"))]
fn platform_process_footprint_bytes() -> Option<u64> {
    linux::process::resident_bytes()
}

#[cfg(all(test, target_os = "macos"))]
fn platform_process_footprint_bytes() -> Option<u64> {
    mac::process::phys_footprint_bytes()
}

#[cfg(all(test, windows))]
fn platform_process_footprint_bytes() -> Option<u64> {
    win32::process::current_allocated_private_bytes()
}

#[cfg(all(test, not(any(target_os = "linux", target_os = "macos", windows))))]
fn platform_process_footprint_bytes() -> Option<u64> {
    None
}

/// What the login session says about the screen being locked, for the memory gates (see
/// `mac::process::session_screen_lock` for the three-way shape). Only macOS has the idea:
/// elsewhere there is nothing to read and the screen counts as unlocked.
#[cfg(all(test, feature = "memory-gates", target_os = "macos"))]
pub(crate) fn session_screen_lock() -> Option<Option<bool>> {
    mac::process::session_screen_lock()
}

#[cfg(all(test, feature = "memory-gates", not(target_os = "macos")))]
pub(crate) fn session_screen_lock() -> Option<Option<bool>> {
    Some(None)
}

/// Opt this process in or out of the kernel collapsing its memory into huge pages,
/// which moves a footprint reading with no allocation at all. Only Linux has the
/// collapse; elsewhere this does nothing.
#[cfg(all(test, feature = "memory-gates"))]
pub(crate) fn set_huge_page_collapse_disabled(disabled: bool) {
    platform_set_huge_page_collapse_disabled(disabled);
}

#[cfg(all(test, feature = "memory-gates", target_os = "linux"))]
fn platform_set_huge_page_collapse_disabled(disabled: bool) {
    linux::process::set_huge_page_collapse_disabled(disabled);
}

#[cfg(all(test, feature = "memory-gates", not(target_os = "linux")))]
fn platform_set_huge_page_collapse_disabled(disabled: bool) {
    let _ = disabled;
}

// ── the SVG decoder this process loads ───────────────────────────────────────────────

/// Whether the SVG decoder this process loads is a fixed one (CVE-2026-96889), so the
/// image screen may stand down (`imagedecode::xinclude::enforced`). Decided once per
/// process, before the first SVG is screened, and logged once: what is loaded cannot
/// change while it runs.
///
/// - **macOS**: only a bundle answers `true`. It stages its own librsvg and its build
///   gate holds that copy to the floor; a binary run outside a bundle decodes through
///   Homebrew's.
/// - **Linux**: the version of the librsvg `imagedecode` loads and decodes every SVG
///   with, read from that library itself.
/// - **Windows**: the SVG loader is loaded first, with a built-in one-pixel SVG, and then
///   every librsvg loaded into the process is read; every SVG is decoded by that loader.
///
/// `true` only when every version read is at or above `packaging/librsvg-floor`. A
/// version that cannot be read counts as unfixed, so the screen stays up.
pub(crate) fn svg_decoder_is_delivered_fixed() -> bool {
    static FIXED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FIXED.get_or_init(|| {
        let (fixed, decoder) = platform_svg_decoder_is_delivered_fixed();
        if fixed {
            log::info!(
                "SVG XInclude screen off: the SVG decoder is {decoder}, at or above the \
                 fixed {}",
                LIBRSVG_FLOOR
            );
        } else {
            log::info!(
                "SVG XInclude screen on: the SVG decoder is {decoder}, not known to be at or \
                 above the fixed {}",
                LIBRSVG_FLOOR
            );
        }
        fixed
    })
}

/// The first librsvg release with the XInclude flaw fixed, from `packaging/librsvg-floor`
/// (`build.rs` checks its shape).
const LIBRSVG_FLOOR: &str = env!("SCRIB_LIBRSVG_FLOOR");

/// A `major.minor.micro` version as numbers, so 2.63.10 sorts above 2.63.2.
#[cfg_attr(target_os = "macos", allow(dead_code))] // macOS keeps the bundle's own proof
type Version = (u32, u32, u32);

#[cfg_attr(target_os = "macos", allow(dead_code))] // macOS keeps the bundle's own proof
fn parse_version(text: &str) -> Option<Version> {
    let mut parts = text.trim().split('.').map(|p| p.parse::<u32>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// Whether every version in `versions` is at or above `floor`. An empty list, a version
/// that could not be read, is not.
#[cfg_attr(target_os = "macos", allow(dead_code))] // macOS keeps the bundle's own proof
fn all_meet_floor(versions: &[Version], floor: Version) -> bool {
    !versions.is_empty() && versions.iter().all(|&v| v >= floor)
}

#[cfg_attr(target_os = "macos", allow(dead_code))] // macOS keeps the bundle's own proof
fn describe(versions: &[Version]) -> String {
    match versions {
        [] => "a librsvg whose version could not be read".to_owned(),
        vs => vs
            .iter()
            .map(|(a, b, c)| format!("librsvg {a}.{b}.{c}"))
            .collect::<Vec<_>>()
            .join(" and "),
    }
}

#[cfg_attr(target_os = "macos", allow(dead_code))] // macOS keeps the bundle's own proof
fn judge(versions: &[Version]) -> (bool, String) {
    let floor = parse_version(LIBRSVG_FLOOR).expect("build.rs checked the floor's shape");
    (all_meet_floor(versions, floor), describe(versions))
}

#[cfg(target_os = "macos")]
fn platform_svg_decoder_is_delivered_fixed() -> (bool, String) {
    let fixed = mac::bundle::carries_verified_librsvg();
    let decoder = if fixed {
        "the bundle's verified librsvg"
    } else {
        "not the bundle's verified librsvg"
    };
    (fixed, decoder.to_owned())
}

#[cfg(target_os = "linux")]
fn platform_svg_decoder_is_delivered_fixed() -> (bool, String) {
    let versions: Vec<Version> = crate::imagedecode::svg_decoder_version()
        .into_iter()
        .collect();
    judge(&versions)
}

#[cfg(windows)]
fn platform_svg_decoder_is_delivered_fixed() -> (bool, String) {
    if !crate::imagedecode::load_svg_decoder() {
        return (false, "an SVG loader that would not load".to_owned());
    }
    judge(&win32::process::loaded_librsvg_versions())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn platform_svg_decoder_is_delivered_fixed() -> (bool, String) {
    (false, "unknown on this platform".to_owned())
}

#[cfg(test)]
mod svg_floor_tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers_and_every_one_must_meet_the_floor() {
        let floor = (2, 63, 2);
        assert!(all_meet_floor(&[(2, 63, 2)], floor));
        assert!(
            all_meet_floor(&[(2, 63, 10)], floor),
            "2.63.10 is above 2.63.2"
        );
        assert!(all_meet_floor(&[(3, 0, 0)], floor));
        assert!(!all_meet_floor(&[(2, 62, 3)], floor));
        assert!(!all_meet_floor(&[(2, 52, 5)], floor));
        assert!(
            !all_meet_floor(&[(2, 63, 2), (2, 62, 3)], floor),
            "one old copy is enough"
        );
        assert!(
            !all_meet_floor(&[], floor),
            "an unread version is not fixed"
        );
    }

    #[test]
    fn only_a_three_number_version_parses() {
        assert_eq!(parse_version("2.63.2"), Some((2, 63, 2)));
        assert_eq!(parse_version(" 2.63.2\n"), Some((2, 63, 2)));
        for bad in ["2.63", "2.63.2.1", "v2.63.2", "2.63.x", "", "2..2"] {
            assert_eq!(parse_version(bad), None, "{bad:?}");
        }
        assert!(
            parse_version(LIBRSVG_FLOOR).is_some(),
            "the built-in floor parses"
        );
    }

    /// The stand-down decision on THIS host, end to end, against the library it really
    /// loads. Linux CI and the seat run librsvg 2.52 or 2.61, below the floor, so the
    /// screen must be on there.
    #[cfg(target_os = "linux")]
    #[test]
    fn this_linux_hosts_librsvg_is_read_and_judged() {
        let v = crate::imagedecode::svg_decoder_version().expect("librsvg is loadable here");
        let (fixed, decoder) = platform_svg_decoder_is_delivered_fixed();
        assert!(
            decoder.contains(&format!("{}.{}.{}", v.0, v.1, v.2)),
            "{decoder}"
        );
        assert_eq!(fixed, v >= parse_version(LIBRSVG_FLOOR).unwrap());
    }
}

/// The version of the librsvg this process has ALREADY loaded, `major.minor.micro`, read
/// from the version variables librsvg exports; `None` until a loader has brought one in,
/// or where there is no reader. Test-only: the XInclude differential test names the
/// decoder that judged it with this.
#[cfg(test)]
pub(crate) fn loaded_svg_decoder_version() -> Option<String> {
    let part = |name: &std::ffi::CStr| {
        let address = platform_loaded_librsvg_symbol(name)?;
        // SAFETY: librsvg declares each of these as an exported `const guint`, so the
        // address is that of an aligned, initialised, immutable u32 in a loaded image.
        Some(unsafe { *address.cast::<u32>() })
    };
    Some(format!(
        "{}.{}.{}",
        part(c"rsvg_major_version")?,
        part(c"rsvg_minor_version")?,
        part(c"rsvg_micro_version")?
    ))
}

#[cfg(all(test, target_os = "linux"))]
fn platform_loaded_librsvg_symbol(name: &std::ffi::CStr) -> Option<*const std::ffi::c_void> {
    linux::process::loaded_librsvg_symbol(name)
}

#[cfg(all(test, target_os = "macos"))]
fn platform_loaded_librsvg_symbol(name: &std::ffi::CStr) -> Option<*const std::ffi::c_void> {
    mac::process::loaded_librsvg_symbol(name)
}

#[cfg(all(test, windows))]
fn platform_loaded_librsvg_symbol(name: &std::ffi::CStr) -> Option<*const std::ffi::c_void> {
    win32::process::loaded_librsvg_symbol(name)
}

#[cfg(all(test, not(any(target_os = "linux", target_os = "macos", windows))))]
fn platform_loaded_librsvg_symbol(name: &std::ffi::CStr) -> Option<*const std::ffi::c_void> {
    let _ = name;
    None
}

// ── directories that mount something when a name inside them is looked up ──────────

/// Whether `dir` is an automounter's directory: one where looking up any name inside it
/// makes the system mount whatever that name denotes, which for a map like macOS's
/// `/net -hosts` means contacting the host the name spells. Answered about `dir` itself,
/// without looking anything up beneath it.
///
/// `dir` must already exist and contain no unexamined symbolic link (the image gate's
/// link walk only asks about the prefix it has already resolved).
///
/// **The one question, answered two ways.** Both platforms answer "can a lookup inside
/// `dir` mount something?", each from the source that is right for its automounter:
///
/// | | Linux | macOS |
/// |---|---|---|
/// | read from | the mount table: an `autofs` mount AT `dir` | `statfs(dir)`: `dir` is ON an `autofs` filesystem |
/// | a map's own directory (`/net`) | yes | yes |
/// | a directory inside a map, not yet mounted | no — the walk is refused at the map's own directory before it gets there | yes, if it is still on the map's `autofs` (not measured) |
/// | a direct map's point, already mounted | yes — `statfs` would report the filesystem on top | no, as `statfs` reports what is on top (not measured on macOS): the walk goes on into a mount that is already there, so the host it contacts is one already contacted |
/// | the source cannot be read | the stock maps (`/net`, `/misc`) are assumed, so a hidden `/proc` cannot open `/net` | `dir` cannot be reached, so nor can a name inside it: the lookup this guards fails without contacting anything |
///
/// The last row is what keeps either answer from failing open. The two differ only where
/// a lookup cannot reach a host not already reached, and macOS keeps `statfs` because it
/// answers about the path the walk actually holds: the walk reaches the hosts map as
/// `/net`, and `statfs` answered `autofs` for both `/net` and `/System/Volumes/Data/net`
/// (MEASURED, `mac/automount.rs`), while a mount-table match on `f_mntonname` would have
/// to equal whichever of the two spellings the table records.
///
/// Elsewhere this is `false`, which is what the gate did before.
pub(crate) fn mounts_on_lookup(dir: &std::path::Path) -> bool {
    platform_mounts_on_lookup(dir)
}

#[cfg(target_os = "macos")]
fn platform_mounts_on_lookup(dir: &std::path::Path) -> bool {
    mac::automount::is_automount_directory(dir)
}

#[cfg(target_os = "linux")]
fn platform_mounts_on_lookup(dir: &std::path::Path) -> bool {
    linux::automount::is_automount_directory(dir)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn platform_mounts_on_lookup(dir: &std::path::Path) -> bool {
    let _ = dir;
    false
}

// ── whether live reload survives its folder being replaced ──────────────────────────

/// Which directory stands at a path, as the filesystem identifies it: two answers are
/// equal only for the same directory, so a folder deleted (or moved away) and recreated
/// under the same name reads as a different one. Opaque outside this module — the only
/// question asked of it is equality.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))] // only Windows constructs one
pub(crate) struct FolderIdentity {
    volume: u64,
    index: u128,
}

/// Whether this platform's GIO file monitor is bound to the folder it was attached in
/// rather than to the path, so a folder replaced under it leaves live reload watching
/// nothing until the application attaches a new one (`window::rewatch`).
///
/// - **Windows**: yes — MEASURED, see `platform::win32::folder_identity`.
/// - **Linux and macOS**: no. GIO keeps watching the path through a folder being
///   deleted and recreated (the Linux seat observed it keep firing), so the application adds
///   nothing there and their behaviour is unchanged.
pub(crate) fn doc_monitor_is_bound_to_its_folder() -> bool {
    platform_doc_monitor_is_bound_to_its_folder()
}

/// The identity of the directory at `dir`, or `NotFound` when nothing is there. Asked
/// only where [`doc_monitor_is_bound_to_its_folder`] is true; elsewhere it answers
/// `Unsupported`, which the caller treats like any other folder it could not ask about.
/// Blocking: call it off the main thread (`docio::folder_identity`).
pub(crate) fn folder_identity(dir: &std::path::Path) -> std::io::Result<FolderIdentity> {
    platform_folder_identity(dir)
}

/// Whether the GIO file monitor this platform would attach on `path` never fires, so live
/// reload for that document has to poll the file itself (`window::rewatch`).
///
/// - **Windows**: for a document opened through a share (`\\server\share\…`) or another
///   non-disk prefix — MEASURED, see `platform::win32::unc_monitor`.
/// - **Linux and macOS**: never. Their paths have no prefix GIO misspells, and what a
///   network filesystem reports to inotify or kqueue is not this question.
pub(crate) fn doc_monitor_is_blind_at(path: &std::path::Path) -> bool {
    platform_doc_monitor_is_blind_at(path)
}

#[cfg(windows)]
fn platform_doc_monitor_is_bound_to_its_folder() -> bool {
    true
}

#[cfg(windows)]
fn platform_doc_monitor_is_blind_at(path: &std::path::Path) -> bool {
    win32::doc_monitor_is_blind_at(path)
}

#[cfg(not(windows))]
fn platform_doc_monitor_is_blind_at(path: &std::path::Path) -> bool {
    let _ = path;
    false
}

#[cfg(windows)]
fn platform_folder_identity(dir: &std::path::Path) -> std::io::Result<FolderIdentity> {
    win32::folder_identity(dir)
}

#[cfg(not(windows))]
fn platform_doc_monitor_is_bound_to_its_folder() -> bool {
    false
}

#[cfg(not(windows))]
fn platform_folder_identity(dir: &std::path::Path) -> std::io::Result<FolderIdentity> {
    let _ = dir;
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod folder_identity_tests {
    use super::*;

    /// The one property `window::rewatch` relies on: the same folder answers the same,
    /// a folder recreated at the same path answers differently, and a missing one is
    /// `NotFound` rather than any other failure.
    #[test]
    fn a_recreated_folder_is_a_different_folder_and_a_missing_one_is_not_found() {
        if !doc_monitor_is_bound_to_its_folder() {
            println!(
                "SKIPPED [3.6]: the folder identity is asked only where the file monitor \
                 is bound to its folder (Windows); GIO follows the path here"
            );
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("docs");
        std::fs::create_dir(&dir).unwrap();

        let first = folder_identity(&dir).expect("an existing folder has an identity");
        assert_eq!(
            folder_identity(&dir).unwrap(),
            first,
            "asked twice, one folder"
        );

        let sibling = root.path().join("other");
        std::fs::create_dir(&sibling).unwrap();
        assert_ne!(folder_identity(&sibling).unwrap(), first);

        std::fs::remove_dir(&dir).unwrap();
        let gone = folder_identity(&dir).expect_err("nothing stands at the path");
        assert_eq!(gone.kind(), std::io::ErrorKind::NotFound, "{gone}");
        let gone_deeper = folder_identity(&dir.join("deeper")).expect_err("nor below it");
        assert_eq!(
            gone_deeper.kind(),
            std::io::ErrorKind::NotFound,
            "{gone_deeper}"
        );

        std::fs::create_dir(&dir).unwrap();
        assert_ne!(
            folder_identity(&dir).unwrap(),
            first,
            "the same name recreated is a different folder"
        );
    }
}

#[cfg(test)]
mod blind_monitor_tests {
    use super::doc_monitor_is_blind_at;
    use std::path::Path;

    /// Which spellings of a document's path leave GIO's monitor blind: on Windows a share in
    /// either spelling and the other non-disk prefixes, never a drive path in either
    /// spelling; elsewhere nothing, since the same strings are ordinary relative names.
    #[test]
    fn a_share_is_blind_on_windows_and_a_drive_path_never_is() {
        let blind_on_windows = [
            r"\\localhost\C$\docs\plan.md",
            r"\\server\share\plan.md",
            r"\\?\UNC\server\share\plan.md",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\plan.md",
            r"\\.\pipe\plan.md",
        ];
        let watchable = [
            r"C:\docs\plan.md",
            r"\\?\C:\docs\plan.md",
            "/home/u/plan.md",
        ];
        for path in blind_on_windows {
            assert_eq!(
                doc_monitor_is_blind_at(Path::new(path)),
                cfg!(windows),
                "{path}"
            );
        }
        for path in watchable {
            assert!(!doc_monitor_is_blind_at(Path::new(path)), "{path}");
        }
    }
}

#[cfg(test)]
mod mounts_on_lookup_tests {
    /// The rows of `mounts_on_lookup`'s contract that every platform answers alike, run
    /// against each platform's own source: an ordinary directory and a missing one are
    /// not directories whose lookups mount anything. The rows where the platforms
    /// differ are each module's own tests.
    #[test]
    fn ordinary_and_unreachable_directories_mount_nothing_on_any_platform() {
        let dir = tempfile::tempdir().unwrap();
        for path in [dir.path().to_path_buf(), dir.path().join("absent")] {
            assert!(!super::mounts_on_lookup(&path), "{path:?}");
        }
    }
}

/// The clipboard flavour HTML travels under, as GDK names it.
///
/// GDK carries `text/html` unconverted everywhere. On Windows nothing else reads a format
/// of that name: HTML there is the registered format `HTML Format`, which GDK passes
/// through in both directions under this prefix without reading it.
pub(crate) const HTML_CLIPBOARD_MIME: &str = if cfg!(windows) {
    "application/x.windows.HTML Format"
} else {
    "text/html"
};

/// `html` as [`HTML_CLIPBOARD_MIME`] carries it.
pub(crate) fn html_for_clipboard(html: &str) -> String {
    #[cfg(windows)]
    let html = crate::htmlclip::cfhtml::encode(html);
    html.to_string()
}

/// The HTML within what [`HTML_CLIPBOARD_MIME`] carried, or `None` when it is malformed.
pub(crate) fn html_from_clipboard(bytes: &[u8]) -> Option<&[u8]> {
    #[cfg(windows)]
    return crate::htmlclip::cfhtml::decode(bytes);
    #[cfg(not(windows))]
    Some(bytes)
}

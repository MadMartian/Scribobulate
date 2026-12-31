//! Scribobulate — native GTK4 Markdown viewer/editor.
//!
//! Renders Markdown into a single GtkTextView with GtkTextTags for formatting,
//! giving continuous cross-document text selection. No HTML engine, no GPU memory.
//!
//! # Why this is a library crate with a three-line `main.rs`
//!
//! This file — not `main.rs` — is the crate root, and it owns the module list.
//! `src/main.rs` shrank to argument-free delegation into [`run`].
//!
//! The reason is testing, not layering. A **binary** crate exposes no importable
//! surface: nothing can link it, so a `tests/*.rs` target cannot reach one line of
//! it. That matters because gtk4-rs dispatches `#[gtk::test]` bodies onto a glib
//! `ThreadPool` worker, and a GTK build that requires initialisation on the process
//! main thread (macOS/Quartz) cannot run them at all — so a GTK assertion that must
//! hold on every platform has to live in a target that owns its own `main()`. While
//! the crate was bin-only, such a target could only re-include a source file by
//! `#[path]`, compiling it a second time as an unrelated module, which works for a
//! leaf file and not for anything with structure.
//!
//! **The seam that solves it is `src/gtk_suite.rs`, not this file's public API.** An
//! ordinary `tests/*.rs` integration test links this crate *externally*, so it sees
//! only `pub` items — and the module tree below is deliberately `pub(crate)`
//! throughout (a `pub use` re-export cannot widen that: rustc rejects it with
//! E0364/E0365). Widening ~900 items to `pub` on a crate that publishes nothing
//! would be a worse trade than the `#[path]` hack it replaced. So the test *runner*
//! is instead a **second crate root**, `src/gtk_suite.rs` — compiled `--cfg test`
//! from the same sources, beside this file, so it sees the whole `pub(crate)` tree
//! directly with no widening and no `pub` seam of any kind. Its one real cost is
//! re-declaring this file's module list (`cargo xtask lint-references` check 4 keeps the
//! two in sync) and compiling the tree a second time — paid deliberately, so that
//! nothing built for testing ever compiles into the shipped library.

pub(crate) mod a11y;
pub(crate) mod accel;
pub(crate) mod affordance;
pub(crate) mod anchors;
pub(crate) mod animation;
pub(crate) mod annotate;
pub(crate) mod annotations;
pub(crate) mod annotations_view;
pub(crate) mod app;
pub(crate) mod clipboard;
pub(crate) mod codeview;
// The write side of the desktop light/dark channel, shared by the two platform
// modules that have to supply that channel's missing SOURCE (both under `platform/`).
// Gated at the module for the same reason those are: on Linux the desktop writes the
// setting itself, so nothing here has a caller and the `-D warnings` clippy gate would
// have to be bought off with an `#[allow]`.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) mod colorscheme;
pub(crate) mod config;
pub(crate) mod cssfrag;
pub(crate) mod datapaths;
pub(crate) mod decorplan;
pub(crate) mod docimport;
pub(crate) mod docio;
pub(crate) mod docref;
pub(crate) mod export;
pub(crate) mod farscroll;
/// Clears a window's focus before the widget holding it is unrealized, so GTK 4.24's
/// Win32 input method can remove its message filter (a GTK use-after-free otherwise).
pub(crate) mod focusrelease;
pub(crate) mod fold;
pub(crate) mod format;
/// Gives up the input grab of a popover closed while it was opening, which would otherwise
/// swallow every click in the application.
pub(crate) mod grabrelease;
/// Test-only. The GTK test harnesses' own collapsing glib log writer (TDD
/// 21.13) — installed once for both the libtest lib harness and
/// `gtk_suite.rs`'s main-thread runner. See the module's own rustdoc for the
/// two installation points and why this is not `logging::forward`. Gated on the
/// GTK-suite feature, not bare `#[cfg(test)]`: its only callers are
/// `gtktest::test`'s generated wrapper and `gtk_suite.rs::main`, both of which
/// exist only under that feature.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) mod gtk_log_harness;
/// Drops the pointer motion GTK delivers to a popover that has already closed, which would
/// otherwise make that popover take the next click.
/// What the application hands the crates under it: everything of its own that they may
/// not know.
pub(crate) mod handin;
pub(crate) mod hiddenmotion;
pub(crate) mod htmlclip;
/// Holds every icon GTK makes until the main thread can let it go, so that none is
/// finalized on an icon-loader thread while a window being shown looks it up.
pub(crate) mod iconhold;
pub(crate) mod icons;
pub(crate) mod imagecache;
/// The application's one decode choke point: sniffs
/// encoded image bytes by content and routes WebP/GIF/APNG/BMP to `richimg`, everything
/// else to GTK. Every current decode site — local/remote document images
/// (`renderer::start`), theme sprites (`sprite.rs`), and PDF export (`export::pdf`) —
/// goes through it.
pub(crate) mod imagedecode;
pub(crate) mod instance;
pub(crate) mod keymap;
pub(crate) mod keynav;
pub(crate) mod launch;
pub(crate) mod limits;
pub(crate) mod lineendings;
pub(crate) mod links;
/// Test-only. Per-render memory-growth gating (TDD 6.6–6.8): the slope
/// arithmetic, the footprint sampler, and the GTK driver under `memory-gates`.
/// Not shipped: a production build has no reader for these numbers.
#[cfg(test)]
pub(crate) mod memgate;
pub(crate) mod sourcemap;
// Option+Left/Right word navigation in the editor — a macOS-only convention GTK
// itself does not bind on any backend (see the module doc comment). Top-level rather
// than under `platform/mac/`: that directory's contract (below) is narrow plumbing,
// whereas this is a keybinding-semantics difference — the same kind of cross-platform
// behavioural divergence `accel.rs` already centralizes at the top level.
//
// **Declared unconditionally, and only the WIRING inside it is `cfg`-gated.** The
// module was gated here, which deleted its decision function's tests from every
// platform but the target: `cargo test --lib -- --list` reported zero cases under it
// on the platform POLICY names as canonical. A `cfg`'d-out test is not skipped, it is
// deleted (GEP-4), and `word_movement` is pure data — the one thing that has no
// reason to be platform-bound. This is NOT the `platform/` seam rule below: that rule
// gates a module whose every line is a platform's plumbing, and this module's decision
// core is not.
pub(crate) mod macwordnav;
pub(crate) mod mdlanguage;
/// Test-only. Renders `THIRD-PARTY-LICENSES.md` from `notices/*.md` plus `two-face`'s
/// acknowledgement listing, and gates the committed copy against it. Generator and gate
/// are one code path so they cannot drift; `UPDATE_NOTICES=1 cargo test` rewrites the
/// file. Not gated on the GTK-suite feature: it is an ordinary unit test.
#[cfg(test)]
pub(crate) mod notices;
pub(crate) mod outline;
pub(crate) mod outline_view;
pub(crate) mod palette;
/// Every themed **Pango span** this application emits, in one place — the third
/// representation of an inline style beside the preview's tags and the HTML sink's CSS,
/// reached from two unrelated directions (a table cell's `GtkLabel`, and the PDF sink's
/// layout) that were each building it independently.
pub(crate) mod pangospan;
/// Per-platform seams, one directory per target OS. Each child module is
/// `#[cfg]`-gated inside `platform/mod.rs`, at its own declaration.
pub(crate) mod platform;
/// Releases a closed popover's surface, so a hidden popover cannot keep GDK's macOS
/// frame clock painting. Only macOS turns it on; the suite builds it everywhere so every
/// platform tests the mechanism.
#[cfg(any(target_os = "macos", all(test, feature = "gtk-integration-tests")))]
pub(crate) mod popoverrelease;
pub(crate) mod preview;
/// The PRIMARY-selection policy: what a selection change owes the display-global
/// selection. Display-free, because its decisive case — a FOREIGN owner — cannot be
/// staged inside this process at all.
pub(crate) mod readingpos;
pub(crate) mod renderer;
pub(crate) mod saferizer;
pub(crate) mod session;
pub(crate) mod sidebarfilter;
pub(crate) mod span;
pub(crate) mod spell;
/// Sprite decoration: a theme naming an image file.
pub(crate) mod sprite;
/// The registry `#[gtktest::test]` submits into. Gated on `test` as well as the
/// feature so it never reaches the shipped library: a `harness = false` target is
/// built `--cfg test`, so this one gate covers both the lib-test target and the
/// suite crate (`src/gtk_suite.rs`).
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) mod suite_registry;
/// Crash-recovery swap files: the display-free header codec, naming, digest and
/// recovery decisions. The GTK/filesystem edges are in `window/swap*.rs`.
pub(crate) mod swapfile;
pub(crate) mod tags;
/// The task checkbox as a drawn shape, shared by the preview gutter and the PDF sink.
pub(crate) mod taskbox;
pub(crate) mod tasklist;
/// Test-only. One thread at a time in cairo's fonts — see the module's doc.
#[cfg(test)]
pub(crate) mod testfonts;
/// Test-only. GTK animations off for every GTK integration test by default, and the
/// opt-in that turns them back on (with reduced motion pinned off, GTK4Rs/AP-357) for a
/// test whose subject is a scroll animation.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) mod testmotion;
/// Test-only. The one shared main-loop pump for every `gtk-integration-tests` body —
/// see the module's own rustdoc for why ~24 hand-rolled copies across 19 files needed
/// replacing (M31). Gated on the GTK-suite feature, not bare `#[cfg(test)]`: every
/// consumer blocks on `glib::MainContext`, which a plain `cargo test` body has no use
/// for.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) mod testpump;
/// Test-only wall-clock sampling shared by the two growth-ratio guards, so the noise
/// remedy is not written into one of them and forgotten in the other — which is exactly
/// what happened, and what both hosted CI runners then failed on. Carries the
/// `SCRIBTEST_TIMING_SAMPLES` knob. Not gated on the GTK-suite feature: its consumers are
/// ordinary unit tests.
#[cfg(test)]
pub(crate) mod testtiming;
pub(crate) mod theme;
pub(crate) mod widgets;
pub(crate) mod window;
pub(crate) mod winstate;
pub(crate) mod words;
// Linux-only by construction: every path in it is XDG/X11 desktop plumbing —
// `~/.XCompose`, `$XDG_CONFIG_HOME`, `mimeapps.list`, `/etc/keyd` — wired together
// with `std::os::unix` symlinks that do not exist on other targets. Gating the
// module rather than its internals keeps the non-unix build free of dead code, so
// the `-D warnings` clippy gate stays satisfiable without an `#[allow]`.
#[cfg(unix)]
pub(crate) mod workaround;

use gtk::gio::ApplicationFlags;
use gtk::prelude::*;
use gtk::{glib, Application};

/// The application ID. Defined in `icons.rs` beside the literal it derives from,
/// and re-exported — not re-declared — so this root and `src/gtk_suite.rs` cannot
/// drift. See [`icons::APP_ID`].
pub(crate) use icons::APP_ID;

/// The whole program, less the process entry point.
///
/// `main.rs` does nothing but call this and return its exit code. Everything here
/// ran verbatim in `main()` before the library split, and the ordering constraints
/// documented inline are the reason it is one function rather than several: several
/// of these steps must happen before GTK or GLib initialises, and a caller that
/// reordered them would re-arm bugs that took a long time to find.
pub fn run() -> glib::ExitCode {
    // `--probe-startup`: print a marker and exit 0, BEFORE anything else happens.
    //
    // FIRST STATEMENT IN THE FUNCTION, deliberately. The macOS packaging gate
    // (`packaging/macos/verify-selfcontained.sh`) launches the bundled binary with the
    // Homebrew prefix made unreadable and asks one question: did the process get far
    // enough to speak? dyld binds the whole `LC_LOAD_DYLIB` graph before `main()`, so a
    // bundle still depending on Homebrew dies in dyld and prints nothing — silence is the
    // failure, the marker is the pass. Putting this first keeps the answer about the
    // LIBRARY GRAPH and nothing else: a renderer env var, a logger, or a GTK init failing
    // later would otherwise turn a self-containment gate into a test of whatever ran first.
    //
    // It replaces a grep for GLib's `Unknown option`, which was the same observation made
    // through a string this project does not own and GLib translates — that gate passed in
    // English and failed on a German machine against an identical bundle.
    //
    // Returns rather than `process::exit`, so no destructor is skipped and the flag costs
    // nothing to anyone who never passes it.
    let argv: Vec<String> = std::env::args().collect();
    if app::is_startup_probe(&argv) {
        println!("{}", app::STARTUP_PROBE_MARKER);
        return glib::ExitCode::SUCCESS;
    }
    // The process that replaces the bundle while the application is not running, answered
    // before a setting, a log or GTK is touched. The session manager starts its own program
    // for it; an editor of a version before the manager, still running after its bundle was
    // replaced, starts this one, and asks nothing of the other sessions, as it never did.
    #[cfg(target_os = "macos")]
    if let Some(code) =
        updater::platform::mac::update::run_if_asked(&argv, handin::updater(), || false)
    {
        return code;
    }
    // Windows only: GLib counts what `run_with_args` is given and nothing more (below).
    #[cfg(windows)]
    let raw_argv = argv.clone();

    // `--instance NAME` (TDD 8.9–8.17): decided here, before logging starts, because
    // the persistent log and the crash reports live in the state folder and a named
    // instance's belong in its own; and before the application registers, because
    // uniqueness is keyed by the application ID the name selects (GTK4Rs/AP-17). A
    // refused name ends the launch here: no window, no fallback to the default
    // instance (TDD 8.10). The switch is taken out of argv so it never reaches
    // `HANDLES_OPEN` as a file. See `instance`.
    //
    // Ahead of `--version` so that `--instance NAME --version` is the validator the
    // Linux launcher installer asks (exit status and message), instead of a second
    // copy of the name rules in shell.
    let argv = match instance::instance_argv(argv) {
        Ok((name, rest)) => {
            sessions::set_current(name);
            // An installer's word that an update failed (TDD 32.18), out of argv before
            // any of it can pass for a file or an unknown switch.
            let (failure, rest) = app::update_failed_argv(rest);
            app::remember_failed_update(failure);
            rest
        }
        Err(refusal) => {
            #[cfg(windows)]
            platform::win32::attach_parent_console();
            eprintln!("scribobulate: {refusal}");
            return glib::ExitCode::FAILURE;
        }
    };

    // `--version`, answered here for the same reason `--probe-startup` is: before any
    // window, any GTK initialisation, and — on macOS — before the single-instance handoff
    // that would otherwise forward it to a running primary as a FILE PATH. That forwarding
    // is what made `scribobulate --help` open a document named `--help` and exit 0 silently
    // on that platform while behaving correctly on Linux; see `app::carries_option_argument`.
    //
    // Returns rather than `process::exit`, so no destructor is skipped.
    // `--help`, answered here for the same reasons: GLib's own help would list none of
    // the switches above, which it never sees (TDD 8.8).
    if app::is_help_request(&argv) {
        #[cfg(windows)]
        platform::win32::attach_parent_console();
        print!("{}", app::usage_text());
        return glib::ExitCode::SUCCESS;
    }
    if app::is_version_request(&argv) {
        #[cfg(windows)]
        platform::win32::attach_parent_console();
        println!("{}", app::version_line());
        return glib::ExitCode::SUCCESS;
    }
    // A file pattern no shell expanded and that matches nothing (bash passes one through
    // unchanged; Windows' shells never expand) is not a file to create. The window that
    // opens says so (TDD 8.18, `app::argglob`); a terminal that launched it hears it too.
    for pattern in app::unmatched_file_patterns(&argv) {
        eprintln!("scribobulate: no files match {pattern}");
    }

    // Point GTK at the data staged inside the .app, when running from one. Must precede
    // GTK init, and precedes the renderer pin only because both are env writes and this
    // one reads no state. Inert outside a bundle, so `cargo run` and the suites are
    // unaffected. See src/platform/mac/bundle.rs for why a wrapper script was rejected.
    #[cfg(target_os = "macos")]
    platform::mac::bundle::configure_paths();

    // Force the GSK Cairo software renderer: no GL/GLES context, no GPU memory.
    // Must be set before GTK initialises (POLICY.md architecture rule).
    //
    // Ahead of `logging::init()` rather than after it, which is a weaker constraint
    // than it looks: the requirement is only "before GTK initialises", and logging
    // touches glib's log writer, never GTK or GSK. Moving it up buys a real thing —
    // the crash-forensics identity stamp *records* the active renderer, and a stamp
    // written before this line reported `(unset)` on every run, which is precisely
    // the sort of quietly-wrong field that gets believed in a post-mortem.
    std::env::set_var("GSK_RENDERER", "cairo");

    // Initialise logging next, so startup diagnostics (and any glib/GTK messages)
    // are captured. Single `RUST_LOG`-controlled sink; see support/src/logging.rs. This also
    // installs the crash-forensics kit (persistent log, breadcrumb ring, panic and
    // fatal-signal handlers), so everything below is covered by it.
    support::logging::init(handin::logging());

    // Keep AppKit from adding its own "Enter Full Screen" to the View menu, which already
    // has the application's Full Screen (TDD 7.30), and from stopping the launch with a
    // question after a crash. Must precede GTK init, which creates the NSApplication; after
    // logging, so a failure is heard.
    #[cfg(target_os = "macos")]
    platform::mac::fullscreenmenu::switch_off_what_we_do_ourselves();
    // Keep AppKit from turning a new window into a native tab of another, whose toolbar
    // GDK then stops delivering clicks to. Process-wide; must precede the first window.
    #[cfg(target_os = "macos")]
    platform::mac::tabbing::disallow_native_window_tabs();
    // The documents Finder starts this copy with come as an event, not as arguments, and a
    // launch that hands over to a running copy would lose them. Before GTK init, whose
    // NSApplication is the one that receives them here.
    #[cfg(target_os = "macos")]
    let argv = {
        let documents = platform::mac::launchevents::documents_of_this_start();
        app::with_documents(argv, &documents)
    };

    // Snapshot the user config dir before anything touches XDG_CONFIG_HOME.
    //
    // The real constraint is stronger than "config must be read first": **no GLib
    // read of the config dir may happen before the redirect below, or the XCompose
    // workaround breaks.** `g_get_user_config_dir()` caches its answer in a global
    // static forever on FIRST call, and GTK 4.6's compose table reads that same
    // global — so an early GLib read would cache the REAL dir and re-arm the crash
    // the redirect exists to prevent, while a late one resolves into the temp dir
    // and silently loses the user's config and theme overrides. There is no ordering
    // that gives both, which is why `config::user_config_dir` hand-rolls the lookup
    // from `std::env` instead. See its doc comment.
    let _ = config::config();

    // Route the SVG XInclude screen's refusals to the status bar (TDD 2.23c). Here, in
    // the application's own entry, rather than in `setup_app`: the integration suite
    // calls `setup_app` too, and a listener it installed would push notices onto
    // whichever test window happened to be active when a unit test refused an image.
    window::install_image_refusal_notice();

    // Windows: take the real Win32 window frame instead of GTK's client-side
    // decorations. Set here rather than in a launcher so the frame is the same however
    // the binary is started, exactly as `GSK_RENDERER` is. Must precede GTK init. See
    // `take_native_frame` for why, and why it MUST stay `cfg(windows)`.
    #[cfg(windows)]
    platform::win32::take_native_frame();
    platform::stay_behind_if_told();
    // No-op on non-unix targets: the GTK 4.6 compose-table crash this guards against
    // is reached through the X11 input-method path, and the workaround's mechanism
    // (redirecting `XDG_CONFIG_HOME` at a tree of symlinks) has no Windows analogue.
    // Nothing is lost by omitting it — the function already returns immediately on
    // GTK >= 4.12, and the Windows build is 4.22 (GTK4Rs/AP-3).
    #[cfg(unix)]
    workaround::workaround_gtk46_compose_crash();

    // `--new-instance` / `-n`: force a separate process instead of reusing the
    // running one (e.g. dev build alongside the installed app).  This MUST be
    // decided before the Application registers: g_application_run() forwards argv
    // to the existing primary instance *at registration*, which happens before any
    // activate/open/command-line handler runs — so a flag parsed there would simply
    // be forwarded and never spawn a new process (GTK4Rs/AP-17).  We therefore scan argv
    // ourselves, set NON_UNIQUE (same app-id, so icon/WM-class/settings identity is
    // unchanged — it just never does single-instance negotiation), and strip the
    // switch so the remaining args still flow into HANDLES_OPEN as file paths.
    // The decision itself is `app::new_instance_argv` — pure, and unit-tested there
    // rather than here, where the coverage gate cannot reach it.
    let (force_new, _) = app::new_instance_argv(argv.clone());
    // What GLib parses: every switch of ours taken out and a bare `--` resolved
    // (TDD 8.8), before either GLib or the macOS handoff sees argv. See `app::shape_argv`.
    #[cfg(not(windows))]
    let args = app::shape_argv(argv.clone());
    // Except on Windows, where GLib parses the process's REAL command line, not the
    // vector it is given, and keeps only that vector's COUNT: given fewer entries, it
    // drops the surplus from the front of the real line, so `-- -x.md` reached it as
    // `["--", "-x.md"]`. So it is given the unshaped argv, whose count matches, and
    // `ScribobulateApplication` shapes what GLib really parses (see `app/application.rs`).
    #[cfg(windows)]
    let args = raw_argv;

    let mut flags = ApplicationFlags::HANDLES_OPEN;
    if force_new {
        flags |= ApplicationFlags::NON_UNIQUE;
        app::this_is_a_separate_copy();
    }

    // A named instance's program name, `<program-name>-<instance-name>`, is the X11
    // window class its launcher's `StartupWMClass` names. Set before
    // `run_with_args`, which only sets it if unset, and before any window exists: a
    // window keeps the class it was created with. The default instance leaves GLib's.
    if let Some(program) = argv
        .first()
        .and_then(|program| sessions::name::program_name_for(program, sessions::current()))
    {
        glib::set_prgname(Some(program.as_str()));
    }

    let app_id = sessions::name::app_id_for(APP_ID, sessions::current());
    // A subclass for one vfunc, `local_command_line` (see `app/application.rs`); held as
    // a plain `Application` from here on.
    let app: Application = app::ScribobulateApplication::new(app_id.as_str(), flags).upcast();

    app::setup_app(&app);
    // After the lock `setup_app` takes at startup, and here rather than there: the
    // integration suite calls `setup_app` too, and must start no program.
    sessions::manager::on_start(app.upcast_ref(), session::tell_the_manager);
    // GTK 4.6 emits `query-end`, at which the unsaved work is written, only to an
    // application that registers with the session (TDD 22.21).
    #[cfg(target_os = "linux")]
    app.set_register_session(true);
    #[cfg(unix)]
    platform::session_end::wire(&app, window::close_for_the_system);

    // Beside a running copy, a separate one leaves the saved windows and their unsaved work
    // to it (TDD 8.5); alone, it restores and saves them like any launch. What is returned
    // tells the next separate copy that this one runs, so it lives to the end of `run`.
    let separate_copy = force_new.then(|| {
        #[cfg(target_os = "macos")]
        return session::lent::borrow_unless_beside_another(
            platform::mac::handoff::start_separate_copy,
        );
        #[cfg(not(target_os = "macos"))]
        return app::handoff::borrow_or_stand_beside(&app_id);
    });

    // On macOS the application-ID registration `run_with_args` performs below is
    // a no-op for UNIQUENESS: GIO negotiates that over a D-Bus session bus the
    // platform does not run, so every launch elects itself primary and TDD
    // §8.1/8.2 fail silently with two processes on one document — with no error
    // to catch, since "no peer found" and "no way to look" return the same value
    // (GTK4Rs/AP-157). `sessions::platform::mac` substitutes an equivalent
    // handoff and feeds it
    // into the very same `open`/`activate` handlers, so the behaviour below this
    // line is identical on both platforms.
    //
    // `--new-instance` opts out for exactly the reason it sets NON_UNIQUE: it
    // exists to run a dev build alongside the everyday one (TDD 8.5).
    //
    // The guard must outlive `run_with_args` — dropping it releases the lock and
    // unlinks the socket — so it goes to what keeps this copy's identity, which a session
    // saved under another name changes, and is given up at the end of `run`.
    //
    // AND NEVER WHEN argv CARRIES AN OPTION. The handoff sends its arguments to the primary,
    // which opens what it receives as documents, so an unrecognised switch became a file
    // named `--whatever` and the launching process exited 0 having printed nothing. GOption
    // must answer those, in THIS process, which is what skipping the election achieves —
    // and it is why the two platforms disagreed at all, since GIO parses options before it
    // forwards and Linux therefore never showed the defect.
    #[cfg(target_os = "macos")]
    if !force_new && !app::carries_option_argument(&args) {
        let args = args.get(1..).unwrap_or_default();
        match platform::mac::handoff::elect(&app, args) {
            None => {
                updater::platform::mac::update::launch_was_forwarded();
                return glib::ExitCode::SUCCESS;
            }
            Some(guard) => {
                app::rebind::answer_through(platform::mac::handoff::identity(&app, guard));
            }
        }
    }

    #[cfg(target_os = "macos")]
    platform::mac::update::once_a_window_is_built(&app, || {
        // A version that ends before its Manager has answered, or has been given up, gives
        // way to the previous one, which is kept until then (TDD 32.22).
        app::once_a_manager_serves(|| {
            updater::platform::mac::update::confirm_started();
            updater::platform::mac::update::clear_leftovers();
        });
    });
    #[cfg(target_os = "macos")]
    glib::idle_add_local_once(platform::mac::bundle::load_schemas);

    let code = app.run_with_args(&args);

    // What was answered for an update is answered: nothing takes it back from here.
    app::departed_for_update(code != glib::ExitCode::SUCCESS);
    // A name taken since the start is given up before the application is, whose own GLib has
    // released by now.
    #[cfg(not(target_os = "macos"))]
    app::rebind::answer_no_more();
    drop(app);
    sessions::lock::release();
    drop(separate_copy);
    #[cfg(target_os = "macos")]
    app::rebind::answer_no_more();
    code
}

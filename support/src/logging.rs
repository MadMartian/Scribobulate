//! Project-wide leveled logging.
//!
//! Single sink: the Rust `log` facade, rendered by `env_logger` and controlled at
//! runtime by `RUST_LOG`. glib/GTK's own diagnostics are bridged *into* that same
//! sink via a glib **writer** function, so application logs and GTK/glib messages
//! all flow through one configurable place. See POLICY.md (§Logging) and
//! ANTI-PATTERNS GTK4Rs/AP-18.
//!
//! Call-site convention — use the plain `log` macros and let `target` default to
//! the module path (free per-module filtering):
//!
//! ```ignore
//! log::error!("save failed: {e}");          // non-fatal; app continues
//! log::warn!("missing config, using default");
//! log::info!("opened {path}");
//! log::debug!("entering split mode");
//! log::trace!(target: "scribobulate::scroll", "project_scroll: …"); // hot path
//! ```
//!
//! - `error!` is **non-fatal** ("failed but continue"). For genuinely fatal cases
//!   use `panic!`/`expect` (programmer error — unwinds, runs `Drop`) or
//!   `std::process::exit` (controlled shutdown after logging). Do **not** use glib's
//!   `g_error!` in app code — it `abort()`s with no unwinding.
//! - Reserve `trace!` for per-frame / per-event hot paths; disabled levels do not
//!   format their arguments, so they cost a branch and nothing else.
//! - Do not prefix permanent logs with `[🐛DEBUG]` — the level and module target
//!   already convey origin and severity. That prefix is only for throwaway
//!   `eprintln!` during active debugging.
//!
//! Repeat collapse: every record passes through `logrepeat`'s `RepeatCollapse`
//! before it reaches the breadcrumb ring or the persistent log, so a run of
//! identical records costs the same handful of lines whether it repeats ten times
//! or a hundred million (TDD 21.13/21.14) — the first occurrence passes untouched,
//! repeats are reported only at bounded milestones (10, 100, 1000, …) and once more
//! with the true final count when the run breaks. The recorded case was a widget-
//! dispose loop emitting one `Gtk-WARNING` ~99 million times (4.2 GB in ~2 minutes).
//! Output *volume* is deliberately not capped with a pipe: a body that out-writes an
//! undrained pipe blocks, trading a real failure mode for a worse one; a genuinely
//! hung case is ended by `gtk_suite.rs`'s per-case wall-clock cap instead.
//!
//! Runtime control (one knob for the whole process, app + GTK):
//!
//! ```text
//! RUST_LOG=warn                              # default
//! RUST_LOG=info,scribobulate=debug           # app at debug, GTK at info
//! RUST_LOG=warn,scribobulate::scroll=trace   # just the scroll hot path
//! ```

use std::path::PathBuf;

use crate::forensics;
use crate::logrepeat;

/// What logging and crash reporting cannot know for themselves, which each program
/// hands to [`init`].
#[derive(Clone, Copy)]
pub struct Host {
    /// The commit the program was built from, for the identity block.
    pub commit: &'static str,
    /// The version of GTK that is running, not the one compiled against.
    pub gtk_runtime: fn() -> String,
    /// The version of the GTK binding the program was built with.
    pub gtk_crate: &'static str,
    /// The folder for the log and the crash reports. **Asked each time it is needed**,
    /// never remembered, so a program whose folder changes while it runs stays right.
    pub state_directory: fn() -> Option<PathBuf>,
    /// Whether a panic unwinding now is one a library will catch and turn into an
    /// error, which is logged rather than reported as a crash.
    pub contained_elsewhere: fn() -> bool,
    /// `(module path, name it is logged under)`: a record from that module or below it
    /// is filtered and written under the second name. The longest match wins.
    pub log_targets: &'static [(&'static str, &'static str)],
}

/// Known-benign GTK/GDK diagnostics that fire transiently during the FIRST layout /
/// surface-realization pass, originate inside GTK (not app code), and are
/// self-corrected — so they are noise at their native WARN/ERROR level. Matched by
/// substring and demoted to Debug in [`forward`]:
///
/// - `"sizes must be >= 0"` — the tail of GTK's single-line
///   `GtkGizmo 0x… (slider) reported min width -2, but sizes must be >= 0`: a
///   `GtkScrollbar` slider gizmo measuring a transient NEGATIVE min during the initial
///   measure pass (`SplitView::measure` → the always-on, `overlay_scrolling(false)`
///   preview scroller). One message, not two — matching this tail also suppresses the
///   `reported min width/height -2` head, which is why no separate substring is needed.
///   GTK clamps it to 0; there is no visual effect (verified). Not fixable app-side
///   (theme/GTK internal). Observed 4× at startup (width and height, both scrollers).
/// - `"GDK_IS_MONITOR"` — `gdk_monitor_get_geometry` called with a NULL monitor
///   while a surface is realized before it is assigned to a monitor (real
///   compositors only; never under Xvfb). GDK falls back; benign.
/// - `"Unable to connect to the accessibility bus"` — GTK unconditionally tries to
///   connect to the AT-SPI accessibility bus at startup; when no accessibility bus is
///   running (no screen reader / `at-spi-bus-launcher` active — the normal state on a
///   plain session) the connection fails and GTK logs this at ERROR. It is pure noise:
///   the app runs fully, only screen-reader integration is unavailable, and nothing is
///   using it. It CANNOT mask a real a11y failure for an AT user — a running screen
///   reader has the bus up, so those sessions never emit this message; only non-a11y
///   sessions see it. Demoting keeps a scary-looking ERROR off a default startup log.
///
/// Deliberately NARROW substrings so only these known transients are demoted —
/// every other GTK warning/critical still reaches WARN/ERROR.
fn is_benign_gtk_startup_noise(message: &str) -> bool {
    message.contains("sizes must be >= 0")
        || message.contains("GDK_IS_MONITOR")
        || message.contains("Unable to connect to the accessibility bus")
}

/// glib → native `log::Level` mapping. glib's own floor is Debug, one level below
/// `log`'s floor of Trace, so Debug maps down to Trace rather than losing a level.
fn native_level(level: glib::LogLevel) -> log::Level {
    match level {
        glib::LogLevel::Error | glib::LogLevel::Critical => log::Level::Error,
        glib::LogLevel::Warning => log::Level::Warn,
        glib::LogLevel::Message | glib::LogLevel::Info => log::Level::Info,
        glib::LogLevel::Debug => log::Level::Trace,
    }
}

/// The process-wide collapse state for this bridge — see `logrepeat` for why one
/// `Mutex`-guarded decision core, shared with `gtk_log_harness`, is enough to make
/// a flood of identical GTK/glib diagnostics bounded here (TDD 21.14).
static COLLAPSE: logrepeat::RepeatCollapse<glib::LogLevel> = logrepeat::RepeatCollapse::new();

/// Dispatch one already-decided message to display + forensics, exactly as the
/// pre-collapse bridge always did for a single, non-repeating record. The SAME
/// function handles a genuine first occurrence, a milestone summary and a
/// run's closing summary — the benign-noise check and its forensic-bypass
/// demotion apply identically to all three, because a milestone/closing
/// summary always embeds the original message text (`logrepeat::
/// repeat_summary`), so the substring check still recognises a demoted GTK
/// transient inside its own summary line.
fn emit(native: log::Level, domain: &str, message: &str) {
    if is_benign_gtk_startup_noise(message) {
        // GTK-internal transients during early layout / surface realization — caused by
        // GTK/the theme, not app code, and self-corrected — so they are pure startup
        // noise at their native WARN/ERROR level. Demote to Debug so a default
        // `RUST_LOG=warn` doesn't surface them; `RUST_LOG=debug` still does.
        log::log!(target: domain, log::Level::Debug, "{message}");
        // …but the demotion is a DISPLAY decision, and the forensic record must not
        // inherit it (TDD 21.5). The only context either 2026-07-29 crash left behind
        // was exactly this class of message, so record it at its native level with
        // the threshold bypassed. This is the sole call site of that bypass, and the
        // demotion above is the sole reason one exists.
        forensics::record_demoted_diagnostic(native, domain, message);
    } else {
        log::log!(target: domain, native, "{message}");
    }
}

/// Forward one glib structured-log record into the Rust `log` crate.
///
/// glib routes all logging — legacy *and* structured (e.g. `Gtk-CRITICAL`) — through
/// the single writer func, which is why we bridge here rather than via
/// `log_set_default_handler` (that misses structured records — gtk4-rs #1957).
///
/// Collapses a run of identical `(level, domain, message)` records through
/// [`COLLAPSE`] before dispatching (TDD 21.14) — see `logrepeat` for the full
/// design. A record whose level `RUST_LOG` would not admit at all is skipped
/// before that: `log::log!` would already no-op it below, so tracking it would
/// only cost a lock for no observable effect, and — the reason this is a
/// decision rather than free efficiency — it keeps a below-threshold level
/// (chiefly glib Debug, mapped to `log::Level::Trace`) from ever contributing a
/// milestone or closing summary that display something nothing would otherwise
/// have shown.
fn forward(level: glib::LogLevel, fields: &[glib::LogField<'_>]) -> glib::LogWriterOutput {
    let (domain, message) = logrepeat::extract_domain_message(fields);
    let native = native_level(level);

    if !log::log_enabled!(target: &domain, native) {
        return glib::LogWriterOutput::Handled;
    }

    let outcome = COLLAPSE.record(logrepeat::Key::new(level, domain.clone(), message.clone()));
    if let Some(closed) = outcome.closed {
        emit(
            native_level(closed.key.level),
            &closed.key.domain,
            &logrepeat::repeat_summary(&closed.key.domain, &closed.key.message, closed.count),
        );
    }
    match outcome.action {
        logrepeat::Action::First => emit(native, &domain, &message),
        logrepeat::Action::Milestone(count) => emit(
            native,
            &domain,
            &logrepeat::repeat_summary(&domain, &message, count),
        ),
        logrepeat::Action::Suppressed => {}
    }
    glib::LogWriterOutput::Handled
}

/// Initialise logging. Call **once**, first thing in `main()`, before any GTK call
/// so startup diagnostics are captured.
///
/// The Rust `log` backend stays the single sink and `RUST_LOG` still controls
/// stderr exactly as it did; what changed is that the registered logger is
/// [`crate::forensics`]'s wrapper around `env_logger`, which additionally records
/// every `info`-or-worse record into the persistent log and the breadcrumb ring the
/// crash handler reads. `env_logger`'s own `init()` is therefore not used — it
/// registers itself, and there can be only one global logger.
pub fn init(host: Host) {
    let inner = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .format_timestamp_millis()
        .build();
    // Records reach a logger only if the global max level admits them, so this must
    // be at least the recording threshold — `RUST_LOG=warn` would otherwise filter
    // out the very lifecycle records the ring exists to hold.
    let max_level = forensics::sink::ForensicSink::recording_filter(inner.filter());
    let sink = forensics::install(inner, &host);
    if log::set_logger(sink).is_ok() {
        log::set_max_level(max_level);
    }

    // Funnel all glib/GTK output into that sink. The writer func is the single
    // chokepoint and can be set exactly once (it panics on a second call), so this
    // must run once. NEVER also register `glib::GlibLogger`: it bridges the opposite
    // direction (log → glib), and combining the two recurses to a stack overflow
    // (GTK4Rs/AP-18). The crash-forensics kit adds no glib sink of its own for the same
    // reason — it sits behind the Rust `log` facade, downstream of this bridge, so
    // GTK diagnostics become breadcrumbs by flowing through the one existing route.
    glib::log_set_writer_func(forward);

    // Announce a report left by a previous crash. After the logger is registered,
    // because the announcement is itself a log record (TDD 21.9).
    forensics::announce_previous_crash(host.state_directory);
}

#[cfg(test)]
mod tests {
    use super::{forward, is_benign_gtk_startup_noise};

    /// End-to-end through the real bridge function (not just `logrepeat`'s pure
    /// core): a flood of identical synthetic glib records collapses to the first
    /// occurrence plus the one milestone a 25-record run crosses (10), never the
    /// raw 25. `logrepeat`'s own test module covers the decision exhaustively;
    /// this exists to prove the wiring — field extraction, the collapse call, the
    /// emit dispatch — actually connects, not to re-derive the decision itself.
    ///
    /// Safe to run alongside every other test in this binary: nothing else in the
    /// tree calls `forward` or touches `COLLAPSE`, and the message text is unique
    /// enough that no other test's log output could be mistaken for it.
    #[test]
    fn forward_collapses_a_flood_to_the_first_occurrence_plus_its_milestones() {
        use glib::gstr;

        let cap = crate::testlog::capture(); // also raises the global max level to Trace
        let fields = |msg: &str| {
            vec![
                glib::LogField::new(gstr!("GLIB_DOMAIN"), b"LogRepeatTest"),
                glib::LogField::new(gstr!("MESSAGE"), msg.as_bytes()),
            ]
        };
        let msg = "forward() flood probe 9c21";
        for _ in 0..25 {
            forward(glib::LogLevel::Warning, &fields(msg));
        }

        let matching: Vec<_> = cap
            .records()
            .into_iter()
            .filter(|r| r.message.contains("forward() flood probe 9c21"))
            .collect();
        assert_eq!(
            matching.len(),
            2,
            "25 identical records must collapse to the first occurrence plus the one \
             milestone (10) it crosses, never the raw 25: {matching:?}"
        );
        assert!(
            matching[0].message.ends_with(msg),
            "the first occurrence must be verbatim: {:?}",
            matching[0].message
        );
        assert!(
            matching[1].message.contains("repeated 10 times"),
            "the second must be the milestone summary: {:?}",
            matching[1].message
        );
    }

    #[test]
    fn demotes_only_the_known_benign_gtk_startup_transients() {
        // The three pinned transients demote to Debug (kept off a default startup log).
        assert!(is_benign_gtk_startup_noise(
            "GtkGizmo 0x1 (slider) reported min width -2, but sizes must be >= 0"
        ));
        assert!(is_benign_gtk_startup_noise(
            "gdk_monitor_get_geometry: assertion 'GDK_IS_MONITOR (monitor)' failed"
        ));
        assert!(is_benign_gtk_startup_noise(
            "Unable to connect to the accessibility bus at 'unix:path=/run/user/1000/at-spi/bus_0'"
        ));
        // A real app error must NOT be demoted.
        assert!(!is_benign_gtk_startup_noise(
            "Trying to snapshot ScribTableWidget without a current allocation"
        ));
        assert!(!is_benign_gtk_startup_noise("could not open file"));
    }
}

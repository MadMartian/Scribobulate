//! Application-level module: command descriptor tables, menu mnemonics, the
//! per-window menubar builder, file-opening/live-reload wiring, and the
//! `GApplication` setup. Split out of the former monolithic `app.rs` so each
//! concern lives in a focused, independently-reviewable file (POLICY.md code-style
//! file-size guidance). The crate-level API other modules already depend on
//! (`crate::app::X`) is re-exported below unchanged, so the split is internal.

mod appactions;
mod application;
mod argglob;
pub(crate) mod coldstart;
mod commands;
#[cfg(any(windows, target_os = "linux"))]
pub(crate) mod handoff;
pub(crate) mod managerlink;
mod menubar;
mod mnemonics;
mod open;
mod openbatch;
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use openbatch::open_interactively_for_test;
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use openbatch::BATCHES_BUILT;
mod openselection;
pub(crate) mod rebind;
mod sessionsaveas;
mod sessionsmanage;
pub(crate) mod sessionsmenu;
mod setup;
mod shortcuts;
pub(crate) mod spellmenu;
mod startfront;
mod update;
mod updatefailed;
mod updatenotice;
pub(crate) use managerlink::this_is_a_separate_copy;
mod updateclose;
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use appactions::add_preview_theme_action;
#[cfg(test)]
pub(crate) use commands::command_names;
pub(crate) use sessionsmenu::{
    give_up_new as give_up_new_session, is_being_cleared_by_new,
    watch_menu_bar as refresh_sessions_on_menu_use,
};

pub(crate) use commands::{
    accel_hint, command_label, heading_command, heading_label, inline_cmd, shortcut_for,
    tooltip_with_accel, Cmd, FmtCmd, EDITOR_KEYS, EDIT_CMDS, FILE_CMDS, FOCUS_HERE_TOOLBAR,
    FORMAT_CMDS, INLINE_ACCEL_CMDS, TBTN_SECTION_COUNT, TBTN_SECTION_IDS, VIEW_CMDS, WELCOME,
};
pub(crate) use commands::{
    toolbar_section_action, toolbar_toggles, ToolbarToggle, TOOLBAR_SHOW_ACTION,
};
pub(crate) use menubar::{
    build_menubar, build_reading_theme_toolbar_menu, defer_live_menu_mutation,
    update_focus_menu_label, update_format_menu_labels, AnnotateItem, ANNOTATE_SUBMENU, FOCUS_HERE,
};
#[cfg(target_os = "macos")]
pub(crate) use menubar::{build_top_level_menus, TopLevelMenus};
pub(crate) use mnemonics::{access_markup, access_shortcut, escape_mnemonic, mnem};
pub(crate) use open::{
    attach_file_backing, dialog_dir_for, find_open_tab_for_path, focus_tab, last_dialog_dir,
    remember_dialog_dir, LAST_DIALOG_DIR,
};
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use setup::register_accelerators;
pub(crate) use setup::setup_app;
pub(crate) use setup::{re_render_all_windows, reload_theme_css};
pub(crate) use shortcuts::make_shortcuts_window;
pub(crate) use startfront::take_chosen;

pub(crate) use application::ScribobulateApplication;
#[cfg(target_os = "macos")]
pub(crate) use update::once_a_manager_serves;
pub(crate) use updateclose::{
    departed as departed_for_update, quit_called_off, reader_quits, system_is_closing,
};
pub(crate) use updatefailed::{remember as remember_failed_update, update_failed_argv};
#[cfg(target_os = "macos")]
pub(crate) use updatefailed::{
    report as report_failed_update, still_to_tell as failed_update_to_tell,
};
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use updatenotice::Step;
pub(crate) use updatenotice::{Answer, Notice};

/// The `--new-instance` / `-n` decision, and the argv it leaves behind.
///
/// Pure, and extracted for that reason: it is the whole of a decision with a
/// recorded past failure (GTK4Rs/AP-17 — a uniqueness flag parsed after
/// `g_application_register()` is parsed in the wrong process, so it is forwarded and
/// never spawns anything), and it sat inline in `run()`, which the coverage gate
/// cannot see. The caller does the two GTK-shaped things — set `NON_UNIQUE`, hand the
/// remaining arguments to `run_with_args` — and takes no decision of its own.
///
/// Both spellings are stripped whether or not either was found, so the arguments that
/// reach `HANDLES_OPEN` are file paths and nothing else.
///
/// Only arguments before a bare `--` are switches: `scribobulate -- -n` opens a file
/// named `-n`, as TDD 8.8 requires of every switch.
pub(crate) fn new_instance_argv(args: Vec<String>) -> (bool, Vec<String>) {
    let is_flag = |a: &str| a == "--new-instance" || a == "-n";
    let mut force_new = false;
    let mut rest = Vec::with_capacity(args.len());
    let mut past_separator = false;
    for (index, arg) in args.into_iter().enumerate() {
        if index > 0 && !past_separator {
            if arg == END_OF_OPTIONS {
                past_separator = true;
            } else if is_flag(&arg) {
                force_new = true;
                continue;
            }
        }
        rest.push(arg);
    }
    (force_new, rest)
}

/// The bare argument that ends option parsing (POSIX).
const END_OF_OPTIONS: &str = "--";

/// Resolve a bare `--` here, so neither GLib nor the macOS handoff ever sees one.
///
/// GLib's option parser keeps a `--` in the argv it hands `open` whenever a later
/// argument starts with `-` (`glib/goption.c`, the `separator_pos` clear, unchanged from
/// 2.72 through 2.90), so `scribobulate -- --help` opened `--` and `--help`; the macOS
/// single-instance handoff never parses at all and forwarded `--` as a file. Dropping the
/// `--` alone is not enough: the operand after it would then be parsed as an unknown
/// option and refused. So an operand after it that starts with `-` is spelled `./<name>`
/// (with the platform's separator),
/// which the parser leaves alone and `g_file_new_for_commandline_arg` resolves against
/// the working directory, as it does any relative name. A lone `-` is already an operand
/// to the parser and stays as it is. Everything before the `--` is untouched.
pub(crate) fn end_of_options_argv(args: Vec<String>) -> Vec<String> {
    let Some(separator) = args
        .iter()
        .skip(1)
        .position(|a| a == END_OF_OPTIONS)
        .map(|offset| offset + 1)
    else {
        return args;
    };
    let mut rest = args;
    let operands = rest.split_off(separator + 1);
    rest.pop();
    rest.extend(operands.into_iter().map(|operand| {
        if operand.starts_with('-') && operand != "-" {
            std::path::Path::new(".")
                .join(&operand)
                .to_string_lossy()
                .into_owned()
        } else {
            operand
        }
    }));
    rest
}

/// `args` with `documents` behind them, as if they had been named there. macOS says in an
/// event, not in argv, what Finder started this copy with (`platform::mac::launchevents`).
/// They are absolute, so none can be taken for an option.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn with_documents(
    mut args: Vec<String>,
    documents: &[std::path::PathBuf],
) -> Vec<String> {
    let named = documents.iter().map(|p| p.to_string_lossy().into_owned());
    args.extend(named);
    args
}

/// The argv GLib parses: `instance::instance_argv`'s strip, then
/// [`new_instance_argv`]'s and [`update_failed_argv`]'s, then [`end_of_options_argv`], then
/// the file patterns no shell expanded (`argglob`). The one owner of that
/// shaping. `run()` applies it before `run_with_args`, and
/// `ScribobulateApplication`'s `local_command_line` applies it again to what GLib
/// actually parses, which on Windows is the real command line rather than what
/// `run()` passed (see `application.rs`).
///
/// Idempotent, so applying it twice, as Linux and macOS do, changes nothing: every
/// switch it strips is gone, no bare `--` survives, and a dash-led operand after one
/// is now spelled `./<name>`. A refused `--instance` is left in place. `run()` has
/// already refused the launch, so GLib never parses it.
pub(crate) fn shape_argv(args: Vec<String>) -> Vec<String> {
    let args = match crate::instance::instance_argv(args.clone()) {
        Ok((_, rest)) => rest,
        Err(_) => args,
    };
    let (_, args) = new_instance_argv(args);
    let (_, args) = update_failed_argv(args);
    argglob::expand_operands(end_of_options_argv(args)).0
}

/// The file patterns on this command line that match nothing (TDD 8.18). [`shape_argv`]
/// keeps them, for the window to report; this is what the launch prints about them.
pub(crate) fn unmatched_file_patterns(args: &[String]) -> Vec<String> {
    let args = match crate::instance::instance_argv(args.to_vec()) {
        Ok((_, rest)) => rest,
        Err(_) => args.to_vec(),
    };
    let (_, args) = new_instance_argv(args);
    let (_, args) = update_failed_argv(args);
    argglob::expand_operands(end_of_options_argv(args)).1
}

/// Does argv carry an argument shaped like an option?
///
/// **This is the whole fix for a `--` switch being opened as a document.** On macOS the
/// single-instance substitute forwards its arguments to a running primary, which treats
/// what it receives as file paths — so `scribobulate --help` against a running instance
/// asked that instance to open a document named `--help`, and the launching process exited
/// 0 having printed nothing. The reporter saw a switch silently do nothing; the primary saw
/// a file it could not open. Linux never showed it, because GIO parses options before it
/// forwards, so the two platforms disagreed about what an argument even IS.
///
/// So: if anything option-shaped is present, the caller must NOT forward and must let
/// GOption answer in this process — where `--help` prints help and an unknown option is
/// refused, identically on every platform.
///
/// The rules are POSIX's, not ours: a bare `--` ends option parsing (everything after it is
/// a path, however it is spelled), and a lone `-` is a path, not an option. Both matter to
/// anyone whose document is genuinely called `--help`, who can still open it as
/// `scribobulate -- --help`.
///
/// Deliberately NOT `#[cfg(target_os = "macos")]` even though the handoff is: the decision is
/// about argv, not about a platform, and cfg-ing it would take its tests out of the build on
/// every other machine — which POLICY forbids for exactly the reason that a deleted test and
/// a passing one are indistinguishable. The allow is therefore scoped to the platforms with
/// no production caller, and the tests below still run everywhere.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn carries_option_argument(args: &[String]) -> bool {
    args.iter()
        .skip(1)
        .take_while(|a| a.as_str() != "--")
        .any(|a| a.starts_with('-') && a.as_str() != "-")
}

/// Is this a `--version` / `-V` invocation?
pub(crate) fn is_version_request(args: &[String]) -> bool {
    args.iter()
        .skip(1)
        .take_while(|a| a.as_str() != "--")
        .any(|a| a == "--version" || a == "-V")
}

/// What `--version` prints: the name a user typed and the version they have.
///
/// Pure so the format is asserted without running the binary, and taken from Cargo rather
/// than restated, so it cannot drift from the package it describes.
pub(crate) fn version_line() -> String {
    format!("scribobulate {}", updater::VERSION_SHOWN)
}

/// Is this a `--help` / `-h` / `-?` invocation? GLib's other `--help-*` switches are not:
/// they still reach GOption, which owns them.
pub(crate) fn is_help_request(args: &[String]) -> bool {
    args.iter()
        .skip(1)
        .take_while(|a| a.as_str() != "--")
        .any(|a| matches!(a.as_str(), "--help" | "-h" | "-?"))
}

/// What `--help` prints: what the app takes on its command line. GLib's own help lists
/// none of it, because each of these switches is answered before GLib parses argv.
pub(crate) fn usage_text() -> String {
    format!(
        "Usage:\n  scribobulate [OPTION…] [FILE…]\n\n\
         Open Markdown files. A FILE may be a pattern such as *.md. A second launch opens its\n\
         files in the Scribobulate already running.\n\n\
         Options:\n\
         \x20 -n, --new-instance       Start a separate Scribobulate instead of using the running one\n\
         \x20 {switch} NAME          Use the instance called NAME, with its own windows and saved state\n\
         \x20 -V, --version            Print the version and exit\n\
         \x20 -h, --help               Print this help and exit\n\
         \x20 --help-gapplication      Show the toolkit's application options\n\
         \x20 --                       End the options; a FILE after it may begin with a dash\n",
        switch = crate::instance::SWITCH,
    )
}

#[cfg(test)]
mod option_argument_tests {
    use super::{
        carries_option_argument, is_help_request, is_version_request, usage_text, version_line,
    };

    fn argv(rest: &[&str]) -> Vec<String> {
        std::iter::once("scribobulate")
            .chain(rest.iter().copied())
            .map(String::from)
            .collect()
    }

    /// The reported defect: a switch must never look like a document.
    ///
    /// Mutation check: dropping the `starts_with('-')` test makes every one of these false.
    #[test]
    fn an_option_shaped_argument_is_recognised_as_one() {
        for a in [
            "--help",
            "--version",
            "--nonsense",
            "-h",
            "-n",
            "--gtk-debug=all",
        ] {
            assert!(carries_option_argument(&argv(&[a])), "{a} reads as a path");
        }
    }

    /// argv[0] is the program, not an argument — and a program invoked by a path beginning
    /// with a dash would otherwise make every launch look like an option.
    #[test]
    fn the_program_name_is_not_an_argument() {
        assert!(!carries_option_argument(&["-weird-name".into()]));
    }

    /// POSIX, and the escape hatch for a document genuinely named like a switch.
    ///
    /// Mutation check: removing the `take_while` makes both of these true, which would
    /// leave no way to open such a file at all.
    #[test]
    fn a_bare_double_dash_ends_option_parsing() {
        assert!(!carries_option_argument(&argv(&["--", "--help"])));
        assert!(!carries_option_argument(&argv(&["--", "-n"])));
        assert!(!is_version_request(&argv(&["--", "--version"])));
    }

    /// A lone `-` is a filename by convention, not an option.
    #[test]
    fn a_lone_dash_is_a_path() {
        assert!(!carries_option_argument(&argv(&["-"])));
    }

    #[test]
    fn ordinary_paths_carry_no_option() {
        assert!(!carries_option_argument(&argv(&["notes.md", "a/b.md"])));
        assert!(!carries_option_argument(&argv(&[])));
    }

    #[test]
    fn version_is_recognised_in_both_spellings_and_nowhere_else() {
        assert!(is_version_request(&argv(&["--version"])));
        assert!(is_version_request(&argv(&["-V"])));
        assert!(!is_version_request(&argv(&["--versionx"])));
        assert!(!is_version_request(&argv(&["-v"])), "-v is not --version");
        assert!(!is_version_request(&argv(&["notes.md"])));
    }

    #[test]
    fn help_is_recognised_in_its_spellings_and_leaves_glibs_help_family_alone() {
        for a in ["--help", "-h", "-?"] {
            assert!(is_help_request(&argv(&[a])), "{a}");
        }
        for a in ["--help-all", "--help-gapplication", "--helpx", "notes.md"] {
            assert!(!is_help_request(&argv(&[a])), "{a}");
        }
        assert!(
            !is_help_request(&argv(&["--", "--help"])),
            "after -- it is a file"
        );
    }

    /// The help names every switch the app answers itself, so it cannot fall behind them
    /// the way GLib's default help did. `--probe-startup` is a packaging probe, not a
    /// user's option, and stays out.
    #[test]
    fn the_usage_names_every_option_a_user_can_pass() {
        let usage = usage_text();
        for opt in [
            "[FILE…]",
            "-n, --new-instance",
            crate::instance::SWITCH,
            "-V, --version",
            "-h, --help",
            "  --  ",
        ] {
            assert!(usage.contains(opt), "usage omits {opt}:\n{usage}");
        }
        assert!(!usage.contains("--probe-startup"));
    }

    /// The version string is taken from Cargo, never restated.
    #[test]
    fn the_version_line_names_the_package_version() {
        let line = version_line();
        assert!(line.starts_with("scribobulate "), "{line}");
        assert!(line.contains(env!("CARGO_PKG_VERSION")), "{line}");
        // Not in a rehearsal's pipeline run either: `updater` has its test hooks here, and a
        // build with those is never marked. `check-rehearsal` reads the packaged one.
        assert!(!line.contains("rehearsal"), "{line}");
    }

    /// Every option this binary answers itself must be option-shaped, or it would be routed
    /// to the primary as a filename instead of reaching the parser. GTK's own `--help*`
    /// family is deliberately absent: GOption owns those, and restating them here would be a
    /// second copy of somebody else's table.
    #[test]
    fn every_own_option_is_option_shaped() {
        for opt in [
            "--new-instance",
            "-n",
            "--probe-startup",
            "--update-failed=failed",
            "--version",
            "-V",
        ] {
            assert!(
                carries_option_argument(&argv(&[opt])),
                "{opt} would never reach the parser"
            );
        }
    }
}

// Asked by the updater of a copy it is about to install, so the strings are its.
pub(crate) use updater::{STARTUP_PROBE_MARKER, STARTUP_PROBE_SWITCH};

/// Is this a `--probe-startup` invocation?
///
/// WHAT REACHING THIS PROVES, which is the whole reason the flag exists: dyld binds every
/// `LC_LOAD_DYLIB` in the graph BEFORE `main()` runs, so a process that gets far enough to
/// answer this question has already resolved its entire library closure. The macOS
/// packaging gate uses that: it launches the bundled binary with the Homebrew prefix made
/// unreadable, and a bundle that still depends on Homebrew dies in dyld without ever
/// reaching here. Silence is a failure; the marker is the pass.
///
/// WHAT IT DOES NOT PROVE: anything `dlopen`ed later — gdk-pixbuf loaders, GIO modules,
/// GSettings schemas — is not in the static graph and is not exercised by this. Those need
/// their own assertions, and a probe that returns 0 must not be read as "the bundle is
/// complete".
///
/// Pure, and unit-tested here rather than at the call site, for the reason
/// `new_instance_argv` above is: the coverage gate cannot reach `lib.rs`.
pub(crate) fn is_startup_probe(args: &[String]) -> bool {
    args.iter().any(|a| a == STARTUP_PROBE_SWITCH)
}

#[cfg(test)]
mod startup_probe_tests {
    use super::{is_startup_probe, STARTUP_PROBE_MARKER};

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn the_flag_is_recognised_only_in_its_exact_spelling() {
        assert!(is_startup_probe(&argv(&[
            "scribobulate",
            "--probe-startup"
        ])));
        assert!(is_startup_probe(&argv(&[
            "scribobulate",
            "a.md",
            "--probe-startup"
        ])));
        // NEAR MISSES MUST NOT TRIGGER IT. A document legitimately named
        // `--probe-startup.md`, or a prefix of the flag, would otherwise make an
        // ordinary launch exit silently instead of opening anything.
        for near in ["--probe", "--probe-startup.md", "probe-startup", "-p"] {
            assert!(
                !is_startup_probe(&argv(&["scribobulate", near])),
                "{near} must not be read as the probe flag"
            );
        }
        assert!(!is_startup_probe(&argv(&["scribobulate", "a.md"])));
    }

    /// The marker is an interface, so its SHAPE is asserted, not just its presence.
    /// A gate greps for it on one line; an empty or multi-line value would break that
    /// silently on the packaging seat rather than here.
    #[test]
    fn the_marker_is_a_single_nonempty_ascii_line() {
        assert!(!STARTUP_PROBE_MARKER.is_empty());
        assert!(!STARTUP_PROBE_MARKER.contains('\n'));
        assert!(STARTUP_PROBE_MARKER.is_ascii());
    }
}

#[cfg(test)]
mod new_instance_tests {
    use super::new_instance_argv;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn both_spellings_are_recognised_and_stripped() {
        for flag in ["--new-instance", "-n"] {
            let (force_new, rest) = new_instance_argv(argv(&["scribobulate", flag, "a.md"]));
            assert!(force_new, "{flag} must force a new instance");
            assert_eq!(rest, argv(&["scribobulate", "a.md"]));
        }
    }

    #[test]
    fn an_absent_flag_leaves_the_arguments_untouched() {
        let (force_new, rest) = new_instance_argv(argv(&["scribobulate", "a.md", "b.md"]));
        assert!(!force_new);
        assert_eq!(rest, argv(&["scribobulate", "a.md", "b.md"]));
    }

    /// A repeat, and a filename that merely CONTAINS a spelling, are both handled —
    /// the match is on the whole argument, so `-notes.md` is a file.
    #[test]
    fn matching_is_on_the_whole_argument_and_survives_repeats() {
        let (force_new, rest) = new_instance_argv(argv(&[
            "scribobulate",
            "-n",
            "-notes.md",
            "--new-instance",
            "--new-instance-x",
        ]));
        assert!(force_new);
        assert_eq!(
            rest,
            argv(&["scribobulate", "-notes.md", "--new-instance-x"])
        );
    }

    #[test]
    fn a_switch_after_the_separator_is_a_file() {
        let (force_new, rest) = new_instance_argv(argv(&["scribobulate", "--", "-n"]));
        assert!(!force_new, "-n after -- names a file");
        assert_eq!(rest, argv(&["scribobulate", "--", "-n"]));
        let (force_new, rest) = new_instance_argv(argv(&["scribobulate", "-n", "--", "a.md"]));
        assert!(force_new, "-n before -- is still the switch");
        assert_eq!(rest, argv(&["scribobulate", "--", "a.md"]));
    }
}

#[cfg(test)]
mod end_of_options_tests {
    use super::end_of_options_argv;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    fn shaped(rest: &[&str]) -> Vec<String> {
        end_of_options_argv(argv(&[&["scribobulate"], rest].concat()))
    }

    fn in_cwd(name: &str) -> String {
        std::path::Path::new(".")
            .join(name)
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn the_separator_is_dropped_before_a_plain_name() {
        assert_eq!(
            shaped(&["--", "file.md"]),
            argv(&["scribobulate", "file.md"])
        );
    }

    #[test]
    fn a_dash_led_operand_after_it_is_spelled_as_a_relative_path() {
        for name in ["-x.md", "--help", "-n", "--"] {
            assert_eq!(
                shaped(&["--", name]),
                vec!["scribobulate".to_owned(), in_cwd(name)],
                "{name}"
            );
        }
    }

    #[test]
    fn a_lone_dash_stays_itself() {
        assert_eq!(shaped(&["--", "-"]), argv(&["scribobulate", "-"]));
    }

    #[test]
    fn a_separator_alone_leaves_no_operand() {
        assert_eq!(shaped(&["--"]), argv(&["scribobulate"]));
    }

    #[test]
    fn arguments_before_it_and_argv_without_it_are_untouched() {
        assert_eq!(
            shaped(&["--help", "a.md", "--", "-b.md"]),
            vec![
                "scribobulate".to_owned(),
                "--help".to_owned(),
                "a.md".to_owned(),
                in_cwd("-b.md")
            ]
        );
        assert_eq!(
            shaped(&["-x", "a.md"]),
            argv(&["scribobulate", "-x", "a.md"])
        );
    }

    /// argv[0] is the program, never the separator.
    #[test]
    fn the_program_name_is_never_examined() {
        assert_eq!(end_of_options_argv(argv(&["--"])), argv(&["--"]));
    }
}

#[cfg(test)]
mod shape_argv_tests {
    use super::shape_argv;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    fn shaped(rest: &[&str]) -> Vec<String> {
        shape_argv(argv(&[&["scribobulate"], rest].concat()))
    }

    fn in_cwd(name: &str) -> String {
        std::path::Path::new(".")
            .join(name)
            .to_string_lossy()
            .into_owned()
    }

    /// Each switch of ours is stripped wherever it stands before a `--`. On Windows
    /// these reached GLib unshaped, so the ones after a file were refused (TDD 8.5,
    /// 8.9).
    #[test]
    fn our_switches_are_stripped_after_a_file_as_well_as_before_it() {
        for rest in [
            &["-n", "file.md"][..],
            &["file.md", "-n"],
            &["file.md", "--new-instance"],
            &["file.md", "--instance", "Work"],
            &["--instance", "Work", "file.md"],
            &["file.md", "--instance=Work"],
            &["--instance", "Work", "-n", "file.md"],
        ] {
            assert_eq!(shaped(rest), argv(&["scribobulate", "file.md"]), "{rest:?}");
        }
    }

    /// TDD 8.8: the separator never survives, and a dash-led operand after it is a path.
    #[test]
    fn the_separator_is_resolved() {
        assert_eq!(
            shaped(&["--", "-x.md"]),
            vec!["scribobulate".to_owned(), in_cwd("-x.md")]
        );
        assert_eq!(
            shaped(&["--", "--help", "-x.md"]),
            vec!["scribobulate".to_owned(), in_cwd("--help"), in_cwd("-x.md")]
        );
        assert_eq!(
            shaped(&["--", "file.md"]),
            argv(&["scribobulate", "file.md"])
        );
    }

    /// Switches after the separator are file names, not switches.
    #[test]
    fn our_switches_after_the_separator_are_files() {
        assert_eq!(
            shaped(&["--", "-n", "--instance", "Work"]),
            vec![
                "scribobulate".to_owned(),
                in_cwd("-n"),
                in_cwd("--instance"),
                "Work".to_owned()
            ]
        );
    }

    /// GLib's own switches are left for GLib to answer or refuse.
    #[test]
    fn other_switches_are_left_for_glib() {
        for rest in [
            &["--help"][..],
            &["-x.md"],
            &["--version"],
            &["file.md", "--nonsense"],
        ] {
            let mut expected = argv(&["scribobulate"]);
            expected.extend(argv(rest));
            assert_eq!(shaped(rest), expected, "{rest:?}");
        }
    }

    /// A refused `--instance` is left in place rather than half-stripped; `run()` has
    /// already ended the launch.
    #[test]
    fn a_refused_instance_switch_is_left_in_place() {
        assert_eq!(
            shaped(&["file.md", "--instance"]),
            argv(&["scribobulate", "file.md", "--instance"])
        );
    }

    /// Linux and macOS shape in `run()` and again in `local_command_line`; the second
    /// pass must change nothing, or those platforms change behaviour.
    #[test]
    fn shaping_is_idempotent() {
        let corpus: &[&[&str]] = &[
            &[],
            &["file.md"],
            &["-n", "file.md"],
            &["file.md", "-n"],
            &["file.md", "--instance", "Work"],
            &["--instance=Work", "-n", "a.md", "b.md"],
            &["--", "-x.md"],
            &["--", "--help", "-x.md"],
            &["--", "--"],
            &["--", "--", "-n"],
            &["--", "-"],
            &["--", "-n", "--instance", "Work"],
            &["a.md", "--", "--instance=Work", "--new-instance"],
            &["--help"],
            &["-x.md"],
            &["file.md", "--instance"],
            &["--instance", "bad name!", "a.md"],
        ];
        for rest in corpus {
            let once = shaped(rest);
            assert_eq!(shape_argv(once.clone()), once, "{rest:?}");
        }
    }

    /// TDD 33.16: what Finder started this copy with is opened like a named file, whatever
    /// the switches before it.
    #[test]
    fn documents_an_event_names_are_operands_like_any_other() {
        let documents = [std::path::PathBuf::from("/a b/c.md")];
        for before in [
            &["scribobulate"][..],
            &["scribobulate", "-n"],
            &["scribobulate", "--"],
        ] {
            let args = super::with_documents(argv(before), &documents);
            assert_eq!(shape_argv(args), argv(&["scribobulate", "/a b/c.md"]));
        }
    }
}

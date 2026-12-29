//! The keymap model, display-free: spelling, merging, the reader-file safety rules,
//! and the guards that keep the three shipped files honest (their headers' rules;
//! TDD §28).

use super::spelling::{to_gtk, KeystrokeError};
use super::*;
use crate::accel::Platform;

fn known(name: &str) -> bool {
    crate::app::command_names().iter().any(|n| n == name)
}

fn label(name: &str) -> Option<String> {
    crate::app::command_label(name)
}

/// The log's wording on `platform`, with the real command labels.
fn words(platform: Platform) -> Wording<'static> {
    Wording {
        platform,
        label: &label,
    }
}

fn linux(text: &str) -> Result<String, KeystrokeError> {
    to_gtk(text, Platform::Linux)
}

// ── spelling (TDD 28.3) ───────────────────────────────────────────────────

#[test]
fn a_keystroke_is_written_the_way_people_say_it() {
    assert_eq!(linux("Ctrl+Shift+S").as_deref(), Ok("<Control><Shift>s"));
    assert_eq!(linux("Alt+Left").as_deref(), Ok("<Alt>Left"));
    assert_eq!(linux("Option+Left").as_deref(), Ok("<Alt>Left"));
    assert_eq!(linux("F2").as_deref(), Ok("F2"));
    assert_eq!(linux("Shift+F7").as_deref(), Ok("<Shift>F7"));
    assert_eq!(linux("Ctrl+Page Down").as_deref(), Ok("<Control>Page_Down"));
    assert_eq!(linux("Back").as_deref(), Ok("Back"));
    assert_eq!(linux("Ctrl+Num*").as_deref(), Ok("<Control>KP_Multiply"));
    assert_eq!(linux("Ctrl+Num+").as_deref(), Ok("<Control>KP_Add"));
    assert_eq!(linux("Ctrl+Num5").as_deref(), Ok("<Control>KP_5"));
}

/// Punctuation is named by the character typed (Decisions: a shortcut names the
/// character, never Shift plus the key under it — GTK4Rs/AP-51).
#[test]
fn punctuation_is_named_by_its_character() {
    assert_eq!(linux("Ctrl++").as_deref(), Ok("<Control>plus"));
    assert_eq!(linux("Ctrl+*").as_deref(), Ok("<Control>asterisk"));
    assert_eq!(linux("Ctrl+_").as_deref(), Ok("<Control>underscore"));
    assert_eq!(linux("Ctrl+\\").as_deref(), Ok("<Control>backslash"));
    assert_eq!(linux("Ctrl+'").as_deref(), Ok("<Control>apostrophe"));
    assert_eq!(linux("Ctrl+?").as_deref(), Ok("<Control>question"));
    assert_eq!(linux("Ctrl+`").as_deref(), Ok("<Control>grave"));
    assert_eq!(linux("Ctrl+[").as_deref(), Ok("<Control>bracketleft"));
    assert_eq!(linux("Ctrl+ß").as_deref(), Ok("<Control>ssharp"));
}

/// One keystroke written two ways is one string, so the collision checks see it.
#[test]
fn one_keystroke_written_two_ways_is_one_keystroke() {
    assert_eq!(linux("ctrl+s"), linux("Control+S"));
    assert_eq!(linux("Ctrl+="), linux("Ctrl+equal"));
    assert_eq!(linux("Shift+Ctrl+s"), linux("Ctrl+Shift+S"));
    assert_eq!(linux("Ctrl+Ctrl+S"), linux("Ctrl+S"));
    // An upper-case letter never implies Shift.
    assert_ne!(linux("Ctrl+S"), linux("Ctrl+Shift+S"));
}

/// `Cmd` is Command on macOS (GTK's `<Meta>`) and the Super key elsewhere.
#[test]
fn cmd_means_command_on_macos_and_super_elsewhere() {
    assert_eq!(to_gtk("Cmd+S", Platform::Mac).as_deref(), Ok("<Meta>s"));
    assert_eq!(to_gtk("Cmd+S", Platform::Linux).as_deref(), Ok("<Super>s"));
    assert_eq!(
        to_gtk("Cmd+S", Platform::Windows).as_deref(),
        Ok("<Super>s")
    );
    assert_eq!(to_gtk("Super+S", Platform::Mac).as_deref(), Ok("<Super>s"));
    assert_eq!(to_gtk("Ctrl+S", Platform::Mac).as_deref(), Ok("<Control>s"));
    assert_eq!(
        to_gtk("Cmd+Ctrl+]", Platform::Mac).as_deref(),
        Ok("<Control><Meta>bracketright")
    );
}

/// A bare key would take over typing; only function keys and Back/Forward stand
/// alone. Shift alone does not make a typing key a shortcut.
#[test]
fn a_bare_typing_key_is_refused() {
    for text in ["A", "Shift+A", "Space", "Left", "Num+", "1", "/"] {
        assert_eq!(linux(text), Err(KeystrokeError::NeedsModifier), "{text}");
    }
    for text in ["F1", "F12", "Shift+F3", "Forward"] {
        assert!(linux(text).is_ok(), "{text}");
    }
}

/// The widgets' own keys, whatever the modifiers.
#[test]
fn widget_keys_are_refused() {
    for text in [
        "Escape",
        "Ctrl+Esc",
        "Enter",
        "Ctrl+Return",
        "Tab",
        "Shift+Tab",
        "Alt+Tab",
    ] {
        assert_eq!(linux(text), Err(KeystrokeError::ReservedKey), "{text}");
    }
    // Ctrl+Tab and Ctrl+Shift+Tab switched tabs before the keymap files existed.
    for text in ["Ctrl+Tab", "Ctrl+Shift+Tab"] {
        assert!(linux(text).is_ok(), "{text}");
    }
}

/// Shift on a key whose character Shift changes never fires as written (GTK matches the
/// character typed) and would silently share a key with the character's own spelling:
/// `Ctrl+Shift+/` is `Ctrl+?`, which Keyboard Shortcuts holds.
/// MUTATION-CHECKED: removing the check in `to_gtk` fails it.
#[test]
fn shift_on_a_punctuation_or_digit_key_is_refused() {
    for text in [
        "Ctrl+Shift+/",
        "Ctrl+Shift+?",
        "Ctrl+Shift+8",
        "Ctrl+Shift++",
        "Ctrl+Shift+_",
    ] {
        assert_eq!(linux(text), Err(KeystrokeError::ShiftedCharacter), "{text}");
    }
    // Letters, function keys, named keys and the keypad keep Shift.
    for text in [
        "Ctrl+Shift+S",
        "Shift+F3",
        "Ctrl+Shift+Page Up",
        "Ctrl+Shift+Num*",
        "Ctrl+Shift+Delete",
        "Ctrl+Shift+Backspace",
    ] {
        assert!(linux(text).is_ok(), "{text}");
    }
}

/// A key GTK cannot name back, or text carrying a control character, is refused: GTK
/// cannot parse the first, and `set_accels_for_action` then drops every shortcut the
/// command has; a NUL would cut the string GTK is handed.
/// MUTATION-CHECKED: removing the name round-trip check fails the `★` case.
#[test]
fn a_key_gtk_cannot_read_back_is_refused() {
    for text in [
        "Ctrl+★",
        "Ctrl+中",
        "Ctrl+\u{1}",
        "Ctrl+s\u{0}x",
        "Ctrl+\u{85}",
    ] {
        assert_eq!(linux(text), Err(KeystrokeError::UnknownKey), "{text:?}");
    }
    // Keysym names are matched without regard to case.
    assert_eq!(linux("Ctrl+EQUAL").as_deref(), Ok("<Control>equal"));
}

/// Over-long text and the unreadable cases: each is that line's mistake.
#[test]
fn unreadable_keystrokes_are_refused() {
    assert_eq!(linux(""), Err(KeystrokeError::Empty));
    assert_eq!(linux("Ctrl+"), Err(KeystrokeError::Empty));
    assert_eq!(linux("Hyper+S"), Err(KeystrokeError::UnknownKey));
    assert_eq!(linux("Ctrl+NoSuchKey"), Err(KeystrokeError::UnknownKey));
    let long = format!("Ctrl+{}", "x".repeat(spelling::MAX_KEYSTROKE_CHARS));
    assert_eq!(linux(&long), Err(KeystrokeError::TooLong));
}

// ── the way back: keystrokes as the reader writes them (the keymap's log) ──────

/// The log writes a keystroke as `keymap.toml` does, not as GTK spells it.
#[test]
fn a_keystroke_is_written_back_as_a_keymap_file_writes_it() {
    let w = spelling::to_written;
    assert_eq!(w("<Control>s", Platform::Linux), "Ctrl+S");
    assert_eq!(w("<Control><Shift>f", Platform::Windows), "Ctrl+Shift+F");
    assert_eq!(w("<Control><Alt>r", Platform::Linux), "Ctrl+Alt+R");
    assert_eq!(w("<Shift><Meta>j", Platform::Mac), "Cmd+Shift+J");
    assert_eq!(w("<Control><Meta>f", Platform::Mac), "Cmd+Ctrl+F");
    assert_eq!(w("<Alt><Meta>s", Platform::Mac), "Cmd+Option+S");
    assert_eq!(w("<Super>s", Platform::Linux), "Super+S");
    assert_eq!(w("<Control>Page_Down", Platform::Linux), "Ctrl+Page Down");
    assert_eq!(w("<Control>KP_Multiply", Platform::Linux), "Ctrl+Num*");
    assert_eq!(w("<Control>KP_5", Platform::Linux), "Ctrl+Num5");
    assert_eq!(w("<Control>asterisk", Platform::Linux), "Ctrl+*");
    assert_eq!(w("<Control>plus", Platform::Linux), "Ctrl++");
    assert_eq!(w("<Control>bracketleft", Platform::Linux), "Ctrl+[");
    assert_eq!(w("<Control>ssharp", Platform::Linux), "Ctrl+ß");
    assert_eq!(w("<Shift>F7", Platform::Linux), "Shift+F7");
    assert_eq!(w("XF86Back", Platform::Linux), "Back");
    assert_eq!(w("<Control>space", Platform::Linux), "Ctrl+Space");
    // Not an accelerator the keymap could hold: unchanged, not guessed at.
    assert_eq!(
        w("<Control>NoSuchKey", Platform::Linux),
        "<Control>NoSuchKey"
    );
}

/// What the log writes reads back as the same keystroke: every shipped keystroke on
/// every platform survives the round trip, so the reader can paste a log line's key
/// into their file.
#[test]
fn a_written_back_keystroke_reads_as_the_same_keystroke() {
    let extra = ["<Control>ssharp", "<Control>KP_5", "<Control>space"];
    for platform in Platform::ALL {
        let keymap = shipped(platform);
        let accels = keymap
            .entries()
            .flat_map(|(_, keys)| keys.iter().map(String::as_str))
            .chain(extra);
        for accel in accels {
            let written = spelling::to_written(accel, platform);
            assert_eq!(
                to_gtk(&written, platform).as_deref(),
                Ok(accel),
                "{platform:?}: {accel} was written {written}"
            );
        }
    }
}

/// Every command a keymap may name has a label for the log to use.
#[test]
fn every_command_has_a_label() {
    for name in crate::app::command_names() {
        assert!(
            label(&name).is_some_and(|l| !l.is_empty()),
            "{name} has no label"
        );
    }
    assert_eq!(label("win.format::h2").as_deref(), Some("Heading 2"));
    assert_eq!(label("win.nosuch"), None);
}

/// The log names keys as the reader writes them and commands as the menus label them
/// (with the name the file uses beside it), on each platform in that platform's terms.
#[test]
fn the_log_words_problems_in_the_readers_terms() {
    let moved = merge(r#""win.reload" = ["Ctrl+S"]"#);
    assert_eq!(
        moved.problems[0].describe(&words(Platform::Linux)),
        "Ctrl+S now invokes Reload (\"win.reload\") and no longer Save (\"win.save\")"
    );
    let shared = merge(
        r#"
"win.copy-document" = ["Ctrl+Alt+R"]
"win.find" = ["ctrl+alt+r"]
"#,
    );
    assert_eq!(
        shared.problems[0].describe(&words(Platform::Linux)),
        "Ctrl+Alt+R is given to Copy Document (\"win.copy-document\"), Find (\"win.find\"); \
         none of them gets it"
    );
    let bad = merge(r#""win.go-to-line" = ["Ctrl+Bogus"]"#);
    assert!(
        bad.problems[0]
            .describe(&words(Platform::Linux))
            .starts_with("Go To Line (\"win.go-to-line\"): \"Ctrl+Bogus\" is "),
        "{:?}",
        bad.problems
    );
    let unknown = merge(r#""win.nosuch" = ["Ctrl+Alt+R"]"#);
    assert_eq!(
        unknown.problems[0].describe(&words(Platform::Linux)),
        "\"win.nosuch\": no command has that name"
    );

    let mac = resolve(
        &shipped(Platform::Mac),
        Some(Ok(r#"
"win.reload" = ["Cmd+S"]
"win.copy-document" = ["Shift+Cmd+J"]
"win.find" = ["Cmd+Shift+J"]
"#
        .to_string())),
        Platform::Mac,
        &known,
    );
    let lines: Vec<String> = mac
        .problems
        .iter()
        .map(|p| p.describe(&words(Platform::Mac)))
        .collect();
    assert_eq!(
        lines,
        [
            "Cmd+Shift+J is given to Copy Document (\"win.copy-document\"), Find (\"win.find\"); \
             none of them gets it",
            "Cmd+S now invokes Reload (\"win.reload\") and no longer Save (\"win.save\")",
        ]
    );
}

// ── echo ──────────────────────────────────────────────────────────────────

#[test]
fn quoted_text_is_bounded_and_escaped() {
    let long = "a".repeat(200);
    let echoed = echo(&long);
    assert_eq!(
        echoed.chars().count(),
        MAX_ECHO_CHARS + 1,
        "60 and an ellipsis"
    );
    assert_eq!(echo("win.x\nkeymap: forged"), "win.x\\u{a}keymap: forged");
    assert_eq!(echo("a\u{202E}b"), "a\\u{202e}b");
    assert_eq!(echo("a\u{2066}b"), "a\\u{2066}b");
    assert_eq!(echo("a\u{2028}b\u{2029}"), "a\\u{2028}b\\u{2029}");
    assert_eq!(
        echo("<b>bold</b>"),
        "<b>bold</b>",
        "plain text, shown as text"
    );
}

/// Every message that quotes the reader's text escapes it: each variant, built with a
/// line break and a right-to-left override in every field, prints neither. The match
/// over `Problem` is exhaustive, so a new `Problem` variant fails to compile until it is
/// listed; `FileError`'s quoting variants are listed by hand.
#[test]
fn every_problem_message_escapes_what_it_quotes() {
    let bad = || "x\n\u{202E}y".to_string();
    let problems = [
        Problem::UnknownCommand { command: bad() },
        Problem::Unquoted { name: bad() },
        Problem::NotAList { command: bad() },
        Problem::TooMany { command: bad() },
        Problem::BadKeystroke {
            command: bad(),
            text: bad(),
            why: KeystrokeError::UnknownKey,
        },
        Problem::SharedInFile {
            keystroke: bad(),
            commands: vec![bad(), bad()],
        },
        Problem::Displaced {
            keystroke: bad(),
            from: bad(),
            to: bad(),
        },
    ];
    for p in &problems {
        match p {
            Problem::UnknownCommand { .. }
            | Problem::Unquoted { .. }
            | Problem::NotAList { .. }
            | Problem::TooMany { .. }
            | Problem::BadKeystroke { .. }
            | Problem::SharedInFile { .. }
            | Problem::Displaced { .. } => {}
        }
        let shown = p.describe(&words(Platform::Linux));
        assert!(
            !shown.contains('\n') && !shown.contains('\u{202E}'),
            "{shown:?}"
        );
    }
    for e in [FileError::Syntax(bad()), FileError::Io(bad())] {
        let shown = e.to_string();
        assert!(
            !shown.contains('\n') && !shown.contains('\u{202E}'),
            "{shown:?}"
        );
    }
}

/// The keymap's own path comes from the environment: escaped like quoted text, never
/// cut short.
#[test]
fn the_keymap_path_is_escaped_but_never_cut() {
    let long = format!("/home/u/{}\n\u{202E}x/keymap.toml", "d".repeat(100));
    let shown = support::quoted::escaped(&long);
    assert!(shown.ends_with("\\u{a}\\u{202e}x/keymap.toml"), "{shown}");
    assert!(!shown.contains('\n') && !shown.contains('\u{202E}'));
    assert!(shown.contains(&"d".repeat(100)));
}

// ── merging the reader's keymap (TDD 28.2, 28.4, 28.5) ─────────────────────────────

fn merge(text: &str) -> Outcome {
    resolve(
        &shipped(Platform::Linux),
        Some(Ok(text.to_string())),
        Platform::Linux,
        &known,
    )
}

#[test]
fn a_reader_rebinds_a_command_and_the_rest_keep_theirs() {
    let base = shipped(Platform::Linux);
    let out = merge(r#""win.find-replace" = ["Ctrl+Shift+F"]"#);
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    assert_eq!(out.keymap.accels("win.find-replace"), ["<Control><Shift>f"]);
    for (command, keys) in base.entries() {
        if command != "win.find-replace" {
            assert_eq!(out.keymap.accels(command), keys, "{command}");
        }
    }
    assert_eq!(notice(&out), None);
}

/// A command with no shipped shortcut can be given one.
#[test]
fn a_reader_binds_a_command_that_had_no_shortcut() {
    let out = merge(r#""win.reload" = ["Ctrl+R"]"#);
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    assert_eq!(out.keymap.primary("win.reload"), Some("<Control>r"));
}

/// TDD 28.4.
#[test]
fn an_empty_list_removes_a_shortcut() {
    let out = merge(r#""win.save" = []"#);
    assert!(out.problems.is_empty());
    assert_eq!(out.keymap.primary("win.save"), None);
    assert!(out
        .keymap
        .entries()
        .any(|(c, k)| c == "win.save" && k.is_empty()));
}

/// TDD 28.5: each mistake costs only its own line, and is reported.
#[test]
fn a_mistake_costs_only_its_line() {
    let out = merge(
        r#"
"win.no-such-command" = ["Ctrl+Alt+1"]
"win.find" = "Ctrl+F"
"win.save" = ["Ctrl+S", "Ctrl+Alt+F1", "Ctrl+Alt+F2"]
"win.undo" = ["Ctrl+NoSuchKey"]
"win.copy" = ["Ctrl+Alt+C", 7]
"win.find-replace" = ["Ctrl+Shift+F"]
"#,
    );
    let base = shipped(Platform::Linux);
    let mut kinds: Vec<(&str, &str)> = out
        .problems
        .iter()
        .map(|p| match p {
            Problem::UnknownCommand { command } => ("unknown", command.as_str()),
            Problem::NotAList { command } => ("not-a-list", command.as_str()),
            Problem::TooMany { command } => ("too-many", command.as_str()),
            Problem::BadKeystroke { command, .. } => ("bad-keystroke", command.as_str()),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    kinds.sort_unstable();
    assert_eq!(
        kinds,
        [
            ("bad-keystroke", "win.undo"),
            ("not-a-list", "win.copy"),
            ("not-a-list", "win.find"),
            ("too-many", "win.save"),
            ("unknown", "win.no-such-command"),
        ]
    );
    for (command, unchanged) in [
        ("win.find", true),
        ("win.save", true),
        ("win.undo", true),
        ("win.copy", true),
    ] {
        assert_eq!(
            out.keymap.accels(command) == base.accels(command),
            unchanged,
            "{command}"
        );
    }
    assert_eq!(
        out.keymap.primary("win.find-replace"),
        Some("<Control><Shift>f")
    );
    let n = notice(&out).expect("a notice");
    assert_eq!(n, "5 keymap entries not applied; see the log.");
}

/// One keystroke on two commands in the reader's file: neither line is applied, so both commands keep their shipped keys.
/// The owners have shipped bindings, so a fix that empties them instead is caught.
#[test]
fn one_keystroke_given_to_two_commands_goes_to_neither() {
    let base = shipped(Platform::Linux);
    let out = merge(
        r#"
"win.copy-document" = ["Ctrl+Alt+R"]
"win.find" = ["ctrl+alt+r", "Ctrl+Alt+V"]
"#,
    );
    assert_eq!(
        out.keymap.accels("win.copy-document"),
        base.accels("win.copy-document")
    );
    assert_eq!(out.keymap.accels("win.find"), base.accels("win.find"));
    assert!(!base.accels("win.copy-document").is_empty());
    assert!(out.keymap.entries().all(|(_, keys)| !keys
        .iter()
        .any(|k| k == "<Control><Alt>r" || k == "<Control><Alt>v")));
    assert!(matches!(
        out.problems.as_slice(),
        [Problem::SharedInFile { commands, .. }] if commands.len() == 2
    ));
    assert_eq!(
        notice(&out).as_deref(),
        Some("2 keymap entries not applied; see the log."),
        "both lines were dropped"
    );
}

/// Decisions: the reader's binding wins, and the other command loses that key.
#[test]
fn a_readers_binding_takes_the_key_from_another_command() {
    let out = merge(r#""win.reload" = ["Ctrl+S"]"#);
    assert_eq!(out.keymap.primary("win.reload"), Some("<Control>s"));
    // A command losing one of two keys keeps the other.
    let two = merge(r#""win.reload" = ["Shift+F3"]"#);
    assert_eq!(
        two.keymap.accels("win.find-previous"),
        ["<Control><Shift>g"]
    );
    assert_eq!(out.keymap.primary("win.save"), None);
    assert!(matches!(
        out.problems.as_slice(),
        [Problem::Displaced { from, to, .. }] if from == "win.save" && to == "win.reload"
    ));
    let n = notice(&out).expect("a notice");
    assert_eq!(n, "Keymap moved 1 shortcut; see the log.");
}

#[test]
fn an_unquoted_command_name_is_explained() {
    let out = merge("win.save = [\"Ctrl+S\"]");
    assert!(
        matches!(out.problems.as_slice(), [Problem::Unquoted { name }] if name == "win"),
        "{:?}",
        out.problems
    );
    assert!(out.problems[0]
        .describe(&words(Platform::Linux))
        .contains("quotes"));
}

/// A byte-order mark is not part of the text.
#[test]
fn a_byte_order_mark_is_dropped() {
    let out = merge("\u{FEFF}\"win.reload\" = [\"Ctrl+Alt+R\"]");
    assert!(out.file_error.is_none());
    assert_eq!(out.keymap.primary("win.reload"), Some("<Control><Alt>r"));
}

/// TDD 28.5, second case: a file that cannot be read leaves every command on its
/// usual shortcut, and the reader is told.
#[test]
fn an_unreadable_file_leaves_every_shortcut_alone() {
    let base = shipped(Platform::Linux);
    for out in [
        merge("this is not toml ="),
        resolve(
            &base,
            Some(Err(FileError::TooLarge)),
            Platform::Linux,
            &known,
        ),
    ] {
        assert!(out.file_error.is_some());
        assert_eq!(out.keymap, base);
        assert_eq!(
            notice(&out).as_deref(),
            Some("Your keymap was not read; see the log.")
        );
    }
    let none = resolve(&base, None, Platform::Linux, &known);
    assert_eq!(none.keymap, base);
    assert_eq!(notice(&none), None);
}

// ── the reader's file on disk ─────────────────────────────────────────

#[test]
fn the_readers_file_is_read_only_within_the_limits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("keymap.toml");
    assert_eq!(load::read_user_file(&missing), None);

    std::fs::write(&missing, "\"win.save\" = [\"Ctrl+S\"]\n").expect("write");
    assert!(matches!(load::read_user_file(&missing), Some(Ok(_))));

    let big = dir.path().join("big.toml");
    std::fs::write(
        &big,
        vec![b'#'; usize::try_from(MAX_FILE_BYTES).unwrap() + 1],
    )
    .unwrap();
    assert_eq!(load::read_user_file(&big), Some(Err(FileError::TooLarge)));

    let latin1 = dir.path().join("latin1.toml");
    std::fs::write(&latin1, b"# caf\xe9\n").unwrap();
    assert_eq!(load::read_user_file(&latin1), Some(Err(FileError::NotUtf8)));

    assert_eq!(
        load::read_user_file(dir.path()),
        Some(Err(FileError::NotARegularFile))
    );
}

/// A FIFO is refused before it is opened, so startup cannot block on it. The
/// read runs on its own thread under a deadline, so a regression fails here instead of
/// hanging the suite.
#[test]
fn a_fifo_keymap_is_refused_without_blocking() {
    #[cfg(unix)]
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("keymap.toml");
        let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
            .expect("path has no interior NUL");
        // SAFETY: `c_path` is a valid NUL-terminated string that outlives the call;
        // `mkfifo` only reads it.
        let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
        assert_eq!(rc, 0, "mkfifo failed: {}", std::io::Error::last_os_error());
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = path.clone();
        std::thread::spawn(move || {
            let _ = tx.send(load::read_user_file(&reader));
        });
        let result = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("reading a FIFO keymap blocked: it was opened instead of refused");
        assert_eq!(result, Some(Err(FileError::NotARegularFile)));
    }
    #[cfg(not(unix))]
    println!("SKIPPED [28.5 / FIFO]: this platform has no named pipes to create");
}

// ── guards over the shipped files ──────────────────────────────────────────────

/// Every shipped file reads with no problem at all, and names only real commands.
/// MUTATION-CHECKED: misspelling a command in `linux.toml` fails it.
#[test]
fn every_shipped_keymap_is_clean() {
    for platform in Platform::ALL {
        let (entries, problems) =
            parse(shipped_text(platform), platform, &known).expect("shipped file is TOML");
        assert!(problems.is_empty(), "{platform:?}: {problems:#?}");
        assert!(entries.len() > 50, "{platform:?} keymap is nearly empty");
    }
}

/// Same commands everywhere: each file names exactly the same commands. A command
/// unbound on one platform says so with an explicit `[]` line.
#[test]
fn every_shipped_keymap_names_the_same_commands() {
    let names = |p: Platform| -> Vec<String> {
        let mut v: Vec<String> = shipped(p).entries().map(|(c, _)| c.to_string()).collect();
        v.sort();
        v
    };
    let linux = names(Platform::Linux);
    assert_eq!(linux, names(Platform::Windows));
    assert_eq!(linux, names(Platform::Mac));
}

/// No collisions: within each shipped keymap no two commands share a keystroke.
#[test]
fn no_two_shipped_commands_share_a_keystroke() {
    for platform in Platform::ALL {
        let keymap = shipped(platform);
        let mut seen: Vec<(&str, &str)> = Vec::new();
        for (command, keys) in keymap.entries() {
            for key in keys {
                if let Some((other, _)) = seen.iter().find(|(_, k)| k == key) {
                    panic!("{platform:?}: {key} is bound to both {other} and {command}");
                }
                seen.push((command, key));
            }
        }
    }
}

/// The macOS keymap leaves the keys macOS keeps for itself alone (the never-bind list in
/// `macos.toml`'s header): the system takes them first, or GTK's Quartz backend binds Cmd+H and Cmd+Option+H to its
/// own `gtkinternal.*` application actions, which win over any `win.*` action. Cmd+Q is
/// Quit's alone, Cmd+M is Minimize's alone (TDD 15.23), and Cmd+Ctrl+F is Full Screen's
/// alone (TDD 7.30), now that AppKit's own item for that key is switched off. Keys the spelling refuses anyway (Cmd+Tab, Cmd+Option+Esc,
/// Cmd+Shift+3/4/5) are not listed. Nor is an Option+Shift chord on a letter or digit
/// without Cmd: Option composes a character first and GTK's matcher then misses it
/// (GTK4Rs/AP-399).
/// MUTATION-CHECKED: binding Cmd+H, Cmd+Shift+Q or Option+Shift+E in `macos.toml` fails it,
/// and so does moving Cmd+M from Minimize to Move Tab to New Window, or Cmd+Ctrl+F from
/// Full Screen to any other command.
#[test]
fn the_macos_keymap_leaves_the_systems_keys_alone() {
    const RESERVED: &[&str] = &[
        "Cmd+H",
        "Cmd+Option+H",
        "Cmd+Option+M",
        "Cmd+Shift+Q",
        "Cmd+Option+Shift+Q",
        "Cmd+`",
        "Cmd+Space",
        "Ctrl+Left",
        "Ctrl+Right",
        "Ctrl+Up",
        "Ctrl+Down",
        "Cmd+Option+W",
        "Cmd+T",
        "Cmd+U",
        "Cmd+Option+T",
    ];
    let quit = to_gtk("Cmd+Q", Platform::Mac).expect("Cmd+Q spells");
    let minimize = to_gtk("Cmd+M", Platform::Mac).expect("Cmd+M spells");
    let full_screen = to_gtk("Cmd+Ctrl+F", Platform::Mac).expect("Cmd+Ctrl+F spells");
    let reserved: Vec<String> = RESERVED
        .iter()
        .map(|k| to_gtk(k, Platform::Mac).unwrap_or_else(|e| panic!("{k}: {e:?}")))
        .collect();
    for (command, keys) in shipped(Platform::Mac).entries() {
        for key in keys {
            assert!(
                !reserved.contains(key),
                "macos.toml binds {key}, reserved by macOS, to {command}"
            );
            assert!(
                key != &quit || command == "app.quit",
                "macos.toml binds Cmd+Q to {command}"
            );
            assert!(
                key != &minimize || command == "win.minimize",
                "macos.toml binds Cmd+M to {command}"
            );
            assert!(
                key != &full_screen || command == "win.fullscreen",
                "macos.toml binds Cmd+Ctrl+F to {command}"
            );
            let bare = key.rsplit('>').next().unwrap_or(key);
            let letter_or_digit =
                bare.len() == 1 && bare.chars().all(|c| c.is_ascii_alphanumeric());
            assert!(
                !(key.contains("<Alt>")
                    && key.contains("<Shift>")
                    && !key.contains("<Meta>")
                    && letter_or_digit),
                "macos.toml binds {key} to {command}: an Option+Shift chord GTK cannot match"
            );
        }
    }
}

/// Minimize has Cmd+M on macOS, the system's own key for it, and no shortcut on Linux or
/// Windows, which have no such convention (TDD 15.23). The binding is a keymap line, so
/// this is the whole of the platform difference: the action is the same everywhere.
/// The expected spelling is pinned, not derived from the spelling code (GEP-18).
/// MUTATION-CHECKED: `[]` in `macos.toml`, or `["Ctrl+M"]` in `linux.toml`, fails it.
#[test]
fn minimize_has_cmd_m_on_macos_and_no_shortcut_elsewhere() {
    assert_eq!(
        shipped(Platform::Mac).accels("win.minimize"),
        ["<Meta>m".to_string()],
        "macOS"
    );
    for platform in [Platform::Linux, Platform::Windows] {
        assert!(
            shipped(platform).accels("win.minimize").is_empty(),
            "{platform:?} binds Minimize"
        );
    }
    assert!(
        crate::app::command_names().contains(&"win.minimize".to_string()),
        "Minimize is not a command a keymap may name"
    );
}

/// Full Screen has each platform's own key: F11 on Linux and Windows, Cmd+Ctrl+F on
/// macOS (TDD 7.30). The binding is a keymap line, so this is the whole of the platform
/// difference: the action is the same everywhere. The expected spellings are pinned, not
/// derived from the spelling code (GEP-18).
/// MUTATION-CHECKED: `[]` in any of the three files, or `["F11"]` in `macos.toml`, fails it.
#[test]
fn full_screen_has_each_platforms_own_key() {
    assert_eq!(
        shipped(Platform::Mac).accels("win.fullscreen"),
        ["<Control><Meta>f".to_string()],
        "macOS"
    );
    for platform in [Platform::Linux, Platform::Windows] {
        assert_eq!(
            shipped(platform).accels("win.fullscreen"),
            ["F11".to_string()],
            "{platform:?}"
        );
    }
    assert!(
        crate::app::command_names().contains(&"win.fullscreen".to_string()),
        "Full Screen is not a command a keymap may name"
    );
}

/// Every command name the descriptors offer is unique, so a keymap line addresses
/// exactly one command.
#[test]
fn command_names_are_unique() {
    let mut names = crate::app::command_names();
    let n = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), n, "two descriptors share a command name");
}

/// The keymap in force before startup is the host's shipped one, which is what every
/// other test reads.
#[test]
fn the_active_keymap_defaults_to_the_hosts_shipped_one() {
    assert_eq!(active(), &shipped(Platform::host()));
}

/// What a startup puts in force, read from a real file: the reader's line applies over
/// the shipped keymap, a missing file is the shipped keymap with no notice, and an
/// unreadable one is the shipped keymap with the "not read" notice.
#[test]
fn startup_reads_the_readers_file_over_the_shipped_keymap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("keymap.toml");
    let base = shipped(Platform::Linux);

    let (keymap, notice) = load::startup_keymap(Some(&path), Platform::Linux, &label);
    assert_eq!((keymap, notice), (base.clone(), None), "no file");

    std::fs::write(&path, "\"win.reload\" = [\"Ctrl+Alt+R\"]\n").unwrap();
    let (keymap, notice) = load::startup_keymap(Some(&path), Platform::Linux, &label);
    assert_eq!(keymap.primary("win.reload"), Some("<Control><Alt>r"));
    assert_eq!(notice, None);

    std::fs::write(&path, b"\xff").unwrap();
    let (keymap, notice) = load::startup_keymap(Some(&path), Platform::Linux, &label);
    assert_eq!(keymap, base);
    assert_eq!(notice.as_deref(), Some(NOT_READ_NOTICE));

    let (keymap, notice) = load::startup_keymap(None, Platform::Linux, &label);
    assert_eq!((keymap, notice), (base, None), "no configuration directory");
}

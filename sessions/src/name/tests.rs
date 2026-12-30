use super::*;
use std::collections::HashMap;

fn name(raw: &str) -> SessionName {
    SessionName::parse(raw).expect("valid name")
}

/// TDD 8.10: every refusal names its reason, and nothing is repaired into a valid name.
#[test]
fn invalid_names_are_refused_with_their_reason() {
    let refused = |raw: &str| SessionName::parse(raw).expect_err(raw);
    assert_eq!(refused(""), NameError::Empty);
    assert_eq!(refused("my.work"), NameError::Disallowed('.'));
    assert_eq!(refused("a/b"), NameError::Disallowed('/'));
    assert_eq!(refused("a\\b"), NameError::Disallowed('\\'));
    assert_eq!(refused("a\"b"), NameError::Disallowed('"'));
    assert_eq!(refused("a\tb"), NameError::Disallowed('\t'));
    assert_eq!(refused("café"), NameError::Disallowed('é'));
    assert_eq!(refused(".."), NameError::Disallowed('.'));
    assert_eq!(refused(" a"), NameError::BadStart(' '));
    assert_eq!(refused("-a"), NameError::BadStart('-'));
    assert_eq!(refused("--help"), NameError::BadStart('-'));
    assert_eq!(refused("_a"), NameError::BadStart('_'));
    assert_eq!(refused("a "), NameError::TrailingSpace);
    assert_eq!(
        refused(&"a".repeat(MAX_NAME_LEN + 1)),
        NameError::TooLong(MAX_NAME_LEN + 1)
    );
    for why in [refused("a "), refused("-a"), refused("a.b")] {
        assert!(!why.to_string().is_empty());
    }
}

#[test]
fn names_at_the_limits_are_accepted() {
    for raw in [
        "abc",
        "777",
        "9xy",
        "ab-",
        "ab_",
        "a b",
        "a  b",
        "Vet notes",
    ] {
        assert_eq!(name(raw).shown(), raw);
    }
    let longest = format!("w{}", " ".repeat(MAX_NAME_LEN - 2) + "1");
    assert_eq!(name(&longest).shown(), longest);
}

/// TDD 8.10: a name of one or two characters is refused and told the rule, and its folder
/// reads back into no name. Characters are counted as typed, not as the key spells them.
#[test]
fn a_name_shorter_than_three_characters_is_refused() {
    for (raw, key, told) in [
        ("a", "a", "it is 1 character long; it needs at least 3"),
        ("9x", "_9x", "it is 2 characters long; it needs at least 3"),
        ("a b", "a_sb", ""),
    ] {
        match SessionName::parse(raw) {
            Ok(_) => assert_eq!(raw.len(), MIN_NAME_LEN, "{raw}"),
            Err(why) => assert_eq!(why.to_string(), told, "{raw}"),
        }
        assert_eq!(
            SessionName::from_key(key).is_some(),
            raw.len() >= MIN_NAME_LEN
        );
    }
}

/// TDD 8.10: Windows takes these folder names for devices; elsewhere they are names.
#[test]
fn a_windows_device_name_is_refused_on_windows_alone() {
    for raw in ["con", "NUL", "Com1", "lpt9", "aux", "prn"] {
        assert!(
            matches!(SessionName::parse_on(raw, true), Err(NameError::Device(_))),
            "{raw}"
        );
        assert!(SessionName::parse_on(raw, false).is_ok(), "{raw}");
    }
    for raw in ["cons", "con 1", "null", "com-1"] {
        assert!(SessionName::parse_on(raw, true).is_ok(), "{raw}");
    }
}

/// TDD 8.11: the spelling of the key, pinned.
#[test]
fn the_key_is_the_name_lower_cased_and_escaped() {
    for (raw, key) in [
        ("work", "work"),
        ("WorK2", "work2"),
        ("Vet notes", "vet_snotes"),
        ("vet_notes", "vet__notes"),
        ("vet-notes", "vet_hnotes"),
        ("2024", "_2024"),
        ("1-2", "_1_h2"),
        ("a_s", "a__s"),
    ] {
        assert_eq!(name(raw).key(), key, "{raw:?}");
    }
    assert_eq!(name("WORK").key(), name("work").key());
    assert_eq!(name("WorK2").shown(), "WorK2");
}

/// Every name of up to four characters from an alphabet that holds each kind of character
/// a key treats differently, and a few thousand longer ones.
fn many_names() -> Vec<String> {
    const ALPHABET: [char; 9] = ['a', 'B', 's', 'h', '1', '2', ' ', '-', '_'];
    let mut names = Vec::new();
    let mut shorter = vec![String::new()];
    for _ in 0..4 {
        shorter = shorter
            .iter()
            .flat_map(|head| ALPHABET.iter().map(move |c| format!("{head}{c}")))
            .collect();
        names.extend(shorter.iter().cloned());
    }
    // A fixed linear congruential sequence: the same names on every run.
    let mut seed = 0x2545_f491_u64;
    let mut next = move |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    for _ in 0..4000 {
        let len = 1 + next(MAX_NAME_LEN);
        names.push((0..len).map(|_| ALPHABET[next(ALPHABET.len())]).collect());
    }
    names.retain(|raw| SessionName::parse(raw).is_ok());
    assert!(names.len() > 4000, "{}", names.len());
    names
}

/// TDD 8.11: different names have different keys, a key reads back into its name, and a
/// key is a valid D-Bus name element that stays apart from the others where `-` is taken
/// for `_`.
#[test]
fn keys_are_injective_reversible_and_valid_identifiers() {
    let mut seen: HashMap<String, String> = HashMap::new();
    for raw in many_names() {
        let parsed = name(&raw);
        let key = parsed.key();
        let lowered = raw.to_ascii_lowercase();
        assert_eq!(
            seen.entry(key.replace('-', "_"))
                .or_insert_with(|| lowered.clone()),
            &lowered,
            "two names share the key {key:?}"
        );
        assert!(
            key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "{key:?}"
        );
        assert!(
            gio::Application::id_is_valid(&app_id_for("com.example.app", Some(&parsed))),
            "{key:?}"
        );
        let back = SessionName::from_key(key).unwrap_or_else(|| panic!("{key:?} reads back"));
        assert_eq!(back.shown(), lowered);
        assert_eq!(back.key(), key);
    }
}

/// A folder that no name's key spells is not a session's.
#[test]
fn a_folder_that_is_no_key_is_refused() {
    for folder in [
        "", "_", "Work", "a_", "a_x", "_a", "__a", "_sa", "a_s", "a b", "a-b", "9x", "a.b", "..",
    ] {
        assert_eq!(SessionName::from_key(folder), None, "{folder:?}");
    }
    assert_eq!(SessionName::from_key(&"a".repeat(MAX_NAME_LEN + 1)), None);
    assert_eq!(
        SessionName::from_key("_9xy").map(|n| n.shown().to_owned()),
        Some("9xy".to_owned())
    );
}

/// TDD 8.11: every name that was accepted before (ASCII letters and digits, a letter
/// first) keeps the folder and the application ID it had.
#[test]
fn a_name_of_letters_and_digits_keeps_its_lower_cased_key() {
    for raw in many_names() {
        if raw.starts_with(|c: char| c.is_ascii_alphabetic())
            && raw.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            assert_eq!(name(&raw).key(), raw.to_ascii_lowercase());
        }
    }
}

/// TDD 8.9 and 8.15: a named session gets an ID of its own; the everyday one keeps its own.
#[test]
fn the_application_id_carries_the_key() {
    assert_eq!(app_id_for("com.example.app", None), "com.example.app");
    assert_eq!(
        app_id_for("com.example.app", Some(&name("Vet notes"))),
        "com.example.app.vet_snotes"
    );
}

#[test]
fn the_program_name_is_the_programs_file_name_dash_the_key() {
    assert_eq!(program_name_for("/usr/bin/scribobulate", None), None);
    assert_eq!(
        program_name_for("/usr/bin/scribobulate", Some(&name("Work"))),
        Some("scribobulate-work".to_owned())
    );
    assert_eq!(
        program_name_for("scribobulate", Some(&name("Vet notes"))),
        Some("scribobulate-vet_snotes".to_owned())
    );
}

/// TDD 8.11, 8.12 and 8.15: one folder per named session, under `instances/`, and the
/// everyday session's folder is the one it always used.
#[test]
fn state_folders_nest_named_sessions_under_the_everyday_one() {
    let base = PathBuf::from("state").join("scribobulate");
    assert_eq!(state_dir_for(base.clone(), None), base);
    assert_eq!(
        state_dir_for(base.clone(), Some(&name("Work"))),
        base.join(INSTANCES_DIR).join("work")
    );
}

/// TDD 8.16.
#[test]
fn only_a_named_session_has_a_title_suffix_spelled_as_typed() {
    assert_eq!(title_suffix(None), "");
    assert_eq!(title_suffix(Some(&name("Vet notes"))), " | Vet notes");
}

/// The tag must be identical in every build, so it is pinned to literal values rather
/// than recomputed by the function under test.
#[test]
fn the_short_tag_is_stable_and_case_blind() {
    // FNV-1a 32 of "foobar", the algorithm's published test vector (written as a number so
    // it is not mistaken for a commit hash by the reference lint).
    assert_eq!(
        u32::from_str_radix(&short_tag(&name("foobar")), 16),
        Ok(0xbf9c_f968)
    );
    assert_eq!(short_tag(&name("work")), short_tag(&name("WORK")));
    assert_ne!(short_tag(&name("work")), short_tag(&name("home")));
    assert_eq!(short_tag(&name(&"z".repeat(MAX_NAME_LEN))).len(), 8);
}

/// `install.sh` and `uninstall.sh` spell the key in shell, for the launcher's file name and
/// window class: it must be the one the application derives.
#[test]
fn the_installers_spell_the_same_key() {
    if cfg!(windows) {
        eprintln!("SKIPPED [TDD 8.17]: the launcher scripts are Linux's");
        return;
    }
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/linux/instance.sh");
    let names = [
        "work",
        "Work2",
        "Vet notes",
        "vet_notes",
        "vet-notes",
        "2024",
        "1 - 2",
        "a__b",
        "a_s",
    ];
    let out = std::process::Command::new("bash")
        .args([
            "-c",
            r#". "$1"; shift; for n; do instance_key "$n"; echo; done"#,
            "bash",
        ])
        .arg(&script)
        .args(names)
        .output()
        .expect("bash runs");
    assert!(out.status.success(), "{out:?}");
    let spelled: Vec<&str> = std::str::from_utf8(&out.stdout)
        .expect("ascii")
        .lines()
        .collect();
    let derived: Vec<String> = names.iter().map(|n| name(n).key().to_owned()).collect();
    assert_eq!(spelled, derived);
}

/// Setup judges the name it is handed by the same rule, spelled again in Pascal where no
/// test can run it. So its spelling is held here as written, and that spelling's meaning is
/// held to [`SessionName::parse`]'s: a change to either side alone fails. Device names are
/// left out, as no copy is running under one for Setup to be told of.
#[test]
fn setup_judges_a_name_by_the_same_rule() {
    let rule = r"
        if (Length(Name) < 3) or (Length(Name) > 32) then exit;
        for I := 1 to Length(Name) do begin
          C := Name[I];
          if not (((C >= 'A') and (C <= 'Z')) or ((C >= 'a') and (C <= 'z')) or
                  ((C >= '0') and (C <= '9')) or
                  ((I > 1) and ((C = ' ') or (C = '-') or (C = '_')))) then exit;
        end;
        if Name[Length(Name)] = ' ' then exit;
        Result := True;";
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let setup = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/windows/update.iss"),
    )
    .expect("Setup's update script");
    let function = format!(
        "function UpdInstanceIsValid(const Name: String): Boolean; var I: Integer; C: Char; \
         begin Result := False; {} end;",
        words(rule)
    );
    assert!(words(&setup).contains(&function), "{function}");

    // The same rule, as Setup spells it.
    let setup_takes = |name: &str| {
        let letters: Vec<char> = name.chars().collect();
        (3..=32).contains(&letters.len())
            && letters.iter().enumerate().all(|(at, c)| {
                c.is_ascii_uppercase()
                    || c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || (at > 0 && matches!(c, ' ' | '-' | '_'))
            })
            && !name.ends_with(' ')
    };
    let mut names = vec![String::new()];
    for c in (0..=0x7f_u8).map(char::from).chain(['é', '١', 'Ａ']) {
        names.extend([
            format!("{c}"),
            format!("{c}a"),
            format!("{c}ab"),
            format!("a{c}a"),
            format!("ab{c}"),
        ]);
    }
    for length in 1..=40 {
        names.push("a".repeat(length));
    }
    for name in names {
        assert_eq!(
            SessionName::parse_on(&name, false).is_ok(),
            setup_takes(&name),
            "{name:?}"
        );
    }
}

/// Every name beside an ID is one of a [`Beside`], so no session can have it. Mutations: a
/// hyphen kept in the key; `Beside::new` that takes one without.
#[test]
fn no_session_has_the_id_of_a_name_that_stands_beside_one() {
    for c in (0..=0x7f_u8).map(char::from) {
        for name in [format!("{c}ab"), format!("a{c}b"), format!("ab{c}")] {
            if let Ok(name) = SessionName::parse_on(&name, false) {
                assert!(!name.key().contains('-'), "{name:?}");
            }
        }
    }
    assert_eq!(
        Beside::new("a-mark").of("org.example"),
        "org.example.a-mark"
    );
    assert!(std::panic::catch_unwind(|| Beside::new("mark")).is_err());
}

use super::*;

fn argv(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn name(raw: &str) -> SessionName {
    SessionName::parse(raw).expect("valid name")
}

#[test]
fn argv_without_the_switch_is_the_default_instance_unchanged() {
    let args = argv(&["scribobulate", "-n", "a.md"]);
    assert_eq!(instance_argv(args.clone()), Ok((None, args)));
}

#[test]
fn both_spellings_are_taken_out_of_argv() {
    let (got, rest) = instance_argv(argv(&["prog", "--instance", "Work", "a.md"])).unwrap();
    assert_eq!(got, Some(name("Work")));
    assert_eq!(rest, argv(&["prog", "a.md"]));

    let (got, rest) = instance_argv(argv(&["prog", "a.md", "--instance=Vet notes"])).unwrap();
    assert_eq!(got, Some(name("Vet notes")));
    assert_eq!(rest, argv(&["prog", "a.md"]));
}

#[test]
fn a_switch_after_a_double_dash_is_a_file_name() {
    let args = argv(&["prog", "--", "--instance", "work"]);
    assert_eq!(instance_argv(args.clone()), Ok((None, args)));
}

#[test]
fn the_program_name_is_never_read_as_the_switch() {
    let args = argv(&["--instance", "a.md"]);
    assert_eq!(instance_argv(args.clone()), Ok((None, args)));
}

/// TDD 8.10.
#[test]
fn a_missing_repeated_or_invalid_name_is_refused() {
    assert_eq!(
        instance_argv(argv(&["prog", "--instance"])),
        Err(ArgError::MissingName)
    );
    assert_eq!(
        instance_argv(argv(&["prog", "--instance", "abc", "--instance=abc"])),
        Err(ArgError::Repeated)
    );
    assert_eq!(
        instance_argv(argv(&["prog", "--instance="])),
        Err(ArgError::Invalid {
            raw: String::new(),
            why: NameError::Empty
        })
    );
    assert_eq!(
        instance_argv(argv(&["prog", "--instance", "--help"])),
        Err(ArgError::Invalid {
            raw: "--help".to_owned(),
            why: NameError::BadStart('-')
        })
    );
    let refused = instance_argv(argv(&["prog", "--instance", "a."])).unwrap_err();
    let message = refused.to_string();
    assert!(
        message.contains("\"a.\"") && message.contains("only ASCII letters"),
        "{message}"
    );
}

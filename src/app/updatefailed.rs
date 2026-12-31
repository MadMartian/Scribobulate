//! `--update-failed=<word>`: how an installer that starts this application again says that
//! it did not update it (TDD 32.18). The words are SCHEMA's.
//!
//! An installer adds the switch, so it is not in `--help`. It is taken out of argv before
//! anything else reads that, and a launch that joins a running copy hands it over as an
//! action. Anybody can pass it, so nothing of what it holds is ever shown: a word chooses
//! one of four sentences.

use super::updatenotice::{reason_text, Notice};
use gtk::gio::{self, prelude::*, SimpleAction};
use gtk::{glib, Application};
use sessions::messages::Reason;
use std::cell::Cell;
use updater::platform::update::Failure;

/// The application action a joining launch asks for, with the word as its parameter.
pub(crate) const ACTION: &str = "update-failed";

thread_local! {
    /// What this launch was told, until it is shown or handed over.
    static TOLD: Cell<Option<Failure>> = const { Cell::new(None) };
}

/// Take the switch out of `args`, up to a bare `--`. Without a word, or given twice, it
/// still says that an update failed.
pub(crate) fn update_failed_argv(args: Vec<String>) -> (Option<Failure>, Vec<String>) {
    let mut told = None;
    let mut rest = Vec::with_capacity(args.len());
    let mut past_separator = false;
    for (index, arg) in args.into_iter().enumerate() {
        past_separator |= index > 0 && arg == super::END_OF_OPTIONS;
        let is_switch = index > 0 && !past_separator;
        match value(&arg).filter(|_| is_switch) {
            Some(word) if told.is_none() => told = Some(Failure::from_word(word)),
            Some(_) => told = Some(Failure::Failed),
            None => rest.push(arg),
        }
    }
    (told, rest)
}

/// The word `arg` gives the switch, empty when it gives none, if it is the switch.
fn value(arg: &str) -> Option<&str> {
    match arg.strip_prefix(Failure::SWITCH)? {
        "" => Some(""),
        rest => rest.strip_prefix('='),
    }
}

/// Keep what this launch was told until there is a window to say it in.
pub(crate) fn remember(failure: Option<Failure>) {
    TOLD.set(failure);
}

pub(super) fn add_action(app: &Application) {
    let action = SimpleAction::new(ACTION, Some(glib::VariantTy::STRING));
    action.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, given| {
            let given = given.and_then(glib::Variant::str).unwrap_or_default();
            say(&app, Failure::from_word(given));
            // The reader was watching the application close, not this window.
            if let Some(window) = super::setup::front_window(&app) {
                gtk::prelude::GtkWindowExt::present(&window);
            }
        }
    ));
    app.add_action(&action);
}

/// A launch that has joined a running copy hands over what it was told, since that copy has
/// the windows.
#[cfg_attr(target_os = "macos", allow(dead_code))] // GLib joins no launches there.
pub(super) fn hand_over(app: &gio::Application) {
    // A launch with `-n` joins nobody and is not registered yet, and GLib answers
    // `is_remote` only for one that is.
    if !app.is_registered() || !app.is_remote() {
        return;
    }
    if let Some(failure) = TOLD.take() {
        report(app, failure.word());
    }
}

/// What this launch was told and has not said. It is kept: a launch that no running copy
/// takes has to say it itself.
#[cfg(target_os = "macos")]
pub(crate) fn still_to_tell() -> Option<Failure> {
    TOLD.get()
}

/// Have `app`, here or in the copy this launch has joined, say what `word` means.
pub(crate) fn report(app: &gio::Application, word: &str) {
    app.activate_action(ACTION, Some(&word.to_variant()));
}

/// Say what this launch was told, if anything, and answer whether it was.
pub(super) fn tell(app: &Application) -> bool {
    TOLD.take().map(|failure| say(app, failure)).is_some()
}

fn say(app: &Application, failure: Failure) {
    log::warn!("updates: an installer reports: {failure:?}");
    let why = reason_text(reason(failure));
    super::update::say(app, Notice::NotUpdated { version: None, why });
}

/// What an installer's word is, among the reasons a sentence is written for.
pub(super) fn reason(failure: Failure) -> Reason {
    match failure {
        Failure::AnotherUpdate => Reason::AnotherUpdate,
        Failure::InUse => Reason::InUse,
        Failure::Approval => Reason::Approval,
        Failure::Runtime => Reason::Runtime,
        Failure::Failed => Reason::InstallerFailed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(args: &[&str]) -> (Option<Failure>, Vec<String>) {
        let argv = std::iter::once("scribobulate").chain(args.iter().copied());
        let (told, mut rest) = update_failed_argv(argv.map(str::to_owned).collect());
        assert_eq!(rest.remove(0), "scribobulate");
        (told, rest)
    }

    /// TDD 32.18.
    #[test]
    fn each_word_is_read_and_any_other_is_a_failure() {
        for (word, failure) in [
            ("in-use", Failure::InUse),
            ("approval", Failure::Approval),
            ("runtime", Failure::Runtime),
            ("failed", Failure::Failed),
        ] {
            let (told, rest) = taken(&[&format!("--update-failed={word}"), "a.md"]);
            assert_eq!((told, rest), (Some(failure), vec!["a.md".to_owned()]));
            assert_eq!(failure.word(), word);
        }
        for odd in ["", "=", "=IN-USE", "=<b>x</b>", "=approval approval"] {
            let (told, rest) = taken(&[&format!("--update-failed{odd}")]);
            assert_eq!((told, rest), (Some(Failure::Failed), vec![]), "{odd:?}");
        }
        assert_eq!(taken(&["a.md"]).0, None, "the control");
    }

    /// TDD 32.18, 8.8. Mutation: look past the `--`.
    #[test]
    fn only_the_switch_itself_is_taken_out() {
        let (told, rest) = taken(&["--update-failed", "approval"]);
        assert_eq!(told, Some(Failure::Failed));
        assert_eq!(rest, ["approval"], "the next argument is a file");
        let (told, rest) = taken(&["--update-failed=approval", "--update-failed=in-use"]);
        assert_eq!((told, rest), (Some(Failure::Failed), vec![]));
        for file in ["--update-failure=x", "update-failed=approval"] {
            assert_eq!(taken(&[file]), (None, vec![file.to_owned()]));
        }
        let (told, rest) = taken(&["--", "--update-failed=approval"]);
        assert_eq!(told, None);
        assert_eq!(rest, ["--", "--update-failed=approval"]);
    }

    /// TDD 8.8: neither GLib nor the list of files ever sees it. Mutation: leave it out of
    /// `shape_argv`, which is what Windows parses.
    #[test]
    fn it_is_gone_from_what_glib_parses() {
        let argv: Vec<String> = ["scribobulate", "--update-failed=in-use", "a.md"]
            .map(str::to_owned)
            .into();
        assert_eq!(
            crate::app::shape_argv(argv.clone()),
            ["scribobulate", "a.md"]
        );
        assert!(crate::app::unmatched_file_patterns(&argv).is_empty());
    }
}

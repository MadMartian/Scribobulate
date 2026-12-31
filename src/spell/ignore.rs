//! The words the reader asked to have left alone: one list for every instance, beside
//! `config.toml`, and one for this instance, beside its `session.toml` (TDD 31.16, 31.17).
//! The file's shape and matching rules are SCHEMA § Ignored words.
//!
//! The lists are the reader's data, the dictionary a resource: they are read when spell
//! checking is turned on and a word is written the moment it is ignored.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const FILE: &str = "ignored-words.toml";

/// Which list a word goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Every instance.
    Global,
    /// This instance only; the default one is a scope of its own.
    Instance,
}

impl Scope {
    fn path(self) -> Option<PathBuf> {
        match self {
            Scope::Global => Some(
                crate::config::user_config_dir()?
                    .join("scribobulate")
                    .join(FILE),
            ),
            Scope::Instance => Some(crate::session::state_directory()?.join(FILE)),
        }
    }
}

/// A list as its file holds it: each language's words.
type List = BTreeMap<String, BTreeSet<String>>;

#[derive(Default)]
struct Lists {
    global: List,
    instance: List,
    /// Words that could not be written to their file: ignored until the application
    /// quits, so kept through every [`load`].
    unsaved: List,
    /// The global file as of the last read, to notice another instance writing it.
    global_stamp: Option<Stamp>,
}

/// What tells one version of a file from another: its size and when it was written.
type Stamp = (u64, std::time::SystemTime);

fn stamp(scope: Scope) -> Option<Stamp> {
    let meta = std::fs::metadata(scope.path()?).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// The largest list read: some hundred thousand words.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

thread_local! {
    static LISTS: RefCell<Lists> = RefCell::default();
}

/// Read both lists afresh.
pub(crate) fn load() {
    let read = |scope: Scope| {
        let Some(path) = scope.path() else {
            return List::new();
        };
        read_list(&path).unwrap_or_else(|e| {
            log::warn!("spelling: ignoring no words from {}: {e}", path.display());
            List::new()
        })
    };
    // Stamped before it is read, so a write in between is noticed later, not missed.
    let global_stamp = stamp(Scope::Global);
    let (global, instance) = (read(Scope::Global), read(Scope::Instance));
    LISTS.with_borrow_mut(|lists| {
        (lists.global, lists.instance) = (global, instance);
        lists.global_stamp = global_stamp;
    });
}

/// Forget every list, the words never saved included: they last as long as the process,
/// which tests share.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn reset_for_test() {
    LISTS.take();
}

/// Whether the global list has been written since [`load`] read it.
pub(crate) fn changed_elsewhere() -> bool {
    stamp(Scope::Global) != LISTS.with_borrow(|lists| lists.global_stamp)
}

/// A missing file is an empty list.
fn read_list(path: &Path) -> Result<List, String> {
    let read = std::fs::metadata(path).and_then(|meta| {
        crate::limits::is_regular_file_within(&meta, MAX_FILE_BYTES)
            .map_err(|_| std::io::Error::other("not a file of a word list's size"))?;
        std::fs::read_to_string(path)
    });
    match read {
        // The parser's own message quotes the words at fault, which are the reader's.
        Ok(text) => toml::from_str(&text).map_err(|e| match e.span() {
            Some(at) => format!("not a list of words, at byte {}", at.start),
            None => "not a list of words".to_owned(),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(List::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// Whether `word` is on either list for `language`.
pub(crate) fn is_ignored(language: &str, word: &str) -> bool {
    LISTS.with_borrow(|lists| {
        [&lists.global, &lists.instance, &lists.unsaved]
            .into_iter()
            .filter_map(|list| list.get(language))
            .any(|words| holds(words, word))
    })
}

/// An entry matches as written. One written wholly in small letters also matches the
/// word starting a sentence (`Foo`) and in capitals (`FOO`), as a dictionary's entry does.
fn holds(words: &BTreeSet<String>, word: &str) -> bool {
    let word = super::canonical(word);
    if words.contains(word.as_ref()) {
        return true;
    }
    let mut rest = word.chars();
    let Some(first) = rest.next().filter(|c| c.is_uppercase()) else {
        return false;
    };
    let rest = rest.as_str();
    let has = |c: fn(char) -> bool| rest.chars().any(c);
    if has(char::is_uppercase) && has(char::is_lowercase) {
        return false;
    }
    words.contains(&(first.to_lowercase().to_string() + &rest.to_lowercase()))
}

/// Ignore `word` from now on, in `scope`. Where it cannot be written it is ignored until
/// the application quits, and the error says why.
pub(crate) fn add(scope: Scope, language: &str, word: &str) -> Result<(), String> {
    let word = super::canonical(word).into_owned();
    let put = |list: &mut List| {
        list.entry(language.to_owned())
            .or_default()
            .insert(word.clone())
    };
    let was_current = !changed_elsewhere();
    let written = write(scope, put);
    LISTS.with_borrow_mut(|lists| match (written, scope) {
        (Err(e), _) => {
            put(&mut lists.unsaved);
            Err(e)
        }
        (Ok(list), Scope::Global) => {
            lists.global = list;
            // Our own write is not another instance's. One of theirs that came first is
            // still to be noticed, as it may have taken a word off: no stamp matches none.
            lists.global_stamp = stamp(scope).filter(|_| was_current);
            Ok(())
        }
        (Ok(list), Scope::Instance) => {
            lists.instance = list;
            Ok(())
        }
    })
}

/// Add a word to `scope`'s file. Added to what the file holds NOW: another instance may
/// have written the global list since this one read it. A file that cannot be read is left
/// as it is rather than replaced by one word. Returns what the file now holds.
fn write(scope: Scope, put: impl Fn(&mut List) -> bool) -> Result<List, String> {
    let path = scope.path().ok_or("no directory to keep it in")?;
    let mut list = read_list(&path)?;
    if put(&mut list) {
        write_list(scope, &path, &list)?;
    }
    Ok(list)
}

/// Put this instance's list, as its file holds it, into the state folder of another, which
/// is about to take this one's place. One that cannot be read ignores nothing now, and is
/// left behind.
pub(crate) fn copy_instance_list_to(folder: &Path) -> Result<(), String> {
    let path = Scope::Instance.path().ok_or("no directory to keep it in")?;
    match read_list(&path) {
        Ok(list) if list.is_empty() => Ok(()),
        Ok(list) => write_list(Scope::Instance, &folder.join(FILE), &list),
        Err(e) => {
            log::warn!("spelling: a list of ignored words is not taken along: {e}");
            Ok(())
        }
    }
}

fn write_list(scope: Scope, path: &Path, list: &List) -> Result<(), String> {
    let text = toml::to_string(list).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        match scope {
            // The state directory is private, so it is created through its one seam.
            Scope::Instance => crate::session::create_state_dir(dir),
            Scope::Global => std::fs::create_dir_all(dir),
        }
        .map_err(|e| e.to_string())?;
    }
    support::atomic_io::write_atomic(path, &text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn a_small_letter_entry_also_matches_capitalised_and_a_capital_entry_only_itself() {
        let list = words(&["foo", "iPad", "Bar", "don't"]);
        for hit in ["foo", "Foo", "FOO", "iPad", "Bar", "don't", "Don\u{2019}t"] {
            assert!(holds(&list, hit), "{hit}");
        }
        for miss in ["fOo", "FoO", "ipad", "IPAD", "bar", "BAR", "food", ""] {
            assert!(!holds(&list, miss), "{miss}");
        }
    }

    /// TDD 33.4: a session saved under another name takes this instance's words with it, and
    /// a list that cannot be read holds nothing up. Mutations: the global list copied; an
    /// unreadable list an error.
    #[test]
    fn an_instances_words_go_with_a_session_saved_under_another_name() {
        let state = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(state.path(), || {
            let other = state.path().join("other");
            std::fs::create_dir_all(&other).unwrap();
            copy_instance_list_to(&other).unwrap();
            assert!(!other.join(FILE).exists(), "there were none");
            load();
            add(Scope::Instance, "en_US", "zzinstance").unwrap();
            copy_instance_list_to(&other).unwrap();
            let own = Scope::Instance.path().unwrap();
            assert_eq!(
                read_list(&other.join(FILE)).unwrap(),
                read_list(&own).unwrap()
            );
            std::fs::write(&own, "not a list = [").unwrap();
            copy_instance_list_to(&other).unwrap();
        });
        load();
    }

    /// TDD 31.16, 31.17: the two scopes are two files, each survives a reload, and
    /// another language's document does not see the word.
    #[test]
    fn an_ignored_word_is_remembered_in_its_own_scope_and_language() {
        let state = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(state.path(), || {
            load();
            add(Scope::Instance, "en_US", "zzinstance").unwrap();
            assert!(is_ignored("en_US", "zzinstance"));
            assert!(!is_ignored("fr", "zzinstance"));
            LISTS.take();
            assert!(!is_ignored("en_US", "zzinstance"));
            load();
            assert!(is_ignored("en_US", "zzinstance"));
        });
        load();
        assert!(
            !is_ignored("en_US", "zzinstance"),
            "another instance's word"
        );
    }

    /// A damaged list is reported by where it is damaged, never by what it says: the log
    /// holds no words of the reader's.
    #[test]
    fn a_damaged_list_is_reported_without_quoting_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        for text in ["en_US = \"zzsecret\"", "zzsecret", "en_US = [zzsecret]"] {
            std::fs::write(&path, text).unwrap();
            let said = read_list(&path).unwrap_err();
            assert!(!said.contains("zzsecret"), "{said}");
        }
        assert!(read_list(dir.path()).is_err(), "a folder is no list");
    }

    /// A word is added to what the file holds now, and a damaged file is not replaced.
    #[test]
    fn adding_a_word_keeps_what_is_already_in_the_file() {
        let state = tempfile::tempdir().unwrap();
        crate::session::with_state_home_for_test(state.path(), || {
            load();
            let path = Scope::Instance.path().unwrap();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "fr = [\"zzautre\"]\n").unwrap();
            add(Scope::Instance, "en_US", "zzmine").unwrap();
            let list = read_list(&path).unwrap();
            assert_eq!(list["fr"], words(&["zzautre"]));
            assert_eq!(list["en_US"], words(&["zzmine"]));

            std::fs::write(&path, "not a list").unwrap();
            assert!(add(Scope::Instance, "en_US", "zzmore").is_err());
            assert!(is_ignored("en_US", "zzmore"), "still ignored for this run");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "not a list");
            load();
            assert!(is_ignored("en_US", "zzmore"), "until the application quits");
        });
    }
}

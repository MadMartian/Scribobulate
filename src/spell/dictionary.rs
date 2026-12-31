//! Hunspell dictionaries: finding them, choosing one, and holding the one in use.
//!
//! A dictionary is a pair of files, `<tag>.aff` and `<tag>.dic`. They are looked for in a
//! `dictionaries` folder in each [`SearchBases`] directory, the reader's own first, so a
//! file they supply replaces a delivered one of the same language (TDD 31.21), then on
//! Linux in the system's own Hunspell folders.
//!
//! **At most one is in memory, and turning spell checking off drops it** (TDD 31.23).
//! [`SLOT`] is therefore a slot that empties, never a `OnceCell`.

use crate::datapaths::SearchBases;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use support::forensics::contain::contained;

/// The folder dictionaries sit in, under each [`SearchBases`] candidate.
const FOLDER: &str = "dictionaries";

/// Where Linux distributions install Hunspell dictionaries.
#[cfg(target_os = "linux")]
const SYSTEM_FOLDERS: &[&str] = &["/usr/share/hunspell", "/usr/share/myspell/dicts"];
#[cfg(not(target_os = "linux"))]
const SYSTEM_FOLDERS: &[&str] = &[];

/// The largest dictionary file read. The biggest in common use are about 10 MiB.
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// A dictionary that can be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// `en_GB`: the language, and its region where the file names one.
    pub(crate) tag: String,
    aff: PathBuf,
    dic: PathBuf,
}

/// Every dictionary this host offers, sorted by tag.
pub(crate) fn available() -> Vec<Found> {
    discover(&folders(&SearchBases::from_env()))
}

/// Every folder a dictionary may be in, first choice first.
fn folders(bases: &SearchBases) -> Vec<PathBuf> {
    let mut folders = bases.candidates(FOLDER);
    folders.extend(SYSTEM_FOLDERS.iter().map(PathBuf::from));
    folders
}

/// The dictionaries in `folders`, the first folder to hold a language supplying it. One
/// that cannot be opened is left out and named in the log (TDD 31.21).
fn discover(folders: &[PathBuf]) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for folder in folders {
        // A folder that is not there is the ordinary case on every row of the search path.
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for dic in entries.flatten().map(|e| e.path()) {
            if dic.extension().is_none_or(|e| e != "dic") {
                continue;
            }
            let Some(tag) = dic.file_stem().and_then(|s| s.to_str()).and_then(tag_of) else {
                continue;
            };
            let aff = dic.with_extension("aff");
            if found.iter().any(|f| f.tag == tag) || !aff.exists() {
                continue; // Hyphenation patterns are a `.dic` with no `.aff`.
            }
            match openable(&dic).and_then(|()| openable(&aff)) {
                Ok(()) => found.push(Found { tag, aff, dic }),
                Err(e) => log::warn!("spelling: leaving out {}: {e}", dic.display()),
            }
        }
    }
    found.sort_by(|a, b| a.tag.cmp(&b.tag));
    found
}

/// The language tag a dictionary's file name states, with the region set off by `_`
/// however the file spells it (`en-GB`). `None` for a name that is not a language's.
fn tag_of(stem: &str) -> Option<String> {
    let tag = stem.replace('-', "_");
    let language = tag.split('_').next()?;
    let is_language =
        (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase());
    let is_tag = tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    (is_language && is_tag).then_some(tag)
}

fn openable(path: &Path) -> std::io::Result<()> {
    let meta = std::fs::metadata(path)?;
    crate::limits::is_regular_file_within(&meta, MAX_FILE_BYTES)
        .map_err(|_| std::io::Error::other("not a file of a dictionary's size"))?;
    std::fs::File::open(path).map(drop)
}

/// The language the system asks for, as a tag: `en_CA` from `en_CA.UTF-8`. `None` in the
/// `C` locale, which names no language.
pub(crate) fn system_language() -> Option<String> {
    // `language_names`, not `$LANG`: Windows sets no such variable, and GLib asks the
    // system there.
    language_of(&glib::language_names(), crate::platform::system_language)
}

/// The language GLib names, else the one the platform does.
fn language_of(
    glib: &[glib::GString],
    platform: impl FnOnce() -> Option<String>,
) -> Option<String> {
    language_in(glib).or_else(|| language_in(&[platform()?.into()]))
}

fn language_in(names: &[glib::GString]) -> Option<String> {
    let first = names.first()?;
    let tag = first.split(['.', '@']).next()?;
    (tag != "C" && tag != "POSIX").then(|| tag.replace('-', "_"))
}

/// The dictionary for `language`: its own (`en_GB`), else its base language's (`en`, or
/// `de_DE` for `de_AT`), else none. Never another language's (TDD 31.20).
pub(crate) fn matching<'a>(language: &str, available: &'a [Found]) -> Option<&'a Found> {
    let find = |tag: &str| available.iter().find(|f| f.tag == tag);
    let base = language.split('_').next()?;
    find(language)
        .or_else(|| find(base))
        .or_else(|| find(&format!("{base}_{}", base.to_ascii_uppercase())))
}

/// A dictionary in memory.
pub(crate) struct Loaded {
    pub(crate) tag: String,
    words: spellbook::Dictionary,
    /// Set once the library has panicked on a word: this dictionary is asked nothing more.
    failed: Cell<bool>,
}

impl Loaded {
    /// Read and parse `found`. The error says why it cannot be used.
    pub(crate) fn read(found: &Found) -> Result<Loaded, String> {
        let aff = read_bytes(&found.aff)?;
        let dic = read_bytes(&found.dic)?;
        let encoding = encoding_of(&aff)?;
        Self::parse(
            &found.tag,
            &encoding.decode(&aff).0,
            &encoding.decode(&dic).0,
        )
    }

    /// The files are the reader's, from anywhere, and the choice is remembered: anything
    /// that stopped the application here would stop it at every start. So what is known to
    /// is taken out or refused first, and a panic is contained.
    fn parse(tag: &str, aff: &str, dic: &str) -> Result<Loaded, String> {
        refuse_repetition(dic)?;
        refuse_outsized_rules(aff)?;
        contained(|| spellbook::Dictionary::new(&without_endless_recursion(aff), dic))
            .ok_or_else(|| "its contents could not be read".to_owned())?
            .map(|words| Loaded {
                tag: tag.to_owned(),
                words,
                failed: Cell::new(false),
            })
            .map_err(|e| e.to_string())
    }

    pub(crate) fn is_correct(&self, word: &str) -> bool {
        let plain = super::canonical(word);
        // As written too: a few dictionaries list words with the typographic apostrophe.
        let asked = Instant::now();
        let correct = self
            .ask(|words| words.check(&plain) || (plain != word && words.check(word)))
            .unwrap_or(true);
        self.give_up_if_slow(asked.elapsed(), SLOWEST_CHECK);
        correct
    }

    /// Ask nothing more of a dictionary that took `took` over one word: rules made to be
    /// slow would hold the window up at every word after it as well.
    fn give_up_if_slow(&self, took: Duration, limit: Duration) {
        if took > limit && !self.failed.replace(true) {
            log::warn!(
                "spelling: the {} dictionary took {took:?} over a word",
                self.tag
            );
        }
    }

    pub(super) fn suggest(&self, word: &str) -> Vec<String> {
        let asked = Instant::now();
        let found = self.ask(|words| {
            let mut out = Vec::new();
            words.suggest(word, &mut out);
            out
        });
        self.give_up_if_slow(asked.elapsed(), SLOWEST_SUGGEST);
        found.unwrap_or_default()
    }

    /// Ask the library about a word; `None` once it has panicked, after which nothing is
    /// marked wrong.
    fn ask<T>(&self, question: impl FnOnce(&spellbook::Dictionary) -> T) -> Option<T> {
        if self.failed.get() {
            return None;
        }
        let answer = contained(|| question(&self.words));
        if answer.is_none() {
            self.failed.set(true);
            log::warn!("spelling: the {} dictionary failed on a word", self.tag);
        }
        answer
    }
}

/// The longest one word may take to check. Published dictionaries stay under 300 ms on
/// words chosen to be slow (MEASURED).
const SLOWEST_CHECK: Duration = Duration::from_secs(2);

/// The same for finding corrections, which published dictionaries take up to 2.3 s over
/// (MEASURED, words garbled on purpose).
const SLOWEST_SUGGEST: Duration = Duration::from_secs(10);

/// The longest text a character conversion may produce, in characters: `spellbook` recurses
/// once for each character of the converted word, and Windows gives the main thread 1 MiB of
/// stack. The longest in 92 published dictionaries is 9 (MEASURED).
const MAX_CONVERTED_CHARS: usize = 16;

/// The most `BREAK` rows. Brazilian Portuguese has 64, the most of any published
/// dictionary; rows made to be slow are caught by [`SLOWEST_CHECK`].
const MAX_BREAKS: usize = 128;

fn refuse_outsized_rules(aff: &str) -> Result<(), String> {
    let mut breaks = std::collections::HashSet::new();
    let mut rows = 0;
    for line in aff.lines() {
        let mut words = line.split_whitespace();
        match (words.next(), words.next(), words.next()) {
            (Some("ICONV" | "OCONV"), _, Some(to)) if to.chars().count() > MAX_CONVERTED_CHARS => {
                return Err("a character conversion produces too long a text".to_owned());
            }
            (Some("BREAK"), Some(pattern), _) => {
                rows += 1;
                if rows > MAX_BREAKS + 1 || !breaks.insert(pattern.to_owned()) {
                    return Err("too many BREAK rules, or the same one twice".to_owned());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// How often one word may be listed. Real dictionaries repeat a word a few times, for its
/// different meanings; the library's load time grows with the square of it.
const MAX_REPEATS: u32 = 1000;

fn refuse_repetition(dic: &str) -> Result<(), String> {
    let mut seen: HashMap<&str, u32> = HashMap::new();
    for line in dic.lines() {
        let word = line.split(['/', '\t']).next().unwrap_or_default();
        let times = seen.entry(word).or_default();
        *times += 1;
        if *times > MAX_REPEATS && !word.is_empty() {
            return Err("one word is listed more than a thousand times".to_owned());
        }
    }
    Ok(())
}

/// `aff` without the two things `spellbook` 0.4 recurses on until the stack overflows,
/// which aborts the process and cannot be caught.
///
/// - `SIMPLIFIEDTRIPLE` puts back one letter at a join, so with compound parts of one
///   letter (`COMPOUNDMIN 1`) each step consumes what the last put back. The shortest part
///   becomes two letters.
/// - The suggester splits a word at its hyphens and applies `ICONV` to each part again, so
///   a conversion that produces a hyphen produces another split. Only one that turns a
///   typographic dash into a hyphen is kept, and no conversion may produce such a dash.
fn without_endless_recursion(aff: &str) -> Cow<'_, str> {
    let is_dash = |c: char| matches!(c, '\u{2010}'..='\u{2015}' | '\u{2212}');
    let words = |line: &str| -> Vec<String> { line.split_whitespace().map(Into::into).collect() };
    let triple = aff
        .lines()
        .any(|line| line.split_whitespace().next() == Some("SIMPLIFIEDTRIPLE"));
    let replacement = |line: &str| -> Option<String> {
        let words = words(line);
        match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["COMPOUNDMIN", n, ..] if triple && n.parse::<u32>().is_ok_and(|n| n < 2) => {
                Some("COMPOUNDMIN 2".to_owned())
            }
            ["ICONV", from, to, ..] if to.contains('-') || to.contains(is_dash) => {
                let mut from_chars = from.chars();
                let plain_dash = from_chars.next().is_some_and(is_dash)
                    && from_chars.next().is_none()
                    && to == "-";
                // To itself, so the table keeps the length its header states.
                (!plain_dash).then(|| format!("ICONV {from} {from}"))
            }
            _ => None,
        }
    };
    if !aff.lines().any(|line| replacement(line).is_some()) {
        return aff.into();
    }
    let lines = aff
        .lines()
        .map(|line| replacement(line).map_or(line.into(), Cow::Owned));
    lines.collect::<Vec<Cow<str>>>().join("\n").into()
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    openable(path)
        .and_then(|()| std::fs::read(path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The encoding an affix file declares on its `SET` line, for both files; where it declares
/// none, Windows-1252, which is ISO 8859-1, Hunspell's own default, with more characters.
fn encoding_of(aff: &[u8]) -> Result<&'static encoding_rs::Encoding, String> {
    let aff = aff.strip_prefix(b"\xef\xbb\xbf").unwrap_or(aff);
    let Some(name) = aff
        .split(|b| *b == b'\n')
        .filter_map(|line| line.strip_prefix(b"SET"))
        .filter(|rest| rest.first().is_some_and(u8::is_ascii_whitespace))
        .map(|rest| String::from_utf8_lossy(rest).trim().to_ascii_lowercase())
        .next()
    else {
        return Ok(encoding_rs::WINDOWS_1252);
    };
    let label = name
        .replace("microsoft-cp", "windows-")
        .replace("tis620-2533", "tis-620");
    encoding_rs::Encoding::for_label(label.as_bytes())
        .ok_or_else(|| format!("unknown encoding {name:?}"))
}

thread_local! {
    /// The dictionary in use. Empty while spell checking is off.
    static SLOT: RefCell<Option<Rc<Loaded>>> = const { RefCell::new(None) };
}

/// The dictionary in use, or `None` when there is none to check with. A caller holds it
/// for one piece of work and no longer, or turning spell checking off would not free it.
pub(crate) fn in_use() -> Option<Rc<Loaded>> {
    SLOT.with_borrow(Clone::clone)
}

/// Use `dictionary` from now on; `None` drops the one in use.
pub(crate) fn set_in_use(dictionary: Option<Loaded>) {
    let old = SLOT.replace(dictionary.map(Rc::new));
    drop(old);
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    const AFF: &str = "SET UTF-8\nTRY esianrtolcdugmphbyfvkwz'\nSFX S Y 1\nSFX S 0 s .\n";
    const DIC: &str = "9\nhello/S\nworld\nthe\ncat/S\nwell\nknown\ndon't\nis\na\n";

    /// A dictionary of a few English words, so no test depends on what is installed.
    pub(crate) fn small() -> Loaded {
        Loaded::parse("en_US", AFF, DIC).expect("the fixture parses")
    }

    /// A dictionary of exactly `words`.
    pub(crate) fn of_words(words: &[&str]) -> Loaded {
        Loaded::parse(
            "qq",
            AFF,
            &format!("{}\n{}\n", words.len(), words.join("\n")),
        )
        .unwrap()
    }

    /// The dictionaries in `folder` alone.
    pub(crate) fn found_in(folder: &Path) -> Vec<Found> {
        discover(&[folder.to_path_buf()])
    }

    /// Write [`small`]'s files as `tag` in `folder`.
    pub(crate) fn write_small(folder: &Path, tag: &str) {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join(format!("{tag}.aff")), AFF).unwrap();
        std::fs::write(folder.join(format!("{tag}.dic")), DIC).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{small, write_small};
    use super::*;

    fn tags(found: &[Found]) -> Vec<&str> {
        found.iter().map(|f| f.tag.as_str()).collect()
    }

    /// TDD 31.21: the reader's folder is found like any other, and wins.
    #[test]
    fn the_first_folder_to_hold_a_language_supplies_it() {
        let (mine, theirs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write_small(mine.path(), "fr");
        write_small(theirs.path(), "fr");
        write_small(theirs.path(), "en-GB");
        let missing = mine.path().join("absent");
        let found = discover(&[
            missing,
            mine.path().to_path_buf(),
            theirs.path().to_path_buf(),
        ]);
        assert_eq!(tags(&found), ["en_GB", "fr"]);
        assert!(found[1].dic.starts_with(mine.path()));
    }

    /// TDD 31.21: an unreadable one is left out, and the others are unaffected.
    #[test]
    fn what_is_not_a_dictionary_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        write_small(dir.path(), "en_GB");
        std::fs::write(dir.path().join("hyph_en.dic"), "x").unwrap();
        std::fs::write(dir.path().join("de.dic"), "no affix file").unwrap();
        std::fs::create_dir(dir.path().join("es.dic")).unwrap();
        std::fs::write(dir.path().join("es.aff"), "").unwrap();
        std::fs::write(dir.path().join("README.dic"), "x").unwrap();
        std::fs::write(dir.path().join("README.aff"), "x").unwrap();
        assert_eq!(tags(&discover(&[dir.path().to_path_buf()])), ["en_GB"]);
    }

    /// TDD 31.19, 31.20.
    #[test]
    fn a_language_is_matched_exactly_then_by_its_base_and_never_by_another() {
        let dir = tempfile::tempdir().unwrap();
        for tag in ["en_US", "en_GB", "fr", "de_DE"] {
            write_small(dir.path(), tag);
        }
        let all = discover(&[dir.path().to_path_buf()]);
        let got = |language| matching(language, &all).map(|f| f.tag.as_str());
        assert_eq!(got("en_GB"), Some("en_GB"));
        assert_eq!(got("fr_CA"), Some("fr"));
        assert_eq!(got("de_AT"), Some("de_DE"));
        assert_eq!(got("de"), Some("de_DE"));
        assert_eq!(got("es_ES"), None);
        assert_eq!(got("en_ZA"), None, "which English is the reader's to say");
    }

    #[test]
    fn the_system_language_is_the_first_name_without_its_encoding() {
        let of = |names: &[&str]| {
            let names: Vec<glib::GString> = names.iter().map(|n| (*n).into()).collect();
            language_in(&names)
        };
        assert_eq!(
            of(&["en_CA.UTF-8", "en_CA", "en", "C"]).as_deref(),
            Some("en_CA")
        );
        assert_eq!(of(&["sr_RS@latin", "sr"]).as_deref(), Some("sr_RS"));
        assert_eq!(of(&["pt-BR"]).as_deref(), Some("pt_BR"));
        assert_eq!(of(&["C"]), None);
        assert_eq!(of(&["C.UTF-8", "C"]), None);
    }

    #[test]
    fn a_dictionary_is_read_in_the_encoding_it_declares() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("fr.aff"), b"SET ISO8859-1\n").unwrap();
        std::fs::write(dir.path().join("fr.dic"), b"1\n\xe9t\xe9\n").unwrap();
        let found = discover(&[dir.path().to_path_buf()]);
        let loaded = Loaded::read(&found[0]).unwrap();
        assert!(loaded.is_correct("été"));
        assert!(!loaded.is_correct("ete"));
        for (declared, name) in [
            ("SET UTF-8", "UTF-8"),
            ("SET microsoft-cp1251", "windows-1251"),
            ("SET KOI8-R", "KOI8-R"),
            ("SET ISO8859-15", "ISO-8859-15"),
            ("# no SET line", "windows-1252"),
        ] {
            assert_eq!(encoding_of(declared.as_bytes()).unwrap().name(), name);
        }
        assert!(encoding_of(b"SET nonsense").is_err());
    }

    #[test]
    fn a_dictionary_that_does_not_parse_says_why() {
        let dir = tempfile::tempdir().unwrap();
        write_small(dir.path(), "en");
        std::fs::write(dir.path().join("en.dic"), "not a count\nhello\n").unwrap();
        let found = discover(&[dir.path().to_path_buf()]);
        assert!(Loaded::read(&found[0]).is_err());
    }

    /// TDD 31.1's contractions and compounds, through the real checker.
    #[test]
    fn contractions_and_compounds_are_judged_whole() {
        let d = small();
        assert!(d.is_correct("don't") && d.is_correct("don\u{2019}t"));
        assert!(d.is_correct("well-known"));
        assert!(!d.is_correct("well-knwon"));
        assert!(!d.is_correct("don"));
    }

    /// TDD 31.19: the dictionaries the packages deliver (`data/dictionaries`) are whole,
    /// and each judges by its own country's spelling. Checked out with Windows line ends
    /// or not.
    #[test]
    fn each_delivered_dictionary_checks_its_own_english() {
        let delivered = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/dictionaries");
        let found = discover(&[delivered]);
        assert_eq!(tags(&found), ["en_AU", "en_CA", "en_GB", "en_US"]);
        for d in &found {
            let loaded = Loaded::read(d).unwrap();
            for word in [
                "don't",
                "don\u{2019}t",
                "well-known",
                "Scotland",
                "colourful",
            ] {
                let correct = word != "colourful" || d.tag != "en_US";
                assert_eq!(loaded.is_correct(word), correct, "{word} in {}", d.tag);
            }
            assert!(!loaded.is_correct("teh"));
            let offered = crate::spell::suggest::corrections(&loaded, "teh", 20);
            assert!(offered.contains(&"the".to_owned()), "{offered:?}");
        }
    }

    #[test]
    fn a_dictionary_with_windows_line_ends_reads_the_same() {
        let dir = tempfile::tempdir().unwrap();
        write_small(dir.path(), "en");
        for file in ["en.aff", "en.dic"] {
            let path = dir.path().join(file);
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::write(&path, text.replace('\n', "\r\n")).unwrap();
        }
        let loaded = Loaded::read(&discover(&[dir.path().to_path_buf()])[0]).unwrap();
        assert!(loaded.is_correct("hellos") && loaded.is_correct("don't"));
        assert!(!loaded.is_correct("helo"));
    }

    /// Each of these aborted the process (a stack overflow) or panicked, on the word given.
    #[test]
    fn a_dictionary_made_to_break_the_library_does_not() {
        let word_of = |aff: &str, dic: &str| Loaded::parse("qq", aff, dic).unwrap();
        let triple = "COMPOUNDFLAG A\nSIMPLIFIEDTRIPLE\nCOMPOUNDMIN 1\n";
        assert!(!word_of(triple, "1\na/A\n").is_correct("aab"));
        let hyphen = "ICONV 1\nICONV a -a\n";
        word_of(hyphen, "1\nhello\n").suggest("xay");
        let chained = "ICONV 3\nICONV b \u{2010}\nICONV \u{2010} -\nICONV a ab\n";
        word_of(chained, "1\nhello\n").suggest("xa-ay");

        let panics = word_of("IGNORE a\n", "1\na\n");
        assert!(panics.suggest("\u{c9}").is_empty());
        assert!(panics.is_correct("zzq"), "asked nothing more");
    }

    /// The system's dictionaries come after every other, so a delivered one is preferred.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_system_folders_are_looked_in_last() {
        let all = folders(&SearchBases::from_env());
        assert!(all.len() > SYSTEM_FOLDERS.len());
        assert!(all.ends_with(&["/usr/share/myspell/dicts".into()]));
        assert!(all.ends_with(&SYSTEM_FOLDERS.iter().map(PathBuf::from).collect::<Vec<_>>()));
    }

    #[test]
    fn rules_made_to_recurse_without_end_are_refused() {
        let aff = |rule: &str, n: usize| format!("{rule} {}\n", "a".repeat(n));
        let parse = |aff: &str| Loaded::parse("qq", aff, "1\nhello\n").map(drop);
        assert_eq!(parse(&format!("ICONV 1\n{}", aff("ICONV e", 16))), Ok(()));
        for rule in ["ICONV e", "OCONV e"] {
            let kind = &rule[..5];
            assert!(parse(&format!("{kind} 1\n{}", aff(rule, 17))).is_err());
        }
        assert_eq!(parse("BREAK 2\nBREAK -\nBREAK ^a\n"), Ok(()));
        assert!(parse("BREAK 2\nBREAK ^a\nBREAK ^a\n").is_err());
        let rows = |count: usize| -> String {
            let rows: String = (1..=count).map(|n| aff("BREAK", n)).collect();
            format!("BREAK {count}\n{rows}")
        };
        assert_eq!(parse(&rows(64)), Ok(()), "as many as Brazilian Portuguese");
        assert!(parse(&rows(MAX_BREAKS + 1)).is_err());
    }

    /// A dictionary that holds the window up does it once.
    #[test]
    fn a_dictionary_too_slow_to_use_is_dropped() {
        let dictionary = small();
        dictionary.give_up_if_slow(SLOWEST_CHECK, SLOWEST_CHECK);
        assert!(!dictionary.is_correct("zzq"));
        dictionary.give_up_if_slow(SLOWEST_CHECK * 2, SLOWEST_CHECK);
        assert!(dictionary.is_correct("zzq"));
    }

    /// macOS: an application opened from Finder has no language in its environment.
    #[test]
    fn the_platform_is_asked_only_where_glib_names_no_language() {
        let asked = |glib: &str| language_of(&[glib.into()], || Some("fr-CA".to_owned()));
        assert_eq!(asked("C").as_deref(), Some("fr_CA"));
        assert_eq!(asked("en_GB.UTF-8").as_deref(), Some("en_GB"));
    }

    /// What is taken out costs an ordinary dictionary nothing.
    #[test]
    fn only_the_dangerous_rules_are_changed() {
        let same = "SET UTF-8\nCOMPOUNDMIN 1\nICONV 2\nICONV \u{2019} '\nICONV \u{2010} -";
        assert!(matches!(without_endless_recursion(same), Cow::Borrowed(_)));
        assert_eq!(
            without_endless_recursion("SIMPLIFIEDTRIPLE\nCOMPOUNDMIN 1\nTRY abc"),
            "SIMPLIFIEDTRIPLE\nCOMPOUNDMIN 2\nTRY abc"
        );
    }

    #[test]
    fn a_word_listed_thousands_of_times_is_refused() {
        let dic = |times| format!("{times}\n{}", "aaaa/S\n".repeat(times));
        assert!(refuse_repetition(&dic(1000)).is_ok());
        assert!(Loaded::parse("qq", "", &dic(1001)).is_err());
    }

    /// A letter and its accent written apart are the same word, either way round.
    #[test]
    fn an_accent_may_be_written_apart() {
        let d = Loaded::parse("fr", "SET UTF-8\n", "2\n\u{e9}t\u{e9}\nna\u{ef}ve\n").unwrap();
        assert!(d.is_correct("e\u{301}te\u{301}") && d.is_correct("nai\u{308}ve"));
        assert!(d.is_correct("na\u{ad}\u{ef}ve"), "a soft hyphen");
        assert!(!d.is_correct("ete"));
    }

    /// TDD 31.23: turning off releases the dictionary. A `Weak` is what can tell.
    #[test]
    fn emptying_the_slot_frees_the_dictionary() {
        set_in_use(Some(small()));
        let held = Rc::downgrade(&in_use().unwrap());
        set_in_use(None);
        assert!(in_use().is_none());
        assert!(held.upgrade().is_none());
    }
}

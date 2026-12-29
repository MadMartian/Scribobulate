//! What Replace and Replace All make of a document (TDD 11.22, 11.27), and how a search goes
//! where the lines end in `\r\n` (TDD 11.26).
//!
//! Its own module because `bartests` is already over the file-size limit.

use super::super::testkit::test_app;
use super::testkit::search;
use crate::winstate::state;
use gtk::prelude::*;

/// The footer line Replace All left, as the status stack composes it.
fn footer(st: &crate::winstate::TabState) -> String {
    st.chrome().status.borrow().label_text()
}

/// Replace All with no match changes nothing and says "0 replacements made"; so does a
/// second Replace All straight after one that replaced everything.
///
/// Both used to end the process: the `sourceview5` binding asserted that a count of 0
/// comes with an error, and GtkSourceView returns 0 with no error when nothing matched.
/// MUTATION-CHECKED: calling `SearchContext::replace_all` from `replace_all_matches`
/// again fails this test with that assertion.
#[gtktest::test]
fn replace_all_with_nothing_to_replace_changes_nothing_and_says_so() {
    let _teardown = crate::window::testkit::Teardown::new();
    const DOC: &str = "one target\ntwo target\n";
    let app = test_app("com.extollit.scribobulate.integrationtest.replacenone");
    let win = crate::window::new_window(&app, "IT-replacenone", DOC, None);
    win.change_action_state("view-mode", &"edit".to_variant());
    let st = state(&win).expect("a tab");

    search(&win, "zzqqxx");
    super::replace_all_matches(&win, &st, "anything");
    assert_eq!(
        crate::saferizer::BufferText::of(&st.editor_buf).into_string(),
        DOC,
        "nothing matched, so nothing changes"
    );
    let shown = footer(&st);
    assert!(
        shown.contains("0 replacements made"),
        "the reader pressed a button; the footer says it found nothing to do — got {shown:?}"
    );

    search(&win, "target");
    super::replace_all_matches(&win, &st, "TOKEN");
    assert_eq!(
        crate::saferizer::BufferText::of(&st.editor_buf).into_string(),
        "one TOKEN\ntwo TOKEN\n",
        "precondition: the first Replace All replaces both"
    );
    assert!(footer(&st).contains("2 replacements made"));
    super::replace_all_matches(&win, &st, "TOKEN");
    let shown = footer(&st);
    assert!(
        shown.contains("0 replacements made"),
        "a second Replace All finds nothing left — got {shown:?}"
    );
}

/// A window editing `doc`, with a regular-expression search for `query` counted.
fn replacing(name: &str, doc: &str, query: &str, readout: &str) -> gtk::ApplicationWindow {
    let app = test_app(&format!("com.extollit.scribobulate.integrationtest.{name}"));
    let win = crate::window::new_window(&app, name, doc, None);
    win.change_action_state("view-mode", &"edit".to_variant());
    win.change_action_state("find-regex", &true.to_variant());
    search(&win, query);
    super::testkit::until_readout(&win, readout, "the count");
    win
}

fn text_of(st: &crate::winstate::TabState) -> String {
    crate::saferizer::BufferText::of(&st.editor_buf).into_string()
}

/// TDD 11.26: Replace All, Replace match by match and Replace All in a selection of the whole
/// text make the same document, of as many replacements as the count shown, and one Undo takes
/// Replace All back.
#[gtktest::test]
fn replacing_on_crlf_lines_never_leaves_half_a_line_ending() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (i, (doc, query, replacement, count, want)) in [
        ("one\r\ntwo\r\n", r"\n", " ", 2, "one two "),
        ("one\r\ntwo", r"\n", r"\n- ", 1, "one\r\n- two"),
        (
            "one\r\ntwo\r\n",
            r"([^\n]+)",
            r"<\1>",
            2,
            "<one>\r\n<two>\r\n",
        ),
        ("one\r\ntwo\r\nx", r"o[^\n]*\n(\w)", r"\1", 2, "twx"),
    ]
    .into_iter()
    .enumerate()
    {
        let shown = if count == 1 {
            "1 match".to_string()
        } else {
            format!("{count} matches")
        };
        let what = format!("{query:?} by {replacement:?} in {doc:?}");

        let win = replacing(&format!("crlfall{i}"), doc, query, &shown);
        let st = state(&win).expect("a tab");
        super::replace_all_matches(&win, &st, replacement);
        assert_eq!(text_of(&st), want, "{what}: Replace All");
        let made = crate::winstate::statusbar::replacements_made(count);
        assert!(footer(&st).contains(&made), "{what}: {:?}", footer(&st));
        st.editor_buf.undo();
        assert_eq!(text_of(&st), doc, "{what}: one Undo");

        let win = replacing(&format!("crlfone{i}"), doc, query, &shown);
        let st = state(&win).expect("a tab");
        crate::window::actions::simple_action(&win, "find-next")
            .expect("win.find-next is registered")
            .activate(None);
        for _ in 0..count {
            super::replace_current_match(&win, &st, replacement);
        }
        assert_eq!(text_of(&st), want, "{what}: Replace, {count} times");

        let win = replacing(&format!("crlfsel{i}"), doc, query, &shown);
        let st = state(&win).expect("a tab");
        let buf = &st.editor_buf;
        buf.select_range(&buf.start_iter(), &buf.end_iter());
        win.change_action_state(super::super::findbar::FIND_IN_SELECTION, &true.to_variant());
        assert!(
            super::editor_scope_bounds(&st).is_some(),
            "{what}: confined"
        );
        super::replace_all_matches(&win, &st, replacement);
        assert_eq!(text_of(&st), want, "{what}: in the selection");
        buf.undo();
        assert_eq!(text_of(&st), doc, "{what}: one Undo in the selection");
    }
}

/// TDD 11.26, 11.16: Replace All in a selection leaves the matches outside it.
#[gtktest::test]
fn replace_all_in_a_selection_of_crlf_lines_stays_inside_it() {
    let _teardown = crate::window::testkit::Teardown::new();
    let one = Searching::new("crlfinside");
    let doc = "one\r\ntwo\r\nthree\r\nfour\r\n";
    // `two` to the end of `three`, and with it only the line break between them. The second
    // query is one the engine finds the same matches for, the third one that names the `\r`.
    for (query, with, want) in [
        (r"\n", " ", "one\r\ntwo three\r\nfour\r\n"),
        (r"o\b|e\b", "x", "one\r\ntwx\r\nthrex\r\nfour\r\n"),
        (r"\r\n", " ", "one\r\ntwo three\r\nfour\r\n"),
    ] {
        one.search(doc, query, Some((5, 15)));
        super::replace_all_matches(&one.win, &one.st, with);
        assert_eq!(text_of(&one.st), want, "{query:?}");
    }
}

/// TDD 10.5: the caret is not left inside a line ending by the replacing around it.
#[gtktest::test]
fn replace_all_around_the_caret_leaves_it_out_of_a_line_ending() {
    let _teardown = crate::window::testkit::Teardown::new();
    let doc = "a\r\nfoo bar\r\nb\r\n";
    let win = replacing("crlfcaret", doc, r"\nfoo[^\n]*", "1 match");
    let st = state(&win).expect("a tab");
    let buf = &st.editor_buf;
    buf.place_cursor(&buf.iter_at_offset(6));
    super::replace_all_matches(&win, &st, "");
    assert_eq!(text_of(&st), "a\r\nb\r\n");
    buf.insert_interactive_at_cursor("x", true);
    assert_eq!(text_of(&st), "ax\r\nb\r\n");
}

/// Random numbers below what is asked for, the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }

    /// Text of a few short lines, blank ones and a missing last line ending among them.
    fn text(&mut self) -> String {
        const PIECES: [&str; 8] = ["a", "b", "é", " ", ".", "\n", "\n", "a"];
        let mut text: String = (0..self.below(18)).map(|_| self.pick(&PIECES)).collect();
        if !text.contains('\n') {
            text.push('\n');
        }
        text
    }

    /// A regular expression that says nothing of carriage returns.
    fn pattern(&mut self, depth: usize) -> String {
        const ATOMS: [&str; 21] = [
            "a", "b", "é", ".", r"\n", r"\n", r"\s", r"\S", r"\w", r"\W", r"\R", r"\b", r"\B", "^",
            "$", r"[^\n]", r"[^a]", r"[\s.]", r"\N", r"\r?", r"\r?\n",
        ];
        const REPEATS: [&str; 8] = ["", "", "", "*", "+", "?", "+?", "{2}"];
        const GROUPS: [&str; 8] = ["(", "(", "(?:", "(?=", "(?!", "(?<=", "(?<!", "(?>"];
        if depth == 0 || self.below(5) < 2 {
            let atom = self.pick(&ATOMS);
            return format!("{atom}{}", self.pick(&REPEATS));
        }
        let (one, other) = (self.pattern(depth - 1), self.pattern(depth - 1));
        match self.below(4) {
            0 => format!("{one}|{other}"),
            1 => format!("{}{one}){other}", self.pick(&GROUPS)),
            2 => format!("{one}{}{other})", self.pick(&GROUPS)),
            _ => format!("{one}{other}"),
        }
    }

    fn replacement(&mut self) -> String {
        const PIECES: [&str; 7] = ["x", " ", r"\n", r"\0", r"\1", r"\2", "a"];
        (0..self.below(4)).map(|_| self.pick(&PIECES)).collect()
    }
}

/// An open editor searching with regular expressions, asked one search after another.
struct Searching {
    win: gtk::ApplicationWindow,
    st: std::rc::Rc<crate::winstate::TabState>,
}

impl Searching {
    fn new(name: &str) -> Self {
        let win = replacing(name, "a", "a", "1 match");
        let st = state(&win).expect("a tab");
        Self { win, st }
    }

    /// Search `doc` for `query`, in the characters `within` of it or in all of it, and say
    /// what the readout does.
    fn search(&self, doc: &str, query: &str, within: Option<(i32, i32)>) -> String {
        let Self { win, st } = self;
        let confined = super::super::findbar::FIND_IN_SELECTION;
        win.change_action_state(confined, &false.to_variant());
        crate::window::actions::load_into_editor(&st.editor_buf, doc);
        if let Some((from, to)) = within {
            let buf = &st.editor_buf;
            buf.select_range(&buf.iter_at_offset(from), &buf.iter_at_offset(to));
            win.change_action_state(confined, &true.to_variant());
        }
        st.chrome().find_entry.set_text(query);
        *st.find_query.borrow_mut() = query.to_string();
        super::super::findbar::refresh_find(win, st);
        super::testkit::readout(win)
    }

    fn step(&self, action: &str) -> Option<(i32, i32)> {
        crate::window::actions::simple_action(&self.win, action)
            .expect("a step is registered")
            .activate(None);
        super::testkit::current_match(&self.st.editor_buf)
    }
}

/// `at`, chars into `lf`, in the same text with every line ending CRLF.
fn in_crlf(lf: &str, at: i32) -> i32 {
    at + lf.chars().take(at as usize).filter(|&c| c == '\n').count() as i32
}

/// What the regular-expression library finds in `text`, in chars, and what `with` makes of each.
/// `None` for a pattern that does not compile. Optimized, as the application and the editor's
/// engine have it: PCRE2 10.49 finds other matches without, for one of the patterns below.
fn found_by_the_library(text: &str, query: &str, with: &str) -> Option<Vec<((i32, i32), String)>> {
    use gtk::glib::{GString, Regex, RegexCompileFlags, RegexMatchFlags};
    let re = Regex::new(
        query,
        RegexCompileFlags::OPTIMIZE | RegexCompileFlags::MULTILINE | RegexCompileFlags::CASELESS,
        RegexMatchFlags::empty(),
    )
    .ok()??;
    let subject = GString::from(text);
    let info = crate::saferizer::regex_match::match_full(
        &re,
        subject.as_gstr(),
        RegexMatchFlags::NOTEMPTY,
    )
    .ok()?;
    let chars = |byte: i32| text[..byte as usize].chars().count() as i32;
    let mut found = Vec::new();
    while info.matches() {
        let (start, end) = info.fetch_pos(0).expect("a match has a place");
        let made = info
            .expand_references(with)
            .expect("a sound replacement")
            .expect("text");
        found.push(((chars(start), chars(end)), made.into()));
        info.next().expect("a small text");
    }
    Some(found)
}

/// `text` with each of `edits` made in it.
fn edited(text: &str, edits: &[((i32, i32), String)]) -> String {
    let mut out: Vec<char> = text.chars().collect();
    for ((start, end), with) in edits.iter().rev() {
        out.splice(*start as usize..*end as usize, with.chars());
    }
    out.into_iter().collect()
}

/// TDD 11.26: whatever the text and the pattern, a CRLF document finds what the same text
/// finds with LF endings, one after another and as many, and is replaced the same.
///
/// Judged by the regular-expression library on the LF text. The LF document open in the editor
/// judges the steps, where the editor's engine agrees with the library: it searches a few lines
/// at a time, and with an odd pattern finds other matches.
#[gtktest::test]
fn a_search_of_a_crlf_document_is_the_search_of_its_lf_twin() {
    let _teardown = crate::window::testkit::Teardown::new();
    let (unix, windows) = (Searching::new("twinlf"), Searching::new("twincrlf"));
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let mut cases: Vec<_> = [("one two\nthree.\n\nfour\nfive\n", r"(?<!\n)\n(?!\n)", " ")]
        .map(|(lf, query, with)| (lf.to_string(), query.to_string(), with.to_string()))
        .into();
    cases.extend((0..600).map(|_| (dice.text(), dice.pattern(3), dice.replacement())));
    let (mut found, mut twins, mut singles) = (0, 0, 0);
    for (lf, query, with) in cases {
        let crlf = lf.replace('\n', "\r\n");
        let chars = lf.chars().count();
        let within = (chars > 1 && dice.below(3) == 0).then(|| {
            let from = dice.below(chars - 1);
            (from as i32, (from + 1 + dice.below(chars - from)) as i32)
        });
        let place = |(from, to)| (in_crlf(&lf, from), in_crlf(&lf, to));
        let what = format!("{query:?} by {with:?} in {lf:?}, {within:?}");
        let shown = windows.search(&crlf, &query, within.map(place));
        let library = found_by_the_library(&lf, &query, &with);
        // The engine refuses a few that the library takes, whatever the line endings.
        if library.is_none() || shown == super::INVALID_PATTERN_LABEL {
            assert_eq!(shown, super::INVALID_PATTERN_LABEL, "{what}");
            assert_eq!(unix.search(&lf, &query, within), shown, "{what}");
            continue;
        }
        let mut want = library.expect("it compiled");
        want.retain(|&((start, end), _)| within.is_none_or(|(lo, hi)| lo <= start && end <= hi));
        let count = want.len();
        found += usize::from(count > 0);
        let says = match count {
            0 => "No matches".to_string(),
            1 => "1 match".to_string(),
            _ => format!("{count} matches"),
        };
        assert_eq!(shown, says, "{what}");
        let whole = (0, windows.st.editor_buf.char_count());
        let lit = super::listed_editor_matches(&windows.st)
            .unwrap_or_else(|| super::editor_matches_between(&windows.st, whole).into());
        let spans: Vec<_> = want.iter().map(|&(span, _)| span).collect();
        let mapped: Vec<_> = spans.iter().copied().map(place).collect();
        assert_eq!(*lit, *mapped, "{what}: the highlight");
        if count == 0 {
            continue;
        }

        let engine_agrees = {
            unix.search(&lf, &query, within);
            let bounds = within.unwrap_or((0, unix.st.editor_buf.char_count()));
            super::editor_matches_between(&unix.st, bounds) == spans
        };
        if engine_agrees {
            twins += 1;
            for step in ["find-next", "find-previous"] {
                for n in 0..=count.min(4) {
                    let want = unix.step(step).map(place);
                    assert_eq!(windows.step(step), want, "{what}: {step} {n}");
                }
            }
        }

        // One by one, each found in the text the one before left.
        windows.step("find-next");
        for n in 0..3 {
            let current = super::testkit::current_match(&windows.st.editor_buf);
            let left = text_of(&windows.st);
            let Some(current) = current.filter(|_| left.contains('\n')) else {
                break; // and with no ending left, nothing says what kind the document has
            };
            let left = left.replace("\r\n", "\n");
            let edit = (found_by_the_library(&left, &query, &with)
                .expect("it compiled")
                .into_iter())
            .find(|&((from, to), _)| (in_crlf(&left, from), in_crlf(&left, to)) == current)
            .unwrap_or_else(|| panic!("{what}: {current:?} is no match in {left:?}"));
            super::replace_current_match(&windows.win, &windows.st, &with);
            super::testkit::readout(&windows.win);
            let want = edited(&left, &[edit]).replace('\n', "\r\n");
            assert_eq!(text_of(&windows.st), want, "{what}: Replace {n}");
            singles += 1;
        }

        // All at once, each match as it was found and as many as the count said.
        windows.search(&crlf, &query, within.map(place));
        super::replace_all_matches(&windows.win, &windows.st, &with);
        let made = crate::winstate::statusbar::replacements_made(count as u32);
        assert!(footer(&windows.st).contains(&made), "{what}: {made}");
        let want = edited(&lf, &want).replace('\n', "\r\n");
        assert_eq!(text_of(&windows.st), want, "{what}: Replace All");
        windows.st.editor_buf.undo();
        assert_eq!(text_of(&windows.st), crlf, "{what}: one Undo");
        super::testkit::until_readout(&windows.win, &says, &what);
    }
    assert!(
        found > 200 && twins > 150 && singles > 300,
        "{found} searches found something, {twins} twins, {singles} replaced singly"
    );
}

/// The matches the reader is shown are this application's to light where the engine finds
/// others, and the engine's again once an edit leaves no CRLF; a closed bar lights none.
#[gtktest::test]
fn the_highlight_is_the_engines_only_where_it_finds_the_same() {
    let _teardown = crate::window::testkit::Teardown::new();
    use sourceview::prelude::*;
    let one = Searching::new("twinlit");
    let buf = &one.st.editor_buf;
    let lit = || -> Vec<i32> {
        let tag = buf.tag_table().lookup(super::EDITOR_SCOPE_HL_TAG);
        (0..buf.char_count())
            .filter(|&at| (tag.as_ref()).is_some_and(|tag| buf.iter_at_offset(at).has_tag(tag)))
            .collect()
    };
    let shown = one.search("one\r\ntwo\r\nthree\r\n", r"(?<=e)\n", None);
    assert_eq!(shown, "2 matches");
    assert_eq!(lit(), [3, 4, 15, 16]);
    assert!(!one.st.search_context.is_highlight());

    buf.insert(&mut buf.start_iter(), "e\r\n");
    super::testkit::until_readout(&one.win, "3 matches", "the edit");
    assert_eq!(lit(), [1, 2, 6, 7, 18, 19]);

    buf.set_text("one\ntwo\nthree\n");
    super::testkit::until_readout(&one.win, "2 matches", "LF endings");
    assert!(lit().is_empty());
    assert!(one.st.search_context.is_highlight());

    one.search("one\r\n", r"(?<=e)\n", None);
    one.st
        .chrome()
        .find_entry
        .emit_by_name::<()>("stop-search", &[]);
    assert!(lit().is_empty());
    assert!(!one.st.search_context.is_highlight());
    buf.insert(&mut buf.start_iter(), "e\r\n");
    super::testkit::readout_after_quiet(&one.win);
    assert!(lit().is_empty(), "edited with the bar closed");
    crate::window::actions::simple_action(&one.win, "find")
        .expect("win.find is registered")
        .activate(None);
    super::testkit::until_readout(&one.win, "2 matches", "the bar again");
    assert_eq!(lit(), [1, 2, 6, 7]);
}

/// Ends the whole run if the test has not finished in time: a search or a replacement that
/// never returns holds the main thread, so nothing inside the test can stop it.
struct Deadline {
    /// Dropped with the holder, which is what tells the watcher to stand down.
    _done: std::sync::mpsc::Sender<()>,
}

impl Deadline {
    fn of(seconds: u64, what: &'static str) -> Self {
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let waited = finished.recv_timeout(std::time::Duration::from_secs(seconds));
            if waited == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                eprintln!("{what} had not returned after {seconds} s");
                std::process::abort();
            }
        });
        Self { _done: done }
    }
}

fn run(win: &gtk::ApplicationWindow, action: &str) {
    crate::window::actions::simple_action(win, action)
        .expect("the action is registered")
        .activate(None);
}

fn made(st: &crate::winstate::TabState, count: u32) -> bool {
    footer(st).contains(&crate::winstate::statusbar::replacements_made(count))
}

/// TDD 11.27: every match the count shows is replaced, by what the replacement makes of it, in
/// Replace All, in a selection and one at a time, and one Undo takes each back. Each of these
/// came out wrong while the editor's engine replaced them: a match that needs the text after
/// it, with another starting where it ends, or whose surroundings the replacement before it
/// had changed.
#[gtktest::test]
fn every_match_counted_is_replaced() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _deadline = Deadline::of(120, "a replacement");
    for (i, (doc, query, with, count, all, first)) in [
        ("aa", "(ab?)", r"<\1>", 2, "<a><a>", "<a>a"),
        ("aa", "(ab?)", r"x\1", 2, "xaxa", "xaa"),
        ("aa", "ab?", "Z", 2, "ZZ", "Za"),
        ("aa", "ab?", "Za", 2, "ZaZa", "Zaa"),
        ("aaaa", "(?<!b)a", "b", 4, "bbbb", "baaa"),
        ("x y z", r"\b\w\b", "ab", 3, "ab ab ab", "ab y z"),
        (
            "one\ntwo\n",
            "(o)",
            r"\1\r",
            2,
            "o\nne\ntwo\r\n",
            "o\nne\ntwo\n",
        ),
        ("oooo", "(o)", r"\1\r", 4, "o\no\no\no\n", "o\nooo"),
        (
            "o\no\n\no\n",
            "(o)",
            r"\1\r",
            3,
            "o\r\no\r\n\no\r\n",
            "o\r\no\n\no\n",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let shown = format!("{count} matches");
        let what = format!("{query:?} by {with:?} in {doc:?}");

        let win = replacing(&format!("counted{i}"), doc, query, &shown);
        let st = state(&win).expect("a tab");
        super::replace_all_matches(&win, &st, with);
        assert_eq!(text_of(&st), all, "{what}: Replace All");
        assert!(made(&st, count), "{what}: {:?}", footer(&st));
        st.editor_buf.undo();
        assert_eq!(text_of(&st), doc, "{what}: one Undo");

        let win = replacing(&format!("countedsel{i}"), doc, query, &shown);
        let st = state(&win).expect("a tab");
        let buf = &st.editor_buf;
        buf.select_range(&buf.start_iter(), &buf.end_iter());
        win.change_action_state(super::super::findbar::FIND_IN_SELECTION, &true.to_variant());
        super::replace_all_matches(&win, &st, with);
        assert_eq!(text_of(&st), all, "{what}: in the selection");

        let win = replacing(&format!("countedone{i}"), doc, query, &shown);
        let st = state(&win).expect("a tab");
        run(&win, "find-next");
        super::replace_current_match(&win, &st, with);
        assert_eq!(text_of(&st), first, "{what}: Replace");
        st.editor_buf.undo();
        assert_eq!(text_of(&st), doc, "{what}: one Undo of Replace");
    }
}

/// TDD 11.27: with a regular expression an escape means the same with a group in the
/// replacement and without one, in Replace and Replace All; a literal search inserts what was
/// typed; a malformed replacement changes nothing and says so.
#[gtktest::test]
fn an_escape_means_the_same_with_and_without_a_group() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (i, (with, want)) in [
        (r"\n", "a\nb"),
        (r"\t", "a\tb"),
        (r"\\n", r"a\nb"),
        (r"\0\n", "a-\nb"),
    ]
    .into_iter()
    .enumerate()
    {
        let win = replacing(&format!("escape{i}"), "a-b", "-", "1 match");
        let st = state(&win).expect("a tab");
        super::replace_all_matches(&win, &st, with);
        assert_eq!(text_of(&st), want, "{with:?}: Replace All");
        st.editor_buf.undo();
        run(&win, "find-next");
        super::replace_current_match(&win, &st, with);
        assert_eq!(text_of(&st), want, "{with:?}: Replace");
    }

    for (name, with, doc) in [("badall", "\\", "a-b"), ("badnone", "\\", "ab")] {
        let readout = if doc == "ab" { "No matches" } else { "1 match" };
        let win = replacing(name, doc, "-", readout);
        let st = state(&win).expect("a tab");
        super::replace_all_matches(&win, &st, with);
        assert_eq!(text_of(&st), doc, "{name}: Replace All");
        assert_eq!(
            super::testkit::readout_now(&win),
            super::INVALID_PATTERN_LABEL
        );
    }
    let win = replacing("badone", "a-b", "-", "1 match");
    let st = state(&win).expect("a tab");
    run(&win, "find-next");
    super::replace_current_match(&win, &st, "\\");
    assert_eq!(text_of(&st), "a-b", "Replace");
    assert_eq!(
        super::testkit::readout_now(&win),
        super::INVALID_PATTERN_LABEL
    );

    let app = test_app("com.extollit.scribobulate.integrationtest.literal");
    let win = crate::window::new_window(&app, "literal", "a-b-", None);
    win.change_action_state("view-mode", &"edit".to_variant());
    search(&win, "-");
    let st = state(&win).expect("a tab");
    super::testkit::until_readout(&win, "2 matches", "the count");
    run(&win, "find-next");
    super::replace_current_match(&win, &st, r"\n");
    assert_eq!(text_of(&st), r"a\nb-", "literal Replace");
    super::replace_all_matches(&win, &st, r"\1");
    assert_eq!(text_of(&st), r"a\nb\1", "literal Replace All");
}

/// TDD 11.26: a line break put in by either kind of search ends its line as that line ends,
/// however the replacement spells it.
#[gtktest::test]
fn a_line_break_put_into_a_crlf_document_is_a_crlf() {
    let _teardown = crate::window::testkit::Teardown::new();
    for (i, with) in [r"\r", r"\n", r"\r\n"].into_iter().enumerate() {
        let win = replacing(&format!("crbreak{i}"), "ae\r\nf\r\n", "e", "1 match");
        let st = state(&win).expect("a tab");
        super::replace_all_matches(&win, &st, with);
        assert_eq!(text_of(&st), "a\r\n\r\nf\r\n", "{with:?}");
    }
    let app = test_app("com.extollit.scribobulate.integrationtest.crliteral");
    let win = crate::window::new_window(&app, "crliteral", "ae\r\nfe", None);
    win.change_action_state("view-mode", &"edit".to_variant());
    search(&win, "e");
    let st = state(&win).expect("a tab");
    super::testkit::until_readout(&win, "2 matches", "the count");
    super::replace_all_matches(&win, &st, "\n");
    assert_eq!(
        text_of(&st),
        "a\r\n\r\nf\r\n",
        "a literal replacement holding a break"
    );
}

/// TDD 11.28: `\C` in a regular expression is refused as a malformed pattern, before the
/// editor's engine, which never returns from some searches for it, is given it. An escaped
/// backslash before a `C`, quoted characters and a literal search are not that escape.
#[gtktest::test]
fn a_query_for_one_byte_is_refused_in_either_pane() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _deadline = Deadline::of(60, "a search for one byte");
    let doc = "\"\n\n \néa\n\\C";
    let app = test_app("com.extollit.scribobulate.integrationtest.onebyte");
    let win = crate::window::new_window(&app, "onebyte", doc, None);
    win.present();
    win.change_action_state("view-mode", &"edit".to_variant());
    win.change_action_state("find-regex", &true.to_variant());
    search(&win, "a");
    let st = state(&win).expect("a tab");
    let buf = &st.editor_buf;
    buf.select_range(&buf.start_iter(), &buf.end_iter());
    win.change_action_state(super::super::findbar::FIND_IN_SELECTION, &true.to_variant());

    let refused = super::INVALID_PATTERN_LABEL;
    for query in ["\n|\\C?|\\R", r"\C", r"a\Cb", r"[\C]", r"\Q\E\C"] {
        super::testkit::type_query(&win, query);
        super::testkit::until_readout(&win, refused, query);
        super::replace_all_matches(&win, &st, "x");
        assert_eq!(text_of(&st), doc, "{query:?}: nothing to replace");
    }
    for query in [r"\\C", r"\Q\C\E", r"(?#\C)\\C"] {
        super::testkit::type_query(&win, query);
        super::testkit::until_readout(&win, "1 match", query);
    }
    win.change_action_state("find-regex", &false.to_variant());
    super::testkit::type_query(&win, r"\C");
    super::testkit::until_readout(&win, "1 match", "a literal search");

    win.change_action_state("find-regex", &true.to_variant());
    super::testkit::until_readout(&win, refused, "the toggle back");
    win.change_action_state("view-mode", &"preview".to_variant());
    super::testkit::type_query(&win, "\n|\\C?|\\R");
    super::testkit::until_readout(&win, refused, "in the preview");
}

/// TDD 11.27: Replace All, and Undo and Redo of it, refresh what follows the document once,
/// not once for each of the matches.
#[gtktest::test]
fn a_replace_all_and_its_undo_refresh_once() {
    use crate::window::tabs::refresh_passes;
    let _teardown = crate::window::testkit::Teardown::new();
    let doc = "line\n".repeat(300);
    let win = replacing("refreshonce", &doc, r"\n", "300 matches");
    let st = state(&win).expect("a tab");
    refresh_passes::take();
    super::replace_all_matches(&win, &st, r"\n> ");
    let replace = refresh_passes::take();
    let replaced = text_of(&st);
    st.editor_buf.undo();
    let undo = refresh_passes::take();
    assert_eq!(text_of(&st), doc);
    st.editor_buf.redo();
    let redo = refresh_passes::take();
    assert_eq!(text_of(&st), replaced);
    for (what, passes) in [("Replace All", replace), ("Undo", undo), ("Redo", redo)] {
        assert!((1..=4).contains(&passes), "{what}: {passes} refreshes");
    }
    // The refreshes are only put off: the title says the document is changed again.
    st.editor_buf.undo();
    assert!(!st.is_dirty(), "Undo back to the saved text is clean");
}

/// The chars this application's highlight is on.
fn lit(st: &crate::winstate::TabState) -> usize {
    let buf = &st.editor_buf;
    let tag = buf.tag_table().lookup(super::EDITOR_SCOPE_HL_TAG);
    (0..buf.char_count())
        .filter(|&at| (tag.as_ref()).is_some_and(|tag| buf.iter_at_offset(at).has_tag(tag)))
        .count()
}

/// TDD 11.19: the editor keeps no highlight of this application's while the preview is the
/// pane searched; TDD 11.26: a bar closed and opened again lights the matches again.
#[gtktest::test]
fn the_applications_highlight_leaves_and_returns() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = replacing("litpane", "one\r\ntwo\r\n", r"(?<=e)\n", "1 match");
    win.present();
    let st = state(&win).expect("a tab");
    assert!(lit(&st) > 0, "precondition: lit by the application");

    st.chrome()
        .find_entry
        .emit_by_name::<()>("stop-search", &[]);
    assert_eq!(lit(&st), 0, "a closed bar");
    run(&win, "find");
    super::testkit::until_readout(&win, "1 match", "reopened");
    assert!(lit(&st) > 0, "lit again");

    win.change_action_state("view-mode", &"split".to_variant());
    st.chrome()
        .focused_pane
        .set(crate::winstate::FocusedPane::Preview);
    super::super::findbar::retarget_find_to_focused_pane(&win);
    assert_eq!(lit(&st), 0, "the preview is searched");
}

/// TDD 11.16: releasing the passage counts the whole document again, with its text unchanged.
#[gtktest::test]
fn releasing_the_passage_counts_the_whole_document_again() {
    let _teardown = crate::window::testkit::Teardown::new();
    let win = replacing("released", "a\na\na\n", "(a)", "3 matches");
    let st = state(&win).expect("a tab");
    let buf = &st.editor_buf;
    let confined = super::super::findbar::FIND_IN_SELECTION;
    buf.select_range(&buf.start_iter(), &buf.iter_at_offset(3));
    win.change_action_state(confined, &true.to_variant());
    super::testkit::until_readout(&win, "2 matches", "confined");
    win.change_action_state(confined, &false.to_variant());
    super::testkit::until_readout(&win, "3 matches", "released");
}

/// TDD 11.26, 11.27: a match of the `\r` alone and one of the `\n` after it are replaced
/// without any step, of the edit, of Undo or of Redo, leaving half a CRLF for the buffer to
/// make a `\n` of: Undo gives the document back exactly, and Redo the replacement.
#[gtktest::test]
fn undo_of_a_replacement_gives_every_line_ending_back() {
    let _teardown = crate::window::testkit::Teardown::new();
    let one = Searching::new("undoendings");
    let (win, st) = (&one.win, &one.st);
    let buf = &st.editor_buf;
    let mixed = "a\r\n\r\nb\r\nc";
    for (doc, query, with, count, all) in [
        ("a\r\nb\r\nc", r"[\r\n]", " ", 4, "a  b  c"),
        ("a\r\nb\r\nc", r"\r|\n", "", 4, "abc"),
        ("a\r\nb\r\nc", r"[\s]|\r", "_", 4, "a__b__c"),
        (mixed, r"[^a-z\r]|\r", "-", 6, "a----b--c"),
        ("a\r\nb\r\nc", r"\r", "", 2, "a\nb\nc"),
        ("a\r\nb\r\nc", r"\r", " ", 2, "a \nb \nc"),
    ] {
        let what = format!("{query:?} by {with:?} in {doc:?}");
        let undone = || {
            let after = text_of(st);
            buf.undo();
            assert_eq!(text_of(st), doc, "{what}: Undo");
            buf.redo();
            assert_eq!(text_of(st), after, "{what}: Redo");
            buf.undo();
        };

        one.search(doc, query, None);
        super::replace_all_matches(win, st, with);
        assert_eq!(text_of(st), all, "{what}: Replace All");
        assert!(made(st, count), "{what}: {:?}", footer(st));
        undone();

        // In a passage: all of it, and one that begins between the two.
        let whole = (0, doc.chars().count() as i32);
        one.search(doc, query, Some(whole));
        super::replace_all_matches(win, st, with);
        assert_eq!(text_of(st), all, "{what}: in the passage");
        undone();
        one.search(doc, query, Some((2, whole.1)));
        super::replace_all_matches(win, st, with);
        undone();

        // One at a time, then every step taken back.
        one.search(doc, query, None);
        one.step("find-next");
        let mut steps = vec![doc.to_string()];
        for _ in 0..count {
            super::replace_current_match(win, st, with);
            super::testkit::readout(win);
            if steps.last() != Some(&text_of(st)) {
                steps.push(text_of(st));
            }
        }
        assert!(steps.len() > 1, "{what}: Replace did something");
        for want in steps.iter().rev().skip(1) {
            buf.undo();
            assert_eq!(&text_of(st), want, "{what}: Undo of Replace");
        }
        for want in steps.iter().skip(1) {
            buf.redo();
            assert_eq!(&text_of(st), want, "{what}: Redo of Replace");
        }
    }

    // A literal query of one half of an ending.
    win.change_action_state("find-regex", &false.to_variant());
    for query in ["\r", "\n", "\r\n"] {
        for with in ["", " "] {
            let doc = "a\r\nb\r\nc";
            one.search(doc, query, None);
            super::replace_all_matches(win, st, with);
            let after = text_of(st);
            assert_ne!(after, doc, "literal {query:?}");
            buf.undo();
            assert_eq!(text_of(st), doc, "literal {query:?} by {with:?}: Undo");
            buf.redo();
            assert_eq!(text_of(st), after, "literal {query:?} by {with:?}: Redo");
        }
    }
}

/// TDD 11.28: no spelling of the pattern around it gets `\C` through, and neither pane ends
/// the application over it.
#[gtktest::test]
fn a_one_byte_escape_behind_a_class_is_refused() {
    let _teardown = crate::window::testkit::Teardown::new();
    let _deadline = Deadline::of(60, "a search for one byte");
    let one = Searching::new("hiddenbyte");
    for query in [
        r"[(?#]\C",
        r"[\Q]\E(?#]\C",
        "(?x) #(?#\n\\C",
        "(?x) #\\Q\n\\C",
    ] {
        assert_eq!(
            one.search("(é", query, None),
            super::INVALID_PATTERN_LABEL,
            "{query:?}"
        );
    }
}

/// TDD 11.27: a replacement naming a number that is no character is malformed, and changes
/// nothing.
#[gtktest::test]
fn a_replacement_naming_no_character_is_malformed() {
    let _teardown = crate::window::testkit::Teardown::new();
    let one = Searching::new("nocharacter");
    let (win, st) = (&one.win, &one.st);
    for with in [r"\x{d800}", r"b\x{dfff}", r"\x{110000}", r"\x{100000041}"] {
        one.search("abc", "a", None);
        super::replace_all_matches(win, st, with);
        assert_eq!(text_of(st), "abc", "{with}: Replace All");
        assert_eq!(
            super::testkit::readout_now(win),
            super::INVALID_PATTERN_LABEL
        );
        one.search("abc", "a", None);
        one.step("find-next");
        super::replace_current_match(win, st, with);
        assert_eq!(text_of(st), "abc", "{with}: Replace");
        assert_eq!(
            super::testkit::readout_now(win),
            super::INVALID_PATTERN_LABEL
        );
    }
    for (with, want) in [
        (r"\x{e9}", "ébc"),
        (r"\x{10FFFF}", "\u{10ffff}bc"),
        (r"\\x{d800}", r"\x{d800}bc"),
    ] {
        one.search("abc", "a", None);
        super::replace_all_matches(win, st, with);
        assert_eq!(text_of(st), want, "{with}");
    }
}

/// TDD 11.27: a pattern that takes more work than the library allows finds no more matches,
/// in either pane, and the application goes on.
#[gtktest::test]
fn a_pattern_past_the_match_limit_finds_nothing_more() {
    let _teardown = crate::window::testkit::Teardown::new();
    let one = Searching::new("matchlimit");
    let (win, st) = (&one.win, &one.st);
    // One match before the text the pattern gives up on.
    let doc = format!("ab\n{}", "a".repeat(5000));
    assert_eq!(one.search(&doc, "(a+)+b", None), "1 match");
    super::replace_all_matches(win, st, "x");
    assert_eq!(text_of(st), format!("x\n{}", "a".repeat(5000)));
    st.editor_buf.undo();
    win.change_action_state("view-mode", &"preview".to_variant());
    super::testkit::type_query(win, "(a+)+b|z");
    super::testkit::until_readout(win, "1 match", "in the preview");
}

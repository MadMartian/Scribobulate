//! The test-architecture checks (4, 5, 5b), the tracked-path legality check (12), the
//! PowerShell encoding check (14) and the held-reference row check (24).
//!
//! The first three share a failure mode rather than a subject: each guards something that
//! breaks SILENTLY, where the tree still builds, every test still passes, and the only
//! symptom is a test body that quietly stopped running.

use super::{fail, header, pass};
use crate::lint::contract::illegal_tracked_paths;
use crate::lint::patterns as rx;
use crate::lint::Tree;
use std::collections::BTreeSet;

/// Check 4 — the module list in `src/lib.rs` and `src/gtk_suite.rs` has not drifted.
///
/// `src/gtk_suite.rs` is a SECOND CRATE ROOT (a `harness = false` target that runs the GTK
/// bodies on the process main thread). It has to re-declare `src/lib.rs`'s module list, and
/// that duplication fails SILENTLY: a new top-level module added to `lib.rs` and not to the
/// suite root simply drops every `#[gtktest::test]` body inside it from the suite. Nothing
/// errors, no test fails, and the only visible symptom is a case count nobody has memorised
/// — on the platform where the suite is the ONLY way those bodies run at all.
///
/// Only plain `mod x;` lines are compared, which is what makes `suite_registry` (cfg-gated
/// in the lib, unconditional in the suite root) and the `#[cfg(unix)]`/`#[cfg(windows)]`
/// modules compare equal rather than reading as drift.
pub fn module_list_drift(tree: &Tree) -> bool {
    header(
        "4",
        "module list drift between src/lib.rs and src/gtk_suite.rs",
    );
    let lib = modules(tree, "src/lib.rs");
    let suite = modules(tree, "src/gtk_suite.rs");
    let only_lib: Vec<&String> = lib.difference(&suite).collect();
    let only_suite: Vec<&String> = suite.difference(&lib).collect();

    let mut ok = true;
    if !only_lib.is_empty() {
        ok = fail(
            "declared in src/lib.rs but MISSING from src/gtk_suite.rs:",
            &only_lib
                .iter()
                .map(|name| (*name).clone())
                .collect::<Vec<_>>(),
            &["Every #[gtktest::test] in these modules is silently absent from the suite."],
        );
    }
    if !only_suite.is_empty() {
        ok = fail(
            "declared in src/gtk_suite.rs but not in src/lib.rs:",
            &only_suite
                .iter()
                .map(|name| (*name).clone())
                .collect::<Vec<_>>(),
            &[],
        );
    }
    if ok {
        return pass();
    }
    false
}

/// Check 5 — `#[gtk::test]` has not come back in `src/`.
///
/// The attribute still exists and still works — it is simply the wrong choice here, and
/// choosing it is INVISIBLE: the test passes on Linux, so nothing fails, while the body is
/// absent from `src/gtk_suite.rs`'s main-thread run and therefore from the only run
/// available on a platform where GTK must initialise on the main thread.
///
/// The enforcement ladder is convention → lint → compiler. A clippy `disallowed-methods`
/// ban cannot reach an attribute macro and the compiler cannot be made to care, so a lint
/// is the strongest rung available.
///
/// Deliberately NOT widened past `src/*.rs`: `tests/` and `gtktest/` name the banned
/// attribute in doc comments by necessity (gtktest's whole purpose is to replace it), and a
/// check with false positives gets disabled while an incomplete one gets extended.
pub fn legacy_gtk_test_attribute(tree: &Tree) -> bool {
    header("5", "#[gtk::test] used instead of #[gtktest::test]");
    let mut findings = Vec::new();
    for (name, text) in tree.subset_texts(|path| path.starts_with("src/") && path.ends_with(".rs"))
    {
        for (index, line) in text.lines().enumerate() {
            if line.trim() == "#[gtk::test]" {
                findings.push(format!("{name}:{}:{line}", index + 1));
            }
        }
    }
    if findings.is_empty() {
        return pass();
    }
    fail(
        "these bodies would be absent from the main-thread suite:",
        &findings,
        &["Replace with #[gtktest::test] (drop-in; no other change needed)."],
    )
}

/// Check 5b — the same attribute, PRESCRIBED IN PROSE.
///
/// RATIFIED BY THE OPERATOR (2026-07-31). Check 5 greps `src/*.rs`, so it can only ever see
/// a developer who has already written the wrong thing — it cannot see the DOCUMENT that
/// told them to. QA round 4 found `sdd/POLICY.md` instructing `#[gtk::test]` in its testing
/// section while check 5 rejected that exact attribute: two artifacts, each internally
/// correct, enforcing opposite things, and neither able to detect the other. A reader
/// obeying the written rule was punished by the automated one (GEP-26).
///
/// THE DISCRIMINATOR, and the reason this is not a blanket grep: these documents MUST be
/// able to name the banned attribute — the paragraph explaining why it is banned says it
/// three times, and a gate that failed on that would be unable to tell a MENTION from a
/// USE, and so guaranteed to be disabled. A legitimate mention always contrasts the two
/// attributes; a stale PRESCRIPTION stands alone.
///
/// THE INPUT SET IS HALF THIS GATE (GEP-3): only documents that INSTRUCT are scanned,
/// and the set comes from the contract's `prescriptive` class, not a literal here.
/// `sdd/ANTI-PATTERNS.md` and the review reports are excluded on purpose — the register
/// DESCRIBES a past state and a report QUOTES the defect verbatim, which is the point of a
/// report. Add a document to the class only if a reader could reasonably ACT on its wording.
pub fn legacy_attribute_prescribed(tree: &Tree) -> bool {
    header(
        "5b",
        "#[gtk::test] PRESCRIBED in prose without naming the replacement",
    );
    let documents: Vec<(String, String)> = tree
        .scan
        .prescriptive
        .iter()
        .map(|path| {
            (
                path.clone(),
                tree.text(path).unwrap_or_default().to_string(),
            )
        })
        .collect();
    let findings: Vec<String> = rx::prose_prescriptions(&documents)
        .into_iter()
        .map(|hit| format!("{}:{}: {}", hit.file, hit.line, hit.text))
        .collect();
    if findings.is_empty() {
        return pass();
    }
    fail(
        "prose prescribing the attribute check 5 rejects:",
        &findings,
        &[
            "A reader who obeys this breaks the build. Name #[gtktest::test] in the",
            "same paragraph, so the passage reads as a contrast rather than an",
            "instruction.",
        ],
    )
}

/// Check 12 — no tracked path is one Windows refuses to check out.
///
/// `< > : " | ? *`, a trailing dot or space, a control character, or a reserved device name
/// makes `git checkout` refuse the WHOLE tree — "error: invalid path", nothing applied.
/// Every Windows clone, and any Windows user landing on or bisecting through the commit, is
/// blocked.
///
/// MEASURED, and it is why this check exists rather than being a theoretical nicety: an
/// unquoted `sed -i 's|a|b|'` had its `|` eaten by the shell, wrote the replacement half to
/// disk AS A FILENAME, and `git add -A` committed it. Nothing on Linux or macOS noticed —
/// not fmt, not clippy, not the suite, not the other checks here. Only the Windows seat
/// could see it, one fetch later, and only by being blocked.
///
/// INPUT SET IS `git ls-files`, DELIBERATELY — not the scan contract. The scan is a curated
/// list and that file landed in the repo ROOT, outside it; a check whose input set is
/// narrower than its hazard is GEP-1's species.
///
/// PLANTING A TEST CASE IS PLATFORM-SPECIFIC, and the platform this check defends fights
/// hardest against arming it. On Linux/macOS: `touch 'bad|name.txt' && git add`. On Windows
/// the working-tree file cannot be created at all, and even `git update-index` refuses it —
/// the plant needs the guard off:
///
/// ```text
/// git -c core.protectNTFS=false update-index --add --cacheinfo "100644,<sha>,bad|name.txt"
/// git -c core.protectNTFS=false update-index --force-remove "bad|name.txt"
/// ```
///
/// REMOVE PLANTS BY EXPLICIT NAME. Do not pipe this check's output into a `git rm --cached`
/// loop: a planted path containing a TAB is re-split by the reader, the loop then hands git
/// a pathspec nobody intended, and it staged the deletion of 341 tracked files here before
/// `git checkout -- .` put them back. The cleanup for a check about dangerous filenames
/// must not itself be filename-driven.
pub fn windows_illegal_paths(tree: &Tree) -> bool {
    header("12", "paths Windows cannot check out");
    match illegal_tracked_paths(&tree.repo) {
        Err(why) => fail(&why, &[], &[]),
        Ok(bad) if bad.is_empty() => pass(),
        Ok(bad) => fail(
            "tracked path(s) illegal on Win32 (git checkout refuses the whole tree):",
            &bad.iter()
                .map(|path| format!("{path:?}"))
                .collect::<Vec<_>>(),
            &[],
        ),
    }
}

/// The plain `mod x;` names a crate root declares.
fn modules(tree: &Tree, path: &str) -> BTreeSet<String> {
    tree.text(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| rx::mod_decl_rx().captures(line))
        .filter_map(|caps| Some(caps.get(2)?.as_str().to_string()))
        .collect()
}

/// Check 14 — every `.ps1` in the scan set carries a UTF-8 BOM or is pure ASCII.
///
/// Windows PowerShell 5.1 — the interpreter on a stock Windows box, and the one
/// `packaging/windows/pipeline.ps1` is run under — decodes a BOM-LESS script as the system
/// ANSI code page, not UTF-8. A UTF-8 em-dash in a comment then arrives as two mojibake
/// characters; the same bytes inside a STRING LITERAL or a regex reach the runtime as the
/// wrong characters, so the script does not merely look wrong, it behaves differently. The
/// file still parses, so nothing fails: this is a silent-divergence check like 4 and 5
/// above, not a style rule.
///
/// The invariant is BOM **or** pure ASCII, because either one removes the ambiguity: a BOM
/// tells 5.1 the encoding outright, and a file with no byte above 0x7F decodes identically
/// under every code page it could pick. A BOM is the stronger fix and the one to prefer —
/// it keeps non-ASCII safe anywhere in the file, literals included.
///
/// LINUX AND macOS CAN CHECK IT, which is why it lives here rather than on the Windows
/// seat: the hazard is a byte sequence, so the platform that cannot RUN the file is
/// perfectly able to read it. A check only Windows could run would be a check that fires
/// after the commit that broke it, on the one seat that is not authoring it.
pub fn powershell_encoding(tree: &Tree) -> bool {
    header(
        "14",
        "a .ps1 must carry a UTF-8 BOM or contain no byte above 0x7F",
    );
    let mut findings = Vec::new();
    for path in tree.scan.paths.iter().filter(|p| p.ends_with(".ps1")) {
        // BYTES, not `Tree::text`: the question is what the file's first three bytes are
        // and whether any byte is above 0x7F, and both facts are erased by a lossy decode.
        let Ok(bytes) = std::fs::read(tree.repo.join(path)) else {
            findings.push(format!("{path} is unreadable"));
            continue;
        };
        if let Some((at, byte)) = ps1_encoding_violation(&bytes) {
            findings.push(format!(
                "{path} — byte 0x{byte:02X} at offset {at} in a BOM-less file"
            ));
        }
    }
    if findings.is_empty() {
        return pass();
    }
    fail(
        "non-ASCII byte(s) in a BOM-less .ps1 (Windows PowerShell 5.1 reads these as ANSI):",
        &findings,
        &[
            "Add a UTF-8 BOM to the file, or keep it pure ASCII. The BOM is the stronger",
            "fix: it makes non-ASCII safe anywhere in the file, string literals included.",
        ],
    )
}

/// The predicate behind check 14: the offset and value of the first byte above 0x7F in a
/// file that carries no UTF-8 BOM, or `None` when the file is safe.
///
/// SEPARATE FROM THE CHECK so it can be exercised against the two fixtures under
/// `tests/fixtures/encoding/`, which are deliberately malformed and therefore excluded
/// from the scan set. A gate must be proven to FIRE, and the only way to prove this one
/// fires is to hand it bytes that must trip it.
pub fn ps1_encoding_violation(bytes: &[u8]) -> Option<(usize, u8)> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return None;
    }
    bytes
        .iter()
        .position(|byte| *byte > 0x7F)
        .map(|at| (at, bytes[at]))
}

/// Check 15 — a `match` over pulldown-cmark's vocabulary carries no UNANNOTATED
/// wildcard arm.
///
/// TDD 2.25 already requires the renderer's event dispatchers to match `Event`, `Tag`
/// and `TagEnd` EXHAUSTIVELY, so that a parser upgrade adding a construct fails to
/// compile rather than rendering it as nothing. The rule was sound and its MEMBERSHIP
/// was not: `sourcemap::classify` is a fourth dispatcher over the same vocabulary that
/// nobody had counted among the three, and it ended in `_ => return None`. Raw HTML
/// therefore put a `U+FFFC` in the buffer, earned no copy node, and silently omitted
/// its construct from copied source — for as long as `<picture>` had existed, with
/// every gate green.
///
/// So the check DISCOVERS dispatchers by the variants they name rather than reading a
/// list of them. A list would carry the identical hole: the next dispatcher written by
/// someone who did not know the list exists is exactly the case that produced this.
///
/// This is the compiler's own exhaustiveness enforcement, held open — the lint's only
/// job is to stop a wildcard being added back, since `Event` is not `#[non_exhaustive]`
/// and the compiler does the rest once no arm absorbs the remainder.
///
/// NOT EVERY WILDCARD FOUND THIS WAY IS A DISPATCH, though: a match can also SELECT
/// among already-classified events by something other than variant identity (`_ if
/// active =>`, gating on caller state a line above), and that shape is textually a
/// wildcard whether or not it behaves like one — pattern shape alone cannot tell the
/// two apart. Rather than guess from the arm's shape, the check accepts a wildcard that
/// carries `DISPATCH_SELECTOR_MARKER` (`dispatch-selector:`, `patterns.rs`) with a
/// non-empty reason, same line or an unbroken comment run directly above. A wildcard
/// with none is refused by DEFAULT — the marker is an opt-out that must be written, not
/// inferred, so a new dispatcher's wildcard fails until someone states why it is safe.
pub fn parser_dispatch_exhaustive(tree: &Tree) -> bool {
    header("15", "a pulldown-cmark dispatch swallows variants with `_`");
    let mut findings = Vec::new();
    for (name, text) in tree.subset_texts(|path| path.starts_with("src/") && path.ends_with(".rs"))
    {
        for line in rx::parser_dispatch_wildcards(text) {
            let body = text.lines().nth(line - 1).unwrap_or_default().trim();
            findings.push(format!("{name}:{line}: {body}"));
        }
    }
    if findings.is_empty() {
        return pass();
    }
    fail(
        "these matches absorb unnamed parser variants instead of naming them:",
        &findings,
        &[
            "Replace `_` with one arm per remaining variant. An arm that does nothing is",
            "still a DECISION — write it, with the reason. A construct that reaches the",
            "buffer without a deliberate arm is one that renders, or copies, as nothing.",
            "",
            "If the arm genuinely SELECTS on something other than which variant arrived",
            "(caller state, not Event/Tag/TagEnd identity), mark it instead of rewriting",
            "it: add `// dispatch-selector: <why this is a selection, not a dispatch>` on",
            "the arm's own line or directly above it. A bare marker with no reason does",
            "not count.",
        ],
    )
}

/// Check 24 — every held-reference construction site has a Document-Reference CAM row.
///
/// THE PART PROSE CANNOT SUPPLY. `sdd/CAM.md`'s Document-Reference matrix already governs
/// every offset, range or index held across a turn, and its rules were already right when
/// the defect that produced this check shipped. A sweep then found 28 such references in
/// `src/`, seven of them at risk, and **not one of the seven had a row** — so the gap was
/// never the rule, it was that nobody RECOGNISED themselves as entering the category. At
/// the keystroke a held reference is a `usize` captured into a closure, and nothing about
/// writing that line announces a category.
///
/// WHAT IT SEES, AND WHAT IT DOES NOT. It recognises ONE constructor,
/// `crate::docref::AnchoredSpan::capture`, because that is the one held-reference type
/// whose construction sites are enumerable by a textual match. It is NOT the codebase's
/// only held reference: `FindScope` (its editor `TextMark`s and its preview character
/// range) and `FindCursor::Preview { at }` hold positions in the document too, and their
/// CAM rows were written by hand — this check could not have prompted any of them, and a
/// PASS here says nothing about a reference built some other way. Every file that builds
/// an `AnchoredSpan` in production code must be named by the matrix — which is the point
/// at which the author has to answer the row's questions: what the identity is, which
/// invalidation classes reach it, and what an unresolvable reference does.
///
/// TESTS ARE EXCLUDED, by skipping each `#[cfg(…test…)]` INLINE module to its own closing
/// brace (see [`production_lines`]). The obvious cheaper rule — cut the file at its first
/// such attribute — is WRONG here and was measured wrong on the first run:
/// `src/preview/render.rs` gates a test-only helper at line 43 and builds a real held
/// reference at line 1066, so that rule hid the one site this check exists to see, and the
/// check passed by seeing nothing. A gate that goes quiet when its input disappears is the
/// failure mode this whole lint is written against — and the skipper's own corpus is
/// `corpus_heldref.rs`, because its first per-module version went quiet the same way.
///
/// PROVEN TO FIRE: delete the disclosure control's row from the matrix and this check
/// names `src/preview/render.rs`, with the capture's own line.
pub fn held_reference_rows(tree: &Tree) -> bool {
    header(
        "24",
        "a held-reference construction site with no Document-Reference CAM row",
    );
    let cam = tree.text("sdd/CAM.md").unwrap_or_default();
    let section = cam
        .split_once("## Document-Reference CAM")
        .map(|(_, rest)| rest.split("\n## ").next().unwrap_or(rest))
        .unwrap_or_default();
    if section.is_empty() {
        return fail(
            "sdd/CAM.md has no Document-Reference CAM section to hold the rows:",
            &[],
            &["The matrix this check reads is gone, so the check can prove nothing."],
        );
    }
    let mut findings = Vec::new();
    for (name, text) in tree.subset_texts(|path| path.starts_with("src/") && path.ends_with(".rs"))
    {
        findings.extend(unrowed_captures(name, text, section));
    }
    if findings.is_empty() {
        return pass();
    }
    fail(
        "these build a held reference the matrix does not account for:",
        &findings,
        &[
            "Add a row to sdd/CAM.md § Document-Reference CAM naming this file, and answer",
            "its cells: what the reference's IDENTITY is, which invalidation classes reach",
            "it (A / A' / B / C), and what happens when it cannot be resolved — which must",
            "be to RE-DERIVE the view, never to silently do nothing.",
        ],
    )
}

/// Check 24's per-file predicate: the production `AnchoredSpan::capture` lines in `text`
/// (the file `name`) when the matrix `section` does not name the file. Pure, so the corpus
/// calls exactly what the check calls.
pub(crate) fn unrowed_captures(name: &str, text: &str, section: &str) -> Vec<String> {
    // The type's own module defines and exercises it; a row would name the mechanism
    // rather than a reference into a document.
    if name == "src/docref.rs" || section.contains(name) {
        return Vec::new();
    }
    production_lines(text)
        .into_iter()
        .filter(|(_, line)| line.contains("AnchoredSpan::capture"))
        .map(|(index, line)| format!("{name}:{}: {}", index + 1, line.trim()))
        .collect()
}

/// A Rust file's lines with every `#[cfg(…test…)]` INLINE module skipped — see
/// [`held_reference_rows`] for why the cut is per module rather than per file.
///
/// A skip opens only where the gate decorates `mod <name> {`, possibly past further
/// attributes, and closes where that module's own brace closes — by depth, with braces
/// in strings, char literals and comments ignored. The first version opened a skip at ANY
/// such attribute and ran it to the next column-zero `}`, so a `#[cfg(test)] mod t;`
/// declaration, a gated field or a gated `fn` hid the whole next top-level item: about
/// 5,400 production lines of `src/` when measured, the blind spot the cut-per-file rule
/// had, moved. Any other gated item opens no skip at all: a one-item over-read can only
/// make the check louder, never quieter.
///
/// `#[cfg(not(test))]` is deliberately not treated as a gate: it marks the PRODUCTION
/// half of a pair.
fn production_lines(text: &str) -> Vec<(usize, &str)> {
    let lines: Vec<&str> = text.lines().collect();
    let depths = rx::line_end_depths(text);
    let mut out = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if let Some(end) = test_module_end(&lines, &depths, index) {
            index = end + 1;
            continue;
        }
        out.push((index, lines[index]));
        index += 1;
    }
    out
}

/// If line `at` is a test gate on an inline module, the line that closes the module.
fn test_module_end(lines: &[&str], depths: &[i32], at: usize) -> Option<usize> {
    let gate = lines[at].trim_start();
    if !(gate.starts_with("#[cfg(") && gate.contains("test") && !gate.contains("not(")) {
        return None;
    }
    // Past any further attributes (a multi-line one included) and comments to the item.
    let mut item = at + 1;
    let mut open_brackets = 0i32;
    while let Some(line) = lines.get(item) {
        let trimmed = line.trim_start();
        if open_brackets > 0 || trimmed.starts_with("#[") || trimmed.starts_with("//") {
            if !trimmed.starts_with("//") {
                open_brackets += bracket_balance(trimmed);
            }
            item += 1;
            continue;
        }
        break;
    }
    if !rx::inline_mod_rx().is_match(lines.get(item)?) {
        return None;
    }
    let base = if item == 0 { 0 } else { depths[item - 1] };
    (item..lines.len()).find(|&line| depths.get(line).is_some_and(|&d| d <= base))
}

fn bracket_balance(line: &str) -> i32 {
    line.chars().fold(0, |n, c| match c {
        '[' => n + 1,
        ']' => n - 1,
        _ => n,
    })
}

/// Where the window GTK tests live. The barrier itself is `window::testkit`, the one file
/// under it allowed to destroy a window in test code.
const WINDOW_TESTS: &str = "src/window/";
const BARRIER_HOME: &str = "src/window/testkit.rs";

/// Window test files not yet moved onto the teardown barrier, each with why. The plan
/// adopts it module by module; a file listed here is the debt, named, and the list only
/// shrinks. Each reason is what the barrier found still alive after the window closed,
/// with the holder not yet identified; moving a file off this list means finding that
/// holder and fixing it in production.
pub(crate) const BARRIER_EXEMPT: &[(&str, &str)] = &[
    ("src/window/annotations_nav.rs", "typing_above_the_selected_annotation_keeps_it_selected: the tab's state, editor, split and content box survive"),
    ("src/window/contextmenu.rs", "assert_closing_the_window_releases is shared with tabs/contextmenu.rs, whose closed tab's editor, split, content box and preview survive"),
    ("src/window/editbar/overlay.rs", "the_first_selection_after_a_fractional_scroll_keeps_its_overlay: the tab's state and widgets survive"),
    ("src/window/focushere.rs", "typing_ahead_of_the_preview_still_maps_to_the_same_words: the tab's state and widgets survive"),
    ("src/window/outline_reload_tests.rs", "a_mode_switch_from_edit_keeps_a_heading_at_the_top_of_the_preview: the tab's state and widgets survive"),
    ("src/window/reload.rs", "external_reload_closes_an_open_marker_popover_before_swapping_the_preview: the window, its shortcuts window and the tab survive"),
    ("src/window/rename.rs", "rename_for_tab_focuses_the_clicked_tab only: the rename form keeps its tab for good, because input_form's validated field and its confirm button hold each other, and the button holds the tab"),
    ("src/window/sidebarfilter.rs", "two filter cases: the window, its shortcuts window and the tab survive"),
    ("src/window/statusbar.rs", "the_path_shows_and_a_click_copies_it_whole: both tabs' widgets survive their state"),
    ("src/window/swaprecovery/conflict_tests.rs", "saving_recovered_work_over_a_file_changed_since_the_crash_asks_first: a GtkShortcutsWindow survives"),
    ("src/window/tabs/contextmenu.rs", "closing_the_window_with_the_tab_menu_open_releases_the_menu: the tab's widgets survive its state"),
    ("src/window/tabs/dnd.rs", "five drag cases: a window and the tabs that moved through it survive"),
];

/// The calls that destroy a window. `destroy_after_tooltip_delay` is `testpump`'s
/// popover-safe destroy (GTK4Rs/AP-117); in a window test its drain goes before the
/// barrier instead.
const WINDOW_DESTROYS: &[&str] = &[".destroy()", "destroy_after_tooltip_delay("];

/// Check 27 — a `destroy()` in a `window::` GTK test outside the window-teardown barrier.
///
/// THE RULE (sdd/PLAN.test-flakes.md, decided 2026-12-04). Every `window::` GTK test ends
/// at `window::testkit::teardown`, which destroys the test's windows, drains the main loop
/// until no source is ready, and asserts that each window, its tabs' state and their views
/// are dead. A test that destroys its own window skips that assertion, and a holder it
/// leaves — an idle, a timeout, a closure, a raw pointer — crashes whichever later test is
/// running when it fires. So test code under `src/window/` may not destroy a window itself.
///
/// WHAT IT SEES. Test code is an inline `#[cfg(…test…)]` module (the same skipper check 24
/// uses, inverted) or a whole file its parent declares under such a gate. Production code
/// under `src/window/` destroys windows legitimately and is not read. A test that never
/// destroys its window and never calls the barrier is NOT caught: the rule is about the
/// destroy, and adoption is what moves those tests onto the barrier.
///
/// PROVEN TO FIRE: `corpus_barrier.rs`, and on the tree by adding `window.destroy();` to any
/// adopted test.
pub fn window_test_destroy_outside_barrier(tree: &Tree) -> bool {
    header(
        "27",
        "a window destroyed in a `window::` GTK test outside the teardown barrier",
    );
    let files = tree.subset_texts(|path| path.starts_with(WINDOW_TESTS) && path.ends_with(".rs"));
    let findings = destroys_outside_barrier(&files);
    if findings.is_empty() {
        return pass();
    }
    fail(
        "these window tests destroy a window themselves:",
        &findings,
        &[
            "Open the test with `let _teardown = crate::window::testkit::Teardown::new();`",
            "and let it end there; a window closed mid-test goes through",
            "`crate::window::testkit::teardown([window], held)`, passing the test's other",
            "strong refs as `held`. The barrier destroys the windows and asserts they, their",
            "tabs' state and their views are dead.",
        ],
    )
}

/// Check 27's predicate over a set of `(path, text)` files: every destroy in test code
/// outside the barrier's own file and the exemption list. Pure, so the corpus calls
/// exactly what the check calls.
pub(crate) fn destroys_outside_barrier(files: &[(&str, &str)]) -> Vec<String> {
    let mut findings = Vec::new();
    for &(name, text) in files {
        if name == BARRIER_HOME || BARRIER_EXEMPT.iter().any(|(path, _)| *path == name) {
            continue;
        }
        let lines: Vec<(usize, &str)> = if is_test_file(files, name) {
            text.lines().enumerate().collect()
        } else {
            test_lines(text)
        };
        for (index, line) in lines {
            let code = line.split("//").next().unwrap_or_default();
            if WINDOW_DESTROYS.iter().any(|call| code.contains(call)) {
                findings.push(format!("{name}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    findings
}

/// Whether `name` is a test-only file: its parent module declares it under a
/// `#[cfg(…test…)]` gate, or the parent is itself test-only.
fn is_test_file(files: &[(&str, &str)], name: &str) -> bool {
    let Some(path) = name.strip_suffix(".rs") else {
        return false;
    };
    let (dir, stem) = match path.strip_suffix("/mod") {
        Some(module_dir) => module_dir.rsplit_once('/'),
        None => path.rsplit_once('/'),
    }
    .unwrap_or(("", path));
    let parents = [format!("{dir}.rs"), format!("{dir}/mod.rs")];
    let declaration = |line: &str| {
        let item = line.trim_start();
        let item = ["pub(crate) ", "pub(super) ", "pub "]
            .iter()
            .find_map(|vis| item.strip_prefix(vis))
            .unwrap_or(item);
        item == format!("mod {stem};")
    };
    files
        .iter()
        .filter(|(file, _)| parents.iter().any(|parent| parent == file))
        .any(|&(parent, text)| {
            let lines: Vec<&str> = text.lines().collect();
            let gated = lines
                .iter()
                .enumerate()
                .any(|(at, line)| declaration(line) && preceded_by_test_gate(&lines, at));
            gated || is_test_file(files, parent)
        })
}

/// Whether the attributes and comments directly above line `at` carry a test gate.
fn preceded_by_test_gate(lines: &[&str], at: usize) -> bool {
    lines[..at]
        .iter()
        .rev()
        .map(|line| line.trim_start())
        .take_while(|line| line.starts_with("#[") || line.starts_with("//"))
        .any(|line| line.starts_with("#[cfg(") && line.contains("test") && !line.contains("not("))
}

/// The lines inside a Rust file's `#[cfg(…test…)]` inline modules: the complement of
/// [`production_lines`], by the same skipper.
fn test_lines(text: &str) -> Vec<(usize, &str)> {
    let lines: Vec<&str> = text.lines().collect();
    let depths = rx::line_end_depths(text);
    let mut out = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if let Some(end) = test_module_end(&lines, &depths, index) {
            out.extend((index..=end).map(|line| (line, lines[line])));
            index = end + 1;
            continue;
        }
        index += 1;
    }
    out
}

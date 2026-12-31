//! The patterns and predicates the checks are built from, each defined ONCE so a corpus
//! drives the program the gate runs rather than a copy of it.
//!
//! That rule is not stylistic. The PowerShell port this crate replaced had a self-test
//! that asserted against its own re-implementation of check 6a's extraction, so dropping
//! `-CaseSensitive` from the real call site left the corpus GREEN while the gate failed on
//! the tree. A corpus over a pattern is evidence about a PATTERN; only a corpus over the
//! predicate is evidence about the CHECK. Every corpus in `corpus.rs` calls into this
//! module.

use regex::Regex;
use std::sync::OnceLock;

/// The citation forms check 1 must catch.
///
/// `ISSUES` is matched case-SENSITIVELY: a case-insensitive match hits ordinary prose
/// ("issues a queue_draw"), which is a real false positive the PowerShell port hit because
/// `Select-String` defaults the other way. The trailing `\b` after `[A-Z]` is what keeps
/// `sdd/ISSUES.md TOC` from matching — an ID is one or two capitals standing alone, not the
/// start of a word. Two, since 2026-11-14: the register's letters run on past `Z` as `AA`,
/// `AB`, … rather than compacting, so a bare two-letter ID is as live a citation as a
/// one-letter one. Three capitals (`TOC`) stay prose.
///
/// The second alternative catches the `#`-sigil form (a `#` then the letter), which the
/// single-letter branch cannot: `#` is not a separator it accepts, and a MULTI-letter
/// ID (this register has used `WW`/`ZZ`/`BBB`) never satisfies `[A-Z]\b`. Three such
/// references sat in `tests/MANUAL-TEST.md`, all naming issues long since resolved —
/// dangling exactly as SDD principle 6 predicts — while this gate passed. A multi-letter ID
/// is only recognised BEHIND the `#`, because bare uppercase runs after `ISSUES` are
/// ordinary prose (`ISSUES.md TOC`, `ISSUES.md IDs`).
///
/// The connecting word is `[a-z]+` — ANY lowercase word, not an enumeration. It was
/// `(entry )?`, the one noun the pattern's author happened to write, and an `ISSUES.md item
/// <letter>` citation walked through it into `src/`, in the very commit that rewrote the
/// entry it named. Enumerating the vocabulary of a free-text citation is a losing game, so
/// match the SHAPE instead: `ISSUES`, a connector, a lone capital.
///
/// The third alternative is the TITLE form, and it is here because check 1 reported PASS
/// over a live violation: `probes/native-chooser-rss.m` cited an entry by its QUOTED TITLE
/// rather than its letter, and a pattern hunting letter IDs cannot see that. A title
/// pointer dangles exactly as an ID pointer does.
///
/// The final alternative stands ALONE, with no `ISSUES` prefix, because a CLOSED entry's
/// `CLSD-dd` identifier is already unambiguous and gets cited bare. It is the likelier
/// citation of the two and the one this pattern most needs to catch: a `CLSD-dd` number is
/// never reused or renumbered, so it *reads* as safe to point at in a way a letter never
/// did — and SDD principle 6 forbids it regardless, because a closed entry is still deleted
/// outright on the day it is genuinely fixed, and the pointer dangles then just the same.
///
/// Digits, not `\w`, and that carve-out is load-bearing: the placeholder is written
/// `CLSD-dd` with letters, so prose EXPLAINING the convention — in POLICY, in a README, in
/// this very comment — stays legal while an actual citation does not. A pattern that
/// outlawed talking about the rule would be turned off the first time someone documented
/// it.
pub fn issues_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(
        &RX,
        // `[A-Z]{1,2}[0-9]*\b`, not `[A-Z]\b`: a word boundary does not fall between a
        // letter and a digit, so the bare form `I5` was unmatchable — measured, on a
        // live citation inside `sdd/TDD.md`. The register's letters are positional and
        // a numbered variant is exactly the shape someone reaches for.
        //
        // The separator between `ISSUES(.md)` and the designator takes the Markdown and
        // prose forms too: a closing backtick, a quote, a possessive `'s`, a comma, an
        // opening paren. It was `[ .:_-]*`, and the commonest Markdown form of all — the
        // path in backticks, then the connector and the letter — walked through it, with
        // a live instance in `probes/`. The TITLE alternative's separator has no quote in
        // it and must be NON-EMPTY, so a file name that is itself quoted, followed later
        // by another quoted name, is not read as a quoted title.
        //
        // The fourth alternative is the DESCRIPTION form, a title pointer without the
        // quotes: the register's file name, a possessive, then "entry on <subject>". That
        // was the live instance.
        //
        // Three alternatives answer MEASURED blind spots of round 6: every
        // alternative anchored on `ISSUES` and looked rightwards, so the designator
        // could not precede the file name, nor could the bare noun with `in`/`of`, nor
        // could prose sit between the file name and a trailing designator. The corpus
        // holds the measured lines; quoting them here would trip this very check.
        // `[^.]` bounds each to one sentence. The separator also takes the typographic apostrophe `’`, which
        // `sdd/TDD.md` uses, and the description form an adjective before its noun.
        //
        // The bare form (the word Issue, a letter, a colon) needs no `ISSUES`: three comments
        // cited a fixed entry that way, unseen, and the register frees a deleted ID for
        // the next finding, so such a comment retargets silently. It requires trailing
        // punctuation, so prose like "the issue I raised" stays legal.
        r#"\bISSUES(\.md)?((?:[ .:_,(`"*-]|['’]s?)*([a-z]+ )?[A-Z]{1,2}[0-9]*\b|(?:[ .:_,(`"*-]|['’]s?)*#[A-Z]+[0-9]*\b|[ .:_,(`*-]+"[^"]+"|(?:[ .:_,(`"*-]|['’]s?)*([a-z]+ )?(entry|item|issue) (on|about|for|covering|describing)\b|[^.]{0,40}\b(entry|item|issue) [A-Z]{1,2}[0-9]*\b)|\b(entry|item|issue) [A-Z]{1,2}[0-9]*\b[^.]{0,40}\bISSUES|\bentry (in|of) [^.]{0,20}ISSUES|\b[Ii]ssue [A-Z]{1,2}[0-9]*[:.,;)]|\bCLSD-[0-9]+\b"#,
    )
}

/// The document-path forms check 6a must catch.
///
/// Pinned beside `issues_rx` and corpus-tested for the same reason: check 6 passed clean
/// over 21 live danglers because its pattern required a `.md` the citations did not carry,
/// and nothing proved otherwise. The `.md` alternative is deliberately FIRST — this crate's
/// engine takes leftmost-first, and that ordering is what makes a full plan FILENAME match
/// whole rather than being truncated to its topic by the bare alternative.
pub fn path_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(
        &RX,
        r"((sdd|tests|packaging|gtktest|scripts|data|src)/[A-Za-z0-9._/-]+\.md|\bPLAN\.[A-Za-z0-9._-]+\.md|\bPLAN\.[A-Za-z0-9_-]+)",
    )
}

/// Markdown link targets pointing at a `.md`, for check 6b.
pub fn md_link_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"\]\(([^)# ]+\.md)(#[^) ]*)?\)")
}

/// Inline code spans, stripped before check 6b matches: a backticked
/// `[architecture](TECH.md)` in README.md is an example OF link syntax, not a link. It was
/// this check's only false positive.
pub fn code_span_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"`[^`]*`")
}

/// Check 8's candidate pattern. `[^a-zA-Z-]` excludes a hyphen, so `Scr-AP-9` and
/// identifier fragments like `x-AP-9` do not match; `SOAP-12` is excluded by the alpha
/// class; and `ScrAP-9` is excluded by construction, since `r` is in the class.
fn bare_ap_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"(^|[^a-zA-Z-])AP-[0-9]+")
}

/// The one legal unresolvable citation form: the `gtk4-rs` skill's. Checkable for FORM
/// only — the skill need not be installed — which is the whole point: legalising it makes
/// the unverifiable set ENUMERABLE rather than verifiable.
fn legal_ap_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"GTK4Rs/AP-[0-9]+")
}

/// The reserved Win32 device names, in any path component, with or without an extension.
///
/// `COM` TAKES `[1-9]` AND `LPT` TAKES `[0-9]`. The asymmetry reads like a typo and is not:
/// it is git's own predicate. The two shell ports spelled it this way, this crate inherited
/// the spelling, the macOS seat read the two corpus entries as a contradiction, and the
/// Linux seat resolved it toward strict on the documentation's authority — reasonably, since
/// Microsoft's current "Naming Files, Paths, and Namespaces" lists `COM0`-`COM9` as reserved.
/// The documentation is not what blocks a clone.
///
/// MEASURED by the Windows seat, 2026-08-23, Windows 10 19045 / NTFS / git 2.49.0.windows.1,
/// `core.protectNTFS` at its compiled default. Each path was planted with
/// `git -c core.protectNTFS=false update-index --add --cacheinfo` and checked out into a
/// FRESH tree, because a shell-created file and a checkout of a tracked path are different
/// code paths and only the second is the hazard:
///
/// | tracked path                                | `git checkout`                            |
/// |---------------------------------------------|-------------------------------------------|
/// | `com0` `COM0` `com0.txt` `src/com0/x.rs`    | exit 0, file lands, tree clean            |
/// | `com1`..`com9`, `lpt1`..`lpt9`              | `error: invalid path`, WHOLE tree refused |
/// | `lpt0` `LPT0` `lpt0.md` `src/lpt0/x.rs`     | `error: invalid path`, WHOLE tree refused |
/// | `com10`                                     | exit 0, file lands                        |
/// | `con` `nul` `aux` `prn`                     | `error: invalid path`, WHOLE tree refused |
///
/// TWO TRAPS INSIDE THAT MEASUREMENT, and they point in opposite directions. git is STRICTER
/// than the OS for `lpt0`: `New-Item lpt0` creates a real file that `git checkout` will not
/// produce — so the shell probe this rule was nearly relaxed on gives the WRONG answer for
/// the one name where wrong is expensive. And git is LOOSER than the documentation for
/// `com0`. Probing either source alone gets one of the pair wrong. (A third layer disagrees
/// with both: PowerShell's `Test-Path` reports `False` for a `com0`/`lpt0` file that
/// `[System.IO.File]::Exists` reports `True` and that is genuinely on disk.)
///
/// TWO NEIGHBOURING HAZARDS, both now measured, NEITHER covered by this pattern:
/// * The superscripts (`COM¹` `COM²` `COM³` `LPT¹`) break a checkout one layer further out
///   and one degree weaker: git ACCEPTS the path and the OS refuses the create
///   (`error: unable to create file COM¹: No such file or directory`). The clone exits
///   non-zero and the rest of the tree still lands, so it is a broken checkout rather than a
///   blocked one — a different severity from every row above, which is why folding it in
///   here would misdescribe what this check reports.
/// * A literal backslash in a tracked path (`a\b.txt`) is refused exactly like the rows
///   above: `error: invalid path`, whole tree, nothing applied at all. It was expected to be
///   a silent-divergence class — the file landing somewhere else — and it is not. It belongs
///   in this check's class, as its own rule rather than inside a device-name pattern.
fn device_name_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"(?i)^(CON|PRN|AUX|NUL|COM[1-9]|LPT[0-9])(\..*)?$")
}

/// A reverse-DNS identifier whose last segment BEGINS with `scribobulate`, for check 7's
/// foreign-ID sweep.
///
/// The trailing `[a-z0-9]*` is load-bearing and the reason is a measured blind spot. This
/// pattern used to end `scribobulate\b`, which cannot match `com.extollit.scribobulated`
/// at all — the trailing `d` is a word character, so the word boundary fails — while
/// check 7's other half, a `contains` of the canonical ID, is satisfied by any superset of
/// it. A last segment that merely EXTENDS the canonical therefore passed both halves and
/// the gate reported nothing. Matching the extension is what lets the caller's
/// `!= canonical` filter see it as foreign.
pub fn reverse_dns_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"\b[a-z0-9]+\.[a-z0-9]+\.scribobulate[a-z0-9]*\b")
}

/// Whether `text` declares `id` as a WHOLE reverse-DNS identifier rather than merely
/// containing its characters.
///
/// Check 7's presence half was `text.contains(canonical)`, which a superset satisfies —
/// `com.extollit.scribobulated` contains `com.extollit.scribobulate`. On its own that made
/// the presence half unable to distinguish a file that declares the ID from one that
/// declares something else beginning with it, so a drifted file could report as carrying
/// the ID it does not carry. An occurrence counts only when neither side continues the
/// identifier.
///
/// **A `.` deliberately does NOT continue it, and that is a decided trade rather than an
/// oversight.** The ID is also a filename (`data/icons/.../com.extollit.scribobulate.svg`)
/// and a GResource path, so a following `.svg` is an ordinary extension, not a fourth
/// segment. Treating `.` as a continuation rejected `data/resources.gresource.xml`
/// outright — MEASURED, the gate failed on the real tree the moment it was written. The
/// residue is that a genuine four-segment id (`com.extollit.scribobulate.helper`) still
/// reads as the canonical one followed by something; nothing in the text distinguishes it
/// from an extension, and the drift this check exists for is a rewritten LAST SEGMENT,
/// which is alphanumeric and still caught.
pub fn declares_whole_id(text: &str, id: &str) -> bool {
    let continues = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    text.match_indices(id).any(|(at, _)| {
        let before_ok = at == 0 || !continues(text.as_bytes()[at - 1]);
        let after = at + id.len();
        let after_ok = after >= text.len() || !continues(text.as_bytes()[after]);
        before_ok && after_ok
    })
}

/// A `## N.` or `## 23a.` entry heading in `sdd/ANTI-PATTERNS.md` — the ALLOCATION form,
/// used by the number-immutability and growth checks, which are about the register's own
/// bookkeeping and so must see a lettered sub-entry as its own allocation.
pub fn entry_heading_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"^##[[:space:]]+([0-9]+[a-z]?)\.")
}

/// The same heading, digits only — the CITATION form, used by the checks that resolve a
/// `ScrAP-N` and by the TOC-row check. The distinction is deliberate and load-bearing: a
/// citation is always `ScrAP-<digits>`, so a lettered sub-entry defines no citable number
/// and its TOC row (`| 23a |`) is not a row this gate can key on. Merging the two would
/// silently make a `## Na.` heading answer for `ScrAP-N`.
pub fn entry_number_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"^##[[:space:]]+([0-9]+)\.")
}

/// A table-of-contents row's leading number cell, bare (`| N |`) or linked to its entry
/// (`| [N](#anchor) |`). Matched on the number cell only — matching the title too would
/// make this a second place the title is written down.
pub fn toc_row_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(
        &RX,
        r"^\|[[:space:]]*\[?([0-9]+)(\]\(#[^)]*\))?[[:space:]]*\|",
    )
}

/// A `ScrAP-N` citation.
pub fn scrap_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"ScrAP-([0-9]+)")
}

// ── Check 26: `ScrSEC-N`, an entry in `sdd/CVE.md` ───────────────────────────

/// A `ScrSEC-N` citation, the one legal form (POLICY § SDD register writes).
pub fn scrsec_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"\bScrSEC-([0-9]+)\b")
}

/// A `## ScrSEC-N.` entry heading in `sdd/CVE.md`.
pub fn scrsec_heading_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"^##[[:space:]]+ScrSEC-([0-9]+)\.")
}

/// A `| [ScrSEC-N](#…) |` row in `sdd/CVE.md`'s Contents table, keyed on the ID cell only.
pub fn scrsec_toc_row_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"^\|[[:space:]]*\[?ScrSEC-([0-9]+)\]?")
}

/// Anything that reads as a security-register citation, in any case or separator, so the
/// misspellings can be told from the legal form. A preceding `#`, `/` or word character
/// rules a match out: `#scrsec-1-…` is the Contents table's own heading anchor, which
/// GitHub derives in lower case, not a citation.
fn scrsec_candidate_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(
        &RX,
        r"(?i)(?:^|[^#/a-z0-9_-])(scr[ _-]?sec[ _-]?#?[0-9]+[a-z0-9_]*)",
    )
}

/// The near-miss `ScrSEC-N` spellings on `line`: another letter case, a space or no
/// separator, or a `#` before the number (the corpus holds one of each). A misspelled citation resolves against nothing and so escapes the
/// defined-entry half of check 26 entirely; this is what keeps that half complete.
pub fn malformed_scrsec_citations(line: &str) -> Vec<String> {
    let mut found: Vec<String> = scrsec_candidate_rx()
        .captures_iter(line)
        .filter_map(|caps| caps.get(1))
        .map(|m| m.as_str().to_string())
        .filter(|form| {
            let exact = scrsec_rx()
                .find(form)
                .is_some_and(|m| m.start() == 0 && m.end() == form.len());
            !exact
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

/// A plain `mod x;` declaration, for check 4. A `#[cfg]` on the preceding line is ignored,
/// which is what makes `suite_registry` (cfg-gated in the lib, unconditional in the suite
/// root) and the `#[cfg(unix)]`/`#[cfg(windows)]` modules compare equal rather than
/// reading as drift.
pub fn mod_decl_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"^[[:space:]]*(pub\(crate\) )?mod ([a-z_0-9]+);")
}

/// The canonical application ID, read from `src/icons.rs`'s `Icon::App` arm.
pub fn app_id_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r#"Icon::App => "([^"]+)""#)
}

/// Compile once. A pattern in this file is a literal, so a compile failure is a programmer
/// error caught by the first test that touches it — never a runtime state to degrade from.
fn rx(cell: &'static OnceLock<Regex>, pattern: &'static str) -> &'static Regex {
    cell.get_or_init(|| match Regex::new(pattern) {
        Ok(compiled) => compiled,
        Err(why) => panic!("lint-references: pattern {pattern} does not compile: {why}"),
    })
}

/// Check 8's predicate AND its report, in one function, so the two cannot disagree about
/// what was found.
///
/// The rule is "an `AP-N` not preceded by `Scr` or by `GTK4Rs/`", which is a lookbehind —
/// unavailable in this engine and in POSIX ERE alike, and the reason both shell ports were
/// two-stage too. So: delete every LEGAL citation from the line, then look for a candidate
/// in what is left. A line carrying both forms — `GTK4Rs/AP-N / AP-M` — is thereby reported
/// for the SECOND citation only, which is the correct answer and the one a single regex
/// cannot give. (Spelling that example with real numbers would make THIS file a violation
/// of the check it implements, which is why the corpus lives in `corpus.rs` and that one
/// path is the gate's only self-exclusion.)
///
/// Returns the sorted, deduplicated `AP-N` tokens that are bare; empty means the line is
/// clean.
pub fn bare_ap_citations(line: &str) -> Vec<String> {
    let stripped = legal_ap_rx().replace_all(line, "");
    let mut found: Vec<String> = bare_ap_rx()
        .find_iter(&stripped)
        // The candidate match may carry a leading separator character; the citation is the
        // `AP-N` inside it.
        .filter_map(|m| {
            m.as_str()
                .find("AP-")
                .map(|at| m.as_str()[at..].to_string())
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

// ── Check 20: a cited git commit hash ─────────────────────────────────────────

/// A bare hex run long enough to be a git object name, at a word boundary.
///
/// Seven is git's own default abbreviation and the shortest form anyone cites; forty is
/// a full SHA-1. Shorter runs are excluded because `deadbe` is as likely to be a colour
/// or a fixture byte as an object name, and a check with false positives gets switched
/// off while an incomplete one gets extended.
fn commit_hash_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"(^|[^0-9a-zA-Z_/-])[0-9a-f]{7,40}([^0-9a-zA-Z_-]|$)")
}

/// Markers that attribute a hash to a repository OTHER than this one.
///
/// **This is the line between a citation that rots and one that does not, and it is the
/// whole design of the check.** POLICY's rule is about THIS project's hashes: it squashes
/// each batch, so its own hashes name commits designed to stop existing. An upstream
/// GTK or GNOME commit is permanent and independently resolvable, and citing one is how
/// a finding says where a toolkit defect was fixed — banning that would delete real
/// evidence to enforce a rule that does not apply to it.
///
/// Nothing can decide the question from the hash itself: an orphaned local hash and a
/// live upstream one are both forty hex characters, and — the trap the rule exists for —
/// the orphaned one still RESOLVES in the clone that wrote it, which is the clone anyone
/// verifying it is standing in. So the discriminator is whether the text AROUND the hash
/// says whose commit it is.
///
/// # Why so few, and why the list used to be longer
///
/// It began as twelve, including a bare lowercase `gtk`, tested with a WHOLE-LINE
/// `contains`. In a GTK project that is close to a blanket exemption, and it was: the
/// check passed over both of the permanent-register citations it was written for —
/// *"there is no PRIMARY provider in this tree any more (removed in `…`)"* exempted by
/// the words "GTK-internal" earlier in the same sentence, and a skill-repo hash exempted
/// by a `GTK4Rs/AP-N` citation beside it. A gate green over its own motivating instances,
/// while its documentation asserted it had found them.
///
/// So: markers that name a REPOSITORY rather than a toolkit, matched case-insensitively,
/// and matched POSITIONALLY — see [`WINDOW_BEFORE`]. The bare word `upstream` was one of
/// them until round 5, and it is a word rather than a repository: *"not upstream yet;
/// landed locally in `…`"* was exempt by position. It now counts only followed by the
/// project it means — [`upstream_repo_rx`].
const FOREIGN_SOURCE_MARKERS: &[&str] = &["gnome/", "http://", "https://"];

/// `upstream` followed by a named upstream project, optionally through `in`/`by`/`at`.
fn upstream_repo_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(
        &RX,
        r"(?i)\bupstream\s+((in|by|at)\s+)?(gtk|glib|gnome|gdk-pixbuf|libadwaita|pango|cairo|librsvg|harfbuzz|gtk-rs|gtk4-rs)\b",
    )
}

/// Contexts where a hex run is DATA rather than any kind of citation — a parser's own
/// fixture, or an identifier being decoded. Narrow on purpose: each names a construct in
/// this tree, not a shape a citation might coincidentally take.
///
/// POSITIONAL, like the foreign markers, and for the same reason: each exempts only the
/// hex value it GOVERNS — the marker's own operand, see [`data_gap_rx`] — never every
/// hash on the line. Until round 5 this list was a whole-line veto, so *"the archive's
/// SHA-256 is `51bd…`; the loader fix landed in `4b97c84`"* reported nothing.
const HEX_DATA_MARKERS: &[&str] = &[
    // A document identifier being parsed or asserted on.
    "from_hex", "DocId", "doc_id",
    // A `/proc/<pid>/maps` line — the crash reporter's own fixture. Its address ranges
    // and file offsets are hex of exactly the length an abbreviated object name has, and
    // the permission triplet is what makes the line unmistakable.
    "r--p", "rw-p", "r-xp", "/proc/",
    // A named content digest. The digest WORD is on the line and the value follows it,
    // often quoted and often elided — `SHA-256 \`51bd9f60…\`` — so the value is not
    // adjacent to the word in a way the shape regex can consume.
    "SHA-256", "sha256",
];

/// How much text before a hash may carry its attribution.
///
/// A marker must sit in the same clause as the hash, not merely somewhere on the line.
/// Whole-line matching is what made the list above a blanket exemption; the window is
/// what makes "this line says whose commit it is" mean "this citation says whose commit
/// it is".
const WINDOW_BEFORE: usize = 80;

/// And after, because attribution is sometimes a parenthetical that follows:
/// ``fixed by commit `b30…` (GNOME/gtk#4134)``.
const WINDOW_AFTER: usize = 40;

/// What may sit between a data marker's END and the value it governs: `SHA-256 is \``,
/// `doc_id = "`, `from_hex("`, `SHA-256 of \``. GRAMMATICAL, not a distance: separators
/// and the words `is`/`of`, nothing else. A governed value is the marker's own operand,
/// and any other word between them means the hash belongs to a different phrase. Until
/// round 6 this was "any 16 characters", so *"the SHA-256 fix in `4b97c84`"* was exempt
/// — a few words of prose fit inside a window, never inside this grammar. The
/// backslash is a separator too, for the escaped quote of a value inside a Rust string
/// literal — `sessions/src/swapfile/codec.rs` holds a swap-file fixture written exactly that way.
fn data_gap_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r#"^[\s:=(`"'\\]*(?:(?:is|of)[\s:=(`"'\\]+)*$"#)
}

/// And after, for the `/proc/<pid>/maps` fixture, whose permission triplet FOLLOWS the
/// address range it makes unmistakable (`7f2c1a0a0000 r--p`).
const DATA_GAP_AFTER: usize = 4;

/// Is the hex value at `at..end` the operand of a data marker right beside it?
fn data_marker_adjacent(line: &str, at: usize, end: usize) -> bool {
    HEX_DATA_MARKERS.iter().any(|marker| {
        line.match_indices(marker).any(|(start, m)| {
            let marker_end = start + m.len();
            (marker_end <= at && data_gap_rx().is_match(&line[marker_end..at]))
                || (start >= end && line[end..start].chars().count() <= DATA_GAP_AFTER)
        })
    })
}

/// Is the hash at `at..end` attributed to another repository by the text around it?
fn attributed_nearby(line: &str, at: usize, end: usize) -> bool {
    let from = line[..at]
        .char_indices()
        .rev()
        .take(WINDOW_BEFORE)
        .last()
        .map_or(at, |(i, _)| i);
    let to = line[end..]
        .char_indices()
        .take(WINDOW_AFTER)
        .last()
        .map_or(end, |(i, c)| end + i + c.len_utf8());
    let window = line[from..to].to_ascii_lowercase();
    FOREIGN_SOURCE_MARKERS.iter().any(|m| window.contains(m))
        || upstream_repo_rx().is_match(&window)
}

/// A hex run that is not a commit hash however it looks.
///
/// Every term is a real construct this tree contains, not a hypothetical. Without them
/// the check reports colour literals and digests as citations, which is the failure mode
/// that gets a gate disabled rather than fixed.
fn hash_exempt_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(
        &RX,
        // A colour (`#rrggbbaa`, `0xRRGGBB`), a hex byte literal, a content digest
        // (`sha256:`/`sha256 `/`SHA256`), a URL path segment, or a version-like run.
        // A colour, a hex literal, an escape, anything a digest word governs, a URL
        // path segment, a run with a SLASH attached, or a fixture standing in for a
        // hash rather than naming one.
        //
        // ⚠️ Two alternatives were removed here after three reviewers measured the gate
        // catching ONE planted violation in THREE, and both removals matter:
        //
        // * `[0-9a-f]{7,40}[/.]` also matched a hash ENDING A SENTENCE — the exempt
        //   pattern is blanked before the hash matcher runs, so a trailing full stop ate
        //   the citation with it. `(removed in `4b97c84`.)` was invisible.
        // * `[0-9a-f]{32,}` was justified as "a digest, never an abbreviated object name
        //   anyone cites". True of an ABBREVIATED name and false of a full one: a SHA-1
        //   is exactly 40 characters, so the longest and most citable form of the thing
        //   being banned was the one form exempted. A genuine digest is still excluded,
        //   by the digest WORD that names it (`HEX_DATA_MARKERS`), which is evidence
        //   about the line rather than a guess from length.
        r"(#[0-9a-fA-F]{6,8}|0x[0-9a-fA-F]+|\\x[0-9a-fA-F]+|(?i:sha)[0-9-]*[: =]|/[0-9a-f]{7,40}|0badc0de|[0-9a-f]{7,}/[0-9a-f]{7,})",
    )
}

/// Does `line` cite a git commit hash, in violation of POLICY § SDD register writes?
///
/// # The two carve-outs are built in, and the order they were written in mattered
///
/// POLICY's rule has two exceptions, and this check was written only AFTER they were
/// restored to it — deliberately, and the review that found both said so as its single
/// ordering constraint. A lint for the flat prohibition flags the crash reporter's
/// generated build stamp, and an agent enforcing a flat rule then deletes it. The
/// exceptions are:
///
/// * **A generated build stamp.** `build.rs` emits `SCRIB_GIT_COMMIT` and
///   `forensics::identity` reads it, so a crash report names the revision it came from.
///   That is machine output read by a maintainer holding the report, not a citation, and
///   the lines that carry it name the variable rather than a literal hash — so they are
///   matched by name here rather than by shape.
/// * **A transient instruction about the working tree.** Naming a commit in order to act
///   on it now is not citing it later. Those do not live in tracked files, so nothing is
///   needed for them here; the carve-out exists in POLICY for the human.
///
/// Returns the offending hex runs, sorted and deduplicated; empty means clean.
pub fn commit_hash_citations(line: &str) -> Vec<String> {
    // The build stamp, by NAME. A line mentioning the environment variable is the
    // sanctioned mechanism talking about itself.
    if line.contains("SCRIB_GIT_COMMIT") {
        return Vec::new();
    }
    // Blank out the shapes that are hex but never object names, PRESERVING LENGTH, so
    // every offset below still indexes the original line and the attribution window is
    // read from the real text rather than from a rewritten copy.
    let stripped: String = hash_exempt_rx()
        .find_iter(line)
        .fold(line.to_string(), |mut acc, m| {
            acc.replace_range(m.range(), &" ".repeat(m.len()));
            acc
        });
    let mut found: Vec<String> = commit_hash_rx()
        .find_iter(&stripped)
        .filter_map(|m| {
            let hit = m.as_str().trim_matches(|c: char| !c.is_ascii_hexdigit());
            // A run of only digits is a number, not an object name.
            if !hit.chars().any(|c| c.is_ascii_alphabetic()) {
                return None;
            }
            // Attributed to another repository BY THE TEXT AROUND IT, not merely by a
            // token elsewhere on the line. See `attributed_nearby`.
            let at = m.start() + m.as_str().find(hit)?;
            if attributed_nearby(line, at, at + hit.len()) {
                return None;
            }
            // Data, by the marker that governs THIS value — not by one elsewhere on the
            // line. See `data_marker_adjacent`.
            if data_marker_adjacent(line, at, at + hit.len()) {
                return None;
            }
            Some(hit.to_string())
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Check 24's skipper: an INLINE module's opening line, `mod <name> {`, with any
/// visibility. A `mod <name>;` declaration is not one — it is a one-line item.
pub fn inline_mod_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(
        &RX,
        r"^\s*(pub(\([^)]*\))?\s+)?mod\s+[A-Za-z_][A-Za-z0-9_]*\s*\{",
    )
}

/// Check 22's reader: a `disallowed-methods` entry's path in `clippy.toml`.
pub fn banned_path_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r#"path\s*=\s*"([^"]+)""#)
}

/// Check 21's reader: the register header's declared next-free number.
pub fn next_free_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    rx(&RX, r"Next free number:\s*\*{0,2}\s*([0-9]+)")
}

/// Check 12's predicate: is this a tracked path Windows refuses to check out?
///
/// `< > : " | ? *`, a control character, a trailing dot or space, or a reserved device name
/// in any component. One such path makes `git checkout` refuse the ENTIRE tree — not that
/// file, the whole tree — blocking every Windows clone and anyone bisecting through the
/// commit.
///
/// The newline case is first and separate because the shell ports had to route the rest
/// through `grep`, which is line-oriented: a `\n` inside a path is a SEPARATOR there and
/// never content, so the control-character clause silently lost its most likely member.
/// This implementation reads paths from `git ls-files -z` whole, so the case is ordinary —
/// but it stays spelled out because the corpus that pins it is the evidence the class is
/// covered.
pub fn win_illegal_path(path: &str) -> bool {
    if path.contains('\n') {
        return true;
    }
    if path.chars().any(|c| {
        matches!(
            c,
            '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\u{1}'..='\u{1f}'
        )
    }) {
        return true;
    }
    // A LITERAL BACKSLASH, which is its own rule rather than a member of the set above: it
    // is not an illegal CHARACTER on Win32, it is the separator, and the expectation here
    // was that a tracked `a\b.txt` would land somewhere else silently — a divergence class
    // this check does not cover. MEASURED by the Windows seat and that premise is refuted:
    // git refuses it exactly like a reserved name, `error: invalid path 'a\b.txt'`, whole
    // tree, nothing applied (verified by a clone directory containing only `.git`). Same
    // class and same blast radius as every other rule here, so it belongs here.
    if path.contains('\\') {
        return true;
    }
    // PER COMPONENT. `/` is the separator in everything this gate sees (`git ls-files -z`),
    // so splitting on it is exact rather than a guess.
    path.split('/').any(|segment| {
        segment.ends_with('.') || segment.ends_with(' ') || device_name_rx().is_match(segment)
    })
}

/// One flagged paragraph from the check-5b scan.
pub struct ProseHit {
    pub file: String,
    pub line: usize,
    pub text: String,
}

/// Check 5b's program: `#[gtk::test]` PRESCRIBED in prose, without the replacement named
/// anywhere in the same paragraph.
///
/// THE UNIT IS THE PARAGRAPH, NOT THE LINE. A first attempt flagged any line naming the
/// attribute with no `gtktest` within two lines, and it failed on three CORRECT lines — the
/// sentences explaining WHY the attribute is banned sit five to nine lines below the one
/// that names the replacement. Widening the window is a fudge; the honest unit is the
/// blank-line-delimited block, because "names the ban without ever naming the replacement"
/// is precisely what distinguishes an INSTRUCTION from an EXPLANATION, and it does not
/// depend on how the author happened to wrap their prose.
///
/// The FILE BOUNDARY is where the awk original had two live bugs, both found by the Windows
/// seat and both invisible to a single-file corpus (GEP-3): a pending paragraph was
/// reported with the NEXT file's name, and its state carried across, so a later file
/// mentioning `gtktest` could silently swallow an earlier file's real prescription. Taking
/// a file at a time and flushing at its end makes both unrepresentable rather than fixed —
/// which is why the multi-file corpus in `corpus.rs` stays: it is the evidence the shape
/// still holds.
pub fn prose_prescriptions(files: &[(String, String)]) -> Vec<ProseHit> {
    let mut hits = Vec::new();
    for (name, text) in files {
        let mut pending: Option<(usize, String)> = None;
        let mut replacement_named = false;
        let mut flush = |pending: &mut Option<(usize, String)>, replacement_named: &mut bool| {
            if let Some((line, content)) = pending.take() {
                if !*replacement_named {
                    hits.push(ProseHit {
                        file: name.clone(),
                        line,
                        text: content,
                    });
                }
            }
            *replacement_named = false;
        };
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                flush(&mut pending, &mut replacement_named);
                continue;
            }
            if pending.is_none() && line.contains("#[gtk::test]") {
                pending = Some((index + 1, line.to_string()));
            }
            if line.contains("gtktest") {
                replacement_named = true;
            }
        }
        flush(&mut pending, &mut replacement_named);
    }
    hits
}

/// A `match` over pulldown-cmark's `Event`/`Tag`/`TagEnd` vocabulary that carries a
/// wildcard arm — reported as 1-based line numbers of the offending `_ =>`.
///
/// # Why this is discovered rather than enumerated
///
/// The obvious implementation is a list of the dispatcher functions to check. That
/// list is the bug: `sourcemap::classify` was a fourth dispatcher over this exact
/// vocabulary that nobody had counted among the three TDD 2.25 names, and it ended in
/// `_ => return None` for as long as it existed — so raw HTML put a `U+FFFC` in the
/// buffer, earned no copy node, and silently omitted its construct from copied source.
/// A membership list would have had the same hole, for the same reason.
///
/// So a match is judged by what it MATCHES ON. Any match with an arm naming an
/// `Event::`/`Tag::`/`TagEnd::` variant is a dispatcher over the parser vocabulary,
/// wherever it lives and whatever it is called, and must be exhaustive — so that
/// adding a construct upstream fails to COMPILE rather than rendering as nothing.
///
/// Arms are considered at the match's own brace depth only, so a nested match over
/// some other type keeps its own wildcard and does not indict its parent.
/// Does `line` name a variant of exactly the type `token` ("Event::") introduces —
/// rather than of some other type whose name merely ENDS in it?
///
/// `FileMonitorEvent::AttributeChanged` contains "Event::" and is not a pulldown
/// event; GIO's `FileMonitorEvent` is `#[non_exhaustive]`, so its wildcard arm is
/// mandatory and flagging it would be telling the author to write uncompilable code.
/// A check that does that gets switched off, which is worse than no check.
fn names_variant_of(line: &str, token: &str) -> bool {
    let mut from = 0usize;
    while let Some(rel) = line[from..].find(token) {
        let at = from + rel;
        let preceded_by_name = line[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !preceded_by_name {
            return true;
        }
        from = at + token.len();
    }
    false
}

/// The check 15 opt-out marker. A wildcard arm carrying this token — same line, or on an
/// unbroken run of `//` comment lines immediately above with no blank-line gap — is a
/// declared SELECTOR (it chooses among events by something other than which
/// `Event`/`Tag`/`TagEnd` variant arrived, e.g. caller state already computed above the
/// match) rather than a dispatcher absorbing unnamed variants, and is accepted.
///
/// Deliberately not tied to a number the way `ScrAP-N` is a permanent register entry:
/// check numbers in this gate are stable identifiers already (POLICY cites them as
/// "check 5", "check 8" …), but the marker names what it excuses rather than where the
/// rule lives, so it keeps meaning the same thing if checks are ever renumbered. One
/// hyphenated token, like `ScrAP-N`/`GTK4Rs/AP-N`, so it cannot be split by a `rustfmt`
/// or Markdown wrap and stays grep-able as a whole word.
///
/// FORM ONLY, same limit as check 8's citation rule: this cannot verify the reason is
/// TRUE, only that one was written. `<marker>: ` followed by an empty or all-whitespace
/// remainder does not count — a bare marker with no reason is indistinguishable from a
/// sweep that copied the token without writing the sentence it stands for.
pub const DISPATCH_SELECTOR_MARKER: &str = "dispatch-selector:";

/// The text after [`DISPATCH_SELECTOR_MARKER`] on `line`, or `None` when the marker is
/// absent or carries no reason. Shared by the annotation scan below and by the corpus,
/// so a corpus case is evidence about this exact predicate rather than a re-typed copy.
pub fn marker_reason(line: &str) -> Option<&str> {
    let reason = line.split_once(DISPATCH_SELECTOR_MARKER)?.1.trim();
    if reason.is_empty() {
        None
    } else {
        Some(reason)
    }
}

/// Is the wildcard arm at `lines[index]` annotated with [`DISPATCH_SELECTOR_MARKER`]?
///
/// Same line first (a trailing comment on the arm itself), then an unbroken run of `//`
/// comment lines immediately above — no gap, so the marker cannot be misread as excusing
/// a DIFFERENT wildcard arm sitting a few lines up, or a stale comment left behind when
/// the code beneath it moved. Scanning stops the moment a non-comment line is met.
fn wildcard_is_annotated(lines: &[&str], index: usize) -> bool {
    if marker_reason(lines[index]).is_some() {
        return true;
    }
    let mut i = index;
    while i > 0 {
        i -= 1;
        let trimmed = lines[i].trim_start();
        if !trimmed.starts_with("//") {
            break;
        }
        if marker_reason(trimmed).is_some() {
            return true;
        }
    }
    false
}

/// Does the `'` at `quote` open a character literal, or a lifetime?
///
/// The two share a delimiter and only lookahead separates them. A backslash can only
/// begin an escape (`'\n'`, `'\\'`, `'\''`, `'\u{1F600}'`) — no lifetime starts with
/// one — and an unescaped literal is exactly one character wide, so a closing quote two
/// positions on settles it. `'a`, `'static` and `'_` all fail both tests.
///
/// Closing the literal is the `string || chr` branch's escape machinery, shared with
/// string literals and exercised by their corpus cases. It is deliberately NOT given a
/// char-literal case of its own: braces inside a literal are blanked by that branch
/// whether or not the escape is honoured, and a mis-closed `'\''` leaves a bare quote
/// this predicate then declines — so every mutation of it was found to be unobservable
/// through the brace depth. A test that cannot fail is worse than no test — it occupies
/// the slot a real check would take and reports a pass forever (GEP-1).
fn opens_char_literal(chars: &[char], quote: usize) -> bool {
    match chars.get(quote + 1) {
        Some('\\') => true,
        Some(_) => chars.get(quote + 2) == Some(&'\''),
        None => false,
    }
}

/// The brace depth AFTER every character of `bytes`, and whether each character sits
/// inside a comment or a string/char literal — so a brace in one cannot move the depth.
/// Shared by check 15 and check 24's test-module skipper; its corpus is check 15's.
fn brace_model(bytes: &[char]) -> (Vec<i32>, Vec<bool>) {
    // Depth of every character, with comments and literals blanked so a brace inside
    // one cannot move it. `None` marks a character that is inside a comment/literal.
    let mut depth = vec![0i32; bytes.len()];
    let mut inert = vec![false; bytes.len()];
    let (mut d, mut i) = (0i32, 0usize);
    let (mut line_comment, mut block_comment, mut string, mut chr, mut escape) =
        (false, false, false, false, false);
    while i < bytes.len() {
        let c = bytes[i];
        let next = bytes.get(i + 1).copied().unwrap_or('\0');
        if line_comment {
            inert[i] = true;
            if c == '\n' {
                line_comment = false;
            }
        } else if block_comment {
            inert[i] = true;
            if c == '*' && next == '/' {
                inert[i + 1] = true;
                i += 1;
                block_comment = false;
            }
        } else if string || chr {
            inert[i] = true;
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if (string && c == '"') || (chr && c == '\'') {
                string = false;
                chr = false;
            }
        } else if c == '/' && next == '/' {
            line_comment = true;
            inert[i] = true;
        } else if c == '/' && next == '*' {
            block_comment = true;
            inert[i] = true;
        } else if c == '"' {
            string = true;
            inert[i] = true;
        } else if c == '\'' && opens_char_literal(bytes, i) {
            // Rust spells a CHARACTER LITERAL and a LIFETIME with the same delimiter, so
            // this arm cannot be a bare `c == '\''` — that would open a "literal" at the
            // first `'a` and blank the rest of the file, which is why the arm was simply
            // missing rather than wrong. With no arm at all the model never entered a
            // char literal, so `'{'` and `'}'` moved the brace depth and the check went
            // blind in every file containing one.
            chr = true;
            inert[i] = true;
        } else {
            if c == '{' {
                d += 1;
            } else if c == '}' {
                d -= 1;
            }
        }
        depth[i] = d;
        i += 1;
    }
    (depth, inert)
}

/// The brace depth at the END of each line of `text`, indexed as `text.lines()` is — so a
/// caller can find where a block opened on line `j` closes: the first line whose end depth
/// is back at line `j - 1`'s.
pub fn line_end_depths(text: &str) -> Vec<i32> {
    let chars: Vec<char> = text.chars().collect();
    let (depth, _) = brace_model(&chars);
    let mut out = Vec::new();
    let mut current = 0;
    let mut open_line = false;
    for (i, c) in chars.iter().enumerate() {
        current = depth[i];
        open_line = true;
        if *c == '\n' {
            out.push(current);
            open_line = false;
        }
    }
    if open_line {
        out.push(current);
    }
    out
}

pub fn parser_dispatch_wildcards(text: &str) -> Vec<usize> {
    const VOCABULARY: [&str; 3] = ["Event::", "Tag::", "TagEnd::"];
    let bytes: Vec<char> = text.chars().collect();
    let (depth, inert) = brace_model(&bytes);

    // Line starts, and each line's depth at its first non-space character.
    // Collected up front (not a plain `.enumerate()` over the iterator) so an annotated
    // wildcard can look at the lines ABOVE it for a `DISPATCH_SELECTOR_MARKER` comment.
    //
    // **Each line's start is DERIVED from the text, never re-accumulated from the
    // lines' own lengths** (F-AP-B-102). `lines()` strips both bytes of a `\r\n` while
    // an accumulator adding one for the terminator falls a character behind per line,
    // so on a CRLF checkout every position-indexed lookup below reads the wrong place —
    // and past about thirty lines the check sees no `match` block at all and reports
    // PASS having found nothing. Windows is the one platform whose `.gitattributes`
    // guarantees those endings, so it was silent, green, and green only where nobody
    // looks. `lint::read_text` folds the endings too; this function is correct without
    // that help, because a decision that is only right once its caller has corrected it
    // is not a decision.
    let mut all_lines: Vec<&str> = Vec::new();
    let mut line_starts: Vec<usize> = Vec::new();
    {
        let mut at = 0usize;
        for raw in text.split_inclusive('\n') {
            let line = raw.strip_suffix('\n').unwrap_or(raw);
            all_lines.push(line.strip_suffix('\r').unwrap_or(line));
            line_starts.push(at);
            at += raw.chars().count();
        }
    }
    let mut findings = Vec::new();
    let mut match_depths: Vec<(i32, bool, Vec<usize>)> = Vec::new(); // (depth, dispatches, wildcard lines)
    for (index, line) in all_lines.iter().copied().enumerate() {
        let trimmed = line.trim_start();
        // CHAR offsets, not byte offsets. `depth`/`inert` are indexed by character
        // position, so accumulating `line.len()` (bytes) silently desynchronises them
        // the moment the file contains a multi-byte character — and this tree's
        // comments are full of box-drawing rules and em dashes. The first version of
        // this predicate did exactly that: it reported the first offending dispatcher
        // in `sourcemap.rs` and missed the textually identical one below it, because by
        // then the indices had drifted past the arms. An ASCII-only corpus cannot see
        // this, which is why one of the cases below is deliberately not ASCII.
        let lead = line_starts[index] + (line.chars().count() - trimmed.chars().count());
        let line_depth = depth
            .get(lead.min(depth.len().saturating_sub(1)))
            .copied()
            .unwrap_or(0);
        let is_inert = inert.get(lead).copied().unwrap_or(false);

        if !is_inert && trimmed.contains("match ") {
            // A match block's arms sit one level deeper than the `match` line itself.
            match_depths.push((line_depth + 1, false, Vec::new()));
        }
        if let Some(open) = match_depths
            .iter_mut()
            .rev()
            .find(|(md, _, _)| *md == line_depth)
        {
            if !is_inert {
                if VOCABULARY.iter().any(|v| names_variant_of(trimmed, v)) {
                    open.1 = true;
                }
                if (trimmed.starts_with("_ =>") || trimmed.starts_with("_ if "))
                    && !wildcard_is_annotated(&all_lines, index)
                {
                    open.2.push(index + 1);
                }
            }
        }
        // Close out any match whose arm level is no longer live.
        while let Some((md, dispatches, lines)) = match_depths.last() {
            if *md > line_depth + 1 {
                if *dispatches {
                    findings.extend(lines.iter().copied());
                }
                match_depths.pop();
            } else {
                break;
            }
        }
    }
    for (_, dispatches, lines) in match_depths {
        if dispatches {
            findings.extend(lines);
        }
    }
    findings.sort_unstable();
    findings.dedup();
    findings
}

/// Check 25's predicate: the 1-based line numbers on which a numbered POLICY step is cited.
///
/// POLICY § Build pipeline numbers none of its steps — the step list is the contract's,
/// `scripts/pipeline.steps` — so any "POLICY … step N" sends the reader to an address that
/// no longer exists. When the numbered list was replaced by a pointer, 23 such citations
/// were left dangling, one of them in a reason every Linux run prints, and check 6 could
/// not see them because a section-plus-step citation is not a path.
///
/// Read ACROSS a line break, because a comment wraps wherever it likes: two of the 23 put
/// the document name at the end of one comment line and the step on the next. Each break
/// and the comment leader after it (`//!`, `///`, `//`, `#`, `*`, `>`) reads as one space.
/// The citation must stay inside one sentence: a full stop or semicolon ends the window,
/// so a POLICY mention and an unrelated contract step later in the paragraph do not pair.
pub fn policy_step_citations(text: &str) -> Vec<usize> {
    static RX: OnceLock<Regex> = OnceLock::new();
    let cite = rx(
        &RX,
        r"(?i)\bPOLICY(?:\.md)?\b[^.;\n]{0,60}?\bsteps?\s+[0-9]",
    );
    // The joined view, with each joined byte's source line recorded beside it.
    let mut joined = String::with_capacity(text.len());
    let mut line_of = Vec::with_capacity(text.len());
    for (index, line) in text.lines().enumerate() {
        let body = if index == 0 {
            line
        } else {
            joined.push(' ');
            line_of.push(index + 1);
            line.trim_start()
                .trim_start_matches(['/', '!', '#', '*', '>'])
                .trim_start()
        };
        joined.push_str(body);
        line_of.extend(std::iter::repeat_n(index + 1, body.len()));
    }
    let mut lines: Vec<usize> = cite
        .find_iter(&joined)
        .map(|m| line_of[m.start()])
        .collect();
    lines.dedup();
    lines
}

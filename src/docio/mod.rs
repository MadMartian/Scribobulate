//! Document file I/O, kept off the GTK main thread.
//!
//! Every read and write of a *user document* — Open, session restore, link
//! navigation, crash recovery's twin check, Save, Save As, Reload, and the live
//! reload monitor's re-read — passes through this module, and every one of them
//! does its blocking work on GLib's I/O thread pool rather than on the thread
//! running the main loop.
//!
//! # Why this module exists at all
//!
//! A `std::fs::read_to_string` in a GTK signal handler freezes the window for as
//! long as the filesystem takes to answer. On a local disk that is imperceptible,
//! which is why it survived so long; on an unresponsive NFS or FUSE mount, a
//! synced cloud folder, or a spun-down drive, it is an indefinite hang of a
//! window the user is looking at. `sdd/POLICY.md` § Prohibited actions has always
//! forbidden it and TDD 1.4 has always required the window to stay responsive —
//! the code simply did not comply.
//!
//! # The shape: blocking core, async skin
//!
//! Each operation is written **once**, as an ordinary synchronous function, and
//! then handed to [`off_main`]. Nothing is reimplemented against an async
//! filesystem API, and that is deliberate rather than lazy:
//!
//! * The read carries the admission check POLICY § Input limits makes mandatory
//!   (`limits::is_regular_file_within_limit`, on real [`std::fs::Metadata`]).
//!   GIO's `query_info` would mean re-deriving "is this a regular file, is it
//!   under the cap" from a different vocabulary — and POLICY's own words for that
//!   are "a caller that reimplements one half has reimplemented the bug".
//! * The write is [`support::atomic_io::write_atomic`], which owns its temp file,
//!   its mode/ownership preservation and its rename. GIO's `replace_contents`
//!   promotes its own temp from the stream's *close* path, which has already
//!   discarded the knowledge that the write failed — measured here as a
//!   known-good file becoming 0 bytes (GTK4Rs/AP-167). Swapping our write for GIO's
//!   would move this I/O off the main thread by giving up the guarantee the I/O
//!   exists to provide.
//!
//! So the blocking functions stay exactly as tested, and the only new thing is
//! *where* they run.
//!
//! # The pool this shares, and the bound on it
//!
//! `gio::spawn_blocking` and GIO's own async file operations are one process-wide
//! 10-thread pool — the same one the crash-recovery snapshot writer goes through.
//! Occupying too much of it makes snapshots late, which is unprotected unsaved
//! work. [`pool`] carries the measurements and the bound that prevents it.
//!
//! # The enforcement mechanism is encapsulation, not a lint
//!
//! POLICY § Typed GTK seams requires a promoted contract to land with its
//! mechanism. Here it is module privacy: the blocking halves are private to this
//! file, so the only way to read or write a document from anywhere else in the
//! crate is through the `async fn`s below. A `clippy.toml` ban on
//! `std::fs::read_to_string` was considered and rejected on POLICY's own
//! true-positive test — the crate has dozens of legitimate calls in tests, in
//! `atomic_io`, and in `session`/`config` — and a ban that fires mostly on
//! innocent calls only teaches people to reach for `#[allow]`.
//!
//! # What is deliberately NOT here
//!
//! The application's own small state files — `session.toml`, the config file, the
//! crash-recovery swap directory scan — are still read synchronously at startup.
//! They are ours, they live in the state directory, they are small and bounded,
//! and their contents *decide* whether any window is built at all, so there is
//! nothing on screen to keep responsive while they are read. The boundary this
//! module draws is **document I/O off the main thread; the application's own
//! state files not**.

pub(crate) mod budget;
pub(crate) mod content;
mod pool;
pub(crate) mod rename;

// `NameChange`/`NameRefusal`/`FsRules` are deliberately NOT re-exported: they appear
// in `validate_new_name`'s signature but no caller outside this module names them
// (the dialog maps them straight to `()` and a string), and re-exporting a type
// nobody spells is an unused import under `-D warnings`.
pub(crate) use rename::{host_rules, rename_document, validate_new_name, RenameError};

// Gated to the same cfg as its only callers (the gtk-integration-tests modules in
// `window::save`), not the broader `cfg(test)`: under a bare `cargo test` the callers
// are not compiled and the re-export became an unused import.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) use pool::slow_io;

use crate::limits;
use content::Refusal;
use pool::off_main;
pub(crate) use pool::{read_snapshot_head, read_snapshot_head_blocking};
use std::path::{Path, PathBuf};

/// A document as it came off disk: what to title it, what text to show, and
/// whether it is safe to save back over.
///
/// `backing` is `Some` **only** when the returned `source` is the file's real
/// content. It is `None` for a brand-new blank document (no path at all) and for
/// a file that exists but could not be read or was refused — because in those
/// cases `source` is a placeholder notice the user never wrote, and a later save
/// must not be able to write that notice over their file (C3).
pub(crate) struct LoadedDoc {
    pub(crate) title: String,
    pub(crate) source: String,
    pub(crate) backing: Option<PathBuf>,
    /// `backing` names no file yet: the document was opened as a new one.
    pub(crate) never_on_disk: bool,
}

/// What the filesystem said about a document path — the whole result of the
/// blocking half, with no message formatting and no logging in it.
///
/// Separating this from the prose below is what lets the classification be
/// unit-tested against a real filesystem with no main loop, no display and no
/// async runtime, while the messages and the `log::` records stay on the main
/// thread where the forensic breadcrumb ring expects them.
enum DocRead {
    /// Refused: before being read (not a regular file, or over the cap), or once its
    /// bytes were seen (a NUL — [`content`]).
    Refused(Refusal),
    /// Read in full.
    Loaded(String),
    /// Nothing there — an intended NEW document (TDD 1.3), not an error.
    Missing,
    /// Exists, but could not be read (permissions, non-UTF-8, I/O error) — C3.
    Failed(std::io::Error),
}

/// The UTF-8 byte-order mark, as text (`U+FEFF`) and as the three bytes
/// `EF BB BF` it encodes to.
///
/// Two spellings because two of the readers below hold the file as a `String` and
/// one holds it as raw bytes for a digest; they must agree, or a document with a
/// BOM would load stripped and then compare unstripped against its own file.
const UTF8_BOM: &str = "\u{feff}";
const UTF8_BOM_BYTES: &[u8] = UTF8_BOM.as_bytes();

/// Drop a leading UTF-8 BOM from a document's text.
///
/// **The invariant: no read through this module ever yields a BOM.** A BOM is an
/// encoding artefact, not document content, and leaving it in the first token is
/// what made a file starting `# Heading` render its `#` literally and report "No
/// headings" — the construct is no longer at the start of the line as far as the
/// Markdown scan is concerned, and only the *first* construct is affected, which
/// is what makes it read as a bad fixture rather than a bug. Windows tooling emits
/// BOMs routinely (PowerShell 5.1's `Set-Content -Encoding utf8`, and Notepad for
/// years), so this is an ordinary authoring path rather than a curiosity.
///
/// It has to be applied at **every** reader here, not just the display one: the
/// save guard compares the on-disk bytes against the in-memory baseline, and crash
/// recovery digests the on-disk twin against the digest of that same baseline. A
/// BOM stripped on one side of either comparison and not the other turns every
/// save of a BOM-carrying document into a spurious "File changed on disk" prompt,
/// and every recovery of one into a spurious stale-baseline verdict. Doing it at
/// the module's own door — whose blocking halves are private, so there is no other
/// route to a document — is what makes "every reader" checkable rather than
/// remembered.
///
/// **A BOM is not restored on save.** The buffer is the document, the buffer has
/// no BOM, and `write_document` writes the buffer; so the first explicit save of a
/// BOM-carrying file normalises it away. That is a deliberate choice over carrying
/// a per-tab "this file had a BOM" flag through the write path, the Save As path
/// and the snapshot format — the app has no other encoding state, and nothing else
/// currently needs any. The file is untouched until the user actually saves it.
fn without_bom(text: String) -> String {
    match text.strip_prefix(UTF8_BOM) {
        // Only pays for the copy when there is actually a BOM to remove.
        Some(rest) => rest.to_string(),
        None => text,
    }
}

/// Repair a document's line endings on the way in: a lone `\r` becomes `\n`
/// ([`crate::lineendings`], which states the measurements and why CRLF is left alone).
///
/// This sits beside [`without_bom`] because it is the same kind of obligation and it
/// binds for the same reason. GTK treats a bare `\r` as a line separator and
/// pulldown-cmark does not, so an unrepaired one renders the whole document as a
/// single heading in the preview and the outline while the editor beside it looks
/// correct — and the repair therefore has to happen where the *source text* is
/// produced, not where the editor buffer is filled, because the preview is built from
/// that same string and never reads the buffer.
///
/// And like the BOM strip, it has to be applied at **every** reader here, not just the
/// display one. The save guard compares the on-disk text against the in-memory
/// baseline and crash recovery digests the on-disk twin against that same baseline; a
/// repair applied on one side of either comparison and not the other turns every save
/// of a lone-CR document into a spurious "File changed on disk" prompt and every
/// recovery of one into a spurious stale-baseline verdict. The blocking halves are
/// private, so doing it at the module's own door makes "every reader" checkable rather
/// than remembered.
///
/// **The original bytes are not restored on save**, on exactly the reasoning
/// [`without_bom`] records for the BOM: the buffer is the document, the buffer has no
/// lone `\r`, and `write_document` writes the buffer. The file is untouched until the
/// user actually saves it, at which point it gains the line endings the rest of the
/// world uses.
fn repaired(text: String) -> String {
    // Keeps the `Cow` rather than allocating unconditionally, which is what its sibling
    // `without_bom` does thirty lines up and deliberately so: `normalize_lone_cr` returns
    // `Borrowed` for every document this application produces and every same-application
    // copy, so the common case is no allocation at all. `into_owned()` on a `Borrowed`
    // copies the whole document to change nothing.
    match crate::lineendings::normalize_lone_cr(&text) {
        std::borrow::Cow::Borrowed(_) => text,
        std::borrow::Cow::Owned(repaired) => repaired,
    }
}

/// [`repaired`] for the raw-bytes reader. Same invariant, same reason.
fn repaired_bytes(bytes: Vec<u8>) -> Vec<u8> {
    crate::lineendings::normalize_lone_cr_bytes(bytes)
}

/// [`without_bom`] for the raw-bytes reader. Same invariant, same reason.
fn without_bom_bytes(mut bytes: Vec<u8>) -> Vec<u8> {
    if bytes.starts_with(UTF8_BOM_BYTES) {
        bytes.drain(..UTF8_BOM_BYTES.len());
    }
    bytes
}

/// The name half of admission, against this host's rules ([`content::screen_name`]).
fn screen_name(path: &Path) -> Result<(), Refusal> {
    content::screen_name(path, host_rules())
}

/// The blocking half of [`read_document`]: stat, admit, read. Runs on the pool.
fn read_document_blocking(path: &Path) -> DocRead {
    // The name before anything else, the orphan scan's `exists()` included: on Windows
    // that stat is itself an open of the device (`content::screen_name`).
    if let Err(refusal) = screen_name(path) {
        return DocRead::Refused(refusal);
    }
    // Before anything else: a crash between the two steps of a case-only rename
    // leaves the document under `<name>.rename-<pid>-<seq>` and nothing at `path`,
    // so an absence here is not always the intended-new-document it looks like
    // (`rename::recover_rename_orphan`). Recovering at the module's own door rather
    // than at one call site is what makes it cover Open, session restore, link
    // navigation and crash recovery alike — the blocking halves are private, so this
    // is the only route to a document.
    //
    // Ordered ahead of the admission check on purpose: a recovered file must be
    // stat'd and size-capped like any other, not admitted because it was absent when
    // the check ran. Costs one `read_dir` of the parent, and only on a path that is
    // missing — never on an ordinary open.
    if !path.exists() {
        rename::recover_rename_orphan(path);
    }
    // Admission check BEFORE the read (QA round 3, D-4). `read_to_string` on an
    // unbounded input is an unbounded allocation, and the content is then held in
    // three copies (this `String`, the `GtkTextBuffer`, the render products) — so
    // the cost is a multiple of the file size. Worse, a FIFO never ends and a
    // character device never runs out, so neither is a size question at all:
    // `limits::is_regular_file_within_limit` tests type AND size because either
    // alone admits the other's failure case.
    //
    // A `metadata` error is deliberately NOT treated as a refusal — it falls
    // through to the read below, so "not found" keeps producing a new empty
    // document (TDD 1.3) and every other error keeps its existing message and its
    // existing C3 handling. This check can only ADD refusals, never reclassify an
    // outcome the read was already getting right.
    //
    // Residual race, stated rather than papered over: the path is stat'd and then
    // opened by name, so a file swapped for a FIFO in between slips past. Opening
    // first and stat'ing the handle would close that, but `open()` on a FIFO
    // blocks — which is the very hang this guard exists to prevent. Since the read
    // now runs on the pool, losing that race costs a pool thread rather than the
    // window, which is a strictly smaller failure than the one this guard was
    // written for. The guard is a resource bound, not a security boundary; the
    // security boundary for paths is `links::resolve_image`/the doc-link gate,
    // which is canonicalize-based and unaffected by this.
    if let Ok(meta) = std::fs::metadata(path) {
        if let Err(refusal) = limits::is_regular_file_within_limit(&meta) {
            return DocRead::Refused(refusal.into());
        }
    }
    // Distinguish "not found" (an intended new document — TDD 1.3, empty and
    // creatable on save) from "exists but unreadable" (C3, see above).
    //
    // A NUL is valid UTF-8 and the editor cannot hold it, so it is refused here, after
    // the read, like an admission failure (`content`'s module doc: admitted, it opened
    // an EMPTY editor against a full baseline, and a Save wrote nothing over the file).
    match std::fs::read_to_string(path) {
        Ok(text) => match content::screen(text.as_bytes()) {
            Ok(()) => DocRead::Loaded(repaired(without_bom(text))),
            Err(refusal) => DocRead::Refused(refusal.into()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DocRead::Missing,
        Err(e) => DocRead::Failed(e),
    }
}

/// Placeholder document shown when a file exists but cannot be read (permissions,
/// non-UTF-8, I/O error). Opening such a file as a blank, path-backed document
/// would let a save silently overwrite content the user never saw (C3); instead
/// the tab shows this notice and is given NO backing path, so Save stays disabled.
fn read_error_doc(path: &Path, err: &std::io::Error) -> String {
    format!(
        "# ⚠ Could not open file\n\n{}\n\n{err}\n",
        notice_path_span(path)
    )
}

/// A path rendered as a Markdown code span that a hostile FILENAME cannot break out of.
///
/// Both notices below show a path the reader did not necessarily choose — link
/// navigation reaches them — so the name in one is not necessarily trusted text. A
/// filename may legally contain a newline or a backtick, and each defeats a naive
/// `` `{}` `` differently: the newline ends the line so what follows starts a new
/// block, and the backtick closes the span early so the rest of the name is parsed as
/// Markdown. Reaching this needs an attacker to control a filename on the local
/// filesystem AND a link in an untrusted document pointing at it — contrived on a
/// single-user desktop, merely plausible on a shared machine — and the impact is capped
/// anyway (these documents get `backing: None`, so no save can write one back, and the
/// renderer enables no raw-HTML or scripting construct). It is closed regardless,
/// because the alternative is re-deriving that whole argument every time either notice
/// is edited.
///
/// Two mechanisms, because one does not cover the other:
/// - Each control character (a newline among them) is rendered through `escape_debug`,
///   which makes it inert and keeps the name legible. Only those: escaping the whole
///   name doubled every backslash of a Windows path and put one before each quote.
/// - The span's delimiter is then made **longer than the longest backtick run in the
///   name**, which is CommonMark's own rule for this and the only thing that works —
///   a backslash escape is NOT honoured inside a code span, so escaping cannot solve
///   the backtick half. A name that begins or ends with a backtick additionally gets
///   the padding space CommonMark strips back off on render.
fn notice_path_span(path: &Path) -> String {
    let mut name = String::new();
    for c in path.display().to_string().chars() {
        if c.is_control() {
            name.extend(c.escape_debug());
        } else {
            name.push(c);
        }
    }

    let longest_run = name
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let delim = "`".repeat(longest_run + 1);
    let pad = if name.starts_with('`') || name.ends_with('`') {
        " "
    } else {
        ""
    };

    format!("{delim}{pad}{name}{pad}{delim}")
}

/// The placeholder shown when a path is REFUSED rather than failed (QA round 3,
/// D-4). Deliberately worded differently from [`read_error_doc`]: "could not"
/// invites the user to retry or check permissions, and neither will help here —
/// the application declined, and the reason is a property of the file that will
/// not change on its own.
fn refusal_doc(path: &Path, refusal: &Refusal) -> String {
    format!(
        "# ⚠ Refused to open file\n\n{}\n\n{refusal}\n",
        notice_path_span(path)
    )
}

/// Say it where the application was started, if that is still there: `eprintln!` panics once
/// the terminal has been closed (TDD 33.17a).
fn tell_the_terminal(what: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "scribobulate: {what}");
}

/// Turn a completed [`DocRead`] into the document to show. Main-thread half: the
/// user-facing prose and the lifecycle records (POLICY § Logging — `info` is the
/// forensic threshold, and these must reach the breadcrumb ring the crash report
/// dumps, which is main-thread state).
fn describe(path: &Path, title: String, read: DocRead) -> LoadedDoc {
    match read {
        DocRead::Refused(refusal) => {
            log::warn!("refusing to load {}: {refusal}", path.display());
            tell_the_terminal(&format!("refusing to load {}: {refusal}", path.display()));
            LoadedDoc {
                title,
                source: refusal_doc(path, &refusal),
                // `None` backing path, exactly as for an unreadable file: the user
                // never saw this content, so a later save must not be able to
                // overwrite it with the refusal notice (C3).
                backing: None,
                never_on_disk: false,
            }
        }
        DocRead::Loaded(content) => {
            // The size, never the content (TDD 21.10): this record reaches the
            // persistent log and every crash report.
            log::info!("loaded {} ({} bytes)", path.display(), content.len());
            LoadedDoc {
                title,
                source: content,
                backing: Some(path.to_path_buf()),
                never_on_disk: false,
            }
        }
        DocRead::Missing => {
            log::info!("opened {} as a new document (not on disk)", path.display());
            LoadedDoc {
                title,
                source: String::new(),
                backing: Some(path.to_path_buf()),
                never_on_disk: true,
            }
        }
        DocRead::Failed(e) => {
            log::warn!("cannot read {}: {e}", path.display());
            tell_the_terminal(&format!("cannot read {}: {e}", path.display()));
            LoadedDoc {
                title,
                source: read_error_doc(path, &e),
                backing: None,
                never_on_disk: false,
            }
        }
    }
}

/// The window/tab title for a document path — filename plus the app name, so the
/// window is identifiable in taskbars and window switchers ("README.md —
/// Scribobulate").
///
/// The formula itself is [`crate::winstate::window_title_for_tabs`]'s, called for
/// the one-tab case: this function's job is to turn a *path* into the name that
/// formula takes, not to re-derive what a title looks like. Keeping it a caller
/// rather than a copy is what stops the two from drifting apart the way Save As's
/// third derivation did.
fn title_for(path: &Path) -> String {
    let filename = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "untitled".to_string());
    crate::winstate::window_title_for_tabs(1, Some(&filename))
}

/// Read a document's initial source text and compute its window/tab title.
///
/// Shared by every path that opens a document — the interactive/CLI/D-Bus `open`
/// route, session restore, link navigation and crash recovery — so their read
/// logic cannot drift apart.
pub(crate) async fn read_document(path: Option<&Path>) -> LoadedDoc {
    let Some(p) = path else {
        return LoadedDoc {
            title: "Scribobulate".to_string(),
            source: crate::app::WELCOME.to_string(),
            backing: None,
            never_on_disk: false,
        };
    };
    let title = title_for(p);
    let owned = p.to_path_buf();
    let read = off_main(move || read_document_blocking(&owned)).await;
    describe(p, title, read)
}

/// Read a document that is **already open**, for a comparison rather than a
/// display: the save guard's "did this change under me?" check, an explicit
/// Reload, and the file monitor's re-read.
///
/// Unlike [`read_document`] this reports failure as an error rather than as a
/// placeholder document, because every caller has its own answer for a failed
/// read and none of them wants a notice pasted into the user's buffer.
///
/// It carries the same admission check as [`read_document`], which is new: these
/// three re-read a path that was admitted once, at open time, and then trusted
/// forever. POLICY § Input limits says *every* read of a document path goes
/// through the check, and a file can grow past the cap — or be replaced by
/// something that is not a regular file — long after it was opened. A refusal
/// surfaces as an ordinary read error, so each caller's existing failure handling
/// covers it: Save asks before overwriting, an explicit Reload reports it, and the
/// monitor stays silent.
pub(crate) async fn read_document_text(path: PathBuf) -> std::io::Result<String> {
    off_main(move || read_document_text_blocking(&path)).await
}

/// The blocking half of [`read_document_text`]. Runs on the pool.
fn read_document_text_blocking(path: &Path) -> std::io::Result<String> {
    screen_name(path).map_err(Refusal::into_io_error)?;
    // `metadata` first so a genuinely missing file still reports `NotFound` — the
    // save guard distinguishes that case (nothing to conflict with, safe to write)
    // from every other failure (cannot verify, ask first), and collapsing the two
    // is the QA round-2 N6 defect.
    let meta = std::fs::metadata(path)?;
    if let Err(refusal) = limits::is_regular_file_within_limit(&meta) {
        return Err(Refusal::from(refusal).into_io_error());
    }
    // The same content screen as the display reader: a file that GAINS a NUL while
    // open is refused on re-read (TDD 5.5) — Reload reports it, the save guard asks,
    // the watcher stays silent — rather than loaded into a buffer that drops it whole.
    let text = std::fs::read_to_string(path)?;
    content::screen(text.as_bytes()).map_err(|r| Refusal::from(r).into_io_error())?;
    Ok(repaired(without_bom(text)))
}

/// Read a document's raw bytes for a content comparison — crash recovery's check
/// that the on-disk twin still matches the baseline its snapshot was taken
/// against. Bytes rather than text because the answer is a digest, not something
/// anyone reads.
///
/// "Raw" means undecoded, not unfiltered: a leading BOM comes off here too, because
/// the digest this feeds is compared against one taken over the in-memory baseline,
/// which never has one ([`without_bom`]).
pub(crate) async fn read_document_bytes(path: PathBuf) -> std::io::Result<Vec<u8>> {
    off_main(move || {
        screen_name(&path).map_err(Refusal::into_io_error)?;
        let meta = std::fs::metadata(&path)?;
        if let Err(refusal) = limits::is_regular_file_within_limit(&meta) {
            return Err(Refusal::from(refusal).into_io_error());
        }
        // Screened like the text readers, so this reader never admits what they refuse.
        let bytes = std::fs::read(&path)?;
        content::screen(&bytes).map_err(|r| Refusal::from(r).into_io_error())?;
        Ok(repaired_bytes(without_bom_bytes(bytes)))
    })
    .await
}

/// Read the HTML file at `path` and convert it to Markdown ([`crate::docimport`]), both
/// off the main thread. The error is the file's, the refusal its content's.
///
/// Admitted like a document, but not screened for a NUL: UTF-16 is full of them, so that
/// is asked of the decoded text.
pub(crate) async fn import_html(
    path: PathBuf,
) -> std::io::Result<Result<String, crate::docimport::Refusal>> {
    off_main(move || {
        screen_name(&path).map_err(Refusal::into_io_error)?;
        let meta = std::fs::metadata(&path)?;
        if let Err(refusal) = limits::is_regular_file_within_limit(&meta) {
            return Err(Refusal::from(refusal).into_io_error());
        }
        crate::docimport::convert(std::fs::read(&path)?)
    })
    .await
}

/// Download the document at `address` and turn it into Markdown ([`crate::docimport`]),
/// both off the main thread. The error is worded for the reader.
///
/// It holds one of this module's slots for as long as the site takes, so its caller has
/// only one out at a time (`window::import`).
pub(crate) async fn import_address(address: String) -> Result<(String, Option<String>), String> {
    off_main(move || {
        let document = fetch::fetch_document(&address).map_err(|error| {
            let detail = error.to_string();
            // The client names an address it cannot parse, such as a redirect's.
            let detail = if detail.contains("://") {
                "a bad address"
            } else {
                &detail
            };
            log::info!("import: download failed: {detail}");
            crate::docimport::describe_fetch_error(&error)
        })?;
        let name = crate::docimport::suggested_name_at(&document.address);
        match crate::docimport::fetched(document) {
            Ok(Ok(markdown)) => Ok((markdown, name)),
            Ok(Err(refusal)) => Err(refusal.to_string()),
            Err(error) => Err(error.to_string()),
        }
    })
    .await
}

/// Clear away what a session saved under another name replaced there, which may be large
/// (`app::rebind`).
pub(crate) async fn settle_session(folder: PathBuf) -> std::io::Result<()> {
    off_main(move || sessions::contents::settle(&folder)).await
}

/// Do what an editor does about updates that must not hold up the main thread, off it:
/// reading what is installed, and removing what is left of a download (`app::update`).
pub(crate) async fn work_on_update<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    off_main(work).await
}

/// The named sessions under `app_state` (`app::sessionsmenu`), read off the main thread
/// through the same gate as every document read: the folder can be on a share.
pub(crate) async fn list_sessions(
    app_state: PathBuf,
) -> std::io::Result<Vec<sessions::store::Stored>> {
    off_main(move || sessions::store::list(&app_state)).await
}

/// Which directory stands at `dir` — an open document's folder — asked off the main
/// thread (`window::rewatch`). Through the same admission gate as every document read,
/// so a folder on a hung share holds one of this application's slots rather than a
/// thread it never gave back.
pub(crate) async fn folder_identity(
    dir: PathBuf,
) -> std::io::Result<crate::platform::FolderIdentity> {
    off_main(move || crate::platform::folder_identity(&dir)).await
}

/// The stamp of the file at `path` — an open document GIO's monitor cannot watch — asked
/// off the main thread (`window::rewatch`), through the same gate as
/// [`folder_identity`] for the same reason: the file is on a share, which can hang.
/// Metadata only: the content is read by the re-read a moved stamp asks for, which takes
/// the admission check like every other.
pub(crate) async fn file_stamp(path: PathBuf) -> std::io::Result<crate::winstate::FileStamp> {
    off_main(move || std::fs::metadata(&path).map(|meta| crate::winstate::FileStamp::of(&meta)))
        .await
}

/// Write a document to `path` atomically, off the main thread.
///
/// The atomicity is [`support::atomic_io::write_atomic`]'s and is unchanged by
/// running here — it writes a co-located temp and renames it into place, so an
/// interruption at any point (including the process dying while the pool thread
/// is mid-write) leaves the previous file intact rather than truncated.
///
/// A Windows device name is refused, as on the read side ([`screen_name`]), before the
/// write addresses the device — by `atomic_io`'s staging step, with the same
/// [`Refusal`] wording, so every writer through it is covered and this one carries no
/// second copy. MEASURED before the screen: a Save As to `nul.md` already failed, but
/// as a bare "Incorrect function." (os error 1) and `com9.md` as "cannot find the
/// file", neither saying why — and whether a write fails at all depends on the device,
/// which is not a property to lean on. The refusal is an ordinary write error, so every
/// caller's existing handling covers it: Save As shows "Could not save the file" with
/// the reason, and the document stays untitled.
pub(crate) async fn write_document(path: PathBuf, content: String) -> std::io::Result<()> {
    off_main(move || support::atomic_io::write_atomic(&path, &content)).await
}

/// Test-only: iterate the default main context until `done` reports true, and
/// report whether it did.
///
/// Document I/O completes on the main context, so a test driving an operation that
/// used to be synchronous — Save, Reload, Open, following a link — has to let the
/// loop run before it can assert. This is that step, in one place, so each test
/// site is a single line naming the condition it is waiting for.
///
/// A thin, module-local name for [`crate::testpump::until_or_for`] with
/// [`crate::testpump::Clock::Worker`]: the wakeup here is a thread-pool completion
/// posted to this context (M31 moved the mechanism itself there — see that module's
/// rustdoc for why it blocks rather than spins, and why the deadline is a failure
/// bound, GTK4Rs/AP-122, never the completion signal). The 20 s deadline is kept
/// exactly as measured here rather than `Worker`'s 30 s default, so this call's
/// timing is unchanged by the move.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn settle(done: impl FnMut() -> bool) -> bool {
    crate::testpump::until_or_for(
        crate::testpump::Clock::Worker,
        std::time::Duration::from_secs(20),
        done,
    )
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod other_reader_tests;

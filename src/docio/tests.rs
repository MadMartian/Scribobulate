//! The unit tests of the document I/O module (`docio`).

use super::*;

/// A filename cannot break out of the code span the placeholder notices wrap it
/// in. Both notices are shown for a path the reader did not choose — link
/// navigation reaches them — so the name in them is not necessarily trusted text.
#[test]
fn a_hostile_filename_cannot_inject_markdown_into_a_placeholder_notice() {
    // A backtick closes the span; a newline ends the line and lets what follows
    // start a new block. Both are legal in a POSIX filename.
    let hostile = Path::new("evil`\n# Injected heading\n[click](http://example.invalid)`");

    let refused = refusal_doc(hostile, &limits::LoadRefusal::NotARegularFile.into());
    let errored = read_error_doc(
        hostile,
        &std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
    );

    for (which, doc) in [("refusal", &refused), ("read error", &errored)] {
        let body = doc
            .split_once("\n\n")
            .expect("the notice has a heading and a body")
            .1;
        let name_line = body.lines().next().expect("the code span is one line");

        // The newline half: nothing the filename carries may start a new block.
        assert!(
            !doc.contains("\n# Injected heading"),
            "{which} notice let the filename start a new block: {doc:?}"
        );

        // The backtick half: the span must actually parse as ONE code span, i.e.
        // its opening delimiter run must be longer than any run inside the name.
        let opening = name_line.len() - name_line.trim_start_matches('`').len();
        let inner = &name_line[opening..name_line.len() - opening];
        let longest_inside = inner.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        assert!(
            opening > longest_inside,
            "{which} notice's delimiter ({opening} backticks) does not outrun the \
             longest run inside the name ({longest_inside}), so the name closes \
             the span early: {name_line:?}"
        );
    }
}

/// The delimiter widens only as far as it has to, and an ordinary path still
/// renders in a plain single-backtick span — the common case must not get uglier
/// to defend the pathological one.
#[test]
fn an_ordinary_path_still_gets_a_plain_single_backtick_span() {
    assert_eq!(
        notice_path_span(Path::new("/home/reader/notes.md")),
        "`/home/reader/notes.md`"
    );
}

/// A Windows path's backslashes and a name's quotes are shown as they are; only a
/// control character is escaped. Escaping the whole name once printed
/// `C:\\Users\\…` on the refusal page.
#[test]
fn a_path_keeps_its_backslashes_and_quotes_and_escapes_only_controls() {
    assert_eq!(
        notice_path_span(Path::new(r"C:\Users\reader\it's.md")),
        r"`C:\Users\reader\it's.md`"
    );
    assert_eq!(
        notice_path_span(Path::new("/tmp/a\nb.md")),
        r"`/tmp/a\nb.md`"
    );
}

/// Every assertion below is about the classification, which is the blocking
/// half — so it is exercised directly rather than through the pool. That is the
/// point of the split: the decisions are testable with no main loop and no
/// display, and only the dispatch needs a live GLib context.
fn read(path: &Path) -> DocRead {
    read_document_blocking(path)
}

/// Drive a document-I/O future to completion on a **private** main context.
///
/// `MainContext::new()` rather than `default()`: libtest gives each test its own
/// thread, and the default context is owned by whichever thread acquired it —
/// asking for it here aborts (glib's `thread_guard`). A fresh context is owned by
/// this thread, drives the pool completion exactly as the application's does, and
/// needs no display, so the async path is exercised inside the headless gate
/// rather than only in the GTK suite.
fn drive<F: std::future::Future>(fut: F) -> F::Output {
    gtk::glib::MainContext::new().block_on(fut)
}

/// Missing, unreadable, short and long snapshots: the first two say nothing, a short one
/// comes back whole, and a long one is cut at the header's bound.
#[test]
fn a_snapshot_head_is_what_there_is_up_to_the_bound() {
    let dir = tempfile::tempdir().unwrap();
    let read = |name: &str| drive(read_snapshot_head(dir.path().join(name)));
    assert_eq!(read("missing.swap"), None);
    std::fs::create_dir(dir.path().join("folder.swap")).unwrap();
    assert_eq!(read("folder.swap"), None, "unreadable as a file");
    std::fs::write(dir.path().join("short.swap"), b"short").unwrap();
    assert_eq!(read("short.swap").as_deref(), Some(&b"short"[..]));
    let bound = crate::swapfile::HEADER_PEEK_BYTES;
    std::fs::write(dir.path().join("long.swap"), vec![b'x'; bound + 1]).unwrap();
    assert_eq!(read("long.swap").map(|head| head.len()), Some(bound));
}

/// A Discard can land while the snapshot writer is reading the head, and has to remove
/// the file. Only Windows can refuse that: a handle opened without delete sharing
/// makes the removal fail with error 32 (GEP-62).
#[test]
fn a_snapshot_can_be_removed_while_its_head_is_being_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("held.swap");
    std::fs::write(&path, b"header").unwrap();
    let (is_open, resume) = pool::hold_snapshot_head(&path);
    let remover = std::thread::spawn({
        let path = path.clone();
        move || {
            is_open
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("the read never held the file open");
            let removed = std::fs::remove_file(path);
            let _ = resume.send(());
            removed
        }
    });
    let head = drive(read_snapshot_head(path.clone()));
    remover
        .join()
        .expect("the remover")
        .expect("removed while the head was being read");
    assert_eq!(head.as_deref(), Some(&b"header"[..]));
    assert!(!path.exists());
}

/// A document stranded by a crash mid-rename comes back through the module's own
/// door, rather than presenting as the blank new document TDD 1.3 describes.
///
/// Asserted here, at the door, and not only against `recover_rename_orphan`: the
/// recovery is worth nothing if the reader concludes `Missing` before reaching it,
/// and the ordering between the two is exactly what a later edit could invert
/// without any unit test of the recovery itself noticing.
#[test]
fn a_document_stranded_mid_rename_is_recovered_by_the_reader() {
    let dir = tempfile::tempdir().unwrap();
    let doc = dir.path().join("notes.md");
    std::fs::write(dir.path().join("notes.md.rename-4242-0"), "# survived\n").unwrap();

    match read(&doc) {
        DocRead::Loaded(content) => assert_eq!(content, "# survived\n"),
        other => panic!(
            "expected the stranded document, got {:?}",
            DebugRead(&other)
        ),
    }
}

/// An absence with no orphan beside it is still an intended new document — the
/// recovery must not have turned every missing file into an error or a scan that
/// changes the answer.
#[test]
fn an_absence_with_no_orphan_is_still_a_new_document() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        read(&dir.path().join("never-existed.md")),
        DocRead::Missing
    ));
}

/// `DocRead` carries an `io::Error` and so cannot derive `Debug`; this names the
/// variant for a panic message without widening the type's own surface.
struct DebugRead<'a>(&'a DocRead);
impl std::fmt::Debug for DebugRead<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            DocRead::Refused(_) => "Refused",
            DocRead::Loaded(_) => "Loaded",
            DocRead::Missing => "Missing",
            DocRead::Failed(_) => "Failed",
        })
    }
}

/// The read really does go to the pool and really does come back — proved with no
/// display, no window and no GTK at all.
///
/// This is the seam's own round trip: `off_main` → `gio::spawn_blocking` →
/// completion on the main context. Everything above it in the crate is ordinary
/// synchronous code awaiting this one hop, so if this holds, the rest is
/// composition.
#[test]
fn a_document_round_trips_through_the_pool_without_a_display() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("round-trip.md");

    drive(write_document(
        path.clone(),
        "written off the main thread\n".into(),
    ))
    .expect("the write completes");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "written off the main thread\n"
    );

    let doc = drive(read_document(Some(&path)));
    assert_eq!(doc.source, "written off the main thread\n");
    assert_eq!(doc.backing.as_deref(), Some(path.as_path()));
    assert!(doc.title.starts_with("round-trip.md"));

    assert_eq!(
        drive(read_document_text(path.clone())).unwrap(),
        "written off the main thread\n"
    );
    assert_eq!(
        drive(read_document_bytes(path)).unwrap(),
        b"written off the main thread\n"
    );
}

/// **A leading UTF-8 BOM never survives a read — through EVERY reader.**
///
/// The symptom that produced this test is a single wrong line: a file whose
/// bytes begin `EF BB BF # Heading` renders the `#` literally and reports "No
/// headings", because the BOM is carried into the first token and the construct
/// is therefore not at the start of the line. Only the *first* construct is
/// affected, which is why it reads as a bad fixture rather than a defect.
///
/// **The three-reader sweep is the load-bearing half, not thoroughness.** The
/// display reader is the one the symptom points at, and fixing only it is worse
/// than fixing none: `read_document_text` backs the save guard's on-disk
/// comparison and `read_document_bytes` backs crash recovery's twin digest, both
/// against an in-memory baseline that came from the *display* reader. Strip on
/// one side of either comparison and every save of a BOM-carrying document
/// raises a spurious "File changed on disk" prompt, and every recovery of one
/// reports a spurious stale baseline. Mutation: reverting any single one of the
/// three `without_bom` calls fails exactly one assertion below.
#[test]
fn a_leading_utf8_bom_is_stripped_by_every_reader() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bom.md");
    let body = "# BomHeading\n\nbody\n";
    std::fs::write(&path, format!("{UTF8_BOM}{body}")).unwrap();
    assert_eq!(
        &std::fs::read(&path).unwrap()[..3],
        UTF8_BOM_BYTES,
        "precondition: the fixture really does start EF BB BF"
    );

    assert_eq!(
        drive(read_document(Some(&path))).source,
        body,
        "the displayed document must start at the heading, or the renderer sees \
         a first line that does not begin with '#'"
    );
    assert_eq!(
        drive(read_document_text(path.clone())).unwrap(),
        body,
        "the save guard compares this against a baseline that has no BOM — a \
         mismatch here is a spurious overwrite prompt on every save"
    );
    assert_eq!(
        drive(read_document_bytes(path)).unwrap(),
        body.as_bytes(),
        "crash recovery digests this against a baseline that has no BOM — a \
         mismatch here reports the on-disk twin as changed when it is not"
    );
}

/// **A lone carriage return is repaired by every reader.**
///
/// The same three-reader obligation as the BOM above, for the same reason and
/// with the same consequences if only one is fixed: `read_document_text` backs
/// the save guard's on-disk comparison and `read_document_bytes` backs crash
/// recovery's twin digest, both against a baseline that came from the display
/// reader. Repair one side of either comparison and not the other and every save
/// of a lone-CR document raises a spurious "File changed on disk" prompt.
///
/// Mutation-tested, all three: reverting the `read_document_text` call fails the
/// save-guard assertion alone, reverting the `read_document_bytes` one fails the
/// digest assertion alone, and reverting the display reader's fails the first
/// assertion here *and* the parse test below — which is the right asymmetry, since
/// the display reader is the one both the editor and the preview are built from.
#[test]
fn a_lone_carriage_return_is_repaired_by_every_reader() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cr.md");
    let on_disk = "# Title\rSome prose here.\r\r- item one\r- item two\r";
    let repaired_body = "# Title\nSome prose here.\n\n- item one\n- item two\n";
    std::fs::write(&path, on_disk).unwrap();
    assert!(
        std::fs::read(&path).unwrap().contains(&b'\r'),
        "precondition: the fixture really is written with lone CRs"
    );

    assert_eq!(
        drive(read_document(Some(&path))).source,
        repaired_body,
        "this string is what BOTH the editor buffer and the preview are built \
         from — unrepaired, pulldown-cmark reads the whole document as one heading"
    );
    assert_eq!(
        drive(read_document_text(path.clone())).unwrap(),
        repaired_body,
        "the save guard compares this against a repaired baseline — a mismatch \
         here is a spurious overwrite prompt on every save"
    );
    assert_eq!(
        drive(read_document_bytes(path)).unwrap(),
        repaired_body.as_bytes(),
        "crash recovery digests this against a repaired baseline — a mismatch \
         here reports the on-disk twin as changed when it is not"
    );
}

/// **The repaired source is what makes the preview agree with the editor.**
///
/// The screenshot comparison that found the first, incomplete version of this fix
/// reduced to exactly this: repairing the editor buffer alone left the preview
/// rendering the whole file as one heading, because the preview is built from the
/// source string and never reads the buffer. Asserting the parse here — on the
/// string `read_document` actually hands out — is the display-free form of that
/// check, and it fails against a repair sited anywhere downstream of this reader.
#[test]
fn the_source_a_lone_cr_file_yields_parses_like_its_lf_twin() {
    let dir = tempfile::tempdir().unwrap();
    let cr_path = dir.path().join("cr.md");
    let lf_path = dir.path().join("lf.md");
    std::fs::write(
        &cr_path,
        "# Title\rSome prose here.\r\r- item one\r- item two\r",
    )
    .unwrap();
    std::fs::write(
        &lf_path,
        "# Title\nSome prose here.\n\n- item one\n- item two\n",
    )
    .unwrap();

    let events = |src: &str| {
        format!(
            "{:?}",
            pulldown_cmark::Parser::new_ext(src, crate::renderer::md_options()).collect::<Vec<_>>()
        )
    };
    let from_cr = drive(read_document(Some(&cr_path))).source;
    let from_lf = drive(read_document(Some(&lf_path))).source;

    assert_eq!(
        events(&from_cr),
        events(&from_lf),
        "a lone-CR document must produce the same event stream as its LF twin"
    );
    // Belt and braces: prove the shared stream is the RIGHT one, so this cannot
    // pass by both sides being equally broken.
    assert!(
        events(&from_lf).contains("Tag::Item") || events(&from_lf).contains("Item"),
        "precondition: the LF twin really does parse as a list"
    );
}

/// The strip is a prefix test, not a filter: `U+FEFF` anywhere but the first
/// character is ordinary document content and stays.
#[test]
fn a_bom_shaped_character_inside_the_document_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("interior.md");
    let body = format!("# Heading\n\nzero{UTF8_BOM}width\n");
    std::fs::write(&path, &body).unwrap();

    assert_eq!(drive(read_document(Some(&path))).source, body);
}

/// A pathless read is the blank-document case and must not touch the filesystem
/// or the pool at all — it is the WELCOME text, immediately.
#[test]
fn a_pathless_read_yields_the_welcome_document() {
    let doc = drive(read_document(None));
    assert_eq!(doc.source, crate::app::WELCOME);
    assert!(
        doc.backing.is_none(),
        "a blank document has nothing to save over"
    );
}

/// A panic on the pool thread is re-raised on the caller's side rather than
/// swallowed. POLICY § Logging forbids `panic = "abort"` so the crash-report hook
/// can run on the unwind; a seam that turned a panic into an `Err` would silently
/// downgrade a programmer error into a failed save and lose the report.
#[test]
fn a_panic_on_the_pool_thread_is_re_raised_not_swallowed() {
    let caught = std::panic::catch_unwind(|| {
        drive(off_main(|| -> i32 { panic!("the blocking half panicked") }))
    });
    assert!(
        caught.is_err(),
        "the panic must reach the caller, where the crash-report hook lives"
    );
}

/// QA round 3, D-4: a FIFO must be REFUSED, not read.
///
/// This is the case a size cap alone cannot catch — a FIFO's `len()` is 0, so
/// every "is it too big?" test admits it, and `read_to_string` then blocks
/// forever waiting for a writer that never comes. The test would HANG rather
/// than fail without the type check, which is exactly what the guard prevents.
#[cfg(unix)]
#[test]
fn a_fifo_is_refused_rather_than_read_forever() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pipe.md");
    let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: `c_path` is a valid NUL-terminated string outliving the call.
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "mkfifo failed: {}", std::io::Error::last_os_error());

    assert!(
        matches!(read(&path), DocRead::Refused(_)),
        "a FIFO must be refused before it is read"
    );
    let doc = describe(&path, "t".into(), read(&path));
    assert!(doc.source.contains("Refused to open file"));
    assert!(
        doc.backing.is_none(),
        "a refused path must not be savable-back-over (C3) — a later save \
         would replace the user's pipe with the refusal notice"
    );
}

/// **A file carrying a NUL is refused, with the reason, by every reader (TDD 1.4a,
/// 5.5; manual 4.2-c).**
///
/// The defect: a NUL is valid UTF-8, so the read admitted it, and the editor's
/// `set_text` then dropped the WHOLE document on GTK's `g_utf8_validate` assertion —
/// an empty buffer against a full baseline, a tab born dirty, and a Save with
/// nothing typed writing 0 bytes over the file. The display reader must refuse it
/// with no backing path, as invalid UTF-8 already was; the two comparison readers
/// must refuse it too, or a file that gains a NUL while open is re-read into the
/// same empty buffer by Reload or the watcher. Mutation: dropping any one of the
/// three `content::screen` calls fails exactly one block below.
#[test]
fn a_file_containing_a_nul_is_refused_by_every_reader() {
    let dir = tempfile::tempdir().unwrap();
    // Not `nul.md`: on Windows that name is the NUL device, so the fixture write went
    // nowhere and this test asserted the device refusal's ground instead of its own.
    let path = dir.path().join("nulbyte.md");
    let bytes = b"# Title\n\nbefore\x00after\n\nlast line\n";
    std::fs::write(&path, bytes).unwrap();

    match read(&path) {
        DocRead::Refused(refusal) => assert_eq!(
            refusal,
            Refusal::Content(content::ContentRefusal::ContainsNul { offset: 15 })
        ),
        other => panic!("expected Refused, got {:?}", DebugRead(&other)),
    }
    let doc = describe(&path, "t".into(), read(&path));
    assert!(
        doc.source.contains("Refused to open file"),
        "{}",
        doc.source
    );
    assert!(
        doc.source.contains("NUL"),
        "the notice names why: {}",
        doc.source
    );
    assert!(
        !doc.source.contains('\0'),
        "the notice itself is text the editor can take"
    );
    assert!(
        doc.backing.is_none(),
        "a refused document has no path a save could write over"
    );

    let text = drive(read_document_text(path.clone())).expect_err("re-read refuses");
    assert_eq!(text.kind(), std::io::ErrorKind::InvalidData);
    assert!(text.to_string().contains("NUL"), "{text}");
    let raw = drive(read_document_bytes(path.clone())).expect_err("bytes refuse");
    assert_eq!(raw.kind(), std::io::ErrorKind::InvalidData);

    assert_eq!(std::fs::read(&path).unwrap(), bytes, "reading never writes");
}

/// **`nul.md` is refused on Windows before anything opens it, by every reader and
/// by the writer (TDD 1.4a).** The defect: it opened as the NUL device — "loaded …
/// (0 bytes)", an empty document with a backing path — because nothing on disk says
/// a name is a device, and asking the disk means opening it. The fixture cannot be
/// created there (that is the point), so what is asserted is the refusal itself,
/// with the device reason, and that the writer leaves nothing behind. Mutation:
/// with `screen_name` disabled, `nul.md` reads as `Loaded` (empty), and the write
/// fails only as "Incorrect function.", which names no reason.
///
/// **The filesystem decides what is expected, not a name rule.** Each
/// name is first written unscreened ([`content::host_makes_a_file_of`]): where that
/// made a file — Linux, macOS, and reportedly Windows 11 for a device name with an
/// extension — the app must open it like any other file; where the write vanished
/// into the device — Windows 10 — it must refuse. A rule that refused `nul.md` on a
/// Windows that makes it a file fails here, and so does one that admitted it on a
/// Windows that does not.
#[test]
fn a_windows_device_name_is_refused_before_it_is_opened() {
    // Variants a careless rule would miss: case, a trailing dot, and a COM port
    // that does not exist here (pre-fix, that one read as Missing — a NEW document
    // whose first save would address the port). No CON or CONIN$: unscreened, a
    // read of those would open the test process's own console.
    let mut devices = 0;
    for name in ["nul.md", "NUL.MD.", "com9.md"] {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(name);
        if content::host_makes_a_file_of(&p, "# ordinary\n") {
            let doc = describe(&p, title_for(&p), read(&p));
            assert_eq!(doc.source, "# ordinary\n", "{name} is a file on this host");
            assert!(doc.backing.is_some(), "{name} opens with a backing path");
            continue;
        }
        devices += 1;
        match read(&p) {
            DocRead::Refused(Refusal::DeviceName { .. }) => {}
            other => panic!(
                "{name}: expected a device-name refusal, got {:?}",
                DebugRead(&other)
            ),
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nul.md");
    if content::host_makes_a_file_of(&path, "# ordinary\n") {
        assert_eq!(
            devices, 0,
            "nul.md is a file here, so none of its variants is a device"
        );
        return;
    }
    let doc = describe(&path, "t".into(), read(&path));
    assert!(
        doc.source.contains("Refused to open file"),
        "{}",
        doc.source
    );
    assert!(
        doc.source.contains("NUL is a Windows device name"),
        "the notice names why: {}",
        doc.source
    );
    assert!(
        doc.backing.is_none(),
        "a refused path has no backing a save could write to"
    );

    let text = drive(read_document_text(path.clone())).expect_err("re-read refuses");
    assert!(text.to_string().contains("Windows device name"), "{text}");
    let raw = drive(read_document_bytes(path.clone())).expect_err("bytes refuse");
    assert!(raw.to_string().contains("Windows device name"), "{raw}");

    // Save As to the device: refused with the same reason, and no temp file staged
    // beside it.
    let write = drive(write_document(path.clone(), "# mine\n".into()))
        .expect_err("a write to a device name is refused");
    assert!(write.to_string().contains("Windows device name"), "{write}");
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "the refused write left nothing in the folder"
    );
}

/// Invalid UTF-8 keeps its own, older answer — a "could not open" notice with no
/// backing path — so the NUL screen added nothing to it and took nothing from it.
#[test]
fn invalid_utf8_still_fails_to_open_without_a_backing_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("latin1.md");
    std::fs::write(&path, b"caf\xe9\n").unwrap();
    assert!(matches!(read(&path), DocRead::Failed(_)));
    let doc = describe(&path, "t".into(), read(&path));
    assert!(doc.source.contains("Could not open file"), "{}", doc.source);
    assert!(doc.backing.is_none());
}

/// The guard must not reclassify anything the read already handled: a missing
/// file is still a NEW document (TDD 1.3), not a refusal.
#[test]
fn a_missing_file_is_still_a_new_document_not_a_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("does-not-exist.md");
    assert!(matches!(read(&path), DocRead::Missing));
    let doc = describe(&path, "t".into(), read(&path));
    assert_eq!(
        doc.source, "",
        "a missing file opens as an empty new document"
    );
    assert_eq!(
        doc.backing.as_deref(),
        Some(path.as_path()),
        "a new document keeps its backing path so it can be saved"
    );
}

/// And an ordinary document is untouched by the admission check.
#[test]
fn an_ordinary_document_loads_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.md");
    std::fs::write(&path, "# hello\n").unwrap();
    let doc = describe(&path, title_for(&path), read(&path));
    assert_eq!(doc.source, "# hello\n");
    assert_eq!(doc.backing.as_deref(), Some(path.as_path()));
    assert!(doc.title.starts_with("doc.md"));
}

/// The re-read path (Save's guard, Reload, the monitor) carries the admission
/// check too — it was previously a bare `read_to_string` that trusted a check
/// made once, at open time. Mutation: dropping the `is_regular_file_within_limit`
/// call from `read_document_text_blocking` makes this hang instead of failing,
/// which is the failure mode being prevented.
#[cfg(unix)]
#[test]
fn re_reading_an_open_document_re_applies_the_admission_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("swapped.md");
    let c_path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: `c_path` is a valid NUL-terminated string outliving the call.
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);

    let err = read_document_text_blocking(&path).expect_err("a FIFO must not be re-read");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

/// …and a genuinely absent file still reports `NotFound` through it, because the
/// save guard branches on exactly that to decide "nothing on disk to conflict
/// with, safe to write" (QA round-2 N6). An admission check that swallowed the
/// kind would turn a safe save into an overwrite prompt.
#[test]
fn re_reading_a_missing_document_still_reports_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let err = read_document_text_blocking(&dir.path().join("gone.md"))
        .expect_err("a missing file is an error on the re-read path");
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}

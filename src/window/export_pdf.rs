//! Driving `GtkPrintOperation`'s **export** route to produce a PDF (TDD 25.16–25.24).
//!
//! # Why the destination is never handed to GTK
//!
//! `set_export_filename` pointed at the reader's chosen path destroys that file **as
//! its first act**: GTK opens — and therefore truncates — the destination before the
//! first page is drawn, measured as zero `draw-page` calls when the open fails. Two
//! properties make that worse than an ordinary half-write. The wreckage is a *valid*
//! PDF — it extracts cleanly, so nothing looks broken and the reader simply gets a
//! plausible shorter document where the old one was. And it is reached by pressing
//! **Cancel**, which is ordinary use, not a failure. So the operation writes to a temp
//! staged by [`crate::atomic_io::stage_publish`] and promotes it only on success
//! (TDD 25.21).
//!
//! # The promote gate
//!
//! Promote **iff** `Ok(PrintOperationResult::Apply)` **and** `pages_drawn ==
//! pages_expected`. **Never** consult `is_finished()` or `status()`: they are inverted,
//! wrong in both directions — on a run that *succeeded* they read `GENERATING_DATA` /
//! false, permanently, and on every run that failed or was cancelled they read
//! `FinishedAborted` / true. A gate on `status() == Finished` reports failure on
//! success; a gate on `is_finished()` waits forever on success (TDD 25.20).
//!
//! # Threading
//!
//! `run(Export)` blocks the **caller** on the main thread; it does not freeze the loop,
//! and it must **never** be dispatched onto `docio/pool.rs`'s workers — GTK is
//! single-threaded. And no always-ready source may be installed for the duration of an
//! export: the fatal property is *always-ready*, not high-frequency — a 1 ms timeout is
//! harmless, while an idle returning `Continue` unconditionally hung the export on
//! macOS and livelocked it on Windows.

use crate::export::pdf::{finish, Outcome};
use crate::export::{self};
use crate::winstate::TabState;
use gtk::prelude::*;
use gtk::{ApplicationWindow, PrintOperation, PrintOperationAction};
use std::path::PathBuf;
use std::rc::Rc;

/// Page margin in points, leaving room for the margin notes annotations need
/// (TDD 25.13 constrains the page setup: a margin note needs margin to sit in).
const MARGIN_PT: f64 = 54.0;

pub(super) fn export_pdf(window: &ApplicationWindow, st: Rc<TabState>, path: PathBuf) {
    // Paper has no dark mode (TDD 25.9). The PDF resolves through the same engine as
    // every other surface, but against the **System** theme rather than the active
    // reading theme, and against a paper base rather than the desktop probe — a dark
    // reading theme prints as a washed-out ghost of itself on a white sheet. Both
    // halves are resolution requests: `themes()` and `for_paper` own the values, and
    // there is no colour named here.
    let theme = std::rc::Rc::new(crate::theme::themes().resolve(crate::theme::SYSTEM_ID));
    let palette = crate::palette::Palette::for_paper(&theme);
    let Some(doc) = export::doc::build_bounded(
        &st.editor_text(),
        &export::RenderOptions {
            doc_dir: st.doc_dir(),
            allow_unsafe_images: st.allow_unsafe_images.get(),
        },
    ) else {
        let refusal = export::too_deep_to_export();
        log::error!("export to {} refused: {refusal}", path.display());
        super::export::report(&st.chrome(), Some(window), &path, Err(refusal));
        return;
    };

    // Staged BEFORE the operation exists, so there is no window in which GTK holds
    // the reader's destination. The temp is created private (0600) first and cairo's
    // truncating open preserves that mode, keeping the write private from its first
    // byte (see `atomic_io::AtomicPublish`).
    let publish = match crate::atomic_io::stage_publish(&path) {
        Ok(p) => p,
        Err(e) => {
            log::error!(
                "export: could not stage a temp beside {}: {e}",
                path.display()
            );
            super::export::report(&st.chrome(), Some(window), &path, Err(e));
            return;
        }
    };
    let temp = publish.temp_path().to_path_buf();

    let op = PrintOperation::new();
    op.set_export_filename(&temp);
    op.set_unit(gtk::Unit::Points);
    op.set_show_progress(false);

    // ONE value carrying the laid-out document AND its pages, produced by the one
    // constructor that performs both stages — so the pagination cannot be computed
    // against a different height than the layout was, and the draw handler cannot be
    // handed a margin the layout did not use (F-PAGINATE-001).
    let paged: Rc<std::cell::RefCell<Option<export::pdf::Paged>>> =
        Rc::new(std::cell::RefCell::new(None));
    // The application's OWN count of what it drew. GTK's own reporting cannot be
    // trusted for this (see the module doc), so success is concluded from here — and
    // the tally only moves on presentation of a `PageDrawn`, which only `draw_page`
    // can make. See its doc comment for what the hand-incremented version promoted.
    let drawn = Rc::new(export::pdf::PageTally::default());
    // Registers the operation as this window's running export (Cancel, the disabled
    // Export command, a deferred close) and arms the progress display (TDD 25.23).
    let progress = Rc::new(super::ExportProgress::arm(&st.chrome(), st.id, &op));
    super::export::update_export_action_state(window);

    op.connect_begin_print({
        let paged = Rc::clone(&paged);
        let theme = Rc::clone(&theme);
        let doc = doc.clone();
        move |op, ctx| {
            let width = ctx.width() - MARGIN_PT * 2.0;
            let height = ctx.height() - MARGIN_PT * 2.0;
            let pango_ctx = ctx.create_pango_context();
            // Both stages, and the at-least-one-page policy, in one call — see
            // `Paged::prepare`, which is where that policy lives now (this file is
            // outside the coverage gate's scope and could not be tested here).
            let p = export::pdf::Paged::prepare(
                &doc,
                &pango_ctx,
                width,
                height,
                Rc::clone(&theme),
                MARGIN_PT,
            );
            op.set_n_pages(p.page_count() as i32);
            *paged.borrow_mut() = Some(p);
        }
    });

    op.connect_draw_page({
        let paged = Rc::clone(&paged);
        let drawn = Rc::clone(&drawn);
        let progress = Rc::clone(&progress);
        move |_op, ctx, page| {
            let cr = ctx.cairo_context();
            let paged = paged.borrow();
            let Some(p) = paged.as_ref() else { return };
            // Tallied from what `draw` RETURNS, so neither this early return nor the
            // out-of-range one inside it can count a page that was not drawn.
            if let Some(proof) = p.draw(&cr, page as usize, &palette) {
                drawn.record(proof);
            }
            progress.page_drawn(drawn.count(), p.page_count());
        }
    });

    // Synchronous on the main thread, but not frozen: GTK draws one page per idle inside
    // a nested main loop, so the progress display repaints between pages and Cancel can
    // be pressed. Never iterate the main context from `draw-page` itself.
    let result = op.run(PrintOperationAction::Export, Some(window));
    progress.finish();
    super::export::update_export_action_state(window);

    let expected = op.n_pages().max(0) as usize;
    let holds_all_text = paged
        .borrow()
        .as_ref()
        .is_none_or(export::pdf::Paged::holds_all_text);
    let outcome = finish(result, drawn.count(), expected, holds_all_text);
    let chrome = st.chrome();
    match outcome {
        Outcome::Promote => match publish.publish_external() {
            Ok(()) => {
                log::info!("exported {} ({expected} pages)", path.display());
                super::export::report(&chrome, Some(window), &path, Ok(()));
            }
            Err(e) => {
                log::error!("export: promoting {} failed: {e}", path.display());
                super::export::report(&chrome, Some(window), &path, Err(e));
            }
        },
        Outcome::Discard { report_error } => {
            // The temp goes with the guard; the destination is byte-identical to what
            // it was, because GTK never had it (TDD 25.21).
            publish.abandon();
            if report_error {
                let why = if holds_all_text {
                    "the export did not complete"
                } else {
                    "a line of the document is too long to fit on a page"
                };
                log::warn!("export to {} abandoned: {why}", path.display());
                super::export::report(
                    &chrome,
                    Some(window),
                    &path,
                    Err(std::io::Error::other(why)),
                );
            } else {
                log::info!("export to {} cancelled", path.display());
            }
        }
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod export_destination_tests {
    use crate::export::pdf::{finish, Outcome};
    use gtk::prelude::*;
    use gtk::{PrintOperation, PrintOperationAction};
    use std::cell::Cell;
    use std::rc::Rc;

    /// **TDD 25.21** — a cancelled export leaves the destination byte-identical.
    ///
    /// This drives a **real** `GtkPrintOperation` through a **real** render and calls
    /// `cancel()` part-way, over a **real** previous PDF. None of that is incidental:
    /// the partial such a run leaves behind is itself a structurally valid, cleanly
    /// extracting PDF, so an assertion against "is the file a valid PDF" cannot tell
    /// the two apart — only the previous file's **bytes** can.
    ///
    /// It records structurally why it is green, so a mutation sweep cannot delete it as
    /// vacuous: the previous file survives *because* the operation was pointed at a
    /// staged temp instead of at the destination. Point it at the destination and this
    /// test fails, which is the positive control below.
    #[gtktest::test]
    fn a_cancelled_export_leaves_the_previous_pdf_byte_identical() {
        let _teardown = crate::window::testkit::Teardown::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let dest = dir.path().join("keepme.pdf");

        // A REAL previous PDF, produced the same way an export produces one — not a
        // stub, because the failure mode is a plausible shorter document replacing a
        // longer one, and a stub could not exhibit it.
        write_pdf(&dest, 8, None);
        let original = std::fs::read(&dest).expect("read the seeded PDF");
        assert!(original.len() > 1000, "the seed must be a real PDF");

        // The export: staged beside the destination, cancelled at page 3 of 8.
        let publish = crate::atomic_io::stage_publish(&dest).expect("stage");
        let temp = publish.temp_path().to_path_buf();
        let drawn = write_pdf(&temp, 8, Some(3));
        publish.abandon();

        let after = std::fs::read(&dest).expect("read the destination");
        assert_eq!(
            after, original,
            "the previous PDF was altered by a cancelled export"
        );
        assert!(drawn < 8, "the cancel must have stopped the render short");
        assert!(!temp.exists(), "the staged temp must be cleaned up");
        // No debris beside the destination either.
        let siblings: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect();
        assert_eq!(siblings, vec!["keepme.pdf".to_string()], "{siblings:?}");
    }

    /// The **positive control** for the test above, and the reason it is not vacuous.
    ///
    /// Pointing the same cancelled operation straight at the destination — the route
    /// this feature deliberately does not take — destroys it. If this ever stops
    /// destroying the file, the test above has stopped proving anything and both need
    /// re-deriving.
    #[gtktest::test]
    fn pointing_a_cancelled_export_at_the_destination_does_destroy_it() {
        let _teardown = crate::window::testkit::Teardown::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let dest = dir.path().join("victim.pdf");
        write_pdf(&dest, 8, None);
        let original = std::fs::read(&dest).expect("read");

        // The rejected route: `set_export_filename` on the user's own path.
        write_pdf(&dest, 8, Some(3));

        let after = std::fs::read(&dest).expect("read");
        assert_ne!(
            after, original,
            "the unstaged route must destroy the destination — if it no longer does, \
             the staging test above is no longer evidence of anything"
        );
        // And the wreckage is a VALID PDF, which is what makes it dangerous: nothing
        // downstream can tell it from a complete one.
        assert!(
            after.starts_with(b"%PDF-"),
            "the partial is a structurally valid PDF, which is the whole problem"
        );
    }

    /// **QA F-VIEW-002** — a run whose draw handler draws nothing must NOT promote.
    ///
    /// The scenario the tally could not see: `begin-print` never populates the layout,
    /// so every `draw-page` takes an early return having drawn nothing at all. The
    /// counter was incremented at the TOP of that handler, before the returns, so the
    /// run reported `drawn == expected` and the gate promoted a blank PDF over the
    /// reader's existing file — the exact outcome the staging apparatus exists to
    /// prevent, reached THROUGH the gate rather than around it.
    ///
    /// This drives a real `PrintOperation` whose handler mimics that shape, and asserts
    /// the gate discards and reports. It is the regression guard for the type change:
    /// the tally now moves only on a `PageDrawn`, which only `draw_page` can produce.
    #[gtktest::test]
    fn a_run_that_draws_nothing_is_discarded_rather_than_promoted() {
        let _teardown = crate::window::testkit::Teardown::new();
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nothing.pdf");
        let op = PrintOperation::new();
        op.set_export_filename(&path);
        op.set_unit(gtk::Unit::Points);
        op.set_n_pages(3);
        // The production tally, so this tests the mechanism and not a stand-in.
        let drawn = Rc::new(crate::export::pdf::PageTally::default());
        op.connect_draw_page({
            let drawn = Rc::clone(&drawn);
            move |_op, _ctx, _page| {
                // Nothing is drawn, so there is no `PageDrawn` to record. Under the old
                // hand-incremented counter this handler still reported three pages.
                let _ = &drawn;
            }
        });
        let result = op.run(PrintOperationAction::Export, None::<&gtk::Window>);
        let expected = op.n_pages().max(0) as usize;
        assert_eq!(
            drawn.count(),
            0,
            "nothing was drawn, so nothing may be tallied"
        );
        assert_eq!(
            finish(result, drawn.count(), expected, true),
            Outcome::Discard { report_error: true },
            "a run that drew no pages must never promote over the reader's file"
        );
    }

    /// **TDD 25.16 / 25.17** — a table row taller than a page loses nothing.
    ///
    /// The row used to be one indivisible fragment, so the paginator gave it a page of
    /// its own and the draw pass ran it off the bottom of that page: a 900-word cell kept
    /// `word0..word396` and the rest of the cell was silently gone. Asserted from the
    /// artefact's TEXT LAYER, through a real `GtkPrintOperation` driven by
    /// `Paged::prepare` exactly as `export_pdf` drives it — a layout-level assertion
    /// cannot see ink that lands below the media box.
    #[gtktest::test]
    fn a_table_row_taller_than_a_page_exports_every_word_of_its_cell() {
        let _teardown = crate::window::testkit::Teardown::new();
        const WORDS: usize = 900;
        let Some(pdftotext) = pdftotext() else {
            println!("SKIPPED [TDD 25.16]: no `pdftotext` on this host to read the text layer");
            return;
        };
        let words: Vec<String> = (0..WORDS).map(|i| format!("word{i}")).collect();
        let md = format!("| A | B |\n|---|---|\n| short | {} |\n", words.join(" "));
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("tall-row.pdf");
        let pages = export_markdown(&md, &path);
        assert!(
            pages > 1,
            "the fixture must be taller than one page, got {pages}"
        );

        let out = std::process::Command::new(pdftotext)
            .args(["-enc", "UTF-8", "-raw"])
            .arg(&path)
            .arg("-")
            .output()
            .expect("run pdftotext");
        let text = String::from_utf8_lossy(&out.stdout);
        let found: std::collections::HashSet<&str> = text.split_whitespace().collect();
        let missing: Vec<&String> = words
            .iter()
            .filter(|w| !found.contains(w.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "{} of {WORDS} words of the cell never reached the PDF (first missing: {:?})",
            missing.len(),
            missing.first()
        );
        // Each word once: a slice drawn on two pages would satisfy "present" while
        // doubling the reader's copy-paste.
        let count = text
            .split_whitespace()
            .filter(|w| w.starts_with("word"))
            .count();
        assert_eq!(count, WORDS, "a word of the cell was drawn more than once");
    }

    /// **TDD 25.18** — a table cell's text reaches cairo WITH its UTF-8, as body text does.
    ///
    /// A cell line drawn from a `pango::LayoutLine` whose layout has been finalized hands
    /// cairo glyphs and no text: Pango NULLs `line->layout` when the layout dies, and
    /// `pango_renderer_draw_layout_line` then has nothing to pass on. The page looks
    /// right. On macOS every cell character extracted as U+FFFD, because Quartz cannot
    /// map a glyph back to a character. On Linux cairo's FreeType backend reverse-maps
    /// each glyph through the font's cmap, so plain letters still extract — which is why
    /// the defect was invisible here — but a LIGATURE glyph has no single character to
    /// map to, and comes back as its presentation form: `office` extracts as `o` U+FB03
    /// `ce`. Only the cluster text cairo receives with the glyphs restores `ffi`.
    ///
    /// So the fixture's cell carries ligatures, and the assertion is the 25.18 one:
    /// the cell's line extracts byte-exact. Mutation-checked: drawing the cell from lines
    /// whose layout has been dropped turns this red with exactly the U+FB0x forms.
    #[gtktest::test]
    fn a_table_cell_with_ligatures_extracts_byte_exact_like_body_text() {
        let _teardown = crate::window::testkit::Teardown::new();
        const CELL: &str = "office fifty | waffle flow";
        let Some(pdftotext) = pdftotext() else {
            println!("SKIPPED [TDD 25.18]: no `pdftotext` on this host to read the text layer");
            return;
        };
        let theme = crate::theme::Themes::builtin().resolve(crate::theme::SYSTEM_ID);
        if !body_face_ligates(&theme, "office") {
            // Not a skip: the assertion below still holds the cell to byte-exact text,
            // which on a platform that cannot reverse-map glyphs discriminates anyway.
            println!(
                "NOTE [TDD 25.18]: this host's body face forms no `ffi` ligature, so on \
                 Linux the check below cannot tell a cell drawn without its text"
            );
        }
        let md = format!("Body text first.\n\n| A | B |\n|---|---|\n| {CELL} |\n");
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("cells.pdf");
        export_markdown(&md, &path);

        let out = std::process::Command::new(pdftotext)
            .args(["-enc", "UTF-8", "-raw"])
            .arg(&path)
            .arg("-")
            .output()
            .expect("run pdftotext");
        let text = String::from_utf8_lossy(&out.stdout);
        let want = CELL.replace(" | ", " ");
        assert!(
            text_lines(&text).any(|l| l == want),
            "the cell row must extract byte-exact as {want:?}; got:\n{text:?}"
        );
    }

    /// **TDD 25.3d** — a task's box is text in the file, ticked or not: never a picture, and
    /// it reads back as `☑` or `☐` before its own item's words.
    ///
    /// Left to font fallback, `☑` went to the colour emoji face, which cairo writes as an
    /// image and no text, so a copied task list lost its ticks. The picture half needs no
    /// extractor, so it answers on every platform: a page with no picture in its document
    /// holds no image.
    #[gtktest::test]
    fn a_task_box_is_written_as_text_and_never_as_a_picture() {
        let _teardown = crate::window::testkit::Teardown::new();
        let mut md = String::from(
            "- [x] bought milk\n- [ ] post the letter\n  - [x] find a stamp\n    - [ ] ask next door\n\n\
             > - [x] quoted and done\n> - [ ] quoted and open\n\n\
             1. [x] numbered and done\n2. [ ] numbered and open\n\n\
             <details open><summary>More</summary>\n\n- [x] folded and done\n\n</details>\n\n",
        );
        let mut want: Vec<String> = [
            "☑ bought milk",
            "☐ post the letter",
            "☑ find a stamp",
            "☐ ask next door",
            "☑ quoted and done",
            "☐ quoted and open",
            "☑ numbered and done",
            "☐ numbered and open",
            "☑ folded and done",
        ]
        .map(String::from)
        .to_vec();
        // More than a page, so the boxes of every page are asked about.
        for n in 0..120 {
            let done = n % 3 == 0;
            md.push_str(&format!("- [{}] chore {n}\n", if done { 'x' } else { ' ' }));
            want.push(format!("{} chore {n}", if done { '☑' } else { '☐' }));
        }
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("tasks.pdf");
        assert!(export_markdown(&md, &path) > 1, "the list fits one page");

        let bytes = std::fs::read(&path).expect("read the exported PDF");
        let pictures = bytes
            .windows(IMAGE_OBJECT.len())
            .filter(|at| *at == IMAGE_OBJECT)
            .count();
        assert_eq!(pictures, 0, "a task list was written with pictures in it");

        let Some(pdftotext) = pdftotext() else {
            println!("SKIPPED [TDD 25.3d]: no `pdftotext` on this host to read the text layer");
            return;
        };
        let out = std::process::Command::new(pdftotext)
            .args(["-enc", "UTF-8", "-raw"])
            .arg(&path)
            .arg("-")
            .output()
            .expect("run pdftotext");
        let text = String::from_utf8_lossy(&out.stdout);
        let got: Vec<&str> = text_lines(&text)
            .filter(|line| !line.contains("More"))
            .collect();
        assert_eq!(got, want);
    }

    /// How cairo opens the dictionary of a picture it embeds. A stream's dictionary is never
    /// inside a compressed object, so it stands in the file as written.
    const IMAGE_OBJECT: &[u8] = b"/Subtype /Image";

    /// **TDD 25.18 / 25.18a** — Hangul exports in a face that has its glyphs, not as tofu.
    ///
    /// On Windows every Korean syllable was drawn as Pango's hex box, while the preview
    /// drew the same text in Malgun Gothic. Pango's Win32 font map falls back only
    /// through its built-in alias table, and the table for `serif` — which is what an
    /// export lays out in when the theme names no face — names no Korean face a stock
    /// Windows installs. The text layer still extracted the syllables (cairo is handed
    /// the UTF-8 with the glyphs), which is why an extraction check alone could not
    /// see this: the face each run resolved to, and the glyphs it drew, are the oracle.
    ///
    /// The Japanese line first, because that is the dry run's fixture: it is what made
    /// the Korean line's extraction come apart, and it must keep its own face. Then
    /// inline code and a code block, because each one's `monospace` span replaces the
    /// paragraph's family and so needs the fallback separately — the inline span from
    /// `pangospan::code`, the block's from this sink.
    #[gtktest::test]
    fn hangul_exports_in_a_face_that_draws_it_rather_than_as_tofu() {
        let _teardown = crate::window::testkit::Teardown::new();
        const KOREAN: &str = "한국어 텍스트입니다";
        // Both scripts the fixture carries: a host with a Korean face and no Japanese one
        // would fail on the kanji, which is not what this asks.
        if !crate::pangospan::host_has_a_face_for('한')
            || !crate::pangospan::host_has_a_face_for('日')
        {
            println!("SKIPPED [TDD 25.18]: no installed face on this host draws Hangul and kanji");
            return;
        }
        let md = format!(
            "日本語のテキストです\n\n{KOREAN}\n\nProse with `인라인` code.\n\n```\n코드 블록\n```\n"
        );
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("hangul.pdf");
        let paged = export_markdown_paged(&md, &path);
        let runs: Vec<(String, String, usize)> = paged
            .laid()
            .lines
            .iter()
            .flat_map(|line| line.runs_for_test())
            .collect();

        let tofu: Vec<&(String, String, usize)> =
            runs.iter().filter(|(_, _, boxes)| *boxes > 0).collect();
        assert!(
            tofu.is_empty(),
            "runs drawn as unknown-glyph boxes (text, face, boxes): {tofu:?}"
        );
        let (_, hangul_face, _) = runs
            .iter()
            .find(|(text, _, _)| text.contains('한'))
            .expect("the Korean line was laid out");

        // The artefact, not just the layout: the face that drew the syllables is one
        // the PDF embeds. cairo names a subset `ABCDEF+PostScriptName`, which drops the
        // family's spaces (`Malgun Gothic` embeds as `MalgunGothic`) and may hyphenate
        // it, so the comparison keeps letters and digits alone.
        let bytes = std::fs::read(&path).expect("read the exported PDF");
        let squash = |s: &str| -> String {
            s.chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_lowercase())
                .collect()
        };
        let embedded = embedded_font_names(&bytes);
        let face = squash(hangul_face);
        assert!(
            !face.is_empty() && embedded.iter().any(|name| squash(name).contains(&face)),
            "the Hangul run resolved to {hangul_face:?}, which the PDF does not embed: \
             {embedded:?}"
        );

        // And the 25.18 round trip, where this host can read the text layer.
        let Some(pdftotext) = pdftotext() else {
            println!("SKIPPED [TDD 25.18]: no `pdftotext` on this host to read the text layer");
            return;
        };
        let out = std::process::Command::new(pdftotext)
            .args(["-enc", "UTF-8", "-raw"])
            .arg(&path)
            .arg("-")
            .output()
            .expect("run pdftotext");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text_lines(&text).any(|l| l == KOREAN),
            "the Korean line must extract byte-exact as {KOREAN:?}; got:\n{text:?}"
        );
    }

    /// **TDD 25.18 / 25.18a** — a combining mark prints ON its letter, and still extracts
    /// as the two characters the source has.
    ///
    /// On Windows an export lays unthemed text out in `serif`, which leads with Georgia,
    /// and Georgia lacks U+0303: Pango's alias table took the tilde to MS Gothic in a run
    /// of its own, HarfBuzz cannot place a mark against a letter in another run, and
    /// `n` + U+0303 printed a tilde beside the `n`. Extraction could not see it — the
    /// text layer was right — so the oracle is the runs the page was drawn from: no run
    /// may BEGIN with a mark, which is what a mark split from its letter looks like, and
    /// each cluster lies inside one run with no unknown glyph.
    ///
    /// The control is `e` + U+0301, which Georgia draws whole: it must stay in the face
    /// the word around it is in, because only a cluster the lead face cannot draw moves.
    ///
    /// `q` + U+0323 is held to the runs and not to the extraction, MEASURED: it has no
    /// precomposed form, so it is drawn as two glyphs, the dot shifted below the
    /// baseline, where `ñ` is one composed glyph carrying `/ActualText` `n` + U+0303. The
    /// file's ToUnicode maps give exactly `q`, U+0323 in order, yet Xpdf 4.00's
    /// `pdftotext -raw` (the one extractor on the Windows seat) reads `q \u{323}`: a
    /// space from its own geometry, which it did not insert while the dot sat detached
    /// on the baseline. Recorded rather than asserted, because asserting it would assert
    /// a reader's heuristic (25.18a).
    ///
    /// Mutation: `pangospan::mark_cover` answering `None` fails this on Windows with
    /// U+0303 alone in MS Gothic runs and U+0323 alone in a Segoe UI run. Linux and macOS
    /// name no cover face, so it holds there on their own font maps or reports a defect
    /// of the same shape.
    #[gtktest::test]
    fn a_combining_mark_prints_on_its_letter_and_extracts_uncomposed() {
        let _teardown = crate::window::testkit::Teardown::new();
        const LINE: &str = "Espan\u{303}a, cafe\u{301}";
        let md = format!("# Man\u{303}ana\n\n{LINE}\n\nq\u{323}\n");
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("marks.pdf");
        let paged = export_markdown_paged(&md, &path);
        let runs: Vec<(String, String, usize)> = paged
            .laid()
            .lines
            .iter()
            .flat_map(|line| line.runs_for_test())
            .collect();
        let is_mark = |c: char| {
            // SAFETY: a pure lookup in GLib's Unicode tables, defined for every code point.
            unsafe { gtk::glib::ffi::g_unichar_ismark(u32::from(c)) != 0 }
        };

        let split: Vec<&(String, String, usize)> = runs
            .iter()
            .filter(|(text, _, _)| text.chars().next().is_some_and(is_mark))
            .collect();
        assert!(
            split.is_empty(),
            "a combining mark printed in a run apart from its letter (text, face, boxes): \
             {split:?}\nall runs: {runs:?}"
        );
        for cluster in ["n\u{303}", "e\u{301}", "q\u{323}"] {
            assert!(
                runs.iter()
                    .any(|(text, _, boxes)| text.contains(cluster) && *boxes == 0),
                "{cluster:?} is not drawn whole in one run: {runs:?}"
            );
        }
        let face_of = |needle: &str| {
            runs.iter()
                .find(|(text, _, _)| text.contains(needle))
                .map(|(_, face, _)| face.clone())
        };
        assert_eq!(
            face_of("e\u{301}"),
            face_of("caf"),
            "`e` + U+0301 is drawn whole by the body face, so it must keep that face: {runs:?}"
        );

        // And the 25.18 round trip, where this host can read the text layer: no NFC.
        let Some(pdftotext) = pdftotext() else {
            println!("SKIPPED [TDD 25.18]: no `pdftotext` on this host to read the text layer");
            return;
        };
        let out = std::process::Command::new(pdftotext)
            .args(["-enc", "UTF-8", "-raw"])
            .arg(&path)
            .arg("-")
            .output()
            .expect("run pdftotext");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text_lines(&text).any(|l| l == LINE),
            "the line must extract byte-exact as {LINE:?}, uncomposed; got:\n{text:?}"
        );
    }

    /// The `/BaseFont` names a PDF's font dictionaries declare. cairo writes those
    /// dictionaries uncompressed, so a byte scan finds them without a PDF parser.
    fn embedded_font_names(pdf: &[u8]) -> Vec<String> {
        const KEY: &[u8] = b"/BaseFont /";
        let mut names = Vec::new();
        let mut rest = pdf;
        while let Some(at) = rest.windows(KEY.len()).position(|w| w == KEY) {
            rest = &rest[at + KEY.len()..];
            let end = rest
                .iter()
                .position(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>' | b'['))
                .unwrap_or(rest.len());
            names.push(String::from_utf8_lossy(&rest[..end]).into_owned());
        }
        names
    }

    /// Whether the theme's body face, shaped by Pango as the export shapes it, turns
    /// `word` into fewer glyphs than it has characters — i.e. forms a ligature.
    fn body_face_ligates(theme: &crate::theme::Theme, word: &str) -> bool {
        use pangocairo::prelude::FontMapExt;
        let ctx = pangocairo::FontMap::default().create_context();
        let layout = gtk::pango::Layout::new(&ctx);
        let mut desc = gtk::pango::FontDescription::new();
        if let Some(family) = theme.font_family.as_ref() {
            desc.set_family(&family.pango_family());
        }
        layout.set_font_description(Some(&desc));
        layout.set_text(word);
        let glyphs: i32 = layout
            .line_readonly(0)
            .map(|line| {
                line.runs()
                    .iter()
                    .map(|run| run.glyph_string().num_glyphs())
                    .sum()
            })
            .unwrap_or(0);
        (glyphs as usize) < word.chars().count()
    }

    /// **TDD 25.27**: every word of a block far past the width Pango can measure is in the
    /// PDF, once and in order, whatever kind of block it is. Before the fix each of these
    /// came out as one line running off the first page.
    #[gtktest::test]
    fn a_very_long_line_exports_every_word_whatever_block_holds_it() {
        let _teardown = crate::window::testkit::Teardown::new();
        let Some(pdftotext) = pdftotext() else {
            println!("SKIPPED [TDD 25.27]: no `pdftotext` on this host to read the text layer");
            return;
        };
        let dir = tempfile::tempdir().expect("temp dir");
        let words: Vec<String> = (0..60_000).map(|i| format!("w{i:05}")).collect();
        let line = words.join(" ");
        for (kind, md) in [
            ("paragraph", format!("{line}\n")),
            ("heading", format!("# {line}\n")),
            ("list item", format!("- {line}\n")),
            ("quote", format!("> {line}\n")),
            (
                "table cell",
                format!("| h | k |\n|---|---|\n| {line} | z |\n"),
            ),
            ("code line", format!("```\n{line}\n```\n")),
        ] {
            let path = dir.path().join("long.pdf");
            let pages = export_markdown(&md, &path);
            let out = std::process::Command::new(pdftotext)
                .args(["-enc", "UTF-8", "-raw"])
                .arg(&path)
                .arg("-")
                .output()
                .expect("run pdftotext");
            let text = String::from_utf8_lossy(&out.stdout);
            let found: Vec<&str> = text
                .split_whitespace()
                .filter(|w| w.len() == 6 && w.starts_with('w'))
                .collect();
            assert!(
                found == words,
                "{kind}: {} of {} words in order on {pages} pages",
                found.iter().zip(&words).take_while(|(a, b)| a == b).count(),
                words.len()
            );
        }
    }

    /// The lines of a `pdftotext` text layer, empty ones dropped. A page end is a line end:
    /// poppler 26.08 (Homebrew) writes its form feed with no newline before it, whether at
    /// the end of the last line or between two lines. `\r` is for a Windows extractor.
    fn text_lines(text: &str) -> impl Iterator<Item = &str> {
        text.split(['\n', '\r', '\u{c}'])
            .filter(|line| !line.is_empty())
    }

    #[test]
    fn a_page_end_splits_lines_with_or_without_a_newline() {
        let got: Vec<&str> = text_lines("a\nb\n\u{c}c\u{c}d\u{c}\ne\r\n\u{c}").collect();
        assert_eq!(got, ["a", "b", "c", "d", "e"]);
    }

    /// `pdftotext`, where the host has it.
    ///
    /// The probe must have RUN, not merely spawned: under Valgrind, glibc's
    /// `posix_spawn` reports its child's failed exec through memory the child shares
    /// with the parent, which Valgrind's emulation does not share, so a missing program
    /// "spawns" fine and exits 127. Trusting the spawn there ran every extraction
    /// against an absent `pdftotext` and read its empty output as an empty text layer
    /// (first memcheck run, 2026-12-04).
    fn pdftotext() -> Option<&'static str> {
        std::process::Command::new("pdftotext")
            .arg("-v")
            .output()
            .ok()
            // Its own banner, not its exit status: xpdf's `-v` exits 99.
            .filter(|out| String::from_utf8_lossy(&out.stderr).contains("pdftotext version"))
            .map(|_| "pdftotext")
    }

    /// Export `md` to `path` through the production stages — `Paged::prepare` in
    /// `begin-print`, `Paged::draw` per page, the System theme on paper — and return how
    /// many pages were drawn.
    fn export_markdown(md: &str, path: &std::path::Path) -> usize {
        export_markdown_paged(md, path).page_count()
    }

    /// [`export_markdown`], returning the laid-out document the pages were drawn from —
    /// the one the print context's own Pango context measured, so a test can ask which
    /// face each run of the artefact resolved to.
    fn export_markdown_paged(md: &str, path: &std::path::Path) -> crate::export::pdf::Paged {
        const MARGIN_PT: f64 = super::MARGIN_PT;
        let theme = Rc::new(crate::theme::Themes::builtin().resolve(crate::theme::SYSTEM_ID));
        let palette = crate::palette::Palette::for_paper(&theme);
        let doc = crate::export::doc::build(md, &crate::export::RenderOptions::default());
        let op = PrintOperation::new();
        op.set_export_filename(path);
        op.set_unit(gtk::Unit::Points);
        let paged: Rc<std::cell::RefCell<Option<crate::export::pdf::Paged>>> =
            Rc::new(std::cell::RefCell::new(None));
        let drawn = Rc::new(crate::export::pdf::PageTally::default());
        op.connect_begin_print({
            let paged = Rc::clone(&paged);
            let theme = Rc::clone(&theme);
            move |op, ctx| {
                let p = crate::export::pdf::Paged::prepare(
                    &doc,
                    &ctx.create_pango_context(),
                    ctx.width() - MARGIN_PT * 2.0,
                    ctx.height() - MARGIN_PT * 2.0,
                    Rc::clone(&theme),
                    MARGIN_PT,
                );
                op.set_n_pages(p.page_count() as i32);
                *paged.borrow_mut() = Some(p);
            }
        });
        op.connect_draw_page({
            let paged = Rc::clone(&paged);
            let drawn = Rc::clone(&drawn);
            move |_op, ctx, page| {
                let paged = paged.borrow();
                let Some(p) = paged.as_ref() else { return };
                if let Some(proof) = p.draw(&ctx.cairo_context(), page as usize, &palette) {
                    drawn.record(proof);
                }
            }
        });
        let result = op.run(PrintOperationAction::Export, None::<&gtk::Window>);
        let expected = op.n_pages().max(0) as usize;
        assert_eq!(
            finish(
                result,
                drawn.count(),
                expected,
                paged
                    .borrow()
                    .as_ref()
                    .is_some_and(crate::export::pdf::Paged::holds_all_text),
            ),
            Outcome::Promote,
            "the export must complete"
        );
        let paged = paged
            .borrow_mut()
            .take()
            .expect("begin-print laid the document out");
        assert_eq!(
            paged.page_count(),
            drawn.count(),
            "every page must be drawn"
        );
        paged
    }

    /// Render `pages` pages of trivial content to `path`, cancelling after
    /// `cancel_after` pages when given. Returns how many pages were drawn.
    fn write_pdf(path: &std::path::Path, pages: i32, cancel_after: Option<usize>) -> usize {
        let op = PrintOperation::new();
        op.set_export_filename(path);
        op.set_unit(gtk::Unit::Points);
        op.set_n_pages(pages);
        let drawn = Rc::new(Cell::new(0usize));
        op.connect_draw_page({
            let drawn = Rc::clone(&drawn);
            move |op, ctx, _page| {
                drawn.set(drawn.get() + 1);
                let cr = ctx.cairo_context();
                // Real ink, so the pages differ in size and a truncation is visible.
                let layout = ctx.create_pango_layout();
                layout.set_text(&"content ".repeat(200));
                layout.set_width(400 * gtk::pango::SCALE);
                cr.move_to(50.0, 50.0);
                pangocairo::functions::show_layout(&cr, &layout);
                // Cancel from INSIDE draw-page, which is the sanctioned way and returns
                // `Ok(Cancel)` after the current page completes.
                if let Some(n) = cancel_after {
                    if drawn.get() >= n {
                        op.cancel();
                    }
                }
            }
        });
        let result = op.run(PrintOperationAction::Export, None::<&gtk::Window>);
        let expected = op.n_pages().max(0) as usize;
        let outcome = finish(result, drawn.get(), expected, true);
        if cancel_after.is_some() {
            assert_eq!(
                outcome,
                Outcome::Discard {
                    report_error: false
                },
                "a cancel must reach the gate as a clean discard"
            );
        } else {
            assert_eq!(outcome, Outcome::Promote, "a complete run must promote");
        }
        drawn.get()
    }
}
